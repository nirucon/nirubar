//! NIRUBAR — the NIRU status bar.
//!
//! Modules are independent: workspaces, network, battery and clock. Which ones
//! appear, and in what order, comes from `[bar] modules` in the shared config.
//! Each can be clicked for a small panel with more detail.
//!
//! The bar runs as a separate process, so a bar crash never takes the window
//! manager with it.

mod ambient;
mod audio_monitor;
mod av;
// The same file as NIRUWM's; the bar only reads levels.
#[allow(dead_code)]
mod backlight;
mod battery_history;
mod bluetooth;
mod calendar;
mod config;
mod contextual;
mod dictation;
mod disk;
mod displays;
mod drives;
mod editor;
mod graph;
mod headset;
mod helpers;
mod history;
mod ics;
mod layout;
mod level;
mod media_monitor;
mod menu;
mod menus;
mod microphone;
mod module;
mod nf;
mod nirux_update;
mod objects;
mod popup;
mod popup_timeout;
mod powerhog;
mod powerprofile;
mod privacy;
mod probe;
mod pulse;
mod recording;
mod reminder;
mod remote;
mod render;
mod restart;
mod retro_ws;
mod rt;
mod scratchpad;
mod scroll;
mod share;
mod slider;
mod sni;
mod sni_watcher;
mod status;
mod studio_buffer;
mod tabs;
mod tailscale;
mod timer;
mod tray;
mod tz;
mod updates;
mod vault;
mod watch;
mod weather;
mod widgets;
mod wmstate;
mod wsview;

use config::{Config, Result, Theme};
use libc::{poll, pollfd as PollFd, read as libc_read, write as libc_write};
use std::sync::{Arc, Mutex};

/// Which monitor this bar belongs to, read with `--monitor`.
#[derive(Clone, Debug)]
struct Monitor {
    x: i16,
    y: i16,
    w: u16,
    h: u16,
    name: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edge {
    Top,
    Bottom,
}

impl Edge {
    fn parse(value: &str) -> Result<Self> {
        match value {
            "top" => Ok(Self::Top),
            "bottom" => Ok(Self::Bottom),
            _ => Err("--position needs top or bottom".into()),
        }
    }

    fn bottom(self) -> bool {
        self == Self::Bottom
    }
}

impl Monitor {
    fn key(&self) -> String {
        match &self.name {
            Some(name) if !name.is_empty() => sanitize(name),
            _ => format!("{}_{}_{}", self.x, self.y, self.w),
        }
    }

    fn matches(&self, line: &str) -> bool {
        let mut fields = line.split('\t');
        let Some(name) = fields.next() else {
            return false;
        };
        let (Some(x), Some(y), Some(w)) = (fields.next(), fields.next(), fields.next()) else {
            return false;
        };
        self.name.as_deref().map(|n| n == name).unwrap_or(false)
            || (self.name.is_none()
                && x.parse::<i16>() == Ok(self.x)
                && y.parse::<i16>() == Ok(self.y)
                && w.parse::<u16>() == Ok(self.w))
    }
}

fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// State published by niruwm for one output in `_NIRUWM_MONITORS`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MonitorLayout {
    offset: u32,
    count: usize,
    active: u32,
    /// The layout of the workspace this screen shows.
    layout: Option<String>,
}

fn parse_monitor_layout(text: &str, monitor: &Option<Monitor>) -> Option<MonitorLayout> {
    let monitor = monitor.as_ref()?;
    for line in text.lines() {
        if !monitor.matches(line) {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 7 {
            continue;
        }
        // An older window manager publishes seven fields and no layout; the
        // bar then keeps the global one.
        let layout = fields
            .get(7)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        return Some(MonitorLayout {
            offset: fields[4].parse().ok()?,
            count: fields[5].parse::<usize>().ok()?.max(1),
            active: fields[6].parse().ok()?,
            layout,
        });
    }
    None
}

/// The width of the shared drawing surface: the widest bar window. Every
/// window is drawn on it in turn, so a narrower surface cuts off the right
/// part of a wider window (its modules), whatever the layout computed.
fn surface_width(widths: &[u16]) -> u16 {
    widths.iter().copied().max().unwrap_or(1).max(1)
}

/// A monitor bar must keep the width assigned by the WM even when the global
/// root changes size. A standalone bar follows the root.
fn follows_root_width(monitor: &Option<Monitor>, current: u16, next: u16) -> bool {
    monitor.is_none() && current != next
}

/// Read `--monitor X,Y,W` or `X,Y,W,H,NAME` from the command line.
///
/// The window manager passes the geometry rather than a name, so the bar does
/// not need its own RandR query and cannot disagree with the WM about where a
/// screen is. The height is required for a bottom bar on one monitor.
fn parse_monitor(args: &[String]) -> Result<Option<Monitor>> {
    let Some(pos) = args.iter().position(|a| a == "--monitor") else {
        return Ok(None);
    };
    let value = args.get(pos + 1).ok_or("--monitor needs X,Y,W")?;
    let parts: Vec<&str> = value.split(',').collect();
    if !(3..=5).contains(&parts.len()) {
        return Err("--monitor needs X,Y,W or X,Y,W,H,NAME".into());
    }
    let (h, name) = match parts.len() {
        3 => (0, None),
        4 => (0, Some(parts[3].to_string())),
        _ => (parts[3].parse()?, Some(parts[4].to_string())),
    };
    Ok(Some(Monitor {
        x: parts[0].parse()?,
        y: parts[1].parse()?,
        w: parts[2].parse()?,
        h,
        name: name.filter(|n| !n.is_empty()),
    }))
}

fn parse_position(args: &[String]) -> Result<Edge> {
    let Some(pos) = args.iter().position(|a| a == "--position") else {
        return Ok(Edge::Top);
    };
    let value = args.get(pos + 1).ok_or("--position needs top or bottom")?;
    Edge::parse(value)
}
use module::{Module, Side, Workspaces};
use std::{collections::HashMap, os::fd::AsRawFd as _};
use x11rb::{
    connection::Connection,
    protocol::{
        randr::{self, ConnectionExt as _},
        xproto::*,
        Event,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

/// Horizontal space reserved per drawn module, in characters of padding.
const MODULE_PAD: i16 = 2;

/// A pipe whose readable end becomes ready when a signal arrives.
static EXIT_PIPE: std::sync::OnceLock<(i32, i32)> = std::sync::OnceLock::new();
static UPDATE_PIPE: std::sync::OnceLock<(i32, i32)> = std::sync::OnceLock::new();

fn update_pipe() -> Option<(i32, i32)> {
    if let Some(fds) = UPDATE_PIPE.get() {
        return Some(*fds);
    }
    let mut fds = [0i32; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
        return None;
    }
    if UPDATE_PIPE.set((fds[0], fds[1])).is_err() {
        unsafe {
            libc::close(fds[0]);
            libc::close(fds[1]);
        }
    }
    UPDATE_PIPE.get().copied()
}

/// Wake the X loop when a background source publishes a changed snapshot.
pub(crate) fn wake_update() {
    if let Some((_, write)) = UPDATE_PIPE.get() {
        let byte = [1u8];
        unsafe {
            let _ = libc_write(*write, byte.as_ptr() as *const _, 1);
        }
    }
}

fn drain_updates(read_fd: i32) -> bool {
    let mut bytes = [0u8; 256];
    let mut received = false;
    while unsafe { libc_read(read_fd, bytes.as_mut_ptr() as *mut _, bytes.len()) } > 0 {
        received = true;
    }
    received
}

/// Opt-in timing evidence; no track metadata or logging by default.
pub(crate) fn trace_media(event: &str) {
    if std::env::var_os("NIRUBAR_TRACE_MEDIA").is_some() {
        let micros = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros();
        eprintln!("nirubar: media {event} time_us={micros}");
    }
}

/// Opt-in for tests (`NIRUBAR_TRACE_HITS=1`): each composed frame's hit
/// boxes on stderr, so a test can click a module or a tab by name.
fn trace_hits_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("NIRUBAR_TRACE_HITS").is_some())
}

extern "C" fn on_exit_signal(_sig: i32) {
    // Writing one byte is async-signal-safe. The value is ignored.
    if let Some((_, write)) = EXIT_PIPE.get() {
        // SAFETY: a 1-byte write to a pipe created before any handler ran.
        unsafe {
            let byte = [1u8];
            let _ = libc_write(*write, byte.as_ptr() as *const _, 1);
        }
    }
}

/// Create the signal pipe. Returns (read, write).
fn install_exit_signal() -> Result<(i32, i32)> {
    let mut fds = [0i32; 2];
    // SAFETY: `fds` is a valid two-element array.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
        return Err("cannot create the signal pipe".into());
    }
    let _ = EXIT_PIPE.set((fds[0], fds[1]));
    unsafe {
        libc::signal(
            libc::SIGTERM,
            on_exit_signal as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGINT,
            on_exit_signal as *const () as libc::sighandler_t,
        );
    }
    Ok((fds[0], fds[1]))
}

/// True when a signal has arrived on the pipe.
fn exit_requested(read_fd: i32) -> bool {
    let mut byte = [0u8; 1];
    let mut pfd = PollFd {
        fd: read_fd,
        events: 1,
        revents: 0,
    };
    // SAFETY: one valid pollfd with a zero timeout.
    let n = unsafe { poll(&mut pfd, 1, 0) };
    if n > 0 {
        // SAFETY: reading one byte into a one-byte buffer.
        unsafe {
            let _ = libc_read(read_fd, byte.as_mut_ptr() as *mut _, 1);
        }
        return true;
    }
    false
}

/// Wait for X, termination, a source update, a watched change (files,
/// devices, network: `watched`, a negative descriptor is skipped) or the next
/// timer deadline. Returns which of the watched descriptors are readable.
fn wait_readable2(
    x_fd: i32,
    exit_fd: i32,
    update_fd: i32,
    watched: [i32; 3],
    timeout_ms: i32,
) -> [bool; 3] {
    let entry = |fd: i32| PollFd {
        fd,
        events: 1,
        revents: 0,
    };
    let mut pfds = [
        entry(x_fd),
        entry(exit_fd),
        entry(update_fd),
        entry(watched[0]),
        entry(watched[1]),
        entry(watched[2]),
    ];
    // SAFETY: six valid pollfds for the duration of the call (poll ignores
    // the negative ones).
    unsafe {
        poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, timeout_ms);
    }
    [
        pfds[3].revents != 0,
        pfds[4].revents != 0,
        pfds[5].revents != 0,
    ]
}

/// Milliseconds from `now` until `due`, rounded up, for poll(2).
fn millis_until(now: std::time::Instant, due: std::time::Instant) -> i32 {
    let wait = due.saturating_duration_since(now);
    i32::try_from(wait.as_nanos().div_ceil(1_000_000)).unwrap_or(i32::MAX)
}

/// True when the event is a key press the panel dismisses on.
fn is_dismiss_key(event: &Event) -> bool {
    matches!(event, Event::KeyPress(_))
}

/// True when an event was delivered to `window`.
fn event_is_from(event: &Event, window: Window) -> bool {
    match event {
        Event::ButtonPress(e) => e.event == window,
        Event::ButtonRelease(e) => e.event == window,
        Event::KeyPress(e) => e.event == window,
        Event::Expose(e) => e.window == window,
        Event::MotionNotify(e) => e.event == window,
        Event::LeaveNotify(e) => e.event == window,
        _ => false,
    }
}

/// One drawn module, with where it landed so a click can open its panel.
#[derive(Clone, Copy)]
struct Placed {
    index: usize,
    x: i16,
    /// Click target: the text plus the padding on both sides, up to the
    /// separator hairline, so a module is hit anywhere in its own cell.
    hit_x: i16,
    hit_width: i16,
}

impl Placed {
    fn contains(&self, x: i16) -> bool {
        x >= self.hit_x && x < self.hit_x + self.hit_width
    }
}

/// Which optional module gives way first when the bar is narrow.
/// A red for alert marks (dictation recording) that reads on the theme's
/// background: darker on light themes, softer on dark ones.
fn alert_pixel(bg: u32) -> u32 {
    let (r, g, b) = ((bg >> 16) & 0xff, (bg >> 8) & 0xff, bg & 0xff);
    let luminance = (2126 * r + 7152 * g + 722 * b) / 10_000;
    if luminance > 140 {
        0xc42b2b
    } else {
        0xeb5757
    }
}

fn module_priority(name: &str) -> i32 {
    match name {
        "clock" => 100,
        // Empty while idle; while recording it must not be the one hidden.
        "dictation" => 92,
        // A calm icon; it must stay visible while a conflict waits.
        "vault" => 64,
        // Empty unless a scratchpad exists; then it is how to reach them.
        "scratchpad" => 75,
        "battery" => 90,
        // Empty unless a program drains the battery; then it must be seen.
        "powerhog" => 87,
        // Empty unless a disk is nearly full; then it must stay visible.
        "disk" => 88,
        // Empty unless a drive is attached / a device battery reports.
        "drives" => 86,
        "headset" => 81,
        // Empty unless a program runs from an old NIRUX version.
        "restart" => 76,
        // Running, it is what you are watching.
        "timer" => 73,
        "network" => 85,
        "volume" => 80,
        "bluetooth" => 84,
        "powerprofile" => 83,
        "microphone" => 82,
        "layout" => 72,
        "media" => 70,
        "notifications" => 65,
        "tasks" => 66,
        "updates" => 60,
        "nirusec" => 59,
        "dnd" => 59,
        // Empty unless something keeps the screen awake; then it says who.
        "awake" => 62,
        // Empty unless studio mode saw audio dropouts; then it must be seen.
        "xruns" => 89,
        // Empty unless studio mode forces the buffer; a recording needs it.
        "buffer" => 88,
        "niruxupdate" => 58,
        "brightness" => 55,
        "weather" => 50,
        "sun" => 45,
        "pulse" => 40,
        "rootname" => 35,
        "uptime" => 30,
        _ => 10,
    }
}

/// A tray belongs to the primary monitor so it does not migrate between bars
/// when a session starts. Without a usable primary, keep the old fallback.
fn tray_belongs_here(monitor: Option<&str>, primary: Option<&str>) -> bool {
    match (monitor, primary) {
        (Some(monitor), Some(primary)) => monitor == primary,
        _ => true,
    }
}

/// Popup module id for an SNI menu, distinct from overflow (`usize::MAX`).
const SNI_MENU: usize = usize::MAX - 1;
/// Popup module id for the workspaces module's menu (show and style).
const WS_MENU: usize = usize::MAX - 2;

/// One clickable SNI icon in the last composed frame.
struct SniHit {
    address: String,
    x: i16,
    width: i16,
}

/// The menu currently shown for an SNI item.
struct SniMenu {
    item_address: String,
    menu_path: String,
    rows: Vec<sni::MenuRow>,
}

/// How often modules check their own files for changes (calendars.toml).
/// With the file watch they look when a watched folder changed and on the
/// minute; without it, every 3 seconds as before.
/// `NIRUBAR_FILE_CHECK_SECONDS` sets a fixed interval (0 turns it off), for
/// tests.
fn file_check_every(watcher: &watch::Watcher) -> Option<std::time::Duration> {
    let fixed = std::env::var("NIRUBAR_FILE_CHECK_SECONDS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok());
    let seconds = match fixed {
        Some(seconds) => seconds,
        None if watcher.coverage().folders => 0,
        None => 3,
    };
    (seconds > 0).then(|| std::time::Duration::from_secs(seconds))
}

/// One watcher for everything the modules asked to be woken for, and for
/// each module whether it must be rendered every second anyway (a watch it
/// needs could not be set up).
fn watch_modules(
    modules: &[Box<dyn module::Module>],
    extra: &[watch::Watch],
) -> (watch::Watcher, Vec<bool>) {
    let wanted: Vec<Vec<watch::Watch>> = modules.iter().map(|m| m.watches()).collect();
    let mut all: Vec<watch::Watch> = wanted.iter().flatten().cloned().collect();
    all.extend(extra.iter().cloned());
    let watcher = watch::Watcher::new(&all);
    let coverage = watcher.coverage();
    let polled = wanted.iter().map(|w| !coverage.covers(w)).collect();
    (watcher, polled)
}

/// The workspace view's state folder, watched while the bar shows
/// workspaces: `niructl bar workspaces` (Super+Alt+W) reaches every bar.
fn ws_watches(bar: &config::Bar) -> Vec<watch::Watch> {
    if bar.modules.iter().any(|m| m == "workspaces") {
        vec![watch::Watch::Folder(wsview::state_folder())]
    } else {
        Vec::new()
    }
}

/// One workspace cell of the last layout: workspace `ws`, `x` and width.
/// `marker` is the small attention mark `show = "none"` leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WsCell {
    ws: usize,
    x: i16,
    w: i16,
    marker: bool,
}

struct Bar {
    c: RustConnection,
    root: Window,
    win: Window,
    gc: Gcontext,
    width: u16,
    height: u16,
    theme: Theme,
    cfg: Config,
    atoms: HashMap<&'static str, Atom>,
    renderer: render::Renderer,
    last_frame: String,
    snapshot_dirty: bool,
    /// NIRUWM's `_NIRUWM_PRESENTING` root property is 1: the modules in
    /// `[bar] presenting_hide` render as empty (no text, no click target).
    presenting: bool,
    /// When modules last looked at their own files (calendars.toml).
    files_checked: std::time::Instant,
    file_check_every: Option<std::time::Duration>,
    watched_clients: std::collections::HashSet<Window>,
    icons: status::Icons,
    /// Where this bar sits, for the strut and for placing popups.
    bar_x: i16,
    bar_y: i16,
    edge: Edge,
    root_height: u16,
    monitor: Option<Monitor>,
    /// System tray, when enabled.
    tray: Option<tray::Tray>,
    /// D-Bus StatusNotifierItem host, on the primary bar only.
    sni: Option<sni::Host>,
    /// Hit boxes for the SNI icons in the last frame.
    sni_hits: Vec<SniHit>,
    /// Context for the open SNI menu, if the current popup is one.
    sni_menu: Option<SniMenu>,
    /// The slots listed by the open scratchpad panel, row by row.
    scratch_menu: Option<Vec<u8>>,
    /// Hit boxes of the tab row in the last frame (empty when none is shown).
    tab_slots: Vec<tabs::Slot>,
    modules: Vec<Box<dyn Module>>,
    layout_text: Arc<Mutex<String>>,
    workspaces: Workspaces,
    /// The workspace view now: `[bar.workspaces]` with the session choice.
    ws_show: wsview::Show,
    ws_style: wsview::Style,
    /// The session choice as last read, to see when it changed.
    ws_state: wsview::State,
    /// The `retro` style's pictures.
    retro_cache: retro_ws::Cache,
    /// `NIRUBAR_WS_TRACE`: log each frame of a workspace transition.
    ws_trace: bool,
    /// True when the running WM published `_NIRUWM_MONITORS`.
    monitor_managed: bool,
    /// Selection that makes this bar unique for its monitor.
    selection: Atom,
    /// Hit boxes from the last frame: where each module and workspace cell is.
    placed: Vec<Placed>,
    /// Overflow indicator hit box, when low-priority modules were hidden.
    overflow: Option<Placed>,
    /// Bounded media/audio controls; reading a panel never uses this.
    helpers: helpers::HelperPool,
    /// Summaries for hidden modules, used by the overflow panel.
    hidden: Vec<String>,
    cells: i16,
    /// The one open panel, if any. Owned by the bar so clicks stay responsive.
    popup: Option<popup::Popup>,
    /// The module texts of the frame being drawn. `frame_key` renders the
    /// modules once and `compose` uses what it produced.
    ///
    /// Rendering twice was a real bug: the media module advances the scroll
    /// position on every render, so the second render returned different text,
    /// the key looked unchanged, the frame was skipped, and the title froze
    /// after one step.
    rendered: Vec<String>,
    /// The window whose title was last shown, and since when.
    ///
    /// With `title_delay_seconds` set, a title is shown only once the focus
    /// has stayed on the same window that long. Switching several windows
    /// then shows no titles at all, which is what the eye wants.
    title_shown: Option<Window>,
    title_since: std::time::Instant,
    /// The PipeWire reader election between the bars on this display.
    share: Option<share::Share>,
    /// Keeps the PipeWire reader running for NIRUWM's automatic meeting
    /// mode (`[modes.auto_meeting]`) when no audio module does.
    meeting_hub: Option<std::sync::Arc<crate::privacy::Hub>>,
    /// The actions of the open module panel, row by row.
    panel_actions: Vec<module::Action>,
    /// A module panel to show again (its state changed by an action).
    reopen: Option<(usize, std::time::Instant)>,
    /// Scroll steps that arrived while the last one still ran, per module.
    pending_steps: HashMap<usize, i32>,
    /// Wheel steps on the tab row that arrived while the last focus request
    /// still ran: (window index, summed steps).
    pending_tab: Option<(usize, i32)>,
    /// The tab the bar asked to focus last, and when: the base for the next
    /// wheel step until the window manager has reported it.
    tab_requested: Option<(String, std::time::Instant)>,
    /// When every module was last rendered. Between those renders a frame
    /// for a moving title renders only the modules that move.
    full_render_at: std::time::Instant,
    /// When the modules have to be rendered again without an event: the
    /// earliest [`module::Refresh`] of any module, asked after each full
    /// render.
    next_full: std::time::Instant,
    /// Files, device events and network changes the modules watch.
    watcher: watch::Watcher,
    /// Per module: render every second, its watches are not in place.
    polled: Vec<bool>,
    /// When a delayed window title becomes due (`title_delay_seconds`).
    title_due: Option<std::time::Instant>,
    /// Calendar files are looked at when a watched folder changes (not when
    /// `NIRUBAR_FILE_CHECK_SECONDS` sets a fixed interval or turns it off).
    files_follow_watch: bool,
    /// The title as last read, reused by those in-between frames.
    title_cache: String,
    /// What the modules shared by every window rendered for this pass, so
    /// several windows never render (and scroll) a module twice.
    shared_rendered: Vec<String>,
    /// Whether that pass rendered every module rather than the moving ones.
    shared_full: bool,
    /// The windows of this process. The fields above hold the current one
    /// (`cur`); every other window waits in its slot here (`None` marks the
    /// current one). A process started with `--monitor` has one window.
    parked: Vec<Option<OutputState>>,
    cur: usize,
    /// `--all-monitors`: one window per monitor, added, moved and removed as
    /// the monitors change.
    all_monitors: bool,
    /// The X screen number, for a tray that moves to another window.
    screen_num: usize,
    /// `_NIRUBAR_SELECTION_ALL`, held by an `--all-monitors` process.
    all_selection: Option<Atom>,
    /// Contextual modules (`[bar.contextual]`): per module, whether it
    /// shows and until when it lingers.
    gates: Vec<contextual::Gate>,
    /// The last text each contextual module showed, kept while it lingers.
    gate_texts: Vec<String>,
    /// The desktop mode's bar (full, quiet, strict) of the last frame.
    bar_mode: wmstate::BarMode,
    /// The once-a-minute history behind the panel graphs.
    history: Option<history::History>,
    /// Slider values on their way to `wpctl`/`niructl`, by slider key.
    slider_jobs: HashMap<String, (slider::Kind, slider::Debounce)>,
    /// The microphone level of an open panel, with its window's index.
    meter: Option<(usize, level::Meter)>,
}

