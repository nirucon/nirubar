//! The brightness menu: level presets (for every display at once when
//! `niructl brightness list --json` names several: the built-in panel and
//! DDC monitors, which are opt-in), and night light.
//!
//! Without a backlight and without DDC only night light is offered.

use super::{label, level, pick, stay, OnDemand};
use crate::module::Action;
use crate::nf;
use serde::Deserialize;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Screen {
    pub name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub percent: Option<u32>,
    #[serde(default)]
    pub label: String,
}

impl Screen {
    fn title(&self) -> String {
        if self.label.is_empty() {
            self.name.clone()
        } else {
            self.label.clone()
        }
    }
}

/// `niructl brightness list --json`.
pub fn parse_list(text: &str) -> Option<Vec<Screen>> {
    serde_json::from_str::<Vec<Screen>>(text)
        .ok()
        .map(|list| list.into_iter().filter(|s| !s.name.is_empty()).collect())
}

/// Night light as NIRUWM's state file says: the Kelvin shown, or off. A
/// day temperature (6000 K and up) counts as off.
pub fn parse_night(text: &str) -> Option<u32> {
    text.trim().parse::<u32>().ok().filter(|k| *k < 6000)
}

fn night_path() -> std::path::PathBuf {
    crate::module::state_dir("niruwm/nightlight")
}

pub fn night() -> Option<u32> {
    parse_night(&std::fs::read_to_string(night_path()).unwrap_or_default())
}

fn read_list() -> Option<Vec<Screen>> {
    parse_list(&super::output(
        "niructl",
        &["brightness", "list", "--json"],
        8,
        64 * 1024,
    )?)
}

/// The list is read when the panel opens (DDC answers slowly; niructl
/// caches it) and kept for half a minute.
pub fn lister() -> OnDemand<Vec<Screen>> {
    OnDemand::new(
        Duration::from_secs(30),
        Duration::from_millis(600),
        read_list,
    )
}

/// Which display the presets act on: `memo` (a name, or "all"), else the
/// first in the list.
pub struct Input<'a> {
    /// `niructl brightness list --json`, None on an older niructl.
    pub screens: Option<&'a [Screen]>,
    /// The built-in panel's level (the module's own reading).
    pub builtin: Option<u32>,
    /// Night light can be switched (gammastep is installed).
    pub night_light: bool,
    pub night: Option<u32>,
}

/// Level presets for every display at once (each display has its own
/// slider above them), then night light.
pub fn rows(input: &Input) -> Vec<Action> {
    let mut rows = Vec::new();
    let screens: Vec<&Screen> = input.screens.unwrap_or_default().iter().collect();
    let several = screens.len() > 1;
    // The current preset: the level every display shares, if they do.
    let percent = if several {
        let first = screens[0].percent;
        screens
            .iter()
            .all(|s| s.percent == first)
            .then_some(first)
            .flatten()
    } else {
        screens.first().and_then(|s| s.percent).or(input.builtin)
    };
    let has_level = !screens.is_empty() || input.builtin.is_some();
    let mut presets = Vec::new();
    if has_level {
        for value in [10u32, 25, 50, 75, 100] {
            let n = value.to_string();
            let mut args = vec!["brightness", "set", n.as_str()];
            if several {
                args.extend(["--display", "all"]);
            }
            presets.push(stay(
                level(percent == Some(value), &format!("{value}%")),
                "brightness-set",
                "niructl",
                &args,
            ));
        }
    }
    if several {
        super::section(&mut rows, "All displays", presets);
    } else {
        rows.extend(presets);
    }
    let mut night = Vec::new();
    if input.night_light {
        night.push(stay(
            label(
                if input.night.is_some() {
                    nf::NIGHT_LIGHT_OFF
                } else {
                    nf::NIGHT_LIGHT
                },
                if input.night.is_some() {
                    "Night light off"
                } else {
                    "Night light on"
                },
            ),
            "nightlight",
            "niructl",
            &[
                "nightlight",
                if input.night.is_some() { "off" } else { "on" },
            ],
        ));
        for k in [4500u32, 3500, 2700] {
            let n = k.to_string();
            night.push(stay(
                pick(
                    nf::COLOR_TEMPERATURE,
                    input.night == Some(k),
                    &format!("Night light {k} K"),
                ),
                "nightlight",
                "niructl",
                &["nightlight", "temperature", &n],
            ));
        }
    }
    super::section(&mut rows, "Night light", night);
    rows
}

