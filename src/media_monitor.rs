//! Event-driven MPRIS snapshots through one supervised playerctl follower.
//!
//! `playerctl --follow` watches the session bus, including player arrivals,
//! metadata/status changes and seeks. The previous bounded one-shot query is
//! retained when a follower exits or is unavailable.

use std::{
    io::Read,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::process::CommandExt,
    },
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use crate::av::{self, Media};

/// While a player plays: playerctl adds the position, and prints a record
/// every second so the progress line moves.
const FORMAT: &str =
    "{{status}}\u{1f}{{position}}\u{1f}{{artist}}\u{1f}{{title}}\u{1f}{{mpris:length}}\u{1f}{{playerName}}\u{1e}";
/// Otherwise (paused, stopped, no player): a `{{position}}` in the format
/// makes playerctl wake every second even with no player at all, so the
/// position is left out ("0" keeps the record layout) and read over D-Bus
/// once per record, and again when the player reports a seek.
const FORMAT_STILL: &str =
    "{{status}}\u{1f}0\u{1f}{{artist}}\u{1f}{{title}}\u{1f}{{mpris:length}}\u{1f}{{playerName}}\u{1e}";
const MAX_RECORD: usize = 64 * 1024;

struct FollowEvent {
    media: Media,
    player: String,
}

fn parse_record(bytes: &[u8]) -> Option<FollowEvent> {
    let text = String::from_utf8_lossy(bytes);
    let (sample, player) = text.rsplit_once('\u{1f}')?;
    if player.is_empty()
        || player.len() > 200
        || !player
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return None;
    }
    Some(FollowEvent {
        media: av::media_from_snapshot(sample)?,
        player: player.into(),
    })
}

/// A follower's interpolated position may assume 1x playback even when the
/// MPRIS player runs at another rate. Read the actual Position property over
/// the existing D-Bus stack without a per-second process launch.
struct PositionReader {
    /// The shared runtime, taken on the first read: a player that never
    /// needs its position read never starts it.
    runtime: Option<&'static tokio::runtime::Handle>,
    connection: Option<zbus::Connection>,
}

/// The connection closes inside the runtime, like the readers in `objects`.
impl Drop for PositionReader {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime {
            let _inside = runtime.enter();
            self.connection.take();
        }
    }
}

impl PositionReader {
    fn new() -> Option<Self> {
        Some(Self {
            runtime: None,
            connection: None,
        })
    }

    fn read(&mut self, player: &str) -> Option<u64> {
        if self.runtime.is_none() {
            self.runtime = crate::rt::handle();
        }
        let runtime = self.runtime?;
        if self.connection.is_none() {
            let connection = runtime
                .block_on(async {
                    tokio::time::timeout(Duration::from_millis(200), zbus::Connection::session())
                        .await
                })
                .ok()?
                .ok()?;
            self.connection = Some(connection);
        }
        let connection = self.connection.as_ref()?;
        let destination = format!("org.mpris.MediaPlayer2.{player}");
        let position = runtime
            .block_on(async {
                tokio::time::timeout(Duration::from_millis(200), async {
                    let proxy = zbus::proxy::Builder::<zbus::Proxy<'_>>::new(connection)
                        .destination(destination.as_str())
                        .ok()?
                        .path("/org/mpris/MediaPlayer2")
                        .ok()?
                        .interface("org.mpris.MediaPlayer2.Player")
                        .ok()?
                        .cache_properties(zbus::proxy::CacheProperties::No)
                        .build()
                        .await
                        .ok()?;
                    proxy.get_property::<i64>("Position").await.ok()
                })
                .await
            })
            .ok()
            .flatten();
        match position {
            Some(value) if value >= 0 => Some(value as u64 / 1_000_000),
            _ => {
                self.connection = None;
                None
            }
        }
    }
}

#[derive(Default)]
struct RecordDecoder {
    record: Vec<u8>,
    after_record: bool,
    oversized: bool,
}

impl RecordDecoder {
    fn feed(&mut self, bytes: &[u8], mut changed: impl FnMut(Option<FollowEvent>)) {
        for &byte in bytes {
            if byte == 0x1e {
                if !self.oversized {
                    changed(parse_record(&self.record));
                }
                self.record.clear();
                self.oversized = false;
                self.after_record = true;
            } else if byte == b'\n' && self.record.is_empty() && !self.oversized {
                if !self.after_record {
                    // playerctl's follower writes a blank line when the last
                    // player disappears. Do not keep stale track information.
                    changed(None);
                }
                self.after_record = false;
            } else if self.record.len() < MAX_RECORD && !self.oversized {
                self.record.push(byte);
                self.after_record = false;
            } else {
                self.oversized = true;
            }
        }
    }
}

