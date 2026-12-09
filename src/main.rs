#![windows_subsystem = "windows"]

mod http;
mod icons;
mod location;
mod models;
mod settings;
mod startup;
mod tray;
mod ui;
mod weather;

use crate::location::{DeviceLocation, LocationError};
use crate::models::{AppSettings, WeatherSnapshot};
use crate::tray::{TrayIcon, WM_TRAY_ICON};
use crate::ui::settings_card::{
    show_settings_window, update_settings_window, WM_SETTINGS_CLOSED,
    WM_SETTINGS_REFRESH_LOCATION, WM_SETTINGS_REFRESH_WEATHER, WM_SETTINGS_TOGGLE_STARTUP,
    WM_SETTINGS_TOGGLE_THEME, WM_SETTINGS_TOGGLE_UNITS,
};
use crate::ui::tray_menu::{
    show_tray_menu, WM_CMD_OPEN_SETTINGS, WM_CMD_OPEN_WEATHER, WM_CMD_QUIT, WM_MENU_CLOSED,
};
use crate::ui::weather_card::{
    show_weather_window, update_weather_window, window_position, WM_CARD_CLOSED, WM_CARD_REFRESH,
    WM_CARD_TIMER_TICK, WM_CARD_TOGGLE_UNITS,
};
use crate::weather::{CachedDaily, WeatherError};
use std::sync::{Arc, Mutex};
use std::thread;
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};
use windows::core::w;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::Graphics::Direct2D::ID2D1Factory;
use windows::Win32::Graphics::DirectWrite::IDWriteFactory;
use windows::Win32::System::Com::{
    CoFreeUnusedLibraries, CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, KillTimer, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, TranslateMessage,
    GWLP_USERDATA, MSG, WM_APP, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
    WS_EX_TOOLWINDOW, WS_POPUP,
};

const WM_LOCATION_DONE: u32 = WM_APP + 40;
const WM_WEATHER_DONE: u32 = WM_APP + 41;
const SINGLE_CLICK_TIMER_ID: usize = 1;

struct AppController {
    host_hwnd: HWND,
    tray: Option<TrayIcon>,
    taskbar_created_msg: u32,
    d2d: Option<ID2D1Factory>,
    dwrite: Option<IDWriteFactory>,
    settings: AppSettings,
    weather_hwnd: Option<HWND>,
    settings_hwnd: Option<HWND>,
    menu_hwnd: Option<HWND>,
    saved_card_pos: Option<(i32, i32)>,
    single_click_pending: bool,
    location_in_progress: bool,
    weather_in_progress: bool,
    last_refresh_attempt: Option<OffsetDateTime>,
    location_result: Arc<Mutex<Option<(Result<DeviceLocation, LocationError>, bool)>>>,
    weather_result: Arc<Mutex<Option<Result<(WeatherSnapshot, bool), WeatherError>>>>,
}

impl AppController {
    fn ensure_graphics(&mut self) -> Option<(ID2D1Factory, IDWriteFactory)> {
        if self.d2d.is_none() {
            self.d2d = ui::create_d2d_factory();
        }
        if self.dwrite.is_none() {
            self.dwrite = ui::create_dwrite_factory();
        }
        Some((self.d2d.clone()?, self.dwrite.clone()?))
    }

