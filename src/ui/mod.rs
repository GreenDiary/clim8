pub mod settings_card;
pub mod tray_menu;
pub mod weather_card;

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1RenderTarget, ID2D1SolidColorBrush,
    D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_PARAGRAPH_ALIGNMENT, DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW,
    MonitorFromPoint, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, UpdateLayeredWindow, ULW_ALPHA};

pub const WM_MOUSELEAVE: u32 = 0x02A3;

pub const COL_CLEAR: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.0,
};

pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub outer_bg: D2D1_COLOR_F,
    pub outer_border: D2D1_COLOR_F,
    pub surface: D2D1_COLOR_F,
    pub surface_today: D2D1_COLOR_F,
    pub sun_pill_bg: D2D1_COLOR_F,
    pub sun_pill_text: D2D1_COLOR_F,
    pub sun_pill_dash: D2D1_COLOR_F,
    pub primary_text: D2D1_COLOR_F,
    pub secondary_text: D2D1_COLOR_F,
    pub hover_bg: D2D1_COLOR_F,
    pub press_bg: D2D1_COLOR_F,
    pub icon_badge: D2D1_COLOR_F,
    pub toggle_off: D2D1_COLOR_F,
    pub toggle_on: D2D1_COLOR_F,
    pub toggle_thumb: D2D1_COLOR_F,
}

impl ThemePalette {
    pub const fn for_mode(is_dark: bool) -> Self {
        if is_dark {
            // Sleek charcoal dark theme matching the bottom reference card
            Self {
                outer_bg: rgba(0x21, 0x23, 0x28, 1.0),
                outer_border: rgba(0x36, 0x39, 0x42, 1.0),
                surface: rgba(0x33, 0x36, 0x3D, 1.0),
                surface_today: rgba(0x3E, 0x42, 0x4B, 1.0),
                sun_pill_bg: rgba(0x16, 0x18, 0x1C, 1.0),
                sun_pill_text: rgba(0xF0, 0xF3, 0xF8, 1.0),
                sun_pill_dash: rgba(0x64, 0x6A, 0x76, 1.0),
                primary_text: rgba(0xF4, 0xF6, 0xFA, 1.0),
                secondary_text: rgba(0xA4, 0xAB, 0xB8, 1.0),
                hover_bg: rgba(0x43, 0x47, 0x52, 1.0),
                press_bg: rgba(0x4E, 0x53, 0x60, 1.0),
                icon_badge: rgba(0x2B, 0x2E, 0x35, 1.0),
                toggle_off: rgba(0x47, 0x4C, 0x57, 1.0),
                toggle_on: rgba(0x7C, 0x8F, 0xF8, 1.0),
                toggle_thumb: rgba(0xF8, 0xFA, 0xFC, 1.0),
            }
        } else {
            // Clean soft-light theme with high-contrast dark sun pill matching the top reference
            Self {
                outer_bg: rgba(0xEC, 0xEE, 0xF2, 1.0),
                outer_border: rgba(0xD3, 0xD8, 0xE2, 1.0),
                surface: rgba(0xFF, 0xFF, 0xFF, 1.0),
                surface_today: rgba(0xF5, 0xF7, 0xFB, 1.0),
                sun_pill_bg: rgba(0x1C, 0x1E, 0x24, 1.0),
                sun_pill_text: rgba(0xF5, 0xF7, 0xFA, 1.0),
                sun_pill_dash: rgba(0x6A, 0x71, 0x7E, 1.0),
                primary_text: rgba(0x1A, 0x1D, 0x24, 1.0),
                secondary_text: rgba(0x63, 0x6B, 0x7A, 1.0),
                hover_bg: rgba(0xDF, 0xE4, 0xEC, 1.0),
                press_bg: rgba(0xD0, 0xD7, 0xE2, 1.0),
                icon_badge: rgba(0xE6, 0xEA, 0xF2, 1.0),
                toggle_off: rgba(0xC2, 0xC9, 0xD6, 1.0),
                toggle_on: rgba(0x5B, 0x72, 0xF2, 1.0),
                toggle_thumb: rgba(0xFF, 0xFF, 0xFF, 1.0),
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DipRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl DipRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    pub fn to_d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }

    pub fn to_rounded(&self, radius: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: self.to_d2d(),
            radiusX: radius,
            radiusY: radius,
        }
    }
}

/// Reusable per-window layered GDI DIB + Direct2D DC render target.
/// Reusing a single surface across hover/click repaints avoids allocating a new
/// DIB section and Direct2D render target on every mouse move and keeps RAM flat.
pub struct LayeredSurface {
    dc_target: Option<ID2D1DCRenderTarget>,
    mem_dc: HDC,
    dib: HBITMAP,
    old_obj: HGDIOBJ,
    px_w: i32,
    px_h: i32,
}

impl LayeredSurface {
    pub fn create(
        hwnd: HWND,
        width_dip: f32,
        height_dip: f32,
        d2d: &ID2D1Factory,
    ) -> Option<Self> {
        let scale = dpi_scale(hwnd);
        let px_w = (width_dip * scale).round() as i32;
        let px_h = (height_dip * scale).round() as i32;
        if px_w <= 0 || px_h <= 0 {
            return None;
        }

        unsafe {
            let screen_dc = GetDC(HWND::default());
            let mem_dc = CreateCompatibleDC(screen_dc);
            let _ = ReleaseDC(HWND::default(), screen_dc);
            if mem_dc.is_invalid() {
                return None;
            }

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: px_w,
                    biHeight: -px_h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let Ok(dib) = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(mem_dc);
                return None;
            };
            let old_obj = SelectObject(mem_dc, dib);

            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0 * scale,
                dpiY: 96.0 * scale,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };

