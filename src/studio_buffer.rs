//! `buffer`: studio mode's audio buffer on the bar.
//!
//! While studio mode is on and forces PipeWire's buffer (NIRUWM 0.59 and
//! later), the module shows its size and which of studio mode's two sizes
//! it is: `REC 128` (the record size) or `PLAY 256` (the play size). The
//! panel says who chose it (NIRUDAW while it records, a hold by hand for
//! REAPER and other DAWs that cannot ask, or studio mode's own setting),
//! the two sizes and the xrun count of studio mode's warning, and has rows
//! that run `niructl studio buffer toggle` and `release`. A middle click
//! switches between the two sizes. Hidden while studio mode is off.
//!
//! Everything comes from NIRUWM's root properties, read when they change
//! (an X event, no polling and no process per tick): `_NIRUWM_STUDIO`,
//! `_NIRUWM_STUDIO_SAVED` (the forced quantum, `buffer_by`, `buffer_kind`,
//! `buffer_rec`) and `_NIRUWM_XRUNS`. The two sizes are `[studio]
//! pipewire_quantum` and `pipewire_quantum_play` of the shared config file.

use crate::module::{Action, Control, Input, Module, Refresh, Side, Tint};
use crate::status;

/// What the bar needs from `_NIRUWM_STUDIO_SAVED` (NIRUWM's `key=value`
/// lines; unknown keys are left out).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Buffer {
    /// The quantum studio mode forces now, in frames.
    pub frames: u32,
    /// The forced sample rate (0: not forced, 48 kHz assumed).
    pub rate: u32,
    /// Who chose it: "studio" (or empty), "you", or a program ("nirudaw").
    pub by: String,
    /// "record", "play" or "" (another size).
    pub kind: String,
    /// Held for a recording.
    pub rec: bool,
}

/// The forced buffer in `_NIRUWM_STUDIO_SAVED`, or `None` when studio mode
/// forces none (`pipewire_quantum = 0`, an older NIRUWM, no record).
pub fn parse_saved(text: &str) -> Option<Buffer> {
    let mut b = Buffer::default();
    let mut version = false;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "version" => version = value == "1",
            "quantum_set" => b.frames = value.parse().unwrap_or(0),
            "rate_set" => b.rate = value.parse().unwrap_or(0),
            "buffer_by" => b.by = clean(value),
            "buffer_kind" => b.kind = clean(value),
            "buffer_rec" => b.rec = value == "1",
            _ => {}
        }
    }
    (version && b.frames > 0).then_some(b)
}

/// A program's own word, short and without control characters.
fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(32)
        .collect::<String>()
        .trim()
        .to_lowercase()
}

/// The count in the xrun warning's first line (`Audio dropouts: 4 xruns
/// in 30 s`), `None` without a warning.
pub fn xrun_count(text: &str) -> Option<(u32, String)> {
    let first = text.lines().next()?.trim();
    let rest = first.strip_prefix("Audio dropouts:")?.trim();
    let n: u32 = rest.split_whitespace().next()?.parse().ok()?;
    Some((n, rest.to_string()))
}

/// Studio mode's two sizes from the shared config's `[studio]` table:
/// `(record, play)`; play 0 is the record size. NIRUWM's defaults: 256, 0.
pub fn sizes(studio: &toml::Value) -> (u32, u32) {
    let get = |key: &str, default: i64| {
        studio
            .get(key)
            .and_then(toml::Value::as_integer)
            .unwrap_or(default)
            .clamp(0, 8192) as u32
    };
    let rec = get("pipewire_quantum", 256);
    let play = match get("pipewire_quantum_play", 0) {
        0 => rec,
        p => p,
    };
    (rec, play)
}

impl Buffer {
    /// The bar's text: `REC 128`, `PLAY 256`, or `BUF 512` for another size.
    pub fn text(&self) -> String {
        let word = match self.kind.as_str() {
            "record" => "REC",
            "play" => "PLAY",
            _ => "BUF",
        };
        format!("{word} {}", self.frames)
    }

    /// "128 frames (2.7 ms at 48 kHz)".
    pub fn size_words(&self) -> String {
        let rate = if self.rate == 0 { 48_000 } else { self.rate };
        format!(
            "{} frames ({:.1} ms at {} kHz)",
            self.frames,
            f64::from(self.frames) * 1000.0 / f64::from(rate),
            f64::from(rate) / 1000.0
        )
    }

    fn program(&self) -> String {
        match self.by.as_str() {
            "nirudaw" => "NIRUDAW".into(),
            "reaper" => "REAPER".into(),
            other => other.to_string(),
        }
    }

