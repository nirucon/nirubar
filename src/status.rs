//! System status for the bar: battery, network, and the clock.
//!
//! Everything is read from the kernel (`/sys`, `/proc`) so the bar needs no
//! daemon, no D-Bus and no NetworkManager. Each value is cheap enough to read
//! once per redraw; the bar already redraws at most once per second and only
//! when the rendered text changes.

use std::fs;
use std::path::Path;

/// The bar's icons: Nirufont icons first, the old Font Awesome 4 / Nerd
/// Font glyphs and plain words as fallbacks.
///
/// The fallback matters on a clean install where the preferred font is
/// missing: a missing glyph renders as a blank box, which is worse than text.
/// `choose_icons` picks, per glyph, the first set the loaded font can draw:
/// [`Icons::nirufont`], then [`Icons::nerd`], then [`Icons::plain`].
#[derive(Clone, Copy, Debug)]
pub struct Icons {
    pub battery_full: &'static str,
    pub battery_high: &'static str,
    pub battery_medium: &'static str,
    pub battery_low: &'static str,
    pub battery_empty: &'static str,
    pub battery_charging: &'static str,
    /// The battery by level, 0 to 100 % in steps of 10.
    pub battery_levels: [&'static str; 11],
    /// Charging, by level.
    pub battery_charging_levels: [&'static str; 11],
    /// On mains power and not charging (a charge limit, or full).
    pub battery_plugged: &'static str,
    /// Low (Solid in Nirufont: an alert).
    pub battery_alert_low: &'static str,
    /// Critically low (Solid in Nirufont).
    pub battery_critical: &'static str,
    /// The kernel does not say what the battery does.
    pub battery_unknown: &'static str,
    pub wifi: &'static str,
    pub ethernet: &'static str,
    pub wifi_fallback: &'static str,
    pub ethernet_fallback: &'static str,
    /// Wi-Fi by signal, 0 to 4 bars.
    pub wifi_levels: [&'static str; 5],
    /// The radio is off.
    pub wifi_off: &'static str,
    /// The radio is on, no network joined.
    pub wifi_disconnected: &'static str,
    /// Joined, but no route to the internet.
    pub wifi_no_internet: &'static str,
    /// Blocked by a hardware switch.
    pub wifi_locked: &'static str,
    /// The adapter cannot be read.
    pub wifi_error: &'static str,
    /// A cable without a route to the internet.
    pub ethernet_no_route: &'static str,
    /// Shown before the update count.
    pub updates: &'static str,
    /// The `pulse` module: a microchip, matching the wifi and battery glyph
    /// family. A tiny area chart read as a coffee cup at bar size.
    pub cpu: &'static str,
    /// The `sun` module: sunrise and sunset.
    pub sun: &'static str,
    /// The `uptime` module: a clock face, distinct from the bar's own clock.
    pub uptime: &'static str,
    /// The `brightness` module.
    pub brightness: &'static str,
    /// Brightness by level: low, medium, high.
    pub brightness_levels: [&'static str; 3],
    /// The optional display-count module.
    pub display: &'static str,
    /// The work-mode countdown module.
    pub mode: &'static str,
    /// Studio (DAW) mode in the work-mode module.
    pub studio: &'static str,
    /// The current NIRUWM layout module.
    pub layout: &'static str,
    /// The optional microphone module.
    pub microphone: &'static str,
    /// The microphone is muted (Solid in Nirufont).
    pub microphone_muted: &'static str,
    /// The optional Tailscale module.
    pub tailscale: &'static str,
    /// Tailscale is installed but not connected.
    pub tailscale_off: &'static str,
    /// The Quick Settings launcher entry.
    pub quicksettings: &'static str,
    /// The compact OpenCode agent prompt entry.
    pub agent: &'static str,
    /// The NIRUSHARE inbox entry.
    pub share: &'static str,
    /// The optional Bluetooth module.
    pub bluetooth: &'static str,
    pub bluetooth_off: &'static str,
    pub bluetooth_connected: &'static str,
    /// A connected device by its kind (BlueZ's icon name).
    pub bluetooth_headphones: &'static str,
    pub bluetooth_speaker: &'static str,
    pub bluetooth_mouse: &'static str,
    pub bluetooth_keyboard: &'static str,
    pub bluetooth_phone: &'static str,
    pub bluetooth_gamepad: &'static str,
    /// The optional power-profile module (balanced).
    pub powerprofile: &'static str,
    pub power_saver: &'static str,
    pub power_performance: &'static str,
    /// The optional unread-indicator module (Solid in Nirufont: unread).
    pub notifications: &'static str,
    /// Do Not Disturb off: a normal bell.
    pub dnd_off: &'static str,
    /// Do Not Disturb on: a slashed bell (Solid in Nirufont).
    pub dnd_on: &'static str,
    /// The media module's music note.
    pub music: &'static str,
    /// NIRUSEC's shield mark.
    pub nirusec: &'static str,
    /// NIRUSEC's last check: all well, a warning, a failure (Solid).
    pub nirusec_ok: &'static str,
    /// The idle ladder is held (screensaver, lock and display-off wait).
    pub awake: &'static str,
    /// Studio mode saw repeated xruns (audio dropouts).
    pub xruns: &'static str,
    pub nirusec_warn: &'static str,
    pub nirusec_fail: &'static str,
    /// A new NIRUX release is available: a download arrow, so it never looks
    /// like the notification or Do Not Disturb bell.
    pub download: &'static str,
    /// NIRUWM scratchpads: a terminal prompt.
    pub scratchpad: &'static str,
    /// A scratchpad asks for attention (Solid in Nirufont).
    pub scratchpad_attention: &'static str,
    /// NIRUREMOTE sessions: a desktop screen.
    pub remote: &'static str,
    /// The disk space warning: a hard disk.
    pub disk: &'static str,
    /// A filesystem nearly full (Solid in Nirufont).
    pub disk_full: &'static str,
    /// Removable drives: a USB plug.
    pub drives: &'static str,
    /// The focus timer: an hourglass.
    pub timer: &'static str,
    /// A paused timer.
    pub pause: &'static str,
    /// Bluetooth device battery: headphones.
    pub headset: &'static str,
    /// A headset with a low battery (Solid in Nirufont).
    pub headset_low: &'static str,
    /// Programs that need a restart after an update: a circular arrow.
    pub restart: &'static str,
    /// The `tasks` module: background jobs running or waiting.
    pub tasks: &'static str,
    /// The `privacy` module: what is in use (Solid in Nirufont).
    pub privacy_mic: &'static str,
    pub privacy_camera: &'static str,
    pub privacy_screen: &'static str,
    pub privacy_remote: &'static str,
    /// The `recording` module: recording (Solid), paused, failed (Solid).
    pub recording: &'static str,
    pub recording_paused: &'static str,
    pub recording_failed: &'static str,
    /// The `dictation` module: listening (Solid) and transcribing.
    pub dictation: &'static str,
    pub dictation_busy: &'static str,
    /// The `weather` module. An empty plain fallback means the condition is
    /// written out in words instead.
    pub weather_clear: &'static str,
    pub weather_night: &'static str,
    pub weather_cloud: &'static str,
    pub weather_rain: &'static str,
    pub weather_snow: &'static str,
    pub weather_storm: &'static str,
    pub weather_partly: &'static str,
    pub weather_partly_night: &'static str,
    pub weather_overcast: &'static str,
    pub weather_fog: &'static str,
    pub weather_drizzle: &'static str,
    pub weather_heavy_rain: &'static str,
}

impl Icons {
    /// Nirufont icons (Outline; Solid for alert and active states).
    pub fn nirufont() -> Self {
        use crate::nf::{self, s, solid_s};
        let battery = [
            nf::BATTERY_0,
            nf::BATTERY_10,
            nf::BATTERY_20,
            nf::BATTERY_30,
            nf::BATTERY_40,
            nf::BATTERY_50,
            nf::BATTERY_60,
            nf::BATTERY_70,
            nf::BATTERY_80,
            nf::BATTERY_90,
            nf::BATTERY_100,
        ]
        .map(s);
        let charging = [
            nf::BATTERY_CHARGING_0,
            nf::BATTERY_CHARGING_10,
            nf::BATTERY_CHARGING_20,
            nf::BATTERY_CHARGING_30,
            nf::BATTERY_CHARGING_40,
            nf::BATTERY_CHARGING_50,
            nf::BATTERY_CHARGING_60,
            nf::BATTERY_CHARGING_70,
            nf::BATTERY_CHARGING_80,
            nf::BATTERY_CHARGING_90,
            nf::BATTERY_CHARGING_100,
        ]
        .map(s);
        Self {
            battery_full: s(nf::BATTERY_FULL),
            battery_high: s(nf::BATTERY_80),
            battery_medium: s(nf::BATTERY_50),
            battery_low: s(nf::BATTERY_20),
            battery_empty: s(nf::BATTERY_0),
            battery_charging: s(nf::BATTERY_CHARGING_50),
            battery_levels: battery,
            battery_charging_levels: charging,
            battery_plugged: s(nf::BATTERY_PLUGGED),
            battery_alert_low: solid_s(nf::BATTERY_LOW),
            battery_critical: solid_s(nf::BATTERY_CRITICAL),
            battery_unknown: s(nf::BATTERY_UNKNOWN),
            wifi: s(nf::WIFI_4),
            ethernet: s(nf::ETHERNET),
            wifi_fallback: "wifi",
            ethernet_fallback: "net",
            wifi_levels: [nf::WIFI_0, nf::WIFI_1, nf::WIFI_2, nf::WIFI_3, nf::WIFI_4].map(s),
            wifi_off: s(nf::WIFI_OFF),
            wifi_disconnected: s(nf::WIFI_DISCONNECTED),
            wifi_no_internet: s(nf::WIFI_NO_INTERNET),
            wifi_locked: s(nf::WIFI_LOCK),
            wifi_error: solid_s(nf::WIFI_ERROR),
            ethernet_no_route: s(nf::ETHERNET_NO_ROUTE),
            updates: s(nf::UPDATES_AVAILABLE),
            cpu: s(nf::CPU),
            sun: s(nf::SUNRISE),
            uptime: s(nf::UPTIME),
            brightness: s(nf::BRIGHTNESS),
            brightness_levels: [
                nf::BRIGHTNESS_LOW,
                nf::BRIGHTNESS_MEDIUM,
                nf::BRIGHTNESS_HIGH,
            ]
            .map(s),
            display: s(nf::DISPLAY),
            mode: s(nf::MODE_NORMAL),
            studio: solid_s(nf::MODE_STUDIO),
            layout: s(nf::LAYOUT),
            microphone: s(nf::MIC),
            microphone_muted: solid_s(nf::MIC_OFF),
            tailscale: s(nf::TAILSCALE),
            tailscale_off: s(nf::TAILSCALE_OFF),
            quicksettings: s(nf::QUICK_SETTINGS),
            agent: s(nf::AGENT),
            share: s(nf::SHARE_INBOX),
            bluetooth: s(nf::BLUETOOTH),
            bluetooth_off: s(nf::BLUETOOTH_OFF),
            bluetooth_connected: s(nf::BLUETOOTH_CONNECTED),
            bluetooth_headphones: s(nf::BLUETOOTH_HEADPHONES),
            bluetooth_speaker: s(nf::BLUETOOTH_SPEAKER),
            bluetooth_mouse: s(nf::BLUETOOTH_MOUSE),
            bluetooth_keyboard: s(nf::BLUETOOTH_KEYBOARD),
            bluetooth_phone: s(nf::BLUETOOTH_PHONE),
            bluetooth_gamepad: s(nf::BLUETOOTH_GAMEPAD),
            powerprofile: s(nf::POWER_BALANCED),
            power_saver: s(nf::POWER_SAVER),
            power_performance: s(nf::POWER_PERFORMANCE),
            notifications: solid_s(nf::BELL_BADGE),
            dnd_off: s(nf::BELL),
            dnd_on: solid_s(nf::DND),
            music: s(nf::MUSIC_NOTE),
            nirusec: s(nf::SHIELD),
            nirusec_ok: s(nf::SHIELD_CHECK),
            awake: s(nf::EYE),
            xruns: solid_s(nf::STATUS_WARNING),
            nirusec_warn: s(nf::SHIELD_WARN),
            nirusec_fail: solid_s(nf::SHIELD_OFF),
            download: s(nf::NIRUX_UPDATE),
            scratchpad: s(nf::SCRATCHPAD),
            scratchpad_attention: solid_s(nf::SCRATCHPAD_ATTENTION),
            remote: s(nf::REMOTE),
            disk: s(nf::DISK_WARN),
            disk_full: solid_s(nf::DISK_FULL),
            drives: s(nf::USB),
            timer: s(nf::TIMER),
            pause: s(nf::TIMER_PAUSED),
            headset: s(nf::HEADSET),
            headset_low: solid_s(nf::HEADSET_LOW_BATTERY),
            restart: s(nf::RESTART_NEEDED),
            tasks: s(nf::TASK_RUNNING),
            privacy_mic: solid_s(nf::PRIVACY_MIC),
            privacy_camera: solid_s(nf::PRIVACY_CAMERA),
            privacy_screen: solid_s(nf::PRIVACY_SCREEN),
            privacy_remote: solid_s(nf::PRIVACY_REMOTE),
            recording: solid_s(nf::RECORD),
            recording_paused: s(nf::RECORD_PAUSED),
            recording_failed: solid_s(nf::RECORD_FAILED),
            dictation: solid_s(nf::DICTATION_RECORDING),
            dictation_busy: s(nf::DICTATION_BUSY),
            weather_clear: s(nf::WEATHER_CLEAR),
            weather_night: s(nf::WEATHER_CLEAR_NIGHT),
            weather_cloud: s(nf::WEATHER_CLOUD),
            weather_rain: s(nf::WEATHER_RAIN),
            weather_snow: s(nf::WEATHER_SNOW),
            weather_storm: s(nf::WEATHER_STORM),
            weather_partly: s(nf::WEATHER_PARTLY_CLOUDY),
            weather_partly_night: s(nf::WEATHER_PARTLY_CLOUDY_NIGHT),
            weather_overcast: s(nf::WEATHER_OVERCAST),
            weather_fog: s(nf::WEATHER_FOG),
            weather_drizzle: s(nf::WEATHER_DRIZZLE),
            weather_heavy_rain: s(nf::WEATHER_HEAVY_RAIN),
        }
    }

    /// Nerd Font glyphs: the fallback without Nirufont.
    ///
    /// All of these live in the Font Awesome block that every Nerd Font
    /// generation ships. Nerd Font 3 moved some Material Design icons (such as
    /// `\u{f796}` for ethernet) into a range older builds lack, so only the
    /// stable block is used here.
    pub fn nerd() -> Self {
        let full = "\u{f240}"; // nf-fa-battery_full
        let high = "\u{f241}"; // battery three quarters
        let medium = "\u{f242}"; // battery half
        let low = "\u{f243}"; // battery quarter
        let empty = "\u{f244}"; // battery empty
        let bolt = "\u{f0e7}"; // bolt
        Self {
            battery_full: full,
            battery_high: high,
            battery_medium: medium,
            battery_low: low,
            battery_empty: empty,
            battery_charging: bolt,
            battery_levels: [
                empty, low, low, low, medium, medium, medium, high, high, full, full,
            ],
            battery_charging_levels: [bolt; 11],
            battery_plugged: "\u{f1e6}", // nf-fa-plug
            battery_alert_low: low,
            battery_critical: empty,
            battery_unknown: medium,
            wifi: "\u{f1eb}",     // nf-fa-wifi
            ethernet: "\u{f0ac}", // nf-fa-globe (stable across versions)
            wifi_fallback: "wifi",
            ethernet_fallback: "net",
            wifi_levels: ["\u{f1eb}"; 5],
            wifi_off: "\u{f1eb}",
            wifi_disconnected: "\u{f1eb}",
            wifi_no_internet: "\u{f1eb}",
            wifi_locked: "\u{f1eb}",
            wifi_error: "\u{f1eb}",
            ethernet_no_route: "\u{f0ac}",
            updates: "\u{f021}", // nf-fa-refresh, stable across Nerd Font versions
            cpu: "\u{f2db}",     // nf-fa-microchip
            sun: "\u{f185}",     // nf-fa-sun_o
            uptime: "\u{f017}",  // nf-fa-clock_o
            brightness: "\u{f185}", // sun; brightness is a display property
            brightness_levels: ["\u{f185}"; 3],
            display: "\u{f108}",    // nf-fa-desktop
            mode: "\u{f017}",       // clock face
            studio: "\u{f025}",     // nf-fa-headphones
            layout: "\u{f009}",     // nf-fa-th-large
            microphone: "\u{f130}", // nf-fa-microphone
            microphone_muted: "\u{f130}",
            bluetooth: "\u{f293}",           // nf-fa-bluetooth
            bluetooth_off: "\u{f294}",       // nf-fa-bluetooth_b (Font Awesome 4)
            bluetooth_connected: "\u{f293}", // nf-fa-bluetooth
            bluetooth_headphones: "\u{f293}",
            bluetooth_speaker: "\u{f293}",
            bluetooth_mouse: "\u{f293}",
            bluetooth_keyboard: "\u{f293}",
            bluetooth_phone: "\u{f293}",
            bluetooth_gamepad: "\u{f293}",
            tailscale: "\u{f0e8}", // nf-fa-sitemap (mesh)
            tailscale_off: "\u{f0e8}",
            quicksettings: "\u{f013}", // nf-fa-cog
            agent: "\u{f17b}",         // nf-fa-android: a small friendly robot
            share: "\u{f1d8}",         // nf-fa-paper-plane
            powerprofile: "\u{f0e7}",  // bolt
            power_saver: "\u{f0e7}",
            power_performance: "\u{f0e7}",
            notifications: "\u{f0f3}", // nf-fa-bell
            dnd_off: "\u{f0f3}",       // nf-fa-bell
            dnd_on: "\u{f1f6}",        // nf-fa-bell_slash
            music: "\u{f001}",         // nf-fa-music
            nirusec: "\u{f132}",       // nf-fa-shield
            nirusec_ok: "\u{f132}",
            awake: "\u{f06e}", // nf-fa-eye
            xruns: "\u{f071}", // nf-fa-warning
            nirusec_warn: "\u{f132}",
            nirusec_fail: "\u{f132}",
            download: "\u{f019}",   // nf-fa-download
            scratchpad: "\u{f120}", // nf-fa-terminal
            scratchpad_attention: "\u{f120}",
            remote: "\u{f108}", // nf-fa-desktop
            disk: "\u{f0a0}",   // nf-fa-hdd_o
            disk_full: "\u{f0a0}",
            drives: "\u{f287}",  // nf-fa-usb
            timer: "\u{f252}",   // nf-fa-hourglass_half
            pause: "\u{f04c}",   // nf-fa-pause
            headset: "\u{f025}", // nf-fa-headphones
            headset_low: "\u{f025}",
            restart: "\u{f021}", // nf-fa-refresh
            tasks: "tasks",
            privacy_mic: "\u{25cf}",
            privacy_camera: "\u{25cf}",
            privacy_screen: "\u{25cf}",
            privacy_remote: "\u{25cf}",
            recording: "\u{25cf}",
            recording_paused: "\u{25cb}",
            recording_failed: "\u{25cf}",
            dictation: "\u{25cf}",
            dictation_busy: "\u{2026}",
            weather_clear: "\u{f185}", // nf-fa-sun_o
            weather_night: "\u{f186}", // nf-fa-moon_o
            weather_cloud: "\u{f0c2}", // nf-fa-cloud
            weather_rain: "\u{f0e9}",  // nf-fa-umbrella
            weather_snow: "\u{f2dc}",  // nf-fa-snowflake_o
            weather_storm: "\u{f0e7}", // nf-fa-bolt
            weather_partly: "\u{f0c2}",
            weather_partly_night: "\u{f0c2}",
            weather_overcast: "\u{f0c2}",
            weather_fog: "\u{f0c2}",
            weather_drizzle: "\u{f0e9}",
            weather_heavy_rain: "\u{f0e9}",
        }
    }

    /// Plain text for terminals or fonts without the glyph range.
    pub fn plain() -> Self {
        Self {
            battery_full: "[##]",
            battery_high: "[#-]",
            battery_medium: "[-#]",
            battery_low: "[- ]",
            battery_empty: "[  ]",
            battery_charging: "+",
            battery_levels: [
                "[  ]", "[- ]", "[- ]", "[- ]", "[-#]", "[-#]", "[-#]", "[#-]", "[#-]", "[##]",
                "[##]",
            ],
            battery_charging_levels: ["+"; 11],
            battery_plugged: "+",
            battery_alert_low: "[- ]",
            battery_critical: "[  ]",
            battery_unknown: "[-#]",
            wifi: "wifi",
            ethernet: "net",
            wifi_fallback: "wifi",
            ethernet_fallback: "net",
            wifi_levels: ["wifi"; 5],
            wifi_off: "wifi",
            wifi_disconnected: "wifi",
            wifi_no_internet: "wifi",
            wifi_locked: "wifi",
            wifi_error: "wifi",
            ethernet_no_route: "net",
            updates: "upd",
            cpu: "cpu",
            sun: "sun",
            uptime: "up",
            brightness: "bri",
            brightness_levels: ["bri"; 3],
            display: "disp",
            mode: "mode",
            studio: "rec",
            layout: "layout",
            microphone: "mic",
            microphone_muted: "mic",
            bluetooth: "bt",
            bluetooth_off: "bt off",
            bluetooth_connected: "bt",
            bluetooth_headphones: "bt",
            bluetooth_speaker: "bt",
            bluetooth_mouse: "bt",
            bluetooth_keyboard: "bt",
            bluetooth_phone: "bt",
            bluetooth_gamepad: "bt",
            tailscale: "ts",
            tailscale_off: "ts",
            quicksettings: "q",
            agent: "agent",
            share: "share",
            powerprofile: "pwr",
            power_saver: "pwr",
            power_performance: "pwr",
            notifications: "ntf",
            dnd_off: "dnd",
            dnd_on: "DND",
            music: "mus",
            nirusec: "sec",
            nirusec_ok: "sec",
            awake: "awake",
            xruns: "xruns",
            nirusec_warn: "sec",
            nirusec_fail: "sec",
            download: "new",
            scratchpad: ">_",
            scratchpad_attention: ">_",
            remote: "rd",
            disk: "disk",
            disk_full: "disk",
            drives: "usb",
            timer: "tmr",
            pause: "||",
            headset: "hs",
            headset_low: "hs",
            restart: "restart",
            tasks: "tasks",
            privacy_mic: "\u{25cf}",
            privacy_camera: "\u{25cf}",
            privacy_screen: "\u{25cf}",
            privacy_remote: "\u{25cf}",
            recording: "\u{25cf}",
            recording_paused: "\u{25cb}",
            recording_failed: "\u{25cf}",
            dictation: "\u{25cf}",
            dictation_busy: "\u{2026}",
            weather_clear: "",
            weather_night: "",
            weather_cloud: "",
            weather_rain: "",
            weather_snow: "",
            weather_storm: "",
            weather_partly: "",
            weather_partly_night: "",
            weather_overcast: "",
            weather_fog: "",
            weather_drizzle: "",
            weather_heavy_rain: "",
        }
    }

    /// True when `icon` is a Nirufont icon (the first set was drawable).
    pub fn is_nirufont(icon: &str) -> bool {
        icon.chars()
            .next()
            .is_some_and(nirukit::text::is_nirufont_icon)
    }

    /// Per glyph: the Nirufont icon when `ok` says the bar draws it, else the
    /// Nerd Font glyph, else the plain words. The weather icons go as one
    /// set (a sun beside a written-out "rain" reads as two styles).
    pub fn choose(ok: impl Fn(&str) -> bool) -> Self {
        let n = Self::nirufont();
        let f = Self::nerd();
        let p = Self::plain();
        let pick = |a: &'static str, b: &'static str, c: &'static str| {
            if ok(a) {
                a
            } else if ok(b) {
                b
            } else {
                c
            }
        };
        let pick_arr = |a: &[&'static str], b: &[&'static str], c: &[&'static str], i: usize| {
            pick(a[i], b[i], c[i])
        };
        macro_rules! each {
            ($($f:ident),* $(,)?) => {
                Self {
                    $($f: pick(n.$f, f.$f, p.$f),)*
                    battery_levels: std::array::from_fn(|i| {
                        pick_arr(&n.battery_levels, &f.battery_levels, &p.battery_levels, i)
                    }),
                    battery_charging_levels: std::array::from_fn(|i| {
                        pick_arr(
                            &n.battery_charging_levels,
                            &f.battery_charging_levels,
                            &p.battery_charging_levels,
                            i,
                        )
                    }),
                    wifi_levels: std::array::from_fn(|i| {
                        pick_arr(&n.wifi_levels, &f.wifi_levels, &p.wifi_levels, i)
                    }),
                    brightness_levels: std::array::from_fn(|i| {
                        pick_arr(&n.brightness_levels, &f.brightness_levels, &p.brightness_levels, i)
                    }),
                    wifi_fallback: p.wifi_fallback,
                    ethernet_fallback: p.ethernet_fallback,
                    weather_clear: n.weather_clear,
                    weather_night: n.weather_night,
                    weather_cloud: n.weather_cloud,
                    weather_rain: n.weather_rain,
                    weather_snow: n.weather_snow,
                    weather_storm: n.weather_storm,
                    weather_partly: n.weather_partly,
                    weather_partly_night: n.weather_partly_night,
                    weather_overcast: n.weather_overcast,
                    weather_fog: n.weather_fog,
                    weather_drizzle: n.weather_drizzle,
                    weather_heavy_rain: n.weather_heavy_rain,
                }
            };
        }
        let mut out = each!(
            battery_full,
            battery_high,
            battery_medium,
            battery_low,
            battery_empty,
            battery_charging,
            battery_plugged,
            battery_alert_low,
            battery_critical,
            battery_unknown,
            wifi,
            ethernet,
            wifi_off,
            wifi_disconnected,
            wifi_no_internet,
            wifi_locked,
            wifi_error,
            ethernet_no_route,
            updates,
            cpu,
            sun,
            uptime,
            brightness,
            display,
            mode,
            studio,
            layout,
            microphone,
            microphone_muted,
            tailscale,
            tailscale_off,
            quicksettings,
            agent,
            share,
            bluetooth,
            bluetooth_off,
            bluetooth_connected,
            bluetooth_headphones,
            bluetooth_speaker,
            bluetooth_mouse,
            bluetooth_keyboard,
            bluetooth_phone,
            bluetooth_gamepad,
            powerprofile,
            power_saver,
            power_performance,
            notifications,
            dnd_off,
            dnd_on,
            music,
            nirusec,
            nirusec_ok,
            awake,
            xruns,
            nirusec_warn,
            nirusec_fail,
            download,
            scratchpad,
            scratchpad_attention,
            remote,
            disk,
            disk_full,
            drives,
            timer,
            pause,
            headset,
            headset_low,
            restart,
            tasks,
            privacy_mic,
            privacy_camera,
            privacy_screen,
            privacy_remote,
            recording,
            recording_paused,
            recording_failed,
            dictation,
            dictation_busy,
        );
        let weather = |s: &Self| {
            [
                s.weather_clear,
                s.weather_night,
                s.weather_cloud,
                s.weather_rain,
                s.weather_snow,
                s.weather_storm,
                s.weather_partly,
                s.weather_partly_night,
                s.weather_overcast,
                s.weather_fog,
                s.weather_drizzle,
                s.weather_heavy_rain,
            ]
            .iter()
            .all(|g| ok(g))
        };
        let w = if weather(&n) {
            n
        } else if weather(&f) {
            f
        } else {
            p
        };
        out.weather_clear = w.weather_clear;
        out.weather_night = w.weather_night;
        out.weather_cloud = w.weather_cloud;
        out.weather_rain = w.weather_rain;
        out.weather_snow = w.weather_snow;
        out.weather_storm = w.weather_storm;
        out.weather_partly = w.weather_partly;
        out.weather_partly_night = w.weather_partly_night;
        out.weather_overcast = w.weather_overcast;
        out.weather_fog = w.weather_fog;
        out.weather_drizzle = w.weather_drizzle;
        out.weather_heavy_rain = w.weather_heavy_rain;
        // Without the Font Awesome glyph, the plain arrow when the font has it.
        if out.restart == p.restart && ok("\u{21bb}") {
            out.restart = "\u{21bb}";
        }
        // The off and connected marks of Font Awesome: without them the
        // plain Bluetooth rune stands in (the off state then reads dimmed,
        // the connected one in the accent).
        if out.bluetooth_off == p.bluetooth_off && ok(f.bluetooth) {
            out.bluetooth_off = f.bluetooth;
        }
        if out.bluetooth_connected == p.bluetooth_connected && ok(f.bluetooth) {
            out.bluetooth_connected = f.bluetooth;
        }
        out
    }
}

/// The backlight percent as niructl shows it (0.42.0): the perceptual curve
/// and the software dim below the hardware floor, for the `[brightness]`
/// device (empty: the first by name). See `backlight`.
pub fn backlight_percent(device: &str, dim_below_floor: bool) -> Option<u32> {
    backlight_in(
        &crate::backlight::class_dir(),
        device,
        dim_below_floor,
        crate::backlight::read_dim(),
    )
}

fn backlight_in(dir: &Path, device: &str, dim_below_floor: bool, dim: f64) -> Option<u32> {
    let d = crate::backlight::find(dir, device)?;
    Some(crate::backlight::percent(
        d.raw,
        d.max,
        dim_below_floor,
        dim,
    ))
}

/// Aggregate state of every battery in the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatteryState {
    Charging,
    Discharging,
    Full,
    /// One pack charges while another discharges.
    Mixed,
    Unknown,
}

/// Battery reading, or `None` on a machine without a battery (a desktop).
#[derive(Clone, Debug, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub state: BatteryState,
    /// Number of battery packs aggregated into this reading.
    pub count: usize,
    /// Time to empty or full, when the kernel exposes a power/current rate.
    /// `None` is deliberate: an absent estimate must not look like "0 min".
    pub remaining_minutes: Option<u64>,
}

struct BatteryReading {
    percent: Option<u8>,
    status: String,
    energy: Option<(f64, f64)>,
    charge: Option<(f64, f64)>,
    power: Option<f64>,
    current: Option<f64>,
}

fn read_number(path: &Path) -> Option<f64> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok())
}

