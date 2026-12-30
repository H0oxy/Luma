use super::Settings;
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::HiDpi::*};

pub(super) const WIDTH: i32 = 372;
pub(super) const HEIGHT: i32 = 104;
pub(super) const MIN_SCALE: i32 = 75;
pub(super) const MAX_SCALE: i32 = 180;
const DESKTOP_WIDTH: i32 = 536;

// Keep a constant canvas during transitions, including the first few
// expanded seconds of Auto. The shadow designs fit themselves inside it.
pub(super) fn canvas(settings: &Settings, desktop: bool) -> (i32, i32) {
    if !desktop {
        return (WIDTH, HEIGHT);
    }
    let theme = settings.theme.as_deref().unwrap_or("island");
    let height = match (settings.mode.as_str(), theme) {
        ("mini", "jelly" | "thorns" | "thorns_ink" | "zine") => 196,
        ("mini", _) => 158,
        (_, "island" | "glass" | "mist" | "ticket" | "xp" | "panorama") => 196,
        (_, "orbit") => 340,
        (_, "cassette") => 292,
        // Portrait artwork includes the full square cover above the labels.
        // A landscape height shrinks the artist line to about six pixels.
        (_, "jelly") => 510,
        _ => 480,
    };
    (DESKTOP_WIDTH, height + if settings.locked { 0 } else { 52 })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Bounds {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Bounds {
    pub fn desktop_hit(self, x: i32, y: i32) -> Target {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return Target::Outside;
        }
        let x = x * DESKTOP_WIDTH / self.w;
        let bottom = (self.h - y) * DESKTOP_WIDTH / self.w;
        match (x, bottom) {
            (168..=207, 8..=48) => Target::Previous,
            (208..=247, 8..=48) => Target::Pause,
            (248..=287, 8..=48) => Target::Next,
            (288..=327, 8..=48) => Target::Lock,
            (328..=367, 8..=48) => Target::Close,
            (492.., 0..=48) => Target::Resize,
            _ => Target::Move,
        }
    }

    pub fn hit(self, x: i32, y: i32) -> Target {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return Target::Outside;
        }
        let x = x * WIDTH / self.w;
        let y = y * HEIGHT / self.h;
        match (x, y) {
            (348.., 80..) => Target::Resize,
            (302..=331, 4..=36) => Target::Lock,
            (332..=364, 4..=36) => Target::Close,
            (219..=254, 49..=84) => Target::Previous,
            (255..=292, 49..=84) => Target::Pause,
            (293..=328, 49..=84) => Target::Next,
            _ => Target::Move,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Outside,
    Move,
    Resize,
    Previous,
    Pause,
    Next,
    Lock,
    Close,
}

impl Target {
    pub fn name(self) -> &'static str {
        match self {
            Self::Previous => "previous",
            Self::Next => "next",
            Self::Pause => "pause",
            Self::Lock => "lock",
            Self::Close => "close",
            Self::Resize => "resize",
            _ => "",
        }
    }
}

pub(super) struct Monitor {
    work: RECT,
    dpi: u32,
}

impl Monitor {
    pub fn at((x, y): (i32, i32)) -> Option<Self> {
        unsafe {
            let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return None;
            }
            let mut dpi = 96;
            let mut vertical = 96;
            if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut vertical) != 0 {
                dpi = 96;
            }
            Some(Self {
                work: info.rcWork,
                dpi: dpi.clamp(48, 768),
            })
        }
    }

    pub fn resized_scale(&self, width: i32, desktop: bool) -> i32 {
        let base = if desktop { DESKTOP_WIDTH } else { WIDTH };
        ((width as f64 * 9600. / (base as f64 * self.dpi as f64)).round() as i32)
            .clamp(MIN_SCALE, MAX_SCALE)
    }

    pub fn place(&self, settings: &Settings, snap: bool, desktop: bool) -> Bounds {
        let r = self.work;
        let (width, height) = canvas(settings, desktop);
        let scale = (self.dpi as f64 / 96. * settings.scale as f64 / 100.)
            .min((r.right - r.left) as f64 / width as f64)
            .min((r.bottom - r.top) as f64 / height as f64);
        let px = |n: i32| (n as f64 * scale).round() as i32;
        let (w, h) = (px(width).max(1), px(height).max(1));
        let axis = |v: i32, lo: i32, hi: i32| {
            let v = v.clamp(lo, hi.max(lo));
            if snap && v - lo <= px(12) {
                lo
            } else if snap && hi - v <= px(12) {
                hi.max(lo)
            } else {
                v
            }
        };
        let (x, y) = settings
            .position
            .unwrap_or((r.right - w - px(24), r.top + px(24)));
        Bounds {
            x: axis(x, r.left, r.right - w),
            y: axis(y, r.top, r.bottom - h),
            w,
            h,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portrait_covers_leave_space_for_text_and_collapse_to_mini() {
        for theme in [
            "deck",
            "snapshot",
            "turntable",
            "garden",
            "cat",
            "jelly",
            "pulse",
            "shards",
            "zine",
        ] {
            let mut s = Settings {
                theme: Some(theme.into()),
                locked: true,
                ..Default::default()
            };
            let full = canvas(&s, true);
            assert!(full.1 >= 480);
            s.mode = "auto".into();
            assert_eq!(canvas(&s, true), full);
            s.mode = "mini".into();
            assert!(canvas(&s, true).1 <= 196);
            s.locked = false;
            assert!(canvas(&s, true).1 <= 248);
        }
    }

    #[test]
    fn desktop_controls_follow_dpi_and_leave_the_widget_draggable() {
        let mut settings = Settings::default();
        for dpi in [96, 120, 144, 192] {
            let m = Monitor {
                work: RECT {
                    left: -2048,
                    top: -600,
                    right: 0,
                    bottom: 600,
                },
                dpi,
            };
            for scale in [75, 100, 130, 180] {
                settings.scale = scale;
                let b = m.place(&settings, false, true);
                assert_eq!(m.resized_scale(b.w, true), scale);
                for (x, target) in [
                    (188, Target::Previous),
                    (228, Target::Pause),
                    (268, Target::Next),
                    (308, Target::Lock),
                    (348, Target::Close),
                    (512, Target::Resize),
                ] {
                    let x = x * b.w / DESKTOP_WIDTH;
                    assert_eq!(b.desktop_hit(x, b.h - 28 * b.w / DESKTOP_WIDTH), target);
                    assert_eq!(b.desktop_hit(x, b.h / 2), Target::Move);
                }
                assert_eq!(b.desktop_hit(b.w, 12), Target::Outside);
            }
        }
    }
    #[test]
    fn rescues_an_unplugged_monitor_and_snaps_at_the_scaled_edge() {
        let m = Monitor {
            work: RECT {
                left: -1920,
                top: -300,
                right: 0,
                bottom: 740,
            },
            dpi: 144,
        };
        let mut settings = Settings {
            position: Some((i32::MAX, i32::MIN)),
            ..Default::default()
        };
        let rect = m.place(&settings, false, false);
        assert_eq!(
            rect,
            Bounds {
                x: -558,
                y: -300,
                w: 558,
                h: 156
            }
        );
        assert_eq!(m.resized_scale(rect.w, false), 100);
        for (inset, want) in [(17, 0), (18, 0), (19, 19)] {
            settings.position = Some((-1920 + inset, 740 - 156 - inset));
            let b = m.place(&settings, true, false);
            assert_eq!((b.x, b.y), (-1920 + want, 740 - 156 - want));
        }
        settings.scale = MAX_SCALE;
        let small = Monitor {
            work: RECT {
                left: 10,
                top: 0,
                right: 310,
                bottom: 175,
            },
            dpi: 192,
        };
        let b = small.place(&settings, true, false);
        assert_eq!((b.x, b.w), (10, 300));
        assert!(b.y >= 0 && b.y + b.h <= 175);
    }
    #[test]
    fn hit_targets_scale_and_releasing_outside_is_harmless() {
        use Target::*;
        for scale in [1, 2, 3] {
            let b = Bounds {
                x: 0,
                y: 0,
                w: WIDTH * scale,
                h: HEIGHT * scale,
            };
            for (x, y, target) in [
                (236, 67, Previous),
                (273, 67, Pause),
                (310, 67, Next),
                (316, 20, Lock),
                (348, 20, Close),
                (356, 89, Resize),
                (100, 12, Move),
                (-1, 12, Outside),
                (WIDTH, 0, Outside),
                (0, HEIGHT, Outside),
            ] {
                assert_eq!(b.hit(x * scale, y * scale), target);
            }
        }
    }
}
