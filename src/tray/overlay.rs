//! Personal desktop controls. The tray pump owns every HWND and all GDI objects.
use super::{Tray, text, wide};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io;
use windows_sys::Win32::{
    Foundation::*,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

mod artwork;
mod layout;
mod menu;
mod paint;
#[cfg(test)]
mod tests;
mod webview;
mod window;

use layout::{MAX_SCALE, MIN_SCALE, Monitor, Target};
pub(super) use menu::item;
use menu::*;
use window::{DpiScope, Press, Window, cursor};

const TIMER: usize = 21;
const HOTKEY: i32 = 22;
const DRAG_TIMER: usize = 23;
const SAVE_TIMER: usize = 24;
const KEY_NAME: &str = "personal_overlay";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
struct Settings {
    visible: bool,
    locked: bool,
    position: Option<(i32, i32)>,
    scale: i32,
    opacity: i32,
    hide_paused: bool,
    exclude_capture: bool,
    key: Option<usize>,
    theme: Option<String>,
    mode: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            visible: false,
            locked: false,
            position: None,
            scale: 100,
            opacity: 95,
            hide_paused: false,
            exclude_capture: false,
            key: None,
            theme: None,
            mode: "cover".into(),
        }
    }
}
impl Settings {
    fn load(s: &Value) -> Self {
        let mut options: Self = serde_json::from_value(s[KEY_NAME].clone()).unwrap_or_default();
        if !crate::store::widget_theme(&s[KEY_NAME]["theme"]) {
            options.theme = None;
        }
        options.mode = crate::store::personal_mode(s).into();
        options.scale = options.scale.clamp(MIN_SCALE, MAX_SCALE);
        options.opacity = options.opacity.clamp(40, 100);
        if options.key.is_some_and(|k| k >= KEYS.len()) {
            options.key = Some(0);
        }
        options
    }
    fn show(&self, paused: bool) -> bool {
        self.visible && !(self.locked && self.hide_paused && paused)
    }
}

#[derive(PartialEq, Eq)]
struct Track {
    eid: u64,
    title: String,
    artist: String,
    elapsed: u32,
    duration: u32,
    paused: bool,
}
impl Track {
    fn read(e: &crate::engine::Engine, request: &mut artwork::Request) -> (Self, bool) {
        let (eid, meta, elapsed, seconds) = e.overlay_now().unwrap_or((0, &Value::Null, 0., 0.));
        let changed = request.update(meta["thumbnail"].as_str().unwrap_or_default(), &e.artwork);
        let title = meta["title"]
            .as_str()
            .filter(|v| !v.is_empty())
            .unwrap_or(text("Нет трека", "No track"));
        let artist = meta["artist"]
            .as_str()
            .filter(|v| !v.is_empty())
            .unwrap_or("Luma");
        let label = |s: &str| {
            s.chars()
                .take(350)
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect()
        };
        let duration = seconds as u32;
        let elapsed = if duration == 0 {
            elapsed as u32
        } else {
            (elapsed as u32).min(duration)
        };
        (
            Self {
                eid,
                title: label(title),
                artist: label(artist),
                elapsed,
                duration,
                paused: e.paused(),
            },
            changed,
        )
    }
    fn clock(&self) -> String {
        let fmt = |t: u32| format!("{}:{:02}", t / 60, t % 60);
        if self.duration == 0 {
            fmt(self.elapsed)
        } else {
            format!("{} / {}", fmt(self.elapsed), fmt(self.duration))
        }
    }
}

pub(super) struct Overlay {
    tray: HWND,
    player: crate::Shared,
    settings: Settings,
    registered: bool,
    pending_save: bool,
    surface: Option<Window>,
    host: Option<webview::Host>,
    fallback: bool,
    _dpi: DpiScope,
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.hide();
        self.finish_save();
        if self.registered {
            unsafe {
                UnregisterHotKey(self.tray, HOTKEY);
            }
        }
    }
}

