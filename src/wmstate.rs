//! NIRUWM's event stream: `niructl subscribe` (NIRUWM 0.43 and later).
//!
//! One reader thread per bar process runs `niructl subscribe` and keeps the
//! window manager's state here: the layout of each monitor (with the Scroll
//! column width), the tab list of a monocle or deck workspace, and the active
//! mode. The thread blocks on the pipe, so an idle desktop costs no wake-ups;
//! each event wakes the bar once through [`crate::wake_update`].
//!
//! When the stream ends (the window manager exits or restarts) the thread
//! reconnects with a growing pause. A window manager without `subscribe`
//! (older than the event stream) is tried again rarely, and meanwhile the bar
//! keeps reading NIRUWM's root properties exactly as before: a new bar on an
//! old window manager loses nothing but the tab row and the mode picker.

use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// One window in a monocle or deck workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub id: String,
    pub class: String,
    pub title: String,
    pub focused: bool,
}

/// The layout of the workspace one monitor shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub layout: String,
    pub master_ratio: Option<f64>,
    pub master_count: Option<u64>,
    /// Scroll's column width (`1/2`); None unless the layout is scroll.
    pub column_width: Option<String>,
}

/// The active mode as the `mode` event describes it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Mode {
    /// `normal` when no mode is on.
    pub active: String,
    /// `manual` or `auto:<reason>`.
    pub source: String,
    /// Unix seconds when a timed mode ends.
    pub until: Option<u64>,
    pub available: Vec<String>,
    /// What the bar shows in this mode: `full`, `quiet` or `strict`
    /// (NIRUWM 0.47); empty from an older window manager.
    pub bar: String,
}

/// The built-in default mode under any of its names.
pub fn is_default_mode(name: &str) -> bool {
    matches!(name, "" | "normal" | "default" | "clear")
}

impl Mode {
    pub fn is_normal(&self) -> bool {
        is_default_mode(&self.active)
    }
}

/// How the bar looks in a mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BarMode {
    #[default]
    Full,
    /// The modules in `[bar] quiet_hide` are hidden.
    Quiet,
    /// Only the clock.
    Strict,
}

impl BarMode {
    pub fn parse(text: &str) -> Self {
        match text {
            "quiet" => BarMode::Quiet,
            "strict" => BarMode::Strict,
            _ => BarMode::Full,
        }
    }
}

/// The bar mode right now: the streamed mode's `bar` field, else the mode
/// list's entry for the active mode (an event without the field), else
/// full. A closed stream is always full: nothing can end a strict bar then.
pub fn bar_mode() -> BarMode {
    let mode = shared()
        .lock()
        .ok()
        .filter(|s| s.connected)
        .and_then(|s| s.mode.clone());
    let Some(mode) = mode else {
        return BarMode::Full;
    };
    bar_mode_of(&mode, &cached_modes())
}

pub fn bar_mode_of(mode: &Mode, list: &[ModeEntry]) -> BarMode {
    if mode.is_normal() {
        return BarMode::Full;
    }
    if !mode.bar.is_empty() {
        return BarMode::parse(&mode.bar);
    }
    list.iter()
        .find(|m| m.name == mode.active)
        .map(|m| BarMode::parse(&m.bar))
        .unwrap_or_default()
}

/// Everything the stream told us.
#[derive(Clone, Debug, Default)]
pub struct State {
    /// A `hello` arrived and the stream is still open.
    pub connected: bool,
    /// Monitor index to output name, from `hello`.
    pub names: HashMap<u64, String>,
    pub workspaces: HashMap<u64, u64>,
    pub layouts: HashMap<u64, Layout>,
    pub tabs: HashMap<u64, Vec<Tab>>,
    pub mode: Option<Mode>,
    /// Bumped on every applied event; part of the bar's frame key.
    pub serial: u64,
}

impl State {
    /// The monitor index a bar on output `name` belongs to. A bar without a
    /// name (one screen, no `--monitor`) is monitor 0.
    pub fn index_of(&self, name: Option<&str>) -> u64 {
        name.and_then(|n| {
            self.names
                .iter()
                .find(|(_, candidate)| candidate.as_str() == n)
                .map(|(index, _)| *index)
        })
        .unwrap_or(0)
    }

    pub fn layout_for(&self, name: Option<&str>) -> Option<&Layout> {
        if !self.connected {
            return None;
        }
        self.layouts.get(&self.index_of(name))
    }

