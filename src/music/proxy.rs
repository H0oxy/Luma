//! Explicit music route. Never return an upstream response, credential or URL in a diagnostic.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use percent_encoding::percent_decode_str;
use std::time::Duration;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpStream, lookup_host},
    time::timeout,
};
use tokio_native_tls::{TlsConnector, native_tls};
use url::Url;

mod decoder;
pub(crate) use decoder::{Child, Lease, attach, retry_auth};

const CHECK_HOST: &str = "www.google.com";
const LIMIT: Duration = Duration::from_secs(8);

// No Debug or Display. The password stays out of normal diagnostics.
pub(crate) struct Route {
    host: String,
    port: u16,
    secure: bool,
    auth: String,
}

fn credential(raw: &str) -> Option<String> {
    let decoded = percent_decode_str(raw).decode_utf8().ok()?;
    (!decoded.chars().any(char::is_control)).then(|| decoded.into_owned())
}

impl Route {
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        if raw.len() > 2048
            || raw.contains(['\\', '?', '#'])
            || raw.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return None;
        }
        let secure = raw.starts_with("https://");
        if !secure && !raw.starts_with("http://") {
            return None;
        }
        let authority = raw.split_once("://")?.1;
        let authority = authority.strip_suffix('/').unwrap_or(authority);
        if authority.contains('/') || authority.matches('@').count() > 1 {
            return None;
        }
        if authority.as_bytes().iter().enumerate().any(|(i, &b)| {
            b == b'%'
                && !authority
                    .as_bytes()
                    .get(i + 1..i + 3)
                    .is_some_and(|s| s.iter().all(u8::is_ascii_hexdigit))
        }) {
            return None;
        }
        let address = authority.rsplit('@').next()?;
        let url = Url::parse(raw).ok()?;
        let host = url.host()?;
        let port = url.port_or_known_default()?;
        // A default port can disappear during URL parsing. Check the original spelling too.
        let explicit = address.rsplit_once(':').filter(|(_, s)| !s.contains(']'));
        if port == 0
            || explicit.is_some_and(|(_, p)| p.is_empty())
            || (secure && explicit.is_none())
        {
            return None;
        }
        if matches!(host, url::Host::Ipv4(_))
            && explicit.map_or(address, |(h, _)| h) != host.to_string()
        {
            return None;
        }
        let auth = if authority.contains('@') {
            let user = credential(url.username())?;
            let password = credential(url.password()?)?;
            if user.is_empty() || user.contains(':') || password.is_empty() {
                return None;
            }
            format!(
                "Proxy-Authorization: Basic {}\r\n",
                STANDARD.encode(format!("{user}:{password}"))
            )
        } else {
            String::new()
        };
        Some(Self {
            host: host.to_string(),
            port,
            secure,
            auth,
        })
    }

    pub(crate) fn display(&self) -> String {
        let scheme = if self.secure { "https" } else { "http" };
        format!("{scheme}://{}:{}", self.host, self.port)
    }

    pub(crate) fn has_auth(&self) -> bool {
        !self.auth.is_empty()
    }

    async fn connect(
        &self,
        tls: &TlsConnector,
        target: &str,
    ) -> Result<Box<dyn Transport>, Failure> {
        let host = self.host.trim_matches(['[', ']']);
        let address = lookup_host((host, self.port))
            .await
            .map_err(|_| Failure::Dns)?
            .next()
            .ok_or(Failure::Dns)?;
        let socket = TcpStream::connect(address)
            .await
            .map_err(|_| Failure::Connection)?;
        let mut io: Box<dyn Transport> = if self.secure {
            Box::new(
                tls.connect(host, socket)
                    .await
                    .map_err(|_| Failure::ProxyTls)?,
            )
        } else {
            Box::new(socket)
        };
        let request = format!(
            "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n{}\r\n",
            self.auth
        );
        io.write_all(request.as_bytes())
            .await
            .map_err(|_| Failure::Connection)?;
        match status(&mut io).await? {
            200 => Ok(io),
            407 => Err(Failure::Auth),
            _ => Err(Failure::Tunnel),
        }
    }

    pub(crate) async fn check(&self) -> Result<(), Failure> {
        let tls = connector()?;
        timeout(LIMIT, self.probe(&tls, CHECK_HOST))
            .await
            .map_err(|_| Failure::Timeout)?
    }

    async fn probe(&self, tls: &TlsConnector, host: &str) -> Result<(), Failure> {
        let socket = self.connect(tls, &format!("{host}:443")).await?;
        let mut site = tls
            .connect(host, socket)
            .await
            .map_err(|_| Failure::SiteTls)?;
        let request =
            format!("GET /generate_204 HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
        site.write_all(request.as_bytes())
            .await
            .map_err(|_| Failure::Connection)?;
        match status(&mut site).await? {
            204 => Ok(()),
            _ => Err(Failure::Unexpected),
        }
    }
}

trait Transport: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Transport for T {}

fn connector() -> Result<TlsConnector, Failure> {
    native_tls::TlsConnector::new()
        .map(TlsConnector::from)
        .map_err(|_| Failure::ProxyTls)
}

#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Failure {
    Dns,
    Connection,
    Timeout,
    Auth,
    ProxyTls,
    SiteTls,
    Tunnel,
    Unexpected,
}

impl Failure {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Dns => "dns",
            Self::Connection => "connection",
            Self::Timeout => "timeout",
            Self::Auth => "auth",
            Self::ProxyTls => "proxy_tls",
            Self::SiteTls => "site_tls",
            Self::Tunnel => "tunnel",
            Self::Unexpected => "unexpected",
        }
    }
}

// Read only a bounded header. Do not follow redirects or print arbitrary error pages.
async fn head(io: &mut (impl AsyncRead + Unpin)) -> Result<Vec<u8>, Failure> {
    let mut buf = Vec::with_capacity(1024);
    let mut part = [0u8; 1024];
    while buf.len() < 8192 {
        let size = (8192 - buf.len()).min(part.len());
        let n = io
            .read(&mut part[..size])
            .await
            .map_err(|_| Failure::Connection)?;
        if n == 0 {
            return Err(Failure::Connection);
        }
        buf.extend_from_slice(&part[..n]);
        if buf.windows(4).any(|s| s == b"\r\n\r\n") {
            return Ok(buf);
        }
    }
    Err(Failure::Unexpected)
}

async fn status(io: &mut (impl AsyncRead + Unpin)) -> Result<u16, Failure> {
    let bytes = head(io).await?;
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut response = httparse::Response::new(&mut headers);
    let Ok(httparse::Status::Complete(n)) = response.parse(&bytes) else {
        return Err(Failure::Unexpected);
    };
    if n != bytes.len() && matches!(response.code, Some(200 | 204)) {
        return Err(Failure::Unexpected);
    }
    response.code.ok_or(Failure::Unexpected)
}

#[cfg(test)]
mod tests;

#[cfg(all(test, windows))]
pub(crate) mod loopback;