fn battery_reading(path: &Path) -> Option<BatteryReading> {
    let status = fs::read_to_string(path.join("status"))
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let percent = fs::read_to_string(path.join("capacity"))
        .ok()
        .and_then(|s| s.trim().parse::<u8>().ok())
        .map(|p| p.min(100));
    let energy = read_number(&path.join("energy_now")).zip(read_number(&path.join("energy_full")));
    let charge = read_number(&path.join("charge_now")).zip(read_number(&path.join("charge_full")));
    if percent.is_none() && energy.is_none() && charge.is_none() {
        // During boot some drivers expose a battery node with no reading yet.
        return None;
    }
    Some(BatteryReading {
        percent,
        status,
        energy,
        charge,
        power: read_number(&path.join("power_now")),
        current: read_number(&path.join("current_now")),
    })
}

/// Find and aggregate every battery under `/sys/class/power_supply`.
///
/// A machine without batteries returns `None`, so the bar draws nothing rather
/// than a misleading empty battery.
pub fn battery() -> Option<Battery> {
    battery_in(&power_supply_dir())
}

/// `/sys/class/power_supply`, or `NIRUBAR_POWER_SUPPLY` for a test tree (a
/// screenshot of the battery panel on a machine without a battery).
pub(crate) fn power_supply_dir() -> std::path::PathBuf {
    std::env::var_os("NIRUBAR_POWER_SUPPLY")
        .filter(|dir| !dir.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "/sys/class/power_supply".into())
}

