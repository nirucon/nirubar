//! NIRUREMOTE in the bar: remote sessions from both sides.
//!
//! Client side (the `remote` module): while this machine views others, one
//! long-lived `niruremote sessions --watch --json` child prints a JSON line
//! per change and at most one stats line a second. It prints nothing while
//! there is no session, so an idle bar costs nothing: the reader thread
//! sleeps in poll(2) on the child's stdout and a stop pipe.
//!
//! - The child runs only while `niruremote` is on `PATH`. Without it, the
//!   thread sleeps on inotify watches of the `PATH` folders and starts the
//!   child when the program appears (an install or update).
//! - When the child ends, the sessions are cleared and it is started again
//!   after a backoff (1 s, doubling to 60 s; reset after a long run). A
//!   NIRUREMOTE without `sessions --watch` (0.2) fails at once without a
//!   line; after two such failures the thread waits for the program to
//!   change on disk instead of retrying.
//!
//! Host side (the privacy module): while this machine is being viewed. The
//! sessions NIRUREMOTE serves keep a record in its runtime folder
//! (`$NIRUREMOTE_RUNTIME_DIR`, else `$XDG_RUNTIME_DIR/niruremote`). An inotify
//! watch on that folder wakes one `niruremote host sessions --json` query,
//! at most once a second; nothing is read while nothing changes there.
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The program the bar runs.
pub const PROGRAM: &str = "niruremote";

/// Link statistics of a client session.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
pub struct Stats {
    #[serde(default)]
    pub rtt_ms: Option<f64>,
    #[serde(default)]
    pub fps: Option<f64>,
    #[serde(default)]
    pub kbps: Option<f64>,
    #[serde(default)]
    pub codec: Option<String>,
    /// Packet or frame loss in percent.
    #[serde(default)]
    pub loss: Option<f64>,
}

/// One session this machine views (`niruremote sessions --json`).
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
pub struct Session {
    pub id: String,
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub stats: Stats,
}

impl Session {
    /// `othala (my screen)`, `winhost (rdp)`.
    pub fn title(&self) -> String {
        let target = if self.target.is_empty() {
            self.id.as_str()
        } else {
            self.target.as_str()
        };
        let what = match (self.protocol.as_str(), self.kind.as_str()) {
            ("" | "nirux", "screen") => "screen".to_string(),
            ("" | "nirux", "desktop") => "own desktop".to_string(),
            ("" | "nirux", "") => String::new(),
            ("" | "nirux", kind) => kind.to_string(),
            (protocol, _) => protocol.to_ascii_uppercase(),
        };
        if what.is_empty() {
            target.to_string()
        } else {
            format!("{target} ({what})")
        }
    }

    /// The link and the stream, as two short lines for the panel (it is
    /// about 40 characters wide): `23 ms · 60 fps · 4.2 Mbit/s` and
    /// `h264 · 0.5% loss`, the parts that are known. The second may be
    /// empty.
    pub fn stats_lines(&self) -> (String, String) {
        let s = &self.stats;
        let mut link = Vec::new();
        if let Some(rtt) = s.rtt_ms {
            link.push(format!("{} ms", rtt.round() as i64));
        }
        if let Some(fps) = s.fps {
            link.push(format!("{} fps", fps.round() as i64));
        }
        if let Some(kbps) = s.kbps {
            link.push(if kbps >= 1000.0 {
                format!("{:.1} Mbit/s", kbps / 1000.0)
            } else {
                format!("{} kbit/s", kbps.round() as i64)
            });
        }
        let mut stream = Vec::new();
        if let Some(codec) = s.codec.as_deref().filter(|c| !c.is_empty()) {
            stream.push(codec.chars().take(16).collect::<String>());
        }
        if let Some(loss) = s.loss.filter(|l| *l > 0.0) {
            stream.push(format!("{loss:.1}% loss"));
        }
        if link.is_empty() && stream.is_empty() {
            return ("connecting…".into(), String::new());
        }
        (link.join(" · "), stream.join(" · "))
    }
}

/// How the link of a session is doing, from its latest stats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Health {
    Unknown,
    Good,
    Fair,
    Poor,
}