#[derive(Default)]
struct State {
    media: Option<Media>,
}

fn update(state: &Mutex<State>, media: Option<Media>) {
    if let Ok(mut state) = state.lock() {
        let changed = state.media != media;
        state.media = media;
        if changed && std::env::var_os("NIRUBAR_TRACE_MEDIA").is_some() {
            let label = match state.media.as_ref() {
                Some(media) if media.playing => "playing",
                Some(_) => "paused",
                None => "absent",
            };
            let position = state
                .media
                .as_ref()
                .and_then(|media| media.position)
                .map(|(position, _)| position.to_string())
                .unwrap_or_else(|| "none".into());
            crate::trace_media(&format!("state {label} pos={position}"));
        }
        drop(state);
        if changed {
            crate::wake_update();
        }
    }
}

fn follower(selected: Option<&str>, playing: bool) -> std::io::Result<Child> {
    let mut cmd = Command::new("playerctl");
    if let Some(player) = selected.filter(|player| !player.is_empty()) {
        cmd.args(["-p", player]);
    }
    let parent = std::process::id();
    // The WM or a session crash can terminate the bar with SIGKILL, so Drop
    // cannot be the only owner of this long-running helper. Linux sends the
    // child a signal when its parent dies, including immediately after fork.
    unsafe {
        cmd.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::getppid() as u32 != parent {
                // Avoid allocation in the post-fork child.
                return Err(std::io::Error::from_raw_os_error(libc::ECHILD));
            }
            Ok(())
        });
    }
    let format = if playing { FORMAT } else { FORMAT_STILL };
    cmd.args(["--follow", "--format", format, "metadata"])
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
}

fn stop_child(child: &mut Child) {
    // The follower has its own process group; terminate ordinary descendants
    // as well so a wrapper cannot keep its output pipe open.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
}

/// A descriptor that becomes readable when `pid` exits, so the follower's
/// exit is noticed without a timeout. `None` before Linux 5.3.
fn pidfd(pid: u32) -> Option<OwnedFd> {
    // SAFETY: plain syscall; a non-negative result is a new descriptor.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd as RawFd) })
}

/// A non-blocking pipe: (read end, write end).
fn wake_pipe() -> Option<(OwnedFd, OwnedFd)> {
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: `fds` has room for both descriptors.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) } != 0 {
        return None;
    }
    // SAFETY: two fresh descriptors owned by nothing else.
    Some(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

fn poke(fd: &OwnedFd) {
    let byte = 1u8;
    // SAFETY: one byte from a local; a full pipe already means "wake".
    unsafe { libc::write(fd.as_raw_fd(), (&byte as *const u8).cast(), 1) };
}

fn drain(fd: RawFd) {
    let mut buf = [0u8; 64];
    // SAFETY: reads into a local buffer until the pipe is empty.
    while unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) } > 0 {}
}

/// Wake the worker when any MPRIS player reports a seek (`Seeked`), so a
/// paused track's position follows without playerctl's one-second timer.
/// The task ends with the monitor (the weak pipe end is gone).
fn watch_seeks(wake: std::sync::Weak<OwnedFd>) {
    crate::rt::spawn(async move {
        use futures_lite::StreamExt;
        let Ok(Ok(connection)) =
            tokio::time::timeout(Duration::from_secs(2), zbus::Connection::session()).await
        else {
            return;
        };
        let Some(rule) = (|| {
            Some(
                zbus::MatchRule::builder()
                    .msg_type(zbus::message::Type::Signal)
                    .interface("org.mpris.MediaPlayer2.Player")
                    .ok()?
                    .member("Seeked")
                    .ok()?
                    .build(),
            )
        })() else {
            return;
        };
        let Ok(mut seeks) = zbus::MessageStream::for_match_rule(rule, &connection, Some(16)).await
        else {
            return;
        };
        while seeks.next().await.is_some() {
            match wake.upgrade() {
                Some(fd) => poke(&fd),
                None => return,
            }
        }
    });
}

pub(crate) struct Monitor {
    state: Arc<Mutex<State>>,
    selected: Arc<Mutex<Option<String>>>,
    child: Arc<Mutex<Option<Child>>>,
    stop: Arc<AtomicBool>,
    signal: Arc<(Mutex<bool>, Condvar)>,
    worker: Option<JoinHandle<()>>,
    /// The write end of the worker's wake pipe (seeks); held here so the
    /// seek watcher stops with the monitor.
    _seek_wake: Option<Arc<OwnedFd>>,
}