/// The part of a bar that belongs to one window (one monitor). `Bar` holds
/// the current window's values in its own fields; `Bar::select` swaps them.
struct OutputState {
    win: Window,
    width: u16,
    bar_x: i16,
    bar_y: i16,
    monitor: Option<Monitor>,
    selection: Atom,
    workspaces: Workspaces,
    monitor_managed: bool,
    layout_text: Arc<Mutex<String>>,
    placed: Vec<Placed>,
    overflow: Option<Placed>,
    hidden: Vec<String>,
    sni_hits: Vec<SniHit>,
    last_frame: String,
    rendered: Vec<String>,
    snapshot_dirty: bool,
    tray: Option<tray::Tray>,
    sni: Option<sni::Host>,
    sni_menu: Option<SniMenu>,
    scratch_menu: Option<Vec<u8>>,
    tab_slots: Vec<tabs::Slot>,
    popup: Option<popup::Popup>,
    panel_actions: Vec<module::Action>,
    reopen: Option<(usize, std::time::Instant)>,
    /// This window's own instances of the per-screen modules, by index in
    /// the module list (see `module::per_screen`).
    screen_modules: Vec<(usize, Box<dyn Module>)>,
}

impl OutputState {
    fn new(win: Window, geometry: Geometry, selection: Atom, cfg: &config::Bar) -> Self {
        Self {
            win,
            width: geometry.width,
            bar_x: geometry.x,
            bar_y: geometry.y,
            monitor: geometry.monitor,
            selection,
            workspaces: Workspaces::new(cfg),
            monitor_managed: false,
            layout_text: Arc::new(Mutex::new(String::new())),
            placed: Vec::new(),
            overflow: None,
            hidden: Vec::new(),
            sni_hits: Vec::new(),
            last_frame: String::new(),
            rendered: Vec::new(),
            snapshot_dirty: true,
            tray: None,
            sni: None,
            sni_menu: None,
            scratch_menu: None,
            tab_slots: Vec::new(),
            popup: None,
            panel_actions: Vec::new(),
            reopen: None,
            screen_modules: Vec::new(),
        }
    }

    fn screen(&self) -> module::Screen {
        module::Screen {
            name: self.monitor.as_ref().and_then(|m| m.name.clone()),
        }
    }

    /// Whether `w` is this window, its open panel or its tray.
    fn owns(&self, w: Window) -> bool {
        output_owns(self.win, &self.popup, &self.tray, w)
    }
}

/// Whether `w` belongs to a bar window: the window, its open panel (and the
/// panel's catch-all window) or a tray icon in it.
fn output_owns(
    win: Window,
    popup: &Option<popup::Popup>,
    tray: &Option<tray::Tray>,
    w: Window,
) -> bool {
    w == win
        || popup
            .as_ref()
            .is_some_and(|p| p.window() == w || p.catch_window() == w)
        || tray
            .as_ref()
            .is_some_and(|t| t.win == w || t.icons.contains(&w))
}

/// Where one bar window goes.
#[derive(Clone, Debug)]
struct Geometry {
    x: i16,
    y: i16,
    width: u16,
    monitor: Option<Monitor>,
}

/// Keep a title compact. The limit includes the ellipsis.
fn truncate_title(text: &str, max: usize) -> String {
    let max = max.max(1);
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_string();
    }
    if max == 1 {
        return "…".into();
    }
    let mut out: String = chars.into_iter().take(max - 1).collect();
    out.push('…');
    out
}

impl Bar {
    fn atom(&self, n: &str) -> Atom {
        self.atoms[n]
    }

    fn values(&self, w: Window, n: &str) -> Vec<u32> {
        self.c
            .get_property(false, w, self.atom(n), AtomEnum::ANY, 0, 64)
            .ok()
            .and_then(|r| r.reply().ok())
            .and_then(|r| r.value32().map(|v| v.collect()))
            .unwrap_or_default()
    }

    /// Create the bar.
    ///
    /// `Placement::Monitor` places one bar on one monitor instead of the whole
    /// X screen (an older window manager starts one process per monitor, each
    /// with its own workspace cells). `Placement::All` opens one window per
    /// monitor in this process and follows the monitors as they change.
    /// `edge` places the bars at the top or bottom.
    fn new(placement: Placement, edge: Edge) -> Result<Self> {
        update_pipe().ok_or("cannot create source wake pipe")?;
        let cfg = Config::load_resilient();
        let theme = match Theme::load(&cfg.theme) {
            Ok(t) => t,
            Err(e) => {
                eprintln!(
                    "nirubar: theme {:?} has an error, using niru-noir: {e}",
                    cfg.theme
                );
                Theme::load("niru-noir")?
            }
        };
        let icons = cfg.bar.icons;
        let (c, s) = x11rb::connect(None)?;
        let screen = &c.setup().roots[s];
        let root = screen.root;
        let (screen_w, root_height) = (screen.width_in_pixels, screen.height_in_pixels);

        let mut atoms = HashMap::new();
        for n in [
            "_NET_WM_WINDOW_TYPE",
            "_NET_WM_WINDOW_TYPE_DOCK",
            "_NET_WM_STRUT_PARTIAL",
            "_NET_WM_STRUT",
            "_NET_WM_NAME",
            "_NET_WM_PID",
            "_NET_WM_WINDOW_OPACITY",
            "UTF8_STRING",
            "_NET_CURRENT_DESKTOP",
            "_NET_CLIENT_LIST",
            "_NET_WM_DESKTOP",
            "_NET_ACTIVE_WINDOW",
            "_NET_DESKTOP_NAMES",
            nirux_ipc::prop::MONITORS.name,
            "_NIRUWM_SCRATCHPADS",
            "_NIRUWM_URGENT",
            "_NIRUWM_LAYOUT",
            nirux_ipc::prop::WM_MODE.name,
            nirux_ipc::prop::STUDIO.name,
            nirux_ipc::prop::PRESENTING.name,
            nirux_ipc::prop::FRUGAL.name,
            "_NIRUIDLE_HOLDERS",
            "_NIRUWM_XRUNS",
            nirux_ipc::prop::STUDIO_SAVED.name,
            nirux_ipc::prop::WM_COMMAND.name,
            "_NIRUBAR_SELECTION",
            "_NIRUBAR_SELECTION_ALL",
            "_NIRUBAR_REDRAW",
            nirux_ipc::prop::CONFIG_SERIAL.name,
            nirux_ipc::prop::WM_COMMAND.name,
            "_NIRU_TRAY_ACTIVATE",
        ] {
            atoms.insert(n, c.intern_atom(false, n.as_bytes())?.reply()?.atom);
        }

        let all_monitors = matches!(placement, Placement::All);
        // An `--all-monitors` process is one per display: a second one exits
        // before it opens a window.
        let all_selection = if all_monitors {
            let atom = atoms["_NIRUBAR_SELECTION_ALL"];
            if c.get_selection_owner(atom)?.reply()?.owner != 0 {
                return Err("NIRUBAR is already running on every monitor".into());
            }
            Some(atom)
        } else {
            None
        };
        let (monitors, primary) = match &placement {
            Placement::Monitor(monitor) => (vec![monitor.clone()], None),
            Placement::All => {
                let found = discover_monitors(&c, root, &atoms, screen_w, root_height);
                (
                    found.monitors.into_iter().map(Some).collect(),
                    found.primary,
                )
            }
        };

        // Every window, with the selection that makes it the bar of its
        // monitor. One process per monitor refuses a monitor that has a bar;
        // the all-monitors process leaves such a monitor to that bar.
        let mut states = Vec::new();
        for monitor in monitors {
            let geometry = bar_geometry(monitor, edge, cfg.bar_height, screen_w, root_height)?;
            let monitor_key = geometry
                .monitor
                .as_ref()
                .map(Monitor::key)
                .unwrap_or_else(|| "screen".into());
            let selection = c
                .intern_atom(
                    false,
                    format!("_NIRUBAR_SELECTION_{monitor_key}").as_bytes(),
                )?
                .reply()?
                .atom;
            if c.get_selection_owner(selection)?.reply()?.owner != 0 {
                if all_monitors {
                    eprintln!("nirubar: monitor {monitor_key} already has a bar; leaving it");
                    continue;
                }
                return Err(format!("NIRUBAR is already running on monitor {monitor_key}").into());
            }
            let win = open_window(&c, root, &atoms, &cfg, &theme, &geometry, edge, root_height)?;
            c.set_selection_owner(win, selection, x11rb::CURRENT_TIME)?;
            states.push(OutputState::new(win, geometry, selection, &cfg.bar));
        }
        if states.is_empty() {
            return Err("every monitor already has a bar".into());
        }

        // The selections of the process: a one-monitor bar holds them on its
        // own window, as it always did; the all-monitors bar on a window
        // that is never shown, so monitors can come and go under it.
        let leader = if all_monitors {
            let leader = c.generate_id()?;
            c.create_window(
                0,
                leader,
                root,
                -1,
                -1,
                1,
                1,
                0,
                WindowClass::INPUT_ONLY,
                0,
                &CreateWindowAux::new().override_redirect(1),
            )?;
            // Deliberately unnamed: `nirux doctor` counts the windows called
            // NIRUBAR against the monitors.
            leader
        } else {
            states[0].win
        };
        if let Some(atom) = all_selection {
            c.set_selection_owner(leader, atom, x11rb::CURRENT_TIME)?;
        }
        let legacy = atoms["_NIRUBAR_SELECTION"];
        if c.get_selection_owner(legacy)?.reply()?.owner == 0 {
            c.set_selection_owner(leader, legacy, x11rb::CURRENT_TIME)?;
        }

        let gc = c.generate_id()?;
        let max_width = states.iter().map(|s| s.width).max().unwrap_or(1);
        let mut renderer = render::Renderer::new(&c, root, &cfg, max_width)?;
        let background = Theme::pixel(&theme.background)?;
        c.create_gc(
            gc,
            if all_monitors { root } else { states[0].win },
            &CreateGCAux::new()
                .foreground(Theme::pixel(&theme.foreground)?)
                .background(background),
        )?;
        c.change_window_attributes(
            root,
            // Only property and structure events. Selecting BUTTON_PRESS here
            // would also claim SubstructureRedirect on the root, which is the
            // window manager's lock: the bar would then stop the WM from
            // starting at all. Clicks outside an open panel are caught by the
            // panel's own catch-all window instead.
            &ChangeWindowAttributesAux::new()
                .event_mask(EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY),
        )?;
        for state in &states {
            c.map_window(state.win)?;
        }
        c.flush()?;

        renderer.resize(&c, root, max_width, cfg.bar_height)?;
        // A tray only when asked for, since it owns an X selection that
        // another tray program may already hold. Only the primary monitor
        // owns it: otherwise the first bar to start wins and the tray moves
        // between screens from one login to the next.
        let primary = primary.or_else(|| {
            displays::query(&c, root)
                .or_else(status::display_outputs_xrandr)
                .and_then(|outputs| outputs.into_iter().find(|output| output.primary))
                .map(|output| output.name)
        });
        let owner = tray_owner(&states, primary.as_deref());
        let owns_tray = cfg.bar.tray && owner.is_some();
        if let Some(index) = owner.filter(|_| owns_tray) {
            let state = &mut states[index];
            state.tray = match tray::Tray::new(&c, root, s, state.win) {
                Ok(t) => Some(t),
                Err(e) => {
                    eprintln!("nirubar: tray: {e}");
                    None
                }
            };
            // StatusNotifierItem is independent of the XEmbed selection: an
            // app may register even when another program already owns the X
            // tray.
            state.sni = match sni::Host::new() {
                Ok(host) => host,
                Err(e) => {
                    eprintln!("nirubar: sni: {e}");
                    None
                }
            };
        }
        let icons = crate::choose_icons(&renderer, icons);
        // Resolve the volume and media glyphs against the loaded font, the
        // same way the bar's own icons are chosen. Without this a fresh start
        // used the defaults and drew plain text, while a reload looked right.
        let mut cfg = cfg;
        cfg.bar.volume_icons = Some(av::volume_icons(|ch| renderer.has_glyph(ch), cfg.bar.icons));
        cfg.bar.media_icons = Some(av::media_icons(|ch| renderer.has_glyph(ch), cfg.bar.icons));
        // Before the modules exist: a follower must not start pw-dump.
        let share = share::Share::new(&c, s, root, leader);
        let meeting_hub = auto_meeting_wanted(&cfg).then(crate::privacy::Hub::get);
        // The first window's screen travels into the shared module list:
        // only the per-screen modules (display, layout) need it, and every
        // other window gets its own instances of those.
        let modules = module::build(
            &cfg,
            icons,
            states[0].layout_text.clone(),
            states[0].screen(),
        );
        let (watcher, polled) = watch_modules(&modules, &ws_watches(&cfg.bar));
        for state in states.iter_mut().skip(1) {
            state.screen_modules = screen_modules(&modules, icons, state);
        }
        let cells = cfg.bar.cell_width as i16;
        let ws_state = wsview::State::load();
        let (ws_show, ws_style) = wsview::effective(&cfg.bar.workspaces, &ws_state);
        let mut states = states.into_iter();
        let first = states.next().ok_or("no bar window")?;
        let mut parked: Vec<Option<OutputState>> = vec![None];
        parked.extend(states.map(Some));
        let history = cfg
            .bar
            .history
            .enabled
            .then(|| history::History::start(cfg.bar.history.keep_hours));
        let bar = Self {
            c,
            root,
            win: first.win,
            gc,
            width: first.width,
            height: cfg.bar_height,
            theme,
            cfg,
            atoms,
            renderer,
            last_frame: String::new(),
            snapshot_dirty: true,
            presenting: false,
            files_checked: std::time::Instant::now(),
            file_check_every: file_check_every(&watcher),
            watched_clients: std::collections::HashSet::new(),
            bar_x: first.bar_x,
            bar_y: first.bar_y,
            edge,
            root_height,
            monitor: first.monitor,
            icons,
            tray: first.tray,
            sni: first.sni,
            sni_hits: Vec::new(),
            sni_menu: None,
            scratch_menu: None,
            tab_slots: Vec::new(),
            modules,
            layout_text: first.layout_text,
            rendered: Vec::new(),
            monitor_managed: false,
            selection: first.selection,
            workspaces: first.workspaces,
            ws_show,
            ws_style,
            ws_state,
            retro_cache: retro_ws::Cache::default(),
            ws_trace: std::env::var_os("NIRUBAR_WS_TRACE").is_some(),
            placed: Vec::new(),
            overflow: None,
            hidden: Vec::new(),
            helpers: helpers::HelperPool::new(4),
            cells,
            popup: None,
            title_shown: None,
            title_since: std::time::Instant::now(),
            share,
            meeting_hub,
            panel_actions: Vec::new(),
            reopen: None,
            pending_steps: HashMap::new(),
            pending_tab: None,
            tab_requested: None,
            full_render_at: std::time::Instant::now(),
            next_full: std::time::Instant::now(),
            watcher,
            polled,
            title_due: None,
            files_follow_watch: std::env::var_os("NIRUBAR_FILE_CHECK_SECONDS").is_none(),
            title_cache: String::new(),
            shared_rendered: Vec::new(),
            shared_full: true,
            parked,
            cur: 0,
            all_monitors,
            screen_num: s,
            all_selection,
            gates: Vec::new(),
            gate_texts: Vec::new(),
            bar_mode: wmstate::BarMode::Full,
            history,
            slider_jobs: HashMap::new(),
            meter: None,
        };
        if all_monitors {
            bar.watch_randr();
        }
        Ok(bar)
    }

    /// Swap the current window's fields with `state`.
    fn swap_output(&mut self, state: &mut OutputState) {
        use std::mem::swap;
        swap(&mut self.win, &mut state.win);
        swap(&mut self.width, &mut state.width);
        swap(&mut self.bar_x, &mut state.bar_x);
        swap(&mut self.bar_y, &mut state.bar_y);
        swap(&mut self.monitor, &mut state.monitor);
        swap(&mut self.selection, &mut state.selection);
        swap(&mut self.workspaces, &mut state.workspaces);
        swap(&mut self.monitor_managed, &mut state.monitor_managed);
        swap(&mut self.layout_text, &mut state.layout_text);
        swap(&mut self.placed, &mut state.placed);
        swap(&mut self.overflow, &mut state.overflow);
        swap(&mut self.hidden, &mut state.hidden);
        swap(&mut self.sni_hits, &mut state.sni_hits);
        swap(&mut self.last_frame, &mut state.last_frame);
        swap(&mut self.rendered, &mut state.rendered);
        swap(&mut self.snapshot_dirty, &mut state.snapshot_dirty);
        swap(&mut self.tray, &mut state.tray);
        swap(&mut self.sni, &mut state.sni);
        swap(&mut self.sni_menu, &mut state.sni_menu);
        swap(&mut self.scratch_menu, &mut state.scratch_menu);
        swap(&mut self.tab_slots, &mut state.tab_slots);
        swap(&mut self.popup, &mut state.popup);
        swap(&mut self.panel_actions, &mut state.panel_actions);
        swap(&mut self.reopen, &mut state.reopen);
        for (index, module) in state.screen_modules.iter_mut() {
            if let Some(slot) = self.modules.get_mut(*index) {
                swap(slot, module);
            }
        }
    }

    /// Make window `index` the current one.
    fn select(&mut self, index: usize) {
        if index == self.cur || index >= self.parked.len() {
            return;
        }
        let Some(mut state) = self.parked[index].take() else {
            return;
        };
        self.swap_output(&mut state);
        self.parked[self.cur] = Some(state);
        self.cur = index;
    }

    fn outputs(&self) -> usize {
        self.parked.len()
    }

    /// The window an event belongs to: a bar window, its panel or its tray.
    /// `None` for the root, a client, or anything else every window shares.
    fn output_of(&self, event: &Event) -> Option<usize> {
        let w = match event {
            Event::ButtonPress(e) => e.event,
            Event::ButtonRelease(e) => e.event,
            Event::KeyPress(e) => e.event,
            Event::KeyRelease(e) => e.event,
            Event::Expose(e) => e.window,
            Event::MotionNotify(e) => e.event,
            Event::EnterNotify(e) => e.event,
            Event::LeaveNotify(e) => e.event,
            Event::ClientMessage(e) => e.window,
            Event::DestroyNotify(e) => e.event,
            Event::UnmapNotify(e) => e.event,
            Event::MapNotify(e) => e.event,
            Event::ReparentNotify(e) => e.event,
            Event::ConfigureNotify(e) => e.event,
            Event::SelectionClear(e) => e.owner,
            Event::SelectionRequest(e) => e.owner,
            _ => return None,
        };
        if w == self.root {
            // Escape is grabbed at the root while a panel is open.
            if is_dismiss_key(event) {
                return (0..self.outputs()).find(|&i| {
                    if i == self.cur {
                        self.popup.is_some()
                    } else {
                        self.parked[i].as_ref().is_some_and(|s| s.popup.is_some())
                    }
                });
            }
            return None;
        }
        (0..self.outputs()).find(|&i| {
            if i == self.cur {
                output_owns(self.win, &self.popup, &self.tray, w)
            } else {
                self.parked[i].as_ref().is_some_and(|s| s.owns(w))
            }
        })
    }

    /// Mark every window for a new frame (and a new look at the root).
    fn invalidate_all(&mut self, snapshot: bool) {
        self.last_frame.clear();
        self.snapshot_dirty |= snapshot;
        for state in self.parked.iter_mut().flatten() {
            state.last_frame.clear();
            state.snapshot_dirty |= snapshot;
        }
    }

    /// Ask RandR for monitor changes on the bar's own connection.
    fn watch_randr(&self) {
        let mask = randr::NotifyMask::SCREEN_CHANGE
            | randr::NotifyMask::OUTPUT_CHANGE
            | randr::NotifyMask::CRTC_CHANGE;
        if randr_events(&self.c, self.root).is_some() {
            let _ = self.c.randr_select_input(self.root, mask);
            let _ = self.c.flush();
        }
    }

