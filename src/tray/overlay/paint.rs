//! The only persistent image is one small, square album cover. All drawing
//! is on the tray thread. GDI+ draws premultiplied pixels into a top-down DIB.
use super::{
    Track,
    layout::{Bounds, HEIGHT, Target, WIDTH},
    text, wide,
};
use anyhow::{Result, ensure};
use std::{
    io,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Gdi::*, GdiPlus::*},
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

// GdiplusPixelFormats.h defines PixelFormat32bppPARGB as format index 11.
const PARGB: i32 = 11 | (32 << 8) | (PixelFormatGDI | PixelFormatAlpha | PixelFormatPAlpha) as i32;
const WHITE: u32 = 0xfffaf9ff;
const MUTED: u32 = 0xffbbb9ca;
const LILAC: u32 = 0xffc7b1ff;
const DARK: u32 = 0xff171625;

pub(super) struct Runtime(usize);
impl Runtime {
    pub fn start() -> Result<Self> {
        let mut token = 0;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            SuppressExternalCodecs: 1,
            ..Default::default()
        };
        ensure!(
            unsafe { GdiplusStartup(&mut token, &input, null_mut()) } == 0,
            "GDI+"
        );
        Result::Ok(Self(token))
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe { GdiplusShutdown(self.0) }
    }
}

pub(super) struct Image(*mut GpImage);
impl Drop for Image {
    fn drop(&mut self) {
        unsafe {
            GdipDisposeImage(self.0);
        }
    }
}
struct Canvas<'a>(*mut GpGraphics, std::marker::PhantomData<&'a Image>);
impl Drop for Canvas<'_> {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteGraphics(self.0);
        }
    }
}

impl Image {
    // Non-null pixels must remain writable for w * h * 4 bytes until drop.
    unsafe fn new(w: i32, h: i32, pixels: *const u8) -> Result<Self> {
        let mut bitmap = null_mut();
        ensure!(
            unsafe { GdipCreateBitmapFromScan0(w, h, w * 4, PARGB, pixels, &mut bitmap) } == 0,
            "GDI+ bitmap"
        );
        Result::Ok(Self(bitmap.cast()))
    }
    fn canvas(&self) -> Result<Canvas<'_>> {
        unsafe {
            let mut graphics = null_mut();
            ensure!(
                GdipGetImageGraphicsContext(self.0, &mut graphics) == 0,
                "GDI+ canvas"
            );
            let canvas = Canvas(graphics, std::marker::PhantomData);
            GdipSetPageUnit(graphics, UnitPixel);
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetTextRenderingHint(graphics, TextRenderingHintAntiAliasGridFit);
            GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
            GdipGraphicsClear(graphics, 0);
            Result::Ok(canvas)
        }
    }

    pub fn cover(path: &std::path::Path) -> Option<Self> {
        use std::os::windows::ffi::OsStrExt;
        let file: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        unsafe {
            let mut raw = null_mut();
            if GdipLoadImageFromFile(file.as_ptr(), &mut raw) != 0 {
                return None;
            }
            let source = Image(raw);
            let (mut width, mut height) = (0, 0);
            GdipGetImageWidth(source.0, &mut width);
            GdipGetImageHeight(source.0, &mut height);
            if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
                return None;
            }
            let side = width.min(height);
            let out = Self::new(256, 256, null()).ok()?;
            let canvas = out.canvas().ok()?;
            let status = GdipDrawImageRectRect(
                canvas.0,
                source.0,
                0.,
                0.,
                256.,
                256.,
                (width - side) as f32 / 2.,
                (height - side) as f32 / 2.,
                side as f32,
                side as f32,
                UnitPixel,
                null(),
                0,
                null_mut(),
            );
            drop(canvas);
            (status == 0).then_some(out)
        }
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> RectF {
    RectF {
        X: x,
        Y: y,
        Width: w,
        Height: h,
    }
}

fn path(rect: RectF, r: f32, draw: impl FnOnce(*mut GpPath)) {
    unsafe {
        let mut p = null_mut();
        if GdipCreatePath(FillModeAlternate, &mut p) != 0 {
            return;
        }
        let d = r * 2.;
        let x = rect.X;
        let y = rect.Y;
        let right = x + rect.Width - d;
        let bottom = y + rect.Height - d;
        for (x, y, angle) in [
            (x, y, 180.),
            (right, y, 270.),
            (right, bottom, 0.),
            (x, bottom, 90.),
        ] {
            GdipAddPathArc(p, x, y, d, d, angle, 90.);
        }
        GdipClosePathFigure(p);
        draw(p);
        GdipDeletePath(p);
    }
}

fn solid(color: u32, draw: impl FnOnce(*mut GpBrush)) {
    unsafe {
        let mut brush = null_mut();
        if GdipCreateSolidFill(color, &mut brush) == 0 {
            draw(brush.cast());
            GdipDeleteBrush(brush.cast());
        }
    }
}

