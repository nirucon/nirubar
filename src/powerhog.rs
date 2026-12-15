//! The `powerhog` module: hidden normally, shown on battery while one
//! program costs far more power than it should.
//!
//! On AC power nothing is sampled at all: the module waits for a
//! `power_supply` uevent (plugging in or out), with a slow safety look every
//! two minutes. On battery it reads /proc every few seconds (default 10):
//! each process's CPU time (`/proc/PID/stat`, all threads) and how often
//! its threads were put on a CPU (`/proc/PID/task/*/schedstat`), which is
//! what keeps a CPU from sleeping. A sample costs about 2 ms per 500
//! threads. A process over the CPU or the
//! wake-up threshold for `sustain_seconds` appears on the bar with its name;
//! it leaves once it has stayed under both for half that time (or exits),
//! so a short burst never flickers in and out.
//!
//! Kernel threads and the bar itself are left out, and `ignore` names more.
//! The panel lists the top programs; it never kills anything.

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

/// The hog decision from one sample to the next.
#[derive(Default)]
pub struct Tracker {
    /// Per pid: the last ticks and switches.
    last: HashMap<u32, (u64, u64)>,
    /// Per pid: seconds it has been over a threshold without a break.
    over: HashMap<u32, f64>,
    /// The pid on the bar and the seconds it has been under both since.
    shown: Option<(u32, f64)>,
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
        let first = self.last.is_empty();
        let mut rows = Vec::new();
        let mut seen = HashMap::with_capacity(procs.len());
        for p in procs {
            seen.insert(p.pid, (p.ticks, p.switches));
            let Some(&(ticks, sw)) = self.last.get(&p.pid) else {
                continue;
            };
            let cpu = p.ticks.saturating_sub(ticks) as f64 / hz / dt * 100.0;
            let wakeups = p.switches.saturating_sub(sw) as f64 / dt;
            rows.push(Row {
                pid: p.pid,
                name: p.name.clone(),
                cpu: cpu as f32,
                wakeups: wakeups as f32,
            });
        }
        self.last = seen;
        if first {
            return Report::default();
        }
        let ignored = |name: &str| cfg.ignore.iter().any(|i| i == name);
        let score = |r: &Row| {
            (r.cpu / cfg.cpu_percent.max(1) as f32).max(r.wakeups / cfg.wakeups.max(1) as f32)
        };
        let over = |r: &Row| {
            r.cpu >= cfg.cpu_percent.max(1) as f32 || r.wakeups >= cfg.wakeups.max(1) as f32
        };
        let mut next_over = HashMap::new();
        for r in &rows {
            if over(r) && !ignored(&r.name) {
                let before = self.over.get(&r.pid).copied().unwrap_or(0.0);
                next_over.insert(r.pid, before + dt);
            }
        }
        self.over = next_over;
        rows.sort_by(|a, b| score(b).total_cmp(&score(a)));
        let sustain = f64::from(cfg.sustain_seconds);
        // Keep the shown program until it has calmed down for half the
        // sustain time, or exited.
        if let Some((pid, calm)) = self.shown {
            match rows.iter().find(|r| r.pid == pid) {
                None => self.shown = None,
                Some(r) if over(r) => self.shown = Some((pid, 0.0)),
                Some(_) => {
                    let calm = calm + dt;
                    self.shown = (calm < (sustain / 2.0).max(dt)).then_some((pid, calm));
                }
            }
        }
        if self.shown.is_none() {
            self.shown = rows
                .iter()
                .find(|r| self.over.get(&r.pid).is_some_and(|s| *s >= sustain))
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
            Some(r) => {
                let name: String = r.name.chars().take(16).collect();
                format!("{} {name}", self.icons.cpu)
            }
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
        lines.push(format!(
            "shown above {} % CPU or {} wakeups/s for {} s",
            self.cfg.cpu_percent, self.cfg.wakeups, self.cfg.sustain_seconds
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

    #[test]
    fn a_hog_appears_only_after_the_sustain_time_and_leaves_calmly() {
        let c = cfg();
        let mut t = Tracker::default();
        let hz = 100.0;
        let mut ticks = 0u64;
        // First sample: a baseline only.
        assert_eq!(
            t.update(&[p(7, "spin", 0, 0)], 0.0, hz, &c),
            Report::default()
        );
        let mut shown_at = None;
        for step in 1..=12 {
            ticks += 5 * 100; // 100 % of a core over 5 s
            let r = t.update(&[p(7, "spin", ticks, 0), p(8, "calm", 1, 1)], 5.0, hz, &c);
            assert!((r.top[0].cpu - 100.0).abs() < 0.1);
            if r.shown.is_some() && shown_at.is_none() {
                shown_at = Some(step * 5);
            }
        }
        assert_eq!(shown_at, Some(c.sustain_seconds as i32));
        // Calm again: it stays for half the sustain time, then goes.
        let mut gone_after = None;
        for step in 1..=12 {
            let r = t.update(&[p(7, "spin", ticks, 0)], 5.0, hz, &c);
            if r.shown.is_none() && gone_after.is_none() {
                gone_after = Some(step * 5);
            }
        }
        assert_eq!(gone_after, Some((c.sustain_seconds / 2) as i32));
    }

    #[test]
    fn wakeups_alone_make_a_hog_and_a_short_burst_does_not() {
        let c = cfg();
        let mut t = Tracker::default();
        t.update(&[p(9, "timer", 0, 0)], 0.0, 100.0, &c);
        let mut sw = 0;
        let mut last = Report::default();
        for _ in 0..(c.sustain_seconds / 5) {
            sw += 5 * 1000;
            last = t.update(&[p(9, "timer", 1, sw)], 5.0, 100.0, &c);
        }
        assert_eq!(last.shown.unwrap().name, "timer");
        // A burst of 10 s, then quiet: never shown.
        let mut t = Tracker::default();
        t.update(&[p(9, "burst", 0, 0)], 0.0, 100.0, &c);
        t.update(&[p(9, "burst", 500, 0)], 5.0, 100.0, &c);
        t.update(&[p(9, "burst", 1000, 0)], 5.0, 100.0, &c);
        for _ in 0..10 {
            assert!(t
                .update(&[p(9, "burst", 1000, 0)], 5.0, 100.0, &c)
                .shown
                .is_none());
        }
    }

    #[test]
    fn ignored_programs_never_show_and_exits_hide() {
        let mut c = cfg();
        c.ignore = vec!["reaper".into()];
        let mut t = Tracker::default();
        t.update(&[p(1, "reaper", 0, 0), p(2, "spin", 0, 0)], 0.0, 100.0, &c);
        let mut ticks = 0;
        let mut r = Report::default();
        for _ in 0..12 {
            ticks += 500;
            r = t.update(
                &[p(1, "reaper", ticks, 0), p(2, "spin", ticks, 0)],
                5.0,
                100.0,
                &c,
            );
        }
        assert_eq!(r.shown.as_ref().unwrap().name, "spin");
        assert!(r.top.iter().all(|row| row.name != "reaper"));
        // spin exits.
        let r = t.update(&[p(1, "reaper", ticks + 500, 0)], 5.0, 100.0, &c);
        assert!(r.shown.is_none());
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
