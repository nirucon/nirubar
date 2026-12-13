//! The Do Not Disturb menu: for 30 minutes, an hour, until tomorrow
//! morning, until turned off, or off; and the calls-only (meeting) state.
//!
//! The words are NIRUNOTIFY's (`--dnd on --minutes N`, `--until HH:MM`,
//! `meeting`); an older NIRUNOTIFY without them keeps on and off only.

use super::{level, pick, stay};
use crate::module::Action;
use crate::nf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dnd {
    /// "off", "on", "meeting" or "hold".
    pub state: String,
    /// "HH:MM" when it ends by itself.
    pub until: Option<String>,
}

impl Dnd {
    pub fn on(&self) -> bool {
        self.state != "off"
    }
}

/// `dnd off`, `dnd on`, `dnd meeting`, `dnd hold`, each optionally followed
/// by ` until HH:MM`.
pub fn parse(text: &str) -> Option<Dnd> {
    let mut words = text.split_whitespace();
    if words.next()? != "dnd" {
        return None;
    }
    let state = words.next()?;
    if !matches!(state, "on" | "off" | "meeting" | "hold") {
        return None;
    }
    let until = match (words.next(), words.next()) {
        (Some("until"), Some(at)) if valid_clock(at) => Some(at.to_string()),
        (None, None) => None,
        _ => return None,
    };
    if words.next().is_some() {
        return None;
    }
    Some(Dnd {
        state: state.to_string(),
        until,
    })
}

fn valid_clock(text: &str) -> bool {
    let Some((h, m)) = text.split_once(':') else {
        return false;
    };
    h.len() == 2
        && m.len() == 2
        && matches!((h.parse::<u32>(), m.parse::<u32>()), (Ok(h), Ok(m)) if h < 24 && m < 60)
}

/// The morning "until tomorrow morning" ends at.
pub const MORNING: &str = "07:00";

/// The rows. `timed`: the installed tools know `--minutes`/`--until`;
/// `program` and `lead` are how to call them (`niructl dnd` or `nirunotify
/// --dnd`).
pub fn rows(dnd: Option<&Dnd>, timed: bool, program: &str, lead: &[&str]) -> Vec<Action> {
    let on = dnd.is_some_and(Dnd::on);
    let state = dnd.map(|d| d.state.as_str()).unwrap_or("off");
    let until = dnd.and_then(|d| d.until.as_deref());
    let args = |rest: &[&str]| -> Vec<String> {
        lead.iter()
            .chain(rest.iter())
            .map(|s| (*s).to_string())
            .collect()
    };
    let row = |text: String, rest: &[&str]| {
        let a = args(rest);
        let a: Vec<&str> = a.iter().map(String::as_str).collect();
        stay(text, "dnd-set", program, &a)
    };
    let mut rows = Vec::new();
    if timed {
        rows.push(row(
            level(false, "For 30 minutes"),
            &["on", "--minutes", "30"],
        ));
        rows.push(row(level(false, "For 1 hour"), &["on", "--minutes", "60"]));
        rows.push(row(
            level(
                until == Some(MORNING),
                &format!("Until tomorrow morning ({MORNING})"),
            ),
            &["on", "--until", MORNING],
        ));
    }
    rows.push(row(
        level(state == "on" && until.is_none(), "Until turned off"),
        &["on"],
    ));
    if timed {
        rows.push(row(
            pick(
                nf::MODE_MEETING,
                state == "meeting",
                "Calls and reminders only",
            ),
            &["meeting"],
        ));
    }
    rows.push(row(pick(nf::BELL, !on, "Off"), &["off"]));
    rows
}

/// How to call the timed words: `niructl dnd` when it passes them through,
/// else `nirunotify --dnd`; plain `niructl dnd` for an older suite.
pub fn backend() -> (bool, &'static str, &'static [&'static str]) {
    let timed = super::knows("nirunotify", "--until");
    if timed && super::knows("niructl", "--until") {
        (true, "niructl", &["dnd"])
    } else if timed {
        (true, "nirunotify", &["--dnd"])
    } else {
        (false, "niructl", &["dnd"])
    }
}

/// The panel's first line.
pub fn line(dnd: Option<&Dnd>) -> String {
    match dnd {
        None => "Do Not Disturb is unavailable".into(),
        Some(d) => {
            let what = match d.state.as_str() {
                "off" => "off",
                "meeting" => "on for calls and reminders only",
                "hold" => "on, everything held",
                _ => "on",
            };
            match &d.until {
                Some(at) => format!("Do Not Disturb is {what} until {at}"),
                None => format!("Do Not Disturb is {what}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{command_of, labels};
    use super::*;

    #[test]
    fn status_words_parse() {
        assert_eq!(
            parse("dnd on\n"),
            Some(Dnd {
                state: "on".into(),
                until: None
            })
        );
        assert!(!parse("dnd off").unwrap().on());
        assert_eq!(parse("dnd meeting").unwrap().state, "meeting");
        assert!(parse("dnd hold").unwrap().on());
        let timed = parse("dnd on until 07:00").unwrap();
        assert_eq!(timed.until.as_deref(), Some("07:00"));
        assert!(parse("dnd on until 25:00").is_none());
        assert!(parse("dnd on until").is_none());
        assert!(parse("dnd maybe").is_none());
        assert!(parse("error").is_none());
        assert!(parse("").is_none());
        assert_eq!(
            line(parse("dnd meeting until 10:30").as_ref()),
            "Do Not Disturb is on for calls and reminders only until 10:30"
        );
        assert_eq!(line(None), "Do Not Disturb is unavailable");
    }

    #[test]
    fn rows_with_and_without_the_timed_words() {
        let d = parse("dnd on until 07:00");
        let rows = rows(d.as_ref(), true, "niructl", &["dnd"]);
        assert_eq!(
            labels(&rows),
            [
                "○ For 30 minutes",
                "○ For 1 hour",
                "● Until tomorrow morning (07:00)",
                "○ Until turned off",
                "○ Calls and reminders only",
                "○ Off"
            ]
        );
        assert_eq!(
            command_of(&rows, "30 minutes").unwrap(),
            "niructl dnd on --minutes 30"
        );
        assert_eq!(
            command_of(&rows, "morning").unwrap(),
            "niructl dnd on --until 07:00"
        );
        let direct = super::rows(None, true, "nirunotify", &["--dnd"]);
        assert_eq!(
            command_of(&direct, "1 hour").unwrap(),
            "nirunotify --dnd on --minutes 60"
        );
        let old = super::rows(parse("dnd off").as_ref(), false, "niructl", &["dnd"]);
        assert_eq!(labels(&old), ["○ Until turned off", "● Off"]);
        assert_eq!(command_of(&old, "Off").unwrap(), "niructl dnd off");
    }
}
