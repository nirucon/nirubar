//! The `powerhog` module: hidden normally, a red icon on battery while one
//! program really costs too much power.
//!
//! On AC power nothing is sampled at all: the module waits for a
//! `power_supply` uevent (plugging in or out), with a slow safety look every
//! two minutes. On battery it reads /proc every few seconds (default 10):
//! each process's CPU time (`/proc/PID/stat`, all threads) and how often
//! its threads were put on a CPU (`/proc/PID/task/*/schedstat`), which is
//! what keeps a CPU from sleeping. A sample costs about 2 ms per 500
//! threads.
//!
//! The decision is per process, on averages over a long window (default
//! 120 s): a process is shown once it has been watched for the whole window
//! and its average is at least `cpu_percent` of a core (default 80) or
//! `wakeups` a second (default 2000). That is a runaway tab, a stuck build
//! or a spinning helper. A browser's normal load is spread over many
//! processes (renderers, GPU, network), each well under that and in short
//! bursts, so it never qualifies; summing them per program would make every
//! browser a hog. A shown process stays at least `min_shown_seconds` and
//! until its average falls under `clear_percent` (hysteresis), then needs a
//! fresh full window over the threshold to come back: no flicker.
//!
//! Kernel threads and the bar itself are left out, and `ignore` names more.
//! The bar shows only an icon; the panel lists the top programs; it never
//! kills anything.
//!
//! While sampling, the costs per program name are added up per day in
//! `$XDG_STATE_HOME/nirux/power/YYYY-MM-DD.tsv` for `nirux report week`
//! (see [`Daily`]): program names and numbers only.

use crate::config::PowerHog as Settings;
use crate::module::{Action, Module, Refresh, Side, Tint};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// `PF_KTHREAD` in the flags field of /proc/PID/stat.
const PF_KTHREAD: u64 = 0x0020_0000;
/// How long the sampler sleeps on AC power without a uevent.
const AC_SAFETY: Duration = Duration::from_secs(120);
/// Rows in the panel.
pub const TOP_ROWS: usize = 6;

/// One process, read from /proc.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub name: String,
    /// utime + stime of all threads, in clock ticks.
    pub ticks: u64,
    /// Voluntary context switches of all live threads.
    pub switches: u64,
}

/// One program in the panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub pid: u32,
    pub name: String,
    /// Percent of one CPU core.
    pub cpu: f32,
    pub wakeups: f32,
}

/// What the module shows and what its panel lists.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// The program on the bar, when one is a hog.
    pub shown: Option<Row>,
    /// The costliest programs of the last sample, worst first.
    pub top: Vec<Row>,
}

/// `/proc`, or `NIRUBAR_PROC` for a test tree.
fn proc_root() -> PathBuf {
    std::env::var_os("NIRUBAR_PROC")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| "/proc".into())
}

/// Whether the machine runs on its battery: no mains or USB supply online,
/// and a battery that says it discharges. A machine without a battery never
/// is.
pub fn on_battery(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    let mut discharging = false;
    for entry in entries.flatten() {
        let path = entry.path();
        let read = |name: &str| {
            std::fs::read_to_string(path.join(name))
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        match read("type").as_str() {
            // A peripheral's battery (a mouse) has scope Device.
            "Battery"
                if read("scope") != "Device"
                    && read("status").eq_ignore_ascii_case("discharging") =>
            {
                discharging = true;
            }
            "Mains" | "USB" | "USB_C" | "USB_PD" | "USB_PD_DRP" | "Wireless"
                if read("online") == "1" =>
            {
                return false;
            }
            _ => {}
        }
    }
    discharging
}

/// The fields after the command in /proc/PID/stat, and the command.
fn split_stat(text: &str) -> Option<(&str, Vec<&str>)> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let name = text.get(open + 1..close)?;
    let rest = text.get(close + 1..)?.split_whitespace().collect();
    Some((name, rest))
}

/// How often the threads of a process were put on a CPU: the third field
/// of each `task/TID/schedstat` (a small file, cheap to read); the
/// voluntary context switches from `status` where the kernel keeps no
/// schedstat. Each one is a wake-up or a preemption, and both cost power.
fn switches(dir: &Path) -> u64 {
    let Ok(tasks) = std::fs::read_dir(dir.join("task")) else {
        return 0;
    };
    let mut sum = 0u64;
    for task in tasks.flatten() {
        let path = task.path();
        let n = std::fs::read_to_string(path.join("schedstat"))
            .ok()
            .and_then(|t| t.split_whitespace().nth(2)?.parse::<u64>().ok())
            .or_else(|| {
                std::fs::read_to_string(path.join("status"))
                    .ok()?
                    .lines()
                    .find_map(|l| l.strip_prefix("voluntary_ctxt_switches:"))
                    .and_then(|v| v.trim().parse::<u64>().ok())
            });
        sum += n.unwrap_or(0);
    }
    sum
}

