use crate::icons::load_cached_weather_icon;
use crate::models::{convert_temperature, fallback_description, format_temp, AppSettings};
use crate::ui::{
    WM_MOUSELEAVE,
    cursor_pos, draw_fallback_cloud, draw_text, monitor_work_area, render_layered_window, DipRect,
    COL_CARD_BG, COL_DIVIDER, COL_HOVER_CARD, COL_PRESS_CARD, COL_PRIMARY_TEXT,
    COL_SECONDARY_TEXT,
};
use time::format_description::well_known::Rfc3339;
use time::{Date, OffsetDateTime, UtcOffset};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Factory, ID2D1RenderTarget, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, DWRITE_FONT_WEIGHT_LIGHT, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_FAR, DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, GetWindowRect, KillTimer,
    LoadCursorW, LoadImageW, PostMessageW, RegisterClassW, SendMessageW, SetForegroundWindow,
    SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA,
    HICON, HTCAPTION, HWND_TOP, IDC_ARROW, IDC_HAND, IMAGE_ICON, LR_DEFAULTSIZE, SWP_SHOWWINDOW,
    SW_SHOW, WM_APP, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCDESTROY, WM_NCLBUTTONDOWN, WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_APPWINDOW,
    WS_EX_LAYERED, WS_POPUP,
};

// Slightly expanded card dimensions to comfortably fit +2 to +3 px larger readable fonts
pub const CARD_W_DIP: f32 = 312.0;
pub const CARD_H_DIP: f32 = 392.0;

pub const WM_CARD_REFRESH: u32 = WM_APP + 30;
pub const WM_CARD_TOGGLE_UNITS: u32 = WM_APP + 31;
pub const WM_CARD_CLOSED: u32 = WM_APP + 32;

const REFRESH_TIMER_ID: usize = 101;
const REFRESH_INTERVAL_MS: u32 = 15 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HitZone {
    City,
    Close,
    Temperature,
}

struct WeatherCardState {
    owner: HWND,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    settings: AppSettings,
    status_override: Option<String>,
    hovered: Option<HitZone>,
    pressed: Option<HitZone>,
}

fn city_rect() -> DipRect {
    DipRect::new(12.0, 12.0, 240.0, 26.0)
}

fn close_rect() -> DipRect {
    DipRect::new(CARD_W_DIP - 40.0, 12.0, 28.0, 28.0)
}

fn temp_rect() -> DipRect {
    DipRect::new(12.0, 62.0, 162.0, 66.0)
}

fn hit_test(x: f32, y: f32) -> Option<HitZone> {
    if close_rect().contains(x, y) {
        return Some(HitZone::Close);
    }
    if city_rect().contains(x, y) {
        return Some(HitZone::City);
    }
    if temp_rect().contains(x, y) {
        return Some(HitZone::Temperature);
    }
    None
}

pub fn show_weather_window(
    owner: HWND,
    settings: &AppSettings,
    saved_pos: Option<(i32, i32)>,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
) -> Option<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None).ok()?;
        let class_name = w!("Clim8WeatherCardClass");
        let hicon = LoadImageW(
            hinst,
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE,
        )
        .map(|h| HICON(h.0))
        .unwrap_or_default();

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(weather_wnd_proc),
            hInstance: hinst.into(),
            hIcon: hicon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_APPWINDOW,
            class_name,
            w!("clim8"),
            WS_POPUP,
            0,
            0,
            312,
            392,
            None,
            None,
            hinst,
            None,
        )
        .ok()?;

        let state = Box::new(WeatherCardState {
            owner,
            d2d,
            dwrite,
            settings: settings.clone(),
            status_override: None,
            hovered: None,
            pressed: None,
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);

        let scale = crate::ui::dpi_scale(hwnd);
        let px_w = (CARD_W_DIP * scale).round() as i32;
        let px_h = (CARD_H_DIP * scale).round() as i32;

        let (x, y) = if let Some((sx, sy)) = saved_pos {
            (sx, sy)
        } else {
            let work = monitor_work_area(cursor_pos());
            let pad = (8.0 * scale).round() as i32;
            (
                (work.right - px_w - pad).max(work.left + pad),
                (work.bottom - px_h - pad).max(work.top + pad),
            )
        };

        let _ = SetWindowPos(hwnd, HWND_TOP, x, y, px_w, px_h, SWP_SHOWWINDOW);
        let _ = SetTimer(hwnd, REFRESH_TIMER_ID, REFRESH_INTERVAL_MS, None);
        paint_card(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        Some(hwnd)
    }
}

