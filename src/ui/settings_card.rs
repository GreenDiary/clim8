use crate::icons::{
    create_wic_factory, load_png_bitmap, SETTINGS_ICON_LOCATION, SETTINGS_ICON_REFRESH,
    SETTINGS_ICON_STARTUP, SETTINGS_ICON_TEMP,
};
use crate::models::AppSettings;
use crate::ui::{
    cursor_pos, draw_text, draw_text_ellipsis, draw_theme_badge_icon, monitor_work_area, DipRect,
    LayeredSurface, ThemePalette, WM_MOUSELEAVE,
};
use std::sync::Once;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F;
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1Factory, ID2D1RenderTarget, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_ELLIPSE,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_FAR, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows::Win32::Graphics::Imaging::IWICImagingFactory;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, LoadCursorW, PostMessageW,
    RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, IDC_HAND, SWP_SHOWWINDOW,
    SW_SHOW, WM_APP, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY,
    WM_SETCURSOR, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

pub const SETTINGS_W_DIP: f32 = 320.0;
pub const SETTINGS_H_DIP: f32 = 324.0;

pub const WM_SETTINGS_REFRESH_LOCATION: u32 = WM_APP + 20;
pub const WM_SETTINGS_TOGGLE_UNITS: u32 = WM_APP + 21;
pub const WM_SETTINGS_TOGGLE_STARTUP: u32 = WM_APP + 22;
pub const WM_SETTINGS_REFRESH_WEATHER: u32 = WM_APP + 23;
pub const WM_SETTINGS_CLOSED: u32 = WM_APP + 24;
pub const WM_SETTINGS_TOGGLE_THEME: u32 = WM_APP + 25;

static REGISTER_SETTINGS_CLASS: Once = Once::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HitZone {
    Close,
    Location,
    Units,
    Theme,
    Startup,
    Refresh,
}

struct SettingsState {
    owner: HWND,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    // Keep icon bitmaps before surface so ID2D1Bitmaps drop before ID2D1DCRenderTarget.
    icon_bitmaps: [Option<ID2D1Bitmap>; 4],
    surface: Option<LayeredSurface>,
    city: String,
    is_imperial: bool,
    is_dark_mode: bool,
    start_with_windows: bool,
    hovered: Option<HitZone>,
    pressed: Option<HitZone>,
}

fn close_rect() -> DipRect {
    DipRect::new(SETTINGS_W_DIP - 40.0, 13.0, 28.0, 28.0)
}

fn row_rect(idx: usize) -> DipRect {
    DipRect::new(12.0, 48.0 + (idx as f32) * 46.0, SETTINGS_W_DIP - 24.0, 42.0)
}

fn hit_test(x: f32, y: f32) -> Option<HitZone> {
    if close_rect().contains(x, y) {
        return Some(HitZone::Close);
    }
    if row_rect(0).contains(x, y) {
        return Some(HitZone::Location);
    }
    if row_rect(1).contains(x, y) {
        return Some(HitZone::Units);
    }
    if row_rect(2).contains(x, y) {
        return Some(HitZone::Theme);
    }
    if row_rect(3).contains(x, y) {
        return Some(HitZone::Startup);
    }
    if row_rect(4).contains(x, y) {
        return Some(HitZone::Refresh);
    }
    None
}

