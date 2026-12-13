//! Sliders in panels: volume, microphone gain and brightness.
//!
//! A slider row is a track, the filled part up to the value, a knob and the
//! value in percent. A click or a drag on the row sets the value, the wheel
//! moves it in fine steps, Left and Right move a focused slider. The panel
//! repaints the row at once; the command that applies the value is sent at
//! most every [`SEND_EVERY`], and once more with the last value when the
//! pointer lets go, so a drag never queues dozens of `wpctl` calls.

use std::time::{Duration, Instant};

/// The least time between two commands while a value moves.
pub const SEND_EVERY: Duration = Duration::from_millis(120);
/// The wheel's step, in percent.
pub const WHEEL_STEP: i32 = 2;
/// Left and Right on a focused slider.
pub const KEY_STEP: i32 = 5;

/// What a slider changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The default output (`wpctl set-volume`, unmuting).
    Volume,
    /// The default input's gain (`niructl audio mic-level set N`).
    Mic,
    /// A display's brightness (`niructl brightness set N [--display X]`).
    Brightness { display: Option<String> },
}

/// One slider row.
#[derive(Clone, Debug, PartialEq)]
pub struct Slider {
    pub kind: Kind,
    /// The leading icon (a Nirufont icon or an old glyph), may be empty.
    pub icon: String,
    /// A short name in front of the track (a display), may be empty.
    pub label: String,
    /// 0..=100.
    pub value: u32,
}

impl Slider {
    pub fn new(kind: Kind, icon: impl Into<String>, label: impl Into<String>, value: u32) -> Self {
        Self {
            kind,
            icon: icon.into(),
            label: label.into(),
            value: value.min(100),
        }
    }

    /// The value after `delta` percent, kept in 0..=100.
    pub fn stepped(&self, delta: i32) -> u32 {
        (self.value as i32 + delta).clamp(0, 100) as u32
    }

    /// Coalescing key for the helper pool: one command per slider at a time.
    pub fn key(&self) -> String {
        match &self.kind {
            Kind::Volume => "slider-volume".into(),
            Kind::Mic => "slider-mic".into(),
            Kind::Brightness { display } => {
                format!("slider-brightness-{}", display.as_deref().unwrap_or(""))
            }
        }
    }
}

pub fn command(kind: &Kind, value: u32) -> Option<(String, Vec<String>)> {
    let value = value.min(100);
    match kind {
        Kind::Volume => crate::av::Volume::set_command(value),
        Kind::Mic => Some((
            "niructl".into(),
            vec![
                "audio".into(),
                "mic-level".into(),
                "set".into(),
                value.to_string(),
            ],
        )),
        Kind::Brightness { display } => {
            let mut args = vec!["brightness".into(), "set".into(), value.to_string()];
            if let Some(d) = display {
                args.push("--display".into());
                args.push(d.clone());
            }
            Some(("niructl".into(), args))
        }
    }
}

/// Where the track of a slider row is, in panel pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Track {
    pub x: i16,
    pub width: i16,
}

impl Track {
    /// The value a pointer at panel x stands for: the track's left end is 0,
    /// its right end 100, outside is clamped (a drag past the end).
    pub fn value_at(&self, x: i16) -> u32 {
        let w = i32::from(self.width.max(1));
        let rel = (i32::from(x) - i32::from(self.x)).clamp(0, w);
        ((rel * 100 + w / 2) / w) as u32
    }

    /// The x of the knob's centre for a value.
    pub fn x_of(&self, value: u32) -> i16 {
        let w = i32::from(self.width.max(0));
        (i32::from(self.x) + (w * value.min(100) as i32 + 50) / 100) as i16
    }
}

/// The track of a row in a panel `width` wide: from the label column to
/// before the percentage at the right.
pub fn track(label_x: i16, panel_width: i16, percent_width: i16, gap: i16) -> Track {
    let right = panel_width - 14 - percent_width - gap;
    Track {
        x: label_x,
        width: (right - label_x).max(20),
    }
}

/// Sends a moving value at most every [`SEND_EVERY`], and the final one
/// when asked to flush.
#[derive(Debug, Default)]
pub struct Debounce {
    sent_at: Option<Instant>,
    sent: Option<u32>,
    pending: Option<u32>,
}

impl Debounce {
    /// A new value. Returns the value to send now, if it is time.
    pub fn set(&mut self, value: u32, now: Instant) -> Option<u32> {
        if self.sent == Some(value) && self.pending.is_none() {
            return None;
        }
        if self
            .sent_at
            .is_none_or(|t| now.duration_since(t) >= SEND_EVERY)
        {
            self.sent_at = Some(now);
            self.sent = Some(value);
            self.pending = None;
            Some(value)
        } else {
            self.pending = (self.sent != Some(value)).then_some(value);
            None
        }
    }