impl Monitor {
    pub(crate) fn new(selected: Option<String>) -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        let selected = Arc::new(Mutex::new(selected));
        let child = Arc::new(Mutex::new(None::<Child>));
        let stop = Arc::new(AtomicBool::new(false));
        let signal = Arc::new((Mutex::new(false), Condvar::new()));
        let (state_worker, selected_worker, child_worker, stop_worker, signal_worker) = (
            state.clone(),
            selected.clone(),
            child.clone(),
            stop.clone(),
            signal.clone(),
        );
        let (wake_read, seek_wake) = match wake_pipe() {
            Some((read, write)) => (Some(read), Some(Arc::new(write))),
            None => (None, None),
        };
        if let Some(write) = &seek_wake {
            watch_seeks(Arc::downgrade(write));
        }
        let worker = thread::Builder::new()
            .name("nirubar-media".into())
            .spawn(move || {
                let mut position_reader = PositionReader::new();
                let wake_fd = wake_read.as_ref().map_or(-1, |fd| fd.as_raw_fd());
                // Whether the running follower prints the position (only
                // while something plays), and the last record, for seeks.
                let mut playing = false;
                let mut last: Option<FollowEvent> = None;
                let mut missing = Duration::from_secs(2);
                while !stop_worker.load(Ordering::Acquire) {
                    let player = selected_worker.lock().ok().and_then(|p| p.clone());
                    let mut respawn = false;
                    match follower(player.as_deref(), playing) {
                        Ok(mut process) => {
                            missing = Duration::from_secs(2);
                            let Some(mut stdout) = process.stdout.take() else {
                                continue;
                            };
                            let exited = pidfd(process.id());
                            let fd = stdout.as_raw_fd();
                            let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
                            if flags < 0
                                || unsafe {
                                    libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK)
                                } < 0
                            {
                                stop_child(&mut process);
                                let _ = process.wait();
                                break;
                            }
                            if let Ok(mut slot) = child_worker.lock() {
                                *slot = Some(process);
                                if stop_worker.load(Ordering::Acquire) {
                                    if let Some(process) = slot.as_mut() {
                                        stop_child(process);
                                    }
                                }
                            } else {
                                stop_child(&mut process);
                                let _ = process.wait();
                                break;
                            }
                            let mut decoder = RecordDecoder::default();
                            let mut chunk = [0u8; 4096];
                            loop {
                                if stop_worker.load(Ordering::Acquire) {
                                    break;
                                }
                                let mut fds = [
                                    libc::pollfd {
                                        fd,
                                        events: libc::POLLIN,
                                        revents: 0,
                                    },
                                    libc::pollfd {
                                        fd: exited.as_ref().map_or(-1, |p| p.as_raw_fd()),
                                        events: libc::POLLIN,
                                        revents: 0,
                                    },
                                    libc::pollfd {
                                        fd: wake_fd,
                                        events: libc::POLLIN,
                                        revents: 0,
                                    },
                                ];
                                // The follower's output, its exit (stop and
                                // player selection kill it) and seeks wake
                                // this thread; it has no timer of its own.
                                // Without pidfd (Linux before 5.3) it looks
                                // once a second, as before.
                                let timeout = if exited.is_some() { -1 } else { 1000 };
                                unsafe {
                                    libc::poll(fds.as_mut_ptr(), 3, timeout);
                                }
                                if fds[2].revents != 0 {
                                    drain(wake_fd);
                                    // Playing, the follower prints seeks
                                    // itself; still, only the position moved.
                                    if let (false, Some(event)) = (playing, last.as_ref()) {
                                        if let Some((_, length)) = event.media.position {
                                            if let Some(position) = position_reader
                                                .as_mut()
                                                .and_then(|reader| reader.read(&event.player))
                                            {
                                                let mut media = event.media.clone();
                                                media.position =
                                                    Some((position.min(length), length));
                                                update(&state_worker, Some(media));
                                            }
                                        }
                                    }
                                }
                                match stdout.read(&mut chunk) {
                                    Ok(0) => break,
                                    Ok(n) => decoder.feed(&chunk[..n], |event| match event {
                                        Some(mut event) => {
                                            if let Some((_, length)) = event.media.position {
                                                let position = position_reader
                                                    .as_mut()
                                                    .and_then(|reader| reader.read(&event.player));
                                                if let Some(position) = position {
                                                    event.media.position =
                                                        Some((position.min(length), length));
                                                } else if let Some(fallback) =
                                                    av::Media::read_player(Some(&event.player))
                                                {
                                                    event.media = fallback;
                                                }
                                            }
                                            if event.media.playing != playing {
                                                playing = event.media.playing;
                                                respawn = true;
                                            }
                                            update(&state_worker, Some(event.media.clone()));
                                            last = Some(event);
                                        }
                                        None => {
                                            if playing {
                                                playing = false;
                                                respawn = true;
                                            }
                                            last = None;
                                            update(&state_worker, None)
                                        }
                                    }),
                                    Err(error)
                                        if matches!(
                                            error.kind(),
                                            std::io::ErrorKind::WouldBlock
                                                | std::io::ErrorKind::Interrupted
                                        ) => {}
                                    Err(_) => break,
                                }
                                // Playing started or stopped: follow again with
                                // (or without) the position.
                                if respawn {
                                    break;
                                }
                                // An escaped descendant might retain stdout even
                                // after the leader exits. Never wait on that pipe
                                // indefinitely, including on player selection.
                                if let Ok(mut slot) = child_worker.lock() {
                                    if slot
                                        .as_mut()
                                        .and_then(|child| child.try_wait().ok())
                                        .flatten()
                                        .is_some()
                                    {
                                        break;
                                    }
                                }
                            }
                            if let Ok(mut slot) = child_worker.lock() {
                                if let Some(mut process) = slot.take() {
                                    if matches!(process.try_wait(), Ok(None)) {
                                        stop_child(&mut process);
                                    }
                                    let _ = process.wait();
                                }
                            }
                        }
                        Err(_) => update(&state_worker, None),
                    }
                    if stop_worker.load(Ordering::Acquire) {
                        break;
                    }
                    if respawn {
                        continue;
                    }
                    // Some old playerctl versions do not support --follow or the
                    // formatted metadata. Preserve the bounded one-shot fallback.
                    let player = selected_worker.lock().ok().and_then(|p| p.clone());
                    let media = av::Media::read_player(player.as_deref());
                    let found = media.is_some();
                    update(&state_worker, media);
                    // Without playerctl at all, look less and less often
                    // (up to once a minute) instead of every two seconds.
                    let pause = if found || crate::av::playerctl_installed() {
                        Duration::from_secs(2)
                    } else {
                        let pause = missing;
                        missing = (missing * 2).min(Duration::from_secs(60));
                        pause
                    };
                    let (lock, wake) = &*signal_worker;
                    let Ok(changed) = lock.lock() else { break };
                    if let Ok((mut changed, _)) =
                        wake.wait_timeout_while(changed, pause, |changed| !*changed)
                    {
                        *changed = false;
                    }
                }
            })
            .ok();
        Self {
            state,
            selected,
            child,
            stop,
            signal,
            worker,
            _seek_wake: seek_wake,
        }
    }

    pub(crate) fn select(&self, player: Option<String>) {
        if let Ok(mut selected) = self.selected.lock() {
            *selected = player;
        }
        self.interrupt();
    }

    pub(crate) fn snapshot(&self) -> Option<Media> {
        self.state.lock().ok()?.media.clone()
    }

    fn interrupt(&self) {
        if let Ok(mut child) = self.child.lock() {
            if let Some(child) = child.as_mut() {
                // The follower owns its process group. A wrapper must not
                // keep stdout open and make shutdown wait indefinitely.
                stop_child(child);
            }
        }
        let (lock, wake) = &*self.signal;
        if let Ok(mut changed) = lock.lock() {
            *changed = true;
            wake.notify_one();
        }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.interrupt();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        // A worker panic can leave its child in the shared slot. Reap it even
        // though parent-death signaling has already stopped it.
        if let Ok(mut slot) = self.child.lock() {
            if let Some(mut child) = slot.take() {
                stop_child(&mut child);
                let _ = child.wait();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_handles_split_records_multiline_titles_and_player_exit() {
        let mut decoder = RecordDecoder::default();
        let mut events = Vec::new();
        decoder.feed(b"Playing\x1f30000000\x1fArtist\x1fTitle\n", |v| {
            events.push(v)
        });
        assert!(events.is_empty());
        decoder.feed(b"continued\x1f120000000\x1ftest_player\x1e\n", |v| {
            events.push(v)
        });
        let media = &events[0].as_ref().unwrap().media;
        assert_eq!(media.title, "Title\ncontinued");
        assert_eq!(media.position, Some((30, 120)));
        decoder.feed(b"\n", |v| events.push(v));
        assert_eq!(events.len(), 2);
        assert!(events[1].is_none());
    }

    #[test]
    fn decoder_discards_oversized_records_and_recovers() {
        let mut decoder = RecordDecoder::default();
        let mut events = Vec::new();
        decoder.feed(&vec![b'x'; MAX_RECORD + 5], |v| events.push(v));
        decoder.feed(
            b"\x1e\nPaused\x1f0\x1f\x1fNext\x1f\x1ftest_player\x1e\n",
            |v| events.push(v),
        );
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].as_ref().unwrap().media.title, "Next");
    }
}
