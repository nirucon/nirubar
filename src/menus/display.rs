//! The display menu: the usual layouts in one click (laptop screen only,
//! external only, mirror, extend) and the saved NIRUDISPLAY profiles.
//!
//! Everything goes through `niructl display`, which NIRUDISPLAY uses too.
//! "Extend" is `niructl display auto`; a saved profile is `niructl display
//! apply NAME`. The other layouts are built here from `niructl display
//! status --json` and shown as a preview (`display preview-json`): a layout
//! that leaves a screen dark returns by itself unless "Keep" is chosen in
//! the notification; the laptop screen alone is kept at once.

use super::{label, own, pick, OnDemand};
use crate::module::Action;
use crate::nf;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub name: String,
    pub internal: bool,
    pub active: bool,
    /// Top-left corner when active.
    pub at: Option<(i64, i64)>,
    /// Modes as "WIDTHxHEIGHT", the preferred one first.
    pub modes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub loadable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    /// Connected outputs only.
    pub outputs: Vec<Output>,
    pub profiles: Vec<Profile>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Laptop,
    External,
    Mirror,
    Extend,
}

impl Layout {
    pub fn word(self) -> &'static str {
        match self {
            Layout::Laptop => "laptop",
            Layout::External => "external",
            Layout::Mirror => "mirror",
            Layout::Extend => "extend",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        Some(match word {
            "laptop" => Layout::Laptop,
            "external" => Layout::External,
            "mirror" => Layout::Mirror,
            "extend" => Layout::Extend,
            _ => return None,
        })
    }
}