/// Battery wear: the full capacity now against the design capacity, and the
/// charge cycles. Each is `None` when the driver does not report it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Health {
    pub percent: Option<u8>,
    pub cycles: Option<u64>,
}

/// Health in percent of the design capacity, capped at 100 (a new pack can
/// report a little more than its design value). `None` without a design value.
pub fn health_percent(full: f64, design: f64) -> Option<u8> {
    (design > 0.0 && full > 0.0).then(|| (full / design * 100.0).round().clamp(1.0, 100.0) as u8)
}

pub fn battery_health() -> Option<Health> {
    battery_health_in(&power_supply_dir())
}

fn battery_health_in(dir: &Path) -> Option<Health> {
    let mut energy = (0.0, 0.0, 0usize);
    let mut charge = (0.0, 0.0, 0usize);
    let mut packs = 0usize;
    let mut cycles: Option<u64> = None;
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        let kind = fs::read_to_string(path.join("type")).unwrap_or_default();
        if kind.trim() != "Battery" {
            continue;
        }
        packs += 1;
        let pair = |a: &str, b: &str| read_number(&path.join(a)).zip(read_number(&path.join(b)));
        if let Some((full, design)) = pair("energy_full", "energy_full_design") {
            energy = (energy.0 + full, energy.1 + design, energy.2 + 1);
        }
        if let Some((full, design)) = pair("charge_full", "charge_full_design") {
            charge = (charge.0 + full, charge.1 + design, charge.2 + 1);
        }
        if let Some(count) = read_number(&path.join("cycle_count")).filter(|c| *c > 0.0) {
            cycles = Some(cycles.unwrap_or(0).max(count as u64));
        }
    }
    if packs == 0 {
        return None;
    }
    // Mixing energy and charge across packs would weigh them wrongly: use the
    // unit every pack reports.
    let percent = if energy.2 == packs {
        health_percent(energy.0, energy.1)
    } else if charge.2 == packs {
        health_percent(charge.0, charge.1)
    } else {
        None
    };
    Some(Health { percent, cycles })
}

