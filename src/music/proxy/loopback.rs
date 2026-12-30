//! Opt-in end-to-end TLS checks. All keys and trust are confined to this test.
use super::*;
use native_tls::{Certificate, Identity};
use std::path::Path;
use tokio::net::TcpListener;
use tokio_native_tls::TlsAcceptor;

pub(crate) fn identities(dir: &Path) -> (TlsConnector, TlsAcceptor) {
    let openssl = Path::new(r"C:\Program Files\Git\usr\bin\openssl.exe");
    let run = |args: &[&str]| {
        let out = std::process::Command::new(openssl)
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "OpenSSL fixture {}", args[0]);
    };
    run(&[
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-days",
        "1",
        "-keyout",
        "root.key",
        "-subj",
        "/CN=Luma temporary test CA",
        "-addext",
        "basicConstraints=critical,CA:TRUE",
        "-out",
        "root.crt",
    ]);
    run(&[
        "req",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-keyout",
        "loop.key",
        "-subj",
        "/CN=localhost",
        "-out",
        "loop.req",
    ]);
    std::fs::write(dir.join("ext"),"subjectAltName=IP:127.0.0.1,DNS:localhost,DNS:cover-fixture.ytimg.com\nextendedKeyUsage=serverAuth\nbasicConstraints=CA:FALSE\n").unwrap();
    run(&[
        "x509",
        "-req",
        "-days",
        "1",
        "-in",
        "loop.req",
        "-CA",
        "root.crt",
        "-CAkey",
        "root.key",
        "-set_serial",
        "13",
        "-extfile",
        "ext",
        "-out",
        "loop.crt",
    ]);
    run(&[
        "pkcs12",
        "-export",
        "-in",
        "loop.crt",
        "-inkey",
        "loop.key",
        "-out",
        "loop.pfx",
        "-passout",
        "pass:fixture",
    ]);
    let ca = Certificate::from_pem(&std::fs::read(dir.join("root.crt")).unwrap()).unwrap();
    let identity =
        Identity::from_pkcs12(&std::fs::read(dir.join("loop.pfx")).unwrap(), "fixture").unwrap();
    let client = native_tls::TlsConnector::builder()
        .add_root_certificate(ca)
        .build()
        .unwrap();
    let server = native_tls::TlsAcceptor::new(identity).unwrap();
    (TlsConnector::from(client), TlsAcceptor::from(server))
}

async fn serve(server: &TlsAcceptor, proxy: &TcpListener, target: &str, response: &[u8]) -> String {
    let (client, _) = proxy.accept().await.unwrap();
    let tls = server.accept(client).await.unwrap();
    destination(server, tls, target, response).await
}

pub(crate) async fn destination(
    server: &TlsAcceptor,
    mut tls: impl AsyncRead + AsyncWrite + Unpin + Send,
    target: &str,
    response: &[u8],
) -> String {
    let data = String::from_utf8(head(&mut tls).await.unwrap()).unwrap();
    assert!(data.starts_with(&format!("CONNECT {target} HTTP/1.")));
    assert!(
        data.lines()
            .any(|line| line.split_once(": ").is_some_and(|(key, value)| {
                key.eq_ignore_ascii_case("proxy-authorization")
                    && value == format!("Basic {}", STANDARD.encode("demo:test"))
            }))
    );
    tls.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
        .await
        .unwrap();
    let mut origin = server.accept(tls).await.unwrap();
    let request = String::from_utf8(head(&mut origin).await.unwrap()).unwrap();
    assert!(!request.to_ascii_lowercase().contains("authorization"));
    assert!(!request.to_ascii_lowercase().contains("cookie"));
    origin.write_all(response).await.unwrap();
    let _ = origin.shutdown().await;
    request
}

