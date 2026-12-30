//! Explicit, local YouTube sign-in. No browser path or credentials come from HTTP.
mod browsers;
use super::{
    FORMAT, Issue, Track, diagnostics, helpers::Tool, http, parse_track, run_extractor, string,
    tool,
};
use crate::{i18n::text, store::url_key};
pub(crate) use browsers::sources;
use std::{path::PathBuf, time::Duration};
use tokio::time::timeout;

pub(crate) enum Source {
    Guest,
    Browser(String),
    Export(PathBuf),
}

pub(crate) fn watch_url(page: &str) -> Option<String> {
    // Discard all playlist, redirect and tracking parameters before sign-in.
    let key = url_key(page);
    let id = key.strip_prefix("yt:")?;
    http(page).then(|| format!("https://www.youtube.com/watch?v={id}"))
}

impl Source {
    pub(crate) async fn choose(name: &str) -> Result<Option<Self>, &'static str> {
        if name == "file" {
            return tokio::task::spawn_blocking(pick_export)
                .await
                .ok()
                .and_then(Result::ok)
                .map(|path| path.map(Self::Export))
                .ok_or_else(|| {
                    text(
                        "Не удалось открыть окно выбора файла",
                        "Could not open the file picker",
                    )
                });
        }
        browsers::select(name)
            .await
            .map(|arg| Some(Self::Browser(arg)))
    }

    pub(crate) async fn resolve(&self, page: &str, proxy: &str) -> Result<Track, &'static str> {
        let url = watch_url(page).ok_or_else(|| {
            text(
                "Нужна ссылка на видео YouTube",
                "A YouTube video link is required",
            )
        })?;
        // Never use a program from PATH with the user's browser session.
        let executable = tool("yt-dlp");
        if !executable.is_absolute() {
            return Err(text(
                "Нужен встроенный yt-dlp из папки tools",
                "The bundled yt-dlp in tools is required",
            ));
        }
        let jar;
        let mut options = vec![
            "--no-plugin-dirs",
            "--use-extractors",
            "youtube",
            "--no-playlist",
            "-f",
            FORMAT,
        ];
        match self {
            Self::Guest => options.extend([
                "--no-cookies",
                "--no-cookies-from-browser",
                "--retries",
                "0",
                "--extractor-retries",
                "0",
            ]),
            Self::Browser(browser) => options.extend(["--cookies-from-browser", browser.as_str()]),
            Self::Export(path) => {
                let path = path.clone();
                jar = tokio::task::spawn_blocking(move || export_copy(path))
                    .await
                    .map_err(|_| file_access())??;
                options.extend(["--cookies", jar.path().to_str().ok_or_else(file_access)?]);
            }
        }
        // The helper may include local paths or credential diagnostics in errors.
        // Only fixed messages may reach the panel, log or request history.
        let output = timeout(
            Duration::from_secs(22),
            run_extractor(&url, proxy, &options, executable),
        )
        .await
        .map_err(|_| text("YouTube не ответил вовремя", "YouTube timed out"))?
        .map_err(|err| {
            err.downcast_ref::<Issue>()
                .copied()
                .unwrap_or(Issue::Dependency(Tool::YtDlp))
                .message()
        })?;
        if !output.status.success() {
            return Err(failure(&String::from_utf8_lossy(&output.stderr), self));
        }
        let info = serde_json::from_slice(&output.stdout).map_err(|_| {
            text(
                "Не удалось проверить ответ YouTube",
                "Could not verify the YouTube response",
            )
        })?;
        checked_track(&info, &url, proxy).ok_or_else(|| {
            text(
                "YouTube не предоставил доступный поток для этого трека",
                "YouTube did not provide an accessible stream for this track",
            )
        })
    }
}