impl Overlay {
    #[cfg(test)]
    pub fn new(tray: &Tray, player: crate::Shared) -> Self {
        Self::init(tray, player, None)
    }
    pub fn init(tray: &Tray, player: crate::Shared, base: Option<&str>) -> Self {
        let settings = Settings::load(&player.lock().s);
        let host = base.map(|url| webview::Host::new(url, &player.lock()));
        let mut view = Self {
            player,
            tray: tray.data.hWnd,
            settings,
            registered: false,
            pending_save: false,
            surface: None,
            host,
            fallback: false,
            _dpi: DpiScope::enter(),
        };
        view.register(tray);
        if view.settings.visible {
            let first = view.settings.theme.is_none();
            let result = view.configure();
            view.report(result, tray);
            if first && view.settings.visible {
                view.save();
            }
        }
        view
    }

    fn register(&mut self, tray: &Tray) {
        if self.registered {
            unsafe {
                UnregisterHotKey(self.tray, HOTKEY);
            }
            self.registered = false;
        }
        let Some(key) = self.settings.key.filter(|&k| k != 0) else {
            return;
        };
        let (name, mods, vk) = KEYS[key];
        self.registered =
            unsafe { RegisterHotKey(self.tray, HOTKEY, mods | MOD_NOREPEAT, vk as u32) } != 0;
        if !self.registered {
            tray.notify(&format!(
                "{name} · {}",
                text(
                    "Сочетание занято. Перемещайте за обложку, меняйте размер за угол. В трее можно сменить клавиши и снять закрепление.",
                    "Unavailable. Drag the cover to move or a corner to resize. Use the tray to unlock or change the shortcut."
                )
            ));
        }
    }

    fn save(&mut self) {
        let mut e = self.player.lock();
        let changed = e.s[KEY_NAME]["theme"].as_str() != self.settings.theme.as_deref()
            || e.s[KEY_NAME]["mode"] != self.settings.mode;
        e.s[KEY_NAME] = json!(self.settings);
        if changed {
            e.events.state_changed();
        }
        if self.pending_save {
            unsafe { KillTimer(self.tray, SAVE_TIMER) };
            self.pending_save = false;
        }
        if let Err(error) = e.try_save_settings() {
            // A short-lived reader can prevent an atomic replace on Windows.
            // Never sleep with the engine locked or retain a stale snapshot.
            let busy = error.chain().any(|cause| {
                matches!(
                    cause
                        .downcast_ref::<io::Error>()
                        .and_then(io::Error::raw_os_error),
                    Some(5 | 32 | 33)
                )
            });
            if busy && unsafe { SetTimer(self.tray, SAVE_TIMER, 200, None) } != 0 {
                self.pending_save = true;
            } else {
                e.notice(format!("{error:#}"));
            }
        }
    }