#[tokio::test]
#[ignore = "Windows, OpenSSL from Git for Windows and the bundled helpers. Loopback only."]
async fn proxy_tls_endpoint_and_packaged_helpers() {
    let dir = tempfile::tempdir().unwrap();
    let (client, server) = identities(dir.path());
    let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let raw = format!("https://demo:test@{}", proxy.local_addr().unwrap());
    let route = Route::parse(&raw).unwrap();
    let wrong_ip = async {
        let io = TcpStream::connect(proxy.local_addr().unwrap())
            .await
            .unwrap();
        assert!(client.connect("127.0.0.2", io).await.is_err());
    };
    timeout(LIMIT, async {
        tokio::join!(wrong_ip, async {
            let (io, _) = proxy.accept().await.unwrap();
            let _ = server.accept(io).await;
        });
    })
    .await
    .unwrap();
    let no_content = b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n";
    let (result, site) = timeout(LIMIT, async {
        tokio::join!(
            route.probe(&client, "localhost"),
            serve(&server, &proxy, "localhost:443", no_content)
        )
    })
    .await
    .unwrap();
    assert_eq!(result, Ok(()));
    assert!(site.starts_with("GET /generate_204 HTTP/1.1"));
    eprintln!("Verified TLS proxy IP SAN, CONNECT auth and neutral site TLS 204");
    let ca = std::fs::read(dir.path().join("root.crt")).unwrap();
    let builder = reqwest::Client::builder()
        .no_proxy()
        .proxy(reqwest::Proxy::all(&raw).unwrap())
        .add_root_certificate(reqwest::Certificate::from_pem(&ca).unwrap())
        .timeout(LIMIT);
    let native = builder.build().unwrap();
    let (result, _) = timeout(LIMIT, async {
        tokio::join!(
            native.get("https://localhost/neutral").send(),
            serve(&server, &proxy, "localhost:443", no_content)
        )
    })
    .await
    .unwrap();
    assert_eq!(result.unwrap().status(), 204);
    eprintln!("Verified native reqwest HTTPS over HTTPS");
    let bait = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = bait.local_addr().unwrap().to_string();
    let media = format!("https://{target}/fixture.raw");
    let (proxy_url, lease) = decoder::bind(route, &media, client).unwrap();
    let mut cmd = crate::media::ffmpeg();
    let data=b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 8\r\nContent-Type: application/octet-stream\r\n\r\n\x01\x00\x02\x00\x03\x00\x04\x00";
    cmd.current_dir(dir.path())
        .env_remove("no_proxy")
        .env_remove("NO_PROXY")
        .args([
            "-http_proxy",
            &proxy_url,
            "-tls_verify",
            "1",
            "-ca_file",
            "root.crt",
            "-f",
            "s16le",
            "-ar",
            "8000",
            "-ac",
            "1",
            "-i",
            &media,
            "-f",
            "s16le",
            "pipe:1",
        ]);
    let (result, request) = timeout(LIMIT, async {
        tokio::join!(cmd.output(), serve(&server, &proxy, &target, data))
    })
    .await
    .unwrap();
    let output = result.unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, &data[data.len() - 8..]);
    assert!(request.starts_with("GET /fixture.raw HTTP/"));
    drop(lease);
    assert!(
        timeout(Duration::from_millis(80), bait.accept())
            .await
            .is_err()
    );
    eprintln!("Verified 4 exact PCM samples through FFmpeg and no direct socket");

    // On the HTTP retry the first upstream CONNECT must already contain
    // Basic auth. Only the test process trusts this synthetic audio origin.
    let http = raw.replacen("https://", "http://", 1);
    let mut cmd = crate::media::ffmpeg();
    let lease = retry_auth(&mut cmd, &http, &media).unwrap();
    assert!(
        !cmd.as_std()
            .get_args()
            .any(|arg| arg.to_string_lossy().contains("demo:test"))
    );
    cmd.current_dir(dir.path()).args([
        "-ca_file", "root.crt", "-f", "s16le", "-ar", "8000", "-ac", "1", "-i", &media, "-f",
        "s16le", "pipe:1",
    ]);
    let (result, request) = timeout(LIMIT, async {
        tokio::join!(cmd.output(), async {
            let (io, _) = proxy.accept().await.unwrap();
            destination(&server, io, &target, data).await
        })
    })
    .await
    .unwrap();
    let output = result.unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, &data[data.len() - 8..]);
    assert!(request.starts_with("GET /fixture.raw HTTP/"));
    drop(lease);
    assert!(
        timeout(Duration::from_millis(80), bait.accept())
            .await
            .is_err()
    );
    eprintln!("Verified first CONNECT auth after reset, 4 exact PCM samples and no direct socket");
    let mut ytdlp = crate::music::command("yt-dlp");
    ytdlp
        .current_dir(dir.path())
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .args([
            "--ignore-config",
            "--no-plugin-dirs",
            "--no-update",
            "--no-cache-dir",
            "--no-cookies",
            "--no-cookies-from-browser",
            "--retries",
            "0",
            "--extractor-retries",
            "0",
            "--socket-timeout",
            "2",
            "--proxy",
            &raw,
            "--use-extractors",
            "generic",
            "--simulate",
            "--",
            &media,
        ]);
    let (result, ()) = timeout(LIMIT, async {
        tokio::join!(ytdlp.output(), async {
            let (client, _) = proxy.accept().await.unwrap();
            // This fresh CA is intentionally absent from the bundled helper's trust store.
            assert!(server.accept(client).await.is_err());
        })
    })
    .await
    .unwrap();
    let result = result.unwrap();
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .to_lowercase()
            .contains("certificate")
    );
    assert!(
        timeout(Duration::from_millis(80), bait.accept())
            .await
            .is_err()
    );
    eprintln!("Verified yt-dlp refused the untrusted proxy and never opened a direct socket");

    // Load the ephemeral CA only in the isolated helper. Keep both hostname
    // and chain verification enabled. No system or packaged trust store changes.
    let mut trusted = crate::music::command("yt-dlp");
    trusted
        .current_dir(dir.path())
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .env("SSL_CERT_FILE", dir.path().join("root.crt"))
        .args(["--compat-options", "no-certifi"])
        .args(ytdlp.as_std().get_args());
    let headers=b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: audio/wav\r\nContent-Length: 0\r\n\r\n";
    let (result, request) = timeout(LIMIT, async {
        tokio::join!(trusted.output(), serve(&server, &proxy, &target, headers))
    })
    .await
    .unwrap();
    assert!(result.unwrap().status.success());
    assert!(request.starts_with("GET /fixture.raw HTTP/"));
    assert!(
        timeout(Duration::from_millis(80), bait.accept())
            .await
            .is_err()
    );
    eprintln!("Verified yt-dlp through TLS proxy with a process-local CA and neutral headers");
}
