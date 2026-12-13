//! The Wi-Fi menu: nearby networks through NetworkManager's `nmcli`.
//!
//! The list is read only while the panel is open, from NetworkManager's
//! last scan (`--rescan no`, no radio work); a new scan is asked for at most
//! every 30 seconds, in the background, and shows the next time the panel
//! opens. Without `nmcli` (wpa_supplicant, iwd) the menu keeps the
//! launcher's Wi-Fi view only.

use super::{label, pick, run, stay, ui, OnDemand};
use crate::module::Action;
use crate::nf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// One network as `nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY dev wifi list`
/// gives it, merged per name (the strongest access point).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub ssid: String,
    pub signal: u8,
    pub secured: bool,
    pub current: bool,
    /// A saved NetworkManager connection has this name.
    pub known: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scan {
    pub radio: bool,
    pub networks: Vec<Network>,
}

/// Split one terse `nmcli -t` line on unescaped colons.
pub fn fields(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    out.last_mut().unwrap().push(next);
                }
            }
            ':' => out.push(String::new()),
            c => out.last_mut().unwrap().push(c),
        }
    }
    out
}

/// Networks from `nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY dev wifi list`,
/// strongest first, hidden networks left out; `saved` are the names of the
/// saved Wi-Fi connections.
pub fn parse_list(text: &str, saved: &[String]) -> Vec<Network> {
    let mut networks: Vec<Network> = Vec::new();
    for line in text.lines() {
        let f = fields(line);
        if f.len() < 4 {
            continue;
        }
        let ssid = f[1].trim().to_string();
        if ssid.is_empty() {
            continue;
        }
        let signal = f[2].trim().parse::<u8>().unwrap_or(0).min(100);
        let security = f[3].trim();
        let secured = !(security.is_empty() || security == "--");
        let current = f[0].trim() == "*";
        match networks.iter_mut().find(|n| n.ssid == ssid) {
            Some(n) => {
                n.signal = n.signal.max(signal);
                n.current |= current;
                n.secured |= secured;
            }
            None => networks.push(Network {
                known: saved.contains(&ssid),
                ssid,
                signal,
                secured,
                current,
            }),
        }
    }
    networks.sort_by(|a, b| b.current.cmp(&a.current).then(b.signal.cmp(&a.signal)));
    networks
}

/// Names of saved Wi-Fi connections from `nmcli -t -f NAME,TYPE con show`.
pub fn parse_saved(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let f = fields(line);
            (f.len() >= 2 && matches!(f[1].as_str(), "802-11-wireless" | "wifi"))
                .then(|| f[0].clone())
        })
        .collect()
}

/// The signal icon: wifi-0 to wifi-4.
pub fn signal_icon(signal: u8) -> char {
    match signal {
        0..=19 => nf::WIFI_0,
        20..=39 => nf::WIFI_1,
        40..=59 => nf::WIFI_2,
        60..=79 => nf::WIFI_3,
        _ => nf::WIFI_4,
    }
}

/// When the last background rescan was asked for (shared by every bar
/// module in this process).
static RESCANNED: Mutex<Option<Instant>> = Mutex::new(None);
const RESCAN_EVERY: Duration = Duration::from_secs(30);

fn read() -> Option<Scan> {
    if !super::present("nmcli") {
        return None;
    }
    let radio = super::output("nmcli", &["radio", "wifi"], 3, 256)?
        .trim()
        .eq("enabled");
    let mut scan = Scan {
        radio,
        networks: Vec::new(),
    };
    if radio {
        let saved = super::output(
            "nmcli",
            &["-t", "-f", "NAME,TYPE", "con", "show"],
            3,
            64 * 1024,
        )
        .map(|t| parse_saved(&t))
        .unwrap_or_default();
        let list = super::output(
            "nmcli",
            &[
                "-t",
                "-f",
                "IN-USE,SSID,SIGNAL,SECURITY",
                "dev",
                "wifi",
                "list",
                "--rescan",
                "no",
            ],
            4,
            256 * 1024,
        )
        .unwrap_or_default();
        scan.networks = parse_list(&list, &saved);
        let due = {
            let mut last = RESCANNED.lock().unwrap_or_else(|e| e.into_inner());
            let due = last.is_none_or(|t| t.elapsed() >= RESCAN_EVERY);
            if due {
                *last = Some(Instant::now());
            }
            due
        };
        if due {
            // The scan's answer shows the next time the panel opens.
            let _ = super::output("nmcli", &["dev", "wifi", "rescan"], 8, 1024);
        }
    }
    Some(scan)
}

pub fn scanner() -> OnDemand<Scan> {
    // Fresh for five seconds: opening the panel twice reads once.
    OnDemand::new(Duration::from_secs(5), Duration::from_millis(500), read)
}