impl Health {
    pub fn of(stats: &Stats) -> Self {
        let (Some(rtt), loss) = (stats.rtt_ms, stats.loss.unwrap_or(0.0)) else {
            return if stats.loss.unwrap_or(0.0) >= 5.0 {
                Health::Poor
            } else {
                Health::Unknown
            };
        };
        let fps = stats.fps.unwrap_or(30.0);
        if rtt >= 250.0 || loss >= 5.0 || fps < 8.0 {
            Health::Poor
        } else if rtt >= 100.0 || loss >= 1.0 || fps < 20.0 {
            Health::Fair
        } else {
            Health::Good
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Health::Unknown => "link unknown",
            Health::Good => "good link",
            Health::Fair => "fair link",
            Health::Poor => "poor link",
        }
    }
}

/// The worst link among the sessions (the one the bar's colour shows).
pub fn worst(sessions: &[Session]) -> Health {
    sessions
        .iter()
        .map(|s| Health::of(&s.stats))
        .max()
        .unwrap_or(Health::Unknown)
}

/// Apply one line of `sessions --watch --json` to the list.
///
/// Accepted shapes, so a later NIRUREMOTE can choose either:
/// - an array: the whole list;
/// - `{"sessions":[…]}`: the whole list;
/// - `{"event":"ended"|"removed"|"disconnected","id":…}`: one session ended;
/// - any other object with an `id` (optionally under `"session"`): that
///   session started or has new stats.
///
/// Returns false for a line that is not one of these (it is ignored).
pub fn apply_line(sessions: &mut Vec<Session>, line: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
        return false;
    };
    let list = match &value {
        serde_json::Value::Array(_) => Some(&value),
        serde_json::Value::Object(map) => map.get("sessions").filter(|v| v.is_array()),
        _ => return false,
    };
    if let Some(list) = list {
        let Ok(list) = serde_json::from_value::<Vec<Session>>(list.clone()) else {
            return false;
        };
        *sessions = list.into_iter().filter(|s| !s.id.is_empty()).collect();
        return true;
    }
    let event = value
        .get("event")
        .and_then(|e| e.as_str())
        .unwrap_or_default();
    let body = value.get("session").unwrap_or(&value);
    let Some(id) = body.get("id").and_then(|i| i.as_str()).map(str::to_string) else {
        return false;
    };
    if matches!(event, "ended" | "removed" | "disconnected" | "end" | "stop") {
        sessions.retain(|s| s.id != id);
        return true;
    }
    let Ok(mut session) = serde_json::from_value::<Session>(body.clone()) else {
        return false;
    };
    match sessions.iter_mut().find(|s| s.id == id) {
        Some(old) => {
            // A stats update may carry only the id and the stats.
            if session.target.is_empty() {
                session.target = std::mem::take(&mut old.target);
            }
            if session.kind.is_empty() {
                session.kind = std::mem::take(&mut old.kind);
            }
            if session.protocol.is_empty() {
                session.protocol = std::mem::take(&mut old.protocol);
            }
            *old = session;
        }
        None => sessions.push(session),
    }
    true
}

/// One session this machine serves (`niruremote host sessions --json`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostSession {
    pub id: String,
    /// Who views: a user, a machine or both, as NIRUREMOTE names them.
    pub who: String,
    /// What they see: the screen, an own desktop, a monitor.
    pub what: String,
}

