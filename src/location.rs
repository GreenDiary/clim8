use crate::http;
use crate::weather;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::ffi::c_void;
use std::thread;
use std::time::Duration;
use windows::core::w;
use windows::Devices::Geolocation::{
    GeolocationAccessStatus, Geolocator, PositionAccuracy, PositionSource,
};
use windows::Foundation::TimeSpan;
use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE, HWND};
use windows::Win32::NetworkManagement::WiFi::{
    dot11_BSS_type_any, WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory,
    WlanGetNetworkBssList, WlanOpenHandle, WlanScan, WLAN_BSS_ENTRY, WLAN_BSS_LIST,
    WLAN_INTERFACE_INFO, WLAN_INTERFACE_INFO_LIST,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const TICKS_PER_SECOND: i64 = 10_000_000;
const COARSE_ACCURACY_THRESHOLD_METERS: f64 = 1500.0;
const APPROX_ACCURACY_THRESHOLD_METERS: f64 = 5000.0;
const MAX_ACCEPTED_WIFI_ACCURACY_METERS: f64 = 2500.0;

#[derive(Debug, Clone)]
pub struct DeviceLocation {
    pub latitude: f64,
    pub longitude: f64,
    pub display_name: String,
    pub is_approximate: bool,
}

#[derive(Debug)]
pub enum LocationError {
    AccessDenied,
    Unavailable(String),
}

struct ComGuard(bool);

impl ComGuard {
    fn init_mta() -> Self {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            Self(hr.is_ok())
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct WlanHandleGuard(HANDLE);

impl Drop for WlanHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = WlanCloseHandle(self.0, None);
            }
        }
    }
}

struct WlanMemGuard(*const c_void);

impl Drop for WlanMemGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WlanFreeMemory(self.0);
            }
        }
    }
}

/// Acquires the most accurate device location available:
/// 1. High-accuracy WinRT `Geolocator` with explicit max-age & timeout (GPS / Wi-Fi / Cell).
/// 2. If WinRT falls back to a coarse IP fix (> 1.5 km or `PositionSource::IPAddress`),
///    triggers an active Win32 `WlanScan`, reads visible Wi-Fi BSSIDs, and triangulates via
///    Google Geolocation API (using the existing key if enabled) with a free zero-key
///    BeaconDB fallback.
/// 3. High-detail reverse geocoding (`zoom=14`) to resolve the exact locality/town name.
pub fn get_current_location(force_fresh: bool) -> Result<DeviceLocation, LocationError> {
    let _com = ComGuard::init_mta();

    let access = Geolocator::RequestAccessAsync()
        .map_err(|e| LocationError::Unavailable(e.to_string()))?
        .get()
        .map_err(|e| LocationError::Unavailable(e.to_string()))?;

    if access != GeolocationAccessStatus::Allowed {
        return Err(LocationError::AccessDenied);
    }

    let locator = Geolocator::new().map_err(|e| LocationError::Unavailable(e.to_string()))?;
    let _ = locator.SetDesiredAccuracy(PositionAccuracy::High);

    let max_age = TimeSpan {
        Duration: if force_fresh { 0 } else { 60 * TICKS_PER_SECOND },
    };
    let timeout = TimeSpan {
        Duration: 15 * TICKS_PER_SECOND,
    };

    let position = locator
        .GetGeopositionAsyncWithAgeAndTimeout(max_age, timeout)
        .and_then(|op| op.get())
        .or_else(|_| locator.GetGeopositionAsync().and_then(|op| op.get()))
        .map_err(|e| LocationError::Unavailable(e.to_string()))?;

    let coordinate = position
        .Coordinate()
        .map_err(|e| LocationError::Unavailable(e.to_string()))?;
    let point = coordinate
        .Point()
        .map_err(|e| LocationError::Unavailable(e.to_string()))?
        .Position()
        .map_err(|e| LocationError::Unavailable(e.to_string()))?;

    let mut latitude = point.Latitude;
    let mut longitude = point.Longitude;
    if !latitude.is_finite() || !longitude.is_finite() {
        return Err(LocationError::Unavailable("Invalid coordinates".into()));
    }

    let winrt_accuracy = coordinate.Accuracy().ok().filter(|v| v.is_finite() && *v > 0.0);
    let winrt_source = coordinate.PositionSource().ok();
    let is_coarse_fix = matches!(
        winrt_source,
        Some(PositionSource::IPAddress | PositionSource::Default | PositionSource::Unknown)
    ) || winrt_accuracy
        .map(|m| m > COARSE_ACCURACY_THRESHOLD_METERS)
        .unwrap_or(true);

    let mut final_accuracy = winrt_accuracy;
    let mut upgraded_via_wifi = false;

    // Tier 2: Upgrade coarse IP-based fixes via active Wi-Fi BSSID scan + geolocation.
    if is_coarse_fix {
        let winrt_acc = winrt_accuracy.unwrap_or(f64::INFINITY);
        if let Some((wifi_lat, wifi_lon, wifi_acc)) = try_wifi_geolocation(winrt_acc) {
            latitude = wifi_lat;
            longitude = wifi_lon;
            final_accuracy = Some(wifi_acc);
            upgraded_via_wifi = true;
        }
    }

    let is_approximate = if upgraded_via_wifi {
        false
    } else {
        final_accuracy
            .map(|m| m > APPROX_ACCURACY_THRESHOLD_METERS)
            .unwrap_or(is_coarse_fix)
    };

    // Prefer fine-grained reverse geocoding (zoom=14) over Windows CivicAddress,
    // which often stays at coarse metro/ISP city level.
    let windows_name = position.CivicAddress().ok().and_then(|addr| {
        let city = addr.City().ok().map(|s| s.to_string()).unwrap_or_default();
        let country = addr
            .Country()
            .ok()
            .map(|s| s.to_string())
            .unwrap_or_default();
        let city = city.trim();
        let country = country.trim();
        if !city.is_empty() && !country.is_empty() {
            Some(format!("{city}, {country}"))
        } else if !city.is_empty() {
            Some(city.to_string())
        } else {
            None
        }
    });

    let display_name = reverse_geocode_locality(latitude, longitude)
        .or(windows_name)
        .unwrap_or_else(|| "Current location".to_string());

    Ok(DeviceLocation {
        latitude,
        longitude,
        display_name,
        is_approximate,
    })
}