    pub fn tabs_for(&self, name: Option<&str>) -> &[Tab] {
        if !self.connected {
            return &[];
        }
        self.tabs
            .get(&self.index_of(name))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Apply one line of the stream. Returns true when it changed anything
    /// the bar shows. Unknown events and malformed lines are ignored, so a
    /// newer window manager can add events without breaking an older bar.
    pub fn apply(&mut self, line: &str) -> bool {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return false;
        };
        let changed = match value.get("event").and_then(Value::as_str) {
            Some("hello") => {
                self.hello(&value);
                true
            }
            Some("workspace") => {
                let Some(monitor) = value.get("monitor").and_then(Value::as_u64) else {
                    return false;
                };
                if let Some(ws) = value.get("workspace").and_then(Value::as_u64) {
                    self.workspaces.insert(monitor, ws);
                }
                if let Some(name) = value.get("name").and_then(Value::as_str) {
                    self.names.insert(monitor, name.to_string());
                }
                if let Some(name) = value.get("layout").and_then(Value::as_str) {
                    let entry = self.layouts.entry(monitor).or_insert_with(|| Layout {
                        layout: String::new(),
                        master_ratio: None,
                        master_count: None,
                        column_width: None,
                    });
                    if entry.layout != name {
                        entry.layout = name.to_string();
                        if name != "scroll" {
                            entry.column_width = None;
                        }
                    }
                }
                true
            }
            Some("layout") => {
                let Some(monitor) = value.get("monitor").and_then(Value::as_u64) else {
                    return false;
                };
                if let Some(ws) = value.get("workspace").and_then(Value::as_u64) {
                    self.workspaces.insert(monitor, ws);
                }
                if let Some(layout) = parse_layout(&value) {
                    self.layouts.insert(monitor, layout);
                }
                true
            }
            Some("tabs") => {
                let Some(monitor) = value.get("monitor").and_then(Value::as_u64) else {
                    return false;
                };
                let tabs = parse_tabs(value.get("windows"));
                if self.tabs.get(&monitor) == Some(&tabs) {
                    false
                } else {
                    self.tabs.insert(monitor, tabs);
                    true
                }
            }
            Some("mode") => {
                self.mode = Some(parse_mode(&value));
                true
            }
            _ => false,
        };
        if changed {
            self.serial = self.serial.wrapping_add(1);
        }
        changed
    }

