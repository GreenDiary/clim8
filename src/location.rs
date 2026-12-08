use crate::http;
use serde_json::Value;
use windows::core::w;
use windows::Devices::Geolocation::{GeolocationAccessStatus, Geolocator, PositionAccuracy};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[derive(Debug, Clone)]
pub struct DeviceLocation {
    pub latitude: f64,
    pub longitude: f64,
    pub display_name: String,
}

#[derive(Debug)]
pub enum LocationError {
    AccessDenied,
    Unavailable(String),
}

pub fn get_current_location() -> Result<DeviceLocation, LocationError> {
    let access = Geolocator::RequestAccessAsync()
        .map_err(|e| LocationError::Unavailable(e.to_string()))?
        .get()
        .map_err(|e| LocationError::Unavailable(e.to_string()))?;

    if access != GeolocationAccessStatus::Allowed {
        return Err(LocationError::AccessDenied);
    }

    let locator = Geolocator::new().map_err(|e| LocationError::Unavailable(e.to_string()))?;
    let _ = locator.SetDesiredAccuracy(PositionAccuracy::Default);

    let position = locator
        .GetGeopositionAsync()
        .map_err(|e| LocationError::Unavailable(e.to_string()))?
        .get()
        .map_err(|e| LocationError::Unavailable(e.to_string()))?;

    let coordinate = position
        .Coordinate()
        .map_err(|e| LocationError::Unavailable(e.to_string()))?;
    let point = coordinate
        .Point()
        .map_err(|e| LocationError::Unavailable(e.to_string()))?
        .Position()
        .map_err(|e| LocationError::Unavailable(e.to_string()))?;

    let latitude = point.Latitude;
    let longitude = point.Longitude;

    // 1. Prefer the city/country reported directly by Windows CivicAddress.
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

    // 2. Desktop Windows often leaves CivicAddress blank; resolve "City, Country" via reverse geocoding.
    let display_name = windows_name
        .or_else(|| reverse_geocode_city(latitude, longitude))
        .unwrap_or_else(|| "Current location".to_string());

    Ok(DeviceLocation {
        latitude,
        longitude,
        display_name,
    })
}

fn reverse_geocode_city(lat: f64, lon: f64) -> Option<String> {
    let url = format!(
        "https://nominatim.openstreetmap.org/reverse?format=jsonv2&lat={lat:.5}&lon={lon:.5}&zoom=10&accept-language=en"
    );
    let bytes = http::get_bytes(&url, &[("Accept", "application/json")]).ok()?;
    let json: Value = serde_json::from_slice(&bytes).ok()?;
    let addr = json.get("address")?;

    let mut city_part = None;
    for key in [
        "city",
        "town",
        "municipality",
        "village",
        "suburb",
        "county",
        "state_district",
        "state",
    ] {
        if let Some(name) = addr.get(key).and_then(|v| v.as_str()) {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                city_part = Some(trimmed.to_string());
                break;
            }
        }
    }

    let country_part = addr
        .get("country")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    match (city_part, country_part) {
        (Some(c), Some(co)) => Some(format!("{c}, {co}")),
        (Some(c), None) => Some(c),
        _ => json
            .get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
    }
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
