//! What the module panels offer to do: the rows under a panel's
//! information, built the same way for every module.
//!
//! Every menu follows one pattern: the state at the top (the panel's
//! information lines), then quick choices with the current one marked, then
//! devices or items, and the matching launcher view ("More…") last. A row
//! whose tool is missing is left out, never shown as an error.
//!
//! Probes for a menu (Wi-Fi networks, Tailscale peers, the biggest folders)
//! run only while its panel is open, on a worker thread, and are cached: an
//! idle bar never scans anything.

pub mod brightness;
pub mod cli;
pub mod disk;
pub mod display;
pub mod dnd;
pub mod extra;
pub mod tailscale;
pub mod wifi;

use crate::module::{Action, Control};
use crate::nf;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// `text` led by `icon` (Outline) when the bar draws Nirufont icons, else
/// `text` (bar-core's `menu::labelled`).
pub(crate) fn label(icon: char, text: &str) -> String {
    crate::menu::labelled(Some(nf::outline(icon)), text)
}

/// A choice: its icon Solid when it is the current one, Outline otherwise.
/// Without Nirufont the old filled and empty dots mark it
/// (bar-core's `menu::choice`).
pub(crate) fn pick(icon: char, current: bool, text: &str) -> String {
    crate::menu::choice(Some(nf::outline(icon)), current, text)
}

/// `items` under a section header (and a separator when rows come
/// before), or nothing when there are no items.
pub(crate) fn section(rows: &mut Vec<Action>, title: &str, items: Vec<Action>) {
    if items.is_empty() {
        return;
    }
    if !rows.is_empty() {
        rows.push(crate::menu::separator());
    }
    rows.push(crate::menu::section_header(title));
    rows.extend(items);
}

/// The rows, then "More…" (the launcher's `view`) at the bottom when the
/// launcher is installed and there is something above it.
pub(crate) fn finish(mut rows: Vec<Action>, view: &str) -> Vec<Action> {
    if !rows.is_empty() && present("nirulauncher") {
        rows.push(crate::menu::separator());
        rows.push(crate::menu::more_row(view));
    }
    rows
}

/// A choice without an icon of its own (a level, a time): a radio mark.
pub(crate) fn level(current: bool, text: &str) -> String {
    let icon = if current { nf::RADIO_ON } else { nf::RADIO_OFF };
    pick(icon, current, text)
}

/// A row that runs `program args` and shows the panel again afterwards.
pub(crate) fn stay(text: String, key: &str, program: &str, args: &[&str]) -> Action {
    Action::toggle(text, key, program, args)
}

/// A row that runs `program args` and closes the panel.
pub(crate) fn run(text: String, key: &str, program: &str, args: &[&str]) -> Action {
    Action::run(text, key, program, args)
}

/// A row that opens a window (launcher view, file manager, terminal).
pub(crate) fn ui(text: String, key: &str, program: &str, args: &[&str]) -> Action {
    Action::ui(text, key, program, args)
}

/// A row that runs this very program (`nirubar --menu ...`), so a small
/// job with several steps never runs inside the bar.
pub(crate) fn own(text: String, key: &str, args: &[&str], keep_open: bool) -> Option<Action> {
    let exe = own_exe()?;
    let mut action = Action::from_control(
        text,
        Some(Control {
            key: key.into(),
            command: Some((exe, args.iter().map(|a| (*a).to_string()).collect())),
            long_lived: false,
        }),
    );
    action.stay = keep_open;
    Some(action)
}

/// This program's path, for `own` rows. `NIRUBAR_SELF` names it in tests.
pub(crate) fn own_exe() -> Option<String> {
    if let Some(path) = std::env::var_os("NIRUBAR_SELF") {
        return Some(path.to_string_lossy().into_owned());
    }
    std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

/// A program on PATH.
pub(crate) fn present(program: &str) -> bool {
    which(program).is_some()
}

pub(crate) fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|p| p.is_file())
}