fn scan_wifi_bssids() -> Vec<(String, i32)> {
    let mut best_by_mac: HashMap<String, i32> = HashMap::new();

    unsafe {
        let mut negotiated_version: u32 = 0;
        let mut client_handle = HANDLE::default();
        if WlanOpenHandle(2, None, &mut negotiated_version, &mut client_handle) != ERROR_SUCCESS.0 {
            return Vec::new();
        }
        let _handle_guard = WlanHandleGuard(client_handle);

        let mut iface_list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(client_handle, None, &mut iface_list) != ERROR_SUCCESS.0
            || iface_list.is_null()
        {
            return Vec::new();
        }
        let _iface_guard = WlanMemGuard(iface_list as *const c_void);

        let iface_count = (*iface_list).dwNumberOfItems as usize;
        if iface_count == 0 {
            return Vec::new();
        }
        let ifaces_ptr =
            std::ptr::addr_of!((*iface_list).InterfaceInfo) as *const WLAN_INTERFACE_INFO;
        let ifaces = std::slice::from_raw_parts(ifaces_ptr, iface_count);

        // Trigger an active Wi-Fi scan so neighboring APs (not just the 1 cached connected AP)
        // are discovered before reading the BSS table.
        let mut any_scan_started = false;
        for iface in ifaces {
            if WlanScan(client_handle, &iface.InterfaceGuid, None, None, None) == ERROR_SUCCESS.0 {
                any_scan_started = true;
            }
        }
        if any_scan_started {
            thread::sleep(Duration::from_millis(1600));
        }

        for iface in ifaces {
            let mut bss_list: *mut WLAN_BSS_LIST = std::ptr::null_mut();
            let st = WlanGetNetworkBssList(
                client_handle,
                &iface.InterfaceGuid,
                None,
                dot11_BSS_type_any,
                false,
                None,
                &mut bss_list,
            );
            if st != ERROR_SUCCESS.0 || bss_list.is_null() {
                continue;
            }
            let _bss_guard = WlanMemGuard(bss_list as *const c_void);

            let bss_count = (*bss_list).dwNumberOfItems as usize;
            if bss_count == 0 {
                continue;
            }
            let bss_ptr =
                std::ptr::addr_of!((*bss_list).wlanBssEntries) as *const WLAN_BSS_ENTRY;
            let entries = std::slice::from_raw_parts(bss_ptr, bss_count);

            for entry in entries {
                let b = entry.dot11Bssid;
                if b == [0, 0, 0, 0, 0, 0] || b == [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF] {
                    continue;
                }
                let mac = format!(
                    "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
                    b[0], b[1], b[2], b[3], b[4], b[5]
                );
                let rssi = entry.lRssi;
                best_by_mac
                    .entry(mac)
                    .and_modify(|prev| {
                        if rssi > *prev {
                            *prev = rssi;
                        }
                    })
                    .or_insert(rssi);
            }
        }
    }

    let mut aps: Vec<(String, i32)> = best_by_mac.into_iter().collect();
    // Strongest signal (least negative dBm) first.
    aps.sort_by(|a, b| b.1.cmp(&a.1));
    aps.truncate(15);
    aps
}