    /// Bring the windows in line with the monitors: a new monitor gets a
    /// window, a moved or resized one has its window moved, and a monitor
    /// that left takes its window with it. The modules and their sources stay
    /// as they are; nothing restarts.
    fn follow_monitors(&mut self) -> Result<()> {
        if !self.all_monitors {
            return Ok(());
        }
        // The screen as it is now: the connection's setup keeps the size it
        // had when the bar started, and a monitor switch changes it.
        let (screen_w, screen_h) = self.root_size();
        self.root_height = screen_h;
        let found = discover_monitors(&self.c, self.root, &self.atoms, screen_w, screen_h);
        if found.monitors.is_empty() {
            return Ok(());
        }
        let mut wanted = Vec::new();
        for monitor in found.monitors {
            wanted.push(bar_geometry(
                Some(monitor),
                self.edge,
                self.height,
                screen_w,
                self.root_height,
            )?);
        }
        let key = |m: &Option<Monitor>| m.as_ref().map(Monitor::key).unwrap_or_default();
        let current: Vec<(String, i16, i16, u16)> = (0..self.outputs())
            .map(|i| {
                if i == self.cur {
                    (key(&self.monitor), self.bar_x, self.bar_y, self.width)
                } else {
                    let s = self.parked[i].as_ref().expect("parked output");
                    (key(&s.monitor), s.bar_x, s.bar_y, s.width)
                }
            })
            .collect();
        let desired: Vec<(String, i16, i16, u16)> = wanted
            .iter()
            .map(|g| (key(&g.monitor), g.x, g.y, g.width))
            .collect();
        if current == desired {
            return Ok(());
        }

        // Windows whose monitor left. The current window must stay while it
        // is current, so another one becomes current first.
        let gone: Vec<usize> = (0..current.len())
            .filter(|&i| !desired.iter().any(|d| d.0 == current[i].0))
            .collect();
        if gone.len() == current.len() {
            // Every monitor is new (renamed): keep the first window and move
            // it, so the process always has one.
            let first = wanted[0].clone();
            self.select(0);
            self.move_current(first)?;
            self.follow_monitors()?;
            // The look above may find nothing more to do, and the drawing
            // surface must still grow with the moved window: a laptop panel
            // swapped for a wider screen kept the old width's surface, so
            // only the workspaces (left) showed until a restart.
            return self.finish_follow(found.primary.as_deref());
        }
        if gone.contains(&self.cur) {
            if let Some(keep) = (0..current.len()).find(|i| !gone.contains(i)) {
                self.select(keep);
            }
        }
        let mut orphan_sni = None;
        for &index in gone.iter().rev() {
            let Some(mut state) = self.parked[index].take() else {
                continue;
            };
            if let Some(p) = state.popup.take() {
                let _ = p.destroy(&self.c, self.root);
            }
            if let Some(t) = state.tray.take() {
                t.release(&self.c);
            }
            if state.sni.is_some() {
                orphan_sni = state.sni.take();
            }
            let _ = self.c.destroy_window(state.win);
            eprintln!(
                "nirubar: monitor {} left; its bar closed",
                key(&state.monitor)
            );
            self.parked.remove(index);
            if self.cur > index {
                self.cur -= 1;
            }
        }
        // Windows that stay, at the monitor's new place.
        for geometry in &wanted {
            let name = key(&geometry.monitor);
            let existing = (0..self.outputs()).find(|&i| {
                if i == self.cur {
                    key(&self.monitor) == name
                } else {
                    self.parked[i]
                        .as_ref()
                        .is_some_and(|s| key(&s.monitor) == name)
                }
            });
            match existing {
                Some(i) => {
                    self.select(i);
                    if (self.bar_x, self.bar_y, self.width)
                        != (geometry.x, geometry.y, geometry.width)
                        || self.monitor.as_ref().map(|m| m.h)
                            != geometry.monitor.as_ref().map(|m| m.h)
                    {
                        self.move_current(geometry.clone())?;
                    }
                }
                None => self.add_output(geometry.clone())?,
            }
        }
        if let Some(host) = orphan_sni {
            // The tray host is not tied to a window: it moves with the tray.
            let owner = self.tray_owner_index(found.primary.as_deref());
            if let Some(index) = owner {
                self.select(index);
                if self.sni.is_none() {
                    self.sni = Some(host);
                }
            }
        }
        self.finish_follow(found.primary.as_deref())
    }

    /// After the windows changed: the drawing surface as wide as the widest
    /// window, the tray on its screen, and a full new frame everywhere.
    fn finish_follow(&mut self, primary: Option<&str>) -> Result<()> {
        let widths: Vec<u16> = (0..self.outputs())
            .map(|i| {
                if i == self.cur {
                    self.width
                } else {
                    self.parked[i].as_ref().map_or(0, |s| s.width)
                }
            })
            .collect();
        self.renderer
            .resize(&self.c, self.root, surface_width(&widths), self.height)?;
        self.place_tray(primary)?;
        self.invalidate_all(true);
        self.c.flush()?;
        Ok(())
    }

    /// The root window's size now (the setup's when the server does not say).
    fn root_size(&self) -> (u16, u16) {
        let screen = &self.c.setup().roots[self.screen_num];
        self.c
            .get_geometry(self.root)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map(|g| (g.width, g.height))
            .unwrap_or((screen.width_in_pixels, screen.height_in_pixels))
    }

    /// Move and resize the current window to `geometry`.
    fn move_current(&mut self, geometry: Geometry) -> Result<()> {
        self.close_popup()?;
        self.bar_x = geometry.x;
        self.bar_y = geometry.y;
        self.width = geometry.width;
        let renamed =
            self.monitor.as_ref().map(Monitor::key) != geometry.monitor.as_ref().map(Monitor::key);
        self.monitor = geometry.monitor;
        self.c.configure_window(
            self.win,
            &ConfigureWindowAux::new()
                .x(i32::from(self.bar_x))
                .y(i32::from(self.bar_y))
                .width(u32::from(self.width)),
        )?;
        set_strut(
            &self.c,
            self.win,
            &self.atoms,
            self.height,
            self.width,
            self.bar_x,
            self.edge,
            reserves(self.edge, self.bar_y, self.height, self.root_height),
        )?;
        if renamed {
            self.rename_selection()?;
            let state = self.current_screen_state();
            let screen_modules = screen_modules(&self.modules, self.icons, &state);
            for (index, module) in screen_modules {
                if let Some(slot) = self.modules.get_mut(index) {
                    *slot = module;
                }
            }
        }
        self.last_frame.clear();
        self.snapshot_dirty = true;
        Ok(())
    }

    /// The current window now stands for another monitor: hand back the
    /// old monitor's selection, so a bar can open there again when it
    /// returns (it used to be refused as "already has a bar"), and take the
    /// new one's when it is free.
    fn rename_selection(&mut self) -> Result<()> {
        let key = self
            .monitor
            .as_ref()
            .map(Monitor::key)
            .unwrap_or_else(|| "screen".into());
        let selection = self
            .c
            .intern_atom(false, format!("_NIRUBAR_SELECTION_{key}").as_bytes())?
            .reply()?
            .atom;
        if selection == self.selection {
            return Ok(());
        }
        let old = std::mem::replace(&mut self.selection, selection);
        if self.c.get_selection_owner(old)?.reply()?.owner == self.win {
            self.c
                .set_selection_owner(x11rb::NONE, old, x11rb::CURRENT_TIME)?;
        }
        if self.c.get_selection_owner(selection)?.reply()?.owner == 0 {
            self.c
                .set_selection_owner(self.win, selection, x11rb::CURRENT_TIME)?;
        }
        Ok(())
    }

    /// A stand-in carrying the current window's screen, for building its
    /// per-screen modules.
    fn current_screen_state(&self) -> OutputState {
        let mut state = OutputState::new(
            self.win,
            Geometry {
                x: self.bar_x,
                y: self.bar_y,
                width: self.width,
                monitor: self.monitor.clone(),
            },
            self.selection,
            &self.cfg.bar,
        );
        state.layout_text = self.layout_text.clone();
        state
    }

    /// Open a window for a monitor that arrived.
    fn add_output(&mut self, geometry: Geometry) -> Result<()> {
        let monitor_key = geometry
            .monitor
            .as_ref()
            .map(Monitor::key)
            .unwrap_or_else(|| "screen".into());
        let selection = self
            .c
            .intern_atom(
                false,
                format!("_NIRUBAR_SELECTION_{monitor_key}").as_bytes(),
            )?
            .reply()?
            .atom;
        if self.c.get_selection_owner(selection)?.reply()?.owner != 0 {
            eprintln!("nirubar: monitor {monitor_key} already has a bar; leaving it");
            return Ok(());
        }
        let win = open_window(
            &self.c,
            self.root,
            &self.atoms,
            &self.cfg,
            &self.theme,
            &geometry,
            self.edge,
            self.root_height,
        )?;
        self.c
            .set_selection_owner(win, selection, x11rb::CURRENT_TIME)?;
        self.c.map_window(win)?;
        let mut state = OutputState::new(win, geometry, selection, &self.cfg.bar);
        state.screen_modules = screen_modules(&self.modules, self.icons, &state);
        eprintln!("nirubar: monitor {monitor_key} arrived; its bar opened");
        self.parked.push(Some(state));
        Ok(())
    }

    /// The window that should hold the tray: the primary monitor's, else the
    /// first one.
    fn tray_owner_index(&self, primary: Option<&str>) -> Option<usize> {
        let name = |i: usize| -> Option<String> {
            if i == self.cur {
                self.monitor.as_ref().and_then(|m| m.name.clone())
            } else {
                self.parked[i]
                    .as_ref()
                    .and_then(|s| s.monitor.as_ref().and_then(|m| m.name.clone()))
            }
        };
        let names: Vec<Option<String>> = (0..self.outputs()).map(name).collect();
        primary
            .and_then(|p| names.iter().position(|n| n.as_deref() == Some(p)))
            .or((!names.is_empty()).then_some(0))
    }

    /// Keep the tray (and the tray host) on the primary monitor's window.
    fn place_tray(&mut self, primary: Option<&str>) -> Result<()> {
        if !self.cfg.bar.tray {
            return Ok(());
        }
        let Some(owner) = self.tray_owner_index(primary) else {
            return Ok(());
        };
        let holder = (0..self.outputs()).find(|&i| {
            if i == self.cur {
                self.tray.is_some() || self.sni.is_some()
            } else {
                self.parked[i]
                    .as_ref()
                    .is_some_and(|s| s.tray.is_some() || s.sni.is_some())
            }
        });
        if holder == Some(owner) {
            return Ok(());
        }
        let mut host = None;
        let mut had_tray = holder.is_none();
        if let Some(index) = holder {
            self.select(index);
            self.close_popup()?;
            if let Some(t) = self.tray.take() {
                t.release(&self.c);
                had_tray = true;
            }
            host = self.sni.take();
            self.last_frame.clear();
        }
        self.select(owner);
        if had_tray {
            self.tray = match tray::Tray::new(&self.c, self.root, self.screen_num, self.win) {
                Ok(t) => Some(t),
                Err(e) => {
                    eprintln!("nirubar: tray: {e}");
                    None
                }
            };
        }
        self.sni = match host {
            Some(host) => Some(host),
            None => match sni::Host::new() {
                Ok(host) => host,
                Err(e) => {
                    eprintln!("nirubar: sni: {e}");
                    None
                }
            },
        };
        self.last_frame.clear();
        Ok(())
    }

