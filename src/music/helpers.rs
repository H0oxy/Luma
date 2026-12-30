//! One background pass over the tools next to this executable. Never probe PATH.
//! A probe is advisory. Only an actual failed operation can show a hint.
use crate::i18n::text;
use std::{path::Path, process::Stdio, sync::OnceLock, time::Duration};
use tokio::time::{sleep, timeout};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Tool {
    Ffmpeg,
    Deno,
    YtDlp,
    Ffprobe,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Status {
    Missing,
    Broken,
    Incompatible,
    TimedOut,
    Ready,
}

const TOOLS: [Tool; 4] = [Tool::Ffmpeg, Tool::Deno, Tool::YtDlp, Tool::Ffprobe];
type Checks = [OnceLock<Status>; TOOLS.len()];
static CHECKS: Checks = [const { OnceLock::new() }; TOOLS.len()];

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Self::Ffmpeg => "ffmpeg",
            Self::Ffprobe => "ffprobe",
            Self::Deno => "deno",
            Self::YtDlp => "yt-dlp",
        }
    }

    fn args(self) -> &'static [&'static str] {
        match self {
            Self::Deno => &["--version"],
            Self::YtDlp => &[
                "--ignore-config",
                "--no-plugin-dirs",
                "--no-update",
                "--no-cache-dir",
                "--no-cookies",
                "--no-cookies-from-browser",
                "--version",
            ],
            Self::Ffprobe => &["-version"],
            // 16 silent samples, no files, network, audio device or worker pool.
            Self::Ffmpeg => &[
                "-nostdin",
                "-nostats",
                "-filter_threads",
                "1",
                "-threads",
                "1",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=8000:cl=mono:d=0.002",
                "-frames:a",
                "1",
                "-f",
                "s16le",
                "pipe:1",
            ],
        }
    }

    fn inspect(self, out: &[u8], err: &[u8]) -> Status {
        let version = if self == Self::Ffmpeg { err } else { out };
        let Ok(line) =
            std::str::from_utf8(version.split(|&v| v == b'\n').next().unwrap_or_default())
        else {
            return Status::Broken;
        };
        let version = line.trim();
        let valid = match self {
            Self::Ffmpeg => version.starts_with("ffmpeg version ") && out == [0u8; 32],
            Self::Ffprobe => version.starts_with("ffprobe version "),
            Self::YtDlp => {
                version.len() == 10
                    && version.split('.').count() == 3
                    && version.split('.').all(|n| n.parse::<u16>().is_ok())
            }
            Self::Deno => {
                let mut fields = version.split_ascii_whitespace();
                let mut parts = fields.nth(1).unwrap_or_default().split('.');
                let mut part = || parts.next()?.parse::<u16>().ok();
                let (Some(major), Some(minor), Some(_patch)) = (part(), part(), part()) else {
                    return Status::Broken;
                };
                if !version.starts_with("deno ") {
                    return Status::Broken;
                }
                // Minimum declared by DenoJsRuntime in yt-dlp 2026.12.12.
                if (major, minor) < (2, 3) {
                    return Status::Incompatible;
                }
                true
            }
        };
        if valid { Status::Ready } else { Status::Broken }
    }

    pub(crate) fn failed_probe(self) -> bool {
        matches!(
            CHECKS[self as usize].get(),
            Some(Status::Broken | Status::Incompatible)
        )
    }

    pub(crate) fn hint(self) -> &'static str {
        self.message(CHECKS[self as usize].get().copied())
    }

    fn message(self, status: Option<Status>) -> &'static str {
        match (self, status) {
            (Self::Deno, Some(Status::Incompatible)) => text(
                "Для этого источника нужен Deno 2.3 или новее. Восстановите папку tools из архива Luma.",
                "This source requires Deno 2.3 or later. Restore the tools folder from the Luma archive.",
            ),
            (Self::Deno, _) => text(
                "Для этого источника нужен Deno. Восстановите папку tools из архива Luma.",
                "This source needs Deno. Restore the tools folder from the Luma archive.",
            ),
            (Self::Ffmpeg, Some(Status::Missing)) => text(
                "В папке tools нет FFmpeg. Восстановите её из архива Luma.",
                "FFmpeg is missing from tools. Restore the folder from the Luma archive.",
            ),
            (Self::Ffmpeg, _) => text(
                "Не удалось запустить FFmpeg. Восстановите папку tools из архива Luma.",
                "Could not start FFmpeg. Restore the tools folder from the Luma archive.",
            ),
            (Self::Ffprobe, _) => text(
                "Для этой операции нужен ffprobe. В этой сборке он не поставляется.",
                "This operation requires ffprobe. It is not bundled with this build.",
            ),
            (Self::YtDlp, Some(Status::Missing)) => text(
                "В папке tools нет yt-dlp. Восстановите её из архива Luma.",
                "yt-dlp is missing from tools. Restore the folder from the Luma archive.",
            ),
            (Self::YtDlp, _) => text(
                "Не удалось запустить yt-dlp. Восстановите папку tools из архива Luma.",
                "Could not start yt-dlp. Restore the tools folder from the Luma archive.",
            ),
        }
    }
}

async fn check(dir: &Path, tool: Tool) -> Status {
    let path = dir.join(format!("{}{}", tool.name(), std::env::consts::EXE_SUFFIX));
    match tokio::fs::symlink_metadata(&path).await {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Status::Missing,
        Ok(meta) if meta.is_file() && meta.len() >= 1024 => (),
        _ => return Status::Broken,
    }
    let mut cmd = super::program(path);
    cmd.current_dir(dir)
        .env("DENO_NO_UPDATE_CHECK", "1")
        .args(tool.args());
    #[cfg(windows)]
    cmd.creation_flags(
        0x08000000 | windows_sys::Win32::System::Threading::BELOW_NORMAL_PRIORITY_CLASS,
    );
    // Command::output starts the process synchronously. A cold Windows
    // launch can block the panel's runtime worker before the first await.
    let run = async move {
        let child = tokio::task::spawn_blocking(move || {
            cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
        })
        .await??;
        child.wait_with_output().await
    };
    match timeout(Duration::from_secs(5), run).await {
        Ok(Ok(out)) if out.status.success() => tool.inspect(&out.stdout, &out.stderr),
        Err(_) => Status::TimedOut,
        _ => Status::Broken,
    }
}

async fn scan(dir: &Path, checks: &Checks) {
    if !dir.is_absolute()
        || !tokio::fs::symlink_metadata(dir)
            .await
            .is_ok_and(|meta| meta.is_dir())
    {
        for slot in checks {
            let _ = slot.set(Status::Missing);
        }
        return;
    }
    for tool in TOOLS {
        let slot = &checks[tool as usize];
        if slot.get().is_none() {
            let _ = slot.set(check(dir, tool).await);
        }
    }
}

pub(crate) async fn startup() {
    sleep(Duration::from_millis(1500)).await;
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        scan(&parent.join("tools"), &CHECKS).await;
    }
}

#[cfg(test)]
mod tests;