    fn close_menu(&mut self) {
        if let Some(h) = self.menu_hwnd.take() {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
    }

    fn close_settings(&mut self) {
        if let Some(h) = self.settings_hwnd.take() {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
    }

    fn close_weather(&mut self) {
        if let Some(h) = self.weather_hwnd.take() {
            self.saved_card_pos = window_position(h);
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
    }

    fn trim_if_idle(&mut self) {
        if self.weather_hwnd.is_none()
            && self.settings_hwnd.is_none()
            && self.menu_hwnd.is_none()
        {
            unsafe {
                CoFreeUnusedLibraries();
            }
            ui::trim_working_set();
        }
    }

    fn show_tray_menu(&mut self) {
        self.close_menu();
        let Some((d2d, dwrite)) = self.ensure_graphics() else {
            return;
        };
        let pt = ui::cursor_pos();
        self.menu_hwnd = show_tray_menu(
            self.host_hwnd,
            pt,
            self.settings.is_dark_mode,
            d2d,
            dwrite,
        );
    }

    fn show_weather(&mut self, trigger_location: bool) {
        self.close_menu();
        self.close_settings();

        if let Some(hwnd) = self.weather_hwnd {
            unsafe {
                let _ = SetForegroundWindow(hwnd);
            }
        } else {
            let Some((d2d, dwrite)) = self.ensure_graphics() else {
                return;
            };
            self.weather_hwnd = show_weather_window(
                self.host_hwnd,
                &self.settings,
                self.saved_card_pos,
                d2d,
                dwrite,
            );
        }

        self.refresh_weather_if_stale();
        if trigger_location && !self.settings.has_device_location {
            self.start_location_lookup(false);
        }
    }

    fn show_settings(&mut self) {
        self.close_menu();
        self.close_weather();

        if let Some(hwnd) = self.settings_hwnd {
            update_settings_window(hwnd, &self.settings);
            unsafe {
                let _ = SetForegroundWindow(hwnd);
            }
        } else {
            let Some((d2d, dwrite)) = self.ensure_graphics() else {
                return;
            };
            self.settings_hwnd = show_settings_window(
                self.host_hwnd,
                &self.settings,
                d2d,
                dwrite,
            );
        }
    }

    fn today_local_ymd() -> String {
        let now = UtcOffset::current_local_offset()
            .map(|off| OffsetDateTime::now_utc().to_offset(off))
            .unwrap_or_else(|_| OffsetDateTime::now_utc());
        format!("{:04}-{:02}-{:02}", now.year(), now.month() as u8, now.day())
    }

    fn reusable_daily_cache(&self) -> Option<CachedDaily> {
        let wx = self.settings.cached_weather.as_ref()?;
        if wx.days.len() < 7 || wx.sunrise_time.is_empty() || wx.sunset_time.is_empty() {
            return None;
        }
        let daily_date = self.settings.cached_daily_date.as_deref()?;
        if daily_date != Self::today_local_ymd() {
            return None;
        }
        let daily_at = self
            .settings
            .cached_daily_at
            .as_deref()
            .and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok())?;
        if (OffsetDateTime::now_utc() - daily_at).whole_minutes() >= 12 * 60 {
            return None;
        }
        Some(CachedDaily {
            is_imperial: wx.is_imperial,
            sunrise_time: wx.sunrise_time.clone(),
            sunset_time: wx.sunset_time.clone(),
            days: wx.days.clone(),
        })
    }

    fn refresh_weather_if_stale(&mut self) {
        if !self.settings.has_device_location {
            if let Some(h) = self.weather_hwnd {
                update_weather_window(
                    h,
                    &self.settings,
                    Some("Allow device location to load weather".into()),
                );
            }
            return;
        }

        let daily_valid = self.reusable_daily_cache().is_some();
        let current_fresh = self
            .settings
            .cached_weather_at
            .as_deref()
            .and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok())
            .map(|ts| (OffsetDateTime::now_utc() - ts).whole_minutes() < 10)
            .unwrap_or(false);

        if !(daily_valid && current_fresh) {
            self.start_weather_refresh();
        }
    }

    fn refresh_if_open_due(&mut self) {
        if self.weather_in_progress || !self.settings.has_device_location {
            return;
        }
        let now = OffsetDateTime::now_utc();
        let attempt_cool = self
            .last_refresh_attempt
            .map(|t| (now - t).whole_minutes() >= 15)
            .unwrap_or(true);
        if !attempt_cool {
            return;
        }
        let daily_valid = self.reusable_daily_cache().is_some();
        let current_fresh = self
            .settings
            .cached_weather_at
            .as_deref()
            .and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok())
            .map(|ts| (now - ts).whole_minutes() < 15)
            .unwrap_or(false);

        if !(daily_valid && current_fresh) {
            self.start_weather_refresh();
        }
    }