    /// Collect the EWMH state the bar displays.
    fn snapshot(&mut self) {
        if self.cfg.bar.modules.iter().any(|m| m == "scratchpad") {
            let text = self
                .c
                .get_property(
                    false,
                    self.root,
                    self.atom("_NIRUWM_SCRATCHPADS"),
                    self.atom("UTF8_STRING"),
                    0,
                    4096,
                )
                .ok()
                .and_then(|r| r.reply().ok())
                .map(|r| String::from_utf8_lossy(&r.value).to_string())
                .unwrap_or_default();
            if let Ok(mut slots) = scratchpad::shared().lock() {
                *slots = scratchpad::parse(&text);
            }
        }
        // NIRUIDLE's holders of the idle ladder (NIRUWM 0.57), for `awake`.
        if self.cfg.bar.modules.iter().any(|m| m == "awake") {
            let text = self
                .c
                .get_property(
                    false,
                    self.root,
                    self.atom("_NIRUIDLE_HOLDERS"),
                    AtomEnum::ANY,
                    0,
                    4096,
                )
                .ok()
                .and_then(|r| r.reply().ok())
                .map(|r| String::from_utf8_lossy(&r.value).to_string())
                .unwrap_or_default();
            if let Ok(mut holders) = status::IDLE_HOLDERS.lock() {
                *holders = text;
            }
        }
        // NIRUWM's xrun warning while studio mode is on (0.57), for `xruns`
        // and the count in `buffer`'s panel.
        if self
            .cfg
            .bar
            .modules
            .iter()
            .any(|m| m == "xruns" || m == "buffer")
        {
            let text = self
                .c
                .get_property(
                    false,
                    self.root,
                    self.atom("_NIRUWM_XRUNS"),
                    AtomEnum::ANY,
                    0,
                    4096,
                )
                .ok()
                .and_then(|r| r.reply().ok())
                .map(|r| String::from_utf8_lossy(&r.value).to_string())
                .unwrap_or_default();
            if let Ok(mut xruns) = status::XRUNS.lock() {
                *xruns = text;
            }
        }
        // NIRUWM 0.59's studio record: the forced buffer and who chose it,
        // for `buffer`.
        if self.cfg.bar.modules.iter().any(|m| m == "buffer") {
            let text = self
                .c
                .get_property(
                    false,
                    self.root,
                    self.atom(nirux_ipc::prop::STUDIO_SAVED.name),
                    AtomEnum::ANY,
                    0,
                    4096,
                )
                .ok()
                .and_then(|r| r.reply().ok())
                .map(|r| String::from_utf8_lossy(&r.value).to_string())
                .unwrap_or_default();
            if let Ok(mut saved) = status::STUDIO_SAVED.lock() {
                *saved = text;
            }
        }
        // NIRUWM 0.20's studio mode, shown by the work-mode module.
        let studio = self
            .c
            .get_property(
                false,
                self.root,
                self.atom(nirux_ipc::prop::STUDIO.name),
                AtomEnum::ANY,
                0,
                4,
            )
            .ok()
            .and_then(|r| r.reply().ok())
            .is_some_and(|r| status::parse_studio(&r.value));
        status::STUDIO.store(studio, std::sync::atomic::Ordering::Relaxed);
        // NIRUWM 0.40's frugal mode on battery: no title scroll.
        let frugal = self
            .c
            .get_property(
                false,
                self.root,
                self.atom(nirux_ipc::prop::FRUGAL.name),
                AtomEnum::ANY,
                0,
                1,
            )
            .ok()
            .and_then(|r| r.reply().ok())
            .is_some_and(|r| r.value == b"1");
        status::FRUGAL.store(frugal, std::sync::atomic::Ordering::Relaxed);
        // NIRUWM 0.41's binding mode, shown beside the layout.
        let mode = self
            .c
            .get_property(
                false,
                self.root,
                self.atom(nirux_ipc::prop::WM_MODE.name),
                AtomEnum::ANY,
                0,
                16,
            )
            .ok()
            .and_then(|r| r.reply().ok())
            .map(|r| String::from_utf8_lossy(&r.value).trim().to_string())
            .unwrap_or_default();
        if let Ok(mut value) = status::BINDING_MODE.lock() {
            *value = mode;
        }
        // The root name (`xsetroot -name`), read only for the module that
        // shows it.
        if self.cfg.bar.modules.iter().any(|m| m == "rootname") {
            let name = self
                .c
                .get_property(false, self.root, AtomEnum::WM_NAME, AtomEnum::ANY, 0, 256)
                .ok()
                .and_then(|r| r.reply().ok())
                .map(|r| status::decode_root_name(&r.value))
                .unwrap_or_default();
            if let Ok(mut value) = status::ROOT_NAME.lock() {
                *value = name;
            }
        }
        // `niructl present on`: one small property read per root change.
        let presenting = self
            .c
            .get_property(
                false,
                self.root,
                self.atom(nirux_ipc::prop::PRESENTING.name),
                AtomEnum::CARDINAL,
                0,
                1,
            )
            .ok()
            .and_then(|r| r.reply().ok())
            .is_some_and(|r| status::parse_presenting(&r.value));
        if presenting != self.presenting {
            self.presenting = presenting;
            // Every module hidden or shown again renders now, on every
            // window, and the layout is fitted afresh: an idle bar would
            // otherwise reuse the empty strings until its next full render.
            self.invalidate_all(false);
            self.next_full = std::time::Instant::now();
            // A panel left open on a module that is now hidden would keep
            // showing exactly what presenting is meant to hide.
            if presenting {
                let open = self.popup.as_ref().map(|p| p.module);
                let hide = open
                    .and_then(|i| self.modules.get(i))
                    .is_some_and(|m| self.cfg.bar.hidden_while_presenting(m.name(), true));
                if hide {
                    let _ = self.close_popup();
                }
            }
        }
        let current_layout = self
            .c
            .get_property(
                false,
                self.root,
                self.atom("_NIRUWM_LAYOUT"),
                self.atom("UTF8_STRING"),
                0,
                64,
            )
            .ok()
            .and_then(|r| r.reply().ok())
            .map(|r| String::from_utf8_lossy(&r.value).trim().to_string())
            .unwrap_or_default();
        if !current_layout.is_empty() {
            if let Ok(mut value) = self.layout_text.lock() {
                *value = current_layout;
            }
        }
        let layout_text = self
            .c
            .get_property(
                false,
                self.root,
                self.atom(nirux_ipc::prop::MONITORS.name),
                self.atom("UTF8_STRING"),
                0,
                4096,
            )
            .ok()
            .and_then(|r| r.reply().ok())
            .map(|r| String::from_utf8_lossy(&r.value).to_string())
            .unwrap_or_default();
        let layout = parse_monitor_layout(&layout_text, &self.monitor);
        self.monitor_managed = layout.is_some();
        // The manager publishes each screen's own workspace layout in
        // `_NIRUWM_MONITORS`, so this bar shows what its screen is tiling with,
        // not whichever screen has focus. A newer manager adds an eighth field;
        // without it the global `_NIRUWM_LAYOUT` above stands.
        if let Some(own) = layout.as_ref().and_then(|l| l.layout.clone()) {
            if let Ok(mut value) = self.layout_text.lock() {
                *value = own;
            }
        }
        let fallback_active = self
            .values(self.root, "_NET_CURRENT_DESKTOP")
            .first()
            .copied()
            .unwrap_or(0);
        let (offset, count, active) = layout
            .as_ref()
            .map(|l| (l.offset, l.count, l.active))
            .unwrap_or((0, self.workspaces.names.len().max(1), fallback_active));

        let names = layout.as_ref().and_then(|_| {
            let reply = self
                .c
                .get_property(
                    false,
                    self.root,
                    self.atom("_NET_DESKTOP_NAMES"),
                    self.atom("UTF8_STRING"),
                    0,
                    (count * 256) as u32,
                )
                .ok()?
                .reply()
                .ok()?;
            let all: Vec<String> = reply
                .value
                .split(|b| *b == 0)
                .filter(|v| !v.is_empty())
                .map(|v| String::from_utf8_lossy(v).to_string())
                .collect();
            let start = offset as usize;
            all.get(start..start + count).map(|s| s.to_vec())
        });

        let mut occupied = vec![false; count];
        let clients = self
            .c
            .get_property(
                false,
                self.root,
                self.atom("_NET_CLIENT_LIST"),
                AtomEnum::WINDOW,
                0,
                4096,
            )
            .ok()
            .and_then(|r| r.reply().ok())
            .and_then(|r| r.value32().map(|v| v.collect::<Vec<_>>()))
            .unwrap_or_default();
        self.watched_clients
            .retain(|window| clients.contains(window));
        if self.monitor_managed && !self.watched_clients.is_empty() {
            // NIRUWM publishes desktop-placement changes on the root. Avoid
            // subscribing to every client's unrelated high-rate properties.
            for window in self.watched_clients.drain() {
                if let Ok(cookie) = self.c.change_window_attributes(
                    window,
                    &ChangeWindowAttributesAux::new().event_mask(EventMask::NO_EVENT),
                ) {
                    let _ = cookie.check();
                }
            }
        }
        for w in clients {
            if !self.monitor_managed && !self.watched_clients.contains(&w) {
                if let Ok(cookie) = self.c.change_window_attributes(
                    w,
                    &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
                ) {
                    if cookie.check().is_ok() {
                        self.watched_clients.insert(w);
                    }
                }
            }
            if let Some(t) = self.values(w, "_NET_WM_DESKTOP").first() {
                if *t >= offset && *t < offset + count as u32 {
                    occupied[(*t - offset) as usize] = true;
                }
            }
        }
        self.workspaces.update(offset, active, names, occupied);
        let animate = self.ws_style == wsview::Style::Retro && self.cfg.bar.workspaces.animate;
        let count = self.workspaces.names.len();
        let active = self.workspaces.active as usize;
        self.workspaces
            .anim
            .retarget(count, active, animate, std::time::Instant::now());

        // NIRUWM 0.19.0 lists the windows that asked for attention. Each bar
        // marks the cells of its own screen; a scratchpad (desktop
        // 0xFFFFFFFF) is marked by the scratchpad module.
        let urgent: Vec<u32> = if self.monitor_managed {
            self.c
                .get_property(
                    false,
                    self.root,
                    self.atom("_NIRUWM_URGENT"),
                    AtomEnum::WINDOW,
                    0,
                    1024,
                )
                .ok()
                .and_then(|r| r.reply().ok())
                .and_then(|r| r.value32().map(|v| v.collect::<Vec<_>>()))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let desktops: Vec<u32> = urgent
            .iter()
            .filter_map(|w| self.values(*w, "_NET_WM_DESKTOP").first().copied())
            .collect();
        self.workspaces.set_urgent(&desktops);
        if !desktops.is_empty() {
            self.workspaces.urgent_colour = self.theme.urgent_pixel(&self.cfg.theme);
        }
        if let Ok(mut slots) = scratchpad::shared().lock() {
            for slot in slots.iter_mut() {
                slot.urgent = slot.window != 0 && urgent.contains(&slot.window);
            }
            // A dialog of a scratchpad: mark the scratchpad it belongs to,
            // which is the shown one when there is one.
            if self.workspaces.scratch_urgent && !slots.iter().any(|s| s.urgent) {
                let index = slots
                    .iter()
                    .position(|s| s.shown)
                    .or_else(|| slots.iter().position(|s| s.window != 0));
                if let Some(i) = index {
                    slots[i].urgent = true;
                }
            }
        }
    }

    fn title(&mut self) -> String {
        if !self.cfg.bar.show_title {
            return String::new();
        }
        if self.title_allowed().is_none() {
            return String::new();
        }
        self.title_text()
    }

    /// The active window's title, without touching the delay timer.
    fn title_text(&self) -> String {
        let Some(w) = self
            .values(self.root, "_NET_ACTIVE_WINDOW")
            .first()
            .copied()
            .filter(|w| *w != 0)
        else {
            return String::new();
        };
        let name = self
            .c
            .get_property(
                false,
                w,
                self.atom("_NET_WM_NAME"),
                self.atom("UTF8_STRING"),
                0,
                256,
            )
            .ok()
            .and_then(|r| r.reply().ok())
            .map(|r| r.value)
            .unwrap_or_default();
        let name = if name.is_empty() {
            self.c
                .get_property(false, w, AtomEnum::WM_NAME, AtomEnum::ANY, 0, 256)
                .ok()
                .and_then(|r| r.reply().ok())
                .map(|r| r.value)
                .unwrap_or_default()
        } else {
            name
        };
        truncate_title(&String::from_utf8_lossy(&name), self.cfg.bar.title_max)
    }

    /// The active window, if the title should be shown right now.
    fn title_allowed(&mut self) -> Option<Window> {
        let active = self
            .values(self.root, "_NET_ACTIVE_WINDOW")
            .first()
            .copied()
            .filter(|w| *w != 0);
        match active {
            Some(w) if self.title_shown == Some(w) => {}
            other => {
                self.title_shown = other;
                self.title_since = std::time::Instant::now();
            }
        }
        let w = active?;
        let delay = std::time::Duration::from_secs(u64::from(self.cfg.bar.title_delay_seconds));
        let shown = self.title_since.elapsed() >= delay;
        // The bar no longer renders every second: wake when the title is due.
        self.title_due = (!shown).then(|| self.title_since + delay);
        shown.then_some(w)
    }

    fn compose(&mut self) -> Result<()> {
        let bg = Theme::pixel(&self.theme.background)?;
        let fg = Theme::pixel(&self.theme.foreground)?;
        let muted = Theme::pixel(&self.theme.muted)?;
        let border = Theme::pixel(&self.theme.border)?;
        let accent = Theme::pixel(&self.theme.focus)?;
        let alert = alert_pixel(bg);
        let sni_items = self
            .sni
            .as_ref()
            .map(sni::Host::snapshot)
            .unwrap_or_default();
        let sni_slot = (sni::ICON_SIZE + sni::GAP) as i16;
        let sni_width = i16::try_from(sni_items.len())
            .unwrap_or(i16::MAX)
            .saturating_mul(sni_slot);
        self.renderer.clear(&self.c, self.gc, bg)?;
        self.placed.clear();
        self.sni_hits.clear();

        // Workspaces are cells, drawn first on the left.
        let show_workspaces = self.workspaces_shown();
        let ws_cells = if show_workspaces {
            self.ws_cells()
        } else {
            Vec::new()
        };
        self.draw_workspaces(&ws_cells, bg, fg, muted, border, accent)?;

        // A scratchpad that asks for attention, when the bar has no
        // scratchpad module to show it: a line under the workspace cells.
        let block = ws_cells.last().map_or(0, |c| c.x + c.w);
        if show_workspaces
            && self.workspaces.scratch_urgent
            && !self.cfg.bar.modules.iter().any(|m| m == "scratchpad")
        {
            self.renderer.fill(
                &self.c,
                self.gc,
                Rectangle {
                    x: 0,
                    y: self.height as i16 - 2,
                    width: block.max(0) as u16,
                    height: 2,
                },
                self.workspaces.urgent_colour,
            )?;
        }

        // Right-aligned status modules, in config order. The tray is the first
        // item on the right, so it reads before the status text. SNI and XEmbed
        // share one strip: SNI on the left, XEmbed on the right. It takes part
        // in the same fit: a narrow bar hides low-priority modules and keeps an
        // overflow indicator reachable. Workspace cells never move.
        const TRAY_ITEM: usize = usize::MAX;
        let tray_width = self.tray.as_ref().map(|t| t.width()).unwrap_or(0) as i16;
        let strip_width = if self.mode_hides("tray") {
            0
        } else {
            sni_width.saturating_add(tray_width)
        };
        let right_edge = i16::try_from(self.width).unwrap_or(i16::MAX) - 10;
        let workspace_width = block;
        let mut texts: Vec<(usize, String)> = Vec::new();
        let mut tints: Vec<module::Tint> = Vec::new();
        let mut marks: Vec<Option<crate::av::MediaIcons>> = Vec::new();
        let mut progress: Vec<Option<f32>> = Vec::new();
        for (index, m) in self.modules.iter().enumerate() {
            if m.side() != Side::Right {
                continue;
            }
            let text = match self.rendered.get(index) {
                Some(t) => t.clone(),
                None => continue,
            };
            if !text.is_empty() {
                texts.push((index, text));
                tints.push(m.tint());
                marks.push(m.mark());
                progress.push(m.progress());
            }
        }
        let gap = self.renderer.advance * MODULE_PAD;
        // No single module may take more than a share of the bar: a text
        // that long is cut with an ellipsis instead of pushing many others
        // behind the overflow indicator.
        let cap = layout::item_cap(right_edge - workspace_width, self.renderer.advance * 12);
        for (_, text) in texts.iter_mut() {
            if self.renderer.width(text) > cap {
                *text = layout::clip(text, cap, |s| self.renderer.width(s));
            }
        }
        let mut items: Vec<layout::Item> = texts
            .iter()
            .map(|(index, text)| layout::Item {
                index: *index,
                width: self.renderer.width(text),
                priority: module_priority(self.modules[*index].name()),
            })
            .collect();
        if strip_width > 0 {
            items.insert(
                0,
                layout::Item {
                    index: TRAY_ITEM,
                    width: strip_width,
                    priority: 95,
                },
            );
        }
        let overflow_width = self.renderer.width("+99");
        let fit = layout::fit(workspace_width, right_edge, gap, overflow_width, &items);
        let mut placements: Vec<Option<(i16, i16)>> = vec![None; texts.len()];
        let mut tray_x = None;
        for placement in &fit.visible {
            if placement.index == TRAY_ITEM {
                tray_x = Some(placement.x);
                continue;
            }
            let slot = texts
                .iter()
                .position(|(index, _)| *index == placement.index);
            if let Some(slot) = slot {
                placements[slot] = Some((placement.x, placement.width));
            }
        }

        let separator = self.cfg.bar.separator.clone();
        let mut placed: Vec<Placed> = Vec::new();
        for (slot, (index, text)) in texts.iter().enumerate().rev() {
            let Some((x, w)) = placements[slot] else {
                continue;
            };
            let colour = match tints.get(slot).copied().unwrap_or(module::Tint::Normal) {
                module::Tint::Normal => fg,
                module::Tint::Accent => accent,
                module::Tint::Alert => alert,
            };
            if text.chars().count() == 1 {
                self.renderer.single_glyph(
                    &self.c,
                    self.gc,
                    x,
                    text.chars().next().unwrap(),
                    colour,
                    bg,
                )?;
            } else {
                self.renderer
                    .text(&self.c, self.gc, x, text, colour, bg, right_edge)?;
            }
            // The media module's mark is drawn, not typed: three bars of the
            // theme's foreground, sitting where its placeholder is.
            if let Some(bars) = marks.get(slot).and_then(|m| m.clone()) {
                self.draw_mark(x, bars, fg, bg)?;
            }
            // A hairline under the module: a faint track and a brighter part
            // up to the position.
            if let Some(share) = progress.get(slot).copied().flatten() {
                let y = (self.height as i16) - 3;
                self.renderer.fill(
                    &self.c,
                    self.gc,
                    Rectangle {
                        x,
                        y,
                        width: w.max(1) as u16,
                        height: 1,
                    },
                    border,
                )?;
                let filled = (f32::from(w.max(1) as u16) * share).round() as u16;
                if filled > 0 {
                    self.renderer.fill(
                        &self.c,
                        self.gc,
                        Rectangle {
                            x,
                            y,
                            width: filled,
                            height: 1,
                        },
                        muted,
                    )?;
                }
            }
            placed.push(Placed {
                index: *index,
                x,
                hit_x: x - gap,
                hit_width: w + gap * 2,
            });
            if !separator.is_empty() && w > 0 && !text.starts_with(' ') {
                // A hairline at the midpoint of the gap, so both sides have
                // the same breathing room.
                self.renderer.fill(
                    &self.c,
                    self.gc,
                    Rectangle {
                        x: x - gap,
                        y: (self.height as i16) / 5,
                        width: 1,
                        height: (self.height / 2).max(4),
                    },
                    border,
                )?;
            }
        }
        placed.sort_by_key(|p| p.x);
        self.placed = placed;

        self.hidden = fit
            .hidden
            .iter()
            .filter_map(|slot| {
                let index = items.get(*slot)?.index;
                if index == TRAY_ITEM {
                    return None;
                }
                let (_, text) = texts.iter().find(|(candidate, _)| *candidate == index)?;
                let name = self.modules[index].name();
                let text = text.trim();
                if text.is_empty() {
                    Some(format!("{name}: (no data)"))
                } else {
                    Some(format!("{name}: {text}"))
                }
            })
            .collect();
        self.overflow = fit.overflow.map(|(x, width)| {
            let label = format!("+{}", self.hidden.len());
            self.renderer
                .text(&self.c, self.gc, x, &label, fg, bg, x + width)
                .ok();
            Placed {
                index: usize::MAX,
                x,
                hit_x: x - gap,
                hit_width: width + gap,
            }
        });
        if self.overflow.is_none() {
            self.hidden.clear();
        }

        // The window title, clipped to the space that is left.
        //
        // It is drawn here and nowhere else: a second call would compute the
        // title-delay timer a second time and could turn it off again.
        let title =
            if self.cfg.bar.show_title && self.title_shown.is_some() && !self.mode_hides("title") {
                self.title_text()
            } else {
                String::new()
            };
        // The tab row of a monocle or deck workspace takes the title's place.
        let tab_list = if self.mode_hides("tabs") {
            Vec::new()
        } else {
            self.current_tabs()
        };
        self.tab_slots.clear();
        if !title.is_empty() || !tab_list.is_empty() {
            let first_x = tray_x
                .into_iter()
                .chain(self.placed.iter().map(|p| p.x))
                .min()
                .or_else(|| self.overflow.map(|p| p.x))
                .unwrap_or(right_edge);
            let end = first_x - gap * 2;
            let start = workspace_width + gap * 2;
            if end > start {
                if !separator.is_empty() {
                    // Keep the same hairline language as the right modules,
                    // with one gap on each side of it.
                    self.renderer.fill(
                        &self.c,
                        self.gc,
                        Rectangle {
                            x: workspace_width + gap,
                            y: (self.height as i16) / 5,
                            width: 1,
                            height: (self.height / 2).max(4),
                        },
                        border,
                    )?;
                }
                if tab_list.is_empty() {
                    self.renderer
                        .text(&self.c, self.gc, start, &title, muted, bg, end)?;
                } else {
                    self.draw_tabs(&tab_list, start, end, fg, muted, bg, border, accent)?;
                }
            }
        }

        if trace_hits_on() {
            let mut line = String::from("nirubar: hits");
            for p in &self.placed {
                line.push_str(&format!(
                    " {}@{}+{}",
                    self.modules[p.index].name(),
                    p.hit_x,
                    p.hit_width
                ));
            }
            for t in &self.tab_slots {
                line.push_str(&format!(" tab{}@{}+{}", t.index, t.x, t.width));
            }
            // Workspace cells by number (1-based); `wsmark` for the mark
            // `show = "none"` leaves for a workspace asking for attention.
            for c in &ws_cells {
                let name = if c.marker { "wsmark" } else { "ws" };
                line.push_str(&format!(" {name}{}@{}+{}", c.ws + 1, c.x, c.w));
            }
            eprintln!("{line}");
        }

        if let Some(x) = tray_x {
            let icon_y =
                (i16::try_from(self.height).unwrap_or(0) - sni::ICON_SIZE as i16).max(0) / 2;
            let mut icon_x = x;
            for item in &sni_items {
                if let Some(icon) = &item.icon {
                    self.renderer.argb(
                        &self.c,
                        self.gc,
                        icon_x,
                        icon_y,
                        sni::ICON_SIZE,
                        icon.width,
                        icon.height,
                        &icon.pixels,
                        bg,
                    )?;
                } else {
                    // A one-character badge keeps an iconless application
                    // visible without ever guessing at a missing pixmap.
                    self.renderer.fill(
                        &self.c,
                        self.gc,
                        Rectangle {
                            x: icon_x,
                            y: icon_y,
                            width: sni::ICON_SIZE,
                            height: sni::ICON_SIZE,
                        },
                        border,
                    )?;
                    let mut bytes = [0u8; 4];
                    let label = item.initial().encode_utf8(&mut bytes);
                    let width = self.renderer.width(label);
                    let text_x = icon_x + (sni::ICON_SIZE as i16 - width).max(0) / 2;
                    self.renderer.text(
                        &self.c,
                        self.gc,
                        text_x,
                        label,
                        fg,
                        border,
                        icon_x + sni::ICON_SIZE as i16,
                    )?;
                }
                self.sni_hits.push(SniHit {
                    address: item.address.clone(),
                    x: icon_x,
                    width: sni_slot,
                });
                icon_x = icon_x.saturating_add(sni_slot);
            }
        }
        if let Some(t) = &self.tray {
            match tray_x {
                Some(x) => t.layout(&self.c, 0, x + strip_width, self.height)?,
                None => t.hide(&self.c)?,
            }
        }

        self.c.flush()?;
        Ok(())
    }

    /// Whether the tab row is configured (`tabs` in `[bar] modules`).
    fn tabs_enabled(&self) -> bool {
        self.cfg.bar.modules.iter().any(|m| m == "tabs")
            && !self
                .cfg
                .bar
                .hidden_while_presenting("tabs", self.presenting)
    }

    /// The tabs of the workspace this window's screen shows, from NIRUWM's
    /// event stream. Empty unless it is monocle or deck.
    fn current_tabs(&self) -> Vec<wmstate::Tab> {
        if !self.tabs_enabled() {
            return Vec::new();
        }
        let name = self.monitor.as_ref().and_then(|m| m.name.clone());
        wmstate::shared()
            .lock()
            .map(|s| s.tabs_for(name.as_deref()).to_vec())
            .unwrap_or_default()
    }

    /// Draw the tab row in `start .. end`: the focused tab on the cell
    /// colour of the active workspace with an accent line, the others in
    /// the muted text colour, hairlines between them.
    #[allow(clippy::too_many_arguments)]
    fn draw_tabs(
        &mut self,
        list: &[wmstate::Tab],
        start: i16,
        end: i16,
        fg: u32,
        muted: u32,
        bg: u32,
        border: u32,
        accent: u32,
    ) -> Result<()> {
        let adv = self.renderer.advance.max(1);
        let focused = list.iter().position(|t| t.focused).unwrap_or(0);
        let slots = tabs::place(start, end, list.len(), focused, adv * 6, adv * 28);
        let pad = adv;
        for (n, slot) in slots.iter().enumerate() {
            let tab = &list[slot.index];
            let (colour, cell_bg) = if tab.focused {
                (fg, border)
            } else {
                (muted, bg)
            };
            if tab.focused {
                self.renderer.fill(
                    &self.c,
                    self.gc,
                    Rectangle {
                        x: slot.x,
                        y: 0,
                        width: slot.width.max(1) as u16,
                        height: self.height,
                    },
                    border,
                )?;
                self.renderer.fill(
                    &self.c,
                    self.gc,
                    Rectangle {
                        x: slot.x,
                        y: self.height as i16 - 2,
                        width: slot.width.max(1) as u16,
                        height: 2,
                    },
                    accent,
                )?;
            } else if n > 0 && !list[slots[n - 1].index].focused {
                self.renderer.fill(
                    &self.c,
                    self.gc,
                    Rectangle {
                        x: slot.x,
                        y: (self.height as i16) / 5,
                        width: 1,
                        height: (self.height / 2).max(4),
                    },
                    border,
                )?;
            }
            let room = slot.width - pad * 2;
            if room <= 0 {
                continue;
            }
            let text = layout::clip(&tabs::label(&tab.title, &tab.class), room, |s| {
                self.renderer.width(s)
            });
            self.renderer.text(
                &self.c,
                self.gc,
                slot.x + pad,
                &text,
                colour,
                cell_bg,
                slot.x + slot.width - pad,
            )?;
        }
        self.tab_slots = slots;
        Ok(())
    }

    /// A button on the tab row: left focuses, middle closes, the wheel
    /// moves between tabs. Returns false when `x` is not on a tab.
    fn tab_button(&mut self, x: i16, button: u8) -> Result<bool> {
        let Some(index) = tabs::hit(&self.tab_slots, x) else {
            return Ok(false);
        };
        self.close_popup()?;
        if matches!(button, 4 | 5) {
            let delta = if button == 4 { -1 } else { 1 };
            for failure in self.helpers.reap() {
                helpers::notify_failure(&failure);
            }
            if self.helpers.running("tab") {
                // Added up and sent as one request when this one is done.
                let sum = self.pending_tab.map_or(0, |(_, d)| d) + delta;
                self.pending_tab = Some((self.cur, sum));
            } else {
                self.tab_step(delta);
            }
            return Ok(true);
        }
        let list = self.current_tabs();
        let Some(tab) = list.get(index) else {
            return Ok(true);
        };
        let verb = if button == 2 { "close" } else { "focus" };
        let id = tab.id.clone();
        if verb == "focus" {
            self.tab_requested = Some((id.clone(), std::time::Instant::now()));
        }
        self.tab_command(verb, id);
        Ok(true)
    }

    /// `delta` wheel steps on this window's tab row, as one focus request.
    fn tab_step(&mut self, delta: i32) {
        let list = self.current_tabs();
        let ids: Vec<&str> = list.iter().map(|t| t.id.as_str()).collect();
        let focused = list.iter().position(|t| t.focused).unwrap_or(0);
        let last = self
            .tab_requested
            .as_ref()
            .filter(|(_, at)| at.elapsed() < std::time::Duration::from_secs(2))
            .map(|(id, _)| id.as_str());
        let Some(target) = tabs::wheel_target(&ids, focused, last, delta) else {
            return;
        };
        let id = list[target].id.clone();
        self.tab_requested = Some((id.clone(), std::time::Instant::now()));
        self.tab_command("focus", id);
    }

    fn tab_command(&mut self, verb: &str, id: String) {
        if let Some(niructl) = wmstate::niructl() {
            let program = niructl.to_string_lossy().to_string();
            let args = vec!["window".to_string(), verb.to_string(), id];
            if let Err(error) = self.helpers.spawn("tab", &program, &args) {
                helpers::notify_failure(&error);
            }
        }
    }

    /// Paint every window that changed. The shared modules render once for
    /// all of them; each window then composes its own frame.
    fn draw(&mut self) -> Result<()> {
        for failure in self.helpers.reap() {
            helpers::notify_failure(&failure);
        }
        if let Some(share) = &mut self.share {
            share.publish(&self.c);
        }
        let back = self.cur;
        let mut result = Ok(());
        for index in 0..self.outputs() {
            self.select(index);
            // The first window with a pending root change reads the root's
            // shared state (presenting, studio) before the modules render.
            if self.snapshot_dirty {
                self.snapshot_dirty = false;
                self.snapshot();
            }
        }
        self.select(back);
        self.render_shared();
        for index in 0..self.outputs() {
            self.select(index);
            if let Err(e) = self.draw_current() {
                result = Err(e);
            }
        }
        self.select(back);
        result
    }

    /// Render the modules every window shares, once per pass.
    ///
    /// A pass asked for by a moving title (no event, less than a second
    /// since everything was rendered) renders only the moving modules and
    /// reuses the rest: 30 frames a second must not read every module's
    /// files 30 times a second.
    fn render_shared(&mut self) {
        let presenting = self.presenting;
        let full = self.last_frame.is_empty()
            || self
                .parked
                .iter()
                .flatten()
                .any(|s| s.last_frame.is_empty())
            || self.shared_rendered.len() != self.modules.len()
            || std::time::Instant::now() >= self.next_full;
        let previous = std::mem::take(&mut self.shared_rendered);
        let bar = &self.cfg.bar;
        self.shared_rendered = self
            .modules
            .iter_mut()
            .enumerate()
            .map(|(i, m)| {
                // A hidden module is not asked to render at all, so its
                // probes stay idle while presenting. A per-screen module is
                // rendered by each window itself.
                if module::per_screen(m.name()) || bar.hidden_while_presenting(m.name(), presenting)
                {
                    String::new()
                } else if full || m.scrolling() {
                    m.render()
                } else {
                    previous.get(i).cloned().unwrap_or_default()
                }
            })
            .collect();
        if full {
            let now = std::time::Instant::now();
            self.full_render_at = now;
            self.next_full = self.next_full_render(now);
        }
        self.shared_full = full;
    }

    /// When the next full render is due without an event: the earliest
    /// refresh any module asks for. A module whose watches could not be set
    /// up is rendered every second, and a deadline that has passed without
    /// being met is retried a second later (never a busy loop).
    fn next_full_render(&self, now: std::time::Instant) -> std::time::Instant {
        let second = now + std::time::Duration::from_secs(1);
        let mut next = now + std::time::Duration::from_secs(24 * 3600);
        for (i, m) in self.modules.iter().enumerate() {
            let refresh = if self.polled.get(i).copied().unwrap_or(true) {
                module::Refresh::EverySecond
            } else {
                m.refresh()
            };
            if let Some(due) = refresh.due(now, now) {
                next = next.min(if due <= now { second } else { due });
            }
        }
        next
    }

    /// Paint the current window when its frame changed.
    fn draw_current(&mut self) -> Result<()> {
        if self.snapshot_dirty {
            self.snapshot_dirty = false;
            self.snapshot();
        }
        let frame = self.frame_key();
        if frame == self.last_frame {
            return Ok(());
        }
        self.compose()?;
        self.renderer
            .present(&self.c, self.gc, self.win, self.width)?;
        self.c.flush()?;
        self.last_frame = frame;
        Ok(())
    }

    /// Everything the frame depends on. A changed key means a redraw.
    fn frame_key(&mut self) -> String {
        let tag = self.workspaces.active;
        let occupied: Vec<bool> = self.workspaces.occupied.to_vec();
        let urgent = (
            self.workspaces.urgent.to_vec(),
            self.workspaces.scratch_urgent,
            self.workspaces.urgent_colour,
        );
        let presenting = self.presenting;
        let bar = &self.cfg.bar;
        // The shared modules come from this pass's `render_shared`; this
        // window renders only its own per-screen modules, with the same rule.
        let full = self.shared_full
            || self.last_frame.is_empty()
            || self.rendered.len() != self.modules.len();
        let previous = std::mem::take(&mut self.rendered);
        let shared = &self.shared_rendered;
        let modules: Vec<String> = self
            .modules
            .iter_mut()
            .enumerate()
            .map(|(i, m)| {
                if !module::per_screen(m.name()) {
                    shared.get(i).cloned().unwrap_or_default()
                } else if bar.hidden_while_presenting(m.name(), presenting) {
                    String::new()
                } else if full || m.scrolling() {
                    m.render()
                } else {
                    previous.get(i).cloned().unwrap_or_default()
                }
            })
            .collect();
        let modules = self.visible(modules);
        self.rendered = modules.clone();
        let progress: Vec<Option<u16>> = self
            .modules
            .iter()
            .map(|m| {
                m.progress()
                    .map(|p| (p.clamp(0.0, 1.0) * 1000.0).round() as u16)
            })
            .collect();
        let title = if full {
            let t = self.title();
            self.title_cache = t.clone();
            t
        } else {
            self.title_cache.clone()
        };
        let tabs: Vec<(String, bool)> = self
            .current_tabs()
            .into_iter()
            .map(|t| (tabs::label(&t.title, &t.class), t.focused))
            .collect();
        let tray_width = self.tray.as_ref().map(|t| t.width()).unwrap_or(0);
        let sni_key = self
            .sni
            .as_ref()
            .map(sni::Host::frame_key)
            .unwrap_or_default();
        // The module text is part of the key, and the media module's text
        // changes on every scroll step, so a title in motion asks for a redraw
        // by itself. Width and tray size take part because they decide which
        // modules fit and whether the overflow indicator exists. SNI identity,
        // status, title and icon bytes take part so a tray change is painted
        // on the next idle tick.
        // The workspace view, and each frame of a running transition.
        let now = std::time::Instant::now();
        let ws = format!(
            "{}:{}:{:?}",
            self.ws_show.name(),
            self.ws_style.name(),
            self.workspaces
                .anim
                .running(now)
                .then(|| self.workspaces.anim.levels(now))
        );
        format!(
            "{width}:{tray_width}:{sni_key}:{tag}:{occupied:?}:{urgent:?}:{ws}:{modules:?}:{progress:?}:{title}:{tabs:?}:{mode:?}",
            width = self.width,
            mode = self.bar_mode
        )
    }

    /// Draw the music mark as shapes, in the cell of its placeholder.
    ///
    /// Three bars of equal width and different heights, the middle one shorter,
    /// so the mark reads as sound at any font size and never changes width when
    /// the player starts or stops. The placeholder text underneath is painted
    /// over with the background colour first: its em space is wider than the
    /// drawn mark, and a leftover sliver of a glyph looks like a second mark.
    fn draw_mark(&self, x: i16, bars: crate::av::MediaIcons, fg: u32, bg: u32) -> Result<()> {
        let adv = self.renderer.advance.max(1);
        let line = self.renderer.line_height.max(1);
        let width = (adv / 3).max(2);
        let heights = [line * 6 / 10, line * 4 / 10, line * 6 / 10];
        let bottom = (line / 2) + line * 2 / 5;
        let total = width * 3;
        let left = x + (adv - total).max(0) / 2;
        // Clear the placeholder cell.
        self.renderer.fill(
            &self.c,
            self.gc,
            Rectangle {
                x,
                y: 0,
                width: adv as u16,
                height: self.height,
            },
            bg,
        )?;
        for (i, h) in heights.iter().enumerate() {
            let bh = (*h).max(2) as u16;
            self.renderer.fill(
                &self.c,
                self.gc,
                Rectangle {
                    x: left + i as i16 * width,
                    y: bottom - i16::try_from(bh).unwrap_or(2),
                    width: width as u16,
                    height: bh,
                },
                fg,
            )?;
        }
        let _ = bars;
        Ok(())
    }

    /// Run an explicit non-left control on the module under the pointer.
    fn control(&mut self, x: i16, input: module::Input) -> Result<()> {
        let Some(index) = self.placed.iter().find(|p| p.contains(x)).map(|p| p.index) else {
            return Ok(());
        };
        // A module that steps (volume): wheel clicks that arrive while its
        // last command still runs are added up and sent as one, not lost.
        let delta = match input {
            module::Input::ScrollUp => 1,
            module::Input::ScrollDown => -1,
            _ => 0,
        };
        if delta != 0
            && self
                .modules
                .get_mut(index)
                .and_then(|m| m.step(0))
                .is_some()
        {
            for failure in self.helpers.reap() {
                helpers::notify_failure(&failure);
            }
            if self.helpers.running(&format!("step-{index}")) {
                *self.pending_steps.entry(index).or_insert(0) += delta;
            } else {
                self.start_step(index, delta);
            }
            self.last_frame.clear();
            return self.draw();
        }
        let Some(control) = self.modules.get_mut(index).and_then(|m| m.control(input)) else {
            return Ok(());
        };
        if let Some((program, args)) = control.command {
            let result = if control.long_lived {
                self.helpers.spawn_ui(&control.key, &program, &args)
            } else {
                self.helpers.spawn(&control.key, &program, &args)
            };
            if let Err(error) = result {
                helpers::notify_failure(&error);
            }
        }
        // Player selection has no command but changes what the next read uses.
        self.last_frame.clear();
        self.draw()?;
        Ok(())
    }

    /// Whether the module under `x` opens its panel on a right click.
    fn panel_on_right_at(&self, x: i16) -> bool {
        self.placed
            .iter()
            .find(|p| p.contains(x))
            .and_then(|p| self.modules.get(p.index))
            .is_some_and(|module| module.panel_on_right() || module.right_opens_panel())
    }

    /// Open the existing control view for a module that has one.
    fn controls(&mut self, index: usize) -> Result<()> {
        let Some(control) = self.modules.get(index).and_then(|module| module.controls()) else {
            return Ok(());
        };
        if let Some((program, args)) = control.command {
            let result = if control.long_lived {
                self.helpers.spawn_ui(&control.key, &program, &args)
            } else {
                self.helpers.spawn(&control.key, &program, &args)
            };
            match result {
                Ok(()) => {
                    if let Some(module) = self.modules.get_mut(index) {
                        module.controlled();
                    }
                }
                Err(error) => helpers::notify_failure(&error),
            }
        }
        self.last_frame.clear();
        self.draw()?;
        Ok(())
    }

    /// Find the SNI item under a bar x coordinate. The address, not the
    /// snapshot index, identifies it: an asynchronous add or remove between a
    /// paint and a click must not activate the wrong application.
    fn sni_target(&self, x: i16) -> Option<(usize, sni::Item)> {
        let hit = self
            .sni_hits
            .iter()
            .find(|hit| x >= hit.x && x < hit.x + hit.width)?;
        let snapshot = self.sni.as_ref()?.snapshot();
        snapshot
            .into_iter()
            .enumerate()
            .find(|(_, item)| item.address == hit.address)
    }

    fn mark_tray_activation(&self) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs() as u32)
            .unwrap_or(0);
        let _ = self.c.change_property32(
            PropMode::REPLACE,
            self.root,
            self.atom("_NIRU_TRAY_ACTIVATE"),
            AtomEnum::CARDINAL,
            &[now],
        );
        let _ = self.c.flush();
    }

    fn sni_left(
        &mut self,
        index: usize,
        item: sni::Item,
        hit_x: i16,
        root_x: i16,
        root_y: i16,
    ) -> Result<()> {
        if self
            .popup
            .as_ref()
            .is_some_and(|popup| popup.module == SNI_MENU)
            && self
                .sni_menu
                .as_ref()
                .is_some_and(|menu| menu.item_address == item.address)
        {
            return self.close_popup();
        }
        self.close_popup()?;
        self.mark_tray_activation();
        if sni::left_click_opens_menu(&item) {
            return self.open_sni_menu(&item, hit_x);
        }
        if let Some(host) = &self.sni {
            host.activate(index, false, root_x, root_y);
        }
        Ok(())
    }

    fn sni_right(
        &mut self,
        index: usize,
        item: sni::Item,
        hit_x: i16,
        root_x: i16,
        root_y: i16,
    ) -> Result<()> {
        self.close_popup()?;
        self.mark_tray_activation();
        if item.menu.is_some() {
            return self.open_sni_menu(&item, hit_x);
        }
        if let Some(host) = &self.sni {
            host.activate(index, true, root_x, root_y);
        }
        Ok(())
    }

    fn open_sni_menu(&mut self, item: &sni::Item, hit_x: i16) -> Result<()> {
        let Some(menu) = item.menu.as_ref() else {
            return Ok(());
        };
        let Some(menu_path) = item.menu_path.clone() else {
            return Ok(());
        };
        let rows = sni::menu_rows(menu);
        let actions: Vec<popup::ActionRow> = rows
            .iter()
            .map(|row| popup::ActionRow {
                label: row.label.clone(),
                enabled: row.enabled,
                separator: row.separator,
                header: false,
            })
            .collect();
        let title = if !item.title.is_empty() {
            item.title.clone()
        } else if !item.id.is_empty() {
            item.id.clone()
        } else {
            "Tray menu".to_string()
        };
        let popup = popup::Popup::open(
            &self.c,
            self.root,
            &self.theme,
            self.height,
            self.cfg.font_size,
            self.cfg.font_path.as_deref(),
            SNI_MENU,
            self.bar_x,
            self.bar_y,
            self.width,
            self.edge.bottom(),
            self.win,
            hit_x,
            &title,
            &[],
            &actions,
            false,
            self.cfg.popup_timeout("tray"),
            &DECOR_NONE,
            Vec::new(),
        )?;
        self.sni_menu = Some(SniMenu {
            item_address: item.address.clone(),
            menu_path,
            rows,
        });
        self.popup = Some(popup);
        Ok(())
    }

    /// A window's title, for the scratchpad panel.
    fn window_title(&self, w: Window) -> String {
        let read = |atom: Atom, ty: Atom| -> Option<String> {
            let reply = self
                .c
                .get_property(false, w, atom, ty, 0, 256)
                .ok()?
                .reply()
                .ok()?;
            let text = String::from_utf8_lossy(&reply.value).to_string();
            (!text.trim().is_empty()).then_some(text)
        };
        read(self.atom("_NET_WM_NAME"), self.atom("UTF8_STRING"))
            .or_else(|| read(AtomEnum::WM_NAME.into(), AtomEnum::STRING.into()))
            .unwrap_or_default()
    }

    /// The scratchpad panel: one row per scratchpad, a click shows or hides it.
    fn open_scratch_menu(&mut self, index: usize, left: i16) -> Result<()> {
        let slots = scratchpad::current();
        if slots.is_empty() {
            return Ok(());
        }
        let mut actions: Vec<popup::ActionRow> = slots
            .iter()
            .map(|slot| popup::ActionRow {
                label: scratchpad::row(slot, &self.window_title(slot.window)),
                enabled: true,
                separator: false,
                header: false,
            })
            .collect();
        actions.push(popup::ActionRow {
            label: "Super+Alt+Shift+1-9: send a window".into(),
            enabled: false,
            header: false,
            separator: false,
        });
        self.popup = Some(popup::Popup::open(
            &self.c,
            self.root,
            &self.theme,
            self.height,
            self.cfg.font_size,
            self.cfg.font_path.as_deref(),
            index,
            self.bar_x,
            self.bar_y,
            self.width,
            self.edge.bottom(),
            self.win,
            left,
            "Scratchpads",
            &[],
            &actions,
            false,
            self.cfg.popup_timeout("scratchpad"),
            &DECOR_NONE,
            Vec::new(),
        )?);
        self.scratch_menu = Some(slots.iter().map(|s| s.slot).collect());
        Ok(())
    }

    /// Show or hide the scratchpad on a panel row, through NIRUWM.
    fn scratch_action(&mut self, index: usize) -> Result<()> {
        let slot = self
            .scratch_menu
            .take()
            .and_then(|slots| slots.get(index).copied());
        self.close_popup()?;
        if let Some(slot) = slot {
            self.c.send_event(
                false,
                self.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                ClientMessageEvent::new(
                    32,
                    self.root,
                    self.atom(nirux_ipc::prop::WM_COMMAND.name),
                    [15, u32::from(slot), 0, 0, 0],
                ),
            )?;
            self.c.flush()?;
        }
        Ok(())
    }

    /// Open a calendar page in the configured browser (`browser` in the
    /// shared config, the same command as Super+B), else `xdg-open`. A
    /// throwaway `sh` backgrounds it, so a browser that keeps running is not
    /// held by the helper pool and no zombie is left behind.
    fn open_url(&mut self, url: &str) {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return;
        }
        let mut args = vec![
            "-c".to_string(),
            "\"$@\" </dev/null >/dev/null 2>&1 &".to_string(),
            "nirubar-open".to_string(),
        ];
        if self.cfg.browser.is_empty() {
            args.push("xdg-open".into());
        } else {
            args.extend(self.cfg.browser.iter().cloned());
        }
        args.push(url.to_string());
        if let Err(error) = self.helpers.spawn("calendar-open", "sh", &args) {
            helpers::notify_failure(&error);
        }
    }

    fn sni_action(&mut self, index: usize) -> Result<()> {
        let action = self.sni_menu.take().and_then(|menu| {
            menu.rows
                .get(index)
                .map(|row| (menu.item_address, menu.menu_path, row.id))
        });
        self.close_popup()?;
        if let Some((address, menu_path, id)) = action {
            self.mark_tray_activation();
            if let Some(host) = &self.sni {
                host.menu_action(&address, &menu_path, id);
            }
        }
        Ok(())
    }

    /// Open the detail panel for whatever was clicked.
    /// Handle a click on the bar.
    ///
    /// With a panel open, the same module toggles it and any other spot
    /// closes it; a click on a different module then opens that one.
    fn click(&mut self, x: i16) -> Result<()> {
        if let Some(cell) = self.ws_cell_at(x) {
            self.close_popup()?;
            return self.select_workspace(cell.ws as u32);
        }
        if let Some(overflow) = self.overflow {
            if overflow.contains(x) {
                if let Some(open) = &self.popup {
                    if open.module == usize::MAX {
                        return self.close_popup();
                    }
                }
                self.close_popup()?;
                let lines = self.hidden.clone();
                self.popup = Some(popup::Popup::open(
                    &self.c,
                    self.root,
                    &self.theme,
                    self.height,
                    self.cfg.font_size,
                    self.cfg.font_path.as_deref(),
                    usize::MAX,
                    self.bar_x,
                    self.bar_y,
                    self.width,
                    self.edge.bottom(),
                    self.win,
                    overflow.x,
                    "Hidden modules",
                    &lines,
                    &[],
                    false,
                    self.cfg.popup_timeout("overflow"),
                    &DECOR_NONE,
                    Vec::new(),
                )?);
                return Ok(());
            }
        }
        if let Some(index) = self.placed.iter().find(|p| p.contains(x)).map(|p| p.index) {
            if self.modules.get(index).is_some_and(|module| {
                matches!(
                    module.name(),
                    "wifi" | "agent" | "share" | "nirusec" | "dnd" | "quicksettings"
                ) || module.panel_on_right()
            }) {
                self.close_popup()?;
                return self.controls(index);
            }
        }
        self.open_panel(x)
    }

    /// Open the panel of the module under `x` (a left click, or a right click
    /// on a module whose left click is an action).
    fn open_panel(&mut self, x: i16) -> Result<()> {
        if !self.cfg.bar.popups {
            return Ok(());
        }
        let hit = self
            .placed
            .iter()
            .find(|p| p.contains(x))
            .map(|p| (p.index, p.x));
        let Some((index, left)) = hit else {
            self.close_popup()?;
            return Ok(());
        };
        // Clicking the module that opened the open panel closes it.
        if let Some(open) = &self.popup {
            if open.module == index {
                return self.close_popup();
            }
        }
        self.close_popup()?;
        if self
            .modules
            .get(index)
            .is_some_and(|m| m.name() == "scratchpad")
        {
            return self.open_scratch_menu(index, left);
        }
        let controls = self
            .modules
            .get(index)
            .and_then(|module| module.controls())
            .is_some();
        let palette = calendar::Palette {
            accent: Theme::pixel(&self.theme.focus).unwrap_or(0x88_88_88),
            urgent: self.theme.urgent_pixel(&self.cfg.theme),
            foreground: Theme::pixel(&self.theme.foreground).unwrap_or(0xcc_cc_cc),
        };
        let module_name = self.modules.get(index).map_or("", |m| m.name());
        // Strict focus: the clock is all there is, and its panel is the way
        // out (Clock's own calendar and rows come back with the full bar).
        let strict_clock = module_name == "clock" && self.bar_mode == wmstate::BarMode::Strict;
        let content = if strict_clock {
            let now = chrono::Local::now();
            let date = format!(
                "{}  {}",
                now.format(&self.cfg.bar.date_format),
                now.format(&self.cfg.bar.time_format)
            );
            Some((
                "Strict focus".to_string(),
                menu::strict_clock_lines(date),
                popup::Decor::default(),
            ))
        } else {
            self.modules
                .get_mut(index)
                .and_then(|m| m.popup_decorated(&palette))
        };
        // What the panel can do: the module's own rows, then its settings
        // view (which otherwise is the footer's Return).
        let mut actions = if strict_clock {
            menu::strict_clock_actions()
        } else {
            self.modules
                .get_mut(index)
                .map(|m| m.actions())
                .unwrap_or_default()
        };
        if !actions.is_empty() && !menu::has_more(&actions) {
            if let Some(control) = self.modules.get(index).and_then(|m| m.controls()) {
                actions.push(module::Action::from_control(
                    "Open settings…",
                    Some(control),
                ));
            }
        }
        let rows: Vec<popup::ActionRow> = actions
            .iter()
            .map(|a| popup::ActionRow {
                label: a.label.clone(),
                enabled: a.control.is_some(),
                separator: a.style == popup::RowStyle::Separator,
                header: a.style == popup::RowStyle::Header,
            })
            .collect();
        let controls = controls && actions.is_empty() && !strict_clock;
        self.panel_actions = actions;
        let widgets = if strict_clock || content.is_none() {
            Vec::new()
        } else {
            widgets::for_module(module_name, &self.widget_ctx())
        };
        if let Some((title, lines, decor)) = content {
            self.popup = Some(popup::Popup::open(
                &self.c,
                self.root,
                &self.theme,
                self.height,
                self.cfg.font_size,
                self.cfg.font_path.as_deref(),
                index,
                self.bar_x,
                self.bar_y,
                self.width,
                self.edge.bottom(),
                self.win,
                left,
                &title,
                &lines,
                &rows,
                controls,
                self.cfg.popup_timeout(module_name),
                &decor,
                widgets,
            )?);
            if self.popup.as_ref().is_some_and(popup::Popup::live) {
                self.meter = level::Meter::start().map(|m| (self.cur, m));
                self.live_rows()?;
            }
        }
        Ok(())
    }

    /// Run the chosen row of a module panel.
    fn module_action(&mut self, module: usize, index: usize) -> Result<()> {
        let mut actions = std::mem::take(&mut self.panel_actions);
        self.close_popup()?;
        if index >= actions.len() {
            return Ok(());
        }
        let action = actions.swap_remove(index);
        if let Some(control) = action.control {
            if let Some((program, args)) = control.command {
                let result = if control.long_lived {
                    self.helpers.spawn_ui(&control.key, &program, &args)
                } else {
                    self.helpers.spawn(&control.key, &program, &args)
                };
                if let Err(error) = result {
                    helpers::notify_failure(&error);
                }
            }
            if let Some(m) = self.modules.get_mut(module) {
                m.controlled();
            }
        }
        if action.stay {
            // Long enough for the change to land and the module to see it.
            self.reopen = Some((
                module,
                std::time::Instant::now() + std::time::Duration::from_millis(600),
            ));
        }
        self.last_frame.clear();
        self.draw()
    }

    /// Show a module panel again after an action changed its state.
    fn reopen_due(&mut self) -> Result<()> {
        let Some((module, at)) = self.reopen else {
            return Ok(());
        };
        if std::time::Instant::now() < at {
            return Ok(());
        }
        self.reopen = None;
        if self.popup.is_some() {
            return Ok(());
        }
        self.last_frame.clear();
        self.draw()?;
        if let Some(left) = self.placed.iter().find(|p| p.index == module).map(|p| p.x) {
            self.open_panel(left + 1)?;
        }
        Ok(())
    }

    /// Scroll steps that waited for the previous command: one command for
    /// all of them, as soon as that one has finished.
    fn flush_steps(&mut self) -> Result<()> {
        if self.pending_steps.is_empty() && self.pending_tab.is_none() {
            return Ok(());
        }
        for failure in self.helpers.reap() {
            helpers::notify_failure(&failure);
        }
        if let Some((window, delta)) = self.pending_tab {
            if !self.helpers.running("tab") {
                self.pending_tab = None;
                let back = self.cur;
                if window < self.outputs() {
                    self.select(window);
                    self.tab_step(delta);
                    self.select(back);
                }
            }
        }
        if self.pending_steps.is_empty() {
            return Ok(());
        }
        let ready: Vec<(usize, i32)> = self
            .pending_steps
            .iter()
            .filter(|(i, _)| !self.helpers.running(&format!("step-{i}")))
            .map(|(i, d)| (*i, *d))
            .collect();
        for (index, delta) in ready {
            self.pending_steps.remove(&index);
            self.start_step(index, delta);
        }
        self.last_frame.clear();
        self.draw()
    }

    fn start_step(&mut self, index: usize, delta: i32) {
        let Some(control) = self.modules.get_mut(index).and_then(|m| m.step(delta)) else {
            return;
        };
        if let Some((program, args)) = control.command {
            if let Err(error) = self
                .helpers
                .spawn(&format!("step-{index}"), &program, &args)
            {
                helpers::notify_failure(&error);
            }
        }
    }

    fn select_workspace(&mut self, tag: u32) -> Result<()> {
        let global = self.workspaces.offset + tag;
        let atom = if self.monitor_managed {
            // Monitor-targeted command; the WM resolves the global desktop.
            self.atom(nirux_ipc::prop::WM_COMMAND.name)
        } else {
            self.atom("_NET_CURRENT_DESKTOP")
        };
        let data = if self.monitor_managed {
            [9, global, 0, 0, 0]
        } else {
            [global, x11rb::CURRENT_TIME, 0, 0, 0]
        };
        self.c.send_event(
            false,
            self.root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            ClientMessageEvent::new(32, self.root, atom, data),
        )?;
        self.c.flush()?;
        self.last_frame.clear();
        self.draw()
    }

    /// Reclaim an icon's slot as soon as it stops being embedded. A client may
    /// destroy, unmap or reparent its icon away when it withdraws; waiting for
    /// DestroyNotify alone leaves blank places behind.
    fn drop_tray_icon(&mut self, icon: Window) -> Result<()> {
        let known = self
            .tray
            .as_ref()
            .is_some_and(|tray| tray.icons.contains(&icon));
        if !known {
            return Ok(());
        }
        if let Some(tray) = self.tray.as_mut() {
            tray.remove(icon);
        }
        self.last_frame.clear();
        self.draw()
    }

    /// Whether the desktop mode's bar hides `name` (a module, `tray`,
    /// `title`, `tabs` or `workspaces`).
    fn mode_hides(&self, name: &str) -> bool {
        contextual::hidden_by_mode(name, self.bar_mode, &self.cfg.bar.quiet_hide)
    }

    fn workspaces_shown(&self) -> bool {
        self.cfg.bar.modules.iter().any(|m| m == "workspaces") && !self.mode_hides("workspaces")
    }

    /// The label of workspace `i` in the current style.
    fn ws_label(&self, i: usize) -> wsview::Label {
        let name = self
            .workspaces
            .names
            .get(i)
            .map(|n| crate::nf::workspace_label(n))
            .unwrap_or_default();
        wsview::label(self.ws_style, i, &name, &self.cfg.bar.workspaces, |c| {
            crate::nf::usable(c).or_else(|| {
                crate::nf::legacy_for(c).filter(|old| crate::render::drawable(&old.to_string()))
            })
        })
    }

    /// Where the workspace cells go in this frame: the ones `show` keeps
    /// (with every workspace asking for attention), each at least
    /// `cell_width` and wide enough for its label.
    fn ws_cells(&self) -> Vec<WsCell> {
        let count = self.workspaces.names.len();
        let active = self.workspaces.active as usize;
        let shown = wsview::visible(
            self.ws_show,
            count,
            active,
            &self.workspaces.occupied,
            &self.workspaces.urgent,
        );
        if self.ws_show == wsview::Show::None {
            // Hidden, but a window asking for attention leaves a small mark
            // that leads to it.
            return shown
                .first()
                .map(|&ws| WsCell {
                    ws,
                    x: 0,
                    w: (self.renderer.advance + 6).max(10),
                    marker: true,
                })
                .into_iter()
                .collect();
        }
        let (big, _) = retro_ws::block_sizes(self.height);
        let mut x = 0;
        shown
            .into_iter()
            .map(|ws| {
                let need = match self.ws_label(ws) {
                    wsview::Label::Text(t) => self.renderer.width(&t) + 12,
                    wsview::Label::Retro(t) => {
                        retro_ws::size(&retro_ws::Glyph::new(&t), big).0 as i16 + 8
                    }
                };
                let w = self.cells.max(need);
                let cell = WsCell {
                    ws,
                    x,
                    w,
                    marker: false,
                };
                x += w;
                cell
            })
            .collect()
    }

    /// The cell under `x`, if any.
    fn ws_cell_at(&self, x: i16) -> Option<WsCell> {
        if !self.workspaces_shown() || x < 0 {
            return None;
        }
        self.ws_cells()
            .into_iter()
            .find(|c| x >= c.x && x < c.x + c.w)
    }

    /// Paint the workspace cells.
    #[allow(clippy::too_many_arguments)]
    fn draw_workspaces(
        &mut self,
        cells: &[WsCell],
        bg: u32,
        fg: u32,
        muted: u32,
        border: u32,
        accent: u32,
    ) -> Result<()> {
        let now = std::time::Instant::now();
        let levels = self.workspaces.anim.levels(now);
        let (big, small) = retro_ws::block_sizes(self.height);
        let pal = nirukit::chrome::Pal::new(bg, fg, accent);
        let urgent_colour = self.workspaces.urgent_colour;
        for cell in cells {
            let (i, x, w) = (cell.ws, cell.x, cell.w);
            let full = Rectangle {
                x,
                y: 0,
                width: w as u16,
                height: self.height,
            };
            let urgent = self.workspaces.urgent.get(i).copied().unwrap_or(false);
            let occupied = self.workspaces.occupied.get(i).copied().unwrap_or(false);
            let active = i == self.workspaces.active as usize;
            if cell.marker {
                // `show = "none"`: a small mark in the attention colour.
                self.renderer.fill(&self.c, self.gc, full, urgent_colour)?;
                let tx = x + (w - self.renderer.width("!")) / 2;
                self.renderer
                    .text(&self.c, self.gc, tx, "!", bg, urgent_colour, x + w)?;
                continue;
            }
            let label = self.ws_label(i);
            let retro = matches!(label, wsview::Label::Retro(_));
            if urgent {
                // A window here asked for attention: the whole cell in the
                // theme's attention colour, the label in the bar's
                // background so it reads on it.
                self.renderer.fill(&self.c, self.gc, full, urgent_colour)?;
            } else if active && !retro {
                self.renderer.fill(&self.c, self.gc, full, border)?;
            }
            match label {
                wsview::Label::Text(text) => {
                    let (colour, cell_bg) = if urgent {
                        (bg, urgent_colour)
                    } else if active {
                        (fg, border)
                    } else if occupied {
                        (fg, bg)
                    } else {
                        (muted, bg)
                    };
                    let text_x = x + (w - self.renderer.width(&text)) / 2;
                    self.renderer
                        .text(&self.c, self.gc, text_x, &text, colour, cell_bg, x + w)?;
                }
                wsview::Label::Retro(text) => {
                    let light = if urgent {
                        1.0
                    } else {
                        levels
                            .get(i)
                            .copied()
                            .unwrap_or(if active { 1.0 } else { 0.0 })
                    };
                    let look = retro_ws::Look {
                        block: if urgent {
                            big
                        } else {
                            small + (big - small) * light
                        },
                        light,
                        dim: if occupied { 0.38 } else { 0.66 },
                        flat: urgent.then_some(bg),
                    };
                    let ground = if urgent { urgent_colour } else { bg };
                    let h = i32::from(self.height);
                    let picture = self
                        .retro_cache
                        .get(&text, &pal, look, ground, i32::from(w), h);
                    self.renderer
                        .rgb(&self.c, self.gc, x, 0, w as u16, self.height, &picture)?;
                }
            }
            if !active && !urgent && occupied {
                let dot = 3;
                self.renderer.fill(
                    &self.c,
                    self.gc,
                    Rectangle {
                        x: x + (w - dot) / 2,
                        y: self.height as i16 - 4,
                        width: dot as u16,
                        height: 2,
                    },
                    accent,
                )?;
            }
        }
        if self.ws_trace && self.workspaces.anim.running(now) {
            eprintln!(
                "nirubar: ws-frame {} {:?}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_micros())
                    .unwrap_or(0),
                levels
            );
        }
        Ok(())
    }

    /// Read the session choice again (the state folder changed) and redraw
    /// when the view changed.
    fn reload_ws_view(&mut self) {
        let state = wsview::State::load();
        let (show, style) = wsview::effective(&self.cfg.bar.workspaces, &state);
        self.ws_state = state;
        if (show, style) != (self.ws_show, self.ws_style) {
            self.ws_show = show;
            self.ws_style = style;
            self.retro_cache = retro_ws::Cache::default();
            self.invalidate_all(false);
        }
    }

    /// Right click on the workspaces: choose what they show and their style.
    fn open_ws_menu(&mut self, left: i16) -> Result<()> {
        if !self.cfg.bar.popups {
            return Ok(());
        }
        if let Some(open) = &self.popup {
            if open.module == WS_MENU {
                return self.close_popup();
            }
        }
        self.close_popup()?;
        let mut actions = vec![menu::section_header("Show (Super+Alt+W)")];
        for show in wsview::Show::ALL {
            actions.push(module::Action::run(
                menu::choice(None, show == self.ws_show, show.label()),
                "workspaces-view",
                "nirubar",
                &["--workspaces", "show", show.name()],
            ));
        }
        actions.push(menu::section_header("Style (Super+Alt+Shift+W)"));
        for style in wsview::Style::ALL {
            actions.push(module::Action::run(
                menu::choice(None, style == self.ws_style, style.label()),
                "workspaces-view",
                "nirubar",
                &["--workspaces", "style", style.name()],
            ));
        }
        let rows: Vec<popup::ActionRow> = actions
            .iter()
            .map(|a| popup::ActionRow {
                label: a.label.clone(),
                enabled: a.control.is_some(),
                separator: a.style == popup::RowStyle::Separator,
                header: a.style == popup::RowStyle::Header,
            })
            .collect();
        self.panel_actions = actions;
        self.popup = Some(popup::Popup::open(
            &self.c,
            self.root,
            &self.theme,
            self.height,
            self.cfg.font_size,
            self.cfg.font_path.as_deref(),
            WS_MENU,
            self.bar_x,
            self.bar_y,
            self.width,
            self.edge.bottom(),
            self.win,
            left,
            "Workspaces",
            &[],
            &rows,
            false,
            self.cfg.popup_timeout("workspaces"),
            &DECOR_NONE,
            Vec::new(),
        )?);
        Ok(())
    }

    /// The module texts as the bar shows them: the mode's bar hides some,
    /// contextual modules show only while relevant (and linger a moment),
    /// and a module that is not contextual shows its idle icon.
    fn visible(&mut self, mut texts: Vec<String>) -> Vec<String> {
        self.bar_mode = wmstate::bar_mode();
        let now = std::time::Instant::now();
        if self.gates.len() != self.modules.len() {
            self.gates = vec![contextual::Gate::default(); self.modules.len()];
            self.gate_texts = vec![String::new(); self.modules.len()];
        }
        for (i, m) in self.modules.iter().enumerate() {
            let name = m.name();
            let Some(text) = texts.get_mut(i) else {
                continue;
            };
            if contextual::hidden_by_mode(name, self.bar_mode, &self.cfg.bar.quiet_hide) {
                text.clear();
                continue;
            }
            if !contextual::MODULES.contains(&name)
                || self.cfg.bar.hidden_while_presenting(name, self.presenting)
            {
                continue;
            }
            if self.cfg.bar.contextual.on(name) {
                let relevant = !text.is_empty() && m.relevant().unwrap_or(true);
                let linger = if name == "media" {
                    contextual::MEDIA_LINGER
                } else {
                    contextual::LINGER
                };
                if self.gates[i].update(relevant, linger, now) {
                    if text.is_empty() {
                        text.clone_from(&self.gate_texts[i]);
                    } else {
                        self.gate_texts[i].clone_from(text);
                    }
                } else {
                    text.clear();
                }
            } else if text.is_empty() {
                *text = contextual::idle_text(name, &self.icons);
            }
        }
        texts
    }

    /// When a lingering contextual module has to go.
    fn gate_deadline(&self) -> Option<std::time::Instant> {
        self.gates
            .iter()
            .filter_map(contextual::Gate::deadline)
            .min()
    }

    /// A slider moved: send its value, at most every few frames, and the
    /// last one when the pointer lets go.
    fn slider_send(&mut self, s: &slider::Slider, force: bool) {
        let key = s.key();
        let now = std::time::Instant::now();
        let job = self
            .slider_jobs
            .entry(key.clone())
            .or_insert_with(|| (s.kind.clone(), slider::Debounce::default()));
        job.0 = s.kind.clone();
        let mut value = job.1.set(s.value, now);
        if force && value.is_none() {
            value = job.1.due(now, true);
        }
        if let Some(v) = value {
            self.run_slider(&key, v);
        }
    }

    fn run_slider(&mut self, key: &str, value: u32) {
        if self.helpers.running(key) {
            // The last command still runs: this value goes next.
            if let Some(job) = self.slider_jobs.get_mut(key) {
                job.1.requeue(value, std::time::Instant::now());
            }
            return;
        }
        let Some((kind, _)) = self.slider_jobs.get(key) else {
            return;
        };
        if let Some((program, args)) = slider::command(kind, value) {
            if let Err(error) = self.helpers.spawn(key, &program, &args) {
                helpers::notify_failure(&error);
            }
        }
    }

    /// Send the slider values whose time has come.
    fn flush_sliders(&mut self) {
        let now = std::time::Instant::now();
        let due: Vec<(String, u32)> = self
            .slider_jobs
            .iter_mut()
            .filter_map(|(k, j)| j.1.due(now, false).map(|v| (k.clone(), v)))
            .collect();
        if due.is_empty() {
            return;
        }
        for failure in self.helpers.reap() {
            helpers::notify_failure(&failure);
        }
        for (key, value) in due {
            self.run_slider(&key, value);
        }
    }

    fn slider_deadline(&self) -> Option<std::time::Instant> {
        self.slider_jobs
            .values()
            .filter_map(|j| j.1.deadline())
            .min()
    }

    fn widget_ctx(&self) -> widgets::Ctx<'_> {
        let b = &self.cfg.brightness;
        widgets::Ctx {
            history: self.history.as_ref(),
            brightness_device: b.get("device").and_then(|v| v.as_str()).unwrap_or(""),
            dim_below_floor: b
                .get("dim_below_floor")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            meter: std::env::var_os("NIRUBAR_LEVEL_FIXTURE").is_some()
                || wmstate::find_in_path("pw-record").is_some(),
        }
    }

    /// Live rows of the current window's panel: the level meter, and the
    /// sliders following their source (a hotkey changed the volume) while
    /// nobody moves them.
    fn live_rows(&mut self) -> Result<()> {
        let Some(p) = &self.popup else {
            return Ok(());
        };
        if let Some((_, meter)) = self.meter.as_ref().filter(|(o, _)| *o == self.cur) {
            p.set_level(&self.c, self.root, meter.level())?;
        }
        let now = std::time::Instant::now();
        let ctx = self.widget_ctx();
        for (i, s) in p.sliders() {
            let key = s.key();
            let busy = self.helpers.running(&key)
                || self.slider_jobs.get(&key).is_some_and(|j| {
                    j.1.deadline().is_some()
                        || j.1.recently(now, std::time::Duration::from_millis(1500))
                });
            if busy {
                continue;
            }
            if let Some(v) = widgets::current(&s.kind, &ctx) {
                p.follow_slider(&self.c, self.root, i, v)?;
            }
        }
        Ok(())
    }

    /// Draw the open panel again when its module's background probe
    /// brought new rows (the Wi-Fi networks, the biggest folders), so the
    /// first open is not left without them. Not while a row is being
    /// chosen with the keyboard or a slider is held.
    fn menu_refresh(&mut self) -> Result<()> {
        let Some(p) = &self.popup else {
            return Ok(());
        };
        if p.busy() {
            return Ok(());
        }
        let module = p.module;
        if !self
            .modules
            .get_mut(module)
            .is_some_and(|m| m.menu_changed())
        {
            return Ok(());
        }
        self.close_popup()?;
        self.reopen = Some((module, std::time::Instant::now()));
        self.reopen_due()
    }

    fn close_popup(&mut self) -> Result<()> {
        if self.meter.as_ref().is_some_and(|(o, _)| *o == self.cur) {
            self.meter = None;
        }
        self.sni_menu = None;
        self.scratch_menu = None;
        self.panel_actions.clear();
        if let Some(p) = self.popup.take() {
            p.destroy(&self.c, self.root)?;
        }
        Ok(())
    }

    fn reload(&mut self) -> Result<()> {
        let cfg = Config::load()?;
        let theme = Theme::load(&cfg.theme)?;
        let max_width = (0..self.outputs())
            .map(|i| {
                if i == self.cur {
                    self.width
                } else {
                    self.parked[i].as_ref().map_or(0, |s| s.width)
                }
            })
            .max()
            .unwrap_or(self.width);
        let renderer = render::Renderer::new(&self.c, self.root, &cfg, max_width)?;
        self.close_all_popups()?;
        self.renderer.release(&self.c)?;
        self.renderer = renderer;
        let back = self.cur;
        for index in 0..self.outputs() {
            self.select(index);
            self.c.configure_window(
                self.win,
                &ConfigureWindowAux::new().height(u32::from(cfg.bar_height)),
            )?;
            set_strut(
                &self.c,
                self.win,
                &self.atoms,
                cfg.bar_height,
                self.width,
                self.bar_x,
                self.edge,
                reserves(self.edge, self.bar_y, cfg.bar_height, self.root_height),
            )?;
            self.c.change_window_attributes(
                self.win,
                &ChangeWindowAttributesAux::new()
                    .background_pixel(Theme::pixel(&theme.background)?),
            )?;
            self.workspaces = Workspaces::new(&cfg.bar);
        }
        self.theme = theme;
        self.height = cfg.bar_height;
        self.icons = crate::choose_icons(&self.renderer, cfg.bar.icons);
        let mut cfg = cfg;
        cfg.bar.volume_icons = Some(av::volume_icons(
            |c| self.renderer.has_glyph(c),
            cfg.bar.icons,
        ));
        cfg.bar.media_icons = Some(av::media_icons(
            |c| self.renderer.has_glyph(c),
            cfg.bar.icons,
        ));
        // The shared list is built for the first window's screen; every other
        // window gets its own per-screen modules for the new list.
        self.select(0);
        let screen = module::Screen {
            name: self.monitor.as_ref().and_then(|m| m.name.clone()),
        };
        self.modules = module::build(&cfg, self.icons, self.layout_text.clone(), screen);
        self.meeting_hub = auto_meeting_wanted(&cfg).then(crate::privacy::Hub::get);
        let (watcher, polled) = watch_modules(&self.modules, &ws_watches(&cfg.bar));
        self.file_check_every = file_check_every(&watcher);
        self.watcher = watcher;
        self.polled = polled;
        self.next_full = std::time::Instant::now();
        let icons = self.icons;
        let modules = &self.modules;
        for state in self.parked.iter_mut().flatten() {
            state.screen_modules = screen_modules(modules, icons, state);
        }
        self.shared_rendered.clear();
        self.gates.clear();
        self.cells = cfg.bar.cell_width as i16;
        if cfg.bar.history.enabled != self.history.is_some() {
            if let Some(h) = self.history.as_mut() {
                h.save();
            }
            self.history = cfg
                .bar
                .history
                .enabled
                .then(|| history::History::start(cfg.bar.history.keep_hours));
        }
        self.cfg = cfg;
        self.reload_ws_view();
        self.invalidate_all(true);
        self.select(back);
        self.start_events();
        self.draw()
    }

    /// NIRUWM's event stream, for the modules that show its state and the
    /// mode's bar (quiet, strict). The root properties keep working without
    /// it (an older NIRUWM). Started once, and only when a module wants it:
    /// a bar of status modules alone runs nothing.
    fn start_events(&self) {
        if self
            .cfg
            .bar
            .modules
            .iter()
            .any(|m| matches!(m.as_str(), "tabs" | "layout" | "mode"))
        {
            wmstate::start();
        }
    }

    fn run(&mut self) -> Result<()> {
        // Exit on SIGTERM and SIGINT.
        //
        // The session script stops the bar with SIGTERM at logout. Without a
        // handler the process ignores it while it waits for X events, so the
        // bar outlived the session. The handler sets a flag and writes to a
        // pipe the event loop watches, which is the portable way to interrupt
        // a blocking X read.
        let (read_fd, _write_fd) = install_exit_signal()?;
        let update_fd = update_pipe().ok_or("cannot create source wake pipe")?.0;
        self.start_events();
        self.draw()?;
        loop {
            // Sleep until X has work, but never longer than a second while a
            // panel is open: that is how its timeout is enforced without a
            // second thread.
            if exit_requested(read_fd) {
                self.close_all_popups()?;
                break;
            }
            // A few stat calls every few seconds, outside drawing: an edited
            // calendars.toml takes effect without `niructl reload`.
            if self
                .file_check_every
                .is_some_and(|every| self.files_checked.elapsed() >= every)
            {
                self.files_checked = std::time::Instant::now();
                let mut changed = false;
                for module in &mut self.modules {
                    changed |= module.check_files();
                }
                if changed {
                    eprintln!("nirubar: calendars re-read");
                    self.invalidate_all(false);
                }
            }
            let event = match self.c.poll_for_event()? {
                Some(e) => e,
                None => {
                    let back = self.cur;
                    let (mut reopen, mut popup, mut live) = (false, false, false);
                    let mut frame_due: Option<std::time::Instant> = None;
                    for index in 0..self.outputs() {
                        self.select(index);
                        if self.popup.as_ref().map(|p| p.expired()).unwrap_or(false) {
                            self.close_popup()?;
                        }
                        self.reopen_due()?;
                        self.live_rows()?;
                        self.menu_refresh()?;
                        reopen |= self.reopen.is_some();
                        popup |= self.popup.is_some();
                        live |= self.popup.as_ref().is_some_and(popup::Popup::live);
                        if let Some(at) = self.workspaces.anim.next_frame(std::time::Instant::now())
                        {
                            frame_due = Some(frame_due.map_or(at, |d| d.min(at)));
                        }
                    }
                    self.select(back);
                    self.flush_sliders();
                    // One history sample a minute, read when the minute
                    // turns: no thread and no timer of its own.
                    if let Some(h) = self.history.as_mut() {
                        let now = history::unix_now();
                        if h.due(now) {
                            h.tick(now);
                        }
                    }
                    // A moving title needs the frame rate; everything else
                    // can wait for an event or the next second. A bar that
                    // repaints all the time burns a core for nothing.
                    self.flush_steps()?;
                    // Otherwise sleep until a module's refresh is due (the
                    // clock's next minute on an idle desktop), a delayed
                    // title is due, or something wakes the bar.
                    let now = std::time::Instant::now();
                    let mut due = self.next_full;
                    if let Some(title) = self.title_due {
                        due = due.min(title);
                    }
                    if let Some(every) = self.file_check_every {
                        due = due.min(self.files_checked + every);
                    }
                    if let Some(h) = &self.history {
                        due = due.min(h.next_due());
                    }
                    if let Some(at) = self.gate_deadline() {
                        // A lingering module leaves: draw the bar again.
                        if at <= now {
                            self.invalidate_all(false);
                        }
                        due = due.min(at.max(now + std::time::Duration::from_millis(20)));
                    }
                    if let Some(at) = self.slider_deadline() {
                        due = due.min(at);
                    }
                    let idle = millis_until(now, due);
                    let moving = self.modules.iter().enumerate().any(|(i, m)| {
                        m.scrolling() && self.rendered.get(i).is_some_and(|t| !t.is_empty())
                    });
                    let timeout = if let Some(at) = frame_due {
                        // The retro workspace transition: its next frame
                        // (about 60 a second for 150 ms), then back to sleep.
                        millis_until(now, at).min(idle)
                    } else if !self.pending_steps.is_empty() || self.pending_tab.is_some() {
                        40.min(idle)
                    } else if live {
                        (level::EVERY.as_millis() as i32).min(idle)
                    } else if reopen {
                        100.min(idle)
                    } else if popup {
                        250.min(idle)
                    } else if moving {
                        33.min(idle)
                    } else {
                        idle
                    };
                    let readable = wait_readable2(
                        self.c.stream().as_raw_fd(),
                        read_fd,
                        update_fd,
                        self.watcher.fds(),
                        timeout,
                    );
                    let mut source_changed = drain_updates(update_fd);
                    if self.watcher.changed(readable) {
                        self.reload_ws_view();
                        // A watched file, device or network changed: let
                        // samplers look again, re-read calendar files, and
                        // render everything.
                        let check = self.files_follow_watch;
                        for module in &mut self.modules {
                            module.woken();
                            if check {
                                module.check_files();
                            }
                        }
                        source_changed = true;
                    }
                    if self
                        .title_due
                        .is_some_and(|t| std::time::Instant::now() >= t)
                    {
                        self.title_due = None;
                        self.invalidate_all(false);
                    }
                    if source_changed {
                        // A source can change state without changing its text
                        // (for example play/pause at the same position).
                        self.invalidate_all(false);
                    }
                    // Nothing arrived, so nothing below this point runs, and
                    // the bar used to go to sleep with a scrolling title in the
                    // middle of a move. Paint on the timer as well.
                    self.draw()?;
                    if source_changed {
                        trace_media("repaint");
                    }
                    continue;
                }
            };
            // The PipeWire leader election and the leader's snapshots.
            if self
                .share
                .as_mut()
                .is_some_and(|share| share.handle(&self.c, &event))
            {
                self.draw()?;
                continue;
            }
            let quit = if self.all_monitors || self.outputs() > 1 {
                self.dispatch(event)?
            } else {
                self.handle_event(event)?
            };
            if quit {
                break;
            }
        }
        // The history survives a restart: written now, not on every sample.
        if let Some(h) = self.history.as_mut() {
            h.save();
        }
        Ok(())
    }

    /// Close the open panel of every window.
    fn close_all_popups(&mut self) -> Result<()> {
        let back = self.cur;
        for index in 0..self.outputs() {
            self.select(index);
            self.close_popup()?;
        }
        self.select(back);
        Ok(())
    }

    /// Route an event of a process with several windows: to the window it
    /// belongs to, or once for all of them when it concerns the root.
    /// Returns true when the bar should exit.
    fn dispatch(&mut self, event: Event) -> Result<bool> {
        if let Some(index) = self.output_of(&event) {
            self.select(index);
            return self.handle_event(event);
        }
        match &event {
            Event::PropertyNotify(e)
                if e.atom == self.atom(nirux_ipc::prop::CONFIG_SERIAL.name) =>
            {
                self.handle_event(event)
            }
            Event::PropertyNotify(e)
                if e.window == self.root || e.atom == self.atom("_NET_WM_DESKTOP") =>
            {
                // The window manager publishes the monitors with their
                // workspaces: a new or moved screen shows up here first.
                if e.window == self.root && e.atom == self.atom(nirux_ipc::prop::MONITORS.name) {
                    self.follow_monitors()?;
                }
                self.invalidate_all(true);
                self.draw()?;
                Ok(false)
            }
            Event::PropertyNotify(e)
                if self.title_shown == Some(e.window)
                    && (e.atom == self.atom("_NET_WM_NAME")
                        || e.atom == u32::from(AtomEnum::WM_NAME)) =>
            {
                self.invalidate_all(false);
                self.draw()?;
                Ok(false)
            }
            Event::PropertyNotify(_) => Ok(false),
            Event::ConfigureNotify(e) if e.window == self.root => {
                if self.all_monitors {
                    self.root_height = e.height;
                    self.follow_monitors()?;
                    self.draw()?;
                    Ok(false)
                } else {
                    self.handle_event(event)
                }
            }
            Event::RandrScreenChangeNotify(_) | Event::RandrNotify(_) => {
                // One hotplug is a burst of notifications: the windows follow
                // the state after it, once.
                self.follow_monitors()?;
                self.draw()?;
                Ok(false)
            }
            Event::SelectionClear(e) if Some(e.selection) == self.all_selection => {
                // Another all-monitors bar took over this display.
                Ok(true)
            }
            // A window of ours that was destroyed on purpose (its monitor
            // left), or anything else no window claims.
            Event::DestroyNotify(_)
            | Event::UnmapNotify(_)
            | Event::ReparentNotify(_)
            | Event::Expose(_)
            | Event::SelectionClear(_) => Ok(false),
            // Root client messages (a reload), key presses at the root.
            _ => self.handle_event(event),
        }
    }

    /// Handle one event for the current window. Returns true when the bar
    /// should exit.
    fn handle_event(&mut self, event: Event) -> Result<bool> {
        // Keys a module reads in its own open panel (typed minutes in the
        // timer), before the generic handler, which closes on most keys.
        if let Event::KeyPress(e) = &event {
            let open = self
                .popup
                .as_ref()
                .map(|p| p.module)
                .filter(|m| *m < self.modules.len() && self.scratch_menu.is_none());
            if let Some(module) = open {
                match self.modules[module].panel_key(e.detail) {
                    module::PanelKey::Ignored => {}
                    module::PanelKey::Refresh => {
                        self.close_popup()?;
                        self.reopen = Some((module, std::time::Instant::now()));
                        self.reopen_due()?;
                        return Ok(false);
                    }
                    module::PanelKey::Run(control) => {
                        self.close_popup()?;
                        if let Some((program, args)) = control.command {
                            if let Err(error) = self.helpers.spawn(&control.key, &program, &args) {
                                helpers::notify_failure(&error);
                            }
                        }
                        self.reopen = Some((
                            module,
                            std::time::Instant::now() + std::time::Duration::from_millis(300),
                        ));
                        return Ok(false);
                    }
                }
            }
        }
        // Arrow keys navigate an open calendar panel. Handle this before
        // the generic popup handler, which closes on every key press.
        if let Event::KeyPress(e) = &event {
            if let Some(module) = self.popup.as_ref().map(|p| p.module) {
                let delta = match e.detail {
                    113 | 112 => Some(-1), // Left / PageUp
                    114 | 117 => Some(1),  // Right / PageDown
                    _ => None,
                };
                if let Some(delta) = delta {
                    if self
                        .modules
                        .get_mut(module)
                        .is_some_and(|m| m.popup_navigate(delta))
                    {
                        let left = self
                            .placed
                            .iter()
                            .find(|p| p.index == module)
                            .map(|p| p.x)
                            .unwrap_or(0);
                        self.close_popup()?;
                        self.click(left + 1)?;
                        return Ok(false);
                    }
                }
            }
        }
        // A click on the panel itself: keep it open.
        if let Some(p) = &self.popup {
            // Escape is grabbed at the root, so it arrives with the root as
            // its window, not the panel's. A click inside the panel has the
            // panel as its window. Both belong to the open panel.
            if event_is_from(&event, p.window()) && matches!(event, Event::Expose(_)) {
                p.repaint(&self.c, self.root, &self.theme)?;
                return Ok(false);
            }
            if event_is_from(&event, p.window())
                || event_is_from(&event, p.catch_window())
                || event_is_from(&event, self.root) && is_dismiss_key(&event)
            {
                let module = p.module;
                match p.handle(&event) {
                    popup::Outcome::Close => self.close_popup()?,
                    popup::Outcome::Controls => {
                        self.close_popup()?;
                        self.controls(module)?;
                    }
                    popup::Outcome::Hover(row) => {
                        if let Some(p) = &self.popup {
                            p.hover(&self.c, row)?;
                        }
                    }
                    popup::Outcome::Step(delta) => {
                        if let Some(p) = &self.popup {
                            p.step(&self.c, delta)?;
                        }
                    }
                    popup::Outcome::Action(index) if self.scratch_menu.is_some() => {
                        self.scratch_action(index)?
                    }
                    popup::Outcome::Action(index) if !self.panel_actions.is_empty() => {
                        self.module_action(module, index)?
                    }
                    popup::Outcome::Action(index) => self.sni_action(index)?,
                    popup::Outcome::Open(url) => {
                        self.close_popup()?;
                        self.open_url(&url);
                    }
                    popup::Outcome::Slider(i, value) => {
                        let moved = match &self.popup {
                            Some(p) => p.set_slider(&self.c, self.root, i, value)?,
                            None => None,
                        };
                        if let Some(s) = moved {
                            self.slider_send(&s, false);
                        }
                    }
                    popup::Outcome::SliderDone(i) => {
                        if let Some(s) = self.popup.as_ref().and_then(|p| p.slider(i)) {
                            self.slider_send(&s, true);
                        }
                    }
                    popup::Outcome::Range(range) => {
                        if let Some(p) = &self.popup {
                            p.set_range(&self.c, self.root, range)?;
                        }
                    }
                    popup::Outcome::Keep => {}
                }
                return Ok(false);
            }
        }
        match event {
            // A reload must not depend on where the command came from: the
            // window manager bumps the serial, `niructl` may deliver it
            // directly to the root, and a bar on its own must obey both.
            Event::PropertyNotify(e)
                if e.atom == self.atom(nirux_ipc::prop::CONFIG_SERIAL.name) =>
            {
                match self.reload() {
                    Ok(()) => eprintln!("nirubar: reloaded"),
                    Err(e) => eprintln!("nirubar: reload rejected: {e}"),
                }
            }
            Event::ButtonPress(e) => {
                if e.event_x >= 0 {
                    if let Some((index, item)) = self.sni_target(e.event_x) {
                        match e.detail {
                            1 => self.sni_left(index, item, e.event_x, e.root_x, e.root_y)?,
                            3 => self.sni_right(index, item, e.event_x, e.root_x, e.root_y)?,
                            // Middle: the item's secondary activation
                            // (mute a player, a quick toggle).
                            2 => {
                                self.close_popup()?;
                                self.mark_tray_activation();
                                if let Some(host) = &self.sni {
                                    host.activate(index, true, e.root_x, e.root_y);
                                }
                            }
                            _ => {}
                        }
                        return Ok(false);
                    }
                }
                // The tab row: focus, close, or move with the wheel.
                if matches!(e.detail, 1 | 2 | 4 | 5)
                    && e.event_x >= 0
                    && self.tab_button(e.event_x, e.detail)?
                {
                    return Ok(false);
                }
                // The wheel over the workspaces moves to the next or the
                // previous one, round the end.
                if matches!(e.detail, 4 | 5) && self.ws_cell_at(e.event_x).is_some() {
                    self.close_popup()?;
                    let n = self.workspaces.names.len().max(1) as u32;
                    let next = if e.detail == 4 {
                        (self.workspaces.active + n - 1) % n
                    } else {
                        (self.workspaces.active + 1) % n
                    };
                    self.select_workspace(next)?;
                    return Ok(false);
                }
                // A right click on the workspaces: what they show and how.
                if e.detail == 3 {
                    if let Some(cell) = self.ws_cell_at(e.event_x) {
                        self.open_ws_menu(cell.x)?;
                        return Ok(false);
                    }
                }
                // A module whose left click is an action shows its
                // panel on a right click, toggled like a left-click panel.
                if e.detail == 3 && e.event_x >= 0 && self.panel_on_right_at(e.event_x) {
                    if let Some(p) = self.popup.take() {
                        self.sni_menu = None;
                        let same_module = self
                            .placed
                            .iter()
                            .find(|pl| pl.contains(e.event_x))
                            .map(|pl| pl.index == p.module)
                            .unwrap_or(false);
                        p.destroy(&self.c, self.root)?;
                        if same_module {
                            return Ok(false);
                        }
                    }
                    self.open_panel(e.event_x)?;
                    return Ok(false);
                }
                let control = match e.detail {
                    2 => Some(module::Input::Middle),
                    3 => Some(module::Input::Right),
                    4 => Some(module::Input::ScrollUp),
                    5 => Some(module::Input::ScrollDown),
                    _ => None,
                };
                if let Some(input) = control {
                    if e.event_x >= 0 {
                        self.control(e.event_x, input)?;
                    }
                    return Ok(false);
                }
                if let Some(p) = self.popup.take() {
                    self.sni_menu = None;
                    // Clicking the bar under a panel toggles or replaces it.
                    let same_module = self
                        .placed
                        .iter()
                        .find(|pl| pl.contains(e.event_x))
                        .map(|pl| pl.index == p.module)
                        .unwrap_or(false);
                    p.destroy(&self.c, self.root)?;
                    if same_module {
                        return Ok(false);
                    }
                }
                if e.event_x >= 0 {
                    self.click(e.event_x)?;
                }
            }
            // A standalone bar follows the root width. A monitor bar keeps
            // the width the WM assigned: a global display change (mirror,
            // rotate, mode) must not turn every per-monitor bar into a
            // full-desktop bar.
            Event::ConfigureNotify(e)
                if e.window == self.root
                    && follows_root_width(&self.monitor, self.width, e.width) =>
            {
                self.close_popup()?;
                self.width = e.width;
                self.renderer
                    .resize(&self.c, self.root, self.width, self.height)?;
                self.c.configure_window(
                    self.win,
                    &ConfigureWindowAux::new().width(u32::from(self.width)),
                )?;
                set_strut(
                    &self.c,
                    self.win,
                    &self.atoms,
                    self.height,
                    self.width,
                    self.bar_x,
                    self.edge,
                    match self.edge {
                        Edge::Top => self.bar_y == 0,
                        Edge::Bottom => {
                            i32::from(self.bar_y) + i32::from(self.height)
                                == i32::from(self.root_height)
                        }
                    },
                )?;
                self.last_frame.clear();
                self.draw()?;
            }
            Event::Expose(_) => {
                self.last_frame.clear();
                self.draw()?;
            }
            Event::NoExposure(_) => {}
            Event::PropertyNotify(e)
                if e.window == self.root || e.atom == self.atom("_NET_WM_DESKTOP") =>
            {
                self.snapshot_dirty = true;
                self.last_frame.clear();
                self.draw()?;
            }
            Event::PropertyNotify(e)
                if self.title_shown == Some(e.window)
                    && (e.atom == self.atom("_NET_WM_NAME")
                        || e.atom == u32::from(AtomEnum::WM_NAME)) =>
            {
                self.last_frame.clear();
                self.draw()?;
            }
            Event::ClientMessage(e) => {
                // `niructl reload` and `niructl theme` reach a bar that
                // runs without a window manager as well; the window
                // manager normally turns them into the serial bump
                // below, and this path covers running the bar alone.
                let reload = e.type_ == self.atom(nirux_ipc::prop::WM_COMMAND.name)
                    && matches!(e.data.as_data32()[0], 4);
                if reload {
                    match self.reload() {
                        Ok(()) => eprintln!("nirubar: reloaded"),
                        Err(e) => eprintln!("nirubar: reload rejected: {e}"),
                    }
                    self.last_frame.clear();
                    self.draw()?;
                    return Ok(false);
                }
                let handled = self
                    .tray
                    .as_mut()
                    .map(|t| t.handle(&self.c, &e))
                    .unwrap_or(false);
                self.last_frame.clear();
                if handled {
                    self.draw()?;
                }
            }
            Event::DestroyNotify(e) => {
                self.drop_tray_icon(e.window)?;
                if e.window == self.win {
                    return Ok(true);
                }
            }
            Event::UnmapNotify(e) => {
                // Hidden icons must not keep their place in the tray.
                self.drop_tray_icon(e.window)?;
            }
            Event::ReparentNotify(e) => {
                // A client that withdraws reparents its icon away from us.
                if e.parent != self.win {
                    self.drop_tray_icon(e.window)?;
                }
            }
            Event::SelectionClear(e) => {
                // Losing the tray is not fatal: another tray may take over
                // while the bar itself remains useful. Only losing our own
                // singleton selection ends this bar.
                let tray_lost = self
                    .tray
                    .as_ref()
                    .is_some_and(|t| t.selection == e.selection);
                if tray_lost {
                    if let Some(t) = &self.tray {
                        t.release(&self.c);
                    }
                    self.tray = None;
                    self.last_frame.clear();
                    self.draw()?;
                } else if e.selection == self.selection {
                    // Another bar legitimately took over this monitor slot.
                    return Ok(true);
                }
                // Best-effort legacy marker: losing it is harmless.
            }
            _ => (),
        }
        Ok(false)
    }
}

