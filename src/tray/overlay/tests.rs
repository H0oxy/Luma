use super::*;
use crate::{App, store};

#[test]
fn desktop_options_are_opt_in_and_checked_before_use() {
    let empty = Settings::load(&json!({}));
    assert!(!empty.visible && !empty.locked && empty.key.is_none());
    assert_eq!(
        Settings::load(&json!({"personal_overlay":{"visible":"yes"}})),
        empty
    );
    for &(scale, want) in &[
        (74, 75),
        (75, 75),
        (76, 76),
        (179, 179),
        (180, 180),
        (181, 180),
    ] {
        let options = Settings::load(
            &json!({"personal_overlay":{"visible":true,"scale":scale,"key":100,"opacity":-10}}),
        );
        assert_eq!(
            (options.scale, options.key, options.opacity),
            (want, Some(0), 40)
        );
    }
    let mut options = Settings {
        visible: true,
        hide_paused: true,
        locked: false,
        ..Default::default()
    };
    assert!(
        options.show(true),
        "editing must still be possible when paused"
    );
    options.locked = true;
    assert!(!options.show(true));
    assert!(options.show(false));
}

#[test]
fn desktop_selection_preserves_the_original_theme_and_mode() {
    let mut profile = json!({"widget_theme":"orbit","widget_mode":"off"});
    let mut settings = Settings::load(&profile);
    assert!(settings.theme.is_none());
    assert_eq!(store::personal_theme(&profile), "orbit");
    assert_eq!(settings.mode, "cover");
    for (name, _, _) in THEMES {
        assert!(store::widget_theme(&json!(name)));
        settings.theme = Some((*name).into());
        settings.mode = "auto".into();
        profile[KEY_NAME] = json!(settings);
        assert_eq!(Settings::load(&profile), settings);
    }
    profile[KEY_NAME]["theme"] = json!("unsupported");
    profile[KEY_NAME]["mode"] = json!("clip");
    let fallback = Settings::load(&profile);
    assert!(fallback.theme.is_none());
    assert_eq!(store::personal_theme(&profile), "orbit");
    assert_eq!(fallback.mode, "cover");
    assert_eq!(profile["widget_mode"], "off");
}

#[test]
fn a_busy_settings_file_retries_once_with_current_values_even_when_hidden() {
    use std::os::windows::fs::OpenOptionsExt;
    let _lock = crate::tray::tests::WINDOW_CLASS.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let tray = Tray::new().unwrap();
    let mut overlay = Overlay::new(&tray, app.inner.clone());
    overlay.action(OPACITY + 70, &tray);
    let reader = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(dir.path().join("player.json"))
        .unwrap();
    overlay.action(SCALE + 130, &tray);
    assert!(overlay.pending_save);
    assert_eq!(
        store::try_settings(dir.path()).unwrap()[KEY_NAME]["scale"],
        100
    );
    app.inner.lock().s["volume_self"] = json!(0.31);
    drop(reader);
    let timer = MSG {
        hwnd: tray.data.hWnd,
        message: WM_TIMER,
        wParam: SAVE_TIMER,
        ..Default::default()
    };
    assert!(overlay.message(&timer, &tray));
    assert!(!overlay.pending_save && overlay.surface.is_none());
    let saved = store::try_settings(dir.path()).unwrap();
    assert_eq!(saved[KEY_NAME]["scale"], 130);
    assert_eq!(saved["volume_self"], 0.31);
}

#[test]
fn settings_share_the_atomic_writer_but_never_change_obs_or_stream_volume() {
    let _lock = crate::tray::tests::WINDOW_CLASS.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let tray = Tray::new().unwrap();
    let mut overlay = Overlay::new(&tray, app.inner.clone());
    let before = app.inner.lock().widget_snapshot();
    let stream = app.inner.lock().s["volume_stream"].clone();
    overlay.action(OPACITY + 70, &tray);
    overlay.action(SCALE + 130, &tray);
    overlay.action(KEY, &tray);
    assert!(app.inner.lock().s[KEY_NAME]["theme"].is_null());
    overlay.action(PAUSED, &tray);
    overlay.action(THEME + 8, &tray);
    overlay.action(MODE + 1, &tray);
    overlay.action(VOLUME + 20, &tray);
    let saved = store::try_settings(dir.path()).unwrap();
    assert_eq!(saved["volume_self"], 0.2);
    assert_eq!(saved["volume_stream"], stream);
    assert_eq!(
        Settings::load(&saved),
        Settings {
            visible: false,
            scale: 130,
            opacity: 70,
            hide_paused: true,
            key: Some(0),
            theme: Some("deck".into()),
            mode: "mini".into(),
            ..Default::default()
        }
    );
    assert_eq!(app.inner.lock().widget_snapshot(), before);
    assert!(overlay.surface.is_none() && !overlay.registered);
}

