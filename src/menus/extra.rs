//! The smaller menus: microphone levels, recording, dictation, the clock's
//! note and timer, weather places, the NIRUX update and removable drives.
//! Each is a function of what the module knows, so the tests can ask
//! which rows show for which state.

use super::{label, level, own, pick, run, stay, ui};
use crate::module::Action;
use crate::nf;

/// Microphone: level presets (the current one marked) and the test.
pub fn mic_levels(percent: u32, muted: bool) -> Vec<Action> {
    [25u32, 50, 75, 100]
        .iter()
        .map(|value| {
            let n = value.to_string();
            stay(
                level(!muted && percent == *value, &format!("{value}%")),
                "mic-level",
                "niructl",
                &["audio", "mic-level", "set", &n],
            )
        })
        .collect()
}

pub fn mic_test() -> Option<Action> {
    own(
        label(nf::TEST, "Test the microphone (3 s, then played back)"),
        "mic-test",
        &["--menu", "mic-test"],
        false,
    )
}

/// NIRUCLIP: stop, pause or resume, recover, and the finished recording.
pub fn recording(
    running: bool,
    paused: bool,
    recover: bool,
    last: Option<&str>,
    file_manager: Option<&str>,
) -> Vec<Action> {
    let mut rows = Vec::new();
    if running || paused {
        rows.push(run(
            label(nf::RECORD_STOP, "Stop and save"),
            "clip-stop",
            "niruclip",
            &["--stop"],
        ));
    }
    if running {
        rows.push(stay(
            label(nf::PAUSE, "Pause"),
            "clip-pause",
            "niruclip",
            &["--pause"],
        ));
    }
    if paused {
        rows.push(stay(
            label(nf::RECORD, "Resume"),
            "clip-pause",
            "niruclip",
            &["--resume"],
        ));
    }
    if recover {
        rows.push(run(
            label(nf::RESTORE, "Recover the interrupted recording"),
            "clip-recover",
            "niruclip",
            &["--recover"],
        ));
    }
    if let Some(file) = last {
        rows.push(ui(
            label(nf::FILE_VIDEO, "Open the last recording"),
            "clip-open",
            "xdg-open",
            &[file],
        ));
        if let (Some(fm), Some(dir)) = (
            file_manager,
            std::path::Path::new(file).parent().and_then(|d| d.to_str()),
        ) {
            rows.push(ui(
                label(nf::FOLDER_VIDEOS, "Show it in the folder"),
                "clip-folder",
                fm,
                &[dir],
            ));
        }
    }
    rows
}

/// NIRUVAULT: the conflicts (each opens the window on it), sync now,
/// pause or resume, and the window. Without the program, nothing.
pub fn vault(
    view: crate::vault::View,
    conflicts: &[(String, String)],
    installed: bool,
) -> Vec<Action> {
    use crate::vault::View;
    if !installed || view == View::Hidden {
        return Vec::new();
    }
    let mut rows = Vec::new();
    for (id, name) in conflicts.iter().take(3) {
        rows.push(ui(
            label(
                nf::SYNC_CONFLICT,
                &format!("Choose a version of {name}\u{2026}"),
            ),
            "vault-resolve",
            "niruvault",
            &["window", "--project", id],
        ));
    }
    if view == View::AgentDown {
        rows.push(ui(
            label(nf::REFRESH, "Start NIRUVAULT again"),
            "vault-agent",
            "niruvault",
            &["agent", "--replace"],
        ));
    } else {
        if view != View::Paused {
            rows.push(run(
                label(nf::SYNC, "Sync now"),
                "vault-sync",
                "niruvault",
                &["sync", "--background"],
            ));
        }
        rows.push(if view == View::Paused {
            stay(
                label(nf::PLAY, "Resume"),
                "vault-pause",
                "niruvault",
                &["resume"],
            )
        } else {
            stay(
                label(nf::PAUSE, "Pause"),
                "vault-pause",
                "niruvault",
                &["pause"],
            )
        });
    }
    rows.push(ui(
        label(nf::CLOUD, "Open NIRUVAULT"),
        "vault-open",
        "niruvault",
        &[],
    ));
    rows
}