/// How a bar process places its windows.
enum Placement {
    /// One window: on one monitor (`--monitor`), or across the whole screen.
    Monitor(Option<Monitor>),
    /// One window per monitor (`--all-monitors`), following the monitors.
    All,
}

/// Whether a bar at `bar_y` touches the root edge it sits on, and so
/// reserves space there.
fn reserves(edge: Edge, bar_y: i16, height: u16, root_height: u16) -> bool {
    match edge {
        Edge::Top => bar_y == 0,
        Edge::Bottom => i32::from(bar_y) + i32::from(height) == i32::from(root_height),
    }
}

/// Where the bar of `monitor` (or of the whole screen) goes.
fn bar_geometry(
    monitor: Option<Monitor>,
    edge: Edge,
    bar_height: u16,
    screen_w: u16,
    screen_h: u16,
) -> Result<Geometry> {
    let (x, y, width) = match &monitor {
        Some(m) => {
            if edge.bottom() && m.h == 0 {
                return Err("--position bottom with --monitor needs X,Y,W,H,NAME".into());
            }
            let y = if edge.bottom() {
                (i32::from(m.y) + i32::from(m.h) - i32::from(bar_height)).max(0) as i16
            } else {
                m.y
            };
            (m.x, y, m.w)
        }
        None => {
            let y = if edge.bottom() {
                screen_h.saturating_sub(bar_height) as i16
            } else {
                0
            };
            (0, y, screen_w)
        }
    };
    Ok(Geometry {
        x,
        y,
        width,
        monitor,
    })
}

