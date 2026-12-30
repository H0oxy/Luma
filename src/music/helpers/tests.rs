use super::*;
use std::fs;

#[tokio::test]
async fn absent_or_truncated_bundled_tools_never_use_existing_path_tools() {
    let dir = tempfile::tempdir().unwrap();
    let results: Checks = Default::default();
    let bad = dir
        .path()
        .join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX));
    fs::write(&bad, b"broken").unwrap();
    scan(dir.path(), &results).await;
    assert_eq!(results[Tool::Ffmpeg as usize].get(), Some(&Status::Broken));
    for tool in [Tool::YtDlp, Tool::Deno, Tool::Ffprobe] {
        assert_eq!(results[tool as usize].get(), Some(&Status::Missing));
    }
    fs::remove_file(bad).unwrap();
    scan(dir.path(), &results).await;
    assert_eq!(results[Tool::Ffmpeg as usize].get(), Some(&Status::Broken));
}

#[test]
fn helper_banners_and_smoke_test_use_only_fixed_localized_messages() {
    assert_eq!(
        Tool::Deno.inspect(b"deno 2.2.9 (stable)", b""),
        Status::Incompatible
    );
    assert_eq!(
        Tool::Deno.inspect(b"deno 2.3.0 (stable)\nextra", b""),
        Status::Ready
    );
    assert_eq!(Tool::Deno.inspect(b"node 3.2.1", b""), Status::Broken);
    assert_eq!(Tool::YtDlp.inspect(b"2026.12.12\r\n", b""), Status::Ready);
    assert_eq!(
        Tool::YtDlp.inspect(b"token=private-test", b""),
        Status::Broken
    );
    assert_eq!(
        Tool::Ffmpeg.inspect(&[0; 32], b"ffmpeg version 9.1\n"),
        Status::Ready
    );
    assert_eq!(
        Tool::Ffmpeg.inspect(&[0; 31], b"ffmpeg version 9.1\n"),
        Status::Broken
    );
    assert_eq!(
        Tool::Ffprobe.inspect(b"ffprobe version 9.1", b""),
        Status::Ready
    );
    for lang in ["ru", "en"] {
        crate::i18n::activate(&serde_json::json!({"language":lang}));
        assert!(
            Tool::Deno
                .message(Some(Status::Incompatible))
                .contains("2.3")
        );
        for tool in TOOLS {
            let message = tool.message(Some(Status::Missing));
            assert!(message.to_ascii_lowercase().contains(tool.name()));
            assert!(!message.contains("private-test"));
        }
    }
}

#[tokio::test]
#[ignore = "Check only the packaged helper copies next to the test executable"]
async fn packaged_helper_checks_use_only_local_synthetic_input() {
    let dir = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join("tools");
    let results: Checks = Default::default();
    let start = std::time::Instant::now();
    scan(&dir, &results).await;
    for tool in TOOLS {
        let status = results[tool as usize].get().unwrap();
        eprintln!("{tool:?} {status:?}");
        assert_eq!(
            *status,
            if tool == Tool::Ffprobe {
                Status::Missing
            } else {
                Status::Ready
            }
        );
    }
    eprintln!(
        "Sequential background probes {} ms",
        start.elapsed().as_millis()
    );
}