            let Ok(dc_target) = d2d.CreateDCRenderTarget(&props) else {
                SelectObject(mem_dc, old_obj);
                let _ = DeleteObject(dib);
                let _ = DeleteDC(mem_dc);
                return None;
            };

            let bind_rect = RECT {
                left: 0,
                top: 0,
                right: px_w,
                bottom: px_h,
            };
            if dc_target.BindDC(mem_dc, &bind_rect).is_err() {
                drop(dc_target);
                SelectObject(mem_dc, old_obj);
                let _ = DeleteObject(dib);
                let _ = DeleteDC(mem_dc);
                return None;
            }

            Some(Self {
                dc_target: Some(dc_target),
                mem_dc,
                dib,
                old_obj,
                px_w,
                px_h,
            })
        }
    }

    pub fn matches_size(&self, hwnd: HWND, width_dip: f32, height_dip: f32) -> bool {
        let scale = dpi_scale(hwnd);
        let px_w = (width_dip * scale).round() as i32;
        let px_h = (height_dip * scale).round() as i32;
        self.px_w == px_w && self.px_h == px_h
    }

    /// Renders into the cached DIB via Direct2D and presents via `UpdateLayeredWindow`.
    /// Returns `false` if `EndDraw` failed (e.g. `D2DERR_RECREATE_TARGET`) so callers
    /// can drop and recreate the surface.
    pub fn render<F>(&self, hwnd: HWND, draw_fn: F) -> bool
    where
        F: FnOnce(&ID2D1RenderTarget),
    {
        let Some(ref dc_target) = self.dc_target else {
            return false;
        };
        unsafe {
            let rt: &ID2D1RenderTarget = dc_target;
            rt.BeginDraw();
            rt.Clear(Some(&COL_CLEAR));
            draw_fn(rt);
            if rt.EndDraw(None, None).is_err() {
                return false;
            }

            let screen_dc = GetDC(HWND::default());
            let size = SIZE {
                cx: self.px_w,
                cy: self.px_h,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };

            let _ = UpdateLayeredWindow(
                hwnd,
                screen_dc,
                None,
                Some(&size),
                self.mem_dc,
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            let _ = ReleaseDC(HWND::default(), screen_dc);
            true
        }
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        // Release the Direct2D DC render target before destroying the GDI DC/DIB it is bound to.
        self.dc_target = None;
        unsafe {
            SelectObject(self.mem_dc, self.old_obj);
            let _ = DeleteObject(self.dib);
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

pub fn dpi_scale(hwnd: HWND) -> f32 {
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        if dpi == 0 {
            1.0
        } else {
            dpi as f32 / 96.0
        }
    }
}

pub fn cursor_pos() -> POINT {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    pt
}

pub fn monitor_work_area(pt: POINT) -> RECT {
    unsafe {
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            info.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        }
    }
}

pub fn trim_working_set() {
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

pub fn create_d2d_factory() -> Option<ID2D1Factory> {
    unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok() }
}

pub fn create_dwrite_factory() -> Option<IDWriteFactory> {
    unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok() }
}

