//! A day of history for the panel graphs: CPU, temperature, memory and
//! swap, battery charge, and the bytes the network moved.
//!
//! One sample a minute, taken by the bar's own event loop when the minute
//! turns (no thread, no timer of its own: the loop already wakes for the
//! clock), from `/proc` and `/sys` only. Each metric is a ring of 1440
//! small numbers (a byte for a level, four for kilobytes a minute), about
//! 25 kB in all. A state file under `~/.local/state/nirubar/` keeps the
//! rings across a bar restart; it is written every 15 minutes and when the
//! bar exits, never on every sample.
//!
//! Network: every interface except loopback and virtual ones (docker, veth,
//! bridges, tun/tap, WireGuard, VM networks) counts toward the totals.
//! Tailscale is counted separately and never in the totals: its traffic
//! also crosses the physical interface, and adding it would count it twice.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Minutes in a day: the most a ring holds.
pub const DAY: usize = 1440;
const SAVE_EVERY: Duration = Duration::from_secs(15 * 60);
const MAGIC: &[u8; 4] = b"NBH1";
const NONE8: u8 = u8::MAX;
const NONE32: u32 = u32::MAX;

/// A fixed ring of the last `cap` values, oldest overwritten first.
#[derive(Clone, Debug)]
pub struct Ring<T: Copy> {
    buf: Vec<T>,
    /// Where the next value goes.
    head: usize,
    len: usize,
}

impl<T: Copy> Ring<T> {
    pub fn new(cap: usize, fill: T) -> Self {
        Self {
            buf: vec![fill; cap.max(1)],
            head: 0,
            len: 0,
        }
    }

    pub fn push(&mut self, v: T) {
        let cap = self.buf.len();
        self.buf[self.head] = v;
        self.head = (self.head + 1) % cap;
        self.len = (self.len + 1).min(cap);
    }

    pub fn len(&self) -> usize {
        self.len
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The values, oldest first.
    pub fn ordered(&self) -> Vec<T> {
        let cap = self.buf.len();
        let start = (self.head + cap - self.len) % cap;
        (0..self.len).map(|i| self.buf[(start + i) % cap]).collect()
    }
}

/// The metrics a ring holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    Cpu,
    Temp,
    Ram,
    Swap,
    Battery,
    /// Kilobytes received, all counted interfaces.
    Down,
    Up,
    /// Kilobytes over Tailscale (not in Down/Up).
    TailDown,
    TailUp,
}

/// Raw counters kept between samples.
#[derive(Clone, Debug, Default)]
struct Previous {
    cpu: Option<crate::pulse::CpuCounters>,
    net: BTreeMap<String, (u64, u64)>,
}

/// Bytes an interface moved today: received, sent.
pub type Totals = BTreeMap<String, (u64, u64)>;

pub struct History {
    keep: usize,
    /// Unix minute of the newest sample.
    last: Option<i64>,
    cpu: Ring<u8>,
    temp: Ring<u8>,
    ram: Ring<u8>,
    swap: Ring<u8>,
    battery: Ring<u8>,
    down: Ring<u32>,
    up: Ring<u32>,
    tail_down: Ring<u32>,
    tail_up: Ring<u32>,
    previous: Previous,
    /// Local day number of `today`.
    day: i32,
    today: Totals,
    saved_at: Instant,
    dirty: bool,
    path: Option<PathBuf>,
}

/// What an interface counts toward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counted {
    Yes,
    Tailscale,
    No,
}

pub fn counted(iface: &str) -> Counted {
    const VIRTUAL: [&str; 13] = [
        "lo", "docker", "veth", "br-", "virbr", "vnet", "tun", "tap", "wg", "vmnet", "vboxnet",
        "zt", "lxc",
    ];
    if iface.starts_with("tailscale") {
        return Counted::Tailscale;
    }
    if iface == "lo" || VIRTUAL.iter().any(|p| *p != "lo" && iface.starts_with(p)) {
        return Counted::No;
    }
    Counted::Yes
}