/// NIRUDICTATE: stop or cancel while listening, start when idle, the last
/// text and the history.
pub fn dictation(view: crate::dictation::View, has_history: bool, installed: bool) -> Vec<Action> {
    use crate::dictation::View;
    if !installed {
        return Vec::new();
    }
    let mut rows = Vec::new();
    match view {
        View::Recording => {
            rows.push(run(
                label(nf::STOP, "Stop and insert the text"),
                "dictation-stop",
                "nirudictate",
                &["stop"],
            ));
            rows.push(run(
                label(nf::CLOSE, "Cancel"),
                "dictation-cancel",
                "nirudictate",
                &["cancel"],
            ));
        }
        View::Transcribing => rows.push(run(
            label(nf::CLOSE, "Cancel"),
            "dictation-cancel",
            "nirudictate",
            &["cancel"],
        )),
        View::Hidden => rows.push(run(
            label(nf::DICTATION, "Start dictating"),
            "dictation-start",
            "nirudictate",
            &["start"],
        )),
    }
    if has_history {
        if let Some(row) = own(
            label(nf::COPY, "Copy the last text"),
            "copy",
            &["--menu", "copy-dictation"],
            false,
        ) {
            rows.push(row);
        }
        rows.push(ui(
            label(nf::HISTORY, "History…"),
            "dictation-history",
            "nirudictate",
            &["settings", "history"],
        ));
    }
    rows
}

/// NIRUDICTATE's history file (`~/.local/state/nirudictate/history.jsonl`).
pub fn dictation_history() -> std::path::PathBuf {
    crate::module::state_dir("nirudictate/history.jsonl")
}

/// The newest text in the history.
pub fn last_dictation(text: &str) -> Option<String> {
    text.lines().rev().find_map(|line| {
        let value: serde_json::Value = serde_json::from_str(line).ok()?;
        let text = value.get("text")?.as_str()?.trim();
        (!text.is_empty()).then(|| text.to_string())
    })
}

/// The clock: a quick note, and the timer (presets, or Stop while it runs).
pub fn clock(timer: &crate::timer::Run, note: bool) -> Vec<Action> {
    use crate::timer::Run;
    let mut rows = Vec::new();
    if note {
        rows.push(ui(
            label(nf::NOTE, "Add a note or reminder…"),
            "quick-note",
            "nirulauncher",
            &["--note"],
        ));
    }
    match timer {
        Run::Idle => {
            for m in [5u32, 10, 25] {
                let n = m.to_string();
                if let Some(row) = own(
                    label(nf::TIMER, &format!("Timer {m} min")),
                    "timer-action",
                    &["--timer", "start", &n],
                    false,
                ) {
                    rows.push(row);
                }
            }
        }
        Run::Running { .. } | Run::Paused { .. } => {
            if let Some(row) = own(
                label(nf::STOP, "Stop the timer"),
                "timer-action",
                &["--timer", "reset"],
                false,
            ) {
                rows.push(row);
            }
        }
    }
    rows
}

/// One place from `[weather] places` in `~/.config/nirubar/config.toml`.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