fn text_of(value: &serde_json::Value, keys: &[&str]) -> String {
    keys.iter()
        .filter_map(|k| value.get(*k))
        .find_map(|v| match v {
            serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
            serde_json::Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .unwrap_or_default()
}

/// Parse `host sessions --json`: an array, or `{"sessions":[…]}`.
pub fn parse_host(text: &str) -> Option<Vec<HostSession>> {
    let value: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
    let list = match &value {
        serde_json::Value::Array(list) => list,
        serde_json::Value::Object(map) => map.get("sessions")?.as_array()?,
        _ => return None,
    };
    Some(
        list.iter()
            .filter_map(|entry| {
                let id = text_of(entry, &["id"]);
                if id.is_empty() {
                    return None;
                }
                // A detached own desktop keeps running with nobody viewing it
                // (`pid` 0, `attached` false): not a viewer.
                let detached = entry.get("attached").and_then(|a| a.as_bool()) == Some(false)
                    || entry.get("pid").and_then(|p| p.as_u64()) == Some(0);
                if detached {
                    return None;
                }
                let user = text_of(entry, &["user", "who"]);
                let machine = text_of(entry, &["client", "from", "peer", "host"]);
                let who = match (user.is_empty(), machine.is_empty()) {
                    (false, false) if !machine.contains('@') => format!("{user}@{machine}"),
                    (_, false) => machine,
                    (false, true) => user,
                    (true, true) => "someone".into(),
                };
                let kind = text_of(entry, &["kind"]);
                let mut what = match kind.as_str() {
                    "desktop" => "own desktop".to_string(),
                    "screen" | "" => "screen".to_string(),
                    other => other.to_string(),
                };
                let monitor = text_of(entry, &["monitor"]);
                if !monitor.is_empty() && monitor != "all" {
                    what.push_str(&format!(", monitor {monitor}"));
                }
                let protocol = text_of(entry, &["protocol"]);
                if !protocol.is_empty() && protocol != "nirux" {
                    what.push_str(&format!(" over {}", protocol.to_ascii_uppercase()));
                }
                let who = who.chars().take(28).collect();
                Some(HostSession { id, who, what })
            })
            .collect(),
    )
}

/// The first `niruremote` on `PATH`.
pub fn find_program() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(PROGRAM))
        .find(|candidate| is_executable(candidate))
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// NIRUREMOTE's runtime folder, where served sessions keep their records.
pub fn runtime_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("NIRUREMOTE_RUNTIME_DIR") {
        return Some(PathBuf::from(dir));
    }
    std::env::var_os("XDG_RUNTIME_DIR").map(|dir| PathBuf::from(dir).join("niruremote"))
}

// ---------------------------------------------------------------------------
// Small Linux helpers.

fn owned(fd: libc::c_int) -> Option<OwnedFd> {
    // SAFETY: a fresh descriptor (checked) that nothing else owns.
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
}

fn inotify() -> Option<OwnedFd> {
    // SAFETY: plain syscall; the result is checked.
    owned(unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) })
}

fn add_watch(fd: &OwnedFd, path: &Path, mask: u32) -> Option<i32> {
    let path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    // SAFETY: valid descriptor and NUL-terminated path.
    let wd = unsafe { libc::inotify_add_watch(fd.as_raw_fd(), path.as_ptr(), mask) };
    (wd >= 0).then_some(wd)
}

/// Read every pending inotify event: the watch descriptors and names.
fn drain_inotify(fd: RawFd) -> Vec<(i32, String)> {
    let mut out = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        // SAFETY: reading into a local buffer of the given size.
        let read = unsafe { libc::read(fd, buffer.as_mut_ptr() as *mut _, buffer.len()) };
        if read <= 0 {
            break;
        }
        let header = std::mem::size_of::<libc::inotify_event>();
        let mut offset = 0usize;
        while offset + header <= read as usize {
            // SAFETY: the kernel writes whole events; read_unaligned copes
            // with the byte buffer's alignment.
            let event: libc::inotify_event =
                unsafe { std::ptr::read_unaligned(buffer.as_ptr().add(offset) as *const _) };
            let start = offset + header;
            let end = (start + event.len as usize).min(read as usize);
            let name = buffer[start..end]
                .split(|b| *b == 0)
                .next()
                .unwrap_or_default();
            out.push((event.wd, String::from_utf8_lossy(name).into_owned()));
            offset = end;
        }
    }
    out
}

/// Wait for any of `fds` (or `timeout`); returns which ones are readable,
/// or `None` on an error other than an interrupt.
fn wait(fds: &[RawFd], timeout: Option<Duration>) -> Option<Vec<bool>> {
    let mut polls: Vec<libc::pollfd> = fds
        .iter()
        .map(|&fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();
    let timeout = timeout.map_or(-1, |t| t.as_millis().clamp(0, i32::MAX as u128) as i32);
    // SAFETY: the pollfd array lives for the call.
    let ready = unsafe { libc::poll(polls.as_mut_ptr(), polls.len() as libc::nfds_t, timeout) };
    if ready < 0 {
        if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            return Some(vec![false; fds.len()]);
        }
        return None;
    }
    Some(polls.iter().map(|p| p.revents != 0).collect())
}