    /// Who decides the buffer now, in one line.
    pub fn who(&self) -> String {
        let size = match self.kind.as_str() {
            "record" => "Record size",
            "play" => "Play size",
            _ => "A size of its own",
        };
        match (self.by.as_str(), self.rec) {
            ("" | "studio", _) => {
                format!("{size}: studio mode's own setting ([studio] pipewire_quantum)")
            }
            ("you", true) => format!(
                "{size}, held by hand for recording (the REAPER hold: niructl studio buffer)"
            ),
            ("you", false) => format!("{size}, chosen by hand (niructl studio buffer)"),
            (_, true) => format!("{size}, held by {} while it records", self.program()),
            (_, false) => format!("{size}, asked for by {}", self.program()),
        }
    }
}

/// What the module reads: studio mode on, `_NIRUWM_STUDIO_SAVED` and
/// `_NIRUWM_XRUNS`.
pub struct Snapshot {
    pub on: bool,
    pub saved: String,
    pub xruns: String,
}

fn live() -> Snapshot {
    Snapshot {
        on: status::studio_on(),
        saved: status::studio_saved(),
        xruns: status::xruns(),
    }
}

pub struct BufferModule {
    /// `(record, play)` from `[studio]`.
    sizes: (u32, u32),
    read: fn() -> Snapshot,
}

impl BufferModule {
    pub fn new(full: &crate::config::Config) -> Self {
        Self {
            sizes: sizes(&full.studio),
            read: live,
        }
    }

    fn now(&self) -> Option<Buffer> {
        let s = (self.read)();
        if !s.on {
            return None;
        }
        parse_saved(&s.saved)
    }

    /// The toggle row's words and whether it switches at all: the same
    /// rule as `niructl studio buffer toggle`.
    fn toggle_label(&self, b: &Buffer) -> Option<String> {
        let (rec, play) = self.sizes;
        if rec == play || rec == 0 {
            return None;
        }
        Some(if b.frames == rec {
            format!("Switch to the play size ({play} frames)")
        } else {
            format!("Switch to the record size ({rec} frames)")
        })
    }
}

fn toggle_command() -> (String, Vec<String>) {
    (
        "niructl".into(),
        vec!["studio".into(), "buffer".into(), "toggle".into()],
    )
}