pub fn update_weather_window(
    hwnd: HWND,
    settings: &AppSettings,
    status_override: Option<String>,
) {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WeatherCardState;
        if ptr.is_null() {
            return;
        }
        let st = &mut *ptr;
        st.settings = settings.clone();
        st.status_override = status_override;
        paint_card(hwnd);
    }
}

pub fn window_position(hwnd: HWND) -> Option<(i32, i32)> {
    unsafe {
        let mut rc = RECT::default();
        if GetWindowRect(hwnd, &mut rc).is_ok() {
            Some((rc.left, rc.top))
        } else {
            None
        }
    }
}

fn draw_weather_icon(rt: &ID2D1RenderTarget, icon_base_uri: &str, rect: DipRect) {
    if let Some(bmp) = load_cached_weather_icon(rt, icon_base_uri) {
        unsafe {
            let dst = rect.to_d2d();
            rt.DrawBitmap(
                &bmp,
                Some(&dst),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    } else {
        draw_fallback_cloud(rt, rect);
    }
}

fn format_local_day_time(iso: &str) -> String {
    let Ok(dt) = OffsetDateTime::parse(iso, &Rfc3339) else {
        return "—".to_string();
    };
    let local = UtcOffset::current_local_offset()
        .map(|off| dt.to_offset(off))
        .unwrap_or(dt);
    let wd = &local.weekday().to_string()[..3];
    format!("{wd} · {:02}:{:02}", local.hour(), local.minute())
}

fn format_local_hhmm(iso: &str) -> Option<String> {
    let dt = OffsetDateTime::parse(iso, &Rfc3339).ok()?;
    let local = UtcOffset::current_local_offset()
        .map(|off| dt.to_offset(off))
        .unwrap_or(dt);
    Some(format!("{:02}:{:02}", local.hour(), local.minute()))
}

fn format_local_hour_label(iso: &str) -> String {
    let Ok(dt) = OffsetDateTime::parse(iso, &Rfc3339) else {
        return "—".to_string();
    };
    let local = UtcOffset::current_local_offset()
        .map(|off| dt.to_offset(off))
        .unwrap_or(dt);
    let h = local.hour();
    match h {
        0 => "12AM".to_string(),
        1..=11 => format!("{h}AM"),
        12 => "12PM".to_string(),
        _ => format!("{}PM", h - 12),
    }
}

fn format_weekday(ymd: &str) -> String {
    let parts: Vec<i32> = ymd.split('-').filter_map(|p| p.parse().ok()).collect();
    if parts.len() == 3 {
        if let Ok(month) = time::Month::try_from(parts[1] as u8) {
            if let Ok(date) = Date::from_calendar_date(parts[0], month, parts[2] as u8) {
                return date.weekday().to_string()[..3].to_string();
            }
        }
    }
    "—".to_string()
}

fn paint_card(hwnd: HWND) {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const WeatherCardState;
        if ptr.is_null() {
            return;
        }
        let st = &*ptr;
        render_layered_window(
            hwnd,
            CARD_W_DIP,
            CARD_H_DIP,
            &st.d2d,
            &st.dwrite,
            |rt: &ID2D1RenderTarget, dwrite: &IDWriteFactory, w: f32, h: f32| {
                // Card background + 1px border
                let outer = DipRect::new(0.5, 0.5, w - 1.0, h - 1.0).to_rounded(21.0);
                if let Ok(bg) = rt.CreateSolidColorBrush(&COL_CARD_BG, None) {
                    rt.FillRoundedRectangle(&outer, &bg);
                }
                if let Ok(border) = rt.CreateSolidColorBrush(&COL_DIVIDER, None) {
                    rt.DrawRoundedRectangle(&outer, &border, 1.0, None);
                }

                // Hover/press pills for interactive regions
                for (zone, rect) in [
                    (HitZone::City, city_rect()),
                    (HitZone::Close, close_rect()),
                    (HitZone::Temperature, temp_rect()),
                ] {
                    let fill = if st.pressed == Some(zone) {
                        Some(COL_PRESS_CARD)
                    } else if st.hovered == Some(zone) {
                        Some(COL_HOVER_CARD)
                    } else {
                        None
                    };
                    if let Some(col) = fill {
                        if let Ok(b) = rt.CreateSolidColorBrush(&col, None) {
                            rt.FillRoundedRectangle(&rect.to_rounded(10.0), &b);
                        }
                    }
                }

                // 1. Header: City name (16px SemiBold, +3px) + Date/time (11.5px, +2.5px) + Close ×
                draw_text(
                    rt,
                    dwrite,
                    &st.settings.city,
                    DipRect::new(18.0, 12.0, 232.0, 24.0),
                    16.0,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    COL_PRIMARY_TEXT,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );

                let dt_text = st
                    .settings
                    .cached_weather
                    .as_ref()
                    .map(|wx| format_local_day_time(&wx.current.time))
                    .unwrap_or_else(|| "—".to_string());
                draw_text(
                    rt,
                    dwrite,
                    &dt_text,
                    DipRect::new(18.0, 36.0, 220.0, 16.0),
                    11.5,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    COL_SECONDARY_TEXT,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );

                draw_text(
                    rt,
                    dwrite,
                    "×",
                    close_rect(),
                    19.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    COL_SECONDARY_TEXT,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );

                // 2. Hero temperature (54px Light, +3px) + unit (18px, +3px) + Google Weather icon (50×50)
                let unit_label = if st.settings.is_imperial { "F" } else { "C" };
                let (temp_str, summary_str, hero_icon_uri) =
                    if let Some(wx) = &st.settings.cached_weather {
                        let cur_t = convert_temperature(
                            wx.current.temperature,
                            wx.is_imperial,
                            st.settings.is_imperial,
                        );
                        let hi_t = convert_temperature(
                            wx.today.high,
                            wx.is_imperial,
                            st.settings.is_imperial,
                        );
                        let lo_t = convert_temperature(
                            wx.today.low,
                            wx.is_imperial,
                            st.settings.is_imperial,
                        );
                        let desc = fallback_description(
                            &wx.current.weather_type,
                            &wx.current.description,
                        );
                        (
                            format_temp(cur_t),
                            format!("{desc} · H: {}  L: {}", format_temp(hi_t), format_temp(lo_t)),
                            wx.current.icon_base_uri.as_str(),
                        )
                    } else {
                        let msg = if st.settings.has_device_location {
                            "Loading weather…"
                        } else {
                            "Getting your device location…"
                        };
                        ("—°".to_string(), msg.to_string(), "")
                    };

                draw_text(
                    rt,
                    dwrite,
                    &temp_str,
                    DipRect::new(18.0, 58.0, 124.0, 66.0),
                    54.0,
                    DWRITE_FONT_WEIGHT_LIGHT,
                    COL_PRIMARY_TEXT,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );

                // Unit letter placed cleanly beside temperature
                let unit_x = if temp_str.chars().count() >= 4 {
                    134.0
                } else if temp_str.chars().count() == 3 {
                    108.0
                } else {
                    82.0
                };
                draw_text(
                    rt,
                    dwrite,
                    unit_label,
                    DipRect::new(unit_x, 96.0, 26.0, 24.0),
                    18.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    COL_SECONDARY_TEXT,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );

                draw_weather_icon(rt, hero_icon_uri, DipRect::new(unit_x + 30.0, 68.0, 48.0, 48.0));

                // Summary line (12px, +2.5px)
                draw_text(
                    rt,
                    dwrite,
                    &summary_str,
                    DipRect::new(18.0, 128.0, w - 36.0, 22.0),
                    12.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    COL_PRIMARY_TEXT,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );

                // 3. Hourly strip (6 columns, 10.5px time & 11.5px temp)
                if let Some(wx) = &st.settings.cached_weather {
                    let strip_x = 12.0;
                    let col_w = (w - 24.0) / 6.0;
                    for (idx, hr) in wx.hours.iter().take(6).enumerate() {
                        let cx = strip_x + (idx as f32) * col_w;
                        let label = if idx == 0 {
                            "Now".to_string()
                        } else {
                            format_local_hour_label(&hr.time)
                        };
                        draw_text(
                            rt,
                            dwrite,
                            &label,
                            DipRect::new(cx, 162.0, col_w, 16.0),
                            10.5,
                            DWRITE_FONT_WEIGHT_NORMAL,
                            COL_SECONDARY_TEXT,
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                        );
                        draw_weather_icon(
                            rt,
                            &hr.icon_base_uri,
                            DipRect::new(cx + (col_w - 26.0) * 0.5, 181.0, 26.0, 26.0),
                        );
                        let t = convert_temperature(
                            hr.temperature,
                            wx.is_imperial,
                            st.settings.is_imperial,
                        );
                        draw_text(
                            rt,
                            dwrite,
                            &format_temp(t),
                            DipRect::new(cx, 210.0, col_w, 18.0),
                            11.5,
                            DWRITE_FONT_WEIGHT_NORMAL,
                            COL_PRIMARY_TEXT,
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                        );
                    }
                }

                // 4. Divider line
                if let Ok(div) = rt.CreateSolidColorBrush(&COL_DIVIDER, None) {
                    rt.FillRectangle(
                        &DipRect::new(14.0, 238.0, w - 28.0, 1.0).to_d2d(),
                        &div,
                    );
                }

                // 5. Daily forecast (4 rows, 12.5px day & 11.5px temps)
                if let Some(wx) = &st.settings.cached_weather {
                    for (idx, day) in wx.days.iter().take(4).enumerate() {
                        let y = 248.0 + (idx as f32) * 28.0;
                        draw_text(
                            rt,
                            dwrite,
                            &format_weekday(&day.date),
                            DipRect::new(16.0, y, 48.0, 24.0),
                            12.5,
                            DWRITE_FONT_WEIGHT_NORMAL,
                            COL_SECONDARY_TEXT,
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                        );
                        draw_weather_icon(
                            rt,
                            &day.icon_base_uri,
                            DipRect::new(66.0, y + 1.0, 22.0, 22.0),
                        );
                        let lo = convert_temperature(
                            day.low,
                            wx.is_imperial,
                            st.settings.is_imperial,
                        );
                        let hi = convert_temperature(
                            day.high,
                            wx.is_imperial,
                            st.settings.is_imperial,
                        );
                        let range = format!("{}   {}", format_temp(lo), format_temp(hi));
                        draw_text(
                            rt,
                            dwrite,
                            &range,
                            DipRect::new(140.0, y, w - 156.0, 24.0),
                            11.5,
                            DWRITE_FONT_WEIGHT_NORMAL,
                            COL_SECONDARY_TEXT,
                            DWRITE_TEXT_ALIGNMENT_TRAILING,
                            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                        );
                    }
                }

                // 6. Footer status (10.5px, +2.5px)
                let footer = if let Some(ov) = &st.status_override {
                    ov.clone()
                } else if !st.settings.has_device_location {
                    "Location permission is needed".to_string()
                } else if let Some(ts) = st
                    .settings
                    .cached_weather_at
                    .as_deref()
                    .and_then(format_local_hhmm)
                {
                    format!("Google Weather · {ts}")
                } else {
                    "Google Weather".to_string()
                };

                draw_text(
                    rt,
                    dwrite,
                    &footer,
                    DipRect::new(16.0, h - 26.0, w - 32.0, 16.0),
                    10.5,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    COL_SECONDARY_TEXT,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_FAR,
                );

                let _ = DWRITE_PARAGRAPH_ALIGNMENT_NEAR;
            },
        );
    }
}

unsafe extern "system" fn weather_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WeatherCardState;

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
                paint_card(hwnd);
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
            paint_card(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDOWN if !ptr.is_null() => {
            let st = &mut *ptr;
            let scale = crate::ui::dpi_scale(hwnd);
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            if let Some(zone) = hit_test(x, y) {
                st.pressed = Some(zone);
                paint_card(hwnd);
            } else {
                // Drag card by its background
                let _ = ReleaseCapture();
                let _ = SendMessageW(hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
            }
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
            paint_card(hwnd);
            if let Some(zone) = hit {
                match zone {
                    HitZone::Close => {
                        let _ = DestroyWindow(hwnd);
                    }
                    HitZone::City => {
                        let _ = PostMessageW(owner, WM_CARD_REFRESH, WPARAM(0), LPARAM(0));
                    }
                    HitZone::Temperature => {
                        let _ = PostMessageW(owner, WM_CARD_TOGGLE_UNITS, WPARAM(0), LPARAM(0));
                    }
                }
            }
            LRESULT(0)
        }
        WM_TIMER if !ptr.is_null() => {
            if wparam.0 == REFRESH_TIMER_ID {
                let st = &*ptr;
                let _ = PostMessageW(st.owner, WM_CARD_REFRESH, WPARAM(0), LPARAM(0));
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
            let _ = KillTimer(hwnd, REFRESH_TIMER_ID);
            if !ptr.is_null() {
                let st = Box::from_raw(ptr);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let _ = PostMessageW(st.owner, WM_CARD_CLOSED, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