pub fn show_settings_window(
    owner: HWND,
    settings: &AppSettings,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
) -> Option<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None).ok()?;
        let class_name = w!("Clim8SettingsCardClass");
        REGISTER_SETTINGS_CLASS.call_once(|| {
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(settings_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class_name,
            w!("clim8 settings"),
            WS_POPUP,
            0,
            0,
            320,
            324,
            None,
            None,
            hinst,
            None,
        )
        .ok()?;

        let state = Box::new(SettingsState {
            owner,
            d2d,
            dwrite,
            icon_bitmaps: [None, None, None, None],
            surface: None,
            city: settings.city.clone(),
            is_imperial: settings.is_imperial,
            is_dark_mode: settings.is_dark_mode,
            start_with_windows: settings.start_with_windows,
            hovered: None,
            pressed: None,
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);

        let scale = crate::ui::dpi_scale(hwnd);
        let px_w = (SETTINGS_W_DIP * scale).round() as i32;
        let px_h = (SETTINGS_H_DIP * scale).round() as i32;
        let work = monitor_work_area(cursor_pos());
        let pad = (8.0 * scale).round() as i32;
        let x = (work.right - px_w - pad).max(work.left + pad);
        let y = (work.bottom - px_h - pad).max(work.top + pad);

        let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, px_w, px_h, SWP_SHOWWINDOW);
        paint_settings(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        crate::ui::trim_working_set();
        Some(hwnd)
    }
}

pub fn update_settings_window(hwnd: HWND, settings: &AppSettings) {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsState;
        if ptr.is_null() {
            return;
        }
        let st = &mut *ptr;
        st.city = settings.city.clone();
        st.is_imperial = settings.is_imperial;
        st.is_dark_mode = settings.is_dark_mode;
        st.start_with_windows = settings.start_with_windows;
        paint_settings(hwnd);
    }
}

fn draw_toggle(rt: &ID2D1RenderTarget, pal: &ThemePalette, r: DipRect, checked: bool) {
    unsafe {
        let track = DipRect::new(r.x + r.w - 42.0, r.y + 11.0, 34.0, 20.0);
        let track_col = if checked {
            pal.toggle_on
        } else {
            pal.toggle_off
        };
        if let Ok(b) = rt.CreateSolidColorBrush(&track_col, None) {
            rt.FillRoundedRectangle(&track.to_rounded(10.0), &b);
        }
        if let Ok(tb) = rt.CreateSolidColorBrush(&pal.toggle_thumb, None) {
            let cx = if checked {
                track.x + track.w - 10.0
            } else {
                track.x + 10.0
            };
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: cx,
                        y: track.y + 10.0,
                    },
                    radiusX: 6.5,
                    radiusY: 6.5,
                },
                &tb,
            );
        }
    }
}