    /// The value still waiting, when its time has come (or `force`).
    pub fn due(&mut self, now: Instant, force: bool) -> Option<u32> {
        let value = self.pending?;
        if force
            || self
                .sent_at
                .is_none_or(|t| now.duration_since(t) >= SEND_EVERY)
        {
            self.pending = None;
            self.sent = Some(value);
            self.sent_at = Some(now);
            Some(value)
        } else {
            None
        }
    }

    /// A value that could not go out (the last command still ran): it
    /// waits for the next turn.
    pub fn requeue(&mut self, value: u32, now: Instant) {
        self.pending = Some(value);
        self.sent = None;
        self.sent_at = Some(now);
    }

    /// True when a value went out within `within` of `now`: the source may
    /// not show it yet.
    pub fn recently(&self, now: Instant, within: Duration) -> bool {
        self.sent_at
            .is_some_and(|t| now.saturating_duration_since(t) < within)
    }

    /// When the waiting value becomes due.
    pub fn deadline(&self) -> Option<Instant> {
        self.pending?;
        Some(self.sent_at? + SEND_EVERY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_track_maps_pixels_to_percent_and_back() {
        let t = Track { x: 40, width: 200 };
        assert_eq!(t.value_at(40), 0);
        assert_eq!(t.value_at(240), 100);
        assert_eq!(t.value_at(140), 50);
        assert_eq!(t.value_at(-5), 0);
        assert_eq!(t.value_at(900), 100);
        assert_eq!(t.value_at(41), 1);
        for v in 0..=100 {
            assert_eq!(t.value_at(t.x_of(v)), v, "{v}");
        }
        let row = track(50, 340, 40, 9);
        assert_eq!(row.x, 50);
        assert_eq!(row.x + row.width, 340 - 14 - 40 - 9);
    }

    #[test]
    fn steps_stay_in_range() {
        let s = Slider::new(Kind::Volume, "", "", 99);
        assert_eq!(s.stepped(2), 100);
        assert_eq!(s.stepped(-200), 0);
        assert_eq!(Slider::new(Kind::Mic, "", "", 300).value, 100);
    }

    #[test]
    fn commands_follow_the_contract() {
        assert_eq!(
            command(&Kind::Mic, 40),
            Some((
                "niructl".into(),
                vec![
                    "audio".into(),
                    "mic-level".into(),
                    "set".into(),
                    "40".into()
                ]
            ))
        );
        assert_eq!(
            command(
                &Kind::Brightness {
                    display: Some("DP-1".into())
                },
                70
            )
            .unwrap()
            .1,
            ["brightness", "set", "70", "--display", "DP-1"]
        );
        assert_eq!(
            command(&Kind::Brightness { display: None }, 101).unwrap().1,
            ["brightness", "set", "100"]
        );
    }

    #[test]
    fn a_drag_sends_rarely_and_the_last_value_always() {
        let t0 = Instant::now();
        let mut d = Debounce::default();
        assert_eq!(d.set(10, t0), Some(10));
        assert_eq!(d.set(11, t0 + Duration::from_millis(10)), None);
        assert_eq!(d.set(12, t0 + Duration::from_millis(20)), None);
        assert_eq!(d.deadline(), Some(t0 + SEND_EVERY));
        assert_eq!(d.due(t0 + Duration::from_millis(30), false), None);
        assert_eq!(d.due(t0 + SEND_EVERY, false), Some(12));
        assert_eq!(d.deadline(), None);
        // The same value again sends nothing.
        assert_eq!(d.set(12, t0 + Duration::from_secs(1)), None);
        // Let go: the waiting value goes out at once.
        let t1 = t0 + Duration::from_secs(2);
        assert_eq!(d.set(20, t1), Some(20));
        assert_eq!(d.set(25, t1 + Duration::from_millis(5)), None);
        assert_eq!(d.due(t1 + Duration::from_millis(6), true), Some(25));
        assert_eq!(d.due(t1 + Duration::from_secs(1), true), None);
        assert!(d.recently(t1 + Duration::from_millis(100), SEND_EVERY));
        assert!(!d.recently(t1 + Duration::from_secs(5), SEND_EVERY));
        // A value that could not go out comes back one turn later.
        let t2 = t1 + Duration::from_secs(9);
        d.requeue(30, t2);
        assert_eq!(d.deadline(), Some(t2 + SEND_EVERY));
        assert_eq!(d.due(t2, false), None);
        assert_eq!(d.due(t2 + SEND_EVERY, false), Some(30));
    }
}