/// The panel's status without a backlight: what `brightness list` has
/// (DDC monitors, each with a slider below), else how to get DDC.
pub fn status_lines(screens: &[Screen], night_light: bool) -> Vec<String> {
    let mut lines: Vec<String> = screens
        .iter()
        .map(|s| match s.percent {
            Some(p) => format!("{}: {p}%", s.title()),
            None => s.title(),
        })
        .collect();
    if lines.is_empty() {
        lines.push("External monitors: nirux extras install ddc".into());
    }
    if night_light {
        lines.push(String::new());
        lines.push("Super+N toggles night light".into());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::super::testing::{command_of, labels};
    use super::*;

    const LIST: &str = r#"[{"name":"eDP-1","kind":"backlight","percent":50,"label":"Built-in"},
        {"name":"DDC-5","kind":"ddc","percent":80,"label":"DELL U2720Q"}]"#;

    #[test]
    fn the_list_and_night_light_parse() {
        let l = parse_list(LIST).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[1].label, "DELL U2720Q");
        assert_eq!(l[0].percent, Some(50));
        assert_eq!(parse_list("[]").unwrap().len(), 0);
        assert!(parse_list("brightness: unknown command").is_none());
        assert_eq!(parse_night("3500\n"), Some(3500));
        assert_eq!(parse_night("6500"), None);
        assert_eq!(parse_night("off"), None);
    }

    #[test]
    fn one_panel_presets_and_night_light() {
        let rows = rows(&Input {
            screens: None,
            builtin: Some(50),
            night_light: true,
            night: Some(2700),
        });
        let l = labels(&rows);
        assert_eq!(
            l,
            [
                "○ 10%",
                "○ 25%",
                "● 50%",
                "○ 75%",
                "○ 100%",
                "Night light off",
                "○ Night light 4500 K",
                "○ Night light 3500 K",
                "● Night light 2700 K"
            ]
        );
        assert_eq!(
            command_of(&rows, "75%").unwrap(),
            "niructl brightness set 75"
        );
        assert_eq!(
            command_of(&rows, "3500").unwrap(),
            "niructl nightlight temperature 3500"
        );
    }

    #[test]
    fn several_displays_share_the_presets() {
        let list = parse_list(LIST).unwrap();
        let rows = rows(&Input {
            screens: Some(&list),
            builtin: Some(50),
            night_light: false,
            night: None,
        });
        assert_eq!(super::super::testing::headers(&rows), ["All displays"]);
        // 50 % and 80 %: no preset is current.
        let l = labels(&rows);
        assert_eq!(l.len(), 5);
        assert!(l.iter().all(|r| r.starts_with('○')), "{l:?}");
        assert_eq!(
            command_of(&rows, "25%").unwrap(),
            "niructl brightness set 25 --display all"
        );
        let same = parse_list(
            r#"[{"name":"eDP-1","kind":"backlight","percent":75},{"name":"DDC-5","kind":"ddc","percent":75}]"#,
        )
        .unwrap();
        let rows = super::rows(&Input {
            screens: Some(&same),
            builtin: None,
            night_light: false,
            night: None,
        });
        assert_eq!(labels(&rows)[3], "● 75%");
    }

    #[test]
    fn status_lines_agree_with_the_list() {
        let list = parse_list(LIST).unwrap();
        let lines = status_lines(&list, false);
        assert_eq!(lines, ["Built-in: 50%", "DELL U2720Q: 80%"]);
        assert!(!lines.iter().any(|l| l.contains("no backlight")));
        assert_eq!(
            status_lines(&[], true),
            [
                "External monitors: nirux extras install ddc",
                "",
                "Super+N toggles night light"
            ]
        );
    }

    #[test]
    fn a_desktop_without_backlight_gets_night_light_only() {
        let rows = rows(&Input {
            screens: Some(&[]),
            builtin: None,
            night_light: true,
            night: None,
        });
        assert_eq!(labels(&rows)[0], "Night light on");
        assert_eq!(labels(&rows).len(), 4);
        let none = super::rows(&Input {
            screens: None,
            builtin: None,
            night_light: false,
            night: None,
        });
        assert!(none.is_empty());
    }
}