/// `niructl display status --json`.
pub fn parse(text: &str) -> Option<State> {
    let value: Value = serde_json::from_str(text).ok()?;
    let outputs = value
        .get("outputs")?
        .as_array()?
        .iter()
        .filter(|o| o.get("connected").and_then(Value::as_bool) == Some(true))
        .map(|o| {
            let mut modes: Vec<(bool, String)> = o
                .get("modes")
                .and_then(Value::as_array)
                .map(|m| {
                    m.iter()
                        .filter_map(|m| {
                            Some((
                                m.get("preferred").and_then(Value::as_bool).unwrap_or(false),
                                m.get("mode")?.as_str()?.to_string(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            modes.sort_by_key(|(preferred, _)| !preferred);
            let geometry = o.get("geometry").filter(|g| !g.is_null());
            Output {
                name: o.get("name").and_then(Value::as_str).unwrap_or("").into(),
                internal: o.get("internal").and_then(Value::as_bool).unwrap_or(false),
                active: o.get("active").and_then(Value::as_bool).unwrap_or(false),
                at: geometry.map(|g| {
                    (
                        g.get("x").and_then(Value::as_i64).unwrap_or(0),
                        g.get("y").and_then(Value::as_i64).unwrap_or(0),
                    )
                }),
                modes: modes.into_iter().map(|(_, m)| m).collect(),
            }
        })
        .filter(|o| !o.name.is_empty())
        .collect();
    let profiles = value
        .get("profiles")
        .and_then(Value::as_array)
        .map(|p| {
            p.iter()
                .filter_map(|p| {
                    Some(Profile {
                        name: p.get("name")?.as_str()?.to_string(),
                        loadable: p.get("loadable").and_then(Value::as_bool).unwrap_or(true),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(State { outputs, profiles })
}

/// The layout the screens show now, when it is one of the usual ones.
pub fn current(state: &State) -> Option<Layout> {
    let active: Vec<&Output> = state.outputs.iter().filter(|o| o.active).collect();
    if state.outputs.len() < 2 || active.is_empty() {
        return None;
    }
    if active.len() == 1 {
        return Some(if active[0].internal {
            Layout::Laptop
        } else if state.outputs.iter().any(|o| o.internal) {
            Layout::External
        } else {
            return None;
        });
    }
    if active.iter().all(|o| o.at == active[0].at) {
        return Some(Layout::Mirror);
    }
    if active.len() == state.outputs.len() {
        return Some(Layout::Extend);
    }
    None
}

fn width(mode: &str) -> i64 {
    mode.split('x')
        .next()
        .and_then(|w| w.parse().ok())
        .unwrap_or(0)
}

fn area(mode: &str) -> i64 {
    let mut parts = mode.split('x');
    let w: i64 = parts.next().and_then(|w| w.parse().ok()).unwrap_or(0);
    let h: i64 = parts
        .next()
        .and_then(|h| h.trim_end_matches('i').parse().ok())
        .unwrap_or(0);
    w * h
}

/// The profile JSON for `niructl display preview-json` (None for Extend,
/// which is `niructl display auto`, and when the layout does not apply).
pub fn profile(state: &State, layout: Layout) -> Option<Value> {
    let internal = state.outputs.iter().find(|o| o.internal);
    let externals: Vec<&Output> = state.outputs.iter().filter(|o| !o.internal).collect();
    let entry = |o: &Output, mode: &str, x: i64, primary: bool| {
        json!({"name": o.name, "mode": mode, "position": format!("{x}x0"), "rotation": "normal", "primary": primary})
    };
    let (name, outputs) = match layout {
        Layout::Laptop => (
            "Laptop screen only",
            vec![entry(internal?, "preferred", 0, true)],
        ),
        Layout::External => {
            if externals.is_empty() || internal.is_none() {
                return None;
            }
            let mut x = 0;
            let mut list = Vec::new();
            for (i, o) in externals.iter().enumerate() {
                list.push(entry(o, "preferred", x, i == 0));
                x += o.modes.first().map(|m| width(m)).unwrap_or(1920);
            }
            ("External screens only", list)
        }
        Layout::Mirror => {
            if state.outputs.len() < 2 {
                return None;
            }
            let first = &state.outputs[0].modes;
            let common = first
                .iter()
                .filter(|m| state.outputs.iter().all(|o| o.modes.contains(m)))
                .max_by_key(|m| area(m))?
                .clone();
            let primary = internal.map(|o| o.name.clone());
            let list = state
                .outputs
                .iter()
                .enumerate()
                .map(|(i, o)| {
                    let main = primary.as_ref().map_or(i == 0, |p| *p == o.name);
                    entry(o, &common, 0, main)
                })
                .collect();
            ("Mirror", list)
        }
        Layout::Extend => return None,
    };
    Some(json!({"name": name, "outputs": outputs}))
}

fn read() -> Option<State> {
    let text = super::output("niructl", &["display", "status", "--json"], 5, 512 * 1024)?;
    parse(&text)
}

pub fn reader() -> OnDemand<State> {
    OnDemand::new(Duration::from_secs(3), Duration::from_millis(700), read)
}

/// The usual layouts (when two or more screens are connected), then the
/// saved profiles that fit the screens connected now.
pub fn rows(state: Option<&State>) -> Vec<Action> {
    let Some(state) = state else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    let now = current(state);
    let has_internal = state.outputs.iter().any(|o| o.internal);
    if state.outputs.len() >= 2 {
        let mut layout = |layout: Layout, icon: char, text: &str| {
            if layout == Layout::Extend {
                rows.push(super::stay(
                    pick(icon, now == Some(layout), text),
                    "display-layout",
                    "niructl",
                    &["display", "auto"],
                ));
            } else if profile(state, layout).is_some() {
                if let Some(row) = own(
                    pick(icon, now == Some(layout), text),
                    "display-layout",
                    &["--menu", "display", layout.word()],
                    false,
                ) {
                    rows.push(row);
                }
            }
        };
        if has_internal {
            layout(Layout::Laptop, nf::LAPTOP, "Laptop screen only");
            layout(Layout::External, nf::DISPLAY, "External screen only");
        }
        layout(Layout::Mirror, nf::DISPLAY_MIRROR, "Mirror");
        layout(
            Layout::Extend,
            nf::DISPLAY_EXTEND_RIGHT,
            "Extend (side by side)",
        );
    }
    for p in state.profiles.iter().filter(|p| p.loadable).take(8) {
        let name: String = p.name.chars().take(30).collect();
        rows.push(super::stay(
            label(nf::LAYOUT, &format!("Profile: {name}")),
            "display-profile",
            "niructl",
            &["display", "apply", &p.name],
        ));
    }
    rows
}

/// `nirubar --menu display laptop|external|mirror|extend`.
pub fn cli(args: &[String]) -> i32 {
    let Some(layout) = args.first().and_then(|w| Layout::from_word(w)) else {
        eprintln!("Usage: nirubar --menu display laptop|external|mirror|extend");
        return 2;
    };
    if layout == Layout::Extend {
        return status_of(std::process::Command::new("niructl").args(["display", "auto"]));
    }
    let Some(state) = read() else {
        eprintln!("nirubar: niructl display status did not answer");
        return 1;
    };
    let Some(profile) = profile(&state, layout) else {
        eprintln!("nirubar: this layout does not fit the screens connected now");
        return 1;
    };
    let body = profile.to_string();
    let applied = crate::probe::run_with_input(
        "niructl",
        &["display", "preview-json", "15"],
        &[],
        Duration::from_secs(30),
        64 * 1024,
        body.as_bytes(),
    );
    match applied {
        Some(out) if out.status.success() => {}
        Some(out) => {
            let error = String::from_utf8_lossy(&out.stderr);
            eprintln!("nirubar: {}", error.trim());
            return 1;
        }
        None => return 1,
    }
    let token = super::output("niructl", &["display", "status", "--json"], 5, 512 * 1024)
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| {
            v.get("preview")?
                .get("token")?
                .as_str()
                .map(str::to_string)
        });
    let Some(token) = token else {
        return 0;
    };
    // The laptop screen alone is always visible: keep it. Otherwise ask, and
    // let the preview return by itself when nobody answers.
    let keep = layout == Layout::Laptop || confirm(profile["name"].as_str().unwrap_or("Layout"));
    if keep {
        return status_of(std::process::Command::new("niructl").args(["display", "keep", &token]));
    }
    0
}

/// "Keep this layout?" as a notification with a Keep action, for the 15
/// seconds of the preview. True when Keep was chosen, or when no
/// notification could be shown (nothing could ask).
fn confirm(name: &str) -> bool {
    let answer = std::process::Command::new("timeout")
        .args([
            "14",
            "notify-send",
            "-a",
            "NIRUX",
            "--action=keep=Keep",
            "--wait",
            &format!("{name}: keep this layout?"),
            "The previous layout returns in 15 seconds.",
        ])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    match answer {
        Ok(out) => String::from_utf8_lossy(&out.stdout).trim() == "keep",
        Err(_) => true,
    }
}

fn status_of(command: &mut std::process::Command) -> i32 {
    match command.stdin(std::process::Stdio::null()).status() {
        Ok(s) if s.success() => 0,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{command_of, labels};
    use super::*;

    const STATUS: &str = r#"{
      "schema": 1,
      "outputs": [
        {"name": "eDP-1", "connected": true, "active": true, "internal": true,
         "geometry": {"x": 0, "y": 0, "width": 1920, "height": 1200},
         "modes": [{"mode": "1920x1200", "preferred": true}, {"mode": "1920x1080", "preferred": false}, {"mode": "1280x720", "preferred": false}]},
        {"name": "HDMI-1", "connected": true, "active": true, "internal": false,
         "geometry": {"x": 1920, "y": 0, "width": 2560, "height": 1440},
         "modes": [{"mode": "1920x1080", "preferred": false}, {"mode": "2560x1440", "preferred": true}, {"mode": "1280x720", "preferred": false}]},
        {"name": "DP-2", "connected": false, "active": false, "internal": false, "geometry": null, "modes": []}
      ],
      "profiles": [
        {"name": "desk", "loadable": true, "fit": "exact"},
        {"name": "office", "loadable": false, "fit": "missing"}
      ]
    }"#;

    #[test]
    fn status_json_gives_connected_screens_and_profiles() {
        let s = parse(STATUS).unwrap();
        assert_eq!(s.outputs.len(), 2);
        assert_eq!(s.outputs[1].modes[0], "2560x1440");
        assert_eq!(s.outputs[1].at, Some((1920, 0)));
        assert_eq!(s.profiles.len(), 2);
        assert!(!s.profiles[1].loadable);
        assert_eq!(current(&s), Some(Layout::Extend));
        assert!(parse("[]").is_none());
    }

    #[test]
    fn the_current_layout_is_recognised() {
        let mut s = parse(STATUS).unwrap();
        s.outputs[1].active = false;
        assert_eq!(current(&s), Some(Layout::Laptop));
        s.outputs[1].active = true;
        s.outputs[0].active = false;
        assert_eq!(current(&s), Some(Layout::External));
        s.outputs[0].active = true;
        s.outputs[1].at = Some((0, 0));
        assert_eq!(current(&s), Some(Layout::Mirror));
    }

    #[test]
    fn layouts_become_profiles() {
        let s = parse(STATUS).unwrap();
        let laptop = profile(&s, Layout::Laptop).unwrap();
        assert_eq!(laptop["outputs"].as_array().unwrap().len(), 1);
        assert_eq!(laptop["outputs"][0]["name"], "eDP-1");
        let ext = profile(&s, Layout::External).unwrap();
        assert_eq!(ext["outputs"][0]["name"], "HDMI-1");
        assert_eq!(ext["outputs"][0]["primary"], true);
        let mirror = profile(&s, Layout::Mirror).unwrap();
        // The largest mode both screens have.
        assert_eq!(mirror["outputs"][0]["mode"], "1920x1080");
        assert_eq!(mirror["outputs"][1]["mode"], "1920x1080");
        assert_eq!(mirror["outputs"][1]["position"], "0x0");
        assert_eq!(mirror["outputs"][0]["primary"], true);
        assert!(profile(&s, Layout::Extend).is_none());
    }

    #[test]
    fn rows_offer_layouts_with_two_screens_and_loadable_profiles() {
        std::env::set_var("NIRUBAR_SELF", "/usr/bin/nirubar");
        let s = parse(STATUS).unwrap();
        let rows = rows(Some(&s));
        assert_eq!(
            labels(&rows),
            [
                "○ Laptop screen only",
                "○ External screen only",
                "○ Mirror",
                "● Extend (side by side)",
                "Profile: desk"
            ]
        );
        assert_eq!(
            command_of(&rows, "Laptop").unwrap(),
            "nirubar --menu display laptop"
        );
        assert_eq!(
            command_of(&rows, "Extend").unwrap(),
            "niructl display auto"
        );
        assert_eq!(
            command_of(&rows, "desk").unwrap(),
            "niructl display apply desk"
        );
        // One screen: only the profiles.
        let mut one = s.clone();
        one.outputs.truncate(1);
        assert_eq!(labels(&super::rows(Some(&one))), ["Profile: desk"]);
        // A desktop with two monitors: no laptop rows.
        let mut desk = s.clone();
        desk.outputs[0].internal = false;
        let l = labels(&super::rows(Some(&desk)));
        assert!(!l.iter().any(|x| x.contains("Laptop") || x.contains("External")));
        assert!(l.iter().any(|x| x.contains("Mirror")));
    }
}
