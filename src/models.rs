use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AppSettings {
    #[serde(default = "default_city")]
    pub city: String,
    #[serde(default)]
    pub latitude: f64,
    #[serde(default)]
    pub longitude: f64,
    #[serde(default)]
    pub has_device_location: bool,
    #[serde(default)]
    pub is_custom_location: bool,
    #[serde(default)]
    pub is_imperial: bool,
    #[serde(default = "default_true")]
    pub is_dark_mode: bool,
    #[serde(default = "default_true")]
    pub start_with_windows: bool,
    #[serde(default)]
    pub cached_weather: Option<WeatherSnapshot>,
    #[serde(default)]
    pub cached_weather_at: Option<String>,
    #[serde(default)]
    pub cached_daily_at: Option<String>,
    #[serde(default)]
    pub cached_daily_date: Option<String>,
    #[serde(default)]
    pub last_update_check_at: Option<String>,
}

fn default_city() -> String {
    "Current location".to_string()
}

fn default_true() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            city: default_city(),
            latitude: 0.0,
            longitude: 0.0,
            has_device_location: false,
            is_custom_location: false,
            is_imperial: false,
            is_dark_mode: true,
            start_with_windows: true,
            cached_weather: None,
            cached_weather_at: None,
            cached_daily_at: None,
            cached_daily_date: None,
            last_update_check_at: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WeatherSnapshot {
    #[serde(default)]
    pub is_imperial: bool,
    #[serde(default)]
    pub current: CurrentConditions,
    #[serde(default)]
    pub sunrise_time: String,
    #[serde(default)]
    pub sunset_time: String,
    #[serde(default)]
    pub days: Vec<DailyForecast>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct CurrentConditions {
    #[serde(default)]
    pub time: String,
    #[serde(default)]
    pub temperature: f64,
    #[serde(default = "default_weather_type")]
    pub weather_type: String,
    #[serde(default = "default_description")]
    pub description: String,
    #[serde(default)]
    pub is_daytime: bool,
    #[serde(default)]
    pub icon_base_uri: String,
    #[serde(default)]
    pub humidity: i32,
    #[serde(default)]
    pub wind_speed: f64,
    #[serde(default)]
    pub rain_probability: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct DailyForecast {
    #[serde(default)]
    pub date: String,
    #[serde(default = "default_weather_type")]
    pub weather_type: String,
    #[serde(default)]
    pub high: f64,
    #[serde(default)]
    pub low: f64,
    #[serde(default)]
    pub icon_base_uri: String,
}

fn default_weather_type() -> String {
    "CLOUDY".to_string()
}

fn default_description() -> String {
    "Weather unavailable".to_string()
}

pub fn convert_temperature(value: f64, stored_imperial: bool, target_imperial: bool) -> f64 {
    if stored_imperial == target_imperial {
        value
    } else if target_imperial {
        value * 9.0 / 5.0 + 32.0
    } else {
        (value - 32.0) * 5.0 / 9.0
    }
}

pub fn convert_wind_speed(value: f64, stored_imperial: bool, target_imperial: bool) -> f64 {
    if stored_imperial == target_imperial {
        value
    } else if target_imperial {
        value * 0.621371
    } else {
        value * 1.60934
    }
}

pub fn format_temp(value: f64) -> String {
    format!("{:.0}°", value.round())
}

pub fn fallback_description(weather_type: &str, description: &str) -> String {
    let trimmed = description.trim();
    if !trimmed.is_empty() && trimmed != "Weather unavailable" {
        return trimmed.to_string();
    }
    let clean = weather_type.trim().replace('_', " ").to_lowercase();
    let mut chars = clean.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => "Cloudy".to_string(),
    }
}
