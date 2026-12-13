//! The rows the bar adds to a module's panel between its status lines and
//! its actions: sliders (volume, microphone, brightness), the microphone's
//! live level, and the history graphs. Built only when a panel opens.

use crate::graph::{Fold, Graph, Role, Series, Shape, Unit};
use crate::history::{History, Metric};
use crate::popup::Widget;
use crate::slider::{Kind, Slider};

/// What the builders need from the bar.
pub struct Ctx<'a> {
    pub history: Option<&'a History>,
    /// `[brightness] device` and `dim_below_floor`.
    pub brightness_device: &'a str,
    pub dim_below_floor: bool,
    /// Whether a level meter can run (`pw-record` or a fixture).
    pub meter: bool,
}

fn icon(c: char) -> String {
    crate::nf::usable(c).map(String::from).unwrap_or_default()
}

/// The output volume now: PipeWire's view, else `wpctl`/`amixer`.
fn volume() -> Option<u32> {
    if let Some(hub) = crate::privacy::Hub::current() {
        let s = hub.snapshot();
        if !s.audio_missing {
            if let Some(level) = s.sink {
                return Some(level.percent);
            }
        }
    }
    crate::av::Volume::read().map(|v| v.percent)
}

/// The input gain now, or None without an input.
fn mic() -> Option<u32> {
    if let Some(hub) = crate::privacy::Hub::current() {
        let s = hub.snapshot();
        if !s.audio_missing {
            return match s.source {
                Some(crate::privacy::Source::Ready(level)) => Some(level.percent),
                _ => None,
            };
        }
    }
    match crate::microphone::query() {
        crate::microphone::Snapshot::Ready { percent, .. } => Some(percent),
        _ => None,
    }
}

/// A slider's value from its source, read cheaply while its panel is open
/// (PipeWire's snapshot, the backlight in sysfs). DDC displays are never
/// asked again: that is slow.
pub fn current(kind: &Kind, ctx: &Ctx) -> Option<u32> {
    match kind {
        Kind::Volume => crate::privacy::Hub::current()
            .map(|h| h.snapshot())
            .filter(|s| !s.audio_missing)
            .and_then(|s| s.sink.map(|l| l.percent)),
        Kind::Mic => crate::privacy::Hub::current()
            .map(|h| h.snapshot())
            .filter(|s| !s.audio_missing)
            .and_then(|s| match s.source {
                Some(crate::privacy::Source::Ready(level)) => Some(level.percent),
                _ => None,
            }),
        Kind::Brightness { display: None } => {
            crate::status::backlight_percent(ctx.brightness_device, ctx.dim_below_floor)
        }
        Kind::Brightness { .. } => None,
    }
}

/// One display of `niructl brightness list --json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Display {
    pub name: String,
    pub kind: String,
    pub percent: u32,
    pub label: String,
}

