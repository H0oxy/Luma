use super::*;
use std::time::Instant;

#[derive(Default)]
pub(super) struct Load {
    limit: usize,
    successes: usize,
    sample: Option<(Instant, u64, u64)>,
    cool_until: Option<Instant>,
}

impl Load {
    pub fn limit(&mut self) -> usize {
        if self.limit == 0 {
            self.limit = 2;
        }
        if self
            .sample
            .is_none_or(|(t, ..)| t.elapsed() >= Duration::from_secs(1))
        {
            if let Some((idle, total, memory)) = resources() {
                let previous = self.sample.replace((Instant::now(), idle, total));
                let free = previous.and_then(|(_, i, t)| {
                    (idle.saturating_sub(i) * 100).checked_div(total.saturating_sub(t))
                });
                self.adjust(memory, free);
            } else {
                self.slow();
            }
        }
        self.limit
    }

    fn adjust(&mut self, memory: u64, free: Option<u64>) {
        if memory < 1536 || free.is_some_and(|p| p < 20) {
            self.slow();
        } else {
            let cap = if memory < 3072 || free.is_none_or(|p| p < 40) {
                2
            } else {
                4
            };
            self.limit = self.limit.min(cap);
            if self.successes >= 2 && self.cool_until.is_none_or(|t| t <= Instant::now()) {
                self.limit = (self.limit + 1).min(cap);
                self.successes = 0;
            }
        }
    }

    pub fn slow(&mut self) {
        self.successes = 0;
        self.limit = 1;
        self.cool_until = Some(Instant::now() + Duration::from_secs(15));
    }

    pub fn finish(&mut self, data: &mut Value) {
        if data.get("error").is_some() || data["retryable"] == true {
            self.slow();
        } else if data["path"].is_string() {
            self.successes += 1;
        }
        data["limit"] = json!(self.limit());
    }
}

#[cfg(windows)]
fn resources() -> Option<(u64, u64, u64)> {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::GetSystemTimes,
        },
    };
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: all four output buffers live through these calls.
    if unsafe {
        GetSystemTimes(&mut idle, &mut kernel, &mut user) == 0
            || GlobalMemoryStatusEx(&mut mem) == 0
    } {
        return None;
    }
    let ticks = |v: FILETIME| (v.dwHighDateTime as u64) << 32 | v.dwLowDateTime as u64;
    Some((
        ticks(idle),
        ticks(kernel) + ticks(user),
        mem.ullAvailPhys >> 20,
    ))
}

#[cfg(not(windows))]
fn resources() -> Option<(u64, u64, u64)> {
    None
}

#[cfg(windows)]
pub fn space(dir: &Path, need: u64) -> Result<()> {
    use std::{os::windows::ffi::OsStrExt, ptr::null_mut};
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let path: Vec<_> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0;
    // SAFETY: the directory is NUL terminated and available is writable.
    ensure!(
        unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut available, null_mut(), null_mut()) } != 0
            && available >= need.saturating_add(256 << 20),
        i18n::text(
            "Не хватает места на диске. Освободите место и продолжите.",
            "Insufficient disk space. Free some space and resume."
        )
    );
    Ok(())
}

#[cfg(not(windows))]
pub fn space(_: &Path, _: u64) -> Result<()> {
    Ok(())
}

#[test]
fn growth_requires_capacity_and_successes_and_stops_after_errors() {
    let mut load = Load {
        limit: 2,
        ..Default::default()
    };
    for expected in [3, 4, 4] {
        load.successes = 2;
        load.adjust(4096, Some(60));
        assert_eq!(load.limit, expected);
    }
    load.adjust(2048, Some(70));
    assert_eq!(load.limit, 2);
    load.adjust(4096, Some(5));
    assert_eq!(load.limit, 1);
    load.successes = 3;
    load.adjust(4096, Some(90));
    assert_eq!(load.limit, 1);
    load.cool_until = None;
    load.adjust(4096, Some(90));
    assert_eq!(load.limit, 2);
    load.adjust(800, Some(70));
    assert_eq!(load.limit, 1);
}