    fn finish_save(&mut self) {
        if std::mem::take(&mut self.pending_save) {
            unsafe { KillTimer(self.tray, SAVE_TIMER) };
            self.player.lock().save_settings();
        }
    }
    fn hide(&mut self) {
        unsafe {
            KillTimer(self.tray, TIMER);
            KillTimer(self.tray, DRAG_TIMER);
        }
        self.surface = None;
    }
    fn report(&mut self, result: Result<()>, tray: &Tray) {
        let result = match result {
            Err(error) if error.is::<webview::Unavailable>() && !self.fallback => {
                crate::log(format!("Desktop widget: {error:#}"));
                self.hide();
                self.fallback = true;
                tray.notify(text(
                    "WebView2 недоступен. Открыта простая карточка без анимаций. Для повтора скройте и снова покажите оверлей.",
                    "WebView2 unavailable. Showing basic controls without animation. Hide and show the overlay to retry.",
                ));
                self.configure()
            }
            other => other,
        };
        if let Err(error) = result {
            self.hide();
            self.settings.visible = false;
            self.save();
            crate::log(format!("Overlay: {error:#}"));
            tray.notify(&format!(
                "{} · {error:#}",
                text("Оверлей скрыт", "Overlay hidden")
            ));
        }
    }
    fn configure(&mut self) -> Result<()> {
        if !self.settings.visible {
            self.hide();
            self.fallback = false;
            return Ok(());
        }
        if self.settings.theme.is_none() {
            self.settings.theme = Some(crate::store::personal_theme(&self.player.lock().s).into());
        }
        if self.surface.is_none() {
            ensure!(
                unsafe { SetTimer(self.tray, TIMER, 350, None) } != 0,
                io::Error::last_os_error()
            );
        }
        if !self.settings.show(self.player.lock().paused()) {
            self.surface = None;
            return Ok(());
        }
        if self.surface.is_none() {
            let web = if self.fallback {
                None
            } else {
                self.host
                    .as_mut()
                    .map(|host| host.open(self.tray))
                    .transpose()
                    .context(webview::Unavailable)?
            };
            self.surface = Some(Window::new(self.settings.locked, web)?);
        }
        let view = self.surface.as_mut().unwrap();
        unsafe {
            KillTimer(self.tray, DRAG_TIMER);
        }
        view.press = None;
        view.hover = Target::Outside;
        if unsafe { GetCapture() } == view.hwnd {
            unsafe {
                ReleaseCapture();
            }
        }
        let at = self.settings.position.unwrap_or_else(cursor);
        view.place(&self.settings, false, at)?;
        view.style(&self.settings)?;
        self.settings.position = Some((view.bounds.x, view.bounds.y));
        view.draw(&self.settings)?;
        if view.web.is_some() {
            unsafe {
                ShowWindow(view.hwnd, SW_SHOWNOACTIVATE);
            }
            return Ok(());
        }
        self.refresh()
    }
    fn refresh(&mut self) -> Result<()> {
        if !self.settings.visible {
            return Ok(());
        }
        if let Some(view) = &mut self.surface
            && view.web.is_some()
            && !(self.settings.locked && self.settings.hide_paused)
        {
            return view.draw(&self.settings);
        }
        let Some(e) = self.player.try_lock() else {
            return Ok(());
        };
        if !self.settings.show(e.paused()) {
            drop(e);
            self.surface = None;
            return Ok(());
        }
        let Some(view) = &mut self.surface else {
            drop(e);
            return self.configure();
        };
        if view.web.is_some() {
            drop(e);
            return view.draw(&self.settings);
        }
        let (track, changed) = Track::read(&e, &mut view.art);
        drop(e);
        if changed {
            view.cover = None;
        }
        let file = view.art.take();
        if !changed && file.is_none() && view.track.as_ref() == Some(&track) {
            return Ok(());
        }
        if let Some(file) = file {
            view.cover = paint::Image::cover(&file);
        }
        let first = view.track.is_none();
        view.track = Some(track);
        view.draw(&self.settings)?;
        if first {
            unsafe {
                ShowWindow(view.hwnd, SW_SHOWNOACTIVATE);
            }
        }
        Ok(())
    }

    pub fn action(&mut self, id: usize, tray: &Tray) {
        let first = self.settings.position.is_none() && !self.settings.visible;
        match id {
            SHOW => self.settings.visible = !self.settings.visible,
            LOCK if self.settings.visible => {
                self.settings.locked = !self.settings.locked;
            }
            RESET => {
                self.settings.position = None;
                self.settings.scale = 100;
                self.settings.visible = true;
                self.settings.locked = false;
            }
            PAUSED => self.settings.hide_paused = !self.settings.hide_paused,
            CAPTURE => self.settings.exclude_capture = !self.settings.exclude_capture,
            id if (THEME..THEME + THEMES.len()).contains(&id) => {
                self.settings.theme = Some(THEMES[id - THEME].0.into());
            }
            id if (MODE..MODE + MODES.len()).contains(&id) => {
                self.settings.mode = MODES[id - MODE].0.into();
            }
            id if (SCALE + MIN_SCALE as usize..=SCALE + MAX_SCALE as usize).contains(&id) => {
                self.settings.scale = (id - SCALE) as i32
            }
            id if (OPACITY + 40..=OPACITY + 100).contains(&id) => {
                self.settings.opacity = (id - OPACITY) as i32
            }
            id if (VOLUME..=VOLUME + 100).contains(&id) => {
                let mut e = self.player.lock();
                e.s["volume_self"] = json!((id - VOLUME) as f64 / 100.);
                e.sync_volume();
                e.events.state_changed();
                drop(e);
                self.save();
                return;
            }
            id if (KEY..KEY + KEYS.len()).contains(&id) => {
                self.settings.key = Some(id - KEY);
                self.register(tray);
                self.save();
                return;
            }
            _ => return,
        }
        if self.settings.key.is_none() && self.settings.visible {
            self.settings.key = Some(1);
            self.register(tray);
        }
        let result = self.configure();
        if result.is_err() {
            // Keep a requested exclusion on every retry, including a hotkey.
            self.report(result, tray);
            if self.settings.visible {
                self.save();
            }
            return;
        }
        if first && self.settings.visible && (self.registered || self.settings.key == Some(0)) {
            let help = text(
                "Тяните за обложку для перемещения, за угол для масштаба. Замок пропускает клики. Чтобы снять закрепление, откройте меню в трее.",
                "Drag the cover to move or the corner to resize. Lock to pass clicks through. Unlock from the tray.",
            );
            let key = self.settings.key.unwrap_or(0);
            tray.notify(&format!("{help} {}", KEYS[key].0));
        }
        if self.settings.exclude_capture && self.settings.visible && matches!(id, CAPTURE | SHOW) {
            tray.notify(text(
                "Проверьте сцену OBS. Некоторые способы захвата всё равно видят оверлей.",
                "Check your OBS scene. Some capture methods can still see the overlay.",
            ));
        }
        self.save();
    }