// Treat helper output as private. Neither a path, URL nor a credential
// fragment may leave this boundary, even if a warning precedes the error.
fn failure(stderr: &str, source: &Source) -> &'static str {
    let browser = matches!(source, Source::Browser(_));
    let guest = matches!(source, Source::Guest);
    let details = stderr.to_ascii_lowercase();
    let issue = Issue::classify(&diagnostics::detail(stderr));
    let has = |needles: &[&str]| needles.iter().any(|needle| details.contains(needle));
    // Do not mistake unrelated profile warnings for a network or rights failure.
    if matches!(issue, Issue::Restricted | Issue::Missing) {
        return text(
            "Видео недоступно для воспроизведения в Luma. Проверьте его на YouTube.",
            "This video is unavailable in Luma. Check it on YouTube.",
        );
    }
    if !matches!(issue, Issue::Login | Issue::Unknown) {
        return issue.message();
    }
    if !guest
        && has(&[
            "cookies are no longer valid",
            "cookies have expired",
            "cookies expired",
        ])
    {
        expired_session()
    } else if browser
        && has(&[
            "failed to decrypt",
            "could not decrypt",
            "dpapi",
            "app-bound",
            "app bound",
            "unsupported cookie version",
            "cookie version v20",
            "v20 cookies",
        ])
    {
        text(
            "Браузер или Windows защищает сеанс. Luma не может его использовать.",
            "Your browser or Windows protects this session. Luma cannot use it.",
        )
    } else if browser
        && has(&[
            "database is locked",
            "could not copy",
            "being used by another process",
            "winerror 32",
        ])
    {
        text(
            "Профиль занят или недоступен. Закройте браузер и повторите проверку.",
            "The profile is busy or unavailable. Close the browser and retry.",
        )
    } else if browser
        && has(&["could not find", "no such file", "cannot find the file"])
        && has(&["cookies database", "cookie database", "profile"])
    {
        text(
            "Сеанс в профиле не найден. Проверьте вход на YouTube в выбранном браузере.",
            "No session was found in the profile. Check your YouTube sign-in in the selected browser.",
        )
    } else if !guest && has(&["permission denied", "access is denied", "winerror 5"]) {
        text(
            "Нет доступа к сеансу. Выберите другой способ входа.",
            "Access to the session was denied. Choose another sign-in method.",
        )
    } else if browser
        && has(&[
            "unsupported browser",
            "invalid cookies-from-browser",
            "does not support profiles",
        ])
    {
        text(
            "Встроенный yt-dlp не поддерживает этот браузер. Выберите другой способ.",
            "The bundled yt-dlp does not support this browser. Choose another method.",
        )
    } else if issue == Issue::Login {
        if guest {
            return text(
                "YouTube по-прежнему требует вход. Очередь сохранена. Можно пропустить трек.",
                "YouTube still requires sign-in. Your queue is unchanged. You can skip this track.",
            );
        }
        text(
            "Вход не подтверждён. YouTube снова просит войти. Проверьте видео на сайте.",
            "Sign-in unconfirmed. YouTube still requires sign-in. Check the video on the website.",
        )
    } else if guest {
        text(
            "Не удалось открыть трек без аккаунта. Проверьте видео на YouTube.",
            "Could not open this track without an account. Check the video on YouTube.",
        )
    } else if browser {
        text(
            "Не удалось подтвердить вход через браузер. Проверьте видео на сайте или выберите другой способ.",
            "Browser sign-in could not be confirmed. Check the video on the site or choose another method.",
        )
    } else {
        text(
            "YouTube не принял файл сеанса. Проверьте вход и срок действия файла.",
            "YouTube did not accept the session file. Check your login and the file's validity.",
        )
    }
}

// A clip is optional. Use only a bounded guest lookup for the exact public
// recording, with the same header and rights checks as an explicit lookup.
pub(crate) async fn guest_clip(track: &Track) -> Option<super::Stream> {
    let url = watch_url(string(&track.meta, "url"))?;
    let options = ["--no-playlist", "--playlist-items", "1", "-f", FORMAT];
    let info = timeout(
        Duration::from_secs(6),
        super::extract(&url, &track.proxy, &options),
    )
    .await
    .ok()?
    .ok()?;
    checked_track(&info, &url, &track.proxy)?.video
}