/// Whether the installed `program` knows `needle` (a flag or a word of a
/// newer contract), from the bytes of its executable. Read once per
/// program file and change, never by running it: an older tool simply
/// does not get the row.
pub(crate) fn knows(program: &str, needle: &str) -> bool {
    type Seen = Vec<(PathBuf, String, Option<SystemTime>, bool)>;
    static SEEN: Mutex<Seen> = Mutex::new(Vec::new());
    let Some(path) = which(program) else {
        return false;
    };
    let stamp = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(hit) = seen
        .iter()
        .find(|(p, n, s, _)| *p == path && n == needle && *s == stamp)
    {
        return hit.3;
    }
    let found = std::fs::read(&path)
        .map(|bytes| contains(&bytes, needle.as_bytes()))
        .unwrap_or(false);
    seen.retain(|(p, n, _, _)| !(*p == path && n == needle));
    seen.push((path, needle.to_string(), stamp, found));
    found
}

pub(crate) fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

/// A small state a menu keeps between two openings of its panel (the
/// display the brightness rows act on, a clean-up waiting for "Confirm"):
/// one file per key under `$XDG_RUNTIME_DIR/nirubar-menu`, shared by every
/// bar and forgotten after `max_age`.
pub(crate) fn memo_path(key: &str) -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::module::cache_dir("nirubar"));
    base.join("nirubar-menu").join(key)
}

pub(crate) fn memo(key: &str, max_age: Duration) -> Option<String> {
    memo_at(&memo_path(key), max_age)
}

