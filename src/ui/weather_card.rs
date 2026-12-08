use crate::icons::load_cached_weather_icon;
use crate::models::{
    convert_temperature, convert_wind_speed, fallback_description, format_temp, AppSettings,
};
use crate::ui::{
    cursor_pos, draw_fallback_cloud, draw_rain_pill_icon, draw_sun_event_icon, draw_text,
    measure_text_width, monitor_work_area, render_layered_window, DipRect, ThemePalette,
    WM_MOUSELEAVE,
};
use time::format_description::well_known::Rfc3339;
use time::{Date, OffsetDateTime, UtcOffset};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F;
use windows::Win32::Graphics::Direct2D::{
    ID2D1Factory, ID2D1RenderTarget, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_FAR, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING,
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
    SW_SHOW, WM_APP, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY,
    WM_NCLBUTTONDOWN, WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_POPUP,
};

// Redesigned modern weather card matching the Clean & Simple Weather Widget reference
pub const CARD_W_DIP: f32 = 348.0;
pub const CARD_H_DIP: f32 = 438.0;

pub const WM_CARD_REFRESH: u32 = WM_APP + 30;
pub const WM_CARD_TOGGLE_UNITS: u32 = WM_APP + 31;
pub const WM_CARD_CLOSED: u32 = WM_APP + 32;