pub fn parse_displays(value: &serde_json::Value) -> Vec<Display> {
    value
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|r| {
                    Some(Display {
                        name: r.get("name")?.as_str()?.to_string(),
                        kind: r
                            .get("kind")
                            .and_then(|k| k.as_str())
                            .unwrap_or("backlight")
                            .to_string(),
                        percent: r.get("percent")?.as_u64()?.min(100) as u32,
                        label: r
                            .get("label")
                            .and_then(|l| l.as_str())
                            .unwrap_or("")
                            .to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Brightness sliders: one per display when NIRUWM lists them (a built-in
/// panel and DDC monitors), else the built-in backlight alone.
fn brightness(ctx: &Ctx) -> Vec<Widget> {
    let glyph = icon(crate::nf::BRIGHTNESS_HIGH);
    let listed = crate::wmstate::niructl_json(&["brightness", "list", "--json"])
        .map(|v| parse_displays(&v))
        .unwrap_or_default();
    if !listed.is_empty() {
        let several = listed.len() > 1;
        return listed
            .into_iter()
            .map(|d| {
                let label: String = if d.label.is_empty() {
                    &d.name
                } else {
                    &d.label
                }
                .chars()
                .take(14)
                .collect();
                Widget::Slider(Slider::new(
                    Kind::Brightness {
                        display: several.then(|| d.name.clone()),
                    },
                    glyph.clone(),
                    if several { label } else { String::new() },
                    d.percent,
                ))
            })
            .collect();
    }
    crate::status::backlight_percent(ctx.brightness_device, ctx.dim_below_floor)
        .map(|p| {
            vec![Widget::Slider(Slider::new(
                Kind::Brightness { display: None },
                glyph,
                "",
                p,
            ))]
        })
        .unwrap_or_default()
}

fn series(h: &History, metric: Metric, label: &str, role: Role) -> Series {
    Series {
        label: label.into(),
        role,
        minutes: h.series(metric),
    }
}

/// The battery's charge: the history's minutes, with the battery history
/// file's ten-minute samples filling minutes the bar did not sample.
fn battery_minutes(h: &History) -> Vec<Option<f32>> {
    let mut minutes = h.series(Metric::Battery);
    let now = crate::history::unix_now();
    if minutes.len() < crate::history::DAY {
        let missing = crate::history::DAY - minutes.len();
        minutes.splice(0..0, std::iter::repeat_n(None, missing));
    }
    let samples = crate::battery_history::load(&crate::battery_history::path(), now);
    fill_from_samples(&mut minutes, &samples, now);
    minutes
}

/// Put ten-minute samples into empty minutes (each held up to ten minutes).
pub fn fill_from_samples(minutes: &mut [Option<f32>], samples: &[(i64, u8)], now: i64) {
    let n = minutes.len() as i64;
    let this = now / 60;
    for (at, pct) in samples {
        let ago = this - at / 60;
        for hold in 0..10 {
            let m = ago - hold;
            if m < 0 || m >= n {
                continue;
            }
            let i = (n - 1 - m) as usize;
            if minutes[i].is_none() {
                minutes[i] = Some(f32::from(*pct));
            }
        }
    }
}

fn graphs(name: &str, history: Option<&History>) -> Vec<Widget> {
    let mut out = Vec::new();
    // The battery has its own ten-minute file even without the history.
    if name == "battery" && history.is_none() && crate::status::battery().is_some() {
        let mut minutes = vec![None; crate::history::DAY];
        let now = crate::history::unix_now();
        let samples = crate::battery_history::load(&crate::battery_history::path(), now);
        fill_from_samples(&mut minutes, &samples, now);
        out.extend(charge(minutes));
    }
    let Some(h) = history else {
        return with_ranges(out);
    };
    match name {
        "pulse" => {
            if h.has(Metric::Cpu) {
                let mut cpu = vec![series(h, Metric::Cpu, "CPU", Role::Primary)];
                let mut title = "CPU".to_string();
                let temp = series(h, Metric::Temp, "°C", Role::Secondary);
                if let Some(now) = temp.minutes.iter().rev().flatten().next() {
                    title = format!("CPU, {} (marks)", crate::graph::format(Unit::Celsius, *now));
                    cpu.push(temp);
                }
                out.push(Widget::Graph(Graph {
                    title,
                    unit: Unit::Percent,
                    fold: Fold::Average,
                    shape: Shape::Bars,
                    fixed_max: Some(100.0),
                    series: cpu,
                }));
            }
            out.extend(memory(h));
        }
        "uptime" => out.extend(memory(h)),
        "network" => {
            if h.has(Metric::Down) {
                out.push(Widget::Graph(Graph {
                    title: "Network ↓ ↑".into(),
                    unit: Unit::Bytes,
                    fold: Fold::Sum,
                    shape: Shape::Mirror,
                    fixed_max: None,
                    series: vec![
                        series(h, Metric::Down, "received", Role::Primary),
                        series(h, Metric::Up, "sent", Role::Secondary),
                    ],
                }));
                let (rx, tx) = h.today_total();
                out.push(Widget::Note(format!(
                    "today ↓ {}  ↑ {}",
                    crate::graph::bytes(rx as f64),
                    crate::graph::bytes(tx as f64)
                )));
                for (iface, (rx, tx)) in h.today().iter().take(4) {
                    let note =
                        if crate::history::counted(iface) == crate::history::Counted::Tailscale {
                            format!(
                                "  {iface} ↓ {}  ↑ {} (not in the total)",
                                crate::graph::bytes(*rx as f64),
                                crate::graph::bytes(*tx as f64)
                            )
                        } else {
                            format!(
                                "  {iface} ↓ {}  ↑ {}",
                                crate::graph::bytes(*rx as f64),
                                crate::graph::bytes(*tx as f64)
                            )
                        };
                    out.push(Widget::Note(note));
                }
            }
        }
        "battery" if crate::status::battery().is_some() => out.extend(charge(battery_minutes(h))),
        _ => {}
    }
    with_ranges(out)
}

fn with_ranges(mut out: Vec<Widget>) -> Vec<Widget> {
    if out.iter().any(|w| matches!(w, Widget::Graph(_))) {
        out.insert(0, Widget::Ranges);
    }
    out
}

fn charge(minutes: Vec<Option<f32>>) -> Option<Widget> {
    minutes.iter().any(Option::is_some).then(|| {
        Widget::Graph(Graph {
            title: "Charge".into(),
            unit: Unit::Percent,
            fold: Fold::Average,
            shape: Shape::Bars,
            fixed_max: Some(100.0),
            series: vec![Series {
                label: "charge".into(),
                role: Role::Primary,
                minutes,
            }],
        })
    })
}

fn memory(h: &History) -> Vec<Widget> {
    if !h.has(Metric::Ram) {
        return Vec::new();
    }
    let mut s = vec![series(h, Metric::Ram, "RAM", Role::Primary)];
    let mut title = "Memory".to_string();
    if h.has(Metric::Swap) {
        s.push(series(h, Metric::Swap, "swap", Role::Secondary));
        title = "Memory (swap marks)".into();
    }
    vec![Widget::Graph(Graph {
        title,
        unit: Unit::Percent,
        fold: Fold::Average,
        shape: Shape::Bars,
        fixed_max: Some(100.0),
        series: s,
    })]
}

/// The extra rows of a module's panel, by module name.
pub fn for_module(name: &str, ctx: &Ctx) -> Vec<Widget> {
    match name {
        "volume" => volume()
            .map(|v| {
                vec![Widget::Slider(Slider::new(
                    Kind::Volume,
                    icon(crate::nf::VOLUME_HIGH),
                    if crate::nf::usable(crate::nf::VOLUME_HIGH).is_some() {
                        ""
                    } else {
                        "Vol"
                    },
                    v,
                ))]
            })
            .unwrap_or_default(),
        "microphone" => {
            let Some(v) = mic() else {
                return Vec::new();
            };
            let glyph = icon(crate::nf::MIC);
            let plain = glyph.is_empty();
            let mut rows = vec![Widget::Slider(Slider::new(
                Kind::Mic,
                glyph,
                if plain { "Gain" } else { "" },
                v,
            ))];
            if ctx.meter {
                rows.push(Widget::Meter {
                    icon: icon(crate::nf::VU_METER),
                    label: if crate::nf::usable(crate::nf::VU_METER).is_some() {
                        String::new()
                    } else {
                        "Level".into()
                    },
                    level: 0.0,
                });
            }
            rows
        }
        "brightness" => brightness(ctx),
        _ => graphs(name, ctx.history),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_parse_from_the_contract() {
        let v: serde_json::Value = serde_json::from_str(
            r#"[{"name":"eDP-1","kind":"backlight","percent":40,"label":"Built-in"},{"name":"DP-2","kind":"ddc","percent":130,"label":"DELL U2720Q"},{"kind":"ddc"}]"#,
        )
        .unwrap();
        let d = parse_displays(&v);
        assert_eq!(d.len(), 2);
        assert_eq!(d[1].percent, 100);
        assert_eq!(d[1].kind, "ddc");
        assert_eq!(d[0].label, "Built-in");
    }

    #[test]
    fn battery_samples_fill_only_empty_minutes() {
        let now = 1_000_000 * 60;
        let mut m = vec![None; 30];
        m[29] = Some(80.0);
        // A sample 20 minutes ago holds for ten minutes.
        fill_from_samples(&mut m, &[(now - 20 * 60, 50), (now, 99)], now);
        assert_eq!(m[29], Some(80.0));
        assert_eq!(m[9], Some(50.0));
        assert_eq!(m[18], Some(50.0));
        assert_eq!(m[19], None);
        assert_eq!(m[8], None);
        assert_eq!(m[28], None);
    }

    #[test]
    fn graphs_come_with_a_range_row() {
        let mut h = History::new(24);
        h.demo(crate::history::unix_now());
        let w = graphs("pulse", Some(&h));
        assert_eq!(w[0], Widget::Ranges);
        assert_eq!(
            w.iter().filter(|w| matches!(w, Widget::Graph(_))).count(),
            2
        );
        let n = graphs("network", Some(&h));
        assert!(n
            .iter()
            .any(|w| matches!(w, Widget::Note(t) if t.contains("not in the total"))));
        assert!(graphs("clock", Some(&h)).is_empty());
        assert!(graphs("network", Some(&History::new(1))).is_empty());
        assert!(graphs("pulse", None).is_empty());
    }
}