fn memo_at(path: &std::path::Path, max_age: Duration) -> Option<String> {
    let age = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()?
        .elapsed()
        .unwrap_or_default();
    if age > max_age {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

pub(crate) fn set_memo(key: &str, value: &str) -> std::io::Result<()> {
    set_memo_at(&memo_path(key), value)
}

fn set_memo_at(path: &std::path::Path, value: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if value.is_empty() {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => return Ok(()),
        }
    }
    std::fs::write(path, value)
}

/// When it was read, the value, and whether a read is under way.
type Slot<T> = (Option<Instant>, Option<T>, bool);

/// A probe a panel asks for: run on a worker, only when asked, and kept for
/// `fresh`. The first look waits a moment for the answer; later looks get
/// the last answer at once while a new one is read.
pub(crate) struct OnDemand<T> {
    fresh: Duration,
    wait: Duration,
    probe: Arc<dyn Fn() -> Option<T> + Send + Sync>,
    state: Arc<(Mutex<Slot<T>>, Condvar)>,
    /// A probe brought a different value: an open panel shows it.
    changed: Arc<std::sync::atomic::AtomicBool>,
}

impl<T: Clone + PartialEq + Send + 'static> OnDemand<T> {
    pub(crate) fn new(
        fresh: Duration,
        wait: Duration,
        probe: impl Fn() -> Option<T> + Send + Sync + 'static,
    ) -> Self {
        Self {
            fresh,
            wait,
            probe: Arc::new(probe),
            state: Arc::new((Mutex::new((None, None, false)), Condvar::new())),
            changed: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    /// True once after a background probe changed the value, so the bar
    /// draws an open panel again (a Wi-Fi scan or `du` finished).
    pub(crate) fn take_changed(&self) -> bool {
        self.changed
            .swap(false, std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn get(&self) -> Option<T> {
        let (lock, done) = &*self.state;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        let stale = st.0.is_none_or(|t| t.elapsed() > self.fresh);
        if stale && !st.2 {
            st.2 = true;
            let shared = self.state.clone();
            let probe = self.probe.clone();
            let changed = self.changed.clone();
            let started = std::thread::Builder::new()
                .name("nirubar-menu".into())
                .spawn(move || {
                    let value = probe();
                    let (lock, done) = &*shared;
                    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                    if st.1 != value {
                        changed.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    *st = (Some(Instant::now()), value, false);
                    done.notify_all();
                });
            if started.is_err() {
                st.2 = false;
            }
        }
        if st.0.is_none() && st.2 {
            st = match done.wait_timeout_while(st, self.wait, |s| s.0.is_none()) {
                Ok((woken, _)) => woken,
                Err(e) => e.into_inner().0,
            };
        }
        // The caller now has the latest value: nothing new to show.
        self.changed
            .store(false, std::sync::atomic::Ordering::Relaxed);
        st.1.clone()
    }

    /// Read again at the next look (after a row changed something).
    pub(crate) fn kick(&self) {
        let mut st = self.state.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = st.0 {
            st.0 = t.checked_sub(self.fresh + Duration::from_secs(1));
        }
    }
}

/// The output of a bounded command, when it succeeded.
pub(crate) fn output(program: &str, args: &[&str], seconds: u64, cap: usize) -> Option<String> {
    let out = crate::probe::run(program, args, &[], Duration::from_secs(seconds), cap)?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// A size in bytes, short: "812 MB", "4.2 GB".
pub(crate) fn size(bytes: u64) -> String {
    const GB: f64 = 1_000_000_000.0;
    const MB: f64 = 1_000_000.0;
    let b = bytes as f64;
    if b >= 100.0 * GB {
        format!("{:.0} GB", b / GB)
    } else if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else {
        format!("{} kB", bytes / 1000)
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use crate::module::Action;

    /// The labels of the rows that can be chosen (no headers, no lines).
    pub fn labels(rows: &[Action]) -> Vec<String> {
        rows.iter()
            .filter(|r| r.style == crate::popup::RowStyle::Normal)
            .map(|r| r.label.clone())
            .collect()
    }

    /// The section headers, in order.
    pub fn headers(rows: &[Action]) -> Vec<String> {
        rows.iter()
            .filter(|r| r.style == crate::popup::RowStyle::Header)
            .map(|r| r.label.clone())
            .collect()
    }

    /// The command line of the row whose label contains `part`.
    pub fn command_of(rows: &[Action], part: &str) -> Option<String> {
        let row = rows.iter().find(|r| r.label.contains(part))?;
        let (program, args) = row.control.as_ref()?.command.as_ref()?;
        let name = std::path::Path::new(program)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Some(
            std::iter::once(name)
                .chain(args.iter().cloned())
                .collect::<Vec<_>>()
                .join(" "),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_fall_back_to_dots_without_nirufont() {
        assert_eq!(level(true, "50%"), "● 50%");
        assert_eq!(level(false, "25%"), "○ 25%");
        assert_eq!(label(nf::EJECT, "Eject"), "Eject");
    }

    #[test]
    fn sizes_read_short() {
        assert_eq!(size(812_000_000), "812 MB");
        assert_eq!(size(4_210_000_000), "4.2 GB");
        assert_eq!(size(250_000_000_000), "250 GB");
        assert_eq!(size(5_000), "5 kB");
    }

    #[test]
    fn needles_are_found_in_bytes() {
        assert!(contains(b"abc --until def", b"--until"));
        assert!(!contains(b"abc", b"--until"));
        assert!(!contains(b"abc", b""));
    }

    #[test]
    fn on_demand_returns_the_probe_value_and_waits_once() {
        let probe = OnDemand::new(Duration::from_secs(60), Duration::from_secs(2), || {
            Some(7u32)
        });
        assert_eq!(probe.get(), Some(7));
        // The first value was waited for: nothing new to show.
        assert!(!probe.take_changed());
        probe.kick();
        assert_eq!(probe.get(), Some(7));
    }

    #[test]
    fn a_slow_probe_marks_its_value_changed_once() {
        let n = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let seen = n.clone();
        let probe = OnDemand::new(Duration::from_secs(60), Duration::ZERO, move || {
            std::thread::sleep(Duration::from_millis(50));
            Some(seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst))
        });
        // No wait: the panel opens without the value ...
        assert_eq!(probe.get(), None);
        let until = Instant::now() + Duration::from_secs(5);
        while !probe.take_changed() {
            assert!(Instant::now() < until, "the probe never landed");
            std::thread::sleep(Duration::from_millis(10));
        }
        // ... and is drawn again once, with it.
        assert!(!probe.take_changed());
        assert_eq!(probe.get(), Some(0));
        assert_eq!(n.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn memos_are_kept_and_forgotten() {
        let dir = std::env::temp_dir().join(format!("nirubar-memo-{}", std::process::id()));
        let path = dir.join("menu/t");
        set_memo_at(&path, "eDP-1").unwrap();
        assert_eq!(
            memo_at(&path, Duration::from_secs(60)).as_deref(),
            Some("eDP-1")
        );
        set_memo_at(&path, "").unwrap();
        assert_eq!(memo_at(&path, Duration::from_secs(60)), None);
        std::fs::remove_dir_all(&dir).ok();
    }
}