const REFRESH_TIMER_ID: usize = 101;
const REFRESH_INTERVAL_MS: u32 = 15 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HitZone {
    Close,
    ConditionTemp,
    Location,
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

fn close_rect() -> DipRect {
    DipRect::new(CARD_W_DIP - 44.0, 20.0, 24.0, 24.0)
}

fn compute_headline(settings: &AppSettings) -> String {
    let unit_sym = if settings.is_imperial { "°F" } else { "°C" };
    if let Some(wx) = &settings.cached_weather {
        let temp = convert_temperature(wx.current.temperature, wx.is_imperial, settings.is_imperial);
        let desc = fallback_description(&wx.current.weather_type, &wx.current.description);
        format!("{desc} {:.0}{unit_sym}", temp.round())
    } else if settings.has_device_location {
        "Loading…".to_string()
    } else {
        "Locating…".to_string()
    }
}

fn condition_temp_rect(dwrite: &IDWriteFactory, settings: &AppSettings) -> DipRect {
    let text = compute_headline(settings);
    let tw = measure_text_width(dwrite, &text, 20.5, DWRITE_FONT_WEIGHT_BOLD, 194.0);
    DipRect::new(110.0, 50.0, (tw + 14.0).clamp(44.0, 206.0), 30.0)
}

fn location_rect(dwrite: &IDWriteFactory, settings: &AppSettings) -> DipRect {
    let tw = measure_text_width(dwrite, &settings.city, 13.5, DWRITE_FONT_WEIGHT_NORMAL, 194.0);
    DipRect::new(110.0, 82.0, (tw + 14.0).clamp(44.0, 206.0), 22.0)
}

fn hit_test(st: &WeatherCardState, x: f32, y: f32) -> Option<HitZone> {
    if close_rect().contains(x, y) {
        return Some(HitZone::Close);
    }
    if condition_temp_rect(&st.dwrite, &st.settings).contains(x, y) {
        return Some(HitZone::ConditionTemp);
    }
    if location_rect(&st.dwrite, &st.settings).contains(x, y) {
        return Some(HitZone::Location);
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
            348,
            438,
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

fn draw_weather_icon(
    rt: &ID2D1RenderTarget,
    icon_base_uri: &str,
    dark_mode: bool,
    is_night: bool,
    rect: DipRect,
) {
    if let Some(bmp) = load_cached_weather_icon(rt, icon_base_uri, dark_mode, is_night) {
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

fn to_local_dt(iso: &str) -> Option<OffsetDateTime> {
    let dt = OffsetDateTime::parse(iso, &Rfc3339).ok()?;
    Some(
        UtcOffset::current_local_offset()
            .map(|off| dt.to_offset(off))
            .unwrap_or(dt),
    )
}

fn format_full_day_time(iso: &str) -> String {
    let Some(local) = to_local_dt(iso) else {
        return "—".to_string();
    };
    format!(
        "{}, {:02}:{:02}",
        local.weekday(),
        local.hour(),
        local.minute()
    )
}

fn format_ampm_time(iso: &str) -> String {
    let Some(local) = to_local_dt(iso) else {
        return "—".to_string();
    };
    let h = local.hour();
    let m = local.minute();
    let (h12, suffix) = match h {
        0 => (12, "am"),
        1..=11 => (h, "am"),
        12 => (12, "pm"),
        _ => (h - 12, "pm"),
    };
    format!("{h12}:{m:02} {suffix}")
}

fn format_daylight_duration(sunrise_iso: &str, sunset_iso: &str) -> String {
    let (Some(sr), Some(ss)) = (
        OffsetDateTime::parse(sunrise_iso, &Rfc3339).ok(),
        OffsetDateTime::parse(sunset_iso, &Rfc3339).ok(),
    ) else {
        return "—".to_string();
    };
    let mut mins = (ss - sr).whole_minutes();
    if mins < 0 {
        mins += 24 * 60;
    }
    format!("{} h {} m", mins / 60, mins % 60)
}

fn format_local_hhmm(iso: &str) -> Option<String> {
    let local = to_local_dt(iso)?;
    Some(format!("{:02}:{:02}", local.hour(), local.minute()))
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

fn draw_dashed_segment(
    rt: &ID2D1RenderTarget,
    x1: f32,
    x2: f32,
    y: f32,
    color: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) {
    unsafe {
        let Ok(brush) = rt.CreateSolidColorBrush(&color, None) else {
            return;
        };
        let mut x = x1;
        while x + 3.0 <= x2 {
            rt.DrawLine(
                D2D_POINT_2F { x, y },
                D2D_POINT_2F {
                    x: (x + 4.0).min(x2),
                    y,
                },
                &brush,
                1.2,
                None,
            );
            x += 7.5;
        }
    }
}

fn paint_card(hwnd: HWND) {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const WeatherCardState;
        if ptr.is_null() {
            return;
        }
        let st = &*ptr;
        let pal = ThemePalette::for_mode(st.settings.is_dark_mode);

        render_layered_window(
            hwnd,
            CARD_W_DIP,
            CARD_H_DIP,
            &st.d2d,
            &st.dwrite,
            |rt: &ID2D1RenderTarget, dwrite: &IDWriteFactory, w: f32, h: f32| {
                // 1. Outer rounded card
                let outer = DipRect::new(0.5, 0.5, w - 1.0, h - 1.0).to_rounded(28.0);
                if let Ok(bg) = rt.CreateSolidColorBrush(&pal.outer_bg, None) {
                    rt.FillRoundedRectangle(&outer, &bg);
                }
                if let Ok(border) = rt.CreateSolidColorBrush(&pal.outer_border, None) {
                    rt.DrawRoundedRectangle(&outer, &border, 1.0, None);
                }

                // 2. Top Hero Surface Panel (rounded 22px)
                let hero = DipRect::new(14.0, 14.0, w - 28.0, 162.0);
                if let Ok(sb) = rt.CreateSolidColorBrush(&pal.surface, None) {
                    rt.FillRoundedRectangle(&hero.to_rounded(22.0), &sb);
                }

                // Hover/press highlights for interactive elements
                for (zone, rect) in [
                    (HitZone::Close, close_rect()),
                    (HitZone::ConditionTemp, condition_temp_rect(dwrite, &st.settings)),
                    (HitZone::Location, location_rect(dwrite, &st.settings)),
                ] {
                    let fill = if st.pressed == Some(zone) {
                        Some(pal.press_bg)
                    } else if st.hovered == Some(zone) {
                        Some(pal.hover_bg)
                    } else {
                        None
                    };
                    if let Some(col) = fill {
                        if let Ok(b) = rt.CreateSolidColorBrush(&col, None) {
                            rt.FillRoundedRectangle(&rect.to_rounded(8.0), &b);
                        }
                    }
                }

                // Subtle close button (top-right inside hero)
                draw_text(
                    rt,
                    dwrite,
                    "×",
                    close_rect(),
                    17.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    pal.secondary_text,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );

                // Extract weather display strings
                let unit_sym = if st.settings.is_imperial { "°F" } else { "°C" };
                let (day_time, headline, hero_icon, sunrise, sunset, daylight, rain_pct, hum, wind) =
                    if let Some(wx) = &st.settings.cached_weather {
                        let temp = convert_temperature(
                            wx.current.temperature,
                            wx.is_imperial,
                            st.settings.is_imperial,
                        );
                        let desc = fallback_description(
                            &wx.current.weather_type,
                            &wx.current.description,
                        );
                        let wspd = convert_wind_speed(
                            wx.current.wind_speed,
                            wx.is_imperial,
                            st.settings.is_imperial,
                        );
                        let wunit = if st.settings.is_imperial {
                            "mph"
                        } else {
                            "km/h"
                        };
                        (
                            format_full_day_time(&wx.current.time),
                            format!("{desc} {:.0}{unit_sym}", temp.round()),
                            wx.current.icon_base_uri.as_str(),
                            format_ampm_time(&wx.sunrise_time),
                            format_ampm_time(&wx.sunset_time),
                            format_daylight_duration(&wx.sunrise_time, &wx.sunset_time),
                            format!("{}%", wx.current.rain_probability),
                            format!("{}%", wx.current.humidity),
                            format!("{:.0} {wunit}", wspd.round()),
                        )
                    } else {
                        let msg = if st.settings.has_device_location {
                            "Loading…"
                        } else {
                            "Locating…"
                        };
                        (
                            "—".to_string(),
                            msg.to_string(),
                            "",
                            "—".to_string(),
                            "—".to_string(),
                            "—".to_string(),
                            "—".to_string(),
                            "—".to_string(),
                            "—".to_string(),
                        )
                    };

                // Hero icon (left)
                let hero_is_night = st
                    .settings
                    .cached_weather
                    .as_ref()
                    .map(|wx| !wx.current.is_daytime)
                    .unwrap_or(false);
                draw_weather_icon(
                    rt,
                    hero_icon,
                    st.settings.is_dark_mode,
                    hero_is_night,
                    DipRect::new(28.0, 32.0, 72.0, 72.0),
                );

                // Hero right text stack
                draw_text(
                    rt,
                    dwrite,
                    &day_time,
                    DipRect::new(116.0, 30.0, 182.0, 18.0),
                    12.5,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    pal.secondary_text,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );
                draw_text(
                    rt,
                    dwrite,
                    &headline,
                    DipRect::new(116.0, 50.0, 200.0, 30.0),
                    20.5,
                    DWRITE_FONT_WEIGHT_BOLD,
                    pal.primary_text,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );
                draw_text(
                    rt,
                    dwrite,
                    &st.settings.city,
                    DipRect::new(116.0, 82.0, 200.0, 22.0),
                    13.5,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    pal.secondary_text,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );

                // 3. Sunrise / Daylight / Sunset Dark Pill inside Hero Panel
                let sun_pill = DipRect::new(26.0, 122.0, w - 52.0, 40.0);
                if let Ok(pb) = rt.CreateSolidColorBrush(&pal.sun_pill_bg, None) {
                    rt.FillRoundedRectangle(&sun_pill.to_rounded(16.0), &pb);
                }
                let pill_cy = sun_pill.y + sun_pill.h * 0.5;
                draw_sun_event_icon(rt, sun_pill.x + 20.0, pill_cy, true, pal.sun_pill_text);
                draw_text(
                    rt,
                    dwrite,
                    &sunrise,
                    DipRect::new(sun_pill.x + 34.0, sun_pill.y, 64.0, sun_pill.h),
                    12.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    pal.sun_pill_text,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );
                draw_dashed_segment(
                    rt,
                    sun_pill.x + 98.0,
                    sun_pill.x + 114.0,
                    pill_cy,
                    pal.sun_pill_dash,
                );
                draw_text(
                    rt,
                    dwrite,
                    &daylight,
                    DipRect::new(sun_pill.x + 112.0, sun_pill.y, 72.0, sun_pill.h),
                    12.0,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    pal.sun_pill_text,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );
                draw_dashed_segment(
                    rt,
                    sun_pill.x + 184.0,
                    sun_pill.x + 200.0,
                    pill_cy,
                    pal.sun_pill_dash,
                );
                draw_text(
                    rt,
                    dwrite,
                    &sunset,
                    DipRect::new(sun_pill.x + 196.0, sun_pill.y, 66.0, sun_pill.h),
                    12.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    pal.sun_pill_text,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );
                draw_sun_event_icon(
                    rt,
                    sun_pill.x + sun_pill.w - 20.0,
                    pill_cy,
                    false,
                    pal.sun_pill_text,
                );

                // 4. Rain Probability Pill
                let rain_pill = DipRect::new(14.0, 188.0, w - 28.0, 42.0);
                if let Ok(rb) = rt.CreateSolidColorBrush(&pal.surface, None) {
                    rt.FillRoundedRectangle(&rain_pill.to_rounded(16.0), &rb);
                }
                let rain_cy = rain_pill.y + rain_pill.h * 0.5;
                draw_rain_pill_icon(rt, w * 0.5 - 42.0, rain_cy - 1.0, st.settings.is_dark_mode);
                draw_text(
                    rt,
                    dwrite,
                    "Rain:",
                    DipRect::new(w * 0.5 - 24.0, rain_pill.y, 40.0, rain_pill.h),
                    13.5,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    pal.secondary_text,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );
                draw_text(
                    rt,
                    dwrite,
                    &rain_pct,
                    DipRect::new(w * 0.5 + 14.0, rain_pill.y, 56.0, rain_pill.h),
                    13.5,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    pal.primary_text,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );

                // 5. Humidity & Wind Metrics Row
                let metric_y = 242.0;
                draw_text(
                    rt,
                    dwrite,
                    "Humidity:",
                    DipRect::new(18.0, metric_y, 64.0, 22.0),
                    13.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    pal.secondary_text,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );
                draw_text(
                    rt,
                    dwrite,
                    &hum,
                    DipRect::new(82.0, metric_y, 54.0, 22.0),
                    13.0,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    pal.primary_text,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );
                let wind_val_w = measure_text_width(dwrite, &wind, 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, 90.0);
                let wind_right = w - 18.0;
                draw_text(
                    rt,
                    dwrite,
                    &wind,
                    DipRect::new(wind_right - wind_val_w - 2.0, metric_y, wind_val_w + 2.0, 22.0),
                    13.0,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    pal.primary_text,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );
                draw_text(
                    rt,
                    dwrite,
                    "Wind:",
                    DipRect::new(wind_right - wind_val_w - 50.0, metric_y, 44.0, 22.0),
                    13.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    pal.secondary_text,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );

                // 6. 7-Day Vertical Capsule Strip (Today + next 6 days)
                if let Some(wx) = &st.settings.cached_weather {
                    let count = wx.days.len().min(7);
                    if count > 0 {
                        let gap = 6.0;
                        let strip_x = 14.0;
                        let strip_w = w - 28.0;
                        let pill_w = (strip_w - gap * 6.0) / 7.0;
                        let pill_y = 274.0;
                        let pill_h = 132.0;

                        for (idx, day) in wx.days.iter().take(7).enumerate() {
                            let px = strip_x + (idx as f32) * (pill_w + gap);
                            let cap = DipRect::new(px, pill_y, pill_w, pill_h);
                            let cap_col = if idx == 0 {
                                pal.surface_today
                            } else {
                                pal.surface
                            };
                            if let Ok(cb) = rt.CreateSolidColorBrush(&cap_col, None) {
                                rt.FillRoundedRectangle(&cap.to_rounded(20.0), &cb);
                            }

                            let day_label = if idx == 0 {
                                "Today".to_string()
                            } else {
                                format_weekday(&day.date)
                            };
                            draw_text(
                                rt,
                                dwrite,
                                &day_label,
                                DipRect::new(px, pill_y + 10.0, pill_w, 18.0),
                                11.0,
                                if idx == 0 {
                                    DWRITE_FONT_WEIGHT_SEMI_BOLD
                                } else {
                                    DWRITE_FONT_WEIGHT_NORMAL
                                },
                                if idx == 0 {
                                    pal.primary_text
                                } else {
                                    pal.secondary_text
                                },
                                DWRITE_TEXT_ALIGNMENT_CENTER,
                                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                            );

                            draw_weather_icon(
                                rt,
                                &day.icon_base_uri,
                                st.settings.is_dark_mode,
                                false,
                                DipRect::new(px + (pill_w - 26.0) * 0.5, pill_y + 38.0, 26.0, 26.0),
                            );

                            let hi = convert_temperature(
                                day.high,
                                wx.is_imperial,
                                st.settings.is_imperial,
                            );
                            let lo = convert_temperature(
                                day.low,
                                wx.is_imperial,
                                st.settings.is_imperial,
                            );

                            draw_text(
                                rt,
                                dwrite,
                                &format_temp(hi),
                                DipRect::new(px, pill_y + 74.0, pill_w, 20.0),
                                12.5,
                                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                                pal.primary_text,
                                DWRITE_TEXT_ALIGNMENT_CENTER,
                                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                            );
                            draw_text(
                                rt,
                                dwrite,
                                &format_temp(lo),
                                DipRect::new(px, pill_y + 98.0, pill_w, 20.0),
                                12.0,
                                DWRITE_FONT_WEIGHT_NORMAL,
                                pal.secondary_text,
                                DWRITE_TEXT_ALIGNMENT_CENTER,
                                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                            );
                        }
                    }
                }

                // 7. Subtle Footer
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
                    DipRect::new(18.0, h - 24.0, w - 36.0, 16.0),
                    10.5,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    pal.secondary_text,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    DWRITE_PARAGRAPH_ALIGNMENT_FAR,
                );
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
            let next = hit_test(st, x, y);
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
            if let Some(zone) = hit_test(st, x, y) {
                st.pressed = Some(zone);
                paint_card(hwnd);
            } else {
                let _ = ReleaseCapture();
                let _ = SendMessageW(
                    hwnd,
                    WM_NCLBUTTONDOWN,
                    WPARAM(HTCAPTION as usize),
                    LPARAM(0),
                );
            }
            LRESULT(0)
        }
        WM_LBUTTONUP if !ptr.is_null() => {
            let st = &mut *ptr;
            let scale = crate::ui::dpi_scale(hwnd);
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            let hit = hit_test(st, x, y);
            let owner = st.owner;
            st.pressed = None;
            paint_card(hwnd);
            if let Some(zone) = hit {
                match zone {
                    HitZone::Close => {
                        let _ = DestroyWindow(hwnd);
                    }
                    HitZone::Location => {
                        let _ = PostMessageW(owner, WM_CARD_REFRESH, WPARAM(0), LPARAM(0));
                    }
                    HitZone::ConditionTemp => {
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
