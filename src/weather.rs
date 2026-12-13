//! Weather summary and panel backed by Open-Meteo.
//!
//! The bar never performs the request while painting. A stale cache is shown
//! immediately; a background thread refreshes it through the bounded probe
//! runner, and failures back off instead of retrying every frame.

use crate::probe;
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug)]
pub struct Settings {
    /// True when a location was deliberately configured. This keeps the valid
    /// coordinates `0,0` distinct from "no location selected".
    pub configured: bool,
    pub location: String,
    pub latitude: f64,
    pub longitude: f64,
    pub refresh: Duration,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Api {
    #[serde(default)]
    pub current: Current,
    #[serde(default)]
    pub hourly: Hourly,
    #[serde(default)]
    pub daily: Daily,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Current {
    #[serde(default)]
    pub temperature_2m: Option<f64>,
    #[serde(default)]
    pub apparent_temperature: Option<f64>,
    #[serde(default)]
    pub precipitation: Option<f64>,
    #[serde(default)]
    pub weather_code: Option<u32>,
    #[serde(default)]
    pub wind_speed_10m: Option<f64>,
    #[serde(default)]
    pub wind_gusts_10m: Option<f64>,
    /// 1 by day, 0 at night. Older caches lack it and count as day.
    #[serde(default)]
    pub is_day: Option<u8>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Hourly {
    #[serde(default)]
    pub time: Vec<String>,
    #[serde(default)]
    pub temperature_2m: Vec<f64>,
    #[serde(default)]
    pub precipitation_probability: Vec<Option<f64>>,
    #[serde(default)]
    pub precipitation: Vec<f64>,
    #[serde(default)]
    pub weather_code: Vec<u32>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Daily {
    #[serde(default)]
    pub sunrise: Vec<String>,
    #[serde(default)]
    pub sunset: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Cache {
    schema: u32,
    fetched: u64,
    latitude: f64,
    longitude: f64,
    json: String,
}

fn cache_path() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache")
        });
    base.join("nirubar").join("weather-v1.json")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Read `~/.config/nirubar/config.toml`, then fall back to the legacy shared
/// top-level coordinates. The own file is authoritative when it exists.
pub fn settings(legacy_latitude: f64, legacy_longitude: f64) -> Settings {
    let mut settings = Settings {
        configured: legacy_latitude != 0.0 || legacy_longitude != 0.0,
        location: String::new(),
        latitude: legacy_latitude,
        longitude: legacy_longitude,
        refresh: Duration::from_secs(30 * 60),
    };
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        });
    let Ok(text) = std::fs::read_to_string(base.join("nirubar/config.toml")) else {
        return settings;
    };
    let Ok(value) = text.parse::<toml::Value>() else {
        return settings;
    };
    let Some(weather) = value.get("weather").and_then(|v| v.as_table()) else {
        return settings;
    };
    settings.configured = true;
    if let Some(s) = weather.get("location").and_then(|v| v.as_str()) {
        settings.location = s.to_string();
    }
    if let Some(n) = weather.get("latitude").and_then(|v| v.as_float()) {
        settings.latitude = n;
    }
    if let Some(n) = weather.get("longitude").and_then(|v| v.as_float()) {
        settings.longitude = n;
    }
    if let Some(n) = weather.get("refresh_minutes").and_then(|v| v.as_integer()) {
        if n > 0 {
            settings.refresh = Duration::from_secs((n as u64).min(24 * 60) * 60);
        }
    }
    // A place chosen in the weather menu, from `[weather] places`.
    let chosen = std::fs::read_to_string(crate::menus::extra::place_path()).unwrap_or_default();
    if let Some(place) = crate::menus::extra::parse_places(&text)
        .into_iter()
        .find(|p| p.name == chosen.trim())
    {
        settings.location = place.name;
        settings.latitude = place.latitude;
        settings.longitude = place.longitude;
    }
    settings
}

/// The place name shown (for the weather menu).
impl Weather {
    pub fn location(&self) -> &str {
        &self.settings.location
    }
}

pub struct Weather {
    settings: Settings,
    cache: Option<(u64, Api)>,
    loaded: bool,
    rx: Option<Receiver<(u64, Result<Api, String>)>>,
    last_try: Option<Instant>,
    error: Option<String>,
}

impl Weather {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            cache: None,
            loaded: false,
            rx: None,
            last_try: None,
            error: None,
        }
    }

    fn enabled(&self) -> bool {
        self.settings.configured
    }

    fn load_cache(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let Ok(text) = std::fs::read_to_string(cache_path()) else {
            return;
        };
        let Ok(cache) = serde_json::from_str::<Cache>(&text) else {
            return;
        };
        if cache.schema != 1
            || (cache.latitude - self.settings.latitude).abs() > 1e-6
            || (cache.longitude - self.settings.longitude).abs() > 1e-6
        {
            return;
        }
        if let Ok(api) = serde_json::from_str::<Api>(&cache.json) {
            self.cache = Some((cache.fetched, api));
        }
    }

    fn save_cache(&self, fetched: u64, api: &Api) -> Option<()> {
        let json = serde_json::to_string(api).ok()?;
        let cache = Cache {
            schema: 1,
            fetched,
            latitude: self.settings.latitude,
            longitude: self.settings.longitude,
            json,
        };
        let text = serde_json::to_string(&cache).ok()?;
        let path = cache_path();
        std::fs::create_dir_all(path.parent()?).ok()?;
        let tmp = path.with_extension("json.new");
        std::fs::write(&tmp, text).ok()?;
        std::fs::rename(tmp, path).ok()?;
        Some(())
    }

    fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        match rx.try_recv() {
            Ok((fetched, Ok(api))) => {
                self.save_cache(fetched, &api);
                self.cache = Some((fetched, api));
                self.error = None;
                self.rx = None;
                self.last_try = Some(Instant::now());
            }
            Ok((_, Err(e))) => {
                self.error = Some(e);
                self.rx = None;
                self.last_try = Some(Instant::now());
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                self.error = Some("weather worker stopped".into());
                self.rx = None;
                self.last_try = Some(Instant::now());
            }
        }
    }

    fn start_fetch(&mut self) {
        if !self.enabled() || self.rx.is_some() {
            return;
        }
        let age = self
            .cache
            .as_ref()
            .map(|(t, _)| now_secs().saturating_sub(*t));
        if age.is_some_and(|a| a < self.settings.refresh.as_secs()) {
            return;
        }
        let wait = if self.error.is_some() { 60 } else { 5 };
        if self.last_try.is_some_and(|t| t.elapsed().as_secs() < wait) {
            return;
        }
        self.last_try = Some(Instant::now());
        let (tx, rx) = mpsc::channel();
        let latitude = self.settings.latitude;
        let longitude = self.settings.longitude;
        std::thread::spawn(move || {
            let fetched = now_secs();
            let result = fetch(latitude, longitude);
            let _ = tx.send((fetched, result));
            // The module is rendered once a minute; show the answer now.
            crate::wake_update();
        });
        self.rx = Some(rx);
    }

    fn ensure(&mut self) {
        self.load_cache();
        self.poll();
        self.start_fetch();
    }

    /// The bar text: an icon and the temperature, like the other modules.
    /// Without weather glyphs the condition is written out instead.
    pub fn summary(&mut self, icons: &crate::status::Icons) -> String {
        if !self.enabled() {
            return String::new();
        }
        self.ensure();
        let Some((_, api)) = &self.cache else {
            return "weather --".into();
        };
        let Some(temp) = api.current.temperature_2m else {
            return "weather --".into();
        };
        let code = api.current.weather_code.unwrap_or(0);
        let day = api.current.is_day != Some(0);
        let icon = icon(code, day, icons);
        if icon.is_empty() {
            format!("{} {:.0}°", condition(code, true), temp)
        } else {
            format!("{icon} {:.0}°", temp)
        }
    }

    pub fn panel(&mut self) -> (String, Vec<String>) {
        if !self.enabled() {
            return (
                "Weather".into(),
                vec![
                    "no weather location configured".into(),
                    String::new(),
                    "set [weather] location/coordinates in ~/.config/nirubar/config.toml".into(),
                ],
            );
        }
        self.ensure();
        let mut lines = Vec::new();
        if let Some((fetched, api)) = &self.cache {
            let c = &api.current;
            if self.settings.location.is_empty() {
                lines.push(format!(
                    "{:.2}, {:.2}  (name it: NIRUSETTINGS, Bar, Weather place name)",
                    self.settings.latitude, self.settings.longitude
                ));
            } else {
                lines.push(self.settings.location.clone());
            }
            if let Some(t) = c.temperature_2m {
                lines.push(format!(
                    "{}  {:.0}°C{}",
                    condition(c.weather_code.unwrap_or(0), false),
                    t,
                    c.apparent_temperature
                        .map(|a| format!("  feels {a:.0}°"))
                        .unwrap_or_default()
                ));
            }
            if c.wind_speed_10m.is_some() || c.wind_gusts_10m.is_some() {
                lines.push(format!(
                    "wind {:.0} m/s{}",
                    c.wind_speed_10m.unwrap_or(0.0),
                    c.wind_gusts_10m
                        .map(|g| format!("  gusts {g:.0}"))
                        .unwrap_or_default()
                ));
            }
            if let Some(p) = c.precipitation {
                lines.push(format!("precipitation {p:.1} mm"));
            }
            lines.push(precipitation_timeline(
                api,
                8,
                chrono::Local::now().naive_local(),
            ));
            if let (Some(rise), Some(set)) = (api.daily.sunrise.first(), api.daily.sunset.first()) {
                lines.push(daylight_line(rise, set, local_now_minutes()));
            } else {
                lines.push("daylight: no sunrise or sunset today".into());
            }
            lines.push(String::new());
            lines.push("next hours".into());
            let now = chrono::Local::now().naive_local();
            let mut shown = 0;
            for (i, time) in api.hourly.time.iter().enumerate() {
                let Ok(parsed) = chrono::NaiveDateTime::parse_from_str(time, "%Y-%m-%dT%H:%M")
                else {
                    continue;
                };
                if parsed < now {
                    continue;
                }
                let temp = api.hourly.temperature_2m.get(i).copied().unwrap_or(0.0);
                let prob = api
                    .hourly
                    .precipitation_probability
                    .get(i)
                    .copied()
                    .flatten()
                    .unwrap_or(0.0);
                lines.push(format!(
                    "{}  {:.0}°  rain {:.0}%",
                    parsed.format("%H:%M"),
                    temp,
                    prob
                ));
                shown += 1;
                if shown == 6 {
                    break;
                }
            }
            if shown == 0 {
                lines.push("no hourly forecast in the response".into());
            }
            if let (Some(rise), Some(set)) = (api.daily.sunrise.first(), api.daily.sunset.first()) {
                lines.push(String::new());
                lines.push(format!(
                    "sunrise {}  sunset {}",
                    rise.split('T').nth(1).unwrap_or(rise),
                    set.split('T').nth(1).unwrap_or(set)
                ));
            }
            lines.push(String::new());
            let age = now_secs().saturating_sub(*fetched);
            lines.push(format!(
                "updated {} min ago{}",
                age / 60,
                if self.error.is_some() {
                    "  (stale)"
                } else {
                    ""
                }
            ));
        } else {
            lines.push("no weather data yet".into());
        }
        if let Some(e) = &self.error {
            lines.push(format!("last error: {e}"));
        }
        ("Weather".into(), lines)
    }
}

