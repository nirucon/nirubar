//! History graphs in panels: bars drawn with filled rectangles.
//!
//! A graph gets whole minutes (oldest first, the last one is now) and draws
//! the chosen range, 1 h, 6 h or 24 h, folded into buckets: the average of
//! a level (CPU, temperature, memory, charge), the sum of a volume (bytes
//! over the network). Nothing here runs unless a panel with a graph is
//! open.

/// The ranges a panel offers, Left and Right move between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Range {
    Hour,
    #[default]
    SixHours,
    Day,
}

impl Range {
    pub const ALL: [Range; 3] = [Range::Hour, Range::SixHours, Range::Day];

    pub fn minutes(self) -> usize {
        match self {
            Range::Hour => 60,
            Range::SixHours => 360,
            Range::Day => 1440,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Range::Hour => "1 h",
            Range::SixHours => "6 h",
            Range::Day => "24 h",
        }
    }

    /// The next range to the right (`delta` > 0) or left, round the end.
    pub fn step(self, delta: i32) -> Range {
        let i = Self::ALL.iter().position(|r| *r == self).unwrap_or(1) as i32;
        Self::ALL[(i + delta).rem_euclid(3) as usize]
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|r| *r == self).unwrap_or(1)
    }
}

/// What the numbers are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Percent,
    Celsius,
    /// Bytes in a bucket.
    Bytes,
}

/// How minutes fold into buckets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    /// The average of the minutes that have a value.
    Average,
    /// The sum (a volume such as bytes received).
    Sum,
}

/// The colour a series is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Filled bars in the accent colour.
    Primary,
    /// A thin mark at its height in the foreground colour (swap over
    /// memory), or, in a [`Shape::Mirror`] graph, the bars below the line.
    Secondary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Bars up from the bottom.
    Bars,
    /// The first series up from a middle line, the second down from it
    /// (received and sent).
    Mirror,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub label: String,
    pub role: Role,
    /// One value per minute, oldest first; `None` where nothing was sampled.
    pub minutes: Vec<Option<f32>>,
}

/// One graph in a panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Graph {
    pub title: String,
    pub unit: Unit,
    pub fold: Fold,
    pub shape: Shape,
    /// The top of the scale, or None to scale to the largest bucket.
    pub fixed_max: Option<f32>,
    pub series: Vec<Series>,
}

/// Buckets for a range: levels show finer detail than volumes, and a
/// volume over a day is one bar per hour.
pub fn buckets(range: Range, fold: Fold) -> usize {
    match (range, fold) {
        (Range::Hour, _) => 60,
        (Range::SixHours, Fold::Average) => 72,
        (Range::SixHours, Fold::Sum) => 24,
        (Range::Day, Fold::Average) => 96,
        (Range::Day, Fold::Sum) => 24,
    }
}

/// Fold the last `range` minutes of `minutes` into `n` buckets, oldest
/// first. A bucket without any value is `None` (a gap, not a zero).
pub fn fold(minutes: &[Option<f32>], range: usize, n: usize, how: Fold) -> Vec<Option<f32>> {
    let n = n.max(1);
    let start = minutes.len().saturating_sub(range);
    let recent = &minutes[start..];
    // Missing minutes at the old end (a fresh history) are gaps too.
    let pad = range.saturating_sub(recent.len());
    (0..n)
        .map(|b| {
            let from = b * range / n;
            let to = ((b + 1) * range / n).max(from + 1);
            let mut sum = 0.0f32;
            let mut count = 0u32;
            for m in from..to {
                if m < pad {
                    continue;
                }
                if let Some(Some(v)) = recent.get(m - pad) {
                    sum += *v;
                    count += 1;
                }
            }
            (count > 0).then(|| match how {
                Fold::Average => sum / count as f32,
                Fold::Sum => sum,
            })
        })
        .collect()
}

/// Smallest, largest and latest value of the minutes in a range.
pub fn stats(minutes: &[Option<f32>], range: usize) -> Option<(f32, f32, f32)> {
    let start = minutes.len().saturating_sub(range);
    let values: Vec<f32> = minutes[start..].iter().flatten().copied().collect();
    let now = *values.last()?;
    let min = values.iter().copied().fold(f32::INFINITY, f32::min);
    let max = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    Some((min, max, now))
}

/// The top of the scale: the fixed one, else the largest bucket rounded up
/// to a nice number (1, 2 or 5 times a power of ten), never zero.
pub fn scale_max(fixed: Option<f32>, buckets: &[Vec<Option<f32>>]) -> f32 {
    if let Some(f) = fixed {
        let top = buckets
            .iter()
            .flatten()
            .flatten()
            .copied()
            .fold(f, f32::max);
        return top.max(1.0);
    }
    let top = buckets
        .iter()
        .flatten()
        .flatten()
        .copied()
        .fold(0.0f32, f32::max);
    nice(top)
}

/// 1, 2 or 5 times a power of ten, at least `v` (and at least 1).
pub fn nice(v: f32) -> f32 {
    if !v.is_finite() || v <= 1.0 {
        return 1.0;
    }
    let p = 10f32.powf(v.log10().floor());
    for m in [1.0, 2.0, 5.0, 10.0] {
        if m * p >= v {
            return m * p;
        }
    }
    10.0 * p
}

