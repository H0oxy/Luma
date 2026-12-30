use super::super::{can_retry, connection_lost, missing_format};
use super::*;

#[test]
fn terminal_errors_hide_private_data_and_keep_distinct_actions() {
    let cases = [
        (
            "HTTP Error 407: Proxy Authentication Required",
            Issue::ProxyAuth,
        ),
        (
            "ProxyError: Unable to connect to proxy: connection refused",
            Issue::Proxy,
        ),
        ("[SSL: CERTIFICATE_VERIFY_FAILED]", Issue::Certificate),
        (
            "[youtube] Video unavailable. Connection timed out",
            Issue::Network,
        ),
        (
            "Failed to resolve address (getaddrinfo failed)",
            Issue::Network,
        ),
        (
            "[youtube] Private video. Sign in if you've been granted access",
            Issue::Restricted,
        ),
        ("[soundcloud] Login required", Issue::Login),
        ("HTTP Error 404: Not Found", Issue::Missing),
        ("HTTP Error 429: Too many requests", Issue::RateLimit),
        ("requested format is not available", Issue::Format),
        (
            "No supported JavaScript runtime could be found",
            Issue::Dependency(Tool::Deno),
        ),
        ("ffmpeg not found", Issue::Dependency(Tool::Ffmpeg)),
        ("ffprobe not found", Issue::Dependency(Tool::Ffprobe)),
        ("Failed to load Python DLL", Issue::Dependency(Tool::YtDlp)),
        ("unrecognized error", Issue::Unknown),
    ];
    for lang in ["ru", "en"] {
        crate::i18n::activate(&serde_json::json!({"language":lang}));
        let mut messages = std::collections::BTreeMap::new();
        for (detail, expected) in cases {
            let err = extraction_error(&format!(
                "WARNING: HTTP Error 407\nERROR: {detail} https://u:private-test@example.test/ C:\\private-test\\file --cookies private-test"
            ));
            assert_eq!(err.downcast_ref::<Issue>(), Some(&expected), "{detail}");
            assert_eq!(connection_lost(&err), expected == Issue::Network);
            assert_eq!(missing_format(&err), expected == Issue::Format);
            assert!(!format!("{err:#?} {err:#}").contains("private-test"));
            let message = err.to_string();
            assert!(!message.contains("cookie"));
            assert_eq!(
                message.chars().any(|c| ('а'..='я').contains(&c)),
                lang == "ru"
            );
            if let Some(old) = messages.insert(message, expected) {
                assert_eq!(old, expected);
            }
        }
    }
    let err =
        extraction_error("ERROR: [youtube] blocked due to the claimed content by private-test");
    assert!(err.is::<Unavailable>());
    assert!(!err.to_string().contains("private-test"));
    let proxy = extraction_error("ERROR: HTTP Error 407");
    assert!(!can_retry(&proxy) && setup_failure(&proxy));
    for line in [
        "Proxy-Authorization: Basic private-test",
        "Cookie: session=private-test",
        "Authorization: Bearer private-test",
        "url http://user:private-test@example.test/",
    ] {
        assert!(!super::super::sanitize(line).contains("private-test"));
    }
}

#[tokio::test]
async fn long_warnings_drain_but_only_the_bounded_end_is_used() {
    let data = format!(
        "{}\nERROR: HTTP Error 407: private-test\n",
        "warning".repeat(20000)
    );
    let (bytes, limited) = tail(data.as_bytes(), false).await.unwrap();
    assert!(!limited);
    assert_eq!(bytes.len(), LIMIT);
    let parsed = extraction_error(&String::from_utf8_lossy(&bytes));
    assert_eq!(parsed.downcast_ref::<Issue>(), Some(&Issue::ProxyAuth));
    assert!(!format!("{parsed:#}").contains("private-test"));
}

#[tokio::test]
#[ignore = "uses the process-wide provider clock, run serially"]
async fn cancelling_an_extractor_keeps_a_refusal_before_eof() {
    use crate::music::youtube_budget::{admit, blocked_until, is_limited, reset_for_fixture};
    use std::time::{Duration, Instant};
    use tokio::io::AsyncWriteExt;

    for status in ["429: Too Many Requests", "503: Service Unavailable"] {
        reset_for_fixture();
        let (mut writer, reader) = tokio::io::duplex(128);
        let mut read = Box::pin(tail(reader, true));
        let before = Instant::now();
        for part in [
            "WARNING: HTTP Err",
            &format!("or {status}\r\nRetry-Af"),
            "ter: 60\r\n",
        ] {
            writer.write_all(part.as_bytes()).await.unwrap();
            assert!(futures_util::poll!(&mut read).is_pending());
        }
        drop(read);
        assert!(
            blocked_until().is_some_and(|t| t >= before + Duration::from_secs(60)),
            "{status}"
        );
        let denied = admit::<()>(true, async { panic!("started another lookup") }).await;
        assert!(denied.is_err_and(|e| is_limited(&e)));
    }
    reset_for_fixture();
}

#[tokio::test]
#[ignore = "uses the process-wide provider clock, run serially"]
async fn a_refusal_survives_the_diagnostic_limit_without_blocking_other_providers() {
    use crate::music::youtube_budget::{blocked_until, reset_for_fixture};

    reset_for_fixture();
    let data = format!(
        "WARNING: HTTP Error 429\n{}\nERROR: private-test\n",
        "a".repeat(4 * LIMIT)
    );
    let (other, limited) = tail(data.as_bytes(), false).await.unwrap();
    assert!(!limited && blocked_until().is_none());
    let (details, limited) = tail(data.as_bytes(), true).await.unwrap();
    assert_eq!(other, details);
    assert_eq!(details, data.as_bytes()[data.len() - LIMIT..]);
    assert!(limited && blocked_until().is_some());
    reset_for_fixture();

    let data = b"HTTP Error 503\nRetry-After: 150";
    let before = std::time::Instant::now();
    assert!(tail(&data[..], true).await.unwrap().1);
    assert!(blocked_until().unwrap() >= before + std::time::Duration::from_secs(150));
    reset_for_fixture();

    let repeated = b"HTTP Error 429\nHTTP Error 429";
    assert!(tail(&repeated[..], true).await.unwrap().1);
    // One extractor, one 15 s backoff plus at most 1.5 s jitter.
    assert!(
        blocked_until().unwrap() <= std::time::Instant::now() + std::time::Duration::from_secs(17)
    );
    reset_for_fixture();
}
