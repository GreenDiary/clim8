use crate::icons::{
    load_png_bitmap, SETTINGS_ICON_LOCATION, SETTINGS_ICON_REFRESH, SETTINGS_ICON_STARTUP,
    SETTINGS_ICON_TEMP,
};
use crate::models::AppSettings;
use crate::ui::{
    WM_MOUSELEAVE,
    cursor_pos, draw_text, monitor_work_area, render_layered_window, DipRect, COL_CARD_BG,
    COL_DIVIDER, COL_HOVER_SOLID, COL_ICON_BADGE, COL_PRESS_SOLID, COL_PRIMARY_TEXT,
    COL_SECONDARY_TEXT, COL_TOGGLE_OFF, COL_TOGGLE_ON,
};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F;
use windows::Win32::Graphics::Direct2D::{
    ID2D1Factory, ID2D1RenderTarget, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_ELLIPSE,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_FAR, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, LoadCursorW, PostMessageW,
    RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, IDC_HAND, SWP_SHOWWINDOW,
    SW_SHOW, WM_APP, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCDESTROY, WM_SETCURSOR, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

pub const SETTINGS_W_DIP: f32 = 312.0;
pub const SETTINGS_H_DIP: f32 = 274.0;

pub const WM_SETTINGS_REFRESH_LOCATION: u32 = WM_APP + 20;
pub const WM_SETTINGS_TOGGLE_UNITS: u32 = WM_APP + 21;
pub const WM_SETTINGS_TOGGLE_STARTUP: u32 = WM_APP + 22;
pub const WM_SETTINGS_REFRESH_WEATHER: u32 = WM_APP + 23;
pub const WM_SETTINGS_CLOSED: u32 = WM_APP + 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HitZone {
    Close,
    Location,
    Units,
    Startup,
    Refresh,
}

struct SettingsState {
    owner: HWND,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    city: String,
    is_imperial: bool,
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
        return Some(HitZone::Startup);
    }
    if row_rect(3).contains(x, y) {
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
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(settings_wnd_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class_name,
            w!("clim8 settings"),
            WS_POPUP,
            0,
            0,
            312,
            274,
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
            city: settings.city.clone(),
            is_imperial: settings.is_imperial,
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
        st.start_with_windows = settings.start_with_windows;
        paint_settings(hwnd);
    }
}

fn paint_settings(hwnd: HWND) {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const SettingsState;
        if ptr.is_null() {
            return;
        }
        let st = &*ptr;
        render_layered_window(
            hwnd,
            SETTINGS_W_DIP,
            SETTINGS_H_DIP,
            &st.d2d,
            &st.dwrite,
            |rt: &ID2D1RenderTarget, dwrite: &IDWriteFactory, w: f32, h: f32| {
                let outer = DipRect::new(0.5, 0.5, w - 1.0, h - 1.0).to_rounded(21.0);
                if let Ok(bg) = rt.CreateSolidColorBrush(&COL_CARD_BG, None) {
                    rt.FillRoundedRectangle(&outer, &bg);
                }
                if let Ok(border) = rt.CreateSolidColorBrush(&COL_DIVIDER, None) {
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
                    COL_PRIMARY_TEXT,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );

                // Close button
                let cr = close_rect();
                if st.pressed == Some(HitZone::Close) {
                    if let Ok(b) = rt.CreateSolidColorBrush(&COL_PRESS_SOLID, None) {
                        rt.FillRoundedRectangle(&cr.to_rounded(9.0), &b);
                    }
                } else if st.hovered == Some(HitZone::Close) {
                    if let Ok(b) = rt.CreateSolidColorBrush(&COL_HOVER_SOLID, None) {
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
                    COL_SECONDARY_TEXT,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );

                let rows: [(HitZone, &[u8], &str); 4] = [
                    (HitZone::Location, SETTINGS_ICON_LOCATION, "Location"),
                    (HitZone::Units, SETTINGS_ICON_TEMP, "Temperature units"),
                    (
                        HitZone::Startup,
                        SETTINGS_ICON_STARTUP,
                        "Start with Windows",
                    ),
                    (HitZone::Refresh, SETTINGS_ICON_REFRESH, "Refresh weather"),
                ];

                for (i, (zone, icon_bytes, label)) in rows.iter().enumerate() {
                    let r = row_rect(i);
                    let bg = if st.pressed == Some(*zone) {
                        Some(COL_PRESS_SOLID)
                    } else if st.hovered == Some(*zone) {
                        Some(COL_HOVER_SOLID)
                    } else {
                        None
                    };
                    if let Some(col) = bg {
                        if let Ok(b) = rt.CreateSolidColorBrush(&col, None) {
                            rt.FillRoundedRectangle(&r.to_rounded(10.0), &b);
                        }
                    }

                    // Icon badge
                    let badge = DipRect::new(r.x + 7.0, r.y + 8.0, 26.0, 26.0);
                    if let Ok(b) = rt.CreateSolidColorBrush(&COL_ICON_BADGE, None) {
                        rt.FillRoundedRectangle(&badge.to_rounded(7.0), &b);
                    }
                    if let Some(bmp) = load_png_bitmap(rt, icon_bytes) {
                        let dst = DipRect::new(badge.x + 4.0, badge.y + 4.0, 18.0, 18.0).to_d2d();
                        rt.DrawBitmap(&bmp, Some(&dst), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                    }

                    // Label (+2px larger: 13px)
                    draw_text(
                        rt,
                        dwrite,
                        label,
                        DipRect::new(r.x + 42.0, r.y, 152.0, r.h),
                        13.0,
                        DWRITE_FONT_WEIGHT_NORMAL,
                        COL_PRIMARY_TEXT,
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                    );

                    // Right-side value / control
                    match zone {
                        HitZone::Location => {
                            draw_text(
                                rt,
                                dwrite,
                                &st.city,
                                DipRect::new(r.x + 178.0, r.y, r.w - 186.0, r.h),
                                12.0,
                                DWRITE_FONT_WEIGHT_NORMAL,
                                COL_SECONDARY_TEXT,
                                DWRITE_TEXT_ALIGNMENT_TRAILING,
                                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                            );
                        }
                        HitZone::Units => {
                            draw_text(
                                rt,
                                dwrite,
                                if st.is_imperial { "°F" } else { "°C" },
                                DipRect::new(r.x + 210.0, r.y, r.w - 218.0, r.h),
                                12.0,
                                DWRITE_FONT_WEIGHT_NORMAL,
                                COL_SECONDARY_TEXT,
                                DWRITE_TEXT_ALIGNMENT_TRAILING,
                                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                            );
                        }
                        HitZone::Startup => {
                            let track = DipRect::new(r.x + r.w - 42.0, r.y + 11.0, 34.0, 20.0);
                            let track_col = if st.start_with_windows {
                                COL_TOGGLE_ON
                            } else {
                                COL_TOGGLE_OFF
                            };
                            if let Ok(b) = rt.CreateSolidColorBrush(&track_col, None) {
                                rt.FillRoundedRectangle(&track.to_rounded(10.0), &b);
                            }
                            if let Ok(tb) = rt.CreateSolidColorBrush(&COL_PRIMARY_TEXT, None) {
                                let cx = if st.start_with_windows {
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
                        HitZone::Refresh => {
                            draw_text(
                                rt,
                                dwrite,
                                "›",
                                DipRect::new(r.x + r.w - 24.0, r.y - 1.0, 16.0, r.h),
                                19.0,
                                DWRITE_FONT_WEIGHT_NORMAL,
                                COL_SECONDARY_TEXT,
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
                    "Google Weather · forecast",
                    DipRect::new(19.0, h - 30.0, w - 38.0, 18.0),
                    10.5,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    COL_SECONDARY_TEXT,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_FAR,
                );
            },
        );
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
            let cursor = if st.hovered.is_some() { IDC_HAND } else { IDC_ARROW };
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
                let _ = PostMessageW(st.owner, WM_SETTINGS_CLOSED, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