fn checked_track(info: &serde_json::Value, url: &str, proxy: &str) -> Option<Track> {
    if watch_url(string(info, "webpage_url")).as_deref() != Some(url)
        || !matches!(string(info, "availability"), "public" | "unlisted")
        || info["is_drm"] == true
        || info["has_drm"] == true
    {
        return None;
    }
    let mut track = parse_track(info, proxy).ok()?;
    // Signed URLs are sufficient. Never forward a browser's headers to
    // the decoder, secondary downloader or the OBS clip endpoint.
    track.secondary = None;
    for stream in std::iter::once(&mut track.audio).chain(&mut track.video) {
        stream.headers = stream
            .headers
            .lines()
            .filter(|line| {
                line.split_once(':').is_some_and(|(k, _)| {
                    matches!(
                        k.to_ascii_lowercase().as_str(),
                        "user-agent"
                            | "accept"
                            | "accept-language"
                            | "accept-encoding"
                            | "sec-fetch-mode"
                    )
                })
            })
            .map(|line| format!("{line}\r\n"))
            .collect();
    }
    Some(track)
}

fn file_access() -> &'static str {
    text(
        "Не удалось открыть файл сеанса. Проверьте доступ к файлу.",
        "Could not open the session file. Check file access.",
    )
}

fn expired_session() -> &'static str {
    text(
        "Сеанс истёк или больше не действует. Войдите на YouTube заново.",
        "The session expired or is no longer valid. Sign in to YouTube again.",
    )
}

fn invalid_file() -> &'static str {
    text(
        "Файл не подходит. Нужен cookies.txt в формате Netscape только для youtube.com.",
        "Invalid file. Choose a Netscape cookies.txt file limited to youtube.com.",
    )
}

// yt-dlp writes its jar back on exit. Give it a short-lived private working
// copy, never the original export. Reject full browser exports.
fn export_copy(path: PathBuf) -> Result<tempfile::NamedTempFile, &'static str> {
    use std::io::{Read, Write};
    const LIMIT: u64 = 256 * 1024;
    let file = std::fs::File::open(path).map_err(|_| file_access())?;
    if !file.metadata().map_err(|_| file_access())?.is_file() {
        return Err(invalid_file());
    }
    let mut data = String::new();
    if file
        .take(LIMIT + 1)
        .read_to_string(&mut data)
        .map_err(|_| invalid_file())? as u64
        > LIMIT
    {
        return Err(invalid_file());
    }
    let mut lines = data.trim_start_matches('\u{feff}').lines();
    if !matches!(
        lines.next(),
        Some("# Netscape HTTP Cookie File" | "# HTTP Cookie File")
    ) {
        return Err(invalid_file());
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut unexpired = false;
    let mut rows = Vec::new();
    for line in lines {
        let row = line.strip_prefix("#HttpOnly_").unwrap_or(line);
        if row.starts_with('#') || row.trim().is_empty() {
            continue;
        }
        let fields: Vec<_> = row.split('\t').collect();
        let [host, subdomains, path, secure, expires, name, _] = fields.as_slice() else {
            return Err(invalid_file());
        };
        let domain = host.strip_prefix('.').unwrap_or(host);
        if !(domain == "youtube.com" || domain.ends_with(".youtube.com"))
            || domain
                .split('.')
                .any(|s| s.is_empty() || !s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
            || !matches!(*subdomains, "TRUE" | "FALSE")
            || !matches!(*secure, "TRUE" | "FALSE")
            || !path.starts_with('/')
            || name.is_empty()
            || row.contains(['\r', '\0'])
        {
            return Err(invalid_file());
        }
        // Session-only cookies have zero or no expiry. A future date alone
        // does not prove that the account is signed in.
        let expiry = if expires.is_empty() {
            0
        } else {
            expires.parse::<u64>().map_err(|_| invalid_file())?
        };
        unexpired |= expiry == 0 || expiry > now;
        rows.push(line);
    }
    if rows.is_empty() {
        return Err(invalid_file());
    }
    if !unexpired {
        return Err(expired_session());
    }
    let mut file = tempfile::NamedTempFile::new().map_err(|_| file_access())?;
    file.write_all(b"# Netscape HTTP Cookie File\r\n")
        .map_err(|_| file_access())?;
    for row in rows {
        write!(file, "{row}\r\n").map_err(|_| file_access())?;
    }
    Ok(file)
}

#[cfg(windows)]
fn pick_export() -> Result<Option<PathBuf>, ()> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::{Win32::UI::Controls::Dialogs::*, core::w};
    let mut buffer = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrTitle: w!("Luma · YouTube · cookies.txt"),
        lpstrFilter: w!("cookies.txt (*.txt)\0*.txt\0"),
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_EXPLORER,
        ..Default::default()
    };
    // All pointers remain valid for the duration of this synchronous call.
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return if unsafe { CommDlgExtendedError() } == 0 {
            Ok(None)
        } else {
            Err(())
        };
    }
    let len = buffer.iter().position(|&n| n == 0).ok_or(())?;
    Ok(Some(OsString::from_wide(&buffer[..len]).into()))
}

