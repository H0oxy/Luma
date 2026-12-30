//! Скрытое окно для меню и уведомлений Windows. Цикл живёт в отдельном потоке.
use crate::i18n::text;
mod overlay;
use anyhow::{Result, ensure};
use overlay::Overlay;
use std::{
    io,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

const CLASS: *const u16 = w!("Luma_Tray");
const ICON_EVENT: u32 = WM_APP + 1;
const ACTION: u32 = WM_APP + 2;
const RESTORE: u32 = WM_APP + 3;
const OPEN: usize = 1;
const COPY_PANEL: usize = 2;
const COPY_WIDGET: usize = 3;
const EXIT: usize = 4;
const GUIDE: usize = 5;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn open_url(url: &str) -> bool {
    if url.starts_with("https://") || url.starts_with("http://") {
        let result = unsafe {
            ShellExecuteW(
                null_mut(),
                w!("open"),
                wide(url).as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        };
        return result as isize > 32;
    }
    false
}

fn copy(hwnd: HWND, text: &str) {
    const CF_UNICODETEXT: u32 = 13;
    let data = wide(text);
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, data.len() * size_of::<u16>());
        if mem.is_null() {
            return;
        }
        let dest = GlobalLock(mem).cast::<u16>();
        if !dest.is_null() {
            dest.copy_from_nonoverlapping(data.as_ptr(), data.len());
            GlobalUnlock(mem);
            if OpenClipboard(hwnd) != 0 {
                let ok = EmptyClipboard() != 0 && !SetClipboardData(CF_UNICODETEXT, mem).is_null();
                CloseClipboard();
                if ok {
                    return; // Windows теперь владеет памятью.
                }
            }
        }
        GlobalFree(mem);
    }
}

// Ресурс 101 в build.rs общий для Проводника, ярлыков и трея.
fn icon(instance: HINSTANCE, size: i32) -> HICON {
    unsafe { LoadImageW(instance, 101usize as *const u16, IMAGE_ICON, size, size, 0) }
}

// Передаём выбор в основной цикл. В оконной процедуре нет ссылок на
// состояние Rust, даже если Windows повторно вошла в неё во время меню.
unsafe extern "system" fn dispatch(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            ICON_EVENT => match lp as u32 {
                WM_LBUTTONUP | NIN_BALLOONUSERCLICK => {
                    PostMessageW(hwnd, ACTION, OPEN, 0);
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    PostMessageW(hwnd, ACTION, 0, 0);
                }
                _ => {}
            },
            WM_CLOSE => PostQuitMessage(0),
            WM_ENDSESSION if wp != 0 => PostQuitMessage(0),
            _ if msg >= 0xc000 && msg == GetWindowLongW(hwnd, GWL_USERDATA) as u32 => {
                PostMessageW(hwnd, RESTORE, 0, 0);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    0
}

fn popup(hwnd: HWND, menu: HMENU) -> usize {
    let mut pt = POINT::default();
    unsafe {
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        let choice = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        choice as usize
    }
}

struct Tray {
    instance: HINSTANCE,
    data: NOTIFYICONDATAW,
    menu: HMENU,
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            if !self.data.hWnd.is_null() {
                Shell_NotifyIconW(NIM_DELETE, &self.data);
                DestroyWindow(self.data.hWnd);
            }
            if !self.menu.is_null() {
                DestroyMenu(self.menu);
            }
            if !self.data.hIcon.is_null() {
                DestroyIcon(self.data.hIcon);
            }
            UnregisterClassW(CLASS, self.instance);
        }
    }
}

fn field<const N: usize>(text: &str) -> [u16; N] {
    let mut out = [0; N];
    for (dest, c) in out[..N - 1].iter_mut().zip(text.encode_utf16()) {
        *dest = c;
    }
    out
}

