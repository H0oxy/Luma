//! One visual WebView2 controller per visible overlay. There is no input
//! forwarding, playback, runtime installation or browser-profile reuse.
use super::{
    Settings,
    layout::{Bounds, Target},
    wide,
};
use abi::*;
use anyhow::{Context, Result, ensure};
use events::{Callbacks, ControllerReady, EnvironmentReady, Event, Mailbox};
use std::{
    io,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{OnceLock, mpsc},
    time::{Duration, Instant},
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice2, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows_core::{HRESULT, Interface, PWSTR};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    System::{Com::*, LibraryLoader::*},
    UI::WindowsAndMessaging::WM_APP,
};

mod abi;
mod events;

pub(super) const WAKE: u32 = WM_APP + 14;

#[derive(Debug)]
pub(super) struct Unavailable;
impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WebView2")
    }
}

fn string(call: impl FnOnce(*mut *mut u16) -> HRESULT) -> Option<String> {
    let mut p = null_mut();
    let ok = call(&mut p).is_ok();
    if p.is_null() {
        return None;
    }
    let text = unsafe { PWSTR(p).to_string() };
    unsafe { CoTaskMemFree(p.cast()) };
    text.ok().filter(|_| ok)
}

fn loader_path() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let path = exe
        .parent()
        .context("Luma directory")?
        .join("tools/WebView2Loader.dll");
    #[cfg(debug_assertions)]
    if !path.is_file() {
        // Development machines can use the x64 SDK loader already in VS.
        let dev = PathBuf::from(env!("ProgramFiles(x86)"))
            .join(r"Microsoft Visual Studio\2022\BuildTools\Common7\IDE\CommonExtensions\Microsoft\Markdown\runtimes\win-x64\native\WebView2Loader.dll");
        if dev.is_file() {
            return Ok(dev);
        }
    }
    Ok(path)
}

fn load_sdk() -> Result<Load> {
    // Keep the small SDK shim loaded across asynchronous shutdown callbacks.
    static SDK: OnceLock<Load> = OnceLock::new();
    if let Some(loader) = SDK.get() {
        return Ok(*loader);
    }
    let path = loader_path()?;
    ensure!(path.is_absolute() && path.is_file(), "WebView2Loader.dll");
    let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        let module = LoadLibraryExW(
            name.as_ptr(),
            null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
        ensure!(!module.is_null(), io::Error::last_os_error());
        let Some((get, start)) = GetProcAddress(
            module,
            c"GetAvailableCoreWebView2BrowserVersionString"
                .as_ptr()
                .cast(),
        )
        .zip(GetProcAddress(
            module,
            c"CreateCoreWebView2EnvironmentWithOptions".as_ptr().cast(),
        )) else {
            windows_sys::Win32::Foundation::FreeLibrary(module);
            anyhow::bail!("WebView2 loader exports");
        };
        let version: Version = std::mem::transmute(get);
        if !string(|p| version(null(), p)).is_some_and(|v| {
            v.split('.').count() == 4 && v.split('.').all(|n| n.parse::<u32>().is_ok())
        }) {
            windows_sys::Win32::Foundation::FreeLibrary(module);
            anyhow::bail!("WebView2 Runtime");
        }
        let load: Load = std::mem::transmute(start);
        Ok(*SDK.get_or_init(|| load))
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

pub(super) struct Host {
    url: String,
    profile: PathBuf,
    closed: tokio::sync::watch::Sender<()>,
    apartment: Option<Apartment>,
}

impl Host {
    pub fn new(base: &str, player: &crate::engine::Engine) -> Self {
        Self {
            // WebView2 canonicalizes the default HTTP port before navigation.
            url: format!(
                "{}/widget?desktop=1",
                base.strip_suffix(":80").unwrap_or(base)
            ),
            profile: player.dir.join(".luma-webview"),
            closed: player.events.desktop_closed.clone(),
            apartment: None,
        }
    }

    pub fn open(&mut self, tray: HWND) -> Result<Session> {
        if self.apartment.is_none() {
            unsafe { HRESULT(CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32)).ok()? };
            self.apartment = Some(Apartment);
        }
        let load = load_sdk()?;
        let (tx, rx) = mpsc::channel();
        let mailbox = Mailbox {
            tx,
            tray,
            url: self.url.clone(),
        };
        let ready: EnvironmentReady = Callbacks(mailbox.clone()).into();
        let profile: Vec<_> = self.profile.as_os_str().encode_wide().chain([0]).collect();
        unsafe { load(null(), profile.as_ptr(), null_mut(), ready.as_raw()).ok()? };
        Ok(Session {
            mailbox,
            rx,
            closed: self.closed.clone(),
            deadline: Instant::now() + Duration::from_secs(15),
            page: None,
            eid: None,
        })
    }
}

pub(super) struct Session {
    mailbox: Mailbox,
    rx: mpsc::Receiver<Event>,
    closed: tokio::sync::watch::Sender<()>,
    deadline: Instant,
    page: Option<Page>,
    pub eid: Option<u64>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.closed.send_replace(());
    }
}