#[cfg(not(windows))]
fn pick_export() -> Result<Option<PathBuf>, ()> {
    Err(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn youtube_signin_reports_fixed_distinct_failures_without_raw_diagnostics() {
        let errors = [
            "ERROR: Could not copy Chrome cookie database",
            "could not find chromium cookies database in",
            "Failed to decrypt with DPAPI",
            "Sign in to confirm you’re not a bot",
            "HTTP Error 429: Too many requests",
            "Network is unreachable",
            "Private video",
            "Permission denied",
            "Unsupported browser specified for cookies",
            "Unclassified error",
        ];
        let browser = Source::Browser("test".into());
        let mut messages = std::collections::HashSet::new();
        for error in errors {
            let raw = format!(
                "WARNING: {}\nERROR: {error} C:\\secret\\test?token=private",
                "ignore".repeat(90)
            );
            let message = failure(&raw, &browser);
            assert!(
                !message.contains("secret")
                    && !message.contains("token")
                    && !message.contains("ignore")
            );
            assert!(messages.insert(message), "{error}");
        }
        let file = Source::Export(PathBuf::new());
        assert_ne!(failure("unknown", &file), failure("unknown", &browser));
        assert_ne!(
            failure("unknown", &Source::Guest),
            failure("unknown", &file)
        );
        assert_eq!(
            failure(
                "Sign in to confirm you're not a bot. private-marker",
                &Source::Guest
            ),
            text(
                "YouTube по-прежнему требует вход. Очередь сохранена. Можно пропустить трек.",
                "YouTube still requires sign-in. Your queue is unchanged. You can skip this track.",
            )
        );
    }

    #[test]
    fn youtube_signin_distinguishes_private_warnings_from_the_final_error() {
        let browser = Source::Browser("test".into());
        let file = Source::Export(PathBuf::new());
        let warning = "WARNING: failed to decrypt a cookie with DPAPI C:\\private\\test";
        let expired = "WARNING: The provided YouTube account cookies are no longer valid";
        let login = "ERROR: [youtube] Sign in to confirm you're not a bot";
        assert_eq!(
            failure(&format!("{warning}\n{login}"), &browser),
            failure("ERROR: App-Bound Encryption", &browser)
        );
        assert_ne!(
            failure(&format!("{warning}\n{login}"), &file),
            failure(warning, &browser)
        );
        for source in [&file, &browser] {
            let refusal = format!("{expired}\n{login}");
            assert_eq!(failure(&refusal, source), expired_session());
            assert_ne!(failure(login, source), expired_session());
            for terminal in ["Network is unreachable", "Private video", "HTTP Error 429"] {
                let result = failure(&format!("{warning}\n{expired}\nERROR: {terminal}"), source);
                assert_eq!(result, failure(terminal, source));
                assert!(!result.contains("private"));
            }
        }
        assert_ne!(
            failure(&format!("{expired}\n{login}"), &Source::Guest),
            expired_session()
        );
    }

    #[test]
    fn youtube_signin_validates_session_rows_before_creating_a_working_copy() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("not-a-real-session.txt");
        assert_eq!(export_copy(file.clone()).unwrap_err(), file_access());
        let check = |row: &str| {
            std::fs::write(
                &file,
                format!("\u{feff}# Netscape HTTP Cookie File\r\n{row}\r\n"),
            )
            .unwrap();
            export_copy(file.clone())
        };
        let row = ".youtube.com\tTRUE\t/\tTRUE\t0\tTEST\tfake";
        let old = row.replace("\t0\t", "\t1\t");
        assert_eq!(check(&old).unwrap_err(), expired_session());
        for valid in [
            format!("#HttpOnly_{row}"),
            format!("{old}\r\n{row}"),
            row.replace("\t0\t", "\t\t"),
            row.replace(".youtube.com\tTRUE", "www.youtube.com\tFALSE"),
        ] {
            assert!(check(&valid).is_ok());
        }
        for malformed in [
            row.replace(".youtube", "..youtube"),
            row.replace(".youtube", "bad@.youtube"),
            row.replace("TRUE", "incorrect"),
            row.replace("\t/\t", "\trelative\t"),
            row.replace("\t0\t", "\tinvalid\t"),
            row.replace("\tTEST\t", "\t\t"),
            format!("{row}\textra"),
            format!("{row}\r\n#HttpOnly_.example.test\tTRUE\t/\tTRUE\t0\tTEST\tfake"),
        ] {
            assert_eq!(check(&malformed).unwrap_err(), invalid_file());
        }
    }

    #[tokio::test]
    async fn youtube_signin_only_accepts_browser_names_and_canonical_videos() {
        for name in [
            "guest",
            "firefox:Other",
            "C:\\profile",
            "edge --proxy",
            "",
            "--help",
        ] {
            assert!(Source::choose(name).await.is_err());
        }
        let canonical = "https://www.youtube.com/watch?v=abcdefghijk";
        for page in [
            canonical,
            "https://youtu.be/abcdefghijk?list=x",
            "https://music.youtube.com/watch?v=abcdefghijk&x=1",
        ] {
            assert_eq!(watch_url(page).as_deref(), Some(canonical));
        }
        for page in [
            "https://www.youtube.com/redirect?q=https://example.com",
            "https://youtube.com.example.org/watch?v=abcdefghijk",
            "https://user@youtube.com/watch?v=abcdefghijk",
            "https://www.youtube.com:9999/watch?v=abcdefghijk",
            "https://youtu.be/abc",
            "yt:abcdefghijk",
            "ytsearch1:abc",
            "https://soundcloud.com/abcdefghijk",
        ] {
            assert!(watch_url(page).is_none(), "{page}");
        }
    }

    #[test]
    fn youtube_signin_only_uses_private_short_lived_copy_of_youtube_export() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("test.txt");
        let data =
            "# Netscape HTTP Cookie File\n#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t0\tTEST\tfake\n";
        std::fs::write(&original, data).unwrap();
        let jar = export_copy(original.clone()).unwrap();
        let copy = jar.path().to_owned();
        assert!(
            std::fs::read_to_string(&copy)
                .unwrap()
                .contains("#HttpOnly_.youtube.com")
        );
        drop(jar);
        assert!(!copy.exists());
        assert_eq!(std::fs::read_to_string(&original).unwrap(), data);
        for extra in [
            "evil-youtube.com",
            "youtube.com.invalid",
            "google.com",
            "example.org",
        ] {
            std::fs::write(
                &original,
                format!("{data}{extra}\tTRUE\t/\tTRUE\t0\tOTHER\tfake\n"),
            )
            .unwrap();
            assert_eq!(export_copy(original.clone()).unwrap_err(), invalid_file());
        }
        for invalid in [
            "# HTTP Cookie File\n",
            "[]",
            "# HTTP Cookie File\n.youtube.com\tTEST",
            &"X".repeat(262145),
        ] {
            std::fs::write(&original, invalid).unwrap();
            assert_eq!(export_copy(original.clone()).unwrap_err(), invalid_file());
        }
    }

    #[test]
    fn youtube_signin_discards_sensitive_fields_and_non_public_results() {
        let url = "https://www.youtube.com/watch?v=abcdefghijk";
        let mut info = json!({"availability":"public","webpage_url":url,"cookies":"fake-secret",
            "title":"Test", "http_headers":{"Cookie":"fake-secret","Authorization":"fake-secret","User-Agent":"test"},
            "requested_formats":[{"url":"https://example.test/a","acodec":"aac"},
                {"url":"https://example.test/v","vcodec":"avc1","http_headers":{"coOKIE":"fake-secret"}}]});
        let t = checked_track(&info, url, "").unwrap();
        assert_eq!(t.audio.headers, "User-Agent: test\r\n");
        assert!(t.video.unwrap().headers.is_empty());
        assert!(!t.meta.to_string().contains("fake-secret"));
        assert!(checked_track(&info, "https://www.youtube.com/watch?v=12345678901", "").is_none());
        info["availability"] = json!("private");
        assert!(checked_track(&info, url, "").is_none());
    }
}