impl Canvas<'_> {
    fn fill(&self, bounds: RectF, r: f32, color: u32) {
        solid(color, |brush| unsafe {
            if r == 0. {
                GdipFillRectangle(
                    self.0,
                    brush,
                    bounds.X,
                    bounds.Y,
                    bounds.Width,
                    bounds.Height,
                );
            } else {
                path(bounds, r, |p| {
                    GdipFillPath(self.0, brush, p);
                });
            }
        })
    }
    fn disk(&self, x: f32, y: f32, r: f32, color: u32) {
        solid(color, |b| unsafe {
            GdipFillEllipse(self.0, b, x - r, y - r, 2. * r, 2. * r);
        })
    }
    fn triangle(&self, x: f32, y: f32, half: f32, dir: f32, color: u32) {
        let base = x - half * dir * 0.68;
        let pts = [
            PointF {
                X: base,
                Y: y - half,
            },
            PointF {
                X: base,
                Y: y + half,
            },
            PointF {
                X: x + half * dir,
                Y: y,
            },
        ];
        solid(color, |b| unsafe {
            GdipFillPolygon(self.0, b, pts.as_ptr(), 3, FillModeAlternate);
        })
    }
    fn lines(&self, color: u32, width: f32, lines: &[[f32; 4]]) {
        unsafe {
            let mut pen = null_mut();
            if GdipCreatePen1(color, width, UnitPixel, &mut pen) != 0 {
                return;
            }
            for &[x, y, x2, y2] in lines {
                GdipDrawLine(self.0, pen, x, y, x2, y2);
            }
            GdipDeletePen(pen);
        }
    }
    fn label(&self, bounds: RectF, content: &str, size: f32, color: u32, bold: bool) {
        unsafe {
            let mut family = null_mut();
            if GdipCreateFontFamilyFromName(w!("Segoe UI"), null_mut(), &mut family) != 0 {
                return;
            }
            let mut font = null_mut();
            if GdipCreateFont(
                family,
                size,
                if bold {
                    FontStyleBold
                } else {
                    FontStyleRegular
                },
                UnitPixel,
                &mut font,
            ) == 0
            {
                let mut format = null_mut();
                if GdipCreateStringFormat(StringFormatFlagsNoWrap, 0, &mut format) == 0 {
                    GdipSetStringFormatTrimming(format, StringTrimmingEllipsisCharacter);
                    GdipSetStringFormatLineAlign(format, StringAlignmentCenter);
                    let value = wide(content);
                    solid(color, |brush| {
                        GdipDrawString(self.0, value.as_ptr(), -1, font, &bounds, format, brush);
                    });
                    GdipDeleteStringFormat(format);
                }
                GdipDeleteFont(font);
            }
            GdipDeleteFontFamily(family);
        }
    }
    fn lock(&self, x: f32, y: f32, locked: bool) {
        let color = if locked { LILAC } else { WHITE };
        self.fill(rect(x - 5.5, y - 1., 11., 8.), 2., color);
        self.fill(rect(x - 0.8, y + 1., 1.6, 3.8), 0.7, DARK);
        let offset = if locked { 0. } else { 5. };
        unsafe {
            let mut pen = null_mut();
            if GdipCreatePen1(color, 1.7, UnitPixel, &mut pen) == 0 {
                GdipDrawArc(self.0, pen, x - 3.5 + offset, y - 7., 7., 8., 180., 180.);
                GdipDrawLine(self.0, pen, x - 3.5 + offset, y - 3., x - 3.5 + offset, y);
                if locked {
                    GdipDrawLine(self.0, pen, x + 3.5, y - 3., x + 3.5, y);
                }
                GdipDeletePen(pen);
            }
        }
    }
    fn controls(&self, track: &Track, hover: Target) {
        for (button, x, y) in [
            (Target::Previous, 236., 67.),
            (Target::Next, 310., 67.),
            (Target::Lock, 316., 20.),
            (Target::Close, 348., 20.),
        ] {
            if hover == button {
                self.disk(x, y, 13., 0x30ffffff);
            }
        }
        self.lock(316., 20., false);
        self.lines(
            WHITE,
            1.65,
            &[[343.5, 15.5, 352.5, 24.5], [343.5, 24.5, 352.5, 15.5]],
        );
        for (x, dir) in [(236., -1.), (310., 1.)] {
            self.triangle(x - dir, 67., 5.9, dir, WHITE);
            self.fill(rect(x + dir * 6. - 1., 61., 2., 12.), 0.8, WHITE);
        }
        self.disk(
            273.,
            67.,
            15.,
            if hover == Target::Pause { WHITE } else { LILAC },
        );
        if track.paused {
            self.triangle(273., 67., 6.5, 1., DARK);
        } else {
            for x in [268., 274.5] {
                self.fill(rect(x, 61., 3.5, 12.), 1.3, DARK);
            }
        }
        self.lines(
            if hover == Target::Resize {
                WHITE
            } else {
                0x90ffffff
            },
            1.4,
            &[[349., 90., 358., 81.], [354., 91., 359., 86.]],
        );
    }
    fn card(&self, track: &Track, locked: bool, hover: Target, photo: Option<&Image>) {
        let box_ = rect(1., 1., WIDTH as f32 - 2., HEIGHT as f32 - 2.);
        self.fill(box_, 23., 0x8069647e);
        let inner = rect(2., 2., WIDTH as f32 - 4., HEIGHT as f32 - 4.);
        self.fill(inner, 22., DARK);
        unsafe {
            let mut gradient = null_mut();
            if GdipCreateLineBrushFromRect(
                &inner,
                0xff29243b,
                0xff111118,
                LinearGradientModeForwardDiagonal,
                WrapModeTile,
                &mut gradient,
            ) == 0
            {
                path(inner, 22., |p| {
                    GdipFillPath(self.0, gradient.cast(), p);
                });
                GdipDeleteBrush(gradient.cast());
            }
        }
        let art = rect(12., 12., 80., 80.);
        if let Some(photo) = photo {
            path(art, 15., |p| unsafe {
                GdipSetClipPath(self.0, p, CombineModeReplace);
                GdipDrawImageRect(self.0, photo.0, art.X, art.Y, art.Width, art.Height);
                GdipResetClip(self.0);
            });
        } else {
            self.fill(art, 15., 0xff42395f);
            self.disk(52., 52., 30., 0xff191823);
            self.disk(52., 52., 23., 0xff28253a);
            self.disk(52., 52., 21., 0xff191823);
            self.disk(52., 52., 11., LILAC);
            self.disk(52., 52., 3., DARK);
        }
        self.label(
            rect(101., 8., if locked { 225. } else { 195. }, 25.),
            &track.title,
            15.5,
            WHITE,
            true,
        );
        self.label(
            rect(101., 31., 245., 20.),
            &track.artist,
            12.5,
            MUTED,
            false,
        );
        self.label(
            rect(101., 55., if locked { 228. } else { 114. }, 22.),
            &track.clock(),
            12.5,
            WHITE,
            false,
        );
        if locked {
            self.lock(345., 20., true);
            if track.paused {
                self.label(
                    rect(270., 55., 85., 22.),
                    text("Пауза", "Paused"),
                    12.,
                    LILAC,
                    true,
                );
            }
        } else {
            self.controls(track, hover);
        }
        let length = if locked { 246. } else { 233. };
        self.fill(rect(104., 87., length, 3.), 1.5, 0xff494659);
        if track.duration > 0 {
            let fraction = (track.elapsed as f32 / track.duration as f32).clamp(0., 1.);
            self.fill(rect(104., 87., (length * fraction).max(3.), 3.), 1.5, LILAC);
        }
    }
}

