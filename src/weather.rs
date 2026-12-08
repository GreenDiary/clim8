use crate::http;
use crate::models::{CurrentConditions, DailyForecast, HourlyForecast, WeatherSnapshot};
use serde_json::Value;
use std::thread;

#[derive(Debug)]
pub enum WeatherError {
    MissingApiKey(String),
    Network(String),
}

pub fn fetch_weather(
    latitude: f64,
    longitude: f64,
    is_imperial: bool,
) -> Result<WeatherSnapshot, WeatherError> {
    let api_key = std::env::var("CLIM8_GOOGLE_WEATHER_API_KEY")
        .unwrap_or_default()
        .trim()
        .to_string();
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
    let url_hours =
        format!("https://weather.googleapis.com/v1/forecast/hours:lookup?{shared}&hours=6&pageSize=6");
    let url_days =
        format!("https://weather.googleapis.com/v1/forecast/days:lookup?{shared}&days=5&pageSize=5");

    // Fetch all 3 endpoints concurrently using lightweight OS threads
    let key1 = api_key.clone();
    let h_current = thread::spawn(move || fetch_json(&url_current, &key1));
    let key2 = api_key.clone();
    let h_hours = thread::spawn(move || fetch_json(&url_hours, &key2));
    let key3 = api_key;
    let h_days = thread::spawn(move || fetch_json(&url_days, &key3));

    let current_root = h_current
        .join()
        .map_err(|_| WeatherError::Network("Current conditions thread panicked".into()))??;
    let hours_root = h_hours
        .join()
        .map_err(|_| WeatherError::Network("Hourly forecast thread panicked".into()))??;
    let days_root = h_days
        .join()
        .map_err(|_| WeatherError::Network("Daily forecast thread panicked".into()))??;

    let (curr_type, curr_desc, curr_icon) = parse_condition(&current_root);
    let current = CurrentConditions {
        time: get_str(&current_root, "currentTime"),
        temperature: get_degrees(&current_root, "temperature", 0.0),
        weather_type: curr_type,
        description: curr_desc,
        is_daytime: get_bool(&current_root, "isDaytime"),
        icon_base_uri: curr_icon,
    };

    let hours: Vec<HourlyForecast> = hours_root
        .get("forecastHours")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .take(6)
                .map(|hour| {
                    let (wtype, _, icon) = parse_condition(hour);
                    let start_time = hour
                        .get("interval")
                        .map(|iv| get_str(iv, "startTime"))
                        .unwrap_or_default();
                    HourlyForecast {
                        time: start_time,
                        temperature: get_degrees(hour, "temperature", current.temperature),
                        weather_type: wtype,
                        is_daytime: get_bool(hour, "isDaytime"),
                        icon_base_uri: icon,
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let all_days: Vec<DailyForecast> = days_root
        .get("forecastDays")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .take(5)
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
                        high: get_degrees(day, "maxTemperature", current.temperature),
                        low: get_degrees(day, "minTemperature", current.temperature),
                        icon_base_uri: icon,
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let today = all_days.first().cloned().unwrap_or_else(|| DailyForecast {
        date: String::new(),
        weather_type: current.weather_type.clone(),
        high: current.temperature,
        low: current.temperature,
        icon_base_uri: current.icon_base_uri.clone(),
    });

    let days = all_days.into_iter().skip(1).take(4).collect();

    Ok(WeatherSnapshot {
        is_imperial,
        current,
        today,
        hours,
        days,
    })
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