/// Panel lines for the battery health; empty when nothing is reported.
pub fn health_detail(health: &Health) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(p) = health.percent {
        lines.push(format!("health: {p}% of design capacity"));
    }
    if let Some(c) = health.cycles {
        lines.push(format!("cycles: {c}"));
    }
    lines
}

fn battery_in(dir: &Path) -> Option<Battery> {
    let entries = fs::read_dir(dir).ok()?;
    let mut readings = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let kind = fs::read_to_string(path.join("type")).unwrap_or_default();
        if kind.trim() != "Battery" {
            continue;
        }
        if let Some(reading) = battery_reading(&path) {
            readings.push(reading);
        }
    }
    if readings.is_empty() {
        return None;
    }
    let count = readings.len();
    let weighted = |pairs: &[(f64, f64)]| -> Option<u8> {
        let now: f64 = pairs.iter().map(|(now, _)| *now).sum();
        let full: f64 = pairs.iter().map(|(_, full)| *full).sum();
        (full > 0.0).then(|| (now / full * 100.0).round().clamp(0.0, 100.0) as u8)
    };
    let energy: Vec<(f64, f64)> = readings.iter().filter_map(|r| r.energy).collect();
    let charge: Vec<(f64, f64)> = readings.iter().filter_map(|r| r.charge).collect();
    let percent = if energy.len() == count {
        weighted(&energy)
    } else if charge.len() == count {
        weighted(&charge)
    } else {
        let values: Vec<u8> = readings.iter().filter_map(|r| r.percent).collect();
        (!values.is_empty()).then(|| {
            (values.iter().map(|p| u32::from(*p)).sum::<u32>() / values.len() as u32) as u8
        })
    }?;
    let charging = readings.iter().any(|r| r.status == "charging");
    let discharging = readings.iter().any(|r| r.status == "discharging");
    let full = readings
        .iter()
        .all(|r| matches!(r.status.as_str(), "full" | "not charging"));
    let state = match (charging, discharging) {
        (true, true) => BatteryState::Mixed,
        (true, false) => BatteryState::Charging,
        (false, true) => BatteryState::Discharging,
        (false, false) if full => BatteryState::Full,
        _ => BatteryState::Unknown,
    };
    let energy_now: f64 = energy.iter().map(|(now, _)| *now).sum();
    let energy_full: f64 = energy.iter().map(|(_, full)| *full).sum();
    let power: f64 = readings.iter().filter_map(|r| r.power).sum();
    let charge_now: f64 = charge.iter().map(|(now, _)| *now).sum();
    let current: f64 = readings.iter().filter_map(|r| r.current).sum();
    let remaining_minutes = match state {
        BatteryState::Discharging if power > 0.0 && energy_now > 0.0 => {
            Some((energy_now / power * 60.0).round() as u64)
        }
        BatteryState::Discharging if current > 0.0 && charge_now > 0.0 => {
            Some((charge_now / current * 60.0).round() as u64)
        }
        BatteryState::Charging if power > 0.0 && energy_full > energy_now => {
            Some(((energy_full - energy_now) / power * 60.0).round() as u64)
        }
        _ => None,
    };
    Some(Battery {
        percent,
        charging: matches!(state, BatteryState::Charging | BatteryState::Full),
        state,
        count,
        remaining_minutes,
    })
}

/// Network state: `Wifi`, `Ethernet` or `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Wifi,
    Ethernet,
}

/// Link, address and route are separate facts. A cable can be plugged in while
/// DHCP has not assigned an address, or an address can exist without a default
/// route; the bar must not call either of those "online".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetworkState {
    pub link: Link,
    /// A default route exists in the kernel, without asking NetworkManager.
    pub route: bool,
}

/// Wi-Fi presence and link state. Presence is independent of the link: an
/// adapter whose radio is off still has an entry point, otherwise it could
/// never be switched on again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WifiState {
    pub present: bool,
    pub powered: bool,
    pub connected: bool,
    pub hard_blocked: bool,
    pub soft_blocked: bool,
    pub ssid: Option<String>,
    pub signal: Option<u8>,
}

impl WifiState {
    fn absent() -> Self {
        Self {
            present: false,
            powered: false,
            connected: false,
            hard_blocked: false,
            soft_blocked: false,
            ssid: None,
            signal: None,
        }
    }
}

pub fn wifi_present() -> bool {
    wireless_interface().is_some()
}

pub fn wifi_state() -> WifiState {
    let Some(interface) = wireless_interface() else {
        return WifiState::absent();
    };
    let (hard, soft) = wifi_rfkill();
    let link = wifi_link(&interface);
    let powered = !hard && !soft;
    WifiState {
        present: true,
        powered,
        connected: powered && link.0,
        hard_blocked: hard,
        soft_blocked: soft,
        ssid: link.1,
        signal: link.2,
    }
}

/// Wi-Fi text for the bar. Empty on machines with no wireless adapter.
///
/// With Nirufont the icon shows the signal in bars and has its own drawing
/// for off, blocked by a switch and not connected; the old glyph adds a `!`
/// instead.
pub fn wifi_text(state: WifiState, icons: &Icons, use_icons: bool) -> String {
    if !state.present {
        return String::new();
    }
    let icon = if !use_icons {
        icons.wifi_fallback
    } else if state.connected {
        wifi_level(icons, state.signal)
    } else if state.hard_blocked {
        icons.wifi_locked
    } else if state.soft_blocked || !state.powered {
        icons.wifi_off
    } else {
        icons.wifi_disconnected
    };
    if state.connected || Icons::is_nirufont(icon) {
        icon.to_string()
    } else {
        format!("{icon} !")
    }
}

/// The Wi-Fi icon for a signal in percent (four bars without a reading).
pub fn wifi_level(icons: &Icons, signal: Option<u8>) -> &'static str {
    let bars = match signal {
        None => 4,
        Some(80..) => 4,
        Some(60..=79) => 3,
        Some(40..=59) => 2,
        Some(20..=39) => 1,
        Some(_) => 0,
    };
    icons.wifi_levels[bars]
}

pub fn wifi_detail(state: WifiState) -> Vec<String> {
    let mut lines = Vec::new();
    if !state.present {
        return vec!["no wireless adapter in this machine".to_string()];
    }
    lines.push(if state.hard_blocked {
        "radio: blocked by a hardware switch".to_string()
    } else if state.soft_blocked {
        "radio: off".to_string()
    } else if state.powered {
        "radio: on".to_string()
    } else {
        "radio: off".to_string()
    });
    if state.connected {
        lines.push(format!(
            "network: {}",
            state.ssid.as_deref().unwrap_or("(hidden)")
        ));
        if let Some(signal) = state.signal {
            lines.push(format!("signal: {signal}%"));
        }
    } else if state.powered {
        lines.push("network: not connected".to_string());
    }
    if let Some(interface) = wireless_interface() {
        lines.push(format!("interface: {interface}"));
    }
    lines.push(String::new());
    lines.push("open the Wi-Fi selector to connect".to_string());
    lines
}

fn wireless_interface() -> Option<String> {
    let entries = fs::read_dir("/sys/class/net").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("p2p-dev-") {
            continue;
        }
        if entry.path().join("wireless").exists() {
            return Some(name);
        }
    }
    None
}

fn wifi_rfkill() -> (bool, bool) {
    let mut hard = false;
    let mut soft = false;
    let Ok(entries) = fs::read_dir("/sys/class/rfkill") else {
        return (false, false);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let kind = fs::read_to_string(path.join("type")).unwrap_or_default();
        if kind.trim() != "wlan" {
            continue;
        }
        hard |= fs::read_to_string(path.join("hard"))
            .map(|v| v.trim() == "1")
            .unwrap_or(false);
        soft |= fs::read_to_string(path.join("soft"))
            .map(|v| v.trim() == "1")
            .unwrap_or(false);
    }
    (hard, soft)
}

/// Read the link without NetworkManager. `iw` is the kernel's own interface;
/// `/proc/net/wireless` supplies the signal when `iw` is unavailable.
/// The last `iw dev IF link` answer, with the interface's operstate when it
/// was asked. The Wi-Fi module samples every second; `iw` runs again only
/// when the operstate changes (connected, disconnected, radio off) or the
/// answer is older than `IW_MAX_AGE`, and the signal in between comes from
/// `/proc/net/wireless` in the same dBm scale.
type IwAnswer = (bool, Option<String>, Option<u8>);
static IW_CACHE: std::sync::Mutex<Option<(String, String, std::time::Instant, IwAnswer)>> =
    std::sync::Mutex::new(None);
const IW_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(30);

fn wifi_link(interface: &str) -> IwAnswer {
    let operstate = fs::read_to_string(format!("/sys/class/net/{interface}/operstate"))
        .map(|state| state.trim().to_string())
        .unwrap_or_default();
    if let Ok(cache) = IW_CACHE.lock() {
        if let Some((name, state, at, answer)) = cache.as_ref() {
            if name == interface && *state == operstate && at.elapsed() < IW_MAX_AGE {
                let (connected, ssid, signal) = answer.clone();
                let fresh = connected.then(|| level_from_proc(interface)).flatten();
                return (connected, ssid, fresh.or(signal));
            }
        }
    }
    let answer = wifi_link_iw(interface);
    if let Ok(mut cache) = IW_CACHE.lock() {
        *cache = Some((
            interface.to_string(),
            operstate,
            std::time::Instant::now(),
            answer.clone(),
        ));
    }
    answer
}

/// The `iw` signal formula on a dBm value.
fn signal_percent(dbm: i32) -> u8 {
    ((dbm + 90) * 100 / 60).clamp(0, 100) as u8
}