/// Every user process under `root`, without kernel threads and `own`.
pub fn read_procs(root: &Path, own: u32) -> Vec<Proc> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        if pid == own {
            continue;
        }
        let dir = entry.path();
        let Ok(stat) = std::fs::read_to_string(dir.join("stat")) else {
            continue;
        };
        let Some((name, f)) = split_stat(&stat) else {
            continue;
        };
        // After the command: 0 state, 1 ppid, 6 flags, 11 utime, 12 stime.
        let num = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok());
        let (Some(ppid), Some(flags), Some(utime), Some(stime)) =
            (num(1), num(6), num(11), num(12))
        else {
            continue;
        };
        if flags & PF_KTHREAD != 0 || ppid == 2 || pid == 2 {
            continue;
        }
        out.push(Proc {
            pid,
            name: name.to_string(),
            ticks: utime + stime,
            switches: switches(&dir),
        });
    }
    out
}

/// The program's name for people: the command, or, when the kernel cut it
/// at 15 characters, the longer file name it was started as.
pub fn long_name(root: &Path, pid: u32, short: &str) -> String {
    let argv0 = std::fs::read(root.join(pid.to_string()).join("cmdline"))
        .ok()
        .and_then(|b| {
            let first = b.split(|c| *c == 0).next()?.to_vec();
            String::from_utf8(first).ok()
        })
        .unwrap_or_default();
    let base = argv0.rsplit('/').next().unwrap_or_default();
    if short.len() == 15 && base.len() > short.len() && base.starts_with(short) {
        base.to_string()
    } else {
        short.to_string()
    }
}

/// One process's recent samples: (seconds, CPU percent, wake-ups/s).
#[derive(Default)]
struct History {
    samples: std::collections::VecDeque<(f64, f32, f32)>,
    seconds: f64,
}

impl History {
    fn push(&mut self, dt: f64, cpu: f32, wakeups: f32, window: f64) {
        self.samples.push_back((dt, cpu, wakeups));
        self.seconds += dt;
        // Keep just enough to cover the window.
        while let Some(&(old, _, _)) = self.samples.front() {
            if self.seconds - old >= window - 1e-6 {
                self.seconds -= old;
                self.samples.pop_front();
            } else {
                break;
            }
        }
    }

    /// Average CPU percent and wake-ups/s over what is kept.
    fn average(&self) -> (f32, f32) {
        if self.seconds <= 0.0 {
            return (0.0, 0.0);
        }
        let (c, w) = self
            .samples
            .iter()
            .fold((0.0, 0.0), |(c, w), (dt, cpu, wk)| {
                (c + dt * f64::from(*cpu), w + dt * f64::from(*wk))
            });
        ((c / self.seconds) as f32, (w / self.seconds) as f32)
    }

    /// Watched for (nearly) the whole window.
    fn covers(&self, window: f64, interval: f64) -> bool {
        self.seconds + interval / 2.0 >= window
    }
}

/// The hog decision from one sample to the next.
#[derive(Default)]
pub struct Tracker {
    /// Per pid: the last ticks and switches.
    last: HashMap<u32, (u64, u64)>,
    /// Per pid: the samples of the window.
    history: HashMap<u32, History>,
    /// The pid on the bar and the seconds it has been shown.
    shown: Option<(u32, f64)>,
    /// What each process cost since the last sample (for [`Daily`]).
    pub sample: Vec<Row>,
}

