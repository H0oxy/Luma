use super::*;
use tokio::net::TcpListener;

#[test]
fn accepts_full_ipv4_routes_and_never_displays_userinfo() {
    for s in [
        "https://127.0.0.1:443",
        "http://192.0.2.1:80",
        "http://localhost:9000",
        "https://proxy.example:8080",
    ] {
        let p = Route::parse(s).unwrap();
        assert_eq!(p.display(), s);
        assert!(!p.has_auth());
    }
    let p = Route::parse("https://user:p%40ss+test@192.0.2.10:8443/").unwrap();
    assert_eq!(p.display(), "https://192.0.2.10:8443");
    assert_eq!(
        p.auth,
        format!(
            "Proxy-Authorization: Basic {}\r\n",
            STANDARD.encode("user:p@ss+test")
        )
    );
    assert_eq!(
        Route::parse("http://localhost").unwrap().display(),
        "http://localhost:80"
    );
    for invalid in [
        "socks://127.0.0.1:1234",
        "https://invalid",
        "https:///",
        "https://:123",
        "http://127.1:9000",
        "https://192.0.2.1:0",
        "https://192.0.2.1:65536",
        "https://user@192.0.2.1:443",
        "http://a:p@x@127.0.0.1:8080",
        "http://user%3Aname:pass@127.0.0.1:80",
        "http://x:p%0d@127.0.0.1:8080",
        "https://x:p%g@127.0.0.1:123",
        "http://name:81/test",
        "http://name:81?x",
        "http://name:81#x",
        "https://192.0.2.1:443\n",
        "https://name:",
        "http://a b:80",
        "https://127.0.0.1:443/../",
    ] {
        assert!(Route::parse(invalid).is_none(), "{invalid}");
    }
}

#[tokio::test]
async fn check_uses_one_fixed_connect_and_reports_auth_without_echoing_the_body() {
    let mock = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let route = Route::parse(&format!("http://user:dummy@{}", mock.local_addr().unwrap())).unwrap();
    let server = async {
        let (mut client, _) = mock.accept().await.unwrap();
        let data = head(&mut client).await.unwrap();
        assert_eq!(data,format!("CONNECT www.google.com:443 HTTP/1.1\r\nHost: www.google.com:443\r\nProxy-Authorization: Basic {}\r\n\r\n",STANDARD.encode("user:dummy")).as_bytes());
        client
            .write_all(
                b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 7\r\n\r\nprivate",
            )
            .await
            .unwrap();
    };
    let (result, ()) = tokio::join!(route.check(), server);
    assert_eq!(result, Err(Failure::Auth));
    assert!(
        timeout(Duration::from_millis(50), mock.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn https_starts_with_tls_and_refuses_a_cleartext_proxy_without_fallback() {
    let mock = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let route = Route::parse(&format!(
        "https://user:dummy@{}",
        mock.local_addr().unwrap()
    ))
    .unwrap();
    let server = async {
        let (mut client, _) = mock.accept().await.unwrap();
        let mut bytes = [0u8; 4096];
        let count = client.read(&mut bytes).await.unwrap();
        assert_eq!(bytes[0], 22);
        assert!(!String::from_utf8_lossy(&bytes[..count]).contains("dummy"));
        let _ = client.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await;
    };
    let (result, ()) = tokio::join!(route.check(), server);
    assert_eq!(result, Err(Failure::ProxyTls));
    assert!(
        timeout(Duration::from_millis(50), mock.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn connection_and_site_tls_failures_are_distinct() {
    let mock = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let route = Route::parse(&format!("http://{}", mock.local_addr().unwrap())).unwrap();
    let server = async {
        let (mut client, _) = mock.accept().await.unwrap();
        head(&mut client).await.unwrap();
        client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await
            .unwrap();
    };
    let (result, ()) = tokio::join!(route.check(), server);
    assert_eq!(result, Err(Failure::SiteTls));
    drop(mock);
    assert_eq!(route.check().await, Err(Failure::Connection));
}

#[tokio::test]
async fn proxy_decoder_rejects_other_destinations_and_closes_with_the_lease() {
    let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let route = Route::parse(&format!("https://{}", proxy.local_addr().unwrap())).unwrap();
    let (url, lease) =
        decoder::bind(route, "https://media.example/data", connector().unwrap()).unwrap();
    let address = url.rsplit_once('@').unwrap().1;
    let wrong = async {
        let mut io = TcpStream::connect(address).await.unwrap();
        io.write_all(b"CONNECT other.example:443 HTTP/1.1\r\n\r\n")
            .await
            .unwrap();
        assert_eq!(io.read(&mut [0u8; 1]).await.unwrap(), 0);
        let mut io = TcpStream::connect(address).await.unwrap();
        io.write_all(
            b"CONNECT media.example:443 HTTP/1.1\r\nProxy-Authorization: Basic dummy\r\n\r\n",
        )
        .await
        .unwrap();
        assert_eq!(status(&mut io).await, Ok(407));
    };
    timeout(Duration::from_secs(3), wrong).await.unwrap();
    drop(lease);
    assert!(
        timeout(Duration::from_millis(80), proxy.accept())
            .await
            .is_err()
    );
    assert!(TcpStream::connect(address).await.is_err());
}

#[tokio::test]
#[ignore = "Waits for the full proxy timeout on loopback"]
async fn proxy_stalled_tunnel_times_out() {
    let mock = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let route = Route::parse(&format!("http://{}", mock.local_addr().unwrap())).unwrap();
    let (result, incoming) = tokio::join!(route.check(), timeout(LIMIT, mock.accept()));
    assert!(incoming.unwrap().is_ok());
    assert_eq!(result, Err(Failure::Timeout));
}
