//! Classify private yt-dlp diagnostics before they reach a notice, history or log.
use super::{Unavailable, YoutubeVerification, connection_message, helpers::Tool};
use crate::i18n::text;
use std::process::{Output, Stdio};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
};

const LIMIT: usize = 16 * 1024;

// Keep draining the pipe even when verbose warnings exceed the limit. The
// terminal ERROR normally follows the warnings. Never expose an unknown line.
async fn tail(mut pipe: impl AsyncRead + Unpin, youtube: bool) -> std::io::Result<(Vec<u8>, bool)> {
    let mut response = super::youtube_budget::ResponseLog::default();
    let mut buffer = Vec::with_capacity(LIMIT);
    let mut scanned: usize = 0;
    let mut chunk = [0; 4096];
    loop {
        let n = pipe.read(&mut chunk).await?;
        if n == 0 {
            if youtube && scanned < buffer.len() {
                response.inspect(&String::from_utf8_lossy(&buffer[scanned..]));
            }
            return Ok((buffer, response.throttled()));
        }
        let discard = (buffer.len() + n).saturating_sub(LIMIT);
        if discard > 0 {
            buffer.drain(..discard);
            scanned = scanned.saturating_sub(discard);
        }
        let offset = buffer.len();
        buffer.extend_from_slice(&chunk[..n]);
        // A click can cancel the extractor before exit. Consume complete lines
        // now, keeping the partial status or header in the same bounded tail.
        if youtube && let Some(last) = chunk[..n].iter().rposition(|b| *b == b'\n') {
            let end = offset + last + 1;
            response.inspect(&String::from_utf8_lossy(&buffer[scanned..end]));
            scanned = end;
        }
    }
}

pub(super) async fn run(cmd: &mut Command, youtube: bool) -> std::io::Result<(Output, bool)> {
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let stderr = child.stderr.take().expect("piped stderr");
    let (mut output, (details, limited)) =
        tokio::try_join!(child.wait_with_output(), tail(stderr, youtube))?;
    output.stderr = details;
    Ok((output, limited))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Issue {
    Network,
    StartTimeout,
    YoutubeStartTimeout,
    Proxy,
    ProxyAuth,
    YoutubeAudioTimeout,
    YoutubeAudioTls,
    YoutubeAudioWaiting,
    YoutubeAudioRejected,
    Certificate,
    Login,
    Restricted,
    Missing,
    RateLimit,
    Busy,
    Format,
    Dependency(Tool),
    Unknown,
}

impl Issue {
    pub(crate) fn youtube_audio(error: &anyhow::Error) -> Option<Self> {
        error.downcast_ref::<Self>().copied().filter(|issue| {
            matches!(
                issue,
                Self::YoutubeAudioTimeout
                    | Self::YoutubeStartTimeout
                    | Self::YoutubeAudioTls
                    | Self::YoutubeAudioWaiting
                    | Self::YoutubeAudioRejected
            )
        })
    }

    // A cached failed probe can explain a failed operation without a known
    // diagnostic. It never vetoes a successful operation or a PATH fallback.
    pub(super) fn unknown() -> Self {
        if Tool::YtDlp.failed_probe() {
            Self::Dependency(Tool::YtDlp)
        } else {
            Self::Unknown
        }
    }

    pub(super) fn classify(lower: &str) -> Self {
        let has = |needles: &[&str]| needles.iter().any(|key| lower.contains(key));
        if has(&[
            "407 proxy",
            "http error 407",
            "proxy authentication required",
            "tunnel connection failed: 407",
        ]) {
            Self::ProxyAuth
        } else if has(&[
            "proxyerror",
            "proxy error",
            "connect to proxy",
            "proxy connection",
            "proxy scheme",
            "tunnel connection failed",
            "unsupported proxy",
        ]) {
            Self::Proxy
        } else if has(&[
            "certificate_verify_failed",
            "certificate verify failed",
            "sslcertverificationerror",
        ]) {
            Self::Certificate
        } else if has(&[
            "no supported javascript runtime",
            "no javascript runtime",
            "deno is not installed",
            "deno not found",
            "could not find deno",
            "deno version is too old",
        ]) {
            Self::Dependency(Tool::Deno)
        } else if has(&[
            "ffprobe/ffmpeg",
            "ffmpeg/ffprobe",
            "ffmpeg not found",
            "ffmpeg is not installed",
            "ffmpeg could not be found",
        ]) {
            Self::Dependency(Tool::Ffmpeg)
        } else if has(&[
            "ffprobe not found",
            "ffprobe is not installed",
            "ffprobe could not be found",
        ]) {
            Self::Dependency(Tool::Ffprobe)
        } else if has(&[
            "failed to load python",
            "failed to execute script",
            "no module named",
            "could not load pyinstaller",
        ]) {
            Self::Dependency(Tool::YtDlp)
        } else if has(&["http error 429", "too many requests"]) {
            Self::RateLimit
        } else if has(&[
            "private video",
            "private track",
            "members-only",
            "members only",
            "not available in your country",
            "age-restricted",
            "confirm your age",
            "copyright",
            "subscriber-only",
        ]) {
            Self::Restricted
        } else if has(&[
            "sign in",
            "not a bot",
            "login required",
            "log in to",
            "cookies are no longer valid",
            "cookies have expired",
            "http error 401",
        ]) {
            Self::Login
        } else if connection_message(lower)
            || has(&[
                "connection broken",
                "unable to connect",
                "failed to establish a new connection",
            ])
        {
            Self::Network
        } else if has(&[
            "requested format is not available",
            "no video formats",
            "no formats found",
        ]) {
            Self::Format
        } else if has(&["http error 403", "403 forbidden", "access denied"]) {
            Self::Restricted
        } else if has(&[
            "video unavailable",
            "video is unavailable",
            "track unavailable",
            "http error 404",
            "has been removed",
            "no longer available",
        ]) {
            Self::Missing
        } else if lower.contains("unable to download webpage") {
            Self::Network
        } else {
            Self::unknown()
        }
    }

    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::StartTimeout => text(
                "Не удалось дождаться звука за отведённое время. Проверьте подключение и прокси.",
                "Playback did not start in time. Check your connection and proxy.",
            ),
            Self::Network => text(
                "Нет связи с источником. Проверьте подключение к интернету.",
                "Cannot reach the source. Check your internet connection.",
            ),
            Self::Proxy => text(
                "Не удалось подключиться через прокси. Нажмите «Проверить» в настройках прокси.",
                "Could not connect through the proxy. Use Check in proxy settings.",
            ),
            Self::ProxyAuth => text(
                "Прокси отклонил логин или пароль (407). Проверьте их в настройках.",
                "Proxy authentication failed (407). Check your proxy credentials in settings.",
            ),
            Self::YoutubeAudioTimeout => text(
                "Данные трека получены. Аудиосервер YouTube (googlevideo.com) не ответил через прокси вовремя.",
                "Track details loaded. The YouTube audio server (googlevideo.com) did not respond through the proxy in time.",
            ),
            Self::YoutubeAudioTls => text(
                "Данные трека получены. Соединение TLS с аудиосервером YouTube (googlevideo.com) через прокси прервалось.",
                "Track details loaded. The TLS connection to the YouTube audio server (googlevideo.com) through the proxy was interrupted.",
            ),
            Self::YoutubeAudioWaiting | Self::YoutubeStartTimeout => text(
                "Данные трека получены. Время ожидания звука YouTube через прокси истекло.",
                "Track details loaded. No YouTube audio arrived through the proxy before the deadline.",
            ),
            Self::YoutubeAudioRejected => text(
                "Прокси или аудиосервер YouTube отклонил запрос (4xx). Нажмите «Проверить» в настройках прокси, чтобы проверить авторизацию.",
                "The proxy or the YouTube audio server rejected the request (4xx). Use Check in proxy settings to test proxy authentication.",
            ),
            Self::Certificate => text(
                "Не удалось проверить сертификат соединения. Проверьте дату и настройки прокси.",
                "Could not verify the connection certificate. Check the date and proxy settings.",
            ),
            Self::Login => text(
                "Источник требует вход. Откройте запись на сайте и проверьте доступ.",
                "The source requires sign-in. Open the recording on its site and check access.",
            ),
            Self::Restricted => text(
                "Источник ограничил доступ к записи. Проверьте её на сайте.",
                "The source restricts access to this recording. Check it on the site.",
            ),
            Self::Missing => text(
                "Запись недоступна. Проверьте ссылку на сайте источника.",
                "This recording is unavailable. Check the link on the source site.",
            ),
            Self::RateLimit => text(
                "Источник временно ограничил запросы. Повторите позже.",
                "The source is limiting requests. Try again later.",
            ),
            Self::Busy => text(
                "Очередь запросов заполнена. Повторите позже.",
                "The lookup queue is full. Try again later.",
            ),
            Self::Format => text(
                "Источник не предоставил подходящий формат записи.",
                "The source did not offer a suitable format.",
            ),
            Self::Dependency(tool) => tool.hint(),
            Self::Unknown => text(
                "Не удалось получить данные о записи. Проверьте ссылку и повторите позже.",
                "Could not retrieve the recording details. Check the link and try again later.",
            ),
        }
    }
}