/// `/proc/net/dev`: interface, received bytes, sent bytes.
pub fn parse_net_dev(text: &str) -> Vec<(String, u64, u64)> {
    text.lines()
        .skip(2)
        .filter_map(|line| {
            let (name, rest) = line.split_once(':')?;
            let f: Vec<u64> = rest
                .split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect();
            Some((name.trim().to_string(), *f.first()?, *f.get(8)?))
        })
        .collect()
}

/// RAM in use and swap in use, in percent, from `/proc/meminfo`.
pub fn parse_meminfo(text: &str) -> (Option<u8>, Option<u8>) {
    let mut v = BTreeMap::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        if let (Some(k), Some(n)) = (parts.next(), parts.next()) {
            if let Ok(n) = n.parse::<u64>() {
                v.insert(k.trim_end_matches(':').to_string(), n);
            }
        }
    }
    let pct = |used: u64, total: u64| ((used * 100 + total / 2) / total).min(100) as u8;
    let ram = match (v.get("MemTotal"), v.get("MemAvailable")) {
        (Some(&t), Some(&a)) if t > 0 => Some(pct(t.saturating_sub(a), t)),
        _ => None,
    };
    let swap = match (v.get("SwapTotal"), v.get("SwapFree")) {
        (Some(&t), Some(&f)) if t > 0 => Some(pct(t.saturating_sub(f), t)),
        _ => None,
    };
    (ram, swap)
}