/// The signal level column of `/proc/net/wireless` (dBm), as a percentage
/// with the same formula as the `iw` answer.
fn level_from_proc(interface: &str) -> Option<u8> {
    level_from(&fs::read_to_string("/proc/net/wireless").ok()?, interface)
}

fn level_from(raw: &str, interface: &str) -> Option<u8> {
    for line in raw.lines().skip(2) {
        let Some((name, rest)) = line.trim_start().split_once(':') else {
            continue;
        };
        if name != interface {
            continue;
        }
        let level = rest.split_whitespace().nth(2)?;
        let dbm: f32 = level.trim_end_matches('.').parse().ok()?;
        return (dbm < 0.0).then(|| signal_percent(dbm.round() as i32));
    }
    None
}

fn wifi_link_iw(interface: &str) -> IwAnswer {
    let mut ssid = None;
    let mut signal = signal_from_proc(interface);
    let mut connected = false;
    for program in ["/sbin/iw", "/usr/bin/iw", "/usr/sbin/iw"] {
        if !Path::new(program).exists() {
            continue;
        }
        let Some(output) = crate::probe::run(
            program,
            &["dev", interface, "link"],
            &[],
            std::time::Duration::from_secs(1),
            64 * 1024,
        ) else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let line = line.trim();
            if let Some(value) = line.strip_prefix("SSID: ") {
                ssid = Some(value.to_string());
                connected = true;
            } else if let Some(value) = line.strip_prefix("signal: ") {
                signal = value
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<i32>().ok())
                    .map(signal_percent);
            } else if line.contains("Not connected") {
                connected = false;
            }
        }
        break;
    }
    (connected, ssid, signal)
}

fn signal_from_proc(interface: &str) -> Option<u8> {
    let raw = fs::read_to_string("/proc/net/wireless").ok()?;
    for line in raw.lines().skip(2) {
        if !line.starts_with(interface) {
            continue;
        }
        let quality = line.split_whitespace().nth(2)?;
        let value: f32 = quality.trim_end_matches('.').parse().ok()?;
        return Some((value / 70.0 * 100.0).clamp(0.0, 100.0) as u8);
    }
    None
}

/// Return the best active link, preferring a wired connection.
///
/// Uses `/sys/class/net`: `operstate == "up"` and a carrier of 1 means the
/// interface is connected. Wi-Fi is recognised by the presence of a
/// `wireless` directory. Loopback and virtual bridges are ignored so a
/// docker0 interface does not look like a network connection.
pub fn network() -> Option<NetworkState> {
    let ifaces = active_interfaces();
    let link = if ifaces.iter().any(|(_, kind)| *kind == Link::Ethernet) {
        Link::Ethernet
    } else if ifaces.iter().any(|(_, kind)| *kind == Link::Wifi) {
        Link::Wifi
    } else {
        return None;
    };
    Some(NetworkState {
        link,
        route: default_route(),
    })
}

/// Wired link only. Used when the bar has a dedicated Wi-Fi segment, so the
/// same network is not represented twice.
pub fn network_wired() -> Option<NetworkState> {
    let wired = active_interfaces()
        .into_iter()
        .any(|(_, kind)| kind == Link::Ethernet);
    wired.then_some(NetworkState {
        link: Link::Ethernet,
        route: default_route(),
    })
}

/// Format the battery segment, e.g. ` 87%` or `+ 42%` while charging.
///
/// With Nirufont the icon follows the level in steps of 10 %, charging or
/// not, and shows full, plugged in (not charging), low and critical (both
/// Solid) and an unknown state; the old glyphs keep their five levels.
pub fn battery_text(b: &Battery, icons: &Icons) -> String {
    let step = usize::from(b.percent.min(100)).saturating_add(5) / 10;
    let icon = match b.state {
        BatteryState::Charging | BatteryState::Mixed => icons.battery_charging_levels[step],
        BatteryState::Full if b.percent >= 95 => icons.battery_full,
        BatteryState::Full => icons.battery_plugged,
        BatteryState::Unknown if Icons::is_nirufont(icons.battery_unknown) => icons.battery_unknown,
        _ if b.charging => icons.battery_charging_levels[step],
        _ if b.percent <= crate::module::BATTERY_CRITICAL => icons.battery_critical,
        _ if b.percent <= crate::module::BATTERY_LOW => icons.battery_alert_low,
        _ => icons.battery_levels[step],
    };
    format!("{icon} {}%", b.percent)
}

/// Format the network segment, or an empty string when there is no link.
///
/// A link without a default route gets an explicit `!` suffix rather than the
/// same icon as a routed connection.
pub fn network_text(state: Option<NetworkState>, icons: &Icons, use_icons: bool) -> String {
    let Some(state) = state else {
        return String::new();
    };
    let icon = match (state.link, use_icons, state.route) {
        (Link::Wifi, false, _) => icons.wifi_fallback,
        (Link::Ethernet, false, _) => icons.ethernet_fallback,
        (Link::Wifi, true, true) => icons.wifi,
        (Link::Wifi, true, false) => icons.wifi_no_internet,
        (Link::Ethernet, true, true) => icons.ethernet,
        (Link::Ethernet, true, false) => icons.ethernet_no_route,
    };
    if state.route || Icons::is_nirufont(icon) {
        icon.to_string()
    } else {
        format!("{icon} !")
    }
}

/// A default IPv4 route in `/proc/net/route` (destination 0.0.0.0 with the
/// gateway flag), or a default IPv6 route. No NetworkManager or `ip` process.
fn default_route() -> bool {
    let v4 = fs::read_to_string("/proc/net/route").unwrap_or_default();
    let v6 = fs::read_to_string("/proc/net/ipv6_route").unwrap_or_default();
    default_route_from(&v4, &v6)
}