/// Create one bar window (unmapped): a dock with its name, PID, opacity and
/// strut.
#[allow(clippy::too_many_arguments)]
fn open_window(
    c: &RustConnection,
    root: Window,
    atoms: &HashMap<&'static str, Atom>,
    cfg: &Config,
    theme: &Theme,
    geometry: &Geometry,
    edge: Edge,
    root_height: u16,
) -> Result<Window> {
    let win = c.generate_id()?;
    let background = Theme::pixel(&theme.background)?;
    c.create_window(
        0,
        win,
        root,
        geometry.x,
        geometry.y,
        geometry.width,
        cfg.bar_height,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new()
            .background_pixel(background)
            .event_mask(
                EventMask::EXPOSURE | EventMask::BUTTON_PRESS | EventMask::STRUCTURE_NOTIFY,
            ),
    )?;
    c.change_property32(
        PropMode::REPLACE,
        win,
        atoms["_NET_WM_WINDOW_TYPE"],
        AtomEnum::ATOM,
        &[atoms["_NET_WM_WINDOW_TYPE_DOCK"]],
    )?;
    c.change_property32(
        PropMode::REPLACE,
        win,
        atoms["_NET_WM_PID"],
        AtomEnum::CARDINAL,
        &[std::process::id()],
    )?;
    c.change_property8(
        PropMode::REPLACE,
        win,
        atoms["_NET_WM_NAME"],
        atoms["UTF8_STRING"],
        b"NIRUBAR",
    )?;
    set_wm_class(c, win)?;
    // The bar itself paints opaque pixels; transparency comes from the
    // compositor reading this property. Absent means fully opaque.
    if let Some(opacity) = cfg.bar.effective_opacity() {
        c.change_property32(
            PropMode::REPLACE,
            win,
            atoms["_NET_WM_WINDOW_OPACITY"],
            AtomEnum::CARDINAL,
            &[opacity],
        )?;
    }
    set_strut(
        c,
        win,
        atoms,
        cfg.bar_height,
        geometry.width,
        geometry.x,
        edge,
        reserves(edge, geometry.y, cfg.bar_height, root_height),
    )?;
    Ok(win)
}

