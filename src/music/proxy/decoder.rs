//! FFmpeg 9.1 understands HTTP CONNECT, but ignores https:// proxy addresses.
//! A CONNECT adapter exists only while its FFmpeg input is alive. It accepts a
//! random per-input credential and exactly one preselected HTTPS authority.
use super::{Failure, LIMIT, Route, STANDARD, TlsConnector, connector, head, timeout};
use crate::music::Issue;
use base64::Engine as _;
use std::{
    io,
    net::Ipv4Addr,
    ops::{Deref, DerefMut},
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::{
    io::{AsyncWriteExt, copy_bidirectional},
    net::{TcpListener, TcpStream},
    process::Command,
    task::JoinSet,
};
use url::Url;

pub(crate) struct Child {
    inner: tokio::process::Child,
    lease: Lease,
}

impl Child {
    pub(crate) fn new(inner: tokio::process::Child, lease: Lease) -> Self {
        Self { inner, lease }
    }

    // The local HTTP status alone cannot distinguish an upstream 407 from a reset.
    pub(crate) fn proxy_failure(&self) -> Option<&Failure> {
        self.lease.as_ref()?.input.failure.get()
    }
}

impl Deref for Child {
    type Target = tokio::process::Child;
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}
impl DerefMut for Child {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

// Dropping a JoinSet cancels its listener and the connection tasks it owns.
pub(crate) struct Tunnel {
    tasks: JoinSet<()>,
    input: Arc<Input>,
}

pub(crate) type Lease = Option<Tunnel>;

pub(crate) fn attach(cmd: &mut Command, raw: &str, media: &str) -> io::Result<Lease> {
    if raw.is_empty() {
        return Ok(None);
    }
    let route = Route::parse(raw).ok_or_else(invalid_route)?;
    cmd.env_remove("no_proxy").env_remove("NO_PROXY");
    if !route.secure {
        cmd.args(["-http_proxy", raw]);
        return Ok(None);
    }
    tunnel(cmd, route, media)
}

// FFmpeg waits for a 407 challenge. Some HTTP proxies reset an anonymous
// CONNECT instead. Only retry that handshake, using the same saved route.
pub(crate) fn retry_auth(cmd: &mut Command, raw: &str, media: &str) -> anyhow::Result<Lease> {
    let route = Route::parse(raw)
        .filter(|r| !r.secure && r.has_auth() && media.starts_with("https://"))
        .ok_or(Issue::Proxy)?;
    cmd.env_remove("no_proxy").env_remove("NO_PROXY");
    tunnel(cmd, route, media).map_err(|_| Issue::Proxy.into())
}

fn tunnel(cmd: &mut Command, route: Route, media: &str) -> io::Result<Lease> {
    let tls = connector().map_err(|_| invalid_route())?;
    let (proxy, lease) = bind(route, media, tls)?;
    // The local credential has no meaning at the upstream proxy.
    cmd.args(["-http_proxy", &proxy, "-tls_verify", "1"]);
    Ok(Some(lease))
}

fn invalid_route() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        crate::i18n::text(
            "Не удалось настроить прокси для FFmpeg. Для HTTPS-прокси нужен HTTPS-поток.",
            "Could not set up the FFmpeg proxy. An HTTPS proxy requires an HTTPS stream.",
        ),
    )
}

struct Input {
    tls: TlsConnector,
    route: Route,
    target: String,
    proof: String,
    failure: OnceLock<Failure>,
}

pub(super) fn bind(route: Route, media: &str, tls: TlsConnector) -> io::Result<(String, Tunnel)> {
    let source = Url::parse(media).map_err(|_| invalid_route())?;
    if source.scheme() != "https" || !source.username().is_empty() || source.password().is_some() {
        return Err(invalid_route());
    }
    let target = format!(
        "{}:{}",
        source.host_str().ok_or_else(invalid_route)?,
        source.port().unwrap_or(443)
    );
    let token = format!("luma:{:032x}", rand::random::<u128>());
    let proof = format!("Basic {}", STANDARD.encode(&token));
    let input = Arc::new(Input {
        tls,
        route,
        target,
        proof,
        failure: OnceLock::new(),
    });
    let socket = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    socket.set_nonblocking(true)?;
    let address = socket.local_addr()?;
    let listener = TcpListener::from_std(socket)?;
    let mut lease = Tunnel {
        tasks: JoinSet::new(),
        input: input.clone(),
    };
    lease.tasks.spawn(async move {
        let mut active = JoinSet::new();
        loop {
            tokio::select! {
                _ = active.join_next(), if !active.is_empty() => (),
                accepted = listener.accept(), if active.len()<4 => {
                    let Ok((io,_))=accepted else {break};
                    let route=input.clone();
                    active.spawn(async move { route.serve(io).await });
                }
            }
        }
    });
    Ok((format!("http://{token}@{address}"), lease))
}

impl Input {
    async fn serve(&self, mut local: TcpStream) {
        let Ok(Ok(bytes)) = timeout(Duration::from_secs(2), head(&mut local)).await else {
            return;
        };
        let mut headers = [httparse::EMPTY_HEADER; 16];
        let mut request = httparse::Request::new(&mut headers);
        if !matches!(request.parse(&bytes),Ok(httparse::Status::Complete(n)) if n==bytes.len())
            || request.method != Some("CONNECT")
            || !request
                .path
                .is_some_and(|s| s.eq_ignore_ascii_case(&self.target))
        {
            return;
        }
        let mut auth = request
            .headers
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case("proxy-authorization"));
        if !auth
            .next()
            .is_some_and(|h| h.value == self.proof.as_bytes())
            || auth.next().is_some()
        {
            let _=local.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"Luma\"\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").await;
            return;
        }
        let mut upstream = match timeout(LIMIT, self.route.connect(&self.tls, &self.target))
            .await
            .unwrap_or(Err(Failure::Timeout))
        {
            Ok(io) => io,
            Err(failure) => {
                let _ = self.failure.set(failure);
                let reply =
                    b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\nContent-Length: 0\r\n\r\n";
                let _ = local.write_all(reply).await;
                return;
            }
        };
        if local
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await
            .is_ok()
        {
            let _ = copy_bidirectional(&mut local, &mut upstream).await;
        }
    }
}