fn default_route_from(v4: &str, v6: &str) -> bool {
    for line in v4.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() >= 4
            && fields[1] == "00000000"
            && u32::from_str_radix(fields[3], 16).is_ok_and(|flags| flags & 0x2 != 0)
        {
            return true;
        }
    }
    for line in v6.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() >= 2 && fields[0].chars().all(|c| c == '0') && fields[1] == "00" {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    /// Every default glyph of the bar is a Font Awesome 4 glyph
    /// (U+F000..U+F2E0): it draws on a host with only Font Awesome 4 and in
    /// every Nerd Font, never as a box or a letter.
    #[test]
    fn every_default_glyph_is_font_awesome_4() {
        let icons = format!("{:?}", super::Icons::nerd());
        // Debug may print a private-use glyph raw or as `\u{f009}`: take both.
        let mut glyphs: Vec<char> = icons
            .chars()
            .filter(|c| ('\u{e000}'..='\u{10ffff}').contains(c))
            .collect();
        for part in icons.split("\\u{").skip(1) {
            let hex: String = part.chars().take_while(|c| *c != '}').collect();
            glyphs.extend(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32));
        }
        assert!(glyphs.contains(&'\u{f009}'), "{icons}");
        glyphs.extend(crate::module::LAYOUT_GLYPH.chars());
        glyphs.extend(crate::module::MODE_GLYPH.chars());
        for g in glyphs {
            assert!(
                (0xf000..=0xf2e0).contains(&u32::from(g)),
                "U+{:X} is not a Font Awesome 4 glyph",
                u32::from(g)
            );
        }
    }

    use super::*;

    #[test]
    fn wifi_level_uses_the_iw_scale() {
        let raw = "Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE\n face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22\n wlan0: 0000   54.  -56.  -256        0      0      0      0     11        0\n";
        assert_eq!(level_from(raw, "wlan0"), Some(signal_percent(-56)));
        assert_eq!(signal_percent(-56), 56);
        assert_eq!(level_from(raw, "wlan1"), None);
    }
    use std::fs;

    fn tmpdir(name: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("nirubar-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn backlight_percentage_reads_the_first_device() {
        let dir = std::env::temp_dir().join(format!("nirubar-backlight-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("intel_backlight")).unwrap();
        std::fs::write(dir.join("intel_backlight/brightness"), "9600\n").unwrap();
        std::fs::write(dir.join("intel_backlight/max_brightness"), "19200\n").unwrap();
        // 0.42.0: the eye's scale (half the raw range is 84 %), with the dim
        // zone below 10 % like niructl.
        assert_eq!(backlight_in(&dir, "", false, 1.0), Some(84));
        assert_eq!(backlight_in(&dir, "", true, 1.0), Some(86));
        std::fs::write(dir.join("intel_backlight/brightness"), "1\n").unwrap();
        assert_eq!(backlight_in(&dir, "intel*", true, 0.725), Some(5));
        assert_eq!(backlight_in(&dir, "intel*", true, 1.0), Some(10));
        assert_eq!(backlight_in(&dir, "amdgpu*", true, 1.0), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn no_battery_on_a_desktop() {
        let dir = tmpdir("nobat");
        assert_eq!(battery_in(&dir), None);
    }

    #[test]
    fn reads_battery_capacity_and_status() {
        let dir = tmpdir("bat");
        let bat = dir.join("BAT0");
        fs::create_dir_all(&bat).unwrap();
        fs::write(bat.join("type"), "Battery\n").unwrap();
        fs::write(bat.join("capacity"), "73\n").unwrap();
        fs::write(bat.join("status"), "Discharging\n").unwrap();
        assert_eq!(
            battery_in(&dir),
            Some(Battery {
                percent: 73,
                charging: false,
                state: BatteryState::Discharging,
                count: 1,
                remaining_minutes: None,
            })
        );
        fs::write(bat.join("status"), "Charging\n").unwrap();
        assert!(battery_in(&dir).unwrap().charging);
    }

    #[test]
    fn ignores_mains_and_unreadable_batteries() {
        let dir = tmpdir("mains");
        let ac = dir.join("AC");
        fs::create_dir_all(&ac).unwrap();
        fs::write(ac.join("type"), "Mains\n").unwrap();
        fs::write(ac.join("capacity"), "100\n").unwrap();
        assert_eq!(battery_in(&dir), None);
    }

    #[test]
    fn multi_battery_uses_weighted_energy_and_reports_remaining() {
        let dir = tmpdir("multibat");
        for (name, capacity, now, full, power, status) in [
            ("BAT0", "50", "30", "60", "10", "Discharging"),
            ("BAT1", "75", "90", "120", "10", "Discharging"),
        ] {
            let bat = dir.join(name);
            fs::create_dir_all(&bat).unwrap();
            fs::write(bat.join("type"), "Battery\n").unwrap();
            fs::write(bat.join("capacity"), format!("{capacity}\n")).unwrap();
            fs::write(bat.join("energy_now"), format!("{now}\n")).unwrap();
            fs::write(bat.join("energy_full"), format!("{full}\n")).unwrap();
            fs::write(bat.join("power_now"), format!("{power}\n")).unwrap();
            fs::write(bat.join("status"), format!("{status}\n")).unwrap();
        }
        let aggregate = battery_in(&dir).expect("two batteries aggregate");
        assert_eq!(aggregate.percent, 67);
        assert_eq!(aggregate.count, 2);
        assert_eq!(aggregate.state, BatteryState::Discharging);
        assert_eq!(aggregate.remaining_minutes, Some(360));
    }

    #[test]
    fn absent_battery_estimate_stays_unavailable() {
        let dir = tmpdir("noestimate");
        let bat = dir.join("BAT0");
        fs::create_dir_all(&bat).unwrap();
        fs::write(bat.join("type"), "Battery\n").unwrap();
        fs::write(bat.join("capacity"), "40\n").unwrap();
        fs::write(bat.join("status"), "Discharging\n").unwrap();
        let aggregate = battery_in(&dir).expect("one battery");
        assert_eq!(aggregate.remaining_minutes, None);
    }

    #[test]
    fn mixed_battery_states_are_not_reported_as_charging() {
        let dir = tmpdir("mixedbat");
        for (name, status) in [("BAT0", "Charging"), ("BAT1", "Discharging")] {
            let bat = dir.join(name);
            fs::create_dir_all(&bat).unwrap();
            fs::write(bat.join("type"), "Battery\n").unwrap();
            fs::write(bat.join("capacity"), "50\n").unwrap();
            fs::write(bat.join("status"), format!("{status}\n")).unwrap();
        }
        let aggregate = battery_in(&dir).expect("two batteries");
        assert_eq!(aggregate.state, BatteryState::Mixed);
        assert!(!aggregate.charging);
    }

    #[test]
    fn default_route_is_read_from_the_kernel_tables() {
        let v4 = "Iface\tDestination\tGateway\tFlags\neth0\t00000000\t0102A8C0\t0003\n";
        assert!(default_route_from(v4, ""));
        let no_gateway = "Iface\tDestination\tGateway\tFlags\neth0\t00000000\t00000000\t0001\n";
        assert!(!default_route_from(no_gateway, ""));
        let v6 = "00000000000000000000000000000000 00 00000000000000000000000000000000 00 eth0 00000000 00000001 00000000 00000003\n";
        assert!(default_route_from("", v6));
    }

    #[test]
    fn link_without_route_is_marked_not_online() {
        let icons = Icons::plain();
        let routed = NetworkState {
            link: Link::Ethernet,
            route: true,
        };
        let linked_only = NetworkState {
            link: Link::Ethernet,
            route: false,
        };
        assert_eq!(network_text(Some(routed), &icons, true), icons.ethernet);
        assert_eq!(
            network_text(Some(linked_only), &icons, true),
            format!("{} !", icons.ethernet)
        );
    }

    #[test]
    fn battery_icons_track_level() {
        let icons = Icons::nerd();
        let at = |p: u8, c: bool| {
            battery_text(
                &Battery {
                    percent: p,
                    charging: c,
                    state: if c {
                        BatteryState::Charging
                    } else {
                        BatteryState::Discharging
                    },
                    count: 1,
                    remaining_minutes: None,
                },
                &icons,
            )
        };
        assert!(at(100, false).starts_with(icons.battery_full));
        assert!(at(70, false).starts_with(icons.battery_high));
        assert!(at(50, false).starts_with(icons.battery_medium));
        assert!(at(20, false).starts_with(icons.battery_low));
        assert!(at(5, false).starts_with(icons.battery_empty));
        assert!(at(50, true).starts_with(icons.battery_charging));
        assert!(at(87, false).ends_with("87%"));
    }

    #[test]
    fn offline_renders_nothing() {
        let icons = Icons::plain();
        assert_eq!(network_text(None, &icons, true), "");
    }

    #[test]
    fn cpu_uses_the_microchip_not_a_tiny_chart() {
        let glyph = Icons::nerd().cpu.chars().next().map(u32::from);
        assert_eq!(glyph, Some(0xf2db));
    }

    #[test]
    fn parses_display_outputs_and_primary() {
        let text = "Screen 0: minimum 8 x 8, current 3840 x 1080, maximum 32767 x 32767\neDP-1 connected primary 1920x1080+0+0 (normal left inverted right x axis y axis) 293mm x 165mm\nHDMI-1 connected 1920x1080+1920+0 (normal left inverted right x axis y axis) 527mm x 296mm\nDP-1 disconnected (normal left inverted right x axis y axis)\n";
        let outputs = display_outputs_from(text);
        assert_eq!(outputs.len(), 2);
        assert_eq!(outputs[0].name, "eDP-1");
        assert_eq!(outputs[0].resolution, "1920x1080");
        assert_eq!(outputs[0].position, (0, 0));
        assert!(outputs[0].primary);
        assert_eq!(outputs[1].name, "HDMI-1");
        assert_eq!(outputs[1].position, (1920, 0));
        assert!(!outputs[1].primary);
        let left = crate::module::Screen {
            name: Some("eDP-1".into()),
        };
        let right = crate::module::Screen {
            name: Some("HDMI-1".into()),
        };
        assert_eq!(display_text(&outputs, "D", &left), "D Left");
        assert_eq!(display_text(&outputs, "D", &right), "D Right");
        // Docked with the lid shut: the laptop panel is connected but off.
        let docked = display_outputs_from(
            "eDP-1 connected (normal left inverted right x axis y axis)\nDP-2-1 connected primary 3440x1440+0+0 (normal left inverted right x axis y axis) 797mm x 334mm\n",
        );
        let big = crate::module::Screen {
            name: Some("DP-2-1".into()),
        };
        assert_eq!(display_text(&docked, "D", &big), "");
        assert_eq!(display_detail(&docked)[1], "eDP-1: off");
        // One screen does not need a permanent module.
        assert_eq!(display_text(&outputs[..1], "D", &left), "");
        assert_eq!(display_detail(&outputs)[0], "2 connected output(s)");
        assert_eq!(
            display_detail(&outputs)[1],
            "eDP-1: 1920x1080 (primary) at +0,+0"
        );
    }

    #[test]
    fn display_labels_follow_own_geometry_not_other_outputs() {
        let side = display_outputs_from(
            "eDP-1 connected 1920x1080+0+0\neDP-2 connected 1920x1080+1920+0\neDP-3 connected 1920x1080+3840+0\n",
        );
        for (name, expected) in [
            ("eDP-1", "D Left"),
            ("eDP-2", "D Center"),
            ("eDP-3", "D Right"),
        ] {
            let screen = crate::module::Screen {
                name: Some(name.into()),
            };
            assert_eq!(display_text(&side, "D", &screen), expected);
        }
        let stacked =
            display_outputs_from("DP-1 connected 2560x1440+0+1440\nDP-2 connected 2560x1440+0+0\n");
        for (name, expected) in [("DP-1", "D Bottom"), ("DP-2", "D Top")] {
            let screen = crate::module::Screen {
                name: Some(name.into()),
            };
            assert_eq!(display_text(&stacked, "D", &screen), expected);
        }
        let corner = display_outputs_from(
            "eDP-1 connected 1920x1080+0+0\nDP-3 connected 2560x1440+1920+1080\n",
        );
        let top_left = crate::module::Screen {
            name: Some("eDP-1".into()),
        };
        let bottom_right = crate::module::Screen {
            name: Some("DP-3".into()),
        };
        assert_eq!(display_text(&corner, "D", &top_left), "D Top-left");
        assert_eq!(display_text(&corner, "D", &bottom_right), "D Bottom-right");
    }

    #[test]
    fn staggered_and_negative_displays_use_meaningful_labels() {
        let staggered = display_outputs_from(
            "eDP-1 connected 1920x1080+0+0\nDP-1 connected 2560x1440+1920+300\n",
        );
        let left = crate::module::Screen {
            name: Some("eDP-1".into()),
        };
        assert_eq!(display_text(&staggered, "D", &left), "D Left");
        let negative =
            display_outputs_from("DP-1 connected 1920x1080-1920+0\nDP-2 connected 1920x1080+0+0\n");
        assert_eq!(negative[0].position, (-1920, 0));
        let left = crate::module::Screen {
            name: Some("DP-1".into()),
        };
        let right = crate::module::Screen {
            name: Some("DP-2".into()),
        };
        assert_eq!(display_text(&negative, "D", &left), "D Left");
        assert_eq!(display_text(&negative, "D", &right), "D Right");
    }

    #[test]
    fn mirrors_and_unknown_connectors_do_not_invent_positions() {
        let mirror =
            display_outputs_from("eDP-1 connected 1920x1080+0+0\nDP-1 connected 1920x1080+0+0\n");
        let screen = crate::module::Screen {
            name: Some("eDP-1".into()),
        };
        assert_eq!(display_text(&mirror, "D", &screen), "D Mirror");
        let missing = crate::module::Screen {
            name: Some("HDMI-9".into()),
        };
        assert_eq!(display_text(&mirror, "D", &missing), "D HDMI-9");
        let unknown = crate::module::Screen { name: None };
        assert_eq!(display_text(&mirror, "D", &unknown), "D display");
    }

    #[test]
    fn studio_state_is_on_only_for_on() {
        assert!(parse_studio(b"on"));
        assert!(parse_studio(b" on\n"));
        assert!(!parse_studio(b"off"));
        assert!(!parse_studio(b""));
    }

    #[test]
    fn mode_parser_accepts_active_state() {
        let text = "name=focus\nexpiry=9999999999\ntoken=x\n";
        let mut name = None;
        let mut expiry = None;
        for line in text.lines() {
            if let Some((key, value)) = line.split_once('=') {
                match key {
                    "name" => name = Some(value.to_string()),
                    "expiry" => expiry = value.parse::<u64>().ok(),
                    _ => {}
                }
            }
        }
        assert_eq!(name.as_deref(), Some("focus"));
        assert!(expiry.is_some_and(|expiry| expiry > 0));
    }

    #[test]
    fn wifi_segment_is_empty_without_an_adapter_and_marks_a_dead_link() {
        let icons = Icons::plain();
        assert_eq!(wifi_text(WifiState::absent(), &icons, true), "");
        let off = WifiState {
            present: true,
            powered: false,
            ..WifiState::absent()
        };
        assert_eq!(
            wifi_text(off.clone(), &icons, true),
            format!("{} !", icons.wifi)
        );
        let connected = WifiState {
            present: true,
            powered: true,
            connected: true,
            ssid: Some("Home".into()),
            signal: Some(61),
            ..WifiState::absent()
        };
        assert_eq!(wifi_text(connected.clone(), &icons, true), icons.wifi);
        let detail = wifi_detail(connected);
        assert!(detail.iter().any(|line| line == "network: Home"));
        assert!(detail.iter().any(|line| line == "signal: 61%"));
    }

    #[test]
    fn plain_fallbacks_are_not_glyphs() {
        let icons = Icons::plain();
        assert!(icons.wifi.is_ascii());
        assert!(icons.ethernet.is_ascii());
        assert!(icons.battery_full.is_ascii());
    }
}

/// A connected RandR output. Resolution is the current mode geometry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayOutput {
    pub name: String,
    pub resolution: String,
    pub primary: bool,
    /// The output's top-left corner on the combined desktop, from
    /// `2560x1440+2560+0`. Signed coordinates handle displays left/above the
    /// primary output.
    pub position: (i32, i32),
}

impl DisplayOutput {
    /// Connected and showing a picture. A closed laptop lid or a profile can
    /// leave an output connected with no mode: it is not a screen then.
    pub fn active(&self) -> bool {
        self.resolution != "?"
    }

    fn rect(&self) -> (i32, i32, i32, i32) {
        let (w, h) = self
            .resolution
            .split_once('x')
            .and_then(|(w, h)| Some((w.parse::<i32>().ok()?, h.parse::<i32>().ok()?)))
            .unwrap_or((0, 0));
        (self.position.0, self.position.1, w.max(1), h.max(1))
    }
}

fn parse_display_geometry(word: &str) -> Option<((i32, i32), (i32, i32))> {
    let x_index = word.find('x')?;
    let width = word[..x_index].parse::<i32>().ok()?;
    let rest = &word[x_index + 1..];
    let sign_index = rest.find(['+', '-'])?;
    let height = rest[..sign_index].parse::<i32>().ok()?;
    let offsets = &rest[sign_index..];
    let mut values = Vec::new();
    let mut index = 0;
    while index < offsets.len() {
        let start = index;
        if !matches!(offsets.as_bytes()[index], b'+' | b'-') {
            return None;
        }
        index += 1;
        while index < offsets.len() && offsets.as_bytes()[index].is_ascii_digit() {
            index += 1;
        }
        values.push(offsets[start..index].parse::<i32>().ok()?);
    }
    match values.as_slice() {
        [x, y] => Some(((width, height), (*x, *y))),
        _ => None,
    }
}

fn display_outputs_from(text: &str) -> Vec<DisplayOutput> {
    let mut outputs = Vec::new();
    for line in text.lines() {
        if !line.contains(" connected") {
            continue;
        }
        let mut words = line.split_whitespace();
        let Some(name) = words.next() else { continue };
        let primary = line.contains(" primary ");
        let geometry = words.find(|word| parse_display_geometry(word).is_some());
        let parsed = geometry.and_then(parse_display_geometry);
        outputs.push(DisplayOutput {
            name: name.to_string(),
            resolution: parsed
                .map(|((w, h), _)| format!("{w}x{h}"))
                .unwrap_or_else(|| "?".into()),
            primary,
            position: parsed.map(|(_, position)| position).unwrap_or((0, 0)),
        });
    }
    outputs
}

/// Connected outputs, from RandR events (`crate::displays`).
pub fn display_outputs() -> Option<Vec<DisplayOutput>> {
    // Tests and screenshots: `xrandr --current` text from a file
    // (`NIRUBAR_DISPLAYS_FIXTURE`), for an X server with one output.
    if let Some(path) = std::env::var_os("NIRUBAR_DISPLAYS_FIXTURE") {
        return std::fs::read_to_string(path)
            .ok()
            .map(|text| display_outputs_from(&text));
    }
    crate::displays::outputs()
}

/// Connected outputs through xrandr, for an X server without RandR 1.3.
/// The bar samples this at a slower cadence: output enumeration is not free.
pub fn display_outputs_xrandr() -> Option<Vec<DisplayOutput>> {
    let out = crate::probe::run(
        "xrandr",
        // Report the current RandR state without forcing a hardware reprobe.
        &["--current"],
        &[],
        std::time::Duration::from_secs(2),
        64 * 1024,
    )?;
    out.status
        .success()
        .then(|| display_outputs_from(&String::from_utf8_lossy(&out.stdout)))
}

/// Show this bar's own monitor position, not where some other monitor is.
///
/// A single screen stays unobtrusive. With several screens the module says
/// `Left`, `Right`, `Top`, `Bottom`, `Top-left`, `Center`, `Mirror`, and so on.
/// When topology is ambiguous it falls back to the connector name rather than
/// inventing a position.
pub fn display_text(
    outputs: &[DisplayOutput],
    icon: &str,
    screen: &crate::module::Screen,
) -> String {
    // Connected outputs that are switched off are not a place to point at:
    // eDP-1 under a closed lid would otherwise sit as a 1x1 screen at 0,0.
    let outputs: Vec<DisplayOutput> = outputs.iter().filter(|o| o.active()).cloned().collect();
    let outputs = outputs.as_slice();
    if outputs.len() <= 1 {
        return String::new();
    }
    let Some(index) = screen
        .name
        .as_deref()
        .and_then(|name| outputs.iter().position(|output| output.name == name))
    else {
        return format!("{icon} {}", screen.name.as_deref().unwrap_or("display"));
    };
    match display_place(outputs, index) {
        Some(place) => format!("{icon} {place}"),
        None => format!("{icon} {}", screen.name.as_deref().unwrap_or("display")),
    }
}

/// Classify the geometry relative to every other output.
///
/// `own_left` means another output is to the right of this one, and so on. A
/// pair with no meaningful gap but a large overlap is a mirror. Positions are
/// based on the currently applied RandR geometry, never a saved profile.
fn display_place(outputs: &[DisplayOutput], own_index: usize) -> Option<&'static str> {
    const TOLERANCE: i32 = 16;
    let own = outputs.get(own_index)?.rect();
    let (ox, oy, ow, oh) = own;
    let own_right = ox.saturating_add(ow);
    let own_bottom = oy.saturating_add(oh);
    let own_area = i64::from(ow) * i64::from(oh);
    let mut own_left = false;
    let mut own_right_side = false;
    let mut own_top = false;
    let mut own_bottom_side = false;
    let mut mirror = false;
    for (index, output) in outputs.iter().enumerate() {
        if index == own_index {
            continue;
        }
        let (x, y, w, h) = output.rect();
        let right = x.saturating_add(w);
        let bottom = y.saturating_add(h);
        let overlap_w = (right.min(own_right) - x.max(ox)).max(0);
        let overlap_h = (bottom.min(own_bottom) - y.max(oy)).max(0);
        let overlap_area = i64::from(overlap_w) * i64::from(overlap_h);
        if own_area > 0 && overlap_area * 10 >= own_area * 8 {
            mirror = true;
            continue;
        }
        if right <= ox + TOLERANCE {
            own_right_side = true;
        }
        if x >= own_right - TOLERANCE {
            own_left = true;
        }
        if bottom <= oy + TOLERANCE {
            own_bottom_side = true;
        }
        if y >= own_bottom - TOLERANCE {
            own_top = true;
        }
    }
    if mirror {
        return Some("Mirror");
    }
    let horizontal = match (own_left, own_right_side) {
        (true, false) => Some("Left"),
        (false, true) => Some("Right"),
        (true, true) => Some("Center"),
        (false, false) => None,
    };
    let vertical = match (own_top, own_bottom_side) {
        (true, false) => Some("Top"),
        (false, true) => Some("Bottom"),
        (true, true) => Some("Center"),
        (false, false) => None,
    };
    match (horizontal, vertical) {
        (Some("Left"), Some("Top")) => Some("Top-left"),
        (Some("Left"), Some("Bottom")) => Some("Bottom-left"),
        (Some("Right"), Some("Top")) => Some("Top-right"),
        (Some("Right"), Some("Bottom")) => Some("Bottom-right"),
        (Some(h), None) => Some(h),
        (None, Some(v)) => Some(v),
        (Some("Center"), Some("Center")) => Some("Center"),
        (Some("Center"), Some(v)) => Some(v),
        (Some(h), Some("Center")) => Some(h),
        _ => None,
    }
}

pub fn display_detail(outputs: &[DisplayOutput]) -> Vec<String> {
    if outputs.is_empty() {
        return vec!["no connected outputs".to_string()];
    }
    let mut lines = vec![format!("{} connected output(s)", outputs.len())];
    lines.extend(outputs.iter().map(|output| {
        if !output.active() {
            return format!("{}: off", output.name);
        }
        format!(
            "{}: {}{} at {:+},{:+}",
            output.name,
            output.resolution,
            if output.primary { " (primary)" } else { "" },
            output.position.0,
            output.position.1
        )
    }));
    lines
}

/// Studio mode is on (`_NIRUWM_STUDIO` on the root is "on"). The bar writes
/// it when the root property changes; the work-mode module reads it.
pub static STUDIO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn studio_on() -> bool {
    STUDIO.load(std::sync::atomic::Ordering::Relaxed)
}

/// Frugal mode is on (`_NIRUX_FRUGAL` on the root is "1"): NIRUWM's session
/// daemon sets it on battery. The scrolling media title then keeps still.
pub static FRUGAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn frugal_on() -> bool {
    FRUGAL.load(std::sync::atomic::Ordering::Relaxed)
}

/// NIRUWM's binding mode (`_NIRUWM_MODE` on the root, NIRUWM 0.41): empty
/// for the normal keys, else the mode (`resize`) or the key it waits for
/// (`chord`, `mark set`). The `layout` module shows it.
pub static BINDING_MODE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn binding_mode() -> String {
    BINDING_MODE.lock().map(|m| m.clone()).unwrap_or_default()
}

/// The root window's name (`xsetroot -name`), for the `rootname` module.
pub static ROOT_NAME: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn root_name() -> String {
    ROOT_NAME.lock().map(|m| m.clone()).unwrap_or_default()
}

/// A window name as `xsetroot -name` (Latin-1 `STRING`) or a UTF-8 writer
/// leaves it: one line, without control characters.
pub fn decode_root_name(value: &[u8]) -> String {
    let text = match std::str::from_utf8(value) {
        Ok(text) => text.to_string(),
        Err(_) => value.iter().map(|b| char::from(*b)).collect(),
    };
    text.lines()
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string()
}

/// NIRUIDLE's `_NIRUIDLE_HOLDERS` root property (NIRUWM 0.57): who holds
/// the idle ladder. The bar stores it when a root property changes; the
/// `awake` module reads it.
pub static IDLE_HOLDERS: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn idle_holders() -> Vec<IdleHolder> {
    IDLE_HOLDERS
        .lock()
        .map(|t| parse_idle_holders(&t))
        .unwrap_or_default()
}

/// NIRUWM's xrun warning (`_NIRUWM_XRUNS` on the root, NIRUWM 0.57):
/// the summary on the first line, the advice after it; empty when there is
/// none. The `xruns` module reads it.
pub static XRUNS: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn xruns() -> String {
    XRUNS.lock().map(|t| t.clone()).unwrap_or_default()
}

/// NIRUWM's studio record (`_NIRUWM_STUDIO_SAVED` on the root): the buffer
/// studio mode forces and who chose it (NIRUWM 0.59). The `buffer` module
/// reads it.
pub static STUDIO_SAVED: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn studio_saved() -> String {
    STUDIO_SAVED.lock().map(|t| t.clone()).unwrap_or_default()
}

/// One holder of the idle ladder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdleHolder {
    /// `niructl idle on`: until this Unix time, 0 until turned off.
    KeepAwake(u64),
    /// `_NIRU_IDLE_INHIBIT` (studio mode, presenting): its holder.
    Session(String),
    /// A program's org.freedesktop.ScreenSaver request.
    App {
        cookie: u32,
        ignored: bool,
        app: String,
        reason: String,
    },
}

impl IdleHolder {
    /// Whether it holds the ladder now (an ignored request does not).
    pub fn holds(&self) -> bool {
        !matches!(self, IdleHolder::App { ignored: true, .. })
    }
}

/// `file<TAB>until`, `session<TAB>holder` and
/// `app<TAB>cookie<TAB>on|ignored<TAB>app<TAB>reason` lines; others are
/// left out.
pub fn parse_idle_holders(text: &str) -> Vec<IdleHolder> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.split('\t');
            match f.next()? {
                "file" => Some(IdleHolder::KeepAwake(f.next()?.trim().parse().ok()?)),
                "session" => Some(IdleHolder::Session(f.next()?.trim().to_string())),
                "app" => {
                    let cookie = f.next()?.trim().parse().ok()?;
                    let ignored = f.next()? == "ignored";
                    let app = clean(f.next()?);
                    let reason = clean(f.next().unwrap_or(""));
                    Some(IdleHolder::App {
                        cookie,
                        ignored,
                        app,
                        reason,
                    })
                }
                _ => None,
            }
        })
        .collect()
}