    fn transport(&self, button: Target, eid: u64) {
        let cmd = match button {
            Target::Previous => "back",
            Target::Next => "skip",
            Target::Pause => "pause",
            _ => return,
        };
        let mut engine = self.player.lock();
        let instance = engine.instance;
        if eid == 0 && !(button == Target::Pause && engine.paused()) {
            return;
        }
        let _ = engine.command(&json!({"cmd":cmd,"instance":instance,"eid":eid}));
    }

    // A no-activate window can lose mouse messages as soon as the pointer
    // leaves it. Only follow the pointer during an explicit drag gesture.
    fn drag(&mut self, p: (i32, i32)) -> Result<()> {
        let Some(view) = &mut self.surface else {
            return Ok(());
        };
        let Some(press) = &view.press else {
            return Ok(());
        };
        let delta = (p.0 - press.cursor.0, p.1 - press.cursor.1);
        let old = view.bounds;
        match press.target {
            Target::Move => {
                self.settings.position = Some((press.bounds.x + delta.0, press.bounds.y + delta.1));
                view.place(&self.settings, true, p)?;
            }
            Target::Resize => {
                let at = (press.bounds.x, press.bounds.y);
                let monitor = Monitor::at(at).ok_or_else(io::Error::last_os_error)?;
                self.settings.position = Some(at);
                self.settings.scale =
                    monitor.resized_scale(press.bounds.w + delta.0, view.web.is_some());
                view.place(&self.settings, false, at)?;
            }
            _ => return Ok(()),
        }
        if (old.w, old.h) != (view.bounds.w, view.bounds.h) || view.web.is_some() {
            view.draw(&self.settings)?;
        }
        Ok(())
    }

    fn finish_drag(&mut self) -> Result<()> {
        unsafe {
            KillTimer(self.tray, DRAG_TIMER);
        }
        let Some(view) = &mut self.surface else {
            return Ok(());
        };
        let Some(press) = view.press.take() else {
            return Ok(());
        };
        if unsafe { GetCapture() } == view.hwnd {
            unsafe {
                ReleaseCapture();
            }
        }
        // A synchronous WM_DPICHANGED can have applied the suggested window
        // bounds while the queued reposition message was deferred.
        let mut r = RECT::default();
        if unsafe { GetWindowRect(view.hwnd, &mut r) } != 0 {
            let at = (r.left, r.top);
            self.settings.position = Some(at);
            view.place(&self.settings, false, at)?;
            if (r.left, r.top, r.right - r.left, r.bottom - r.top)
                != (view.bounds.x, view.bounds.y, view.bounds.w, view.bounds.h)
            {
                view.draw(&self.settings)?;
            }
        }
        self.settings.position = Some((view.bounds.x, view.bounds.y));
        if view.bounds != press.bounds {
            self.save();
        }
        Ok(())
    }