pub fn make_text_format(
    dwrite: &IDWriteFactory,
    size_dip: f32,
    weight: DWRITE_FONT_WEIGHT,
    h_align: DWRITE_TEXT_ALIGNMENT,
    v_align: DWRITE_PARAGRAPH_ALIGNMENT,
    single_line_ellipsis: bool,
) -> Option<IDWriteTextFormat> {
    unsafe {
        let fmt = dwrite
            .CreateTextFormat(
                w!("Segoe UI"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size_dip,
                w!("en-us"),
            )
            .ok()?;
        let _ = fmt.SetTextAlignment(h_align);
        let _ = fmt.SetParagraphAlignment(v_align);
        if single_line_ellipsis {
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            if let Ok(ellipsis) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let _ = fmt.SetTrimming(&trimming, &ellipsis);
            }
        }
        Some(fmt)
    }
}

/// Measures the single-line rendered width of `text` (clamped to `max_width`).
pub fn measure_text_width(
    dwrite: &IDWriteFactory,
    text: &str,
    size_dip: f32,
    weight: DWRITE_FONT_WEIGHT,
    max_width: f32,
) -> f32 {
    unsafe {
        let Some(fmt) = make_text_format(
            dwrite,
            size_dip,
            weight,
            windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_LEADING,
            windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            false,
        ) else {
            return (text.chars().count() as f32 * size_dip * 0.55).min(max_width);
        };
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let Ok(layout) = dwrite.CreateTextLayout(&wide, &fmt, 4096.0, size_dip * 2.0) else {
            return (text.chars().count() as f32 * size_dip * 0.55).min(max_width);
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        if layout.GetMetrics(&mut metrics).is_ok() {
            metrics.width.min(max_width)
        } else {
            (text.chars().count() as f32 * size_dip * 0.55).min(max_width)
        }
    }
}

/// Measures the unconstrained single-line width of `text` (used to pick an auto-fit font size).
pub fn measure_text_unconstrained(
    dwrite: &IDWriteFactory,
    text: &str,
    size_dip: f32,
    weight: DWRITE_FONT_WEIGHT,
) -> f32 {
    measure_text_width(dwrite, text, size_dip, weight, 4096.0)
}

pub fn draw_text(
    rt: &ID2D1RenderTarget,
    dwrite: &IDWriteFactory,
    text: &str,
    rect: DipRect,
    size_dip: f32,
    weight: DWRITE_FONT_WEIGHT,
    color: D2D1_COLOR_F,
    h_align: DWRITE_TEXT_ALIGNMENT,
    v_align: DWRITE_PARAGRAPH_ALIGNMENT,
) {
    draw_text_inner(rt, dwrite, text, rect, size_dip, weight, color, h_align, v_align, false);
}

/// Draws single-line text with automatic DirectWrite ellipsis (`…`) trimming if it overflows `rect`.
pub fn draw_text_ellipsis(
    rt: &ID2D1RenderTarget,
    dwrite: &IDWriteFactory,
    text: &str,
    rect: DipRect,
    size_dip: f32,
    weight: DWRITE_FONT_WEIGHT,
    color: D2D1_COLOR_F,
    h_align: DWRITE_TEXT_ALIGNMENT,
    v_align: DWRITE_PARAGRAPH_ALIGNMENT,
) {
    draw_text_inner(rt, dwrite, text, rect, size_dip, weight, color, h_align, v_align, true);
}

fn draw_text_inner(
    rt: &ID2D1RenderTarget,
    dwrite: &IDWriteFactory,
    text: &str,
    rect: DipRect,
    size_dip: f32,
    weight: DWRITE_FONT_WEIGHT,
    color: D2D1_COLOR_F,
    h_align: DWRITE_TEXT_ALIGNMENT,
    v_align: DWRITE_PARAGRAPH_ALIGNMENT,
    single_line_ellipsis: bool,
) {
    unsafe {
        let Some(fmt) = make_text_format(
            dwrite,
            size_dip,
            weight,
            h_align,
            v_align,
            single_line_ellipsis,
        ) else {
            return;
        };
        let Ok(brush) = rt.CreateSolidColorBrush(&color, None) else {
            return;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        rt.DrawText(
            &wide,
            &fmt,
            &rect.to_d2d(),
            &brush,
            windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

pub fn draw_fallback_cloud(rt: &ID2D1RenderTarget, rect: DipRect) {
    unsafe {
        let Ok(brush): Result<ID2D1SolidColorBrush, _> =
            rt.CreateSolidColorBrush(&rgba(0xB8, 0xC7, 0xDE, 0.9), None)
        else {
            return;
        };
        let cx = rect.x + rect.w * 0.5;
        let cy = rect.y + rect.h * 0.55;
        let r = rect.w.min(rect.h) * 0.24;
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: cx - r * 0.55,
                    y: cy,
                },
                radiusX: r * 0.8,
                radiusY: r * 0.72,
            },
            &brush,
        );
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: cx + r * 0.55,
                    y: cy + r * 0.08,
                },
                radiusX: r * 0.72,
                radiusY: r * 0.65,
            },
            &brush,
        );
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: cx,
                    y: cy - r * 0.35,
                },
                radiusX: r * 0.85,
                radiusY: r * 0.8,
            },
            &brush,
        );
    }
}