fn spawn_child(program: &Path, args: &[&str], piped: bool) -> Option<Child> {
    let mut command = Command::new(program);
    let parent = std::process::id();
    // SAFETY: only async-signal-safe calls between fork and exec.
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::getppid() as u32 != parent {
                return Err(std::io::Error::from_raw_os_error(libc::ECHILD));
            }
            Ok(())
        });
    }
    command
        .args(args)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(if piped { Stdio::piped() } else { Stdio::null() })
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

fn stop_child(child: &mut Child) {
    // SAFETY: signals the child's own process group.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn set_nonblocking(fd: RawFd) -> bool {
    // SAFETY: fcntl on a descriptor this process owns.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    flags >= 0 && unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } >= 0
}

/// A thread stopped through a pipe when the module goes away.
struct Thread {
    stop: (RawFd, RawFd),
    handle: Option<JoinHandle<()>>,
}

impl Thread {
    fn start(name: &str, body: impl FnOnce(RawFd) + Send + 'static) -> Option<Self> {
        let mut fds = [0i32; 2];
        // SAFETY: plain syscall into a local array.
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
            return None;
        }
        let read = fds[0];
        match std::thread::Builder::new()
            .name(name.into())
            .spawn(move || body(read))
        {
            Ok(handle) => Some(Self {
                stop: (fds[0], fds[1]),
                handle: Some(handle),
            }),
            Err(_) => {
                // SAFETY: closing the pipe this function made.
                unsafe {
                    libc::close(fds[0]);
                    libc::close(fds[1]);
                }
                None
            }
        }
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        // SAFETY: the pipe stays open until the thread has been joined.
        unsafe {
            let byte = [1u8];
            libc::write(self.stop.1, byte.as_ptr() as *const _, 1);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        unsafe {
            libc::close(self.stop.0);
            libc::close(self.stop.1);
        }
    }
}

// ---------------------------------------------------------------------------
// Client side.

/// The longest pause between two starts of the watch child.
const BACKOFF_MAX: Duration = Duration::from_secs(60);
/// A run this long counts as healthy: the next backoff starts at 1 s again.
const HEALTHY_RUN: Duration = Duration::from_secs(60);
/// A longer line is not NIRUREMOTE's; it is dropped.
const MAX_LINE: usize = 256 * 1024;

/// What the client reader knows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClientState {
    pub sessions: Vec<Session>,
    /// Whether `niruremote` was found on `PATH`.
    pub installed: bool,
}

fn publish<T: PartialEq>(shared: &Mutex<T>, value: T) {
    let Ok(mut current) = shared.lock() else {
        return;
    };
    if *current == value {
        return;
    }
    *current = value;
    drop(current);
    crate::wake_update();
}

/// Sleep until `niruremote` appears or changes in a `PATH` folder, or stop.
/// Returns false when the thread should end.
fn wait_for_program(stop: RawFd, then: Option<Duration>) -> bool {
    let Some(fd) = inotify() else {
        // No inotify: look again after the longest backoff.
        return wait(&[stop], Some(then.unwrap_or(BACKOFF_MAX))).is_some_and(|ready| !ready[0]);
    };
    let mask = libc::IN_CREATE | libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE | libc::IN_ATTRIB;
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            add_watch(&fd, &dir, mask);
        }
    }
    let started = Instant::now();
    loop {
        let left = then.map(|t| t.saturating_sub(started.elapsed()));
        if left == Some(Duration::ZERO) {
            return true;
        }
        let Some(ready) = wait(&[stop, fd.as_raw_fd()], left) else {
            return false;
        };
        if ready[0] {
            return false;
        }
        if ready[1]
            && drain_inotify(fd.as_raw_fd())
                .iter()
                .any(|(_, name)| name == PROGRAM)
        {
            // Let an installer finish writing and setting the mode.
            return wait(&[stop], Some(Duration::from_millis(300))).is_some_and(|r| !r[0]);
        }
    }
}

/// How one run of the watch child ended.
enum RunEnd {
    Stop,
    /// It ended; `lines` were read in `ran`.
    Ended {
        lines: usize,
        ran: Duration,
    },
}