fn paint_settings(hwnd: HWND) {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsState;
        if ptr.is_null() {
            return;
        }
        let st = &mut *ptr;

        let needs_surface = match st.surface.as_ref() {
            Some(s) => !s.matches_size(hwnd, SETTINGS_W_DIP, SETTINGS_H_DIP),
            None => true,
        };
        if needs_surface {
            st.icon_bitmaps = [None, None, None, None];
            st.surface = LayeredSurface::create(hwnd, SETTINGS_W_DIP, SETTINGS_H_DIP, &st.d2d);
        }
        let Some(ref surface) = st.surface else {
            return;
        };

        let pal = ThemePalette::for_mode(st.is_dark_mode);
        let dwrite = &st.dwrite;
        let mut wic: Option<IWICImagingFactory> = None;
        let icon_bitmaps = &mut st.icon_bitmaps;
        let city = &st.city;
        let is_imperial = st.is_imperial;
        let is_dark_mode = st.is_dark_mode;
        let start_with_windows = st.start_with_windows;
        let hovered = st.hovered;
        let pressed = st.pressed;
        let w = SETTINGS_W_DIP;
        let h = SETTINGS_H_DIP;

        let ok = surface.render(hwnd, |rt: &ID2D1RenderTarget| {
            let outer = DipRect::new(0.5, 0.5, w - 1.0, h - 1.0).to_rounded(24.0);
            if let Ok(bg) = rt.CreateSolidColorBrush(&pal.outer_bg, None) {
                rt.FillRoundedRectangle(&outer, &bg);
            }
            if let Ok(border) = rt.CreateSolidColorBrush(&pal.outer_border, None) {
                rt.DrawRoundedRectangle(&outer, &border, 1.0, None);
            }

            // Header
            draw_text(
                rt,
                dwrite,
                "Settings",
                DipRect::new(16.0, 12.0, 180.0, 30.0),
                16.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                pal.primary_text,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            );

            // Close button
            let cr = close_rect();
            if pressed == Some(HitZone::Close) {
                if let Ok(b) = rt.CreateSolidColorBrush(&pal.press_bg, None) {
                    rt.FillRoundedRectangle(&cr.to_rounded(9.0), &b);
                }
            } else if hovered == Some(HitZone::Close) {
                if let Ok(b) = rt.CreateSolidColorBrush(&pal.hover_bg, None) {
                    rt.FillRoundedRectangle(&cr.to_rounded(9.0), &b);
                }
            }
            draw_text(
                rt,
                dwrite,
                "×",
                cr,
                19.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                pal.secondary_text,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            );

            let rows: [(HitZone, Option<(usize, &[u8])>, &str); 5] = [
                (HitZone::Location, Some((0, SETTINGS_ICON_LOCATION)), "Location"),
                (
                    HitZone::Units,
                    Some((1, SETTINGS_ICON_TEMP)),
                    "Temperature units",
                ),
                (HitZone::Theme, None, "Dark mode"),
                (
                    HitZone::Startup,
                    Some((2, SETTINGS_ICON_STARTUP)),
                    "Start with Windows",
                ),
                (
                    HitZone::Refresh,
                    Some((3, SETTINGS_ICON_REFRESH)),
                    "Refresh weather",
                ),
            ];

            for (i, (zone, icon_spec, label)) in rows.iter().enumerate() {
                let r = row_rect(i);
                let bg = if pressed == Some(*zone) {
                    Some(pal.press_bg)
                } else if hovered == Some(*zone) {
                    Some(pal.hover_bg)
                } else {
                    None
                };
                if let Some(col) = bg {
                    if let Ok(b) = rt.CreateSolidColorBrush(&col, None) {
                        rt.FillRoundedRectangle(&r.to_rounded(12.0), &b);
                    }
                }

                // Icon badge
                let badge = DipRect::new(r.x + 7.0, r.y + 8.0, 26.0, 26.0);
                if let Ok(b) = rt.CreateSolidColorBrush(&pal.icon_badge, None) {
                    rt.FillRoundedRectangle(&badge.to_rounded(8.0), &b);
                }
                if let Some((slot, bytes)) = icon_spec {
                    if icon_bitmaps[*slot].is_none() {
                        if wic.is_none() {
                            wic = create_wic_factory();
                        }
                        if let Some(ref factory) = wic {
                            icon_bitmaps[*slot] = load_png_bitmap(factory, rt, bytes);
                        }
                    }
                    if let Some(ref bmp) = icon_bitmaps[*slot] {
                        let dst =
                            DipRect::new(badge.x + 4.0, badge.y + 4.0, 18.0, 18.0).to_d2d();
                        rt.DrawBitmap(
                            bmp,
                            Some(&dst),
                            1.0,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                } else {
                    draw_theme_badge_icon(rt, badge.x + 13.0, badge.y + 13.0, is_dark_mode);
                }

                // Row label
                draw_text(
                    rt,
                    dwrite,
                    label,
                    DipRect::new(r.x + 42.0, r.y, 150.0, r.h),
                    13.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    pal.primary_text,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );

                // Right-side control
                match zone {
                    HitZone::Location => {
                        draw_text_ellipsis(
                            rt,
                            dwrite,
                            city,
                            DipRect::new(r.x + 166.0, r.y, r.w - 174.0, r.h),
                            12.0,
                            DWRITE_FONT_WEIGHT_NORMAL,
                            pal.secondary_text,
                            DWRITE_TEXT_ALIGNMENT_TRAILING,
                            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                        );
                    }
                    HitZone::Units => {
                        draw_text(
                            rt,
                            dwrite,
                            if is_imperial { "°F" } else { "°C" },
                            DipRect::new(r.x + 210.0, r.y, r.w - 218.0, r.h),
                            12.0,
                            DWRITE_FONT_WEIGHT_NORMAL,
                            pal.secondary_text,
                            DWRITE_TEXT_ALIGNMENT_TRAILING,
                            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                        );
                    }
                    HitZone::Theme => {
                        draw_toggle(rt, &pal, r, is_dark_mode);
                    }
                    HitZone::Startup => {
                        draw_toggle(rt, &pal, r, start_with_windows);
                    }
                    HitZone::Refresh => {
                        draw_text(
                            rt,
                            dwrite,
                            "›",
                            DipRect::new(r.x + r.w - 24.0, r.y - 1.0, 16.0, r.h),
                            19.0,
                            DWRITE_FONT_WEIGHT_NORMAL,
                            pal.secondary_text,
                            DWRITE_TEXT_ALIGNMENT_TRAILING,
                            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                        );
                    }
                    HitZone::Close => {}
                }
            }

            // Footer
            draw_text(
                rt,
                dwrite,
                if is_dark_mode {
                    "Google Weather · Dark theme"
                } else {
                    "Google Weather · Light theme"
                },
                DipRect::new(19.0, h - 28.0, w - 38.0, 16.0),
                10.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                pal.secondary_text,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_FAR,
            );
        });

        if !ok {
            st.icon_bitmaps = [None, None, None, None];
            st.surface = None;
        }
    }
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsState;

    match msg {
        WM_SETCURSOR if !ptr.is_null() => {
            let st = &*ptr;
            let cursor = if st.hovered.is_some() {
                IDC_HAND
            } else {
                IDC_ARROW
            };
            if let Ok(hcur) = LoadCursorW(None, cursor) {
                windows::Win32::UI::WindowsAndMessaging::SetCursor(hcur);
            }
            LRESULT(1)
        }
        WM_MOUSEMOVE if !ptr.is_null() => {
            let st = &mut *ptr;
            let scale = crate::ui::dpi_scale(hwnd);
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            let next = hit_test(x, y);
            if next != st.hovered {
                st.hovered = next;
                paint_settings(hwnd);
            }
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);
            LRESULT(0)
        }
        WM_MOUSELEAVE if !ptr.is_null() => {
            let st = &mut *ptr;
            st.hovered = None;
            st.pressed = None;
            paint_settings(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDOWN if !ptr.is_null() => {
            let st = &mut *ptr;
            let scale = crate::ui::dpi_scale(hwnd);
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            st.pressed = hit_test(x, y);
            paint_settings(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONUP if !ptr.is_null() => {
            let st = &mut *ptr;
            let scale = crate::ui::dpi_scale(hwnd);
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            let hit = hit_test(x, y);
            let owner = st.owner;
            st.pressed = None;
            paint_settings(hwnd);
            if let Some(zone) = hit {
                match zone {
                    HitZone::Close => {
                        let _ = DestroyWindow(hwnd);
                    }
                    HitZone::Location => {
                        let _ = PostMessageW(owner, WM_SETTINGS_REFRESH_LOCATION, WPARAM(0), LPARAM(0));
                    }
                    HitZone::Units => {
                        let _ = PostMessageW(owner, WM_SETTINGS_TOGGLE_UNITS, WPARAM(0), LPARAM(0));
                    }
                    HitZone::Theme => {
                        let _ = PostMessageW(owner, WM_SETTINGS_TOGGLE_THEME, WPARAM(0), LPARAM(0));
                    }
                    HitZone::Startup => {
                        let _ = PostMessageW(owner, WM_SETTINGS_TOGGLE_STARTUP, WPARAM(0), LPARAM(0));
                    }
                    HitZone::Refresh => {
                        let _ = PostMessageW(owner, WM_SETTINGS_REFRESH_WEATHER, WPARAM(0), LPARAM(0));
                    }
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            if !ptr.is_null() {
                let st = Box::from_raw(ptr);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let owner = st.owner;
                drop(st);
                let _ = PostMessageW(owner, WM_SETTINGS_CLOSED, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