/// `WM_CLASS` "nirubar", "Nirubar": window rules, compositors and tools such
/// as `xprop` can tell the bar's windows apart.
pub(crate) fn set_wm_class(c: &RustConnection, win: Window) -> Result<()> {
    c.change_property8(
        PropMode::REPLACE,
        win,
        AtomEnum::WM_CLASS,
        AtomEnum::STRING,
        WM_CLASS,
    )?;
    Ok(())
}

/// Instance and class, each NUL-terminated (ICCCM 4.1.2.5).
pub(crate) const WM_CLASS: &[u8] = b"nirubar\0Nirubar\0";

/// A window's own instances of the per-screen modules in `modules`.
fn screen_modules(
    modules: &[Box<dyn Module>],
    icons: status::Icons,
    state: &OutputState,
) -> Vec<(usize, Box<dyn Module>)> {
    modules
        .iter()
        .enumerate()
        .filter_map(|(index, m)| {
            module::screen_module(m.name(), icons, state.layout_text.clone(), state.screen())
                .map(|own| (index, own))
        })
        .collect()
}

/// Which of the new windows holds the tray. One window keeps the rule of a
/// bar per monitor (only the primary monitor's bar, when both are known);
/// several windows give it to the primary monitor's, else the first.
fn tray_owner(states: &[OutputState], primary: Option<&str>) -> Option<usize> {
    let name = |s: &OutputState| s.monitor.as_ref().and_then(|m| m.name.clone());
    if states.len() == 1 {
        return tray_belongs_here(name(&states[0]).as_deref(), primary).then_some(0);
    }
    primary
        .and_then(|p| states.iter().position(|s| name(s).as_deref() == Some(p)))
        .or((!states.is_empty()).then_some(0))
}

/// RandR's version on this connection, when the server has RandR.
fn randr_events(c: &RustConnection, _root: Window) -> Option<(u32, u32)> {
    let v = c.randr_query_version(1, 5).ok()?.reply().ok()?;
    Some((v.major_version, v.minor_version))
}