fn run_watch(program: &Path, stop: RawFd, shared: &Mutex<ClientState>) -> RunEnd {
    let started = Instant::now();
    let Some(mut child) = spawn_child(program, &["sessions", "--watch", "--json"], true) else {
        return RunEnd::Ended {
            lines: 0,
            ran: started.elapsed(),
        };
    };
    let stdout: Option<ChildStdout> = child.stdout.take();
    let Some(mut stdout) = stdout.filter(|s| set_nonblocking(s.as_raw_fd())) else {
        stop_child(&mut child);
        return RunEnd::Ended {
            lines: 0,
            ran: started.elapsed(),
        };
    };
    let mut sessions: Vec<Session> = Vec::new();
    let mut pending: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 16 * 1024];
    let mut lines = 0usize;
    let end = loop {
        let Some(ready) = wait(&[stop, stdout.as_raw_fd()], None) else {
            break RunEnd::Stop;
        };
        if ready[0] {
            break RunEnd::Stop;
        }
        if !ready[1] {
            continue;
        }
        let mut closed = false;
        let mut changed = false;
        loop {
            match stdout.read(&mut chunk) {
                Ok(0) => {
                    closed = true;
                    break;
                }
                Ok(n) => {
                    pending.extend_from_slice(&chunk[..n]);
                    while let Some(at) = pending.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = pending.drain(..=at).collect();
                        let line = String::from_utf8_lossy(&line);
                        if line.trim().is_empty() {
                            continue;
                        }
                        lines += 1;
                        changed |= apply_line(&mut sessions, &line);
                    }
                    if pending.len() > MAX_LINE {
                        pending.clear();
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => {
                    closed = true;
                    break;
                }
            }
        }
        if changed {
            publish(
                shared,
                ClientState {
                    sessions: sessions.clone(),
                    installed: true,
                },
            );
        }
        if closed {
            break RunEnd::Ended {
                lines,
                ran: started.elapsed(),
            };
        }
    };
    stop_child(&mut child);
    end
}

fn client_worker(shared: Arc<Mutex<ClientState>>, stop: RawFd) {
    let mut backoff = Duration::from_secs(1);
    let mut quick_failures = 0u32;
    loop {
        let Some(program) = find_program() else {
            publish(&shared, ClientState::default());
            if !wait_for_program(stop, None) {
                return;
            }
            continue;
        };
        publish(
            &shared,
            ClientState {
                sessions: shared
                    .lock()
                    .map(|s| s.sessions.clone())
                    .unwrap_or_default(),
                installed: true,
            },
        );
        match run_watch(&program, stop, &shared) {
            RunEnd::Stop => return,
            RunEnd::Ended { lines, ran } => {
                // Whatever the child knew is gone with it.
                publish(
                    &shared,
                    ClientState {
                        sessions: Vec::new(),
                        installed: true,
                    },
                );
                if ran >= HEALTHY_RUN {
                    backoff = Duration::from_secs(1);
                }
                if lines == 0 && ran < Duration::from_secs(2) {
                    quick_failures += 1;
                } else {
                    quick_failures = 0;
                }
                if quick_failures >= 2 {
                    // This NIRUREMOTE has no `sessions --watch`: wait for a
                    // new one instead of starting it every minute.
                    quick_failures = 0;
                    backoff = Duration::from_secs(1);
                    if !wait_for_program(stop, None) {
                        return;
                    }
                    continue;
                }
                if !wait(&[stop], Some(backoff)).is_some_and(|ready| !ready[0]) {
                    return;
                }
                backoff = (backoff * 2).min(BACKOFF_MAX);
            }
        }
    }
}

/// The client reader: one thread and, while NIRUREMOTE is installed, one
/// watch child. Dropping it stops both.
pub struct Client {
    shared: Arc<Mutex<ClientState>>,
    _thread: Option<Thread>,
}

impl Client {
    pub fn start() -> Self {
        let shared = Arc::new(Mutex::new(ClientState::default()));
        let state = shared.clone();
        let thread = Thread::start("nirubar-remote", move |stop| client_worker(state, stop));
        Self {
            shared,
            _thread: thread,
        }
    }