#[test]
fn transport_applies_only_to_the_displayed_entry() {
    let _lock = crate::tray::tests::WINDOW_CLASS.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let tray = Tray::new().unwrap();
    let overlay = Overlay::new(&tray, app.inner.clone());
    let mut request = artwork::Request::default();
    let track = {
        let mut e = app.inner.lock();
        let pid = e.lib.active.clone();
        e.lib.add(&pid,vec![json!({"title":"Sample\nTitle","artist":"Fixture","duration":130,"url":"https://example.test/a"})]);
        e.command(&json!({"cmd":"pl_play","id":pid,"index":0}))
            .unwrap();
        Track::read(&e, &mut request).0
    };
    assert_eq!(track.title, "Sample Title");
    assert_eq!(track.artist, "Fixture");
    assert_eq!(track.clock(), "0:00 / 2:10");
    assert!(!track.paused);
    overlay.transport(Target::Pause, track.eid + 1);
    assert!(!app.inner.lock().paused());
    overlay.transport(Target::Pause, track.eid);
    assert!(app.inner.lock().paused());
}

#[test]
fn loads_only_decodable_images_and_releases_the_temporary_file() {
    use std::io::Write;
    let _runtime = paint::Runtime::start().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut writer = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    writer
        .write_all(include_bytes!("../../../web/icon.png"))
        .unwrap();
    let location = writer.path().to_owned();
    let file = writer.into_temp_path();
    let _square = paint::Image::cover(&file).unwrap();
    drop(file);
    assert!(!location.exists());
    let path = dir.path().join("арт.png");
    std::fs::write(&path, include_bytes!("../../../web/icon.png")).unwrap();
    let _image = paint::Image::cover(&path).unwrap();
    std::fs::write(&path, b"not an image").unwrap();
    assert!(paint::Image::cover(&path).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
#[ignore = "Requires a Windows desktop, WebView2 Runtime and x64 SDK loader. No audio device."]
async fn desktop_controller_uses_the_local_viewer_and_closes_on_hide() {
    use std::time::{Duration, Instant};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let local = listener.local_addr().unwrap();
    let _lock = crate::tray::tests::WINDOW_CLASS.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let player = app.inner.clone();
    {
        let mut engine = player.lock();
        engine.s["port"] = json!(local.port());
        engine.s["widget_mode"] = json!("off");
        engine.s[KEY_NAME] = json!({"key":0,"locked":true});
        let pid = engine.lib.active.clone();
        engine.lib.add(&pid, vec![json!({"title":"Local fixture","url":format!("http://{local}/fixture"),"duration":120})]);
        engine
            .command(&json!({"cmd":"pl_play","id":pid,"index":0}))
            .unwrap();
    }
    // No playback worker is running. The real page must acknowledge the
    // current entry even while waiting for the first audio buffer.
    let eid = player.lock().overlay_now().unwrap().0;
    assert_ne!(eid, 0);
    let server = tokio::spawn(async move {
        axum::serve(listener, crate::server::router(app))
            .await
            .unwrap();
    });
    let tray = Tray::new().unwrap();
    let mut overlay = Overlay::init(&tray, player.clone(), Some(&format!("http://{local}")));
    overlay.action(SHOW, &tray);
    let hwnd = overlay.surface.as_ref().unwrap().hwnd;
    let deadline = Instant::now() + Duration::from_secs(18);
    unsafe {
        let mut msg = MSG::default();
        loop {
            assert!(!overlay.fallback && Instant::now() < deadline);
            if overlay.surface.as_ref().unwrap().web.as_ref().unwrap().eid == Some(eid) {
                break;
            }
            if PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) == 0 {
                std::thread::sleep(Duration::from_millis(5));
            } else if !overlay.message(&msg, &tray) {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let style = || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        assert_ne!(style() & WS_EX_TRANSPARENT, 0);
        overlay.action(LOCK, &tray);
        assert_eq!(style() & WS_EX_TRANSPARENT, 0);
        overlay.action(THEME + 6, &tray);
        assert_eq!(overlay.surface.as_ref().unwrap().hwnd, hwnd);
        assert_ne!(GetForegroundWindow(), hwnd);
        assert_eq!(player.lock().widget_snapshot()["widget"], "off");
        overlay.action(SHOW, &tray);
        assert!(overlay.surface.is_none());
        assert_eq!(IsWindow(hwnd), 0);
    }
    server.abort();
}

#[test]
#[ignore = "Requires a Windows desktop. Uses only this test's windows and settings."]
fn native_overlay_uses_the_tray_and_never_takes_focus() {
    let _lock = crate::tray::tests::WINDOW_CLASS.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let tray = Tray::new().unwrap();
    let mut overlay = Overlay::new(&tray, app.inner.clone());
    unsafe {
        let former = GetForegroundWindow();
        let reserved = RegisterHotKey(
            tray.data.hWnd,
            91,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            b'O' as u32,
        ) != 0;
        app.inner.lock().s["widget_theme"] = json!("orbit");
        overlay.action(SHOW, &tray);
        assert_eq!(overlay.settings.theme.as_deref(), Some("orbit"));
        app.inner.lock().s["widget_theme"] = json!("deck");
        assert_eq!(store::personal_theme(&app.inner.lock().s), "orbit");
        assert!(!overlay.registered);
        if reserved {
            assert_ne!(UnregisterHotKey(tray.data.hWnd, 91), 0);
            overlay.action(KEY + 1, &tray);
            assert!(overlay.registered);
        }
        let hwnd = overlay.surface.as_ref().unwrap().hwnd;
        let style = || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let expected = WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        assert_eq!(style() & expected, expected);
        assert_eq!(style() & (WS_EX_TRANSPARENT | WS_EX_APPWINDOW), 0);
        assert_ne!(IsWindowVisible(hwnd), 0);
        assert_ne!(GetForegroundWindow(), hwnd);
        assert_eq!(
            SendMessageW(hwnd, WM_MOUSEACTIVATE, 0, 0),
            MA_NOACTIVATE as isize
        );
        // Use the pump's own mouse messages. Never move the desktop cursor
        // or send input to another program.
        let drag = |overlay: &mut Overlay, x: i32, y: i32, delta: i32| {
            let b = overlay.surface.as_ref().unwrap().bounds;
            let sx = x * b.w / layout::WIDTH;
            let sy = y * b.h / layout::HEIGHT;
            for (message, dx) in [
                (WM_LBUTTONDOWN, 0),
                (WM_MOUSEMOVE, delta),
                (WM_LBUTTONUP, delta),
            ] {
                let msg = MSG {
                    hwnd,
                    message,
                    pt: POINT {
                        x: b.x + sx + dx,
                        y: b.y + sy,
                    },
                    lParam: ((sy << 16) | sx) as isize,
                    ..Default::default()
                };
                assert!(overlay.message(&msg, &tray));
            }
        };
        let b = overlay.surface.as_ref().unwrap().bounds;
        drag(&mut overlay, 52, 52, -50);
        assert!(overlay.settings.position.unwrap().0 < b.x);
        drag(&mut overlay, 355, 88, -35);
        assert!(overlay.settings.scale < 100);
        assert_eq!(
            Settings::load(&store::try_settings(dir.path()).unwrap()),
            overlay.settings
        );
        overlay.action(RESET, &tray);
        assert_eq!(overlay.settings.scale, 100);
        overlay.action(LOCK, &tray);
        assert_ne!(style() & WS_EX_TRANSPARENT, 0);
        let position = overlay.settings.position;
        drag(&mut overlay, 52, 52, -35);
        assert_eq!(overlay.settings.position, position);
        assert_eq!(
            SendMessageW(hwnd, WM_NCHITTEST, 0, 0),
            HTTRANSPARENT as isize
        );
        overlay.action(PAUSED, &tray);
        app.inner.lock().command(&json!({"cmd":"pause"})).unwrap();
        overlay.refresh().unwrap();
        assert!(overlay.surface.is_none());
        assert_eq!(IsWindow(hwnd), 0);
        overlay.action(LOCK, &tray);
        let hwnd = overlay.surface.as_ref().unwrap().hwnd;
        assert_ne!(IsWindowVisible(hwnd), 0);
        assert_eq!(
            GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT,
            0
        );
        assert_ne!(GetForegroundWindow(), hwnd);
        if !former.is_null() && GetForegroundWindow() != former {
            assert_ne!(GetForegroundWindow(), tray.data.hWnd);
        }
        let message = MSG {
            hwnd: tray.data.hWnd,
            message: WM_HOTKEY,
            wParam: HOTKEY as usize,
            ..Default::default()
        };
        if overlay.registered {
            assert!(overlay.message(&message, &tray));
        } else {
            overlay.action(SHOW, &tray);
        }
        assert!(overlay.surface.is_none());
        assert_eq!(IsWindow(hwnd), 0);
        drop(overlay);
        if reserved {
            assert_ne!(
                RegisterHotKey(
                    tray.data.hWnd,
                    91,
                    MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                    b'O' as u32
                ),
                0
            );
            UnregisterHotKey(tray.data.hWnd, 91);
        }
    }
}
