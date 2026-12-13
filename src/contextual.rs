//! Which modules the bar shows right now: contextual modules, and the quiet
//! and strict bars of a desktop mode.
//!
//! A contextual module (`[bar.contextual]`, on by default) shows only while
//! it has something to say: the headset while a device reports a battery,
//! drives while one is plugged in, recording and dictation while they run,
//! media while something plays. It appears at once, and disappears only
//! after it has had nothing to say for [`LINGER`] (media after a pause:
//! [`MEDIA_LINGER`]), so a flicker in a source never makes the bar jump.
//! The bar is laid out again only when a module really comes or goes.
//!
//! The mode's bar (`niructl mode list --json`, field `bar`): `quiet` hides
//! the modules in `[bar] quiet_hide`, `strict` shows the clock and nothing
//! else.

use crate::wmstate::BarMode;
use std::time::{Duration, Instant};

/// How long a contextual module stays after it went quiet.
pub const LINGER: Duration = Duration::from_millis(1200);
/// A paused player stays a little longer: a pause is often short.
pub const MEDIA_LINGER: Duration = Duration::from_secs(20);

/// The modules that can be contextual.
pub const MODULES: [&str; 5] = ["headset", "drives", "recording", "dictation", "media"];

/// Per module: whether it was relevant, and until when it stays.
#[derive(Clone, Debug, Default)]
pub struct Gate {
    shown: bool,
    hold_until: Option<Instant>,
}

impl Gate {
    /// Update with whether the module is relevant now; returns whether to
    /// show it.
    pub fn update(&mut self, relevant: bool, linger: Duration, now: Instant) -> bool {
        if relevant {
            self.shown = true;
            self.hold_until = None;
            return true;
        }
        if !self.shown {
            return false;
        }
        let until = *self.hold_until.get_or_insert(now + linger);
        if now >= until {
            self.shown = false;
            self.hold_until = None;
            false
        } else {
            true
        }
    }

    /// When the bar has to look again to hide a lingering module.
    pub fn deadline(&self) -> Option<Instant> {
        self.hold_until
    }
}

/// Whether a module is hidden by the mode's bar.
pub fn hidden_by_mode(module: &str, mode: BarMode, quiet_hide: &[String]) -> bool {
    match mode {
        BarMode::Full => false,
        BarMode::Quiet => quiet_hide.iter().any(|m| m == module),
        BarMode::Strict => module != "clock",
    }
}

/// The text a contextual module shows while it is not contextual and has
/// nothing to say: its icon, so it stays in its place on the bar.
pub fn idle_text(module: &str, icons: &crate::status::Icons) -> String {
    let nf = |c: char, old: &str| crate::nf::or(c, old);
    match module {
        "headset" => icons.headset.to_string(),
        "drives" => icons.drives.to_string(),
        "recording" => nf(crate::nf::RECORD_STOP, "rec"),
        "dictation" => nf(crate::nf::DICTATION, "dict"),
        "media" => nf(crate::nf::MUSIC_NOTE, "media"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_appears_at_once_and_leaves_late() {
        let t = Instant::now();
        let mut g = Gate::default();
        assert!(!g.update(false, LINGER, t));
        assert!(g.update(true, LINGER, t));
        // One empty frame from the source: still shown.
        assert!(g.update(false, LINGER, t + Duration::from_millis(10)));
        assert_eq!(g.deadline(), Some(t + Duration::from_millis(10) + LINGER));
        // Back before the deadline: shown, deadline gone.
        assert!(g.update(true, LINGER, t + Duration::from_millis(500)));
        assert_eq!(g.deadline(), None);
        // Really gone.
        let off = t + Duration::from_secs(1);
        assert!(g.update(false, LINGER, off));
        assert!(g.update(false, LINGER, off + LINGER - Duration::from_millis(1)));
        assert!(!g.update(false, LINGER, off + LINGER));
        assert!(!g.update(false, LINGER, off + LINGER * 3));
        assert_eq!(g.deadline(), None);
    }

    #[test]
    fn quiet_hides_its_list_and_strict_keeps_only_the_clock() {
        let quiet = crate::config::default_quiet_hide();
        assert!(!hidden_by_mode("weather", BarMode::Full, &quiet));
        assert!(hidden_by_mode("weather", BarMode::Quiet, &quiet));
        assert!(hidden_by_mode("tray", BarMode::Quiet, &quiet));
        assert!(!hidden_by_mode("volume", BarMode::Quiet, &quiet));
        assert!(!hidden_by_mode("clock", BarMode::Quiet, &quiet));
        assert!(!hidden_by_mode("mode", BarMode::Quiet, &quiet));
        for m in [
            "workspaces",
            "tray",
            "volume",
            "mode",
            "notifications",
            "title",
        ] {
            assert!(hidden_by_mode(m, BarMode::Strict, &quiet), "{m}");
        }
        assert!(!hidden_by_mode("clock", BarMode::Strict, &[]));
    }
}