    pub fn state(&self) -> ClientState {
        self.shared.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

// ---------------------------------------------------------------------------
// Host side.

/// At most one `host sessions` query this often.
const HOST_GAP: Duration = Duration::from_secs(1);
/// Let a burst of file events settle before the query.
const HOST_SETTLE: Duration = Duration::from_millis(150);
/// The query may take this long.
const HOST_BUDGET: Duration = Duration::from_secs(3);

/// Run `niruremote host sessions --json` with a time limit.
fn query_host(program: &Path, stop: RawFd) -> Option<Vec<HostSession>> {
    let mut child = spawn_child(program, &["host", "sessions", "--json"], true)?;
    let mut stdout = child.stdout.take()?;
    if !set_nonblocking(stdout.as_raw_fd()) {
        stop_child(&mut child);
        return None;
    }
    let deadline = Instant::now() + HOST_BUDGET;
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            stop_child(&mut child);
            return None;
        }
        let ready = wait(&[stop, stdout.as_raw_fd()], Some(left))?;
        if ready[0] {
            stop_child(&mut child);
            return None;
        }
        if !ready[1] {
            continue;
        }
        match stdout.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) if out.len() < MAX_LINE => out.extend_from_slice(&chunk[..n]),
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                ) => {}
            Err(_) => break,
        }
    }
    let status = child.wait().ok()?;
    if !status.success() {
        return None;
    }
    parse_host(&String::from_utf8_lossy(&out))
}

fn host_worker(shared: Arc<Mutex<Vec<HostSession>>>, stop: RawFd) {
    let Some(dir) = runtime_dir() else {
        return;
    };
    let Some(parent) = dir.parent().map(Path::to_path_buf) else {
        return;
    };
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let Some(fd) = inotify() else {
        return;
    };
    let dir_mask = libc::IN_CREATE
        | libc::IN_DELETE
        | libc::IN_MOVED_TO
        | libc::IN_MOVED_FROM
        | libc::IN_DELETE_SELF
        | libc::IN_ONLYDIR;
    let parent_mask = libc::IN_CREATE | libc::IN_MOVED_TO | libc::IN_ONLYDIR;
    let parent_wd = add_watch(&fd, &parent, parent_mask);
    let mut dir_wd = add_watch(&fd, &dir, dir_mask);
    // A folder with records at start: look once.
    let mut due = std::fs::read_dir(&dir)
        .map(|mut entries| entries.next().is_some())
        .unwrap_or(false)
        .then(Instant::now);
    let mut last: Option<Instant> = None;
    loop {
        let timeout = due.map(|at| at.saturating_duration_since(Instant::now()));
        let Some(ready) = wait(&[stop, fd.as_raw_fd()], timeout) else {
            return;
        };
        if ready[0] {
            return;
        }
        if ready[1] {
            let events = drain_inotify(fd.as_raw_fd());
            let mut relevant = false;
            for (wd, entry) in events {
                if Some(wd) == parent_wd {
                    if entry == name {
                        dir_wd = add_watch(&fd, &dir, dir_mask);
                        relevant = true;
                    }
                } else if Some(wd) == dir_wd {
                    // Served sessions are `session-PID.json`; the client's own
                    // records (`client-*`) and sockets change with every stats
                    // update and are not ours.
                    relevant |= entry.is_empty() || entry.starts_with("session-");
                }
            }
            if relevant && due.is_none() {
                let earliest = last.map_or_else(Instant::now, |l| l + HOST_GAP);
                due = Some((Instant::now() + HOST_SETTLE).max(earliest));
            }
        }
        if due.is_some_and(|at| at <= Instant::now()) {
            due = None;
            last = Some(Instant::now());
            let sessions = if dir.is_dir() {
                match find_program() {
                    Some(program) => match query_host(&program, stop) {
                        Some(list) => list,
                        // A failed query keeps what was known.
                        None => continue,
                    },
                    None => Vec::new(),
                }
            } else {
                Vec::new()
            };
            publish(&shared, sessions);
        }
    }
}

/// The host reader: who views this machine right now.
pub struct Host {
    shared: Arc<Mutex<Vec<HostSession>>>,
    _thread: Option<Thread>,
}

impl Host {
    pub fn start() -> Self {
        let shared = Arc::new(Mutex::new(Vec::new()));
        let state = shared.clone();
        let thread = Thread::start("nirubar-remote-host", move |stop| host_worker(state, stop));
        Self {
            shared,
            _thread: thread,
        }
    }