    fn hello(&mut self, value: &Value) {
        self.connected = true;
        self.names.clear();
        self.layouts.clear();
        self.workspaces.clear();
        self.tabs.clear();
        let state = value.get("state");
        let monitors = state
            .and_then(|s| s.get("monitors"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for m in &monitors {
            let Some(index) = m.get("index").and_then(Value::as_u64) else {
                continue;
            };
            if let Some(name) = m.get("name").and_then(Value::as_str) {
                self.names.insert(index, name.to_string());
            }
            if let Some(ws) = m.get("workspace").and_then(Value::as_u64) {
                self.workspaces.insert(index, ws);
            }
            if let Some(layout) = parse_layout(m) {
                self.layouts.insert(index, layout);
            }
            // NIRUWM 0.43 puts each screen's tabs in the snapshot too.
            let tabs = parse_tabs(m.get("tabs"));
            if !tabs.is_empty() {
                self.tabs.insert(index, tabs);
            }
        }
        if let Some(mode) = state.and_then(|s| s.get("mode")).filter(|m| m.is_object()) {
            self.mode = Some(parse_mode(mode));
        }
    }

    /// The stream ended: forget what only the stream knows.
    pub fn disconnect(&mut self) {
        if self.connected {
            self.connected = false;
            self.tabs.clear();
            self.serial = self.serial.wrapping_add(1);
        }
    }
}

fn parse_layout(value: &Value) -> Option<Layout> {
    let layout = value.get("layout").and_then(Value::as_str)?.to_string();
    let column_width = value
        .get("scroll")
        .and_then(|s| s.get("column_width"))
        .and_then(|w| match w {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        });
    Some(Layout {
        layout,
        master_ratio: value.get("master_ratio").and_then(Value::as_f64),
        master_count: value.get("master_count").and_then(Value::as_u64),
        column_width,
    })
}

fn parse_tabs(value: Option<&Value>) -> Vec<Tab> {
    value
        .and_then(Value::as_array)
        .map(|windows| {
            windows
                .iter()
                .filter_map(|w| {
                    Some(Tab {
                        id: w.get("id").and_then(Value::as_str)?.to_string(),
                        class: w
                            .get("class")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        title: w
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .chars()
                            .filter(|c| !c.is_control())
                            .collect(),
                        focused: w.get("focused").and_then(Value::as_bool).unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_mode(value: &Value) -> Mode {
    Mode {
        active: value
            .get("active")
            .and_then(Value::as_str)
            .unwrap_or("normal")
            .to_string(),
        source: value
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("manual")
            .to_string(),
        until: value.get("until").and_then(Value::as_u64),
        available: value
            .get("available")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        bar: value
            .get("bar")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
    }
}

/// `auto:reaper` as people read it: `auto (REAPER)`.
pub fn describe_source(source: &str) -> String {
    match source.split_once(':') {
        Some(("auto", reason)) if !reason.is_empty() => {
            let reason = match reason {
                "reaper" => "REAPER".to_string(),
                // Meeting mode turned on by a call (NIRUWM 0.51).
                "call" => "call".to_string(),
                other => {
                    let mut chars = other.chars();
                    match chars.next() {
                        Some(first) => first.to_uppercase().chain(chars).collect(),
                        None => String::new(),
                    }
                }
            };
            format!("auto ({reason})")
        }
        _ if source == "auto" => "auto".into(),
        _ => "manual".into(),
    }
}

pub fn shared() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::default()))
}

/// `niructl` on PATH (or `NIRUBAR_NIRUCTL` for tests).
pub fn niructl() -> Option<std::path::PathBuf> {
    if let Some(path) = std::env::var_os("NIRUBAR_NIRUCTL") {
        return Some(path.into());
    }
    find_in_path("niructl")
}

pub fn find_in_path(program: &str) -> Option<std::path::PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join(program))
            .find(|p| p.is_file())
    })
}

/// Pause before the next connection attempt.
///
/// After a stream that worked, short and growing (a `restart-wm` is back in
/// well under a second). A `niructl` that has no `subscribe` (an older
/// window manager) is asked again only every ten minutes: the root
/// properties serve the bar meanwhile.
pub fn backoff(attempt: u32, unsupported: bool) -> Duration {
    if unsupported {
        return Duration::from_secs(600);
    }
    let ms = 250u64.saturating_mul(1u64 << attempt.min(8));
    Duration::from_millis(ms.min(30_000))
}

/// Whether `niructl`'s complaint says it has no `subscribe` command.
pub fn unsupported(stderr: &str) -> bool {
    let s = stderr.to_ascii_lowercase();
    s.contains("unknown") || s.contains("usage") || s.contains("unrecognized")
}

/// Start the reader thread once per process. `NIRUBAR_NO_SUBSCRIBE=1` turns
/// it off (the root properties alone, as before 0.40).
pub fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if std::env::var_os("NIRUBAR_NO_SUBSCRIBE").is_some_and(|v| v == "1") {
        return;
    }
    if STARTED.set(()).is_err() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("wm-events".into())
        .spawn(run);
}

fn run() {
    let mut attempt = 0u32;
    loop {
        let Some(niructl) = niructl() else {
            std::thread::sleep(Duration::from_secs(600));
            continue;
        };
        let (got_hello, stderr) = stream(&niructl);
        if let Ok(mut state) = shared().lock() {
            state.disconnect();
        }
        crate::wake_update();
        if got_hello {
            attempt = 0;
        }
        let wait = backoff(attempt, !got_hello && unsupported(&stderr));
        attempt = attempt.saturating_add(1);
        std::thread::sleep(wait);
    }
}

/// Run one `niructl subscribe` until it ends. Returns whether a `hello`
/// arrived and what it said on stderr.
fn stream(niructl: &std::path::Path) -> (bool, String) {
    use std::os::unix::process::CommandExt as _;
    use std::process::{Command, Stdio};
    let mut command = Command::new(niructl);
    command
        .args(["subscribe", "--events", "workspace,layout,tabs,mode"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // SAFETY: prctl is async-signal-safe; the child dies with the bar.
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    let Ok(mut child) = command.spawn() else {
        return (false, String::new());
    };
    let mut got_hello = false;
    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::with_capacity(16 * 1024, stdout);
        for line in reader.lines() {
            let Ok(line) = line else { break };
            let hello = line.contains("\"hello\"");
            let changed = shared()
                .lock()
                .map(|mut s| {
                    let changed = s.apply(&line);
                    got_hello |= s.connected;
                    changed
                })
                .unwrap_or(false);
            if hello && got_hello {
                // Icons and labels for the layout and mode modules; asked
                // here so rendering never runs a process.
                refresh_lists();
            }
            if changed {
                crate::wake_update();
            }
        }
    }
    let mut stderr = String::new();
    if let Some(mut err) = child.stderr.take() {
        use std::io::Read as _;
        let _ = err.by_ref().take(4096).read_to_string(&mut stderr);
    }
    let _ = child.kill();
    let _ = child.wait();
    (got_hello, stderr)
}

/// `niructl ARGS` with a short deadline, its stdout when it succeeded.
pub fn niructl_json(args: &[&str]) -> Option<Value> {
    let niructl = niructl()?;
    let out = crate::probe::run(
        niructl.to_str()?,
        args,
        &[],
        Duration::from_millis(800),
        256 * 1024,
    )?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

/// One row of `niructl layouts --json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutEntry {
    pub name: String,
    pub label: String,
    pub key: String,
    pub icon: String,
    pub description: String,
}

pub fn parse_layouts(value: &Value) -> Vec<LayoutEntry> {
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    value
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter(|r| r.get("name").and_then(Value::as_str).is_some())
                .map(|r| LayoutEntry {
                    name: text(r, "name"),
                    label: text(r, "label"),
                    key: text(r, "key"),
                    icon: text(r, "icon"),
                    description: text(r, "description"),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// One row of `niructl mode list --json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModeEntry {
    pub name: String,
    pub label: String,
    pub icon: String,
    pub description: String,
    pub active: bool,
    pub takes_minutes: bool,
    /// `full`, `quiet` or `strict` (NIRUWM 0.47); empty before.
    pub bar: String,
    /// The Nirufont icon name (`eye-off`, `night-light`, `mode-normal`).
    pub nirufont: String,
    /// A mode from the user's `[[modes.custom]]`.
    pub custom: bool,
}

pub fn parse_modes(value: &Value) -> Vec<ModeEntry> {
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    value
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter(|r| r.get("name").and_then(Value::as_str).is_some())
                .map(|r| ModeEntry {
                    name: text(r, "name"),
                    label: text(r, "label"),
                    icon: text(r, "icon"),
                    description: text(r, "description"),
                    active: r.get("active").and_then(Value::as_bool).unwrap_or(false),
                    takes_minutes: r
                        .get("takes_minutes")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    bar: text(r, "bar"),
                    nirufont: text(r, "nirufont"),
                    custom: r.get("custom").and_then(Value::as_bool).unwrap_or(false),
                })
                .collect()
        })
        .unwrap_or_default()
}

static LAYOUTS: Mutex<Vec<LayoutEntry>> = Mutex::new(Vec::new());
static MODES: Mutex<Vec<ModeEntry>> = Mutex::new(Vec::new());

/// The layout list as last asked. Never runs anything: the reader thread
/// asks after each `hello` (the list changes only with the window manager),
/// so rendering stays free of process spawns.
pub fn cached_layouts() -> Vec<LayoutEntry> {
    LAYOUTS.lock().map(|l| l.clone()).unwrap_or_default()
}

/// The mode list (names, icons, descriptions) as last asked. Which one is
/// active comes from the `mode` event.
pub fn cached_modes() -> Vec<ModeEntry> {
    MODES.lock().map(|l| l.clone()).unwrap_or_default()
}

/// The layout list, asked now when nothing is cached (a panel opening
/// before the reader thread got to it, or an older window manager).
pub fn layouts() -> Vec<LayoutEntry> {
    let cached = cached_layouts();
    if !cached.is_empty() {
        return cached;
    }
    refresh_layouts()
}

/// The mode list, asked now when the panel opens: its active flags then
/// match an older window manager without the event stream too.
pub fn modes() -> Vec<ModeEntry> {
    let list = niructl_json(&["mode", "list", "--json"])
        .map(|v| parse_modes(&v))
        .unwrap_or_default();
    if !list.is_empty() {
        if let Ok(mut cache) = MODES.lock() {
            *cache = list.clone();
        }
        return list;
    }
    cached_modes()
}

fn refresh_layouts() -> Vec<LayoutEntry> {
    let list = niructl_json(&["layouts", "--json"])
        .map(|v| parse_layouts(&v))
        .unwrap_or_default();
    if let Ok(mut cache) = LAYOUTS.lock() {
        *cache = list.clone();
    }
    list
}

/// Ask both lists again (after a `hello`: a new window manager).
fn refresh_lists() {
    refresh_layouts();
    let list = niructl_json(&["mode", "list", "--json"])
        .map(|v| parse_modes(&v))
        .unwrap_or_default();
    if let Ok(mut cache) = MODES.lock() {
        *cache = list;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: &str = r#"{"event":"hello","version":1,"state":{"monitors":[{"index":0,"name":"DP-1","workspace":3,"layout":"tile","master_ratio":0.55,"master_count":1},{"index":1,"name":"HDMI-1","workspace":11,"layout":"monocle","master_ratio":0.5,"master_count":1}],"focused":"0x2a00007","mode":{"event":"mode","active":"studio","source":"auto:reaper","until":null,"available":["normal","focus","meeting","present","studio","game"]}}}"#;

    #[test]
    fn hello_is_a_full_snapshot() {
        let mut s = State::default();
        assert!(s.apply(HELLO));
        assert!(s.connected);
        assert_eq!(s.index_of(Some("HDMI-1")), 1);
        assert_eq!(s.index_of(None), 0);
        assert_eq!(s.layout_for(Some("DP-1")).unwrap().layout, "tile");
        assert_eq!(s.layout_for(Some("HDMI-1")).unwrap().layout, "monocle");
        let mode = s.mode.clone().unwrap();
        assert_eq!(mode.active, "studio");
        assert_eq!(describe_source(&mode.source), "auto (REAPER)");
        assert_eq!(mode.available.len(), 6);
    }

    #[test]
    fn layout_event_carries_the_scroll_width() {
        let mut s = State::default();
        s.apply(HELLO);
        assert!(s.apply(r#"{"event":"layout","monitor":0,"workspace":3,"layout":"scroll","master_ratio":0.55,"master_count":1,"scroll":{"column_width":"1/2"}}"#));
        let l = s.layout_for(Some("DP-1")).unwrap();
        assert_eq!(l.layout, "scroll");
        assert_eq!(l.column_width.as_deref(), Some("1/2"));
        s.apply(r#"{"event":"workspace","monitor":0,"workspace":4,"layout":"tile"}"#);
        let l = s.layout_for(Some("DP-1")).unwrap();
        assert_eq!(l.layout, "tile");
        assert_eq!(l.column_width, None);
    }

    #[test]
    fn tabs_appear_and_clear() {
        let mut s = State::default();
        s.apply(HELLO);
        assert!(s.apply(r#"{"event":"tabs","monitor":1,"workspace":11,"windows":[{"id":"0x1","class":"kitty","title":"a\u0007b","focused":false},{"id":"0x2","class":"Helium","title":"Docs","focused":true}]}"#));
        let tabs = s.tabs_for(Some("HDMI-1"));
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].title, "ab", "control characters are dropped");
        assert!(tabs[1].focused);
        assert!(s.tabs_for(Some("DP-1")).is_empty());
        // The same list again changes nothing.
        assert!(!s.apply(r#"{"event":"tabs","monitor":1,"workspace":11,"windows":[{"id":"0x1","class":"kitty","title":"ab","focused":false},{"id":"0x2","class":"Helium","title":"Docs","focused":true}]}"#));
        assert!(s.apply(r#"{"event":"tabs","monitor":1,"workspace":11,"windows":[]}"#));
        assert!(s.tabs_for(Some("HDMI-1")).is_empty());
    }

    #[test]
    fn hello_carries_the_tabs_of_each_screen() {
        let mut s = State::default();
        s.apply(r#"{"event":"hello","version":1,"state":{"monitors":[{"index":0,"name":"eDP-1","workspace":0,"layout":"deck","master_ratio":0.55,"master_count":1,"scroll":null,"focused":true,"tabs":[{"id":"0x1","class":"kitty","title":"t","focused":true,"visible":true}]}],"focused":"0x1","focused_monitor":0,"mode":{"active":"normal","source":"manual","until":null,"available":["normal"]},"windows":[],"marks":{}}}"#);
        assert_eq!(s.tabs_for(Some("eDP-1")).len(), 1);
        assert!(s.layout_for(Some("eDP-1")).unwrap().column_width.is_none());
        s.apply(r#"{"event":"workspace","monitor":1,"workspace":10,"layout":"tile","name":"HDMI-1","focused":true}"#);
        assert_eq!(s.index_of(Some("HDMI-1")), 1);
    }

    #[test]
    fn a_closed_stream_hides_the_tabs() {
        let mut s = State::default();
        s.apply(HELLO);
        s.apply(r#"{"event":"tabs","monitor":0,"workspace":3,"windows":[{"id":"0x1","class":"k","title":"t","focused":true}]}"#);
        s.disconnect();
        assert!(s.tabs_for(Some("DP-1")).is_empty());
        assert!(
            s.layout_for(Some("DP-1")).is_none(),
            "root properties take over"
        );
    }

    #[test]
    fn junk_and_unknown_events_are_ignored() {
        let mut s = State::default();
        assert!(!s.apply("not json"));
        assert!(!s.apply(r#"{"event":"future","x":1}"#));
        assert!(!s.apply(r#"{"event":"layout"}"#));
        assert!(!s.apply(r#"{"event":"window","change":"focus","id":"0x1"}"#));
        assert_eq!(s.serial, 0);
    }

    #[test]
    fn mode_event_and_sources() {
        let mut s = State::default();
        s.apply(r#"{"event":"mode","active":"focus","source":"manual","until":1765300000,"available":["normal","focus"]}"#);
        let m = s.mode.clone().unwrap();
        assert!(!m.is_normal());
        assert_eq!(m.until, Some(1765300000));
        assert_eq!(describe_source("manual"), "manual");
        assert_eq!(describe_source("auto:camera"), "auto (Camera)");
        assert_eq!(describe_source("auto:call"), "auto (call)");
        s.apply(
            r#"{"event":"mode","active":"normal","source":"manual","until":null,"available":[]}"#,
        );
        assert!(s.mode.unwrap().is_normal());
    }

    #[test]
    fn layout_and_mode_lists_parse() {
        let v: Value = serde_json::from_str(r#"[{"name":"tile","label":"Tile","key":"Super+T","icon":"T","description":"master left"},{"label":"no name"}]"#).unwrap();
        let l = parse_layouts(&v);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].key, "Super+T");
        let v: Value = serde_json::from_str(r#"[{"name":"focus","label":"Focus","icon":"F","description":"DND","active":true,"takes_minutes":true},{"name":"game","label":"Game"}]"#).unwrap();
        let m = parse_modes(&v);
        assert!(m[0].active && m[0].takes_minutes);
        assert!(!m[1].takes_minutes);
    }

    #[test]
    fn the_bar_field_follows_the_mode() {
        let mut s = State::default();
        s.apply(r#"{"event":"mode","active":"strict","source":"manual","until":null,"available":[],"bar":"strict"}"#);
        let m = s.mode.clone().unwrap();
        assert_eq!(bar_mode_of(&m, &[]), BarMode::Strict);
        // An event without the field: the list decides.
        s.apply(
            r#"{"event":"mode","active":"focus","source":"manual","until":null,"available":[]}"#,
        );
        let m = s.mode.clone().unwrap();
        let list = parse_modes(
            &serde_json::from_str(r#"[{"name":"focus","label":"Focus","bar":"quiet","nirufont":"mode-focus"},{"name":"mine","custom":true}]"#)
                .unwrap(),
        );
        assert_eq!(bar_mode_of(&m, &list), BarMode::Quiet);
        assert_eq!(bar_mode_of(&m, &[]), BarMode::Full);
        assert_eq!(list[0].nirufont, "mode-focus");
        assert!(list[1].custom && !list[0].custom);
        // The default mode under every name is a full bar.
        for name in ["default", "normal", "clear", ""] {
            let m = Mode {
                active: name.into(),
                bar: "strict".into(),
                ..Mode::default()
            };
            assert!(m.is_normal());
            assert_eq!(bar_mode_of(&m, &[]), BarMode::Full);
        }
    }

    #[test]
    fn backoff_grows_and_is_capped() {
        assert_eq!(backoff(0, false), Duration::from_millis(250));
        assert_eq!(backoff(2, false), Duration::from_millis(1000));
        assert_eq!(backoff(20, false), Duration::from_secs(30));
        assert_eq!(backoff(0, true), Duration::from_secs(600));
        assert!(unsupported("niructl: unknown command subscribe"));
        assert!(!unsupported("cannot reach niruwm"));
    }
}