fn parse_clock(value: &str) -> Option<u32> {
    let clock = value.split('T').nth(1).unwrap_or(value);
    let (hour, minute) = clock.split_once(':')?;
    let hour: u32 = hour.parse().ok()?;
    let minute: u32 = minute.parse().ok()?;
    Some(hour * 60 + minute)
}

fn local_now_minutes() -> u32 {
    use chrono::Timelike;
    let now = chrono::Local::now();
    now.hour() * 60 + now.minute()
}

fn precipitation_timeline(api: &Api, hours: usize, now: chrono::NaiveDateTime) -> String {
    let mut values = Vec::new();
    for (index, time) in api.hourly.time.iter().enumerate() {
        let Ok(parsed) = chrono::NaiveDateTime::parse_from_str(time, "%Y-%m-%dT%H:%M") else {
            continue;
        };
        if parsed < now {
            continue;
        }
        let probability = api
            .hourly
            .precipitation_probability
            .get(index)
            .copied()
            .flatten()
            .unwrap_or(0.0);
        values.push(format!("{probability:.0}"));
        if values.len() == hours {
            break;
        }
    }
    if values.is_empty() {
        "rain next hours: no forecast".into()
    } else {
        format!("rain next {}h: {}%", values.len(), values.join(" "))
    }
}