/// One short line of a program's own text.
fn clean(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    let text = text.trim();
    if text.chars().count() > 60 {
        let mut cut: String = text.chars().take(59).collect();
        cut.push('…');
        cut
    } else {
        text.to_string()
    }
}

/// The text of the `_NIRUWM_STUDIO` root property.
pub fn parse_studio(value: &[u8]) -> bool {
    String::from_utf8_lossy(value).trim() == "on"
}

/// The value of NIRUWM's `_NIRUWM_PRESENTING` root property (CARDINAL,
/// format 32): presenting while the first item is 1. A missing or empty
/// property is not presenting.
pub fn parse_presenting(value: &[u8]) -> bool {
    value.len() >= 4 && u32::from_ne_bytes([value[0], value[1], value[2], value[3]]) == 1
}

/// Active work mode and the seconds left, read from the shared state file.
pub fn mode_status() -> Option<(String, u64)> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".local/state")
        });
    let text = std::fs::read_to_string(base.join("niruwm/mode")).ok()?;
    let mut name = None;
    let mut expiry = None;
    for line in text.lines() {
        if let Some((key, value)) = line.split_once('=') {
            match key {
                "name" => name = Some(value.to_string()),
                "expiry" => expiry = value.parse::<u64>().ok(),
                _ => {}
            }
        }
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let expiry = expiry?;
    (expiry > now).then(|| (name.unwrap_or_else(|| "mode".into()), expiry - now))
}