impl std::fmt::Display for Issue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}
impl std::error::Error for Issue {}

// A shared local failure also affects the second catalogue. Never cache it
// as a rights block or consume a personal playlist while it persists.
pub(crate) fn setup_failure(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<Issue>(),
        Some(
            Issue::ProxyAuth
                | Issue::Proxy
                | Issue::Certificate
                | Issue::Dependency(Tool::Ffmpeg | Tool::YtDlp)
        )
    )
}

pub(super) fn detail(stderr: &str) -> String {
    let line = stderr
        .lines()
        .rev()
        .find(|line| line.trim_start().starts_with("ERROR:"))
        .unwrap_or(stderr);
    line.to_ascii_lowercase()
}

pub(crate) fn extraction_error(stderr: &str) -> anyhow::Error {
    let lower = detail(stderr);
    if lower.contains("[youtube]") {
        if lower.contains("sign in to confirm") && lower.contains("not a bot") {
            return YoutubeVerification.into();
        }
        let claim = lower.split_once("blocked due to the claimed content by ");
        if claim.is_some()
            || lower.contains("on copyright grounds")
            || lower.contains("due to a copyright claim")
        {
            // Keep recognized public labels only. Never copy a helper-supplied suffix.
            let suffix = match claim.map(|(_, v)| v.trim().trim_end_matches('.')) {
                Some("wmg") => " (WMG)",
                Some("umg") => " (UMG)",
                Some("sme") => " (SME)",
                _ => "",
            };
            return Unavailable(crate::tr!(
                "YouTube заблокировал видео по требованию правообладателя{suffix}",
                "YouTube blocked this video at the request of the copyright holder{suffix}"
            ))
            .into();
        }
    }
    Issue::classify(&lower).into()
}

#[cfg(test)]
mod tests;