/// Draws a crisp sunrise (up arrow) or sunset (down arrow) horizon icon matching the reference pill.
pub fn draw_sun_event_icon(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    is_sunrise: bool,
    color: D2D1_COLOR_F,
) {
    unsafe {
        let Ok(brush) = rt.CreateSolidColorBrush(&color, None) else {
            return;
        };
        let horizon_y = cy + 1.5;
        // Horizon line
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx - 8.0,
                y: horizon_y,
            },
            D2D_POINT_2F {
                x: cx + 8.0,
                y: horizon_y,
            },
            &brush,
            1.2,
            None,
        );
        // Sun dome
        rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: cx,
                    y: horizon_y - 1.5,
                },
                radiusX: 3.6,
                radiusY: 3.2,
            },
            &brush,
            1.2,
            None,
        );
        // 3 rays above sun
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx,
                y: horizon_y - 8.5,
            },
            D2D_POINT_2F {
                x: cx,
                y: horizon_y - 6.2,
            },
            &brush,
            1.1,
            None,
        );
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx - 6.0,
                y: horizon_y - 6.5,
            },
            D2D_POINT_2F {
                x: cx - 4.4,
                y: horizon_y - 4.9,
            },
            &brush,
            1.1,
            None,
        );
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx + 6.0,
                y: horizon_y - 6.5,
            },
            D2D_POINT_2F {
                x: cx + 4.4,
                y: horizon_y - 4.9,
            },
            &brush,
            1.1,
            None,
        );
        // Small vertical arrow below horizon
        let y_top = horizon_y + 2.5;
        let y_bot = horizon_y + 7.2;
        rt.DrawLine(
            D2D_POINT_2F { x: cx, y: y_top },
            D2D_POINT_2F { x: cx, y: y_bot },
            &brush,
            1.1,
            None,
        );
        if is_sunrise {
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - 2.3,
                    y: y_top + 2.2,
                },
                D2D_POINT_2F { x: cx, y: y_top },
                &brush,
                1.1,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx + 2.3,
                    y: y_top + 2.2,
                },
                D2D_POINT_2F { x: cx, y: y_top },
                &brush,
                1.1,
                None,
            );
        } else {
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - 2.3,
                    y: y_bot - 2.2,
                },
                D2D_POINT_2F { x: cx, y: y_bot },
                &brush,
                1.1,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx + 2.3,
                    y: y_bot - 2.2,
                },
                D2D_POINT_2F { x: cx, y: y_bot },
                &brush,
                1.1,
                None,
            );
        }
    }
}