impl Tray {
    fn new() -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(dispatch),
                hInstance: instance,
                lpszClassName: CLASS,
                ..Default::default()
            };
            ensure!(RegisterClassW(&class) != 0, io::Error::last_os_error());
            let hwnd = CreateWindowExW(
                0,
                CLASS,
                w!("Luma"),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            let tray = Self {
                instance,
                menu: CreatePopupMenu(),
                data: NOTIFYICONDATAW {
                    cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: 1,
                    uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
                    uCallbackMessage: ICON_EVENT,
                    hIcon: icon(instance, GetSystemMetrics(SM_CXSMICON)),
                    szTip: field("Luma"),
                    ..Default::default()
                },
            };
            ensure!(
                !hwnd.is_null() && !tray.menu.is_null() && !tray.data.hIcon.is_null(),
                text(
                    "Не удалось создать значок Luma",
                    "Could not create the Luma tray icon"
                )
            );
            let restore = RegisterWindowMessageW(w!("TaskbarCreated"));
            SetWindowLongW(hwnd, GWL_USERDATA, restore as i32);
            Ok(tray)
        }
    }

    // Rebuild on open so language, hotkey conflicts and checked options are current.
    fn update_menu(&self, overlay: &Overlay) -> Result<()> {
        let labels = [
            (OPEN, text("Открыть панель", "Open dock")),
            (
                COPY_PANEL,
                text("Скопировать ссылку панели", "Copy dock URL"),
            ),
            (
                COPY_WIDGET,
                text("Скопировать ссылку виджета", "Copy widget URL"),
            ),
            (GUIDE, text("Руководство", "User guide")),
            (0, ""),
        ];
        unsafe {
            while GetMenuItemCount(self.menu) > 0 {
                ensure!(
                    DeleteMenu(self.menu, 0, MF_BYPOSITION) != 0,
                    io::Error::last_os_error()
                );
            }
        }
        for (id, label) in labels {
            overlay::item(self.menu, id, label, false)?;
        }
        overlay.menu(self.menu)?;
        overlay::item(self.menu, 0, "", false)?;
        overlay::item(self.menu, EXIT, text("Выход", "Quit"), false)
    }

    fn notify(&self, message: &str) {
        let mut data = self.data;
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        data.szInfoTitle = field(text("Личный оверлей Luma", "Luma personal overlay"));
        data.szInfo = field(message);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    fn show(&self, panel: Option<&str>) -> Result<()> {
        // A disabled balloon notification must not prevent tray registration.
        for attempt in 0..4 {
            if unsafe { Shell_NotifyIconW(NIM_ADD, &self.data) } != 0 {
                break;
            }
            ensure!(
                attempt < 3,
                crate::tr!(
                    "Не удалось показать значок Luma: {}",
                    "Could not show the Luma tray icon: {}",
                    io::Error::last_os_error()
                )
            );
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        if let Some(panel) = panel {
            let mut data = self.data;
            data.uFlags = NIF_INFO;
            data.dwInfoFlags = NIIF_INFO;
            data.szInfoTitle = field(text("Luma работает", "Luma is running"));
            data.szInfo = field(&crate::tr!("Панель для OBS: {panel}", "OBS dock: {panel}"));
            data.Anonymous.uTimeout = 6000;
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
        }
        Ok(())
    }

    fn pump(&self, panel: &str, widget: &str, overlay: &mut Overlay) -> Result<()> {
        let hwnd = self.data.hWnd;
        let mut msg = MSG::default();
        loop {
            match unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } {
                -1 => return Err(io::Error::last_os_error().into()),
                0 => return Ok(()),
                _ => {}
            }
            if overlay.message(&msg, self) {
                continue;
            }
            match msg.message {
                RESTORE if msg.hwnd == hwnd => {
                    // При смене DPI Windows тоже рассылает TaskbarCreated,
                    // но значок может оставаться в трее.
                    if unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.data) } == 0 {
                        self.show(None)?;
                    }
                }
                ACTION if msg.hwnd == hwnd => {
                    let id = if msg.wParam == 0 {
                        if let Err(error) = self.update_menu(overlay) {
                            // A transient failure allocating a submenu must not stop audio.
                            crate::log(format!("Tray menu: {error:#}"));
                            self.notify(text(
                                "Не удалось открыть меню. Попробуйте ещё раз.",
                                "Could not open the menu. Please try again.",
                            ));
                            continue;
                        }
                        popup(hwnd, self.menu)
                    } else {
                        msg.wParam
                    };
                    match id {
                        OPEN => {
                            open_url(panel);
                        }
                        COPY_PANEL => copy(hwnd, panel),
                        COPY_WIDGET => copy(hwnd, widget),
                        GUIDE => {
                            let base = panel.trim_end_matches("/panel");
                            open_url(&format!("{base}/guide?lang={}", text("ru", "en")));
                        }
                        EXIT => return Ok(()),
                        _ => overlay.action(id, self),
                    }
                }
                _ => unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                },
            }
        }
    }
}

// Isolated tests still register the tray and receive WM_CLOSE.
// Suppress only the optional startup balloon for an explicit test launch.
fn startup_notice(
    panel: &str,
    enabled: bool,
    test_launch: bool,
    mut args: impl Iterator<Item = std::ffi::OsString>,
) -> Option<&str> {
    let quiet = test_launch && args.any(|arg| arg == "--test-quiet-tray");
    (enabled && !quiet).then_some(panel)
}