    pub fn sessions(&self) -> Vec<HostSession> {
        self.shared.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_lists_events_and_stats_lines_update_the_sessions() {
        let mut s = Vec::new();
        assert!(apply_line(
            &mut s,
            r#"[{"id":"a","target":"othala","kind":"screen","protocol":"nirux","started":1,"stats":{"rtt_ms":21.4,"fps":59.6,"kbps":4200,"codec":"h264","loss":0}}]"#
        ));
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].title(), "othala (screen)");
        assert_eq!(
            s[0].stats_lines(),
            ("21 ms · 60 fps · 4.2 Mbit/s".into(), "h264".into())
        );
        // A stats line with only the id keeps target and kind.
        assert!(apply_line(
            &mut s,
            r#"{"id":"a","stats":{"rtt_ms":180,"fps":30,"kbps":800,"codec":"h264","loss":2.5}}"#
        ));
        assert_eq!(s[0].target, "othala");
        assert_eq!(
            s[0].stats_lines(),
            (
                "180 ms · 30 fps · 800 kbit/s".into(),
                "h264 · 2.5% loss".into()
            )
        );
        assert_eq!(Health::of(&s[0].stats), Health::Fair);
        // A second session under "session", then the first one ends.
        assert!(apply_line(
            &mut s,
            r#"{"event":"started","session":{"id":"b","target":"winhost","kind":"screen","protocol":"rdp"}}"#
        ));
        assert_eq!(s[1].title(), "winhost (RDP)");
        assert_eq!(s[1].stats_lines(), ("connecting…".into(), String::new()));
        assert!(apply_line(&mut s, r#"{"event":"ended","id":"a"}"#));
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].id, "b");
        assert!(apply_line(&mut s, r#"{"sessions":[]}"#));
        assert!(s.is_empty());
        // Noise is ignored and changes nothing.
        assert!(!apply_line(&mut s, "not json"));
        assert!(!apply_line(&mut s, r#"{"hello":1}"#));
        assert!(!apply_line(&mut s, "42"));
    }

    #[test]
    fn the_link_health_follows_rtt_loss_and_fps() {
        let stats = |rtt: Option<f64>, fps: Option<f64>, loss: Option<f64>| Stats {
            rtt_ms: rtt,
            fps,
            loss,
            ..Stats::default()
        };
        assert_eq!(Health::of(&stats(None, None, None)), Health::Unknown);
        assert_eq!(
            Health::of(&stats(Some(20.0), Some(60.0), Some(0.0))),
            Health::Good
        );
        assert_eq!(
            Health::of(&stats(Some(120.0), Some(60.0), None)),
            Health::Fair
        );
        assert_eq!(
            Health::of(&stats(Some(20.0), Some(12.0), None)),
            Health::Fair
        );
        assert_eq!(
            Health::of(&stats(Some(300.0), Some(60.0), None)),
            Health::Poor
        );
        assert_eq!(
            Health::of(&stats(Some(20.0), Some(60.0), Some(7.0))),
            Health::Poor
        );
        assert_eq!(Health::of(&stats(None, None, Some(9.0))), Health::Poor);
        let good = Session {
            id: "a".into(),
            stats: stats(Some(10.0), Some(60.0), None),
            ..Session::default()
        };
        let poor = Session {
            id: "b".into(),
            stats: stats(Some(400.0), Some(60.0), None),
            ..Session::default()
        };
        assert_eq!(worst(std::slice::from_ref(&good)), Health::Good);
        assert_eq!(worst(&[good, poor]), Health::Poor);
        assert_eq!(worst(&[]), Health::Unknown);
    }

    #[test]
    fn host_sessions_say_who_and_what() {
        let list = parse_host(
            r#"[{"id":"7","user":"niru","from":"othala","kind":"screen","monitor":"1","started":1},
                {"id":"8","client":"laptop","kind":"desktop"},
                {"id":"9","kind":"screen","protocol":"vnc"},
                {"id":"10","pid":0,"kind":"desktop","attached":false},
                {"id":"11","pid":4242,"from":"laptop","kind":"desktop","attached":true},
                {"user":"nobody"}]"#,
        )
        .unwrap();
        assert_eq!(list.len(), 4);
        assert_eq!(list[3].id, "11");
        assert_eq!(list[0].who, "niru@othala");
        assert_eq!(list[0].what, "screen, monitor 1");
        assert_eq!(list[1].who, "laptop");
        assert_eq!(list[1].what, "own desktop");
        assert_eq!(list[2].who, "someone");
        assert_eq!(list[2].what, "screen over VNC");
        assert_eq!(parse_host(r#"{"sessions":[]}"#).unwrap(), Vec::new());
        assert!(parse_host("nope").is_none());
    }
}