    fn start_location_lookup(&mut self, open_settings_if_denied: bool) {
        if self.location_in_progress {
            return;
        }
        self.location_in_progress = true;
        if let Some(h) = self.weather_hwnd {
            update_weather_window(h, &self.settings, Some("Requesting device location…".into()));
        }

        let host_raw = self.host_hwnd.0 as usize;
        let slot = Arc::clone(&self.location_result);
        thread::spawn(move || {
            let res = location::get_current_location();
            if let Ok(mut guard) = slot.lock() {
                *guard = Some((res, open_settings_if_denied));
            }
            unsafe {
                let host = HWND(host_raw as *mut std::ffi::c_void);
                let _ = PostMessageW(host, WM_LOCATION_DONE, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn on_location_done(&mut self) {
        self.location_in_progress = false;
        let payload = self
            .location_result
            .lock()
            .ok()
            .and_then(|mut g| g.take());
        let Some((res, open_if_denied)) = payload else {
            return;
        };

        match res {
            Ok(loc) => {
                let moved = !self.settings.has_device_location
                    || (loc.latitude - self.settings.latitude).abs() > 0.01
                    || (loc.longitude - self.settings.longitude).abs() > 0.01;
                self.settings.city = loc.display_name;
                self.settings.latitude = loc.latitude;
                self.settings.longitude = loc.longitude;
                self.settings.has_device_location = true;
                if moved {
                    self.settings.cached_weather = None;
                    self.settings.cached_weather_at = None;
                    self.settings.cached_daily_at = None;
                    self.settings.cached_daily_date = None;
                }
                settings::save(&self.settings);

                if let Some(sh) = self.settings_hwnd {
                    update_settings_window(sh, &self.settings);
                }
                if let Some(wh) = self.weather_hwnd {
                    update_weather_window(
                        wh,
                        &self.settings,
                        Some("Location updated · loading weather".into()),
                    );
                    self.start_weather_refresh();
                }
            }
            Err(LocationError::AccessDenied) => {
                if let Some(wh) = self.weather_hwnd {
                    update_weather_window(
                        wh,
                        &self.settings,
                        Some("Allow location in Windows Settings, then refresh".into()),
                    );
                }
                if open_if_denied {
                    location::open_windows_location_settings();
                }
            }
            Err(LocationError::Unavailable(_)) => {
                if let Some(wh) = self.weather_hwnd {
                    update_weather_window(
                        wh,
                        &self.settings,
                        Some("Device location unavailable · try again in Settings".into()),
                    );
                }
            }
        }

        unsafe {
            CoFreeUnusedLibraries();
        }
        ui::trim_working_set();
    }

    fn start_weather_refresh(&mut self) {
        if self.weather_in_progress || !self.settings.has_device_location {
            return;
        }
        self.weather_in_progress = true;
        self.last_refresh_attempt = Some(OffsetDateTime::now_utc());
        if let Some(wh) = self.weather_hwnd {
            update_weather_window(wh, &self.settings, Some("Updating weather…".into()));
        }

        let lat = self.settings.latitude;
        let lon = self.settings.longitude;
        let imperial = self.settings.is_imperial;
        let cached_daily = self.reusable_daily_cache();
        let host_raw = self.host_hwnd.0 as usize;
        let slot = Arc::clone(&self.weather_result);

        thread::spawn(move || {
            let res = weather::fetch_weather(lat, lon, imperial, cached_daily);
            if let Ok((ref snapshot, _)) = res {
                icons::prefetch_snapshot_icons(snapshot);
            }
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(res);
            }
            unsafe {
                let host = HWND(host_raw as *mut std::ffi::c_void);
                let _ = PostMessageW(host, WM_WEATHER_DONE, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn on_weather_done(&mut self) {
        self.weather_in_progress = false;
        let payload = self.weather_result.lock().ok().and_then(|mut g| g.take());
        let Some(res) = payload else {
            return;
        };

        match res {
            Ok((snapshot, daily_fetched)) => {
                let now_iso = OffsetDateTime::now_utc().format(&Rfc3339).ok();
                self.settings.cached_weather = Some(snapshot);
                self.settings.cached_weather_at = now_iso.clone();
                if daily_fetched {
                    self.settings.cached_daily_at = now_iso;
                    self.settings.cached_daily_date = Some(Self::today_local_ymd());
                }
                settings::save(&self.settings);
                if let Some(wh) = self.weather_hwnd {
                    update_weather_window(wh, &self.settings, None);
                }
            }
            Err(WeatherError::MissingApiKey(msg)) => {
                if let Some(wh) = self.weather_hwnd {
                    update_weather_window(wh, &self.settings, Some(msg));
                }
            }
            Err(WeatherError::Network(_)) => {
                let status = if self.settings.cached_weather.is_some() {
                    "Offline · saved forecast".to_string()
                } else {
                    "Check your connection and refresh".to_string()
                };
                if let Some(wh) = self.weather_hwnd {
                    update_weather_window(wh, &self.settings, Some(status));
                }
            }
        }

        unsafe {
            CoFreeUnusedLibraries();
        }
        ui::trim_working_set();
    }

    fn toggle_units(&mut self) {
        self.settings.is_imperial = !self.settings.is_imperial;
        settings::save(&self.settings);
        if let Some(sh) = self.settings_hwnd {
            update_settings_window(sh, &self.settings);
        }
        if let Some(wh) = self.weather_hwnd {
            update_weather_window(wh, &self.settings, None);
        }
    }

    fn toggle_theme(&mut self) {
        self.settings.is_dark_mode = !self.settings.is_dark_mode;
        settings::save(&self.settings);
        if let Some(sh) = self.settings_hwnd {
            update_settings_window(sh, &self.settings);
        }
        if let Some(wh) = self.weather_hwnd {
            update_weather_window(wh, &self.settings, None);
        }
    }

    fn toggle_startup(&mut self) {
        let target = !self.settings.start_with_windows;
        if startup::set_enabled(target).is_ok() {
            self.settings.start_with_windows = target;
            settings::save(&self.settings);
            if let Some(sh) = self.settings_hwnd {
                update_settings_window(sh, &self.settings);
            }
        }
    }
}

unsafe extern "system" fn host_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppController;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let app = &mut *ptr;

    match msg {
        WM_TRAY_ICON => {
            let event = (lparam.0 & 0xFFFF) as u32;
            match event {
                WM_RBUTTONUP | WM_LBUTTONDBLCLK => {
                    let _ = KillTimer(hwnd, SINGLE_CLICK_TIMER_ID);
                    app.single_click_pending = false;
                    app.show_tray_menu();
                }
                WM_LBUTTONUP => {
                    if app.single_click_pending {
                        let _ = KillTimer(hwnd, SINGLE_CLICK_TIMER_ID);
                        app.single_click_pending = false;
                        app.show_tray_menu();
                    } else {
                        app.single_click_pending = true;
                        let delay = GetDoubleClickTime().max(300);
                        let _ = SetTimer(hwnd, SINGLE_CLICK_TIMER_ID, delay, None);
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == SINGLE_CLICK_TIMER_ID {
                let _ = KillTimer(hwnd, SINGLE_CLICK_TIMER_ID);
                app.single_click_pending = false;
                app.show_weather(true);
            }
            LRESULT(0)
        }
        WM_CMD_OPEN_WEATHER => {
            app.show_weather(true);
            LRESULT(0)
        }
        WM_CMD_OPEN_SETTINGS => {
            app.show_settings();
            LRESULT(0)
        }
        WM_CMD_QUIT => {
            app.close_menu();
            app.close_settings();
            app.close_weather();
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_MENU_CLOSED => {
            app.menu_hwnd = None;
            app.trim_if_idle();
            LRESULT(0)
        }
        WM_SETTINGS_CLOSED => {
            app.settings_hwnd = None;
            app.trim_if_idle();
            LRESULT(0)
        }
        WM_CARD_CLOSED => {
            if let Some(h) = app.weather_hwnd.take() {
                app.saved_card_pos = window_position(h);
            }
            app.trim_if_idle();
            LRESULT(0)
        }
        WM_CARD_REFRESH => {
            app.start_weather_refresh();
            LRESULT(0)
        }
        WM_CARD_TIMER_TICK => {
            app.refresh_if_open_due();
            LRESULT(0)
        }
        WM_CARD_TOGGLE_UNITS | WM_SETTINGS_TOGGLE_UNITS => {
            app.toggle_units();
            LRESULT(0)
        }
        WM_SETTINGS_TOGGLE_THEME => {
            app.toggle_theme();
            LRESULT(0)
        }
        WM_SETTINGS_TOGGLE_STARTUP => {
            app.toggle_startup();
            LRESULT(0)
        }
        WM_SETTINGS_REFRESH_LOCATION => {
            app.close_settings();
            app.show_weather(false);
            app.start_location_lookup(true);
            LRESULT(0)
        }
        WM_SETTINGS_REFRESH_WEATHER => {
            app.close_settings();
            app.show_weather(true);
            app.start_weather_refresh();
            LRESULT(0)
        }
        WM_LOCATION_DONE => {
            app.on_location_done();
            LRESULT(0)
        }
        WM_WEATHER_DONE => {
            app.on_weather_done();
            LRESULT(0)
        }
        _ => {
            if app.taskbar_created_msg != 0 && msg == app.taskbar_created_msg {
                if let Some(ref mut tray) = app.tray {
                    tray.readd();
                }
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

fn main() {
    unsafe {
        let mutex = CreateMutexW(None, true, w!("Local\\GreenDiary_Clim8_SingleInstance"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = mutex {
                let _ = CloseHandle(h);
            }
            return;
        }

        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

        let is_first_run = !settings::exists();
        let mut cfg = settings::load();
        if is_first_run {
            cfg.start_with_windows = startup::set_enabled(true).is_ok();
            settings::save(&cfg);
        } else if cfg.start_with_windows && startup::set_enabled(true).is_err() {
            cfg.start_with_windows = false;
            settings::save(&cfg);
        }

        let Ok(hinst) = GetModuleHandleW(None) else {
            CoUninitialize();
            return;
        };
        let host_class = w!("Clim8MessageHostClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(host_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: host_class,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let taskbar_created_msg = RegisterWindowMessageW(w!("TaskbarCreated"));

        // Hidden top-level tool window (never shown) so Explorer's TaskbarCreated broadcast reaches us.
        let Ok(host_hwnd) = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            host_class,
            w!("Clim8Host"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            hinst,
            None,
        ) else {
            CoUninitialize();
            return;
        };

        let controller = Box::new(AppController {
            host_hwnd,
            tray: None,
            taskbar_created_msg,
            d2d: None,
            dwrite: None,
            settings: cfg,
            weather_hwnd: None,
            settings_hwnd: None,
            menu_hwnd: None,
            saved_card_pos: None,
            single_click_pending: false,
            location_in_progress: false,
            weather_in_progress: false,
            last_refresh_attempt: None,
            location_result: Arc::new(Mutex::new(None)),
            weather_result: Arc::new(Mutex::new(None)),
        });
        let controller_ptr = Box::into_raw(controller);
        SetWindowLongPtrW(host_hwnd, GWLP_USERDATA, controller_ptr as isize);

        (*controller_ptr).tray = Some(TrayIcon::create(host_hwnd));

        let is_background = std::env::args().any(|a| a.eq_ignore_ascii_case("--background"));
        if !is_background {
            (*controller_ptr).show_weather(true);
        } else {
            ui::trim_working_set();
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        (*controller_ptr).tray = None;
        SetWindowLongPtrW(host_hwnd, GWLP_USERDATA, 0);
        let _ = Box::from_raw(controller_ptr);
        let _ = DestroyWindow(host_hwnd);

        if let Ok(h) = mutex {
            let _ = CloseHandle(h);
        }
        CoUninitialize();
    }
}