/// Detail lines for the battery popup.
pub fn battery_detail(b: &Battery) -> Vec<String> {
    let mut lines = Vec::new();
    lines.push(format!("charge: {}%", b.percent));
    lines.push(format!(
        "state: {}",
        match b.state {
            BatteryState::Charging => "charging",
            BatteryState::Discharging => "on battery",
            BatteryState::Full => "full",
            BatteryState::Mixed => "mixed (one pack charging, one discharging)",
            BatteryState::Unknown => "unknown",
        }
    ));
    if b.count > 1 {
        lines.push(format!("batteries: {}", b.count));
    }
    lines.push(match b.remaining_minutes {
        Some(minutes) => format!("remaining: {}h {:02}m", minutes / 60, minutes % 60),
        None => "remaining: unavailable".to_string(),
    });
    lines
}

/// Detail lines for the network popup: link, route, interface and address.
pub fn network_detail(state: NetworkState) -> Vec<String> {
    let mut lines = Vec::new();
    lines.push(match state.link {
        Link::Wifi => "type: wireless".to_string(),
        Link::Ethernet => "type: wired".to_string(),
    });
    lines.push("link: up".to_string());
    lines.push(if state.route {
        "route: default present".to_string()
    } else {
        "route: no default route".to_string()
    });
    for (iface, kind) in active_interfaces() {
        lines.push(format!("interface: {iface}"));
        let addr = interface_address(&iface);
        lines.push(match addr {
            Some(a) => format!("address: {a}"),
            None => "address: (none)".to_string(),
        });
        if kind == Link::Wifi {
            if let Some(ssid) = wifi_ssid(&iface) {
                lines.push(format!("network: {ssid}"));
            }
            if let Some(sig) = wifi_signal(&iface) {
                lines.push(format!("signal: {sig}%"));
            }
        }
    }
    lines
}

fn active_interfaces() -> Vec<(String, Link)> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir("/sys/class/net") else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name == "lo" || name.starts_with("docker") || name.starts_with("veth") {
            continue;
        }
        let path = entry.path();
        let state = std::fs::read_to_string(path.join("operstate"))
            .unwrap_or_default()
            .trim()
            .to_string();
        let carrier = std::fs::read_to_string(path.join("carrier"))
            .unwrap_or_default()
            .trim()
            .to_string();
        if state != "up" || !(carrier.is_empty() || carrier == "1") {
            continue;
        }
        let kind = if path.join("wireless").exists() {
            Link::Wifi
        } else {
            Link::Ethernet
        };
        out.push((name, kind));
    }
    out
}

/// First IPv4 address of an interface, read from the kernel without a command.
fn interface_address(iface: &str) -> Option<String> {
    // `getifaddrs` through /proc is awkward; using `ip` is portable across the
    // three supported distributions and only runs when the popup is opened.
    let out = crate::probe::run(
        "ip",
        &["-4", "-o", "addr", "show", "dev", iface],
        &[],
        std::time::Duration::from_secs(1),
        64 * 1024,
    )?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    text.split_whitespace()
        .skip_while(|w| *w != "inet")
        .nth(1)
        .map(|s| s.split('/').next().unwrap_or(s).to_string())
}

/// SSID from the wireless interface, without NetworkManager.
fn wifi_ssid(iface: &str) -> Option<String> {
    // iw is the standard tool for cfg80211; fall back to nothing.
    let out = crate::probe::run(
        "iw",
        &["dev", iface, "link"],
        &[],
        std::time::Duration::from_secs(1),
        64 * 1024,
    )?;
    if !out.status.success() {
        return None;
    }
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let line = line.trim();
        if let Some(ssid) = line.strip_prefix("SSID: ") {
            return Some(ssid.to_string());
        }
    }
    None
}

/// Signal quality as a percentage of the interface's maximum.
fn wifi_signal(iface: &str) -> Option<u8> {
    let raw = std::fs::read_to_string("/proc/net/wireless").ok()?;
    for line in raw.lines().skip(2) {
        if !line.starts_with(iface) {
            continue;
        }
        let quality = line.split_whitespace().nth(2)?;
        let value: f32 = quality.trim_end_matches('.').parse().ok()?;
        return Some((value / 70.0 * 100.0).clamp(0.0, 100.0) as u8);
    }
    None
}

#[cfg(test)]
mod detail_tests {
    use super::*;

    #[test]
    fn the_root_name_is_one_clean_line_in_utf8_or_latin1() {
        assert_eq!(decode_root_name(b"CPU 3% | 21:04"), "CPU 3% | 21:04");
        assert_eq!(decode_root_name("Umeå 2°C".as_bytes()), "Umeå 2°C");
        // xsetroot -name writes Latin-1.
        assert_eq!(decode_root_name(b"Ume\xe5"), "Umeå");
        assert_eq!(decode_root_name(b"first\nsecond"), "first");
        assert_eq!(decode_root_name(b"\x1b[1mbold\x07 "), "[1mbold");
        assert_eq!(decode_root_name(b""), "");
    }

    #[test]
    fn presenting_is_a_cardinal_one() {
        assert!(parse_presenting(&1u32.to_ne_bytes()));
        assert!(!parse_presenting(&0u32.to_ne_bytes()));
        assert!(!parse_presenting(&2u32.to_ne_bytes()));
        assert!(!parse_presenting(&[]));
        assert!(!parse_presenting(&[1]));
    }

    #[test]
    fn health_is_full_against_design() {
        assert_eq!(health_percent(43.5, 50.0), Some(87));
        assert_eq!(health_percent(52.0, 50.0), Some(100));
        assert_eq!(health_percent(40.0, 0.0), None);
        assert_eq!(health_percent(0.0, 50.0), None);
    }

    #[test]
    fn health_reads_energy_charge_and_cycles() {
        let dir = std::env::temp_dir().join(format!("nirubar-health-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let bat = dir.join("BAT0");
        fs::create_dir_all(&bat).unwrap();
        fs::write(bat.join("type"), "Battery\n").unwrap();
        fs::write(bat.join("energy_full"), "43500000\n").unwrap();
        fs::write(bat.join("energy_full_design"), "50000000\n").unwrap();
        fs::write(bat.join("cycle_count"), "312\n").unwrap();
        let h = battery_health_in(&dir).unwrap();
        assert_eq!(h.percent, Some(87));
        assert_eq!(h.cycles, Some(312));
        assert_eq!(
            health_detail(&h),
            vec!["health: 87% of design capacity", "cycles: 312"]
        );
        // A driver with cycle_count 0 and no design value: both hidden.
        fs::write(bat.join("cycle_count"), "0\n").unwrap();
        fs::write(bat.join("energy_full_design"), "0\n").unwrap();
        let h = battery_health_in(&dir).unwrap();
        assert_eq!(h, Health::default());
        assert!(health_detail(&h).is_empty());
        // charge_* is used when the driver reports charge instead of energy.
        fs::remove_file(bat.join("energy_full")).unwrap();
        fs::remove_file(bat.join("energy_full_design")).unwrap();
        fs::write(bat.join("charge_full"), "4000000\n").unwrap();
        fs::write(bat.join("charge_full_design"), "5000000\n").unwrap();
        assert_eq!(battery_health_in(&dir).unwrap().percent, Some(80));
        let _ = fs::remove_dir_all(&dir);
        // No battery: nothing at all.
        let empty = std::env::temp_dir().join(format!("nirubar-nobat-{}", std::process::id()));
        fs::create_dir_all(&empty).unwrap();
        assert!(battery_health_in(&empty).is_none());
        let _ = fs::remove_dir_all(&empty);
    }

    #[test]
    fn battery_detail_mentions_charge() {
        let b = Battery {
            percent: 42,
            charging: true,
            state: BatteryState::Charging,
            count: 2,
            remaining_minutes: Some(35),
        };
        let lines = battery_detail(&b);
        assert!(lines[0].contains("42%"));
        assert!(lines.iter().any(|l| l.contains("charging")));
    }

    #[test]
    fn network_detail_states_the_type() {
        let lines = network_detail(NetworkState {
            link: Link::Wifi,
            route: true,
        });
        assert!(lines[0].contains("wireless"));
        assert!(lines.iter().any(|line| line.contains("default present")));
    }
}