pub fn run(base: &str, show_message: bool, player: crate::Shared) -> Result<()> {
    let tray = Tray::new()?;
    let panel = format!("{base}/panel");
    tray.show(startup_notice(
        &panel,
        show_message,
        cfg!(debug_assertions) || std::env::var("LUMA_PORTABLE_TEST").as_deref() == Ok("1"),
        std::env::args_os().skip(1),
    ))?;
    let mut overlay = Overlay::init(&tray, player, Some(base));
    tray.pump(&panel, &format!("{base}/widget"), &mut overlay)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::*;

    pub(super) static WINDOW_CLASS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn only_an_explicit_test_launch_can_suppress_the_startup_balloon() {
        let notice = |enabled, test_launch, args: &[&str]| {
            startup_notice(
                "panel",
                enabled,
                test_launch,
                args.iter().map(std::ffi::OsString::from),
            )
        };
        let flag = &["--test-quiet-tray"];
        assert_eq!(notice(true, false, &[]), Some("panel"));
        assert_eq!(notice(true, false, flag), Some("panel"));
        assert_eq!(notice(true, true, &[]), Some("panel"));
        assert_eq!(notice(true, true, &["--test-quiet-tray=0"]), Some("panel"));
        assert_eq!(notice(false, false, &[]), None);
        assert_eq!(notice(false, true, flag), None);
        assert_eq!(notice(true, true, flag), None);
    }

    #[test]
    fn embedded_icon_has_transparent_corners_and_moon_above_the_island() {
        unsafe {
            let handle = icon(GetModuleHandleW(null()), 64);
            assert!(!handle.is_null());
            let mut info = ICONINFO::default();
            assert_ne!(GetIconInfo(handle, &mut info), 0);
            let mut bmp = BITMAPINFO::default();
            bmp.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bmp.bmiHeader.biWidth = 64;
            bmp.bmiHeader.biHeight = -64;
            bmp.bmiHeader.biPlanes = 1;
            bmp.bmiHeader.biBitCount = 32;
            let dc = GetDC(null_mut());
            let mut pixels = [0u32; 4096];
            let rows = GetDIBits(
                dc,
                info.hbmColor,
                0,
                64,
                pixels.as_mut_ptr().cast(),
                &mut bmp,
                DIB_RGB_COLORS,
            );
            ReleaseDC(null_mut(), dc);
            DeleteObject(info.hbmColor);
            DeleteObject(info.hbmMask);
            DestroyIcon(handle);
            assert_eq!(rows, 64);
            assert_eq!(pixels[0] >> 24, 0);
            let moon = pixels[11 * 64 + 40].to_be_bytes();
            assert!(moon.iter().all(|&v| v > 200));
            let island = pixels[49 * 64 + 28].to_be_bytes();
            assert!(island[0] >= 250);
            assert!(island[1..].iter().all(|&v| v < 25));
        }
    }

    #[test]
    fn menu_and_exit_without_opening_a_browser() {
        let _lock = WINDOW_CLASS.lock().unwrap();
        let tray = Tray::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut overlay = Overlay::new(&tray, crate::App::new(dir.path()).0.inner);
        tray.update_menu(&overlay).unwrap();
        unsafe {
            assert_eq!(GetMenuItemCount(tray.menu), 10);
            crate::i18n::activate(&serde_json::json!({"language":"en"}));
            tray.update_menu(&overlay).unwrap();
            let mut title = [0; 64];
            let n = GetMenuStringW(tray.menu, OPEN as u32, title.as_mut_ptr(), 64, MF_BYCOMMAND);
            assert_eq!(String::from_utf16_lossy(&title[..n as usize]), "Open dock");
            assert_eq!(GetMenuItemID(tray.menu, 3), GUIDE as u32);
            assert_eq!(GetMenuItemCount(tray.menu), 10);
            assert!(!GetSubMenu(tray.menu, 7).is_null());
            assert_eq!(GetMenuItemID(tray.menu, 9), EXIT as u32);
            assert_ne!(PostMessageW(tray.data.hWnd, ACTION, EXIT, 0), 0);
        }
        tray.pump("", "", &mut overlay).unwrap();
        drop(overlay);
        drop(tray);
        // Повторная регистрация проверяет освобождение окна и класса.
        drop(Tray::new().unwrap());
    }

    #[test]
    fn a_failed_menu_refresh_keeps_the_player_running() {
        let _lock = WINDOW_CLASS.lock().unwrap();
        let mut tray = Tray::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut overlay = Overlay::new(&tray, crate::App::new(dir.path()).0.inner);
        unsafe {
            assert_ne!(DestroyMenu(tray.menu), 0);
            tray.menu = null_mut();
            assert_ne!(PostMessageW(tray.data.hWnd, ACTION, 0, 0), 0);
            assert_ne!(PostMessageW(tray.data.hWnd, ACTION, EXIT, 0), 0);
        }
        tray.pump("", "", &mut overlay).unwrap();
    }

    #[test]
    #[ignore = "Требуется запущенный Проводник Windows"]
    fn register_restore_and_close() {
        let _lock = WINDOW_CLASS.lock().unwrap();
        let tray = Tray::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut overlay = Overlay::new(&tray, crate::App::new(dir.path()).0.inner);
        tray.show(None).unwrap();
        unsafe {
            assert_ne!(PostMessageW(tray.data.hWnd, RESTORE, 0, 0), 0);
            assert_ne!(PostMessageW(tray.data.hWnd, WM_CLOSE, 0, 0), 0);
        }
        tray.pump("", "", &mut overlay).unwrap();
        assert_ne!(unsafe { Shell_NotifyIconW(NIM_MODIFY, &tray.data) }, 0);
    }
}