impl Tracker {
    /// Forget everything (back on AC power).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// A new sample `dt` seconds after the last one, with `hz` clock ticks
    /// a second.
    pub fn update(&mut self, procs: &[Proc], dt: f64, hz: f64, cfg: &Settings) -> Report {
        let dt = dt.max(0.001);
        let window = f64::from(cfg.window());
        let interval = f64::from(cfg.interval_seconds.clamp(2, 60)).min(window);
        let first = self.last.is_empty();
        let mut sample = Vec::new();
        let mut seen = HashMap::with_capacity(procs.len());
        for p in procs {
            seen.insert(p.pid, (p.ticks, p.switches));
            let Some(&(ticks, sw)) = self.last.get(&p.pid) else {
                continue;
            };
            let cpu = p.ticks.saturating_sub(ticks) as f64 / hz / dt * 100.0;
            let wakeups = p.switches.saturating_sub(sw) as f64 / dt;
            sample.push(Row {
                pid: p.pid,
                name: p.name.clone(),
                cpu: cpu as f32,
                wakeups: wakeups as f32,
            });
        }
        self.last = seen;
        self.sample = sample;
        if first {
            return Report::default();
        }
        // Exited processes leave their history behind.
        self.history.retain(|pid, _| self.last.contains_key(pid));
        for r in &self.sample {
            self.history
                .entry(r.pid)
                .or_default()
                .push(dt, r.cpu, r.wakeups, window);
        }
        let ignored = |name: &str| cfg.ignore.iter().any(|i| i == name);
        let show_cpu = cfg.cpu_percent.max(1) as f32;
        let show_wk = cfg.wakeups as f32;
        let ratio = cfg.clear() as f32 / show_cpu;
        // Rows with the window averages, worst first.
        let mut rows: Vec<Row> = self
            .sample
            .iter()
            .map(|r| {
                let (cpu, wakeups) = self
                    .history
                    .get(&r.pid)
                    .map_or((0.0, 0.0), History::average);
                Row {
                    cpu,
                    wakeups,
                    ..r.clone()
                }
            })
            .collect();
        let score = |r: &Row| {
            let w = if show_wk > 0.0 {
                r.wakeups / show_wk
            } else {
                0.0
            };
            (r.cpu / show_cpu).max(w)
        };
        rows.sort_by(|a, b| score(b).total_cmp(&score(a)));
        if let Some((pid, age)) = self.shown {
            let age = age + dt;
            match rows.iter().find(|r| r.pid == pid) {
                None => self.shown = None,
                Some(r) if age < f64::from(cfg.min_shown_seconds) || score(r) >= ratio => {
                    self.shown = Some((pid, age));
                }
                Some(_) => {
                    // Calm again: it must earn a whole new window to return.
                    self.history.remove(&pid);
                    self.shown = None;
                }
            }
        }
        if self.shown.is_none() {
            self.shown = rows
                .iter()
                .find(|r| {
                    !ignored(&r.name)
                        && score(r) >= 1.0
                        && self
                            .history
                            .get(&r.pid)
                            .is_some_and(|h| h.covers(window, interval))
                })
                .map(|r| (r.pid, 0.0));
        }
        let shown = self
            .shown
            .and_then(|(pid, _)| rows.iter().find(|r| r.pid == pid).cloned());
        rows.retain(|r| !ignored(&r.name));
        rows.truncate(TOP_ROWS);
        Report { shown, top: rows }
    }
}

/// Day totals per program for the weekly report: CPU seconds, wake-ups and
/// seconds sampled, kept in `$XDG_STATE_HOME/nirux/power/YYYY-MM-DD.tsv`
/// (local date). Written atomically at most every ten minutes, when the
/// machine goes back to AC and when the bar ends; files older than 15 days
/// are removed. With several bars (one per monitor) only the one holding
/// the folder's lock writes.
pub struct Daily {
    dir: PathBuf,
    day: String,
    rows: HashMap<String, (f64, f64, f64)>,
    dirty: bool,
    written: Option<Instant>,
    lock: Option<std::fs::File>,
    /// Long names already looked up, per pid.
    names: HashMap<u32, String>,
}

/// Rewrite the day file at most this often.
const DAILY_EVERY: Duration = Duration::from_secs(600);
/// Day files kept.
const DAILY_KEEP_DAYS: i64 = 15;