/// Pixel height of a bar for `value` on a scale up to `max`, in a plot
/// `height` pixels tall. Any value above zero gets at least one pixel.
pub fn bar_height(value: f32, max: f32, height: i16) -> i16 {
    if value.is_nan() || value <= 0.0 || max <= 0.0 || height <= 0 {
        return 0;
    }
    let h = (value / max * f32::from(height)).round() as i16;
    h.clamp(1, height)
}

/// A value as people read it, with its unit.
pub fn format(unit: Unit, v: f32) -> String {
    match unit {
        Unit::Percent => format!("{}%", v.round() as i64),
        Unit::Celsius => format!("{}°C", v.round() as i64),
        Unit::Bytes => bytes(v as f64),
    }
}

/// 1.2 GB, 340 MB, 12 kB, 512 B.
pub fn bytes(v: f64) -> String {
    const UNITS: [&str; 5] = ["B", "kB", "MB", "GB", "TB"];
    let mut v = v.max(0.0);
    let mut i = 0;
    while v >= 1000.0 && i + 1 < UNITS.len() {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 || v >= 100.0 {
        format!("{} {}", v.round() as i64, UNITS[i])
    } else if v >= 10.0 {
        format!("{v:.0} {}", UNITS[i])
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

/// The labels under a graph: how long ago its left end is, its middle, and
/// now.
pub fn axis(range: Range) -> [&'static str; 3] {
    match range {
        Range::Hour => ["-60 min", "-30 min", "now"],
        Range::SixHours => ["-6 h", "-3 h", "now"],
        Range::Day => ["-24 h", "-12 h", "now"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_step_round() {
        assert_eq!(Range::Hour.step(-1), Range::Day);
        assert_eq!(Range::Day.step(1), Range::Hour);
        assert_eq!(Range::SixHours.step(1), Range::Day);
        assert_eq!(Range::default().minutes(), 360);
    }

    #[test]
    fn folding_averages_levels_and_sums_volumes() {
        let minutes: Vec<Option<f32>> = (0..120).map(|m| Some(m as f32)).collect();
        // The last hour, one bucket per minute.
        let f = fold(&minutes, 60, 60, Fold::Average);
        assert_eq!(f.len(), 60);
        assert_eq!(f[0], Some(60.0));
        assert_eq!(f[59], Some(119.0));
        // Four buckets of fifteen minutes.
        let f = fold(&minutes, 60, 4, Fold::Average);
        assert_eq!(f[0], Some((60..75).sum::<i32>() as f32 / 15.0));
        let s = fold(&minutes, 60, 4, Fold::Sum);
        assert_eq!(s[3], Some((105..120).sum::<i32>() as f32));
    }

    #[test]
    fn missing_minutes_are_gaps_not_zeros() {
        // Only ten minutes of history in a one-hour view.
        let minutes: Vec<Option<f32>> = vec![Some(50.0); 10];
        let f = fold(&minutes, 60, 6, Fold::Average);
        assert_eq!(f[..5], [None, None, None, None, None]);
        assert_eq!(f[5], Some(50.0));
        let mut holes = vec![Some(10.0); 60];
        for h in holes.iter_mut().take(30) {
            *h = None;
        }
        let f = fold(&holes, 60, 2, Fold::Sum);
        assert_eq!(f, vec![None, Some(300.0)]);
        assert_eq!(stats(&holes, 60), Some((10.0, 10.0, 10.0)));
        assert_eq!(stats(&[None, None], 60), None);
    }

    #[test]
    fn scales_are_round_and_bars_fit() {
        assert_eq!(nice(0.0), 1.0);
        assert_eq!(nice(7.0), 10.0);
        assert_eq!(nice(13.0), 20.0);
        assert_eq!(nice(420.0), 500.0);
        assert_eq!(nice(2_000_000.0), 2_000_000.0);
        assert_eq!(scale_max(Some(100.0), &[vec![Some(40.0)]]), 100.0);
        // A temperature over the fixed top raises it.
        assert_eq!(scale_max(Some(100.0), &[vec![Some(104.0)]]), 104.0);
        assert_eq!(
            scale_max(None, &[vec![Some(3.0), None], vec![Some(7.0)]]),
            10.0
        );
        assert_eq!(bar_height(50.0, 100.0, 60), 30);
        assert_eq!(bar_height(0.1, 100.0, 60), 1);
        assert_eq!(bar_height(0.0, 100.0, 60), 0);
        assert_eq!(bar_height(500.0, 100.0, 60), 60);
        assert_eq!(buckets(Range::Day, Fold::Sum), 24);
    }

    #[test]
    fn values_read_well() {
        assert_eq!(bytes(512.0), "512 B");
        assert_eq!(bytes(12_300.0), "12 kB");
        assert_eq!(bytes(1_234_567_890.0), "1.2 GB");
        assert_eq!(bytes(340_000_000.0), "340 MB");
        assert_eq!(format(Unit::Percent, 42.4), "42%");
        assert_eq!(format(Unit::Celsius, 61.6), "62°C");
    }
}
