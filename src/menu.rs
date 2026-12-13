//! One menu pattern for every module panel.
//!
//! A panel reads from the top down:
//!
//!   1. status lines (the module's `popup()` text),
//!   2. sliders, live meters and graphs (the bar adds them, see
//!      `crate::widgets`),
//!   3. quick choices (presets, toggles), the current one marked with the
//!      Solid drawing of its icon,
//!   4. devices or other items, under a section header,
//!   5. "More…" at the bottom, opening the module's launcher view.
//!
//! The helpers here build those rows as [`Action`]s, so every module's
//! `actions()` looks the same.

use crate::module::{Action, Control};
use crate::popup::RowStyle;

/// `icon` when the bar draws Nirufont icons, else None.
#[allow(dead_code)] // for the modules' own rows (bar-menus)
pub fn icon(icon: char) -> Option<char> {
    crate::nf::usable(icon)
}

/// A choice row: `<icon> label`, the icon Solid when this is the current
/// choice. Without Nirufont (or without an icon) the old `● label` /
/// `○ label` marks it.
pub fn choice(icon: Option<char>, on: bool, label: &str) -> String {
    match icon.and_then(crate::nf::usable) {
        Some(c) => {
            let c = if on { crate::nf::solid(c) } else { c };
            let shown = crate::nf::usable(c).unwrap_or(c);
            format!("{shown} {label}")
        }
        None => crate::module::chosen(on, label),
    }
}

/// A row with a leading icon (outline), or the label alone without one.
pub fn labelled(icon: Option<char>, label: &str) -> String {
    match icon.and_then(crate::nf::usable) {
        Some(c) => format!("{c} {label}"),
        None => label.to_string(),
    }
}

/// A section header: a dimmed title over a group of rows ("Devices").
/// It cannot be chosen.
#[allow(dead_code)] // for the modules' own rows (bar-menus)
pub fn section_header(title: &str) -> Action {
    Action {
        label: title.to_string(),
        style: RowStyle::Header,
        ..Action::default()
    }
}

/// A thin line between two groups of rows (half a row high).
pub fn separator() -> Action {
    Action {
        style: RowStyle::Separator,
        ..Action::default()
    }
}

/// The key of the "More…" row. The bar does not add its own "Open
/// settings…" row to a panel that has one.
pub const MORE_KEY: &str = "more";

/// "More…": opens the module's view in NIRULAUNCHER (`nirulauncher
/// --VIEW`, for example `sound`, `microphone`, `displays`, `modes`).
pub fn more_row(view: &str) -> Action {
    let view = view.trim_start_matches('-');
    Action::from_control(
        labelled(Some(crate::nf::MORE_HORIZONTAL), "More…"),
        Some(Control::ui(
            MORE_KEY,
            Some(("nirulauncher".into(), vec![format!("--{view}")])),
        )),
    )
}

/// Whether a list of rows already ends in "More…".
pub fn has_more(actions: &[Action]) -> bool {
    actions
        .iter()
        .any(|a| a.control.as_ref().is_some_and(|c| c.key == MORE_KEY))
}

/// One quick-choice row per value (`25%`, `50%` ...): the current value
/// marked, each row running `cmd_builder(value)` and showing the panel
/// again with the new state. A value whose command is None is left out.
#[allow(dead_code)] // for the modules' own rows (bar-menus)
pub fn preset_rows(
    values: &[u32],
    current: Option<u32>,
    icon: Option<char>,
    label_fmt: impl Fn(u32) -> String,
    cmd_builder: impl Fn(u32) -> Option<(String, Vec<String>)>,
) -> Vec<Action> {
    values
        .iter()
        .filter_map(|&v| {
            let command = cmd_builder(v)?;
            Some(Action {
                label: choice(icon, current == Some(v), &label_fmt(v)),
                control: Some(Control::run("preset", Some(command))),
                stay: true,
                ..Action::default()
            })
        })
        .collect()
}

/// The clock's panel while a strict mode is on: the way out first.
/// Replaces the clock's own rows (`Clock::actions`) only in strict mode.
pub fn strict_clock_actions() -> Vec<Action> {
    let program = crate::wmstate::niructl()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "niructl".into());
    vec![
        Action::from_control(
            labelled(Some(crate::nf::EYE), "End strict focus"),
            Some(Control::run(
                "mode-set",
                Some((program, vec!["mode".into(), "default".into()])),
            )),
        ),
        separator(),
        more_row("modes"),
    ]
}

/// The status lines over the strict clock panel.
pub fn strict_clock_lines(date: String) -> Vec<String> {
    vec![
        date,
        "Strict focus: only the clock is on the bar".into(),
        "Super+Shift+Escape also ends it".into(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_mark_the_current_value_and_keep_the_panel() {
        let rows = preset_rows(
            &[25, 50, 75, 100],
            Some(50),
            None,
            |v| format!("{v}%"),
            |v| (v != 75).then(|| ("x".into(), vec![v.to_string()])),
        );
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["○ 25%", "● 50%", "○ 100%"]);
        assert!(rows.iter().all(|r| r.stay && r.style == RowStyle::Normal));
        assert_eq!(
            rows[1]
                .control
                .as_ref()
                .unwrap()
                .command
                .as_ref()
                .unwrap()
                .1,
            ["50"]
        );
    }

    #[test]
    fn more_opens_the_launcher_view_and_is_found() {
        let more = more_row("--sound");
        let c = more.control.as_ref().unwrap();
        assert_eq!(c.key, MORE_KEY);
        assert!(c.long_lived);
        assert_eq!(
            c.command.as_ref().unwrap(),
            &("nirulauncher".to_string(), vec!["--sound".to_string()])
        );
        assert!(more.label.ends_with("More…"));
        assert!(has_more(&[separator(), more]));
        assert!(!has_more(&[section_header("Devices")]));
        assert_eq!(section_header("Devices").style, RowStyle::Header);
        assert!(section_header("Devices").control.is_none());
    }

    #[test]
    fn strict_clock_first_ends_strict_focus() {
        let rows = strict_clock_actions();
        assert!(rows[0].label.ends_with("End strict focus"));
        let (_, args) = rows[0].control.as_ref().unwrap().command.clone().unwrap();
        assert_eq!(args, ["mode", "default"]);
        assert!(has_more(&rows));
    }
}
