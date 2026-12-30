use super::{Overlay, Settings, text, wide};
use anyhow::{Result, ensure};
use std::io;
use windows_sys::Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*};

pub(super) const SHOW: usize = 100;
pub(super) const LOCK: usize = 101;
pub(super) const RESET: usize = 102;
pub(super) const PAUSED: usize = 103;
pub(super) const CAPTURE: usize = 104;
pub(super) const SCALE: usize = 200;
pub(super) const OPACITY: usize = 400;
pub(super) const VOLUME: usize = 600;
pub(super) const KEY: usize = 800;
pub(super) const THEME: usize = 900;
pub(super) const MODE: usize = 950;

pub(super) const THEMES: &[(&str, &str, &str)] = &[
    ("island", "Островок", "Island"),
    ("mist", "Дымка", "Mist"),
    ("glass", "Жидкое стекло", "Liquid Glass"),
    ("panorama", "Панорама", "Panorama"),
    ("orbit", "Орбита", "Orbit"),
    ("ticket", "Билет", "Ticket"),
    ("cassette", "Кассета", "Cassette"),
    ("xp", "Windows XP", "Windows XP"),
    ("deck", "Колода", "Deck"),
    ("snapshot", "Снимок", "Snapshot"),
    ("turntable", "Винил", "Vinyl"),
    ("garden", "Сад", "Garden"),
    ("jelly", "Медуза", "Jellyfish"),
    ("cat", "Мурлыка", "Purr"),
    ("pulse", "Пульс", "Pulse"),
    ("pulse_mist", "Пульс · Дымка", "Pulse · Mist"),
    ("pulse_glass", "Пульс · Стекло", "Pulse · Glass"),
    ("thorns", "Шипы · Хром", "Thorns · Chrome"),
    ("thorns_ink", "Шипы · Тушь", "Thorns · Ink"),
    ("shards", "Осколки", "Shards"),
    ("zine", "Самиздат", "Zine"),
];
pub(super) const MODES: &[(&str, &str, &str)] = &[
    ("cover", "Обложка", "Cover"),
    ("mini", "Мини", "Mini"),
    (
        "auto",
        "Обложка на 8 секунд, затем мини",
        "Cover for 8 seconds, then mini",
    ),
];

pub(super) const KEYS: &[(&str, u32, u8)] = &[
    ("", 0, 0),
    ("Ctrl+Alt+O", MOD_CONTROL | MOD_ALT, b'O'),
    ("Ctrl+Shift+O", MOD_CONTROL | MOD_SHIFT, b'O'),
    ("Ctrl+Alt+L", MOD_CONTROL | MOD_ALT, b'L'),
    ("Ctrl+Alt+P", MOD_CONTROL | MOD_ALT, b'P'),
];

pub(in crate::tray) fn item(menu: HMENU, id: usize, label: &str, checked: bool) -> Result<()> {
    let flags = if id == 0 {
        MF_SEPARATOR
    } else if checked {
        MF_CHECKED
    } else {
        MF_STRING
    };
    ensure!(
        unsafe { AppendMenuW(menu, flags, id, wide(label).as_ptr()) } != 0,
        io::Error::last_os_error()
    );
    Ok(())
}

fn sub(parent: HMENU, label: &str) -> Result<HMENU> {
    unsafe {
        let menu = CreatePopupMenu();
        ensure!(!menu.is_null(), io::Error::last_os_error());
        if AppendMenuW(parent, MF_POPUP, menu as usize, wide(label).as_ptr()) == 0 {
            let error = io::Error::last_os_error();
            DestroyMenu(menu);
            return Err(error.into());
        }
        // The parent owns every attached submenu, including partial builds.
        Ok(menu)
    }
}

fn percentages(menu: HMENU, label: &str, base: usize, current: i32, values: &[i32]) -> Result<()> {
    let child = sub(menu, &format!("{label}   {current}%"))?;
    for &v in values {
        item(child, base + v as usize, &format!("{v}%"), v == current)?;
    }
    Ok(())
}

impl Overlay {
    pub(in crate::tray) fn menu(&self, parent: HMENU) -> Result<()> {
        let Settings {
            visible,
            locked,
            scale,
            opacity,
            hide_paused,
            exclude_capture,
            key,
            ..
        } = self.settings;
        let key = key.unwrap_or(0);
        let hotkey = if self.registered { KEYS[key].0 } else { "" };
        let title = if visible {
            text("Скрыть оверлей", "Hide overlay")
        } else {
            text("Показать оверлей", "Show overlay")
        };
        item(parent, SHOW, &format!("{title}\t{hotkey}"), false)?;
        let lock = if locked {
            text("Редактировать оверлей", "Edit overlay")
        } else {
            text("Закрепить · пропускать клики", "Lock · pass clicks through")
        };
        item(parent, LOCK, lock, false)?;
        if !visible {
            unsafe {
                EnableMenuItem(parent, LOCK as u32, MF_BYCOMMAND | MF_GRAYED);
            }
        }
        let menu = sub(parent, text("Настройки оверлея", "Overlay settings"))?;
        let theme = self
            .settings
            .theme
            .clone()
            .unwrap_or_else(|| crate::store::personal_theme(&self.player.lock().s).to_owned());
        for (label, base, options, selected) in [
            (text("Мой виджет", "My widget"), THEME, THEMES, &theme),
            (text("Вид", "Layout"), MODE, MODES, &self.settings.mode),
        ] {
            let list = sub(menu, label)?;
            for (i, &(key, ru, en)) in options.iter().enumerate() {
                item(list, base + i, text(ru, en), key == selected)?;
            }
        }
        item(menu, 0, "", false)?;
        percentages(
            menu,
            text("Масштаб", "Scale"),
            SCALE,
            scale,
            &[75, 90, 100, 115, 130, 150, 180],
        )?;
        percentages(
            menu,
            text("Непрозрачность", "Opacity"),
            OPACITY,
            opacity,
            &[40, 55, 70, 85, 95, 100],
        )?;
        let vol = self.player.lock().s["volume_self"].as_f64().unwrap_or(0.5);
        percentages(
            menu,
            text("Громкость у меня", "My volume"),
            VOLUME,
            (vol * 100.).round() as i32,
            &[0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100],
        )?;
        let keys = sub(menu, text("Показать или скрыть", "Show or hide"))?;
        for (i, (label, _, _)) in KEYS.iter().enumerate() {
            let label = if i == 0 {
                text("Без сочетания", "No shortcut").to_owned()
            } else if i == key && !self.registered {
                format!("{label} · {}", text("занято", "unavailable"))
            } else {
                label.to_string()
            };
            item(keys, KEY + i, &label, key == i)?;
        }
        item(menu, 0, "", false)?;
        item(
            menu,
            PAUSED,
            text(
                "Скрывать на паузе после закрепления",
                "Hide on pause when locked",
            ),
            hide_paused,
        )?;
        item(
            menu,
            CAPTURE,
            text(
                "Запросить исключение из захвата",
                "Request capture exclusion",
            ),
            exclude_capture,
        )?;
        item(
            menu,
            RESET,
            text("Вернуть на этот экран", "Reset on this screen"),
            false,
        )?;
        Ok(())
    }
}