/// Draws a soft raincloud icon inside the Rain probability pill.
pub fn draw_rain_pill_icon(rt: &ID2D1RenderTarget, cx: f32, cy: f32, is_dark: bool) {
    unsafe {
        let cloud_col = if is_dark {
            rgba(0xB8, 0xC1, 0xCF, 0.95)
        } else {
            rgba(0x7B, 0x86, 0x99, 0.95)
        };
        let drop_col = rgba(0x6D, 0xA8, 0xF7, 1.0);
        if let Ok(cb) = rt.CreateSolidColorBrush(&cloud_col, None) {
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: cx - 4.2,
                        y: cy - 0.5,
                    },
                    radiusX: 4.5,
                    radiusY: 4.0,
                },
                &cb,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: cx + 4.0,
                        y: cy + 0.2,
                    },
                    radiusX: 4.0,
                    radiusY: 3.4,
                },
                &cb,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: cx,
                        y: cy - 3.0,
                    },
                    radiusX: 5.0,
                    radiusY: 4.4,
                },
                &cb,
            );
        }
        if let Ok(db) = rt.CreateSolidColorBrush(&drop_col, None) {
            for dx in [-3.5_f32, 0.0, 3.5] {
                rt.DrawLine(
                    D2D_POINT_2F {
                        x: cx + dx,
                        y: cy + 4.5,
                    },
                    D2D_POINT_2F {
                        x: cx + dx - 1.0,
                        y: cy + 7.5,
                    },
                    &db,
                    1.4,
                    None,
                );
            }
        }
    }
}

/// Draws a small moon (dark mode) or sun (light mode) icon inside the Settings theme badge.
pub fn draw_theme_badge_icon(rt: &ID2D1RenderTarget, cx: f32, cy: f32, is_dark: bool) {
    unsafe {
        if is_dark {
            // Blue-purple crescent moon
            if let Ok(moon) = rt.CreateSolidColorBrush(&rgba(0x9E, 0xB3, 0xFF, 1.0), None) {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: 6.2,
                        radiusY: 6.2,
                    },
                    &moon,
                );
            }
            if let Ok(cut) = rt.CreateSolidColorBrush(&rgba(0x2B, 0x2E, 0x35, 1.0), None) {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: cx + 3.0,
                            y: cy - 2.0,
                        },
                        radiusX: 5.2,
                        radiusY: 5.2,
                    },
                    &cut,
                );
            }
        } else {
            // Crisp sun for light mode
            if let Ok(sun) = rt.CreateSolidColorBrush(&rgba(0xF5, 0x9E, 0x0B, 1.0), None) {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: 4.4,
                        radiusY: 4.4,
                    },
                    &sun,
                );
                for (dx, dy) in [
                    (0.0, -7.2),
                    (0.0, 7.2),
                    (-7.2, 0.0),
                    (7.2, 0.0),
                    (-5.0, -5.0),
                    (5.0, -5.0),
                    (-5.0, 5.0),
                    (5.0, 5.0),
                ] {
                    rt.DrawLine(
                        D2D_POINT_2F {
                            x: cx + dx * 0.72,
                            y: cy + dy * 0.72,
                        },
                        D2D_POINT_2F {
                            x: cx + dx,
                            y: cy + dy,
                        },
                        &sun,
                        1.3,
                        None,
                    );
                }
            }
        }
    }
}