impl Module for BufferModule {
    fn name(&self) -> &'static str {
        "buffer"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        self.now().map(|b| b.text()).unwrap_or_default()
    }
    fn tint(&self) -> Tint {
        match self.now() {
            // A recording holds it: red, like the recording lamp.
            Some(b) if b.rec => Tint::Alert,
            Some(_) => Tint::Accent,
            None => Tint::Normal,
        }
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        let b = self.now()?;
        let (rec, play) = self.sizes;
        let mut lines = vec![b.size_words(), b.who()];
        if rec != 0 {
            lines.push(format!(
                "Studio mode's sizes: record {rec}, play {play} frames"
            ));
        }
        lines.push(match xrun_count(&(self.read)().xruns) {
            Some((_, words)) => format!("Xruns: {words}"),
            None => "Xruns: none repeated".into(),
        });
        Some(("Studio buffer".into(), lines))
    }
    fn actions(&mut self) -> Vec<Action> {
        let Some(b) = self.now() else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        if let Some(label) = self.toggle_label(&b) {
            let glyph = if b.frames == self.sizes.0 {
                crate::nf::MUSIC_NOTE
            } else {
                crate::nf::RECORD
            };
            rows.push(Action::toggle(
                crate::menus::label(glyph, &label),
                "buffer-toggle",
                "niructl",
                &["studio", "buffer", "toggle"],
            ));
        }
        if !matches!(b.by.as_str(), "" | "studio") {
            rows.push(Action::toggle(
                crate::menus::label(crate::nf::CLOSE, "Give it back to studio mode"),
                "buffer-release",
                "niructl",
                &["studio", "buffer", "release"],
            ));
        }
        rows
    }
    /// A middle click switches between the record and the play size.
    fn control(&mut self, input: Input) -> Option<Control> {
        let b = self.now()?;
        match input {
            Input::Middle if self.toggle_label(&b).is_some() => {
                Some(Control::run("buffer-toggle", Some(toggle_command())))
            }
            _ => None,
        }
    }
    fn refresh(&self) -> Refresh {
        // From NIRUWM's root properties (X events).
        Refresh::OnChange
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: &str = "version=1\nauto=1\nidle=1\ndnd=1\nquantum_prev=0\nquantum_set=128\nrate_prev=0\nrate_set=48000\nbuffer_by=nirudaw\nbuffer_kind=record\nbuffer_rec=1\nbuffer_pid=4242\n";

    #[test]
    fn the_saved_record_gives_the_buffer_and_who_chose_it() {
        let b = parse_saved(SAVED).unwrap();
        assert_eq!(b.frames, 128);
        assert_eq!(b.text(), "REC 128");
        assert_eq!(b.size_words(), "128 frames (2.7 ms at 48 kHz)");
        assert_eq!(b.who(), "Record size, held by NIRUDAW while it records");
        // Studio mode's own size (NIRUWM 0.58 records no buffer_by).
        let own = parse_saved("version=1\nquantum_prev=0\nquantum_set=256\n").unwrap();
        assert_eq!(own.text(), "BUF 256");
        assert!(
            own.who().contains("studio mode's own setting"),
            "{}",
            own.who()
        );
        let play = parse_saved(
            "version=1\nquantum_prev=0\nquantum_set=256\nbuffer_by=studio\nbuffer_kind=play\n",
        )
        .unwrap();
        assert_eq!(play.text(), "PLAY 256");
        // By hand for recording: the REAPER hold.
        let hand = parse_saved(
            "version=1\nquantum_prev=0\nquantum_set=128\nbuffer_by=you\nbuffer_kind=record\nbuffer_rec=1\n",
        )
        .unwrap();
        assert!(hand.who().contains("held by hand"), "{}", hand.who());
        // No forced quantum, no version, nothing at all: hidden.
        assert!(parse_saved("version=1\nauto=1\n").is_none());
        assert!(parse_saved("quantum_set=128\n").is_none());
        assert!(parse_saved("").is_none());
    }

    #[test]
    fn the_xrun_count_comes_from_the_warning() {
        let w = "Audio dropouts: 4 xruns in 30 s\nadvice";
        assert_eq!(xrun_count(w), Some((4, "4 xruns in 30 s".into())));
        assert_eq!(xrun_count(""), None);
        assert_eq!(xrun_count("something else"), None);
    }

    #[test]
    fn the_sizes_follow_the_studio_table() {
        let t = |s: &str| -> toml::Value { toml::from_str(s).unwrap() };
        assert_eq!(sizes(&t("")), (256, 256));
        assert_eq!(sizes(&t("pipewire_quantum = 128\n")), (128, 128));
        assert_eq!(
            sizes(&t("pipewire_quantum = 128\npipewire_quantum_play = 256\n")),
            (128, 256)
        );
    }

    thread_local! {
        static FAKE: std::cell::RefCell<(bool, String, String)> =
            const { std::cell::RefCell::new((false, String::new(), String::new())) };
    }

    fn fake() -> Snapshot {
        FAKE.with(|f| {
            let f = f.borrow();
            Snapshot {
                on: f.0,
                saved: f.1.clone(),
                xruns: f.2.clone(),
            }
        })
    }

    fn set(on: bool, saved: &str, xruns: &str) {
        FAKE.with(|f| *f.borrow_mut() = (on, saved.into(), xruns.into()));
    }

    #[test]
    fn the_module_is_hidden_without_studio_mode_and_toggles_with_it() {
        let mut m = BufferModule {
            sizes: (128, 256),
            read: fake,
        };
        set(false, SAVED, "");
        assert_eq!(m.render(), "");
        assert!(m.popup().is_none());
        assert!(m.actions().is_empty());
        assert!(m.control(Input::Middle).is_none());

        set(true, SAVED, "Audio dropouts: 4 xruns in 30 s\nadvice");
        assert_eq!(m.render(), "REC 128");
        assert_eq!(m.tint(), Tint::Alert);
        let (title, lines) = m.popup().unwrap();
        assert_eq!(title, "Studio buffer");
        assert_eq!(lines[0], "128 frames (2.7 ms at 48 kHz)");
        assert!(lines
            .iter()
            .any(|l| l == "Studio mode's sizes: record 128, play 256 frames"));
        assert!(
            lines.iter().any(|l| l == "Xruns: 4 xruns in 30 s"),
            "{lines:?}"
        );
        let rows = m.actions();
        assert_eq!(rows.len(), 2);
        assert!(rows[0]
            .label
            .ends_with("Switch to the play size (256 frames)"));
        assert_eq!(
            rows[0].control.as_ref().unwrap().command,
            Some(toggle_command())
        );
        assert!(rows[1].label.ends_with("Give it back to studio mode"));
        let c = m.control(Input::Middle).unwrap();
        assert_eq!(c.command, Some(toggle_command()));

        // Studio mode's own play size: one row, no release.
        set(
            true,
            "version=1\nquantum_prev=0\nquantum_set=256\nbuffer_by=studio\nbuffer_kind=play\n",
            "",
        );
        assert_eq!(m.render(), "PLAY 256");
        assert!(m
            .popup()
            .unwrap()
            .1
            .iter()
            .any(|l| l == "Xruns: none repeated"));
        assert_eq!(m.tint(), Tint::Accent);
        let rows = m.actions();
        assert_eq!(rows.len(), 1);
        assert!(rows[0]
            .label
            .ends_with("Switch to the record size (128 frames)"));

        // One size for both: nothing to switch.
        let mut same = BufferModule {
            sizes: (256, 256),
            read: fake,
        };
        assert!(same.actions().is_empty());
        assert!(same.control(Input::Middle).is_none());
    }
}