/// The rows: Wi-Fi on/off, then the networks nearby (current first).
pub fn rows(scan: Option<&Scan>) -> Vec<Action> {
    let Some(scan) = scan else {
        return Vec::new();
    };
    let mut rows = vec![stay(
        label(
            if scan.radio { nf::WIFI_OFF } else { nf::WIFI_4 },
            if scan.radio {
                "Turn Wi-Fi off"
            } else {
                "Turn Wi-Fi on"
            },
        ),
        "wifi-radio",
        "nmcli",
        &["radio", "wifi", if scan.radio { "off" } else { "on" }],
    )];
    let mut nets = Vec::new();
    for n in scan.networks.iter().take(8) {
        let name: String = n.ssid.chars().take(30).collect();
        let lock = match (n.secured, nf::usable(nf::LOCK)) {
            (true, Some(icon)) => format!("  {icon}"),
            (true, None) => "  (secured)".to_string(),
            _ => String::new(),
        };
        let text = pick(signal_icon(n.signal), n.current, &format!("{name}{lock}"));
        nets.push(if n.current {
            stay(text, "wifi-down", "nmcli", &["con", "down", "id", &n.ssid])
        } else if n.known {
            stay(text, "wifi-connect", "nmcli", &["con", "up", "id", &n.ssid])
        } else if !n.secured {
            stay(
                text,
                "wifi-connect",
                "nmcli",
                &["dev", "wifi", "connect", &n.ssid],
            )
        } else {
            // A new secured network needs its password: the launcher's
            // Wi-Fi view asks for it (never on a command line).
            ui(text, "wifi-selector", "nirulauncher", &["--wifi"])
        });
    }
    super::section(&mut rows, "Networks nearby", nets);
    if scan.radio && scan.networks.is_empty() {
        rows.push(run(
            label(nf::REFRESH, "Scan for networks"),
            "wifi-scan",
            "nmcli",
            &["dev", "wifi", "rescan"],
        ));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::super::testing::{command_of, labels};
    use super::*;

    const LIST: &str = "*:Home\\:Net:78:WPA2\n:Cafe:55:\n: :20:WPA2\n:Home\\:Net:40:WPA2\n:Office:91:WPA2 802.1X\n::30:WPA2\n";

    #[test]
    fn terse_fields_unescape_colons() {
        assert_eq!(
            fields("*:Home\\:Net:78:WPA2"),
            ["*", "Home:Net", "78", "WPA2"]
        );
        assert_eq!(fields("a\\\\b:c"), ["a\\b", "c"]);
    }

    #[test]
    fn networks_merge_per_name_current_first() {
        let saved = parse_saved("Home:Net:802-11-wireless\nWired:802-3-ethernet\n");
        assert!(saved.is_empty(), "the escaped name splits here: {saved:?}");
        let saved = parse_saved("Home\\:Net:802-11-wireless\nOffice:802-11-wireless\nWired connection 1:802-3-ethernet\n");
        assert_eq!(saved, ["Home:Net", "Office"]);
        let n = parse_list(LIST, &saved);
        let names: Vec<&str> = n.iter().map(|n| n.ssid.as_str()).collect();
        assert_eq!(names, ["Home:Net", "Office", "Cafe"]);
        assert!(n[0].current && n[0].known && n[0].secured && n[0].signal == 78);
        assert!(!n[2].secured && !n[2].known);
        assert!(n[1].secured && n[1].known);
    }

    #[test]
    fn signal_icons_step_by_twenty() {
        assert_eq!(signal_icon(5), nf::WIFI_0);
        assert_eq!(signal_icon(45), nf::WIFI_2);
        assert_eq!(signal_icon(100), nf::WIFI_4);
    }

    #[test]
    fn rows_connect_the_right_way() {
        let saved = vec!["Home:Net".to_string(), "Office".to_string()];
        let mut networks = parse_list(LIST, &saved);
        networks.push(Network {
            ssid: "Neighbour".into(),
            signal: 30,
            secured: true,
            current: false,
            known: false,
        });
        let scan = Scan {
            radio: true,
            networks,
        };
        let rows = rows(Some(&scan));
        let l = labels(&rows);
        assert_eq!(l[0], "Turn Wi-Fi off");
        assert_eq!(l[1], "● Home:Net  (secured)");
        assert_eq!(l[3], "○ Cafe");
        assert_eq!(
            command_of(&rows, "Home:Net").unwrap(),
            "nmcli con down id Home:Net"
        );
        assert_eq!(
            command_of(&rows, "Office").unwrap(),
            "nmcli con up id Office"
        );
        assert_eq!(
            command_of(&rows, "Cafe").unwrap(),
            "nmcli dev wifi connect Cafe"
        );
        assert_eq!(
            command_of(&rows, "Neighbour").unwrap(),
            "nirulauncher --wifi"
        );
        assert_eq!(
            command_of(&rows, "Turn Wi-Fi").unwrap(),
            "nmcli radio wifi off"
        );
    }

    #[test]
    fn radio_off_offers_only_on_and_no_nmcli_offers_nothing() {
        let rows = rows(Some(&Scan {
            radio: false,
            networks: vec![],
        }));
        assert_eq!(labels(&rows), ["Turn Wi-Fi on"]);
        assert!(super::rows(None).is_empty());
        let empty = super::rows(Some(&Scan {
            radio: true,
            networks: vec![],
        }));
        assert_eq!(labels(&empty), ["Turn Wi-Fi off", "Scan for networks"]);
    }
}
