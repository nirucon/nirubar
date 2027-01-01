//! NIRUVAULT companion: one status icon for the sync of DAW projects and
//! sample libraries, and a panel with the projects that need a look.
//!
//! The NIRUVAULT agent replaces `$XDG_RUNTIME_DIR/niruvault/bar.json`
//! atomically on every change (its whole picture: summary, transfer,
//! projects). The bar watches that folder through inotify and re-reads the
//! file only when its time or size changed, so an idle vault costs nothing.
//! A file left by an agent that is gone is recognised by the agent's pid
//! file. Without NIRUVAULT (or with it switched off) the module draws
//! nothing.
use std::path::PathBuf;
use std::time::SystemTime;

/// What the icon says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// Not installed, no file, or switched off on this computer.
    Hidden,
    /// Everything is the same as the vault.
    Ok,
    /// Sending (`up = true`) or fetching.
    Syncing { up: bool },
    /// A conflict, an error, a held folder or a trashed project.
    Attention,
    /// The server cannot be reached; changes wait.
    Offline,
    /// Paused by the owner.
    Paused,
    /// The file is there but the agent that wrote it is not running.
    AgentDown,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub status: String,
    pub detail: String,
    pub lock_host: Option<String>,
    pub lock_mine: bool,
    pub kind: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transfer {
    pub project: String,
    pub up: bool,
    pub done: u64,
    pub total: u64,
}

/// NIRUVAULT 0.3: the NIRUDAW library (presets, templates, phrases, kits,
/// keys and desk settings kept the same on every computer).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Library {
    pub on: bool,
    pub items: u64,
    /// Changes from other computers that wait until NIRUDAW is closed.
    pub waiting: u64,
    pub status: String,
    pub detail: String,
}

/// The library's id among the projects (shown on its own line).
pub const LIBRARY_ID: &str = "nirudaw-library";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub summary: String,
    pub server: String,
    pub host: String,
    pub enabled: bool,
    pub online: bool,
    pub paused: bool,
    pub last_sync: i64,
    pub transfer: Option<Transfer>,
    pub held: Vec<String>,
    pub projects: Vec<Project>,
    pub library: Option<Library>,
}

/// The folder of the agent's files, for the bar's file watch.
pub(crate) fn state_folder() -> Option<PathBuf> {
    let run = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())?;
    Some(run.join("niruvault"))
}

