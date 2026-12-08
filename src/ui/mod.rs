pub mod settings_card;
pub mod tray_menu;
pub mod weather_card;

use windows::core::{w, Interface};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1RenderTarget,
    ID2D1SolidColorBrush, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_PARAGRAPH_ALIGNMENT, DWRITE_TEXT_ALIGNMENT,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW,
    MonitorFromPoint, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, UpdateLayeredWindow, ULW_ALPHA,
};

pub const WM_MOUSELEAVE: u32 = 0x02A3;

// Clim8 dark theme palette (exact match to original XAML)
pub const COL_CARD_BG: D2D1_COLOR_F = rgba(0x11, 0x1A, 0x2B, 1.0);
pub const COL_PRIMARY_TEXT: D2D1_COLOR_F = rgba(0xF5, 0xF7, 0xFB, 1.0);
pub const COL_SECONDARY_TEXT: D2D1_COLOR_F = rgba(0x89, 0x94, 0xA8, 1.0);
pub const COL_DIVIDER: D2D1_COLOR_F = rgba(0x26, 0x31, 0x46, 1.0);
pub const COL_HOVER_CARD: D2D1_COLOR_F = rgba(0x2A, 0x38, 0x54, 0.35);
pub const COL_PRESS_CARD: D2D1_COLOR_F = rgba(0x34, 0x45, 0x5E, 0.55);
pub const COL_HOVER_SOLID: D2D1_COLOR_F = rgba(0x26, 0x31, 0x46, 1.0);
pub const COL_PRESS_SOLID: D2D1_COLOR_F = rgba(0x34, 0x43, 0x5E, 1.0);
pub const COL_ICON_BADGE: D2D1_COLOR_F = rgba(0x17, 0x22, 0x36, 1.0);
pub const COL_TOGGLE_OFF: D2D1_COLOR_F = rgba(0x34, 0x43, 0x5E, 1.0);
pub const COL_TOGGLE_ON: D2D1_COLOR_F = rgba(0x6C, 0xB6, 0xE8, 1.0);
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

/// Releases unused working set pages back to Windows when all windows are closed,
/// keeping tray-idle RAM around 2-4 MB.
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
        Some(fmt)
    }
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
    unsafe {
        let Some(fmt) = make_text_format(dwrite, size_dip, weight, h_align, v_align) else {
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

/// Draws a clean vector cloud fallback when a Google Weather icon has not been cached yet.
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

/// Renders a layered transparent window with per-pixel alpha using Direct2D -> DIB -> UpdateLayeredWindow.
pub fn render_layered_window<F>(
    hwnd: HWND,
    width_dip: f32,
    height_dip: f32,
    d2d: &ID2D1Factory,
    dwrite: &IDWriteFactory,
    draw_fn: F,
) where
    F: FnOnce(&ID2D1RenderTarget, &IDWriteFactory, f32, f32),
{
    let scale = dpi_scale(hwnd);
    let px_w = (width_dip * scale).round() as i32;
    let px_h = (height_dip * scale).round() as i32;
    if px_w <= 0 || px_h <= 0 {
        return;
    }

    unsafe {
        let screen_dc = GetDC(HWND::default());
        let mem_dc = CreateCompatibleDC(screen_dc);

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: px_w,
                biHeight: -px_h, // top-down DIB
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
            let _ = ReleaseDC(HWND::default(), screen_dc);
            return;
        };
        let old_obj = SelectObject(mem_dc, dib);

        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0 * scale,
            dpiY: 96.0 * scale,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };

        if let Ok(dc_target) = d2d.CreateDCRenderTarget(&props) {
            let bind_rect = RECT {
                left: 0,
                top: 0,
                right: px_w,
                bottom: px_h,
            };
            if dc_target.BindDC(mem_dc, &bind_rect).is_ok() {
                let rt: ID2D1RenderTarget = dc_target.cast().unwrap();
                rt.BeginDraw();
                rt.Clear(Some(&COL_CLEAR));
                draw_fn(&rt, dwrite, width_dip, height_dip);
                let _ = rt.EndDraw(None, None);
            }
        }

        let size = SIZE { cx: px_w, cy: px_h };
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
            mem_dc,
            Some(&pt_src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );

        SelectObject(mem_dc, old_obj);
        let _ = DeleteObject(dib);
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(HWND::default(), screen_dc);
    }
}