pub(super) fn draw(
    hwnd: HWND,
    b: Bounds,
    opacity: i32,
    track: &Track,
    locked: bool,
    hover: Target,
    cover: Option<&Image>,
) -> Result<()> {
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        ensure!(!dc.is_null(), io::Error::last_os_error());
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: b.w,
                biHeight: -b.h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = null_mut();
        let dib = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
        if dib.is_null() {
            let error = io::Error::last_os_error();
            DeleteDC(dc);
            return Err(error.into());
        }
        let prev = SelectObject(dc, dib);
        let outcome = (|| {
            {
                let image = Image::new(b.w, b.h, pixels.cast())?;
                let canvas = image.canvas()?;
                GdipScaleWorldTransform(
                    canvas.0,
                    b.w as f32 / WIDTH as f32,
                    b.h as f32 / HEIGHT as f32,
                    MatrixOrderPrepend,
                );
                canvas.card(track, locked, hover, cover);
            }
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: (opacity * 255 / 100) as u8,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            ensure!(
                UpdateLayeredWindow(
                    hwnd,
                    null_mut(),
                    &POINT { x: b.x, y: b.y },
                    &SIZE { cx: b.w, cy: b.h },
                    dc,
                    &POINT::default(),
                    0,
                    &blend,
                    ULW_ALPHA
                ) != 0,
                io::Error::last_os_error()
            );
            Result::Ok(())
        })();
        SelectObject(dc, prev);
        DeleteObject(dib);
        DeleteDC(dc);
        outcome
    }
}

#[test]
fn rendered_card_has_transparent_corners_and_visible_labels_and_controls() {
    let _runtime = Runtime::start().unwrap();
    let track = Track {
        eid: 1,
        title: "Северное сияние".into(),
        artist: "Luma Studio".into(),
        elapsed: 83,
        duration: 214,
        paused: false,
    };
    let mut pixels = vec![0u32; (WIDTH * HEIGHT) as usize];
    for locked in [false, true] {
        {
            let image = unsafe { Image::new(WIDTH, HEIGHT, pixels.as_mut_ptr().cast()) }.unwrap();
            image
                .canvas()
                .unwrap()
                .card(&track, locked, Target::Outside, None);
        }
        let pixel = |x: usize, y: usize| pixels[y * WIDTH as usize + x];
        assert_eq!(pixel(0, 0), 0);
        assert_eq!(pixel(120, 54) >> 24, 255);
        let bright = |x, y| pixel(x, y) & 255 > 160;
        assert!((10..32).any(|y| (105..220).any(|x| bright(x, y))));
        assert!(bright(123, 88) && !bright(325, 88));
        assert_eq!(bright(273, 57), !locked);
    }
}