/// The monitors to put bars on, and the primary one's name.
struct FoundMonitors {
    monitors: Vec<Monitor>,
    primary: Option<String>,
}

/// The monitors, in the window manager's order (top to bottom, left to
/// right).
///
/// The window manager's own list in `_NIRUWM_MONITORS` comes first when it
/// carries each screen's height (NIRUWM 0.40 and later): it is the list the
/// workspaces belong to, including screens a test emulates. Otherwise RandR
/// 1.5 `GetMonitors` answers (mirrored outputs are one monitor, and
/// `xrandr --setmonitor` can split one output in two), then the CRTCs of an
/// older server, then the whole screen.
fn discover_monitors(
    c: &RustConnection,
    root: Window,
    atoms: &HashMap<&'static str, Atom>,
    screen_w: u16,
    screen_h: u16,
) -> FoundMonitors {
    let randr = randr_monitors(c, root);
    let primary = randr.as_ref().and_then(|(_, primary)| primary.clone());
    let wm = c
        .get_property(
            false,
            root,
            atoms[nirux_ipc::prop::MONITORS.name],
            atoms["UTF8_STRING"],
            0,
            4096,
        )
        .ok()
        .and_then(|r| r.reply().ok())
        .map(|r| wm_monitors(&String::from_utf8_lossy(&r.value)))
        .unwrap_or_default();
    if !wm.is_empty() {
        return FoundMonitors {
            monitors: wm,
            primary,
        };
    }
    if let Some((monitors, primary)) = randr.filter(|(m, _)| !m.is_empty()) {
        return FoundMonitors { monitors, primary };
    }
    if let Some(outputs) = displays::query(c, root) {
        let mut monitors: Vec<(Monitor, bool)> = Vec::new();
        for output in outputs {
            let Some((w, h)) = output.resolution.split_once('x') else {
                continue;
            };
            let (Ok(w), Ok(h)) = (w.parse::<u16>(), h.parse::<u16>()) else {
                continue;
            };
            let (Ok(x), Ok(y)) = (
                i16::try_from(output.position.0),
                i16::try_from(output.position.1),
            ) else {
                continue;
            };
            let monitor = Monitor {
                x,
                y,
                w,
                h,
                name: Some(output.name),
            };
            add_monitor(&mut monitors, monitor, output.primary);
        }
        if !monitors.is_empty() {
            return finish_monitors(monitors);
        }
    }
    FoundMonitors {
        monitors: vec![Monitor {
            x: 0,
            y: 0,
            w: screen_w,
            h: screen_h,
            name: None,
        }],
        primary: None,
    }
}

/// Add a monitor unless another one covers the same rectangle (mirrored
/// outputs): the pair gets one bar, named after the primary one if either is.
fn add_monitor(list: &mut Vec<(Monitor, bool)>, monitor: Monitor, primary: bool) {
    let same = |m: &Monitor| (m.x, m.y, m.w, m.h) == (monitor.x, monitor.y, monitor.w, monitor.h);
    if let Some(existing) = list.iter_mut().find(|(m, _)| same(m)) {
        if primary && !existing.1 {
            *existing = (monitor, true);
        }
        return;
    }
    list.push((monitor, primary));
}

fn finish_monitors(mut list: Vec<(Monitor, bool)>) -> FoundMonitors {
    list.sort_by_key(|(m, _)| (m.y, m.x));
    let primary = list
        .iter()
        .find(|(_, primary)| *primary)
        .and_then(|(m, _)| m.name.clone());
    FoundMonitors {
        monitors: list.into_iter().map(|(m, _)| m).collect(),
        primary,
    }
}

/// RandR 1.5 monitors with their names, and the primary one's name. `None`
/// on a server without RandR 1.5.
fn randr_monitors(c: &RustConnection, root: Window) -> Option<(Vec<Monitor>, Option<String>)> {
    let (major, minor) = randr_events(c, root)?;
    if (major, minor) < (1, 5) {
        return None;
    }
    let reply = c.randr_get_monitors(root, true).ok()?.reply().ok()?;
    let cookies: Vec<_> = reply
        .monitors
        .iter()
        .map(|m| c.get_atom_name(m.name).ok())
        .collect();
    let mut list = Vec::new();
    for (m, cookie) in reply.monitors.iter().zip(cookies) {
        if m.width == 0 || m.height == 0 {
            continue;
        }
        let name = cookie
            .and_then(|cookie| cookie.reply().ok())
            .map(|r| String::from_utf8_lossy(&r.name).into_owned())
            .filter(|name| !name.is_empty());
        let monitor = Monitor {
            x: m.x,
            y: m.y,
            w: m.width,
            h: m.height,
            name,
        };
        add_monitor(&mut list, monitor, m.primary);
    }
    let found = finish_monitors(list);
    Some((found.monitors, found.primary))
}

/// The screens in `_NIRUWM_MONITORS` that carry a height (the ninth field).
/// An older window manager publishes eight fields: then nothing, and the bar
/// asks RandR itself.
fn wm_monitors(text: &str) -> Vec<Monitor> {
    let mut out = Vec::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 9 {
            return Vec::new();
        }
        let (Ok(x), Ok(y), Ok(w), Ok(h)) = (
            fields[1].parse::<i16>(),
            fields[2].parse::<i16>(),
            fields[3].parse::<u16>(),
            fields[8].trim().parse::<u16>(),
        ) else {
            return Vec::new();
        };
        if w == 0 || h == 0 {
            continue;
        }
        out.push(Monitor {
            x,
            y,
            w,
            h,
            name: Some(fields[0].to_string()).filter(|n| !n.is_empty()),
        });
    }
    out
}

/// Reserve screen space for the bar.
///
/// A bar reserves space only when it touches that edge of the root screen.
/// A monitor bar in the middle of a tall virtual screen must not take space
/// from another screen's work area; NIRUWM reserves the per-monitor space.
#[allow(clippy::too_many_arguments)]
fn set_strut(
    c: &RustConnection,
    win: Window,
    atoms: &HashMap<&'static str, Atom>,
    height: u16,
    width: u16,
    x: i16,
    edge: Edge,
    reserve: bool,
) -> Result<()> {
    let start = x.max(0) as u32;
    let end = start + u32::from(width.saturating_sub(1));
    let (top, bottom, top_start, top_end, bottom_start, bottom_end) = if reserve {
        match edge {
            Edge::Top => (u32::from(height), 0, start, end, 0, 0),
            Edge::Bottom => (0, u32::from(height), 0, 0, start, end),
        }
    } else {
        (0, 0, 0, 0, 0, 0)
    };
    c.change_property32(
        PropMode::REPLACE,
        win,
        atoms["_NET_WM_STRUT_PARTIAL"],
        AtomEnum::CARDINAL,
        &[
            0,
            0,
            top,
            bottom,
            0,
            0,
            0,
            0,
            top_start,
            top_end,
            bottom_start,
            bottom_end,
        ],
    )?;
    c.change_property32(
        PropMode::REPLACE,
        win,
        atoms["_NET_WM_STRUT"],
        AtomEnum::CARDINAL,
        &[0, 0, top, bottom],
    )?;
    Ok(())
}

/// Pick the icon set the font can actually draw, per glyph: Nirufont, then
/// the old Font Awesome / Nerd Font glyph, then plain words.
fn choose_icons(renderer: &render::Renderer, want_icons: bool) -> status::Icons {
    crate::nf::set_enabled(want_icons);
    if !want_icons {
        return status::Icons::plain();
    }
    status::Icons::choose(|g| g.chars().all(|ch| renderer.has_glyph(ch)))
}

/// Tell a running bar that the shared config changed.
/// Whether this `niructl` knows `config` (NIRUWM 0.25 and later).
fn niructl_has_config(niructl: &std::path::Path) -> bool {
    std::process::Command::new(niructl)
        .args(["config", "--help"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stderr).contains("niructl config history"))
        .unwrap_or(false)
}

/// `nirubar --modules ...`, `--settings` and `--set KEY VALUE`; the exit code.
fn arrange(args: &[String]) -> i32 {
    let fail = |e: &dyn std::fmt::Display, code: i32| {
        eprintln!("nirubar: {e}");
        code
    };
    let (text, modules) = match editor::read() {
        Ok(read) => read,
        Err(e) => return fail(&e, 1),
    };
    let rest = &args[1..];
    let new_text = match args[0].as_str() {
        "--modules" if rest.is_empty() => {
            for module in &modules {
                println!("{module}");
            }
            return 0;
        }
        "--modules" if rest.len() == 1 && rest[0] == "all" => {
            for line in editor::all_lines(&modules) {
                println!("{line}");
            }
            return 0;
        }
        "--modules" => {
            let change = match editor::parse_change(rest) {
                Ok(change) => change,
                Err(e) => return fail(&e, 2),
            };
            let list = match editor::apply(&modules, &change) {
                Ok(list) => list,
                Err(e) => return fail(&e, 1),
            };
            let follow = change == editor::Change::Default;
            editor::with_modules(&text, &list, follow)
        }
        "--settings" if rest.is_empty() => {
            match Config::from_text(&text) {
                Ok(config) => {
                    for line in editor::settings_lines(&config) {
                        println!("{line}");
                    }
                }
                Err(e) => return fail(&e, 1),
            }
            return 0;
        }
        "--set" if rest.len() == 2 => editor::with_setting(&text, &rest[0], &rest[1]),
        _ => return fail(&editor::USAGE, 2),
    };
    let new_text = match new_text {
        Ok(text) => text,
        Err(e) => return fail(&e, 1),
    };
    if new_text == text {
        return 0;
    }
    if let Err(e) = editor::write(&new_text) {
        return fail(&e, 1);
    }
    if !reload_session() {
        println!("Saved; no session is running, so the bar uses it at the next start.");
    }
    0
}

/// Apply a saved change: NIRUWM's reload when it runs (it places the bars
/// again for a new edge and keeps the old file in its settings history), else
/// the bars' own reload signal. False when neither reached a session.
fn reload_session() -> bool {
    let niructl = std::env::var("PATH")
        .unwrap_or_default()
        .split(':')
        .map(|d| std::path::Path::new(d).join("niructl"))
        .find(|p| p.is_file());
    if let Some(niructl) = niructl {
        let done = std::process::Command::new(niructl)
            .arg("reload")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if done {
            return true;
        }
    }
    signal_config_reload().is_ok()
}

fn signal_config_reload() -> Result<()> {
    let (c, s) = x11rb::connect(None)?;
    let root = c.setup().roots[s].root;
    let atom = c
        .intern_atom(false, nirux_ipc::prop::CONFIG_SERIAL.name.as_bytes())?
        .reply()?
        .atom;
    let current = c
        .get_property(false, root, atom, AtomEnum::CARDINAL, 0, 1)?
        .reply()?
        .value32()
        .and_then(|mut values| values.next())
        .unwrap_or(0);
    let serial = current.wrapping_add(1).max(1);
    c.change_property32(PropMode::REPLACE, root, atom, AtomEnum::CARDINAL, &[serial])?;
    c.flush()?;
    Ok(())
}

/// No markers or links: every panel except the calendar.
const DECOR_NONE: popup::Decor = popup::Decor {
    marks: Vec::new(),
    bullets: Vec::new(),
    links: Vec::new(),
};

/// NIRUWM's automatic meeting mode reads who captures the microphone and
/// the cameras from the bar's PipeWire reader (`_NIRUBAR_AUDIO`); it is on
/// unless `[modes.auto_meeting] enabled = false`.
fn auto_meeting_wanted(cfg: &Config) -> bool {
    cfg.modes
        .get("auto_meeting")
        .and_then(|t| t.get("enabled"))
        .and_then(toml::Value::as_bool)
        .unwrap_or(true)
}

fn main() {
    nirukit::app::init("nirubar");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = args.first().map(String::as_str).unwrap_or_default();
    if arg == "--version" {
        println!("NIRUBAR {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if arg == "--reset-config" {
        if args.len() != 1 {
            eprintln!("Usage: nirubar --reset-config");
            std::process::exit(2);
        }
        // NIRUWM's reset takes the [bar] of the shipped template with its
        // comments, keeps the old file in the history and reloads the
        // session. Without NIRUWM the bar writes its own defaults.
        let niructl = std::env::var("PATH")
            .unwrap_or_default()
            .split(':')
            .map(|d| std::path::Path::new(d).join("niructl"))
            .find(|p| p.is_file());
        if let Some(niructl) = niructl {
            let delegated = std::process::Command::new(&niructl)
                .args(["config", "reset", "bar", "--yes"])
                .status();
            match delegated {
                Ok(status) if status.success() => return,
                // An older NIRUWM has no `config` command: fall through.
                Ok(status) if status.code() == Some(1) && !niructl_has_config(&niructl) => {}
                Ok(status) => std::process::exit(status.code().unwrap_or(1)),
                Err(_) => {}
            }
        }
        match config::reset_bar() {
            Ok((path, backup)) => {
                if let Some(backup) = backup {
                    println!("The old file is kept as {}", backup.display());
                }
                println!("Reset [bar] in {}.", path.display());
                match signal_config_reload() {
                    Ok(()) => println!("The bars reloaded."),
                    Err(_) => println!("No session is running; the bar uses it at the next start."),
                }
                return;
            }
            Err(e) => {
                eprintln!("nirubar: {e}");
                std::process::exit(1)
            }
        }
    }
    if arg == "--workspaces" {
        std::process::exit(wsview::cli(&args[1..]));
    }
    if arg == "--toggle-title" {
        if args.len() != 1 {
            eprintln!("Usage: nirubar --toggle-title");
            std::process::exit(2);
        }
        match config::toggle_title() {
            Ok(enabled) => {
                if let Err(e) = signal_config_reload() {
                    eprintln!("nirubar: title saved, but reload signal failed: {e}");
                }
                println!("window title {}", if enabled { "on" } else { "off" });
                return;
            }
            Err(e) => {
                eprintln!("nirubar: {e}");
                std::process::exit(1)
            }
        }
    }
    if arg == "--menu" {
        std::process::exit(menus::cli::main(&args[1..]));
    }
    if arg == "--drives" {
        std::process::exit(drives::cli(&args[1..]));
    }
    // "Check now" in the updates panel: ask the package manager and write
    // the answer every bar reads.
    if arg == "--check-updates" {
        std::process::exit(if updates::refresh_now() { 0 } else { 1 });
    }
    if arg == "--timer" {
        std::process::exit(timer::cli(&args[1..]));
    }
    if arg == "--modules" || arg == "--set" || arg == "--settings" {
        std::process::exit(arrange(&args));
    }
    if arg == "--check-config" {
        match Config::load().and_then(|c| Theme::load(&c.theme).map(|t| (c, t))) {
            Ok((c, t)) => {
                println!("Configuration OK · {}", t.name);
                for line in popup_timeout::check_lines(c.bar.popup_timeout_seconds) {
                    println!("{line}");
                }
                for line in calendar::check_lines() {
                    println!("{line}");
                }
                for line in timer::check_lines() {
                    println!("{line}");
                }
                return;
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1)
            }
        }
    }
    let monitor = match parse_monitor(&args) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("nirubar: {e}");
            std::process::exit(2)
        }
    };
    let edge = match parse_position(&args) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("nirubar: {e}");
            std::process::exit(2)
        }
    };
    let all = args.iter().any(|a| a == "--all-monitors");
    if all && monitor.is_some() {
        eprintln!("nirubar: --all-monitors and --monitor exclude each other");
        std::process::exit(2)
    }
    if monitor.is_none() && !all && !args.is_empty() && !args.iter().any(|a| a == "--position") {
        eprintln!("Usage: nirubar [--version|--check-config|--reset-config|--toggle-title|--modules ...|--settings|--set KEY VALUE|--timer ...|--drives ...] [--all-monitors | --monitor X,Y,W[,H,NAME]] [--position top|bottom]");
        std::process::exit(2)
    }
    let placement = if all {
        Placement::All
    } else {
        Placement::Monitor(monitor)
    };
    if let Err(e) = Bar::new(placement, edge).and_then(|mut b| b.run()) {
        eprintln!("nirubar: {e}");
        std::process::exit(1)
    }
}

#[cfg(test)]
mod alert_tests {
    use super::alert_pixel;

    #[test]
    fn alert_red_follows_the_background() {
        assert_eq!(alert_pixel(0x0f0f10), 0xeb5757);
        assert_eq!(alert_pixel(0xf3ece0), 0xc42b2b);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_meeting_reader_runs_unless_auto_meeting_is_off() {
        let on: crate::Config = toml::from_str("[bar]\nmodules = [\"clock\"]\n").unwrap();
        assert!(crate::auto_meeting_wanted(&on));
        let off: crate::Config = toml::from_str(
            "[modes.auto_meeting]\nenabled = false\nstart_seconds = 3\napps = [\"teams\"]\n",
        )
        .expect("[modes.auto_meeting] belongs to NIRUWM and must not stop the bar");
        assert!(!crate::auto_meeting_wanted(&off));
    }

    #[test]
    fn title_is_limited_including_the_ellipsis() {
        assert_eq!(super::truncate_title("short", 20), "short");
        assert_eq!(
            super::truncate_title("12345678901234567890", 20),
            "12345678901234567890"
        );
        assert_eq!(
            super::truncate_title("123456789012345678901", 20),
            "1234567890123456789…"
        );
        assert_eq!(super::truncate_title("abc", 1), "…");
    }

    #[test]
    fn the_tray_follows_the_primary_monitor() {
        assert!(super::tray_belongs_here(Some("DP-4"), Some("DP-4")));
        assert!(!super::tray_belongs_here(Some("DP-5"), Some("DP-4")));
        assert!(super::tray_belongs_here(None, Some("DP-4")));
        assert!(super::tray_belongs_here(Some("DP-4"), None));
    }

    #[test]
    fn a_monitor_bar_ignores_global_root_resizes() {
        let monitor = Some(super::Monitor {
            x: 0,
            y: 0,
            w: 2560,
            h: 1440,
            name: None,
        });
        assert!(!super::follows_root_width(&monitor, 2560, 5120));
        // The drawing surface is as wide as the widest window.
        assert_eq!(super::surface_width(&[1920]), 1920);
        assert_eq!(super::surface_width(&[3440]), 3440);
        assert_eq!(super::surface_width(&[1920, 3440]), 3440);
        assert_eq!(super::surface_width(&[]), 1);
        assert!(!super::follows_root_width(&monitor, 2560, 2560));
        assert!(super::follows_root_width(&None, 2560, 5120));
        assert!(!super::follows_root_width(&None, 2560, 2560));
    }

    #[test]
    fn monitor_argument_sets_the_geometry() {
        let args = vec!["--monitor".to_string(), "10,20,800".to_string()];
        let m = super::parse_monitor(&args).unwrap().unwrap();
        assert_eq!((m.x, m.y, m.w), (10, 20, 800));
    }

    #[test]
    fn monitor_argument_accepts_an_output_name() {
        let args = vec!["--monitor".to_string(), "10,20,800,eDP-1".to_string()];
        let m = super::parse_monitor(&args).unwrap().unwrap();
        assert_eq!(m.name.as_deref(), Some("eDP-1"));
        assert_eq!(m.key(), "eDP-1");
    }

    #[test]
    fn monitor_layout_selects_the_bar_output() {
        let text = "left\t0\t0\t800\t0\t3\t1\nright\t800\t0\t800\t3\t2\t0\n";
        let left = Some(super::Monitor {
            x: 0,
            y: 0,
            w: 800,
            h: 600,
            name: Some("left".into()),
        });
        let right = Some(super::Monitor {
            x: 800,
            y: 0,
            w: 800,
            h: 600,
            name: Some("right".into()),
        });
        assert_eq!(
            super::parse_monitor_layout(text, &left),
            Some(super::MonitorLayout {
                offset: 0,
                count: 3,
                active: 1,
                layout: None,
            })
        );
        assert_eq!(
            super::parse_monitor_layout(text, &right),
            Some(super::MonitorLayout {
                offset: 3,
                count: 2,
                active: 0,
                layout: None,
            })
        );
        assert_eq!(super::parse_monitor_layout(text, &None), None);
    }

    /// With two screens the bars must not share one layout. A newer manager
    /// adds the layout of the screen's own workspace as the eighth field.
    #[test]
    fn each_screen_reports_its_own_workspace_layout() {
        let text = "left\t0\t0\t800\t0\t3\t1\ttile\nright\t800\t0\t800\t3\t2\t0\tmonocle\n";
        let left = Some(super::Monitor {
            x: 0,
            y: 0,
            w: 800,
            h: 600,
            name: Some("left".into()),
        });
        let right = Some(super::Monitor {
            x: 800,
            y: 0,
            w: 800,
            h: 600,
            name: Some("right".into()),
        });
        assert_eq!(
            super::parse_monitor_layout(text, &left).and_then(|l| l.layout),
            Some("tile".to_string())
        );
        assert_eq!(
            super::parse_monitor_layout(text, &right).and_then(|l| l.layout),
            Some("monocle".to_string())
        );
    }

    #[test]
    fn monitor_argument_accepts_height_and_name() {
        let args = vec![
            "--monitor".to_string(),
            "10,20,800,600,eDP-1".to_string(),
            "--position".to_string(),
            "bottom".to_string(),
        ];
        let m = super::parse_monitor(&args).unwrap().unwrap();
        assert_eq!((m.x, m.y, m.w, m.h), (10, 20, 800, 600));
        assert_eq!(m.name.as_deref(), Some("eDP-1"));
        assert!(super::parse_position(&args).unwrap().bottom());
    }

    #[test]
    fn monitor_argument_needs_three_numbers() {
        let args = vec!["--monitor".to_string(), "10,20".to_string()];
        assert!(super::parse_monitor(&args).is_err());
    }

    #[test]
    fn no_arguments_means_the_default_geometry() {
        assert!(super::parse_monitor(&[]).unwrap().is_none());
    }

    #[test]
    fn clock_follows_the_configured_formats() {
        use crate::config::Bar;
        use crate::module::Module;
        let bar = Bar {
            date_format: "%d/%m".into(),
            time_format: "%H.%M".into(),
            ..Default::default()
        };
        let mut c = crate::module::Clock::new(&bar);
        let text = c.render();
        assert_eq!(
            text,
            format!(
                "{}  {}",
                chrono::Local::now().format("%d/%m"),
                chrono::Local::now().format("%H.%M")
            )
        );
    }
}