fn local_day(unix: i64) -> i32 {
    use chrono::{Datelike, TimeZone};
    chrono::Local
        .timestamp_opt(unix, 0)
        .single()
        .map(|t| t.date_naive().num_days_from_ce())
        .unwrap_or(0)
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// `$XDG_STATE_HOME/nirubar/history`.
pub fn path() -> PathBuf {
    crate::module::state_dir("nirubar/history")
}

impl History {
    /// An empty history keeping `hours` (1..=24).
    pub fn new(hours: u32) -> Self {
        let keep = (hours.clamp(1, 24) as usize) * 60;
        Self {
            keep,
            last: None,
            cpu: Ring::new(keep, NONE8),
            temp: Ring::new(keep, NONE8),
            ram: Ring::new(keep, NONE8),
            swap: Ring::new(keep, NONE8),
            battery: Ring::new(keep, NONE8),
            down: Ring::new(keep, NONE32),
            up: Ring::new(keep, NONE32),
            tail_down: Ring::new(keep, NONE32),
            tail_up: Ring::new(keep, NONE32),
            previous: Previous::default(),
            day: 0,
            today: Totals::new(),
            saved_at: Instant::now(),
            dirty: false,
            path: None,
        }
    }

    /// The history of this machine: the state file when it is recent, then
    /// a first reading of the counters so the first sample is a real one.
    pub fn start(hours: u32) -> Self {
        let mut h = Self::new(hours);
        let file = path();
        if let Ok(bytes) = std::fs::read(&file) {
            if let Some(loaded) = Self::decode(&bytes, hours) {
                h = loaded;
            }
        }
        h.path = Some(file);
        if std::env::var_os("NIRUBAR_HISTORY_DEMO").is_some() {
            h.demo(unix_now());
            h.path = None;
        }
        h.previous = read_previous();
        h
    }

    /// When the next sample is due: just after the next minute turns.
    pub fn next_due(&self) -> Instant {
        Instant::now() + crate::module::until_next_minute() + Duration::from_millis(200)
    }

    /// True when the minute of `now` has no sample yet.
    pub fn due(&self, now: i64) -> bool {
        self.last.is_none_or(|l| now / 60 > l)
    }

    /// Take this minute's sample from /proc and /sys, and save now and then.
    pub fn tick(&mut self, now: i64) {
        if !self.due(now) {
            return;
        }
        let current = read_previous();
        let cpu = match (&self.previous.cpu, &current.cpu) {
            (Some(p), Some(c)) => Some(c.percentage_since(p)),
            _ => None,
        };
        let (ram, swap) = std::fs::read_to_string("/proc/meminfo")
            .map(|t| parse_meminfo(&t))
            .unwrap_or((None, None));
        let sample = Sample {
            cpu,
            temp: crate::pulse::cpu_temperature(),
            ram,
            swap,
            battery: crate::status::battery().map(|b| b.percent.min(100)),
            net: net_deltas(&self.previous.net, &current.net),
        };
        self.previous = current;
        self.record(now, &sample);
        if self.saved_at.elapsed() >= SAVE_EVERY {
            self.save();
        }
    }

    /// Add one sample for the minute of `now`, with gaps for the minutes
    /// the bar did not run (a suspend, a restart).
    pub fn record(&mut self, now: i64, s: &Sample) {
        let minute = now / 60;
        if let Some(last) = self.last {
            if minute <= last {
                return;
            }
            let gap = ((minute - last - 1) as usize).min(self.keep);
            for _ in 0..gap {
                self.push_none();
            }
        }
        self.last = Some(minute);
        let b = |v: Option<u8>| v.unwrap_or(NONE8);
        let kb = |v: u64| ((v / 1024).min(u64::from(NONE32 - 1))) as u32;
        self.cpu.push(b(s.cpu.map(|v| v.min(100))));
        self.temp.push(b(s.temp.map(|v| v.min(254))));
        self.ram.push(b(s.ram));
        self.swap.push(b(s.swap));
        self.battery.push(b(s.battery));
        let day = local_day(now);
        if day != self.day {
            self.day = day;
            self.today.clear();
        }
        let (mut down, mut up, mut tdown, mut tup) = (0u64, 0u64, 0u64, 0u64);
        for (iface, rx, tx) in &s.net {
            match counted(iface) {
                Counted::Yes => {
                    down += rx;
                    up += tx;
                }
                Counted::Tailscale => {
                    tdown += rx;
                    tup += tx;
                }
                Counted::No => continue,
            }
            let t = self.today.entry(iface.clone()).or_insert((0, 0));
            t.0 += rx;
            t.1 += tx;
        }
        self.down.push(kb(down));
        self.up.push(kb(up));
        self.tail_down.push(kb(tdown));
        self.tail_up.push(kb(tup));
        self.dirty = true;
    }

    fn push_none(&mut self) {
        for r in [
            &mut self.cpu,
            &mut self.temp,
            &mut self.ram,
            &mut self.swap,
            &mut self.battery,
        ] {
            r.push(NONE8);
        }
        for r in [
            &mut self.down,
            &mut self.up,
            &mut self.tail_down,
            &mut self.tail_up,
        ] {
            r.push(NONE32);
        }
    }

    /// One metric, oldest minute first, ending at the newest sample. Bytes
    /// for the network metrics, the plain number for the others.
    pub fn series(&self, metric: Metric) -> Vec<Option<f32>> {
        let small = |r: &Ring<u8>| {
            r.ordered()
                .into_iter()
                .map(|v| (v != NONE8).then_some(f32::from(v)))
                .collect()
        };
        let big = |r: &Ring<u32>| {
            r.ordered()
                .into_iter()
                .map(|v| (v != NONE32).then_some(v as f32 * 1024.0))
                .collect()
        };
        let mut out: Vec<Option<f32>> = match metric {
            Metric::Cpu => small(&self.cpu),
            Metric::Temp => small(&self.temp),
            Metric::Ram => small(&self.ram),
            Metric::Swap => small(&self.swap),
            Metric::Battery => small(&self.battery),
            Metric::Down => big(&self.down),
            Metric::Up => big(&self.up),
            Metric::TailDown => big(&self.tail_down),
            Metric::TailUp => big(&self.tail_up),
        };
        // The history ends at the last sample; minutes since then (the bar
        // was asleep) are gaps up to now.
        if let Some(last) = self.last {
            let behind = ((unix_now() / 60 - last).max(0) as usize).min(self.keep);
            out.extend(std::iter::repeat_n(None, behind));
            if out.len() > self.keep {
                out.drain(..out.len() - self.keep);
            }
        }
        out
    }

    /// True when a metric has at least one sample.
    pub fn has(&self, metric: Metric) -> bool {
        self.series(metric).iter().any(Option::is_some)
    }

    /// Bytes each counted interface (and Tailscale) moved today.
    pub fn today(&self) -> &Totals {
        &self.today
    }

    /// Received and sent today over the counted interfaces (no Tailscale).
    pub fn today_total(&self) -> (u64, u64) {
        self.today
            .iter()
            .filter(|(i, _)| counted(i) == Counted::Yes)
            .fold((0, 0), |a, (_, (r, t))| (a.0 + r, a.1 + t))
    }

    /// Write the state file when something changed since the last write.
    pub fn save(&mut self) {
        self.saved_at = Instant::now();
        if !self.dirty {
            return;
        }
        let Some(path) = self.path.clone() else {
            return;
        };
        if let Err(e) = write_atomic(&path, &self.encode()) {
            eprintln!("nirubar: cannot write the history: {e}");
        }
        self.dirty = false;
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.keep * 25 + 256);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&(self.keep as u32).to_le_bytes());
        out.extend_from_slice(&self.last.unwrap_or(-1).to_le_bytes());
        out.extend_from_slice(&(self.cpu.len() as u32).to_le_bytes());
        for r in [&self.cpu, &self.temp, &self.ram, &self.swap, &self.battery] {
            out.extend(r.ordered());
        }
        for r in [&self.down, &self.up, &self.tail_down, &self.tail_up] {
            for v in r.ordered() {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out.extend_from_slice(&self.day.to_le_bytes());
        out.extend_from_slice(&(self.today.len() as u32).to_le_bytes());
        for (name, (rx, tx)) in &self.today {
            let name = name.as_bytes();
            out.push(name.len().min(255) as u8);
            out.extend_from_slice(&name[..name.len().min(255)]);
            out.extend_from_slice(&rx.to_le_bytes());
            out.extend_from_slice(&tx.to_le_bytes());
        }
        out
    }

    /// Read a state file; None when it is damaged or from another format.
    pub fn decode(bytes: &[u8], hours: u32) -> Option<Self> {
        let mut r = Reader { bytes, at: 0 };
        if r.take(4)? != MAGIC {
            return None;
        }
        let _kept = r.u32()?;
        let last = r.i64()?;
        let len = r.u32()? as usize;
        if len > DAY {
            return None;
        }
        let mut h = Self::new(hours);
        let small: Vec<Vec<u8>> = (0..5)
            .map(|_| r.take(len).map(<[u8]>::to_vec))
            .collect::<Option<_>>()?;
        let mut big: Vec<Vec<u32>> = Vec::new();
        for _ in 0..4 {
            big.push((0..len).map(|_| r.u32()).collect::<Option<_>>()?);
        }
        for (ring, values) in [
            &mut h.cpu,
            &mut h.temp,
            &mut h.ram,
            &mut h.swap,
            &mut h.battery,
        ]
        .into_iter()
        .zip(&small)
        {
            values.iter().for_each(|v| ring.push(*v));
        }
        for (ring, values) in [&mut h.down, &mut h.up, &mut h.tail_down, &mut h.tail_up]
            .into_iter()
            .zip(&big)
        {
            values.iter().for_each(|v| ring.push(*v));
        }
        h.last = (last >= 0 && len > 0).then_some(last);
        h.day = r.i32()?;
        let n = r.u32()? as usize;
        for _ in 0..n.min(256) {
            let l = r.take(1)?[0] as usize;
            let name = String::from_utf8(r.take(l)?.to_vec()).ok()?;
            let rx = r.u64()?;
            let tx = r.u64()?;
            h.today.insert(name, (rx, tx));
        }
        if h.day != local_day(unix_now()) {
            h.today.clear();
        }
        Some(h)
    }

    /// Made-up waves for screenshots and tests (`NIRUBAR_HISTORY_DEMO`).
    pub fn demo(&mut self, now: i64) {
        let start = now - (self.keep as i64 - 1) * 60;
        self.last = None;
        for i in 0..self.keep as i64 {
            let t = i as f32;
            let wave = |period: f32, phase: f32| ((t / period + phase).sin() + 1.0) / 2.0;
            let busy = (i % 240) > 200;
            let sample = Sample {
                cpu: Some((8.0 + 30.0 * wave(37.0, 0.0) + if busy { 45.0 } else { 0.0 }) as u8),
                temp: Some((42.0 + 20.0 * wave(37.0, 0.3) + if busy { 15.0 } else { 0.0 }) as u8),
                ram: Some((38.0 + 20.0 * wave(300.0, 1.0)) as u8),
                swap: Some((2.0 + 6.0 * wave(500.0, 2.0)) as u8),
                battery: Some((100.0 - (i % 480) as f32 / 6.0).clamp(5.0, 100.0) as u8),
                net: vec![
                    (
                        "wlan0".into(),
                        (3_000_000.0 * wave(23.0, 0.0) * wave(170.0, 1.0)) as u64,
                        (400_000.0 * wave(31.0, 1.0)) as u64,
                    ),
                    (
                        "tailscale0".into(),
                        (200_000.0 * wave(50.0, 0.5)) as u64,
                        (90_000.0 * wave(70.0, 0.1)) as u64,
                    ),
                ],
            };
            self.record(start + i * 60, &sample);
        }
    }
}

/// One minute's readings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub cpu: Option<u8>,
    pub temp: Option<u8>,
    pub ram: Option<u8>,
    pub swap: Option<u8>,
    pub battery: Option<u8>,
    /// Interface, bytes received and sent during the minute.
    pub net: Vec<(String, u64, u64)>,
}

