use crate::http;
use crate::models::{convert_temperature, CurrentConditions, DailyForecast, WeatherSnapshot};
use serde_json::Value;
use std::thread;

#[derive(Debug)]
pub enum WeatherError {
    MissingApiKey(String),
    Network(String),
}

#[derive(Debug, Clone)]
pub struct CachedDaily {
    pub is_imperial: bool,
    pub sunrise_time: String,
    pub sunset_time: String,
    pub days: Vec<DailyForecast>,
}

fn read_user_env_registry(name: windows::core::PCWSTR) -> Option<String> {
    use std::ffi::c_void;
    use windows::core::w;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};

    unsafe {
        let mut cb: u32 = 0;
        let st = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Environment"),
            name,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut cb),
        );
        if st != ERROR_SUCCESS || cb < 2 {
            return None;
        }
        let mut buf = vec![0u16; (cb as usize + 1) / 2];
        let mut cb_out = (buf.len() * 2) as u32;
        let st = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Environment"),
            name,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut cb_out),
        );
        if st != ERROR_SUCCESS {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let val = String::from_utf16_lossy(&buf[..len]).trim().to_string();
        if val.is_empty() {
            None
        } else {
            Some(val)
        }
    }
}

pub fn resolve_api_key() -> String {
    if let Ok(val) = std::env::var("CLIM8_GOOGLE_WEATHER_API_KEY") {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    read_user_env_registry(windows::core::w!("CLIM8_GOOGLE_WEATHER_API_KEY")).unwrap_or_default()
}

/// Fetches live current conditions, and only calls `forecast/days:lookup` when
/// `cached_daily` is `None` (expired after 12h, date changed, or location changed).
/// Returns `(WeatherSnapshot, daily_fetched)`.
pub fn fetch_weather(
    latitude: f64,
    longitude: f64,
    is_imperial: bool,
    cached_daily: Option<CachedDaily>,
) -> Result<(WeatherSnapshot, bool), WeatherError> {
    let api_key = resolve_api_key();
    if api_key.is_empty() {
        return Err(WeatherError::MissingApiKey(
            "Set CLIM8_GOOGLE_WEATHER_API_KEY and restart Clim8.".into(),
        ));
    }

    let units = if is_imperial { "IMPERIAL" } else { "METRIC" };
    let shared = format!(
        "location.latitude={latitude}&location.longitude={longitude}&unitsSystem={units}&languageCode=en"
    );

    let url_current =
        format!("https://weather.googleapis.com/v1/currentConditions:lookup?{shared}");

    let (current_root, days_root_opt) = if cached_daily.is_some() {
        // 1 API call only: live currentConditions:lookup
        (fetch_json(&url_current, &api_key)?, None)
    } else {
        // 2 concurrent API calls: currentConditions:lookup + 7-day forecast/days:lookup
        let url_days = format!(
            "https://weather.googleapis.com/v1/forecast/days:lookup?{shared}&days=7&pageSize=7"
        );
        let key1 = api_key.clone();
        let h_current = thread::spawn(move || fetch_json(&url_current, &key1));
        let key2 = api_key;
        let h_days = thread::spawn(move || fetch_json(&url_days, &key2));

        let current_root = h_current
            .join()
            .map_err(|_| WeatherError::Network("Current conditions thread panicked".into()))??;
        let days_root = h_days
            .join()
            .map_err(|_| WeatherError::Network("Daily forecast thread panicked".into()))??;
        (current_root, Some(days_root))
    };

    let (curr_type, curr_desc, curr_icon) = parse_condition(&current_root);
    let humidity = current_root
        .get("relativeHumidity")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    let wind_speed = current_root
        .get("wind")
        .and_then(|w| w.get("speed"))
        .and_then(|s| s.get("value"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let mut rain_probability = current_root
        .get("precipitation")
        .and_then(|p| p.get("probability"))
        .and_then(|p| p.get("percent"))
        .and_then(|v| v.as_i64())
        .unwrap_or(-1) as i32;

    let current_temp = get_degrees(&current_root, "temperature", 0.0);

    let (sunrise_time, sunset_time, days, daily_fetched) = if let Some(days_root) = days_root_opt {
        let forecast_days_arr = days_root
            .get("forecastDays")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let mut sunrise_time = String::new();
        let mut sunset_time = String::new();
        if let Some(today_json) = forecast_days_arr.first() {
            if let Some(sun) = today_json.get("sunEvents") {
                sunrise_time = get_str(sun, "sunriseTime");
                sunset_time = get_str(sun, "sunsetTime");
            }
            if rain_probability < 0 {
                rain_probability = today_json
                    .get("daytimeForecast")
                    .and_then(|d| d.get("precipitation"))
                    .and_then(|p| p.get("probability"))
                    .and_then(|p| p.get("percent"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32;
            }
        }

        let days: Vec<DailyForecast> = forecast_days_arr
            .iter()
            .take(7)
            .map(|day| {
                let cond_src = day
                    .get("daytimeForecast")
                    .or_else(|| day.get("fullDayForecast"))
                    .or_else(|| day.get("nighttimeForecast"))
                    .unwrap_or(day);
                let (wtype, _, icon) = parse_condition(cond_src);
                DailyForecast {
                    date: parse_display_date(day),
                    weather_type: wtype,
                    high: get_degrees(day, "maxTemperature", current_temp),
                    low: get_degrees(day, "minTemperature", current_temp),
                    icon_base_uri: icon,
                }
            })
            .collect();

        (sunrise_time, sunset_time, days, true)
    } else if let Some(daily) = cached_daily {
        // Reuse cached 7-day forecast & sunrise/sunset, normalizing units if needed.
        let days: Vec<DailyForecast> = daily
            .days
            .into_iter()
            .map(|mut d| {
                d.high = convert_temperature(d.high, daily.is_imperial, is_imperial);
                d.low = convert_temperature(d.low, daily.is_imperial, is_imperial);
                d
            })
            .collect();
        (daily.sunrise_time, daily.sunset_time, days, false)
    } else {
        (String::new(), String::new(), Vec::new(), false)
    };

    if rain_probability < 0 {
        rain_probability = 0;
    }

    let current = CurrentConditions {
        time: get_str(&current_root, "currentTime"),
        temperature: current_temp,
        weather_type: curr_type,
        description: curr_desc,
        is_daytime: get_bool(&current_root, "isDaytime"),
        icon_base_uri: curr_icon,
        humidity,
        wind_speed,
        rain_probability,
    };

    Ok((
        WeatherSnapshot {
            is_imperial,
            current,
            sunrise_time,
            sunset_time,
            days,
        },
        daily_fetched,
    ))
}

fn fetch_json(url: &str, api_key: &str) -> Result<Value, WeatherError> {
    let bytes = http::get_bytes(url, &[("x-goog-api-key", api_key)])
        .map_err(WeatherError::Network)?;
    serde_json::from_slice(&bytes).map_err(|e| WeatherError::Network(e.to_string()))
}

fn parse_condition(source: &Value) -> (String, String, String) {
    let cond = source.get("weatherCondition");
    let wtype = cond
        .map(|c| get_str(c, "type"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "CLOUDY".to_string());
    let desc = cond
        .and_then(|c| c.get("description"))
        .map(|d| get_str(d, "text"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Weather unavailable".to_string());
    let icon = cond
        .map(|c| get_str(c, "iconBaseUri"))
        .unwrap_or_default();
    (wtype, desc, icon)
}

fn get_degrees(source: &Value, field: &str, fallback: f64) -> f64 {
    source
        .get(field)
        .and_then(|obj| obj.get("degrees"))
        .and_then(|v| v.as_f64())
        .unwrap_or(fallback)
}

fn get_str(source: &Value, field: &str) -> String {
    source
        .get(field)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn get_bool(source: &Value, field: &str) -> bool {
    source
        .get(field)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn parse_display_date(source: &Value) -> String {
    if let Some(d) = source.get("displayDate") {
        let y = d.get("year").and_then(|v| v.as_i64()).unwrap_or(0);
        let m = d.get("month").and_then(|v| v.as_i64()).unwrap_or(0);
        let day = d.get("day").and_then(|v| v.as_i64()).unwrap_or(0);
        if y > 0 && (1..=12).contains(&m) && (1..=31).contains(&day) {
            return format!("{y:04}-{m:02}-{day:02}");
        }
    }
    String::new()
}