fn s(v: &serde_json::Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

pub fn parse(text: &str) -> Option<State> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let summary = v.get("summary")?.as_str()?.to_string();
    let transfer = v
        .get("transfer")
        .filter(|t| !t.is_null())
        .map(|t| Transfer {
            project: s(t, "project"),
            up: s(t, "dir") == "up",
            done: t.get("done").and_then(|x| x.as_u64()).unwrap_or(0),
            total: t.get("total").and_then(|x| x.as_u64()).unwrap_or(0),
        });
    let projects = v
        .get("projects")
        .and_then(|p| p.as_array())
        .map(|a| {
            a.iter()
                .map(|p| {
                    let lock = p.get("lock").filter(|l| !l.is_null());
                    Project {
                        id: s(p, "id"),
                        name: s(p, "name"),
                        status: s(p, "status"),
                        detail: s(p, "detail"),
                        lock_host: lock.map(|l| s(l, "host")).filter(|h| !h.is_empty()),
                        lock_mine: lock
                            .and_then(|l| l.get("mine"))
                            .and_then(|m| m.as_bool())
                            .unwrap_or(false),
                        kind: s(p, "kind"),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    Some(State {
        summary,
        server: s(&v, "server"),
        host: s(&v, "host"),
        enabled: v.get("enabled").and_then(|x| x.as_bool()).unwrap_or(true),
        online: v.get("online").and_then(|x| x.as_bool()).unwrap_or(false),
        paused: v.get("paused").and_then(|x| x.as_bool()).unwrap_or(false),
        last_sync: v.get("last_sync").and_then(|x| x.as_i64()).unwrap_or(0),
        transfer,
        held: v
            .get("held")
            .and_then(|h| h.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default(),
        projects,
        library: v.get("library").filter(|l| l.is_object()).map(|l| Library {
            on: l.get("on").and_then(|x| x.as_bool()).unwrap_or(false),
            items: l.get("items").and_then(|x| x.as_u64()).unwrap_or(0),
            waiting: l.get("waiting").and_then(|x| x.as_u64()).unwrap_or(0),
            status: s(l, "status"),
            detail: s(l, "detail"),
        }),
    })
}

/// The NIRUDAW library's line in the panel.
pub fn library_line(l: &Library) -> String {
    if !l.on {
        return "NIRUDAW library: off on this computer".into();
    }
    if l.waiting > 0 {
        let s = if l.waiting == 1 { "" } else { "s" };
        return format!(
            "NIRUDAW library: {} change{s} wait until NIRUDAW is closed",
            l.waiting
        );
    }
    let what = match l.status.as_str() {
        "in-sync" | "" | "new" => "in sync",
        st => words(st),
    };
    let s = if l.items == 1 { "" } else { "s" };
    format!("NIRUDAW library: {what} ({} item{s})", l.items)
}

/// The icon's state from the agent's picture.
pub fn classify(state: &State, agent_alive: bool) -> View {
    if !state.enabled || state.summary == "off" {
        return View::Hidden;
    }
    if !agent_alive {
        return View::AgentDown;
    }
    match state.summary.as_str() {
        "attention" => View::Attention,
        "paused" => View::Paused,
        "offline" => View::Offline,
        "syncing" => View::Syncing {
            up: state.transfer.as_ref().map(|t| t.up).unwrap_or(false)
                || state.projects.iter().any(|p| p.status == "uploading"),
        },
        _ => View::Ok,
    }
}

/// Whether the agent that writes the file runs (its pid file names a live
/// process). No pid file (an older agent): trust the file.
fn agent_alive(dir: &std::path::Path) -> bool {
    match std::fs::read_to_string(dir.join("agent.pid")) {
        Ok(t) => t
            .trim()
            .parse::<u32>()
            .ok()
            .is_some_and(|pid| std::path::Path::new(&format!("/proc/{pid}")).exists()),
        Err(_) => true,
    }
}

/// The parsed file and the (mtime, size) it was parsed from.
pub struct Reader {
    dir: Option<PathBuf>,
    seen: Option<(SystemTime, u64)>,
    state: Option<State>,
}

impl Reader {
    pub fn new() -> Self {
        Self::at(state_folder())
    }

    pub(crate) fn at(dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            seen: None,
            state: None,
        }
    }

    fn refresh(&mut self) {
        let Some(path) = self.dir.as_ref().map(|d| d.join("bar.json")) else {
            self.state = None;
            return;
        };
        let meta = std::fs::metadata(&path)
            .ok()
            .map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()));
        if meta.is_none() {
            self.seen = None;
            self.state = None;
            return;
        }
        if meta == self.seen {
            return;
        }
        self.seen = meta;
        self.state = std::fs::read_to_string(&path).ok().and_then(|t| parse(&t));
    }

    pub fn view(&mut self) -> View {
        self.refresh();
        match (&self.state, &self.dir) {
            (Some(s), Some(d)) => classify(s, agent_alive(d)),
            _ => View::Hidden,
        }
    }

    pub fn state(&self) -> Option<&State> {
        self.state.as_ref()
    }

    /// The transfer's progress, 0..=1, while one runs.
    pub fn progress(&self) -> Option<f32> {
        let t = self.state.as_ref()?.transfer.as_ref()?;
        (t.total > 0).then(|| (t.done as f32 / t.total as f32).clamp(0.0, 1.0))
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// "just now", "5 min ago", "3 h ago", "2 d ago", "never".
pub fn ago(t: i64, now: i64) -> String {
    if t <= 0 {
        return "never".into();
    }
    let d = (now - t).max(0);
    if d < 60 {
        "just now".into()
    } else if d < 3600 {
        format!("{} min ago", d / 60)
    } else if d < 86_400 {
        format!("{} h ago", d / 3600)
    } else {
        format!("{} d ago", d / 86_400)
    }
}

/// How much a project's state asks for a look: lower first.
fn rank(p: &Project) -> u8 {
    match p.status.as_str() {
        "conflict" => 0,
        "error" => 1,
        "trashed" => 2,
        "uploading" | "downloading" => 3,
        "newer" => 4,
        _ if p.lock_host.is_some() && !p.lock_mine => 5,
        "local-changes" | "offline" => 6,
        "missing" | "remote" | "new" => 7,
        _ => 9,
    }
}

fn words(status: &str) -> &'static str {
    match status {
        "in-sync" => "in sync",
        "local-changes" => "changes to send",
        "newer" => "newer version waiting",
        "uploading" => "sending",
        "downloading" => "fetching",
        "conflict" => "conflict",
        "error" => "error",
        "offline" => "waiting for the server",
        "remote" => "only on the server",
        "missing" => "missing here",
        "trashed" => "in the server's trash",
        "new" => "new",
        _ => "unknown",
    }
}

/// The most rows of projects the panel lists.
pub const MAX_ROWS: usize = 8;

/// The projects worth a line in the panel, most urgent first.
pub fn notable(state: &State) -> Vec<&Project> {
    let mut v: Vec<&Project> = state
        .projects
        .iter()
        .filter(|p| rank(p) < 9 && p.id != LIBRARY_ID)
        .collect();
    v.sort_by(|a, b| rank(a).cmp(&rank(b)).then(a.id.cmp(&b.id)));
    v
}

fn size(n: u64) -> String {
    crate::menus::size(n)
}

/// The panel's information lines.
pub fn detail(view: View, state: Option<&State>, now: i64) -> Vec<String> {
    let Some(st) = state else {
        return vec!["NIRUVAULT is not running".into()];
    };
    let server = if st.server.is_empty() {
        "the server".to_string()
    } else {
        st.server.clone()
    };
    let synced = format!("synced {}", ago(st.last_sync, now));
    let mut lines = vec![match view {
        View::Ok => format!("In sync with {server}, {synced}"),
        View::Syncing { up: true } => format!("Sending to {server}"),
        View::Syncing { up: false } => format!("Fetching from {server}"),
        View::Attention => format!("Needs a look, {synced}"),
        View::Offline => format!("{server} is not reachable; changes wait ({synced})"),
        View::Paused => format!("Paused, {synced}"),
        View::AgentDown => "The NIRUVAULT agent is not running".into(),
        View::Hidden => "Off on this computer".into(),
    }];
    if let Some(t) = &st.transfer {
        let pct = (t.done * 100)
            .checked_div(t.total)
            .map(|p| format!(" ({p}%)"))
            .unwrap_or_default();
        lines.push(format!(
            "{} {}: {} of {}{pct}",
            if t.up { "Sending" } else { "Fetching" },
            short_name(st, &t.project),
            size(t.done),
            size(t.total)
        ));
    }
    for h in &st.held {
        lines.push(format!("Held: {h}"));
    }
    let list = notable(st);
    if list.is_empty() {
        let shown = || st.projects.iter().filter(|p| p.id != LIBRARY_ID);
        let libs = shown().filter(|p| p.kind == "library").count();
        let projects = shown().count() - libs;
        let mut parts = Vec::new();
        if projects > 0 {
            let s = if projects == 1 { "" } else { "s" };
            parts.push(format!("{projects} project{s}"));
        }
        if libs > 0 {
            let s = if libs == 1 { "library" } else { "libraries" };
            parts.push(format!("{libs} {s}"));
        }
        if !parts.is_empty() {
            lines.push(format!("{} in sync", parts.join(" and ")));
        }
    }
    for p in list.iter().take(MAX_ROWS) {
        let mut what = words(&p.status).to_string();
        if let (Some(h), false) = (&p.lock_host, p.lock_mine) {
            if p.status == "in-sync" {
                what = format!("open on {h}");
            } else {
                what.push_str(&format!(", open on {h}"));
            }
        }
        lines.push(format!("{}: {what}", p.name));
    }
    if list.len() > MAX_ROWS {
        lines.push(format!("{} more in NIRUVAULT", list.len() - MAX_ROWS));
    }
    if let Some(l) = &st.library {
        lines.push(library_line(l));
    }
    lines
}

fn short_name(st: &State, id: &str) -> String {
    st.projects
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.name.clone())
        .unwrap_or_else(|| id.rsplit('/').next().unwrap_or(id).to_string())
}

/// The bar text without Nirufont: short words.
pub fn plain(view: View) -> &'static str {
    match view {
        View::Hidden => "",
        View::Ok => "vault",
        View::Syncing { up: true } => "vault \u{2191}",
        View::Syncing { up: false } => "vault \u{2193}",
        View::Attention => "vault!",
        View::Offline => "vault off",
        View::Paused => "vault paused",
        View::AgentDown => "vault?",
    }
}

pub(crate) fn now() -> i64 {
    now_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"{"agent":"0.1.0","host":"othala","server":"nifelheim","enabled":true,
      "online":true,"paused":false,"summary":"attention","last_sync":1000,
      "transfer":{"project":"reaper/TFO 2027","dir":"up","done":50000000,"total":200000000},
      "held":[],"projects":[
        {"id":"reaper/A","name":"A","kind":"project","status":"in-sync"},
        {"id":"reaper/TFO 2027","name":"TFO 2027","kind":"project","status":"uploading"},
        {"id":"reaper/Song","name":"Song","kind":"project","status":"conflict","detail":"x"},
        {"id":"nirudaw/Live","name":"Live","kind":"project","status":"in-sync",
         "lock":{"host":"niruxwork","app":"nirudaw","since":5,"mine":false}},
        {"id":"samples","name":"samples","kind":"library","status":"newer"}]}"#;

    #[test]
    fn hidden_without_the_file_or_when_off() {
        let dir = std::env::temp_dir().join(format!("nirubar-vault-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut r = Reader::at(Some(dir.clone()));
        assert_eq!(r.view(), View::Hidden);
        assert_eq!(Reader::at(None).view(), View::Hidden);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("bar.json"),
            r#"{"summary":"off","enabled":false,"projects":[]}"#,
        )
        .unwrap();
        assert_eq!(r.view(), View::Hidden);
        // Written by an agent that is gone.
        std::fs::write(dir.join("agent.pid"), "999999999").unwrap();
        std::fs::write(dir.join("bar.json"), FILE).unwrap();
        assert_eq!(r.view(), View::AgentDown);
        std::fs::write(dir.join("agent.pid"), std::process::id().to_string()).unwrap();
        // Same size and maybe the same second: the reader must look again
        // because the pid check is not cached.
        assert_eq!(r.view(), View::Attention);
        assert_eq!(r.progress(), Some(0.25));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_summary_has_its_view() {
        let mut st = parse(FILE).unwrap();
        assert_eq!(classify(&st, true), View::Attention);
        for (summary, want) in [
            ("ok", View::Ok),
            ("paused", View::Paused),
            ("offline", View::Offline),
            ("syncing", View::Syncing { up: true }),
        ] {
            st.summary = summary.into();
            assert_eq!(classify(&st, true), want, "{summary}");
        }
        st.transfer.as_mut().unwrap().up = false;
        st.projects.retain(|p| p.status != "uploading");
        assert_eq!(classify(&st, true), View::Syncing { up: false });
        assert_eq!(classify(&st, false), View::AgentDown);
        assert!(parse("not json").is_none());
    }

    #[test]
    fn the_panel_lists_what_needs_a_look_first_and_caps_the_list() {
        let mut st = parse(FILE).unwrap();
        let lines = detail(View::Attention, Some(&st), 1000 + 300);
        assert_eq!(lines[0], "Needs a look, synced 5 min ago");
        assert_eq!(lines[1], "Sending TFO 2027: 50 MB of 200 MB (25%)");
        assert_eq!(lines[2], "Song: conflict");
        assert_eq!(lines[3], "TFO 2027: sending");
        assert_eq!(lines[4], "samples: newer version waiting");
        assert_eq!(lines[5], "Live: open on niruxwork");
        assert_eq!(lines.len(), 6, "{lines:?}");
        for i in 0..12 {
            st.projects.push(Project {
                id: format!("reaper/P{i:02}"),
                name: format!("P{i:02}"),
                status: "newer".into(),
                ..Project::default()
            });
        }
        let lines = detail(View::Attention, Some(&st), 2000);
        assert_eq!(
            lines.last().unwrap(),
            &format!("{} more in NIRUVAULT", 16 - MAX_ROWS)
        );
        st.projects.clear();
        st.transfer = None;
        assert_eq!(
            detail(View::Ok, Some(&st), 1000)[0],
            "In sync with nifelheim, synced just now"
        );
        let mut st = parse(FILE).unwrap();
        st.transfer = None;
        for p in &mut st.projects {
            p.status = "in-sync".into();
            p.lock_host = None;
        }
        assert_eq!(
            detail(View::Ok, Some(&st), 1000)[1],
            "4 projects and 1 library in sync"
        );
    }

    #[test]
    fn the_nirudaw_library_has_its_own_line() {
        let file = r#"{"summary":"ok","server":"nifelheim","enabled":true,"online":true,"last_sync":1000,
          "projects":[{"id":"reaper/A","name":"A","kind":"project","status":"in-sync"},
            {"id":"nirudaw-library","name":"NIRUDAW library","kind":"library","status":"newer"}],
          "library":{"on":true,"items":42,"waiting":2,"status":"newer","detail":"x"}}"#;
        let mut st = parse(file).unwrap();
        let lines = detail(View::Ok, Some(&st), 1000);
        assert_eq!(lines[1], "1 project in sync", "{lines:?}");
        assert_eq!(
            lines.last().unwrap(),
            "NIRUDAW library: 2 changes wait until NIRUDAW is closed"
        );
        let l = st.library.as_mut().unwrap();
        l.waiting = 0;
        l.status = "in-sync".into();
        assert_eq!(library_line(l), "NIRUDAW library: in sync (42 items)");
        l.on = false;
        assert_eq!(library_line(l), "NIRUDAW library: off on this computer");
        // An older agent without the field: no line.
        let old = parse(FILE).unwrap();
        assert!(old.library.is_none());
        assert!(!detail(View::Attention, Some(&old), 1000)
            .iter()
            .any(|l| l.contains("NIRUDAW library")));
    }

    #[test]
    fn ago_reads_well() {
        assert_eq!(ago(0, 100), "never");
        assert_eq!(ago(100, 130), "just now");
        assert_eq!(ago(100, 100 + 7200), "2 h ago");
        assert_eq!(ago(100, 100 + 3 * 86_400), "3 d ago");
    }
}