fn read_previous() -> Previous {
    let net = std::fs::read_to_string("/proc/net/dev")
        .map(|t| {
            parse_net_dev(&t)
                .into_iter()
                .filter(|(i, _, _)| counted(i) != Counted::No)
                .map(|(i, rx, tx)| (i, (rx, tx)))
                .collect()
        })
        .unwrap_or_default();
    Previous {
        cpu: crate::pulse::CpuCounters::read(),
        net,
    }
}

/// Bytes each interface moved since the previous reading. A counter that
/// went backwards (the interface came back) starts again from zero; a new
/// interface counts from its next reading.
fn net_deltas(
    previous: &BTreeMap<String, (u64, u64)>,
    current: &BTreeMap<String, (u64, u64)>,
) -> Vec<(String, u64, u64)> {
    current
        .iter()
        .filter_map(|(iface, (rx, tx))| {
            let (prx, ptx) = previous.get(iface)?;
            let d = |now: u64, before: u64| if now >= before { now - before } else { now };
            Some((iface.clone(), d(*rx, *prx), d(*tx, *ptx)))
        })
        .collect()
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.bytes.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(s)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn i32(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn i64(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_keeps_the_newest_in_order() {
        let mut r = Ring::new(3, 0u8);
        assert!(r.ordered().is_empty());
        r.push(1);
        r.push(2);
        assert_eq!(r.ordered(), [1, 2]);
        r.push(3);
        r.push(4);
        assert_eq!(r.ordered(), [2, 3, 4]);
        assert_eq!(r.len(), 3);
    }

    #[test]
    fn a_day_is_small() {
        let h = History::new(24);
        let bytes = 5 * h.cpu.buf.len() + 4 * 4 * h.down.buf.len();
        assert!(bytes <= 30 * 1024, "{bytes}");
    }

    fn sample(cpu: u8, rx: u64) -> Sample {
        Sample {
            cpu: Some(cpu),
            ram: Some(40),
            net: vec![
                ("wlp2s0".into(), rx, rx / 10),
                ("tailscale0".into(), 1000, 1000),
                ("docker0".into(), 99_999, 99_999),
            ],
            ..Sample::default()
        }
    }

    #[test]
    fn minutes_without_the_bar_are_gaps() {
        let mut h = History::new(1);
        let t: i64 = 1_800_000_000;
        h.record(t, &sample(10, 2048));
        h.record(t + 30, &sample(99, 0)); // same minute: ignored
        h.record(t + 3 * 60, &sample(30, 4096));
        let cpu: Vec<Option<u8>> = h
            .cpu
            .ordered()
            .into_iter()
            .map(|v| (v != NONE8).then_some(v))
            .collect();
        assert_eq!(cpu, [Some(10), None, None, Some(30)]);
        // A gap longer than the ring wipes it, never more.
        h.record(t + 10 * 3600, &sample(50, 0));
        assert_eq!(h.cpu.len(), 60);
        assert_eq!(*h.cpu.ordered().last().unwrap(), 50);
        assert_eq!(h.cpu.ordered()[58], NONE8);
    }

    #[test]
    fn network_counts_physical_and_tailscale_apart() {
        assert_eq!(counted("enp3s0"), Counted::Yes);
        assert_eq!(counted("wlan0"), Counted::Yes);
        assert_eq!(counted("tailscale0"), Counted::Tailscale);
        for v in [
            "lo", "docker0", "veth12ab", "br-1234", "virbr0", "tun0", "wg0",
        ] {
            assert_eq!(counted(v), Counted::No, "{v}");
        }
        let mut h = History::new(24);
        let t = 1_800_000_000;
        h.record(t, &sample(1, 10 * 1024));
        h.record(t + 60, &sample(1, 20 * 1024));
        assert_eq!(h.today_total(), (30 * 1024, 3 * 1024));
        assert_eq!(h.today()["tailscale0"], (2000, 2000));
        assert!(!h.today().contains_key("docker0"));
        assert_eq!(h.down.ordered(), [10, 20]);
        assert_eq!(h.tail_down.ordered(), [0, 0]);
        let prev: BTreeMap<String, (u64, u64)> =
            [("a".to_string(), (100, 50)), ("b".to_string(), (500, 500))].into();
        let cur: BTreeMap<String, (u64, u64)> = [
            ("a".to_string(), (160, 55)),
            ("b".to_string(), (20, 30)),
            ("c".to_string(), (9, 9)),
        ]
        .into();
        assert_eq!(
            net_deltas(&prev, &cur),
            [("a".to_string(), 60, 5), ("b".to_string(), 20, 30)]
        );
    }

    #[test]
    fn proc_files_parse() {
        let dev = "Inter-|   Receive |  Transmit\n face |bytes packets\n    lo: 100 1 0 0 0 0 0 0 100 1 0 0 0 0 0 0\n  eth0: 5000 10 0 0 0 0 0 0 700 5 0 0 0 0 0 0\n";
        assert_eq!(
            parse_net_dev(dev),
            [("lo".into(), 100, 100), ("eth0".into(), 5000, 700)]
        );
        let mem = "MemTotal: 1000 kB\nMemFree: 100 kB\nMemAvailable: 400 kB\nSwapTotal: 200 kB\nSwapFree: 150 kB\n";
        assert_eq!(parse_meminfo(mem), (Some(60), Some(25)));
        assert_eq!(
            parse_meminfo(
                "MemTotal: 1000 kB\nMemAvailable: 1000 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n"
            ),
            (Some(0), None)
        );
    }

    #[test]
    fn the_state_file_round_trips_and_rejects_junk() {
        let mut h = History::new(24);
        let now = unix_now() / 60 * 60;
        h.record(now - 120, &sample(10, 1024));
        h.record(now - 60, &sample(20, 2048));
        let bytes = h.encode();
        let back = History::decode(&bytes, 24).expect("decodes");
        assert_eq!(back.cpu.ordered(), h.cpu.ordered());
        assert_eq!(back.down.ordered(), h.down.ordered());
        assert_eq!(back.last, h.last);
        assert_eq!(back.today(), h.today());
        assert!(History::decode(b"junk", 24).is_none());
        assert!(History::decode(&bytes[..bytes.len() / 2], 24).is_none());
        // The series ends now: one minute since the last sample.
        let cpu = back.series(Metric::Cpu);
        assert_eq!(cpu[cpu.len() - 2], Some(20.0));
        assert_eq!(*cpu.last().unwrap(), None);
        assert_eq!(back.series(Metric::Down)[1], Some(2048.0));
    }

    #[test]
    fn the_demo_fills_a_day() {
        let mut h = History::new(24);
        h.demo(unix_now());
        assert_eq!(h.cpu.len(), DAY);
        assert!(h.has(Metric::Temp) && h.has(Metric::TailDown));
        assert!(h.today_total().0 > 0);
    }
}