pub(crate) fn daylight_line(sunrise: &str, sunset: &str, now: u32) -> String {
    let (Some(rise), Some(set)) = (parse_clock(sunrise), parse_clock(sunset)) else {
        return "daylight: no sunrise or sunset today".into();
    };
    if set <= rise {
        return "daylight: no sunrise or sunset today".into();
    }
    let length = set - rise;
    let elapsed = now.saturating_sub(rise).min(length);
    let filled = ((u64::from(elapsed) * 10) / u64::from(length)) as usize;
    let bar = format!("{}{}", "#".repeat(filled), "-".repeat(10 - filled));
    let left = length.saturating_sub(elapsed);
    format!("daylight: [{bar}] {}h {:02}m left", left / 60, left % 60)
}

fn fetch(latitude: f64, longitude: f64) -> Result<Api, String> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={latitude}&longitude={longitude}\
         &current=temperature_2m,apparent_temperature,precipitation,weather_code,wind_speed_10m,wind_gusts_10m,is_day\
         &hourly=temperature_2m,precipitation_probability,precipitation,weather_code\
         &daily=sunrise,sunset&timezone=auto&forecast_days=2"
    );
    let out = probe::run(
        "curl",
        &[
            "-fsS",
            "--proto",
            "=https",
            "--tlsv1.2",
            "--max-time",
            "12",
            "--max-filesize",
            "262144",
            &url,
        ],
        &[],
        Duration::from_secs(15),
        256 * 1024,
    )
    .ok_or("weather request timed out or curl is unavailable")?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    serde_json::from_slice::<Api>(&out.stdout).map_err(|e| format!("invalid weather response: {e}"))
}