    fn input(&mut self, msg: &MSG, tray: &Tray) -> Result<()> {
        let Some(view) = &mut self.surface else {
            return Ok(());
        };
        if msg.message == window::HIDE {
            self.action(SHOW, tray);
            return Ok(());
        }
        if msg.message == window::REPOSITION {
            if !view.dragging() {
                let mut r = RECT::default();
                if msg.wParam == 1 && unsafe { GetWindowRect(view.hwnd, &mut r) } != 0 {
                    self.settings.position = Some((r.left, r.top));
                }
                view.place(
                    &self.settings,
                    false,
                    self.settings.position.unwrap_or_else(cursor),
                )?;
                view.draw(&self.settings)?;
            }
            return Ok(());
        }
        if self.settings.locked {
            return Ok(());
        }
        let (x, y) = (msg.lParam as i16 as i32, (msg.lParam >> 16) as i16 as i32);
        let hit = if view.web.is_some() {
            view.bounds.desktop_hit(x, y)
        } else {
            view.bounds.hit(x, y)
        };
        match msg.message {
            WM_LBUTTONDOWN if hit != Target::Outside => {
                let Some(eid) = view
                    .web
                    .as_ref()
                    .and_then(|v| v.eid)
                    .or_else(|| view.track.as_ref().map(|t| t.eid))
                else {
                    return Ok(());
                };
                unsafe {
                    SetCapture(view.hwnd);
                    if matches!(hit, Target::Move | Target::Resize) {
                        ensure!(
                            SetTimer(self.tray, DRAG_TIMER, 16, None) != 0,
                            io::Error::last_os_error()
                        );
                    }
                }
                view.press = Some(Press {
                    target: hit,
                    cursor: (msg.pt.x, msg.pt.y),
                    bounds: view.bounds,
                    eid,
                });
            }
            WM_MOUSEMOVE => {
                if view.press.is_some() {
                    if unsafe { GetCapture() } != view.hwnd {
                        self.finish_drag()?;
                    } else {
                        self.drag((msg.pt.x, msg.pt.y))?;
                    }
                } else {
                    view.pointer(hit, &self.settings)?;
                }
            }
            WM_LBUTTONUP => {
                if view.dragging() {
                    if unsafe { GetCapture() } == view.hwnd {
                        self.drag((msg.pt.x, msg.pt.y))?;
                    }
                    return self.finish_drag();
                }
                let Some(press) = view.press.take() else {
                    return Ok(());
                };
                if unsafe { GetCapture() } != view.hwnd {
                    return Ok(());
                }
                unsafe {
                    ReleaseCapture();
                }
                if press.target == hit {
                    match hit {
                        Target::Lock => self.action(LOCK, tray),
                        Target::Close => self.action(SHOW, tray),
                        _ => {
                            self.transport(hit, press.eid);
                            self.refresh()?;
                        }
                    }
                }
            }
            window::MOUSE_LEAVE => view.pointer(Target::Outside, &self.settings)?,
            _ => {}
        }
        Ok(())
    }

    pub fn message(&mut self, msg: &MSG, tray: &Tray) -> bool {
        if msg.hwnd == self.tray && msg.message == WM_TIMER && msg.wParam == SAVE_TIMER {
            self.finish_save();
            return true;
        }
        let result = if msg.hwnd == self.tray
            && msg.message == WM_HOTKEY
            && msg.wParam == HOTKEY as usize
            && self.registered
        {
            self.action(SHOW, tray);
            return true;
        } else if msg.hwnd == self.tray
            && (msg.message == webview::WAKE || (msg.message == WM_TIMER && msg.wParam == TIMER))
        {
            self.refresh()
        } else if msg.hwnd == self.tray && msg.message == WM_TIMER && msg.wParam == DRAG_TIMER {
            if let Some(view) = self.surface.as_ref().filter(|v| v.dragging()) {
                let button = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
                    VK_RBUTTON
                } else {
                    VK_LBUTTON
                };
                if unsafe { GetCapture() == view.hwnd && GetAsyncKeyState(button as i32) < 0 } {
                    self.drag(cursor())
                } else {
                    self.finish_drag()
                }
            } else {
                unsafe {
                    KillTimer(self.tray, DRAG_TIMER);
                }
                Ok(())
            }
        } else if self.surface.as_ref().is_some_and(|v| v.hwnd == msg.hwnd)
            && matches!(
                msg.message,
                WM_MOUSEMOVE
                    | WM_LBUTTONDOWN
                    | WM_LBUTTONUP
                    | window::MOUSE_LEAVE
                    | window::HIDE
                    | window::REPOSITION
            )
        {
            self.input(msg, tray)
        } else {
            return false;
        };
        self.report(result, tray);
        true
    }
}