fn parse_geolocate_response(bytes: &[u8]) -> Option<(f64, f64, f64)> {
    let root: Value = serde_json::from_slice(bytes).ok()?;
    let loc = root.get("location")?;
    let lat = loc.get("lat")?.as_f64()?;
    let lng = loc.get("lng")?.as_f64()?;
    let acc = root
        .get("accuracy")
        .and_then(|v| v.as_f64())
        .unwrap_or(500.0);
    if lat.is_finite() && lng.is_finite() && acc.is_finite() && acc > 0.0 {
        Some((lat, lng, acc))
    } else {
        None
    }
}

fn try_wifi_geolocation(winrt_acc: f64) -> Option<(f64, f64, f64)> {
    let aps = scan_wifi_bssids();
    if aps.is_empty() {
        return None;
    }

    let wifi_points: Vec<Value> = aps
        .iter()
        .map(|(mac, rssi)| {
            json!({
                "macAddress": mac,
                "signalStrength": rssi,
            })
        })
        .collect();

    // Tier 2A: Google Geolocation API (reuses existing Google Cloud key if Geolocation API is enabled).
    // With >= 2 APs, force pure Wi-Fi triangulation; with 1 AP, allow considerIp so Google can still
    // resolve a single Android-mapped home router.
    let api_key = weather::resolve_api_key();
    if !api_key.is_empty() {
        let payload = json!({
            "considerIp": aps.len() == 1,
            "wifiAccessPoints": &wifi_points,
        });
        if let Ok(body) = serde_json::to_vec(&payload) {
            if let Ok(resp) = http::post_json(
                "https://www.googleapis.com/geolocation/v1/geolocate",
                &[("x-goog-api-key", &api_key)],
                &body,
            ) {
                if let Some((lat, lng, acc)) = parse_geolocate_response(&resp) {
                    if acc < winrt_acc && acc <= MAX_ACCEPTED_WIFI_ACCURACY_METERS {
                        return Some((lat, lng, acc));
                    }
                }
            }
        }
    }

    // Tier 2B: Free, zero-API-key BeaconDB Wi-Fi BSSID positioning fallback.
    if aps.len() >= 2 {
        let payload = json!({
            "considerIp": false,
            "wifiAccessPoints": &wifi_points,
        });
        if let Ok(body) = serde_json::to_vec(&payload) {
            if let Ok(resp) =
                http::post_json("https://api.beacondb.net/v1/geolocate", &[], &body)
            {
                if let Some((lat, lng, acc)) = parse_geolocate_response(&resp) {
                    if acc < winrt_acc && acc <= MAX_ACCEPTED_WIFI_ACCURACY_METERS {
                        return Some((lat, lng, acc));
                    }
                }
            }
        }
    }

    None
}

/// Resolves a user-typed city, town, locality, or PIN/postal code into coordinates:
/// 1. Google Geocoding API v4 (works with the card-free Google Maps Demo Key, 100/day free).
/// 2. OpenStreetMap Nominatim fallback (free, no API key required).
pub fn geocode_query(query: &str) -> Result<DeviceLocation, LocationError> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err(LocationError::Unavailable("Empty location query".into()));
    }
    let encoded = percent_encode(trimmed);

    if let Some(loc) = geocode_google_v4(trimmed, &encoded) {
        return Ok(loc);
    }
    if let Some(loc) = geocode_nominatim(trimmed, &encoded) {
        return Ok(loc);
    }

    Err(LocationError::Unavailable("Location not found".into()))
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn geocode_google_v4(raw_query: &str, encoded_query: &str) -> Option<DeviceLocation> {
    let api_key = weather::resolve_api_key();
    if api_key.is_empty() {
        return None;
    }

    let url = format!(
        "https://geocode.googleapis.com/v4/geocode/address/{encoded_query}?languageCode=en"
    );
    let bytes = http::get_bytes(
        &url,
        &[("x-goog-api-key", &api_key), ("Accept", "application/json")],
    )
    .ok()?;
    let root: Value = serde_json::from_slice(&bytes).ok()?;
    let first = root.get("results")?.as_array()?.first()?;
    let loc = first.get("location")?;
    let lat = loc.get("latitude")?.as_f64()?;
    let lon = loc.get("longitude")?.as_f64()?;
    if !lat.is_finite() || !lon.is_finite() {
        return None;
    }

    let display_name = format_google_v4_label(first)
        .unwrap_or_else(|| raw_query.to_string());

    Some(DeviceLocation {
        latitude: lat,
        longitude: lon,
        display_name,
        is_approximate: false,
    })
}