/// The glyph for a WMO weather code. Empty when the font has no weather set.
fn icon(code: u32, day: bool, icons: &crate::status::Icons) -> &'static str {
    match code {
        0 | 1 if day => icons.weather_clear,
        0 | 1 => icons.weather_night,
        2 if day => icons.weather_partly,
        2 => icons.weather_partly_night,
        3 => icons.weather_overcast,
        45 | 48 => icons.weather_fog,
        51..=57 => icons.weather_drizzle,
        65 | 67 | 82 => icons.weather_heavy_rain,
        61..=67 | 80..=82 => icons.weather_rain,
        71..=77 | 85 | 86 => icons.weather_snow,
        95..=99 => icons.weather_storm,
        _ => icons.weather_cloud,
    }
}

fn condition(code: u32, short: bool) -> &'static str {
    match code {
        0 => {
            if short {
                "clear"
            } else {
                "clear sky"
            }
        }
        1 => {
            if short {
                "mostly clear"
            } else {
                "mainly clear"
            }
        }
        2 => "partly cloudy",
        3 => "overcast",
        45 | 48 => "fog",
        51 | 53 | 55 => "drizzle",
        56 | 57 => "freezing drizzle",
        61 | 63 | 65 => "rain",
        66 | 67 => "freezing rain",
        71 | 73 | 75 | 77 => "snow",
        80..=82 => "showers",
        85 | 86 => "snow showers",
        95 => "thunderstorm",
        96 | 99 => "thunderstorm with hail",
        _ => "weather",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_follow_the_weather_code_and_night() {
        let n = crate::status::Icons::nerd();
        assert_eq!(icon(0, true, &n), n.weather_clear);
        assert_eq!(icon(1, false, &n), n.weather_night);
        assert_eq!(icon(3, true, &n), n.weather_cloud);
        assert_eq!(icon(45, true, &n), n.weather_cloud);
        assert_eq!(icon(61, true, &n), n.weather_rain);
        assert_eq!(icon(81, false, &n), n.weather_rain);
        assert_eq!(icon(73, true, &n), n.weather_snow);
        assert_eq!(icon(95, true, &n), n.weather_storm);
        assert_eq!(icon(0, true, &crate::status::Icons::plain()), "");
    }

    const FIXTURE: &str = r#"{
      "current": {"temperature_2m": 9.4, "apparent_temperature": 7.1, "precipitation": 0.2,
                  "weather_code": 3, "wind_speed_10m": 4.2, "wind_gusts_10m": 7.0},
      "hourly": {"time": ["2026-10-19T14:00", "2026-10-19T15:00"],
                 "temperature_2m": [9.0, 8.5], "precipitation_probability": [20, 35],
                 "precipitation": [0.0, 0.2], "weather_code": [3, 61]},
      "daily": {"sunrise": ["2026-10-19T07:44"], "sunset": ["2026-10-19T17:31"]}
    }"#;

    #[test]
    fn fixture_parses_and_formats() {
        let api: Api = serde_json::from_str(FIXTURE).unwrap();
        assert_eq!(api.current.temperature_2m, Some(9.4));
        assert_eq!(condition(3, true), "overcast");
        let settings = Settings {
            configured: true,
            location: "Stockholm".into(),
            latitude: 59.3,
            longitude: 18.1,
            refresh: Duration::from_secs(1800),
        };
        let mut weather = Weather::new(settings);
        weather.cache = Some((now_secs(), api));
        let nerd = crate::status::Icons::nerd();
        assert_eq!(weather.summary(&nerd), "\u{f0c2} 9°");
        assert_eq!(
            weather.summary(&crate::status::Icons::plain()),
            "overcast 9°"
        );
        let (_, lines) = weather.panel();
        assert!(lines.iter().any(|l| l.contains("Stockholm")));
        assert!(lines.iter().any(|l| l.contains("sunrise")));
    }

    #[test]
    fn daylight_and_precipitation_timeline_use_the_cache() {
        let api: Api = serde_json::from_str(FIXTURE).unwrap();
        let daylight = daylight_line("2026-10-19T07:44", "2026-10-19T17:31", 12 * 60);
        assert!(daylight.contains("["), "{daylight}");
        assert!(daylight.contains("left"), "{daylight}");
        let now =
            chrono::NaiveDateTime::parse_from_str("2026-10-19T13:00", "%Y-%m-%dT%H:%M").unwrap();
        let rain = precipitation_timeline(&api, 8, now);
        assert!(rain.contains("rain next"), "{rain}");
        assert!(rain.contains('%'), "{rain}");
    }

    #[test]
    fn polar_and_missing_days_do_not_invent_daylight() {
        assert!(daylight_line("", "", 12 * 60).contains("no sunrise"));
        assert!(
            daylight_line("2026-10-19T12:00", "2026-10-19T12:00", 12 * 60).contains("no sunrise")
        );
    }

    #[test]
    fn configured_zero_coordinates_are_not_missing() {
        let settings = Settings {
            configured: true,
            location: "gulf".into(),
            latitude: 0.0,
            longitude: 0.0,
            refresh: Duration::from_secs(1800),
        };
        let mut weather = Weather::new(settings);
        weather.loaded = true;
        weather.cache = Some((
            now_secs(),
            Api {
                current: Current {
                    temperature_2m: Some(27.0),
                    ..Current::default()
                },
                ..Api::default()
            },
        ));
        assert!(weather
            .summary(&crate::status::Icons::plain())
            .contains("27"));
    }

    #[test]
    fn stale_cache_remains_visible_and_marked() {
        let api: Api = serde_json::from_str(FIXTURE).unwrap();
        let settings = Settings {
            configured: true,
            location: "Stockholm".into(),
            latitude: 59.3,
            longitude: 18.1,
            refresh: Duration::from_secs(1800),
        };
        let mut weather = Weather::new(settings);
        weather.loaded = true;
        weather.cache = Some((now_secs().saturating_sub(7200), api));
        weather.error = Some("offline".into());
        weather.last_try = Some(Instant::now());
        let (_, lines) = weather.panel();
        assert!(lines.iter().any(|line| line.contains("stale")));
        assert!(lines.iter().any(|line| line.contains("rain next")));
    }

    #[test]
    fn a_bad_response_is_an_error_not_a_panic() {
        assert!(serde_json::from_slice::<Api>(b"{not json").is_err());
    }

    #[test]
    #[ignore = "requires a live Open-Meteo request"]
    fn live_open_meteo_response_parses() {
        let api = fetch(59.3, 18.1).expect("live weather request");
        assert!(api.current.temperature_2m.is_some());
        assert!(!api.hourly.time.is_empty());
    }

    #[test]
    fn cache_schema_is_versioned() {
        let c = Cache {
            schema: 1,
            fetched: 0,
            latitude: 0.0,
            longitude: 0.0,
            json: "{}".into(),
        };
        assert!(serde_json::to_string(&c).unwrap().contains("\"schema\":1"));
    }
}