/// `places = [{ name = "Home", latitude = 59.3, longitude = 18.1 }, ...]`.
pub fn parse_places(text: &str) -> Vec<Place> {
    let Ok(value) = text.parse::<toml::Value>() else {
        return Vec::new();
    };
    value
        .get("weather")
        .and_then(|w| w.get("places"))
        .and_then(|p| p.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|p| {
                    let number = |key: &str| {
                        p.get(key)
                            .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
                    };
                    Some(Place {
                        name: p.get("name")?.as_str()?.trim().to_string(),
                        latitude: number("latitude").filter(|v| v.abs() <= 90.0)?,
                        longitude: number("longitude").filter(|v| v.abs() <= 180.0)?,
                    })
                    .filter(|p| !p.name.is_empty())
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The place chosen in the weather menu (kept across restarts).
pub fn place_path() -> std::path::PathBuf {
    crate::module::state_dir("nirubar/weather-place")
}

/// Weather: one row per configured place, the one shown marked.
pub fn weather(places: &[Place], shown: &str) -> Vec<Action> {
    if places.len() < 2 {
        return Vec::new();
    }
    places
        .iter()
        .take(8)
        .filter_map(|p| {
            own(
                pick(nf::GLOBE, p.name == shown, &p.name),
                "weather-place",
                &["--menu", "weather-place", &p.name],
                true,
            )
        })
        .collect()
}

/// A new NIRUX release: update now (in a terminal: sudo may ask), update
/// and shut down, or let tonight's nightly update do it.
pub fn nirux_update(
    terminal: Option<(String, Vec<String>)>,
    shutdown: bool,
    nightly: Option<bool>,
    nightly_command: Option<(String, Vec<String>)>,
) -> Vec<Action> {
    let mut rows = Vec::new();
    let row = |text: String, key: &str, command: Option<(String, Vec<String>)>| {
        Action::from_control(
            text,
            Some(crate::module::Control {
                key: key.into(),
                command,
                long_lived: true,
            }),
        )
    };
    if terminal.is_some() {
        rows.push(row(
            label(nf::NIRUX_UPDATE, "Update now"),
            "nirux-update",
            terminal,
        ));
    }
    if nightly == Some(false) && nightly_command.is_some() {
        rows.push(row(
            label(nf::SCHEDULE, "Update every night (turn on nightly updates)"),
            "nirux-nightly",
            nightly_command,
        ));
    }
    if shutdown {
        rows.push(ui(
            label(nf::SHUTDOWN, "Update and shut down"),
            "nirux-update-shutdown",
            "niructl",
            &["update-shutdown"],
        ));
    }
    rows
}

/// "What's new…": `nirux whats-new` in a terminal.
pub fn whats_new_row(terminal: &[String]) -> Option<Action> {
    let command = crate::disk::terminal_command(terminal, "nirux whats-new")?;
    Some(Action::from_control(
        label(nf::MANUAL, "What's new…"),
        Some(crate::module::Control {
            key: "nirux-whats-new".into(),
            command: Some(command),
            long_lived: true,
        }),
    ))
}

/// `enabled=yes|no` from `/etc/nirux/autoupdate.conf` (yes when unset).
pub fn parse_nightly(text: &str) -> bool {
    text.lines()
        .rev()
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| key.trim() == "enabled")
        .map(|(_, value)| {
            let value = value.split('#').next().unwrap_or("");
            !matches!(
                value.trim().trim_matches(|c| c == '"' || c == '\'').trim(),
                "no" | "false" | "0" | "off"
            )
        })
        .next()
        .unwrap_or(true)
}

/// Removable drives: open and eject, each drive on its own.
pub fn drives(volumes: &[crate::drives::Volume]) -> Vec<Action> {
    let mut rows = Vec::new();
    for v in volumes.iter().take(6) {
        let name: String = v.label.chars().take(24).collect();
        if let Some(mut row) = own(
            label(nf::FOLDER_OPEN, &format!("Open {name}")),
            "drives-open",
            &["--drives", "open", &v.device],
            false,
        ) {
            if let Some(c) = row.control.as_mut() {
                c.long_lived = true;
            }
            rows.push(row);
        }
        if let Some(mut row) = own(
            label(nf::EJECT, &format!("Eject {name}")),
            "drives-eject",
            &["--drives", "eject", &v.device],
            false,
        ) {
            if let Some(c) = row.control.as_mut() {
                c.long_lived = true;
            }
            rows.push(row);
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::super::testing::{command_of, labels};
    use super::*;

    fn self_path() {
        std::env::set_var("NIRUBAR_SELF", "/usr/bin/nirubar");
    }

    #[test]
    fn microphone_levels_mark_the_current_one() {
        let rows = mic_levels(50, false);
        assert_eq!(labels(&rows), ["○ 25%", "● 50%", "○ 75%", "○ 100%"]);
        assert_eq!(
            command_of(&rows, "75%").unwrap(),
            "niructl audio mic-level set 75"
        );
        assert!(!labels(&mic_levels(50, true))
            .iter()
            .any(|l| l.starts_with('●')));
        self_path();
        assert_eq!(
            command_of(&[mic_test().unwrap()], "Test").unwrap(),
            "nirubar --menu mic-test"
        );
    }

    #[test]
    fn vault_rows_follow_the_state() {
        use crate::vault::View;
        assert!(vault(View::Ok, &[], false).is_empty());
        assert!(vault(View::Hidden, &[], true).is_empty());
        let ok = vault(View::Ok, &[], true);
        assert_eq!(labels(&ok), ["Sync now", "Pause", "Open NIRUVAULT"]);
        assert_eq!(
            command_of(&ok, "Sync now").unwrap(),
            "niruvault sync --background"
        );
        assert_eq!(command_of(&ok, "Open").unwrap(), "niruvault");
        let paused = vault(View::Paused, &[], true);
        assert_eq!(labels(&paused), ["Resume", "Open NIRUVAULT"]);
        assert!(paused[0].stay);
        let conflicts = vec![("reaper/Song".to_string(), "Song".to_string())];
        let att = vault(View::Attention, &conflicts, true);
        assert_eq!(labels(&att)[0], "Choose a version of Song\u{2026}");
        assert_eq!(
            command_of(&att, "Choose").unwrap(),
            "niruvault window --project reaper/Song"
        );
        let down = vault(View::AgentDown, &[], true);
        assert_eq!(labels(&down), ["Start NIRUVAULT again", "Open NIRUVAULT"]);
    }

    #[test]
    fn recording_rows_follow_the_state() {
        let running = recording(true, false, false, None, Some("nirufm"));
        assert_eq!(labels(&running), ["Stop and save", "Pause"]);
        assert_eq!(command_of(&running, "Pause").unwrap(), "niruclip --pause");
        let paused = recording(false, true, false, None, None);
        assert_eq!(labels(&paused), ["Stop and save", "Resume"]);
        assert_eq!(command_of(&paused, "Resume").unwrap(), "niruclip --resume");
        let done = recording(false, false, false, Some("/v/clip.mp4"), Some("nirufm"));
        assert_eq!(
            labels(&done),
            ["Open the last recording", "Show it in the folder"]
        );
        assert_eq!(command_of(&done, "folder").unwrap(), "nirufm /v");
        let lost = recording(false, false, true, None, None);
        assert_eq!(command_of(&lost, "Recover").unwrap(), "niruclip --recover");
        assert!(recording(false, false, false, None, None).is_empty());
    }

    #[test]
    fn dictation_rows_and_history() {
        use crate::dictation::View;
        self_path();
        let rec = dictation(View::Recording, true, true);
        assert_eq!(
            labels(&rec),
            [
                "Stop and insert the text",
                "Cancel",
                "Copy the last text",
                "History…"
            ]
        );
        assert_eq!(
            command_of(&rec, "History").unwrap(),
            "nirudictate settings history"
        );
        assert_eq!(
            labels(&dictation(View::Hidden, false, true)),
            ["Start dictating"]
        );
        assert!(dictation(View::Hidden, true, false).is_empty());
        let history = "{\"time\":1,\"text\":\"first\"}\n{\"time\":2,\"text\":\"second one\"}\n{\"time\":3,\"text\":\"  \"}\n";
        assert_eq!(last_dictation(history).as_deref(), Some("second one"));
        assert_eq!(last_dictation("garbage"), None);
    }

    #[test]
    fn clock_offers_note_and_timer() {
        self_path();
        let idle = clock(&crate::timer::Run::Idle, true);
        assert_eq!(
            labels(&idle),
            [
                "Add a note or reminder…",
                "Timer 5 min",
                "Timer 10 min",
                "Timer 25 min"
            ]
        );
        assert_eq!(
            command_of(&idle, "10 min").unwrap(),
            "nirubar --timer start 10"
        );
        let running = clock(&crate::timer::Run::Running { end: 0 }, false);
        assert_eq!(labels(&running), ["Stop the timer"]);
        assert_eq!(
            command_of(&running, "Stop").unwrap(),
            "nirubar --timer reset"
        );
    }

    #[test]
    fn weather_places_parse_and_mark_the_shown_one() {
        self_path();
        let text = "[weather]\nlocation = \"Home\"\nplaces = [\n { name = \"Home\", latitude = 59.3, longitude = 18 },\n { name = \"Cabin\", latitude = 61.0, longitude = 14.5 },\n { name = \"Bad\", latitude = 200.0, longitude = 1.0 },\n { latitude = 1.0, longitude = 1.0 },\n]\n";
        let places = parse_places(text);
        assert_eq!(places.len(), 2);
        assert_eq!(places[0].longitude, 18.0);
        let rows = weather(&places, "Cabin");
        assert_eq!(labels(&rows), ["○ Home", "● Cabin"]);
        assert_eq!(
            command_of(&rows, "Home").unwrap(),
            "nirubar --menu weather-place Home"
        );
        assert!(weather(&places[..1], "Home").is_empty());
        assert!(parse_places("not toml [").is_empty());
    }

    #[test]
    fn nirux_update_rows() {
        let term = Some((
            "kitty".to_string(),
            vec!["nirux".to_string(), "update".to_string()],
        ));
        let night = Some((
            "kitty".to_string(),
            vec![
                "nirux".to_string(),
                "autoupdate".to_string(),
                "enable".to_string(),
            ],
        ));
        let all = nirux_update(term.clone(), true, Some(false), night.clone());
        assert_eq!(
            labels(&all),
            [
                "Update now",
                "Update every night (turn on nightly updates)",
                "Update and shut down"
            ]
        );
        assert_eq!(
            command_of(&all, "shut down").unwrap(),
            "niructl update-shutdown"
        );
        let on = nirux_update(term, false, Some(true), night);
        assert_eq!(labels(&on), ["Update now"]);
        assert!(nirux_update(None, false, None, None).is_empty());
        assert!(parse_nightly("enabled=yes\nuser=niru\n"));
        assert!(!parse_nightly("enabled = no  # off for now\n"));
        assert!(!parse_nightly("enabled=\"no\"\n"));
        assert!(parse_nightly(""));
    }

    #[test]
    fn drives_open_and_eject_each() {
        self_path();
        let v = crate::drives::Volume {
            block: "/b/sdb1".into(),
            drive: "/d/stick".into(),
            device: "/dev/sdb1".into(),
            label: "KINGSTON".into(),
            size: 1,
            mount: Some("/media/u/KINGSTON".into()),
            can_power_off: true,
            ejectable: true,
        };
        let rows = drives(&[v]);
        assert_eq!(labels(&rows), ["Open KINGSTON", "Eject KINGSTON"]);
        assert_eq!(
            command_of(&rows, "Eject").unwrap(),
            "nirubar --drives eject /dev/sdb1"
        );
        assert!(drives(&[]).is_empty());
    }
}