fn format_google_v4_label(result: &Value) -> Option<String> {
    if let Some(components) = result.get("addressComponents").and_then(|v| v.as_array()) {
        let find_type = |wanted: &[&str]| -> Option<String> {
            for target in wanted {
                for comp in components {
                    let has_type = comp
                        .get("types")
                        .and_then(|v| v.as_array())
                        .map(|arr| arr.iter().any(|t| t.as_str() == Some(*target)))
                        .unwrap_or(false);
                    if has_type {
                        if let Some(text) = comp
                            .get("longText")
                            .or_else(|| comp.get("shortText"))
                            .and_then(|v| v.as_str())
                        {
                            let trimmed = text.trim();
                            if !trimmed.is_empty() {
                                return Some(trimmed.to_string());
                            }
                        }
                    }
                }
            }
            None
        };

        let locality = find_type(&[
            "sublocality_level_1",
            "sublocality",
            "neighborhood",
            "locality",
            "postal_town",
            "administrative_area_level_3",
            "administrative_area_level_2",
            "administrative_area_level_1",
        ]);
        let broader = find_type(&[
            "locality",
            "administrative_area_level_2",
            "administrative_area_level_1",
            "country",
        ]);

        match (locality, broader) {
            (Some(loc), Some(parent)) if !loc.eq_ignore_ascii_case(&parent) => {
                return Some(format!("{loc}, {parent}"));
            }
            (Some(loc), _) => return Some(loc),
            _ => {}
        }
    }

    result
        .get("formattedAddress")
        .and_then(|v| v.as_str())
        .map(|s| {
            let parts: Vec<&str> = s
                .split(',')
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .take(2)
                .collect();
            parts.join(", ")
        })
        .filter(|s| !s.is_empty())
}

fn geocode_nominatim(raw_query: &str, encoded_query: &str) -> Option<DeviceLocation> {
    let url = format!(
        "https://nominatim.openstreetmap.org/search?format=jsonv2&q={encoded_query}&limit=1&addressdetails=1&accept-language=en"
    );
    let bytes = http::get_bytes(&url, &[("Accept", "application/json")]).ok()?;
    let root: Value = serde_json::from_slice(&bytes).ok()?;
    let first = root.as_array()?.first()?;
    let lat = first.get("lat")?.as_str()?.parse::<f64>().ok()?;
    let lon = first.get("lon")?.as_str()?.parse::<f64>().ok()?;
    if !lat.is_finite() || !lon.is_finite() {
        return None;
    }

    let display_name = first
        .get("address")
        .and_then(format_nominatim_address)
        .or_else(|| {
            first
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            first.get("display_name").and_then(|v| v.as_str()).map(|s| {
                let parts: Vec<&str> = s
                    .split(',')
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .take(2)
                    .collect();
                parts.join(", ")
            })
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| raw_query.to_string());

    Some(DeviceLocation {
        latitude: lat,
        longitude: lon,
        display_name,
        is_approximate: false,
    })
}

fn format_nominatim_address(addr: &Value) -> Option<String> {
    let pick = |keys: &[&str]| -> Option<String> {
        for key in keys {
            if let Some(name) = addr.get(*key).and_then(|v| v.as_str()) {
                let trimmed = name.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
        None
    };

    let locality = pick(&[
        "suburb",
        "neighbourhood",
        "town",
        "village",
        "hamlet",
        "city_district",
        "municipality",
        "city",
        "county",
        "state_district",
        "state",
    ]);

    let broader = pick(&["city", "state_district", "state", "country"]);

    match (locality, broader) {
        (Some(loc), Some(parent)) if !loc.eq_ignore_ascii_case(&parent) => {
            Some(format!("{loc}, {parent}"))
        }
        (Some(loc), _) => Some(loc),
        _ => None,
    }
}

fn reverse_geocode_locality(lat: f64, lon: f64) -> Option<String> {
    let url = format!(
        "https://nominatim.openstreetmap.org/reverse?format=jsonv2&lat={lat:.6}&lon={lon:.6}&zoom=14&accept-language=en"
    );
    let bytes = http::get_bytes(&url, &[("Accept", "application/json")]).ok()?;
    let json: Value = serde_json::from_slice(&bytes).ok()?;
    json.get("address")
        .and_then(format_nominatim_address)
        .or_else(|| {
            json.get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
}

pub fn open_windows_location_settings() {
    unsafe {
        let _ = ShellExecuteW(
            HWND::default(),
            w!("open"),
            w!("ms-settings:privacy-location"),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}