impl Daily {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            day: String::new(),
            rows: HashMap::new(),
            dirty: false,
            written: None,
            lock: None,
            names: HashMap::new(),
        }
    }

    /// `$XDG_STATE_HOME/nirux/power`.
    pub fn default_dir() -> PathBuf {
        std::env::var_os("XDG_STATE_HOME")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
            })
            .join("nirux/power")
    }

    fn file(&self, day: &str) -> PathBuf {
        self.dir.join(format!("{day}.tsv"))
    }

    /// Hold the folder's lock (only one bar writes).
    fn owner(&mut self) -> bool {
        if self.lock.is_some() {
            return true;
        }
        if std::fs::create_dir_all(&self.dir).is_err() {
            return false;
        }
        let Ok(f) = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.dir.join(".lock"))
        else {
            return false;
        };
        use std::os::unix::io::AsRawFd;
        // SAFETY: flock on a file descriptor we own.
        if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return false;
        }
        self.lock = Some(f);
        // Another bar may have written today already: continue its totals.
        self.day.clear();
        true
    }

    /// Parse a day file.
    pub fn parse(text: &str) -> HashMap<String, (f64, f64, f64)> {
        let mut out = HashMap::new();
        for line in text.lines() {
            if line.starts_with('#') {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() != 4 || f[0].is_empty() {
                continue;
            }
            let n = |i: usize| f[i].parse::<f64>().unwrap_or(0.0);
            out.insert(f[0].to_string(), (n(1), n(2), n(3)));
        }
        out
    }

    /// The text of a day file, costliest first.
    pub fn render(rows: &HashMap<String, (f64, f64, f64)>) -> String {
        let mut list: Vec<_> = rows.iter().collect();
        list.sort_by(|a, b| b.1 .0.total_cmp(&a.1 .0).then(a.0.cmp(b.0)));
        let mut out = String::from("# program\tcpu_seconds\twakeups\tsampled_seconds\n");
        for (name, (cpu, wk, secs)) in list {
            out.push_str(&format!("{name}\t{cpu:.1}\t{wk:.0}\t{secs:.0}\n"));
        }
        out
    }

    /// Add one sample taken `dt` seconds after the last, on `day`.
    pub fn add(&mut self, day: &str, sample: &[Row], dt: f64, root: &Path) {
        if !self.owner() {
            return;
        }
        if self.day != day {
            self.flush();
            self.day = day.to_string();
            self.rows = std::fs::read_to_string(self.file(day))
                .map(|t| Self::parse(&t))
                .unwrap_or_default();
        }
        let live: std::collections::HashSet<u32> = sample.iter().map(|r| r.pid).collect();
        self.names.retain(|pid, _| live.contains(pid));
        for r in sample {
            if r.cpu <= 0.0 && r.wakeups <= 0.0 {
                continue;
            }
            let name = self
                .names
                .entry(r.pid)
                .or_insert_with(|| clean_name(&long_name(root, r.pid, &r.name)))
                .clone();
            if name.is_empty() {
                continue;
            }
            let e = self.rows.entry(name).or_insert((0.0, 0.0, 0.0));
            e.0 += f64::from(r.cpu) / 100.0 * dt;
            e.1 += f64::from(r.wakeups) * dt;
            e.2 += dt;
            self.dirty = true;
        }
        if self.written.is_none_or(|t| t.elapsed() >= DAILY_EVERY) {
            self.flush();
        }
    }

    /// Write the day file now when something changed.
    pub fn flush(&mut self) {
        if !self.dirty || self.day.is_empty() || self.lock.is_none() {
            return;
        }
        let path = self.file(&self.day);
        let tmp = self.dir.join(format!(".{}.tmp", self.day));
        if std::fs::write(&tmp, Self::render(&self.rows)).is_ok()
            && std::fs::rename(&tmp, &path).is_ok()
        {
            self.dirty = false;
            self.written = Some(Instant::now());
        }
        self.prune();
    }

    /// Remove day files older than 15 days.
    fn prune(&self) {
        let Ok(today) = chrono::NaiveDate::parse_from_str(&self.day, "%Y-%m-%d") else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for e in entries.flatten() {
            let name = e.file_name();
            let Some(stem) = name.to_str().and_then(|n| n.strip_suffix(".tsv")) else {
                continue;
            };
            if let Ok(d) = chrono::NaiveDate::parse_from_str(stem, "%Y-%m-%d") {
                if (today - d).num_days() > DAILY_KEEP_DAYS {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
}

impl Drop for Daily {
    fn drop(&mut self) {
        self.flush();
    }
}

/// A program name safe for a TSV row: no tabs, newlines or other control
/// characters.
fn clean_name(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Today's local date, `YYYY-MM-DD`.
fn local_day() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

struct Shared {
    report: Report,
    /// (stop, look again now)
    flags: (bool, bool),
}

/// The background sampler. Only `shown` changing wakes the bar.
pub struct Sampler {
    shared: Arc<(Mutex<Shared>, Condvar)>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Sampler {
    pub fn start(cfg: Settings, supply: PathBuf) -> Self {
        let shared = Arc::new((
            Mutex::new(Shared {
                report: Report::default(),
                flags: (false, false),
            }),
            Condvar::new(),
        ));
        let inner = shared.clone();
        let worker = std::thread::Builder::new()
            .name("nirubar-hog".into())
            .spawn(move || run(&inner, &cfg, &supply))
            .ok();
        Self { shared, worker }
    }

    pub fn report(&self) -> Report {
        self.shared
            .0
            .lock()
            .map(|s| s.report.clone())
            .unwrap_or_default()
    }

    /// A power-supply uevent (or another watch): look again now.
    pub fn kick(&self) {
        if let Ok(mut s) = self.shared.0.lock() {
            s.flags.1 = true;
            self.shared.1.notify_all();
        }
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        if let Ok(mut s) = self.shared.0.lock() {
            s.flags.0 = true;
            self.shared.1.notify_all();
        }
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

fn clock_ticks() -> f64 {
    // SAFETY: sysconf has no preconditions.
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if hz > 0 {
        hz as f64
    } else {
        100.0
    }
}

fn run(shared: &(Mutex<Shared>, Condvar), cfg: &Settings, supply: &Path) {
    let root = proc_root();
    let own = std::process::id();
    let hz = clock_ticks();
    let interval = Duration::from_secs(u64::from(cfg.interval_seconds.clamp(2, 60)));
    // A test tree (NIRUBAR_POWER_SUPPLY) sends no uevents: look at it every
    // interval on AC as well.
    let ac_wait = if std::env::var_os("NIRUBAR_POWER_SUPPLY").is_some_and(|d| !d.is_empty()) {
        interval
    } else {
        AC_SAFETY
    };
    let mut tracker = Tracker::default();
    let mut daily = Daily::new(Daily::default_dir());
    let mut last: Option<Instant> = None;
    loop {
        let battery = cfg.enabled && on_battery(supply);
        let wait;
        let report = if battery {
            let now = Instant::now();
            let since = last.map(|t| now.duration_since(t));
            if since.is_some_and(|s| s < interval) {
                // Woken early by an unrelated watch: keep the cadence.
                wait = interval - since.unwrap_or_default();
                None
            } else {
                let procs = read_procs(&root, own);
                let dt = since.map_or(0.0, |s| s.as_secs_f64());
                let mut report = tracker.update(&procs, dt, hz, cfg);
                if dt > 0.0 {
                    daily.add(&local_day(), &tracker.sample, dt, &root);
                }
                if let Some(shown) = report.shown.as_mut() {
                    shown.name = long_name(&root, shown.pid, &shown.name);
                }
                for row in &mut report.top {
                    row.name = long_name(&root, row.pid, &row.name);
                }
                last = Some(now);
                wait = interval;
                Some(report)
            }
        } else {
            tracker.reset();
            daily.flush();
            last = None;
            wait = ac_wait;
            Some(Report::default())
        };
        let Ok(mut s) = shared.0.lock() else {
            return;
        };
        if let Some(report) = report {
            let changed = s.report.shown.as_ref().map(|r| (&r.name, r.pid))
                != report.shown.as_ref().map(|r| (&r.name, r.pid));
            s.report = report;
            if changed {
                crate::wake_update();
            }
        }
        let Ok((mut s, _)) = shared
            .1
            .wait_timeout_while(s, wait, |s| !s.flags.0 && !s.flags.1)
        else {
            return;
        };
        if s.flags.0 {
            return;
        }
        s.flags.1 = false;
    }
}

/// The bar module.
pub struct PowerHogModule {
    sampler: Sampler,
    icons: crate::status::Icons,
    cfg: Settings,
    pub terminal: Vec<String>,
}

impl PowerHogModule {
    pub fn new(cfg: &Settings, icons: crate::status::Icons) -> Self {
        Self {
            sampler: Sampler::start(cfg.clone(), crate::status::power_supply_dir()),
            icons,
            cfg: cfg.clone(),
            terminal: Vec::new(),
        }
    }
}

impl Module for PowerHogModule {
    fn name(&self) -> &'static str {
        "powerhog"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        match self.sampler.report().shown {
            // Only the icon: the panel names the program.
            Some(_) => self.icons.cpu.to_string(),
            None => String::new(),
        }
    }
    fn tint(&self) -> Tint {
        Tint::Alert
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        let report = self.sampler.report();
        report.shown.as_ref()?;
        let mut lines = vec![
            "On battery, these programs cost the most power:".to_string(),
            String::new(),
        ];
        lines.extend(report.top.iter().map(line));
        lines.push(String::new());
        if let Some(r) = &report.shown {
            lines.push(format!("Red now: {}", r.name));
        }
        let wk = if self.cfg.wakeups > 0 {
            format!(" or {} wakeups/s", self.cfg.wakeups)
        } else {
            String::new()
        };
        lines.push(format!(
            "averages over {} s; shown at {} % CPU{wk}, gone under {} %",
            self.cfg.window(),
            self.cfg.cpu_percent,
            self.cfg.clear()
        ));
        Some(("Power hogs".into(), lines))
    }
    fn actions(&mut self) -> Vec<Action> {
        let mut rows = crate::module::system_monitor_actions(&self.terminal);
        if crate::module::command_present("nirulauncher") {
            rows.push(Action::ui(
                crate::menus::label(crate::nf::POWER_BALANCED, "Power profile…"),
                "powerprofile-selector",
                "nirulauncher",
                &["--power"],
            ));
        }
        rows
    }
    fn refresh(&self) -> Refresh {
        // The sampler wakes the bar when the program shown changes.
        Refresh::OnChange
    }
    fn watches(&self) -> Vec<crate::watch::Watch> {
        vec![crate::watch::Watch::Uevent("power_supply")]
    }
    fn woken(&mut self) {
        self.sampler.kick();
    }
}

/// One panel line for a row.
pub fn line(r: &Row) -> String {
    let mut name: String = r.name.chars().take(22).collect();
    while name.chars().count() < 22 {
        name.push(' ');
    }
    format!("{name} {:>5.0} % CPU {:>6.0} wakeups/s", r.cpu, r.wakeups)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch folder removed again at the end of the test.
    struct Scratch(PathBuf);
    impl Scratch {
        fn new(tag: &str) -> Self {
            let d = std::env::temp_dir().join(format!(
                "nirubar-hog-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn cfg() -> Settings {
        Settings::default()
    }

    fn p(pid: u32, name: &str, ticks: u64, switches: u64) -> Proc {
        Proc {
            pid,
            name: name.into(),
            ticks,
            switches,
        }
    }

    fn fake_proc(root: &Path, pid: u32, name: &str, ppid: u32, flags: u64, ticks: u64, sw: &[u64]) {
        let dir = root.join(pid.to_string());
        std::fs::create_dir_all(dir.join("task")).unwrap();
        std::fs::write(
            dir.join("stat"),
            format!(
                "{pid} ({name}) S {ppid} 1 1 0 -1 {flags} 0 0 0 0 {ticks} 0 0 0 20 0 1 0 100 0 0\n"
            ),
        )
        .unwrap();
        for (i, n) in sw.iter().enumerate() {
            let t = dir.join("task").join((pid + i as u32).to_string());
            std::fs::create_dir_all(&t).unwrap();
            std::fs::write(
                t.join("status"),
                format!("Name:\t{name}\nvoluntary_ctxt_switches:\t{n}\nnonvoluntary_ctxt_switches:\t7\n"),
            )
            .unwrap();
            // The first thread has a schedstat (preferred), the others not.
            if i == 0 {
                std::fs::write(t.join("schedstat"), format!("123 456 {}\n", n + 1)).unwrap();
            }
        }
        std::fs::write(
            dir.join("cmdline"),
            format!("/usr/bin/{name}-longer-name\0--x\0"),
        )
        .unwrap();
    }

    #[test]
    fn reads_user_processes_without_kernel_threads_or_itself() {
        let root = Scratch::new("proc");
        let r = root.path();
        fake_proc(r, 100, "busy loop", 1, 0x400000, 500, &[10, 20]);
        fake_proc(r, 2, "kthreadd", 0, PF_KTHREAD, 9, &[1]);
        fake_proc(r, 300, "kworker/0:1", 2, PF_KTHREAD, 9, &[1]);
        fake_proc(r, 301, "oddkthread", 2, 0, 9, &[1]);
        fake_proc(r, 400, "nirubar", 1, 0, 9, &[1]);
        std::fs::create_dir_all(r.join("self")).unwrap();
        let mut procs = read_procs(r, 400);
        procs.sort_by_key(|p| p.pid);
        assert_eq!(procs, vec![p(100, "busy loop", 500, 31)]);
        assert_eq!(long_name(r, 100, "busy loop"), "busy loop");
        fake_proc(r, 500, "WebKitWebProces", 1, 0, 1, &[1]);
        std::fs::write(r.join("500/cmdline"), "/usr/lib/WebKitWebProcess\0--x\0").unwrap();
        assert_eq!(long_name(r, 500, "WebKitWebProces"), "WebKitWebProcess");
        assert_eq!(long_name(r, 999, "gone"), "gone");
    }

    /// Feed `secs` seconds in 10 s samples; `load(t)` gives each process's
    /// (pid, name, CPU percent, wake-ups/s) at time t. Returns, per sample,
    /// the shown program's name.
    fn run_load(
        t: &mut Tracker,
        state: &mut HashMap<u32, (u64, u64)>,
        start: u32,
        secs: u32,
        c: &Settings,
        load: impl Fn(u32) -> Vec<(u32, &'static str, u64, u64)>,
    ) -> Vec<Option<String>> {
        let mut out = Vec::new();
        let mut now = start;
        while now < start + secs {
            let procs: Vec<Proc> = load(now)
                .into_iter()
                .map(|(pid, name, cpu, wk)| {
                    let e = state.entry(pid).or_insert((0, 0));
                    e.0 += cpu * 10; // ticks at 100 Hz over 10 s
                    e.1 += wk * 10;
                    p(pid, name, e.0, e.1)
                })
                .collect();
            let dt = if t.last.is_empty() { 0.0 } else { 10.0 };
            out.push(t.update(&procs, dt, 100.0, c).shown.map(|r| r.name));
            now += 10;
        }
        out
    }

    /// A browser at work: twelve renderers between 10 and 40 % with a burst
    /// to 150 % one sample in six, a GPU process at 1500 wake-ups/s with
    /// bursts to 3000, a network process at 400/s.
    fn browser(now: u32) -> Vec<(u32, &'static str, u64, u64)> {
        let mut v = Vec::new();
        for i in 0..12u32 {
            let base = 10 + u64::from(i % 4) * 10;
            let burst = (now / 10 + i) % 6 == 0;
            v.push((1000 + i, "helium", if burst { 150 } else { base }, 300));
        }
        let gpu_burst = (now / 10) % 6 == 3;
        v.push((990, "helium", 25, if gpu_burst { 3000 } else { 1500 }));
        v.push((991, "helium", 5, 400));
        v
    }

    #[test]
    fn a_browser_at_work_never_shows() {
        let c = cfg();
        let mut t = Tracker::default();
        let mut st = HashMap::new();
        let shown = run_load(&mut t, &mut st, 0, 3600, &c, browser);
        assert!(shown.iter().all(Option::is_none), "{shown:?}");
        // NIRUBAR 0.46's thresholds (25 %, 200 wake-ups/s, 30 s) lit up for
        // the same load: that is what the owner saw on niruxwork.
        let old = Settings {
            cpu_percent: 25,
            wakeups: 200,
            window_seconds: Some(30),
            ..cfg()
        };
        let mut t = Tracker::default();
        let mut st = HashMap::new();
        let shown = run_load(&mut t, &mut st, 0, 600, &old, browser);
        assert!(shown.iter().any(Option::is_some));
    }

    #[test]
    fn a_hog_appears_after_the_window_and_leaves_calmly() {
        let c = cfg();
        let mut t = Tracker::default();
        let mut st = HashMap::new();
        let load = |now: u32| {
            let mut v = browser(now);
            // One tab runs away from t=0 to t=600.
            v.push((7, "spin", if now < 600 { 100 } else { 0 }, 40));
            v
        };
        let shown = run_load(&mut t, &mut st, 0, 1200, &c, load);
        let first = shown.iter().position(Option::is_some).unwrap();
        // Shown once it has been watched for (nearly) the whole window.
        assert_eq!(first * 10, 120, "{shown:?}");
        assert_eq!(shown[first].as_deref(), Some("spin"));
        let last = shown.iter().rposition(Option::is_some).unwrap();
        // Calm from 600: the average falls under 50 % after 60 s.
        assert_eq!(last * 10, 650, "{shown:?}");
        // Never off and on again in between.
        assert!(shown[first..=last].iter().all(Option::is_some));
        assert!(shown[last + 1..].iter().all(Option::is_none));
    }

    #[test]
    fn hovering_around_the_threshold_does_not_flicker() {
        let c = cfg();
        let mut t = Tracker::default();
        let mut st = HashMap::new();
        // 95 % for two minutes, then swinging between 35 and 95 % (average
        // 65: under the show threshold, over the clear one).
        let load = |now: u32| {
            let cpu = if now < 120 || (now / 10) % 2 == 0 {
                95
            } else {
                35
            };
            vec![(5, "encoder", cpu, 10)]
        };
        let shown = run_load(&mut t, &mut st, 0, 1800, &c, load);
        let changes = shown
            .windows(2)
            .filter(|w| w[0].is_some() != w[1].is_some())
            .count();
        assert_eq!(changes, 1, "{shown:?}");
        // The same swing from a calm start never shows at all.
        let mut t = Tracker::default();
        let mut st = HashMap::new();
        let load = |now: u32| vec![(5, "encoder", if (now / 10) % 2 == 0 { 95 } else { 35 }, 10)];
        let shown = run_load(&mut t, &mut st, 0, 1800, &c, load);
        assert!(shown.iter().all(Option::is_none));
    }

    #[test]
    fn steady_wakeups_make_a_hog_unless_turned_off_and_a_burst_does_not() {
        let c = cfg();
        let mut t = Tracker::default();
        let mut st = HashMap::new();
        let shown = run_load(&mut t, &mut st, 0, 300, &c, |_| vec![(9, "timer", 1, 5000)]);
        assert_eq!(shown.last().unwrap().as_deref(), Some("timer"));
        let mut off = cfg();
        off.wakeups = 0;
        let mut t = Tracker::default();
        let mut st = HashMap::new();
        let shown = run_load(&mut t, &mut st, 0, 300, &off, |_| {
            vec![(9, "timer", 1, 5000)]
        });
        assert!(shown.iter().all(Option::is_none));
        // A 30 s burst at full speed, then quiet: never shown.
        let mut t = Tracker::default();
        let mut st = HashMap::new();
        let shown = run_load(&mut t, &mut st, 0, 600, &c, |now| {
            vec![(9, "burst", if now < 30 { 100 } else { 0 }, 0)]
        });
        assert!(shown.iter().all(Option::is_none));
    }

    #[test]
    fn ignored_programs_never_show_and_exits_hide() {
        let mut c = cfg();
        c.ignore = vec!["reaper".into()];
        let mut t = Tracker::default();
        let mut st = HashMap::new();
        let shown = run_load(&mut t, &mut st, 0, 200, &c, |_| {
            vec![(1, "reaper", 400, 0), (2, "spin", 100, 0)]
        });
        assert_eq!(shown.last().unwrap().as_deref(), Some("spin"));
        // spin exits.
        let r = t.update(&[p(1, "reaper", 99_999, 0)], 10.0, 100.0, &c);
        assert!(r.shown.is_none());
        assert!(r.top.iter().all(|row| row.name != "reaper"));
    }

    #[test]
    fn the_window_comes_from_the_new_key_or_the_old_one() {
        let mut c = cfg();
        assert_eq!(c.window(), 120);
        c.sustain_seconds = Some(30);
        assert_eq!(c.window(), 60);
        c.window_seconds = Some(300);
        assert_eq!(c.window(), 300);
        c.window_seconds = Some(5000);
        assert_eq!(c.window(), 900);
        assert_eq!(c.clear(), 50);
        c.clear_percent = 95;
        assert_eq!(c.clear(), 79);
    }

    #[test]
    fn day_totals_are_written_read_back_and_pruned() {
        let d = Scratch::new("daily");
        let dir = d.path().join("power");
        let rows = |cpu| {
            vec![
                Row {
                    pid: 1,
                    name: "helium".into(),
                    cpu,
                    wakeups: 100.0,
                },
                Row {
                    pid: 2,
                    name: "idle".into(),
                    cpu: 0.0,
                    wakeups: 0.0,
                },
            ]
        };
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("2026-11-01.tsv"), "# old\n").unwrap();
        std::fs::write(dir.join("2026-12-10.tsv"), "# kept\n").unwrap();
        {
            let mut a = Daily::new(dir.clone());
            a.add("2026-12-16", &rows(50.0), 10.0, d.path());
            // A second bar does not write.
            let mut b = Daily::new(dir.clone());
            b.add("2026-12-16", &rows(100.0), 10.0, d.path());
            b.flush();
            a.add("2026-12-16", &rows(50.0), 10.0, d.path());
        }
        let text = std::fs::read_to_string(dir.join("2026-12-16.tsv")).unwrap();
        assert_eq!(
            text,
            "# program\tcpu_seconds\twakeups\tsampled_seconds\nhelium\t10.0\t2000\t20\n"
        );
        assert!(!dir.join("2026-11-01.tsv").exists());
        assert!(dir.join("2026-12-10.tsv").exists());
        // A new bar continues the day's totals.
        let mut c = Daily::new(dir.clone());
        c.add("2026-12-16", &rows(100.0), 10.0, d.path());
        c.flush();
        let back = Daily::parse(&std::fs::read_to_string(dir.join("2026-12-16.tsv")).unwrap());
        assert_eq!(back.get("helium"), Some(&(20.0, 3000.0, 30.0)));
        assert_eq!(clean_name("a\tb\n"), "a b");
    }

    #[test]
    fn battery_means_no_mains_online_and_a_discharging_battery() {
        let d = Scratch::new("supply");
        let w = |dev: &str, file: &str, v: &str| {
            std::fs::create_dir_all(d.path().join(dev)).unwrap();
            std::fs::write(d.path().join(dev).join(file), v).unwrap();
        };
        assert!(!on_battery(d.path()));
        w("BAT0", "type", "Battery\n");
        w("BAT0", "status", "Discharging\n");
        assert!(on_battery(d.path()));
        w("AC", "type", "Mains\n");
        w("AC", "online", "1\n");
        assert!(!on_battery(d.path()));
        w("AC", "online", "0\n");
        assert!(on_battery(d.path()));
        w("BAT0", "status", "Charging\n");
        assert!(!on_battery(d.path()));
        // A mouse battery discharging is not the machine's.
        w("BAT0", "status", "Full\n");
        w("hid-mouse", "type", "Battery\n");
        w("hid-mouse", "scope", "Device\n");
        w("hid-mouse", "status", "Discharging\n");
        assert!(!on_battery(d.path()));
        assert!(!on_battery(Path::new("/nonexistent")));
    }

    #[test]
    fn line_is_aligned() {
        let l = line(&Row {
            pid: 1,
            name: "helium".into(),
            cpu: 87.4,
            wakeups: 1203.0,
        });
        assert_eq!(l, "helium                    87 % CPU   1203 wakeups/s");
    }
}
