use super::{
    Settings, Track, artwork,
    layout::{Bounds, Monitor, Target},
    paint, text, webview,
};
use anyhow::{Context, Result, ensure};
use std::{
    io,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, Registry::*},
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};

const CLASS: *const u16 = w!("Luma_PersonalOverlay");
pub(super) const REPOSITION: u32 = WM_APP + 12;
pub(super) const HIDE: u32 = WM_APP + 13;
pub(super) const MOUSE_LEAVE: u32 = 0x02a3;

// Synchronous Win32 reentry never borrows the state owned by the message pump.
unsafe extern "system" fn dispatch(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as isize,
            WM_NCHITTEST if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT != 0 => {
                return HTTRANSPARENT as isize;
            }
            WM_CLOSE => {
                PostMessageW(hwnd, HIDE, 0, 0);
            }
            WM_DPICHANGED if lp != 0 => {
                let rect = &*(lp as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
                PostMessageW(hwnd, REPOSITION, 1, 0);
            }
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
                PostMessageW(hwnd, REPOSITION, 0, 0);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

pub(super) fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

// Earlier Windows builds can replace the overlay with a black rectangle.
fn supports_exclusion() -> bool {
    let mut buf = [0u16; 16];
    let mut size = size_of_val(&buf) as u32;
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        ) == 0
            && String::from_utf16_lossy(&buf)
                .trim_end_matches('\0')
                .parse::<u32>()
                .is_ok_and(|n| n >= 19041)
    }
}

pub(super) struct Window {
    pub hwnd: HWND,
    pub bounds: Bounds,
    pub hover: Target,
    pub track: Option<Track>,
    pub press: Option<Press>,
    pub art: artwork::Request,
    pub cover: Option<paint::Image>,
    pub web: Option<webview::Session>,
    excluded: bool,
    module: HINSTANCE,
    // Outlive all the GDI+ handles above.
    _runtime: Option<paint::Runtime>,
}

pub(super) struct Press {
    pub target: Target,
    pub cursor: (i32, i32),
    pub bounds: Bounds,
    pub eid: u64,
}

impl Drop for Window {
    fn drop(&mut self) {
        self.web = None;
        unsafe {
            if !self.hwnd.is_null() {
                if GetCapture() == self.hwnd {
                    ReleaseCapture();
                }
                DestroyWindow(self.hwnd);
            }
            UnregisterClassW(CLASS, self.module);
        }
    }
}

impl Window {
    pub fn dragging(&self) -> bool {
        self.press
            .as_ref()
            .is_some_and(|p| matches!(p.target, Target::Move | Target::Resize))
    }

    pub fn new(locked: bool, web: Option<webview::Session>) -> Result<Self> {
        let desktop = web.is_some();
        let runtime = if desktop {
            None
        } else {
            Some(paint::Runtime::start()?)
        };
        unsafe {
            let module = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(dispatch),
                hInstance: module,
                lpszClassName: CLASS,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                ..Default::default()
            };
            ensure!(RegisterClassW(&class) != 0, io::Error::last_os_error());
            let mut view = Self {
                hwnd: null_mut(),
                module,
                bounds: Bounds::default(),
                hover: Target::Outside,
                track: None,
                press: None,
                art: Default::default(),
                cover: None,
                web,
                excluded: false,
                _runtime: runtime,
            };
            let flags = WS_EX_NOACTIVATE
                | WS_EX_LAYERED
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | if desktop {
                    WS_EX_NOREDIRECTIONBITMAP
                } else {
                    0
                }
                // The asynchronous controller initially has no content or controls.
                // Do not block the window underneath while the renderer starts.
                | if locked || desktop { WS_EX_TRANSPARENT } else { 0 };
            view.hwnd = CreateWindowExW(
                flags,
                CLASS,
                w!("Luma"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                module,
                null(),
            );
            ensure!(!view.hwnd.is_null(), io::Error::last_os_error());
            if desktop {
                ensure!(
                    SetLayeredWindowAttributes(view.hwnd, 0, 255, LWA_ALPHA) != 0,
                    io::Error::last_os_error()
                );
            }
            Ok(view)
        }
    }