impl Session {
    pub fn update(
        &mut self,
        hwnd: HWND,
        bounds: Bounds,
        settings: &Settings,
        hover: Target,
    ) -> Result<()> {
        let mut changed = false;
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Environment(env) => {
                    let ready: ControllerReady = Callbacks(self.mailbox.clone()).into();
                    unsafe {
                        (env.vtable().create_composition)(env.as_raw(), hwnd, ready.as_raw())
                            .ok()?
                    }
                }
                Event::Created(ctrl) => {
                    // Only the pump explicitly closes a populated controller.
                    // A late, never attached callback drops its COM reference.
                    self.page = Some(Page::new(hwnd, Controller(ctrl), &self.mailbox)?);
                }
                Event::Displayed(eid) => {
                    changed = self.eid.is_none();
                    self.eid = Some(eid);
                }
                Event::Failed(hr) => anyhow::bail!("WebView2 {hr:?}"),
            }
        }
        ensure!(
            self.eid.is_some() || Instant::now() < self.deadline,
            "WebView2 startup timeout"
        );
        if let Some(page) = self.page.as_mut() {
            page.layout(bounds)?;
            if self.eid.is_some() {
                let state = (settings.locked, settings.opacity, hover);
                if changed || page.sent != Some(state) {
                    let s = serde_json::json!({"locked":state.0,"opacity":state.1,"hover":hover.name()});
                    unsafe {
                        let b = &page.browser;
                        (b.vtable().post_json)(b.as_raw(), wide(&s.to_string()).as_ptr()).ok()?;
                    }
                    page.sent = Some(state);
                }
            }
        }
        Ok(())
    }
}

struct Controller(Controller2);
impl Drop for Controller {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.0.vtable().close)(self.0.as_raw());
        }
    }
}

struct Page {
    ctrl: Controller,
    browser: Browser,
    _composition: Composition,
    _target: IDCompositionTarget,
    _root: IDCompositionVisual,
    _device: IDCompositionDevice,
    bounds: Bounds,
    sent: Option<(bool, i32, Target)>,
}

fn get<T: Interface>(owner: Raw, property: Get) -> Result<T> {
    let mut raw = null_mut();
    unsafe {
        property(owner, &mut raw).ok()?;
        ensure!(!raw.is_null(), "WebView2 property");
        Ok(T::from_raw(raw))
    }
}

impl Page {
    fn new(hwnd: HWND, ctrl: Controller, mailbox: &Mailbox) -> Result<Self> {
        unsafe {
            let c = &ctrl.0;
            let composition: Composition = c.cast()?;
            let device: IDCompositionDevice = DCompositionCreateDevice2(None)?;
            let target =
                device.CreateTargetForHwnd(windows::Win32::Foundation::HWND(hwnd), true)?;
            let root = device.CreateVisual()?;
            target.SetRoot(&root)?;
            (composition.vtable().put_root)(composition.as_raw(), root.as_raw()).ok()?;
            device.Commit()?;
            (c.vtable().put_background)(c.as_raw(), 0).ok()?;
            let browser: Browser = get(c.as_raw(), c.vtable().get_webview)?;
            let audio = browser.cast::<Browser8>()?;
            (audio.vtable().put_muted)(audio.as_raw(), 1).ok()?;
            let prefs: Preferences = get(browser.as_raw(), browser.vtable().get_settings)?;
            let v = prefs.vtable();
            for off in [
                v.dialogs,
                v.status,
                v.dev_tools,
                v.context,
                v.host_objects,
                v.zoom,
                v.error_page,
            ] {
                off(prefs.as_raw(), 0).ok()?;
            }
            events::listen(&browser, mailbox)?;
            (c.vtable().put_visible)(c.as_raw(), 1).ok()?;
            (browser.vtable().navigate)(browser.as_raw(), wide(&mailbox.url).as_ptr()).ok()?;
            Ok(Self {
                ctrl,
                browser,
                _composition: composition,
                _device: device,
                _target: target,
                _root: root,
                bounds: Bounds::default(),
                sent: None,
            })
        }
    }

    fn layout(&mut self, b: Bounds) -> Result<()> {
        let c = &self.ctrl.0;
        unsafe {
            if (self.bounds.w, self.bounds.h) != (b.w, b.h) {
                let rect = RECT {
                    left: 0,
                    top: 0,
                    right: b.w,
                    bottom: b.h,
                };
                (c.vtable().put_bounds)(c.as_raw(), rect).ok()?;
            }
            if (self.bounds.x, self.bounds.y) != (b.x, b.y) {
                (c.vtable().moved)(c.as_raw()).ok()?;
            }
        }
        self.bounds = b;
        Ok(())
    }
}