    pub fn style(&mut self, options: &Settings) -> Result<()> {
        unsafe {
            let old = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
            let loading = self.web.as_ref().is_some_and(|web| web.eid.is_none());
            let new = if options.locked || loading {
                old | WS_EX_TRANSPARENT
            } else {
                old & !WS_EX_TRANSPARENT
            };
            if old != new {
                SetWindowLongW(self.hwnd, GWL_EXSTYLE, new as i32);
                ensure!(
                    GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32 == new,
                    io::Error::last_os_error()
                );
                ensure!(
                    SetWindowPos(
                        self.hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED
                    ) != 0,
                    io::Error::last_os_error()
                );
            }
            if self.excluded != options.exclude_capture {
                let mode = if options.exclude_capture {
                    WDA_EXCLUDEFROMCAPTURE
                } else {
                    WDA_NONE
                };
                let mut actual = 0;
                ensure!(
                    (!options.exclude_capture || supports_exclusion())
                        && SetWindowDisplayAffinity(self.hwnd, mode) != 0
                        && GetWindowDisplayAffinity(self.hwnd, &mut actual) != 0
                        && actual == mode,
                    text(
                        "Windows не подтвердила исключение из захвата. Настройку можно отключить в трее.",
                        "Windows could not confirm capture exclusion. You can turn it off in the tray."
                    )
                );
                self.excluded = options.exclude_capture;
            }
        }
        Ok(())
    }

    pub fn place(&mut self, settings: &Settings, snap: bool, monitor: (i32, i32)) -> Result<()> {
        let screen = Monitor::at(monitor).ok_or_else(io::Error::last_os_error)?;
        let b = screen.place(settings, snap, self.web.is_some());
        if b == self.bounds {
            return Ok(());
        }
        if self.web.is_some() {
            ensure!(
                unsafe {
                    SetWindowPos(self.hwnd, HWND_TOPMOST, b.x, b.y, b.w, b.h, SWP_NOACTIVATE)
                } != 0,
                io::Error::last_os_error()
            );
        } else if b.w == self.bounds.w && b.h == self.bounds.h {
            ensure!(
                unsafe {
                    SetWindowPos(
                        self.hwnd,
                        null_mut(),
                        b.x,
                        b.y,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                    )
                } != 0,
                io::Error::last_os_error()
            );
        }
        self.bounds = b;
        Ok(())
    }

    pub fn draw(&mut self, settings: &Settings) -> Result<()> {
        if let Some(web) = &mut self.web {
            let loading = web.eid.is_none();
            web.update(self.hwnd, self.bounds, settings, self.hover)
                .context(webview::Unavailable)?;
            if loading && web.eid.is_some() && !settings.locked {
                self.style(settings)?;
            }
        } else if let Some(track) = &self.track {
            paint::draw(
                self.hwnd,
                self.bounds,
                settings.opacity,
                track,
                settings.locked,
                self.hover,
                self.cover.as_ref(),
            )?;
        }
        Ok(())
    }

    pub fn pointer(&mut self, hit: Target, settings: &Settings) -> Result<()> {
        let shape = match hit {
            Target::Outside => IDC_ARROW,
            Target::Move => IDC_SIZEALL,
            Target::Resize => IDC_SIZENWSE,
            _ => IDC_HAND,
        };
        unsafe {
            SetCursor(LoadCursorW(null_mut(), shape));
            if self.hover == Target::Outside && hit != Target::Outside {
                TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.hwnd,
                    ..Default::default()
                });
            }
        }
        if self.hover != hit {
            self.hover = hit;
            self.draw(settings)?;
        }
        Ok(())
    }
}

pub(super) struct DpiScope(DPI_AWARENESS_CONTEXT);
impl DpiScope {
    pub fn enter() -> Self {
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}
impl Drop for DpiScope {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                SetThreadDpiAwarenessContext(self.0);
            }
        }
    }
}
