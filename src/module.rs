//! Modules: the pieces the bar can show.
//!
//! Each module is independent and can be switched on or off in the config.
//! A module produces text (and optionally a popup with more detail) and knows
//! its own width, so adding one later does not touch the layout code.

use crate::{ambient, av, config, status, tailscale, updates, weather};
use chrono::Datelike;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Where a module sits on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Reserved for modules that belong next to the workspaces.
    #[allow(dead_code)]
    Left,
    Right,
}

/// A non-reading input on a module. Left click still opens the information
/// panel; these are the deliberate controls that can change playback or audio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Right,
    Middle,
    ScrollUp,
    ScrollDown,
}

/// Text colour for a module: the theme foreground, its accent, or a red that
/// reads on light and dark themes alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    Normal,
    Accent,
    Alert,
}

/// A command requested by a module after an explicit input.
pub struct Control {
    /// Coalescing key: the same control cannot run twice concurrently.
    pub key: String,
    /// Program and arguments, or None when the provider is unavailable.
    pub command: Option<(String, Vec<String>)>,
    /// Open/focus-style views are tracked without the short helper timeout.
    pub long_lived: bool,
}

impl Control {
    pub(crate) fn run(key: &str, command: Option<(String, Vec<String>)>) -> Self {
        Self {
            key: key.into(),
            command,
            long_lived: false,
        }
    }

    pub(crate) fn ui(key: &str, command: Option<(String, Vec<String>)>) -> Self {
        Self {
            key: key.into(),
            command,
            long_lived: true,
        }
    }
}

/// One row in a module's panel that does something when clicked (or chosen
/// with the arrow keys and Return).
pub struct Action {
    pub label: String,
    /// None: a row that cannot be used now (shown dimmed).
    pub control: Option<Control>,
    /// Keep the panel open and show it again once the change has landed
    /// (mute, a level, a device): the panel shows the new state.
    pub stay: bool,
    /// How the row is drawn: an ordinary row, a section header or a
    /// separator (see `crate::menu`).
    pub style: crate::popup::RowStyle,
}

impl Default for Action {
    fn default() -> Self {
        Self {
            label: String::new(),
            control: None,
            stay: false,
            style: crate::popup::RowStyle::Normal,
        }
    }
}

impl Action {
    pub(crate) fn run(label: impl Into<String>, key: &str, program: &str, args: &[&str]) -> Self {
        Self {
            label: label.into(),
            control: Some(Control::run(key, Some(command(program, args)))),
            ..Self::default()
        }
    }

    pub(crate) fn ui(label: impl Into<String>, key: &str, program: &str, args: &[&str]) -> Self {
        Self {
            label: label.into(),
            control: Some(Control::ui(key, Some(command(program, args)))),
            ..Self::default()
        }
    }

    /// Run, then show the panel again with the new state.
    pub(crate) fn toggle(
        label: impl Into<String>,
        key: &str,
        program: &str,
        args: &[&str],
    ) -> Self {
        Self {
            stay: true,
            ..Self::run(label, key, program, args)
        }
    }

    pub(crate) fn from_control(label: impl Into<String>, control: Option<Control>) -> Self {
        let control = control.filter(|c| c.command.is_some());
        Self {
            label: label.into(),
            control,
            ..Self::default()
        }
    }
}

fn command(program: &str, args: &[&str]) -> (String, Vec<String>) {
    (
        program.to_string(),
        args.iter().map(|a| (*a).to_string()).collect(),
    )
}

/// What a key in a module's panel did.
pub enum PanelKey {
    /// Not for the module: the panel handles it (arrows, Return, Escape).
    Ignored,
    /// The panel's content changed: show it again.
    Refresh,
    /// Run this, then show the panel again.
    Run(Control),
}

/// A chosen item in a list of actions: a filled mark for the current one.
pub(crate) fn chosen(on: bool, label: &str) -> String {
    format!("{} {label}", if on { "●" } else { "○" })
}

/// When a module's text has to be rendered again without an event.
///
/// The bar sleeps until the earliest of these (or an event: X, a source
/// thread, a watched file, a device or network change). Every module that
/// says anything other than `EverySecond` has made sure that each change of
/// its text either wakes the bar or happens at a time it names here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refresh {
    /// Once a second: the module reads its state when it renders (the
    /// default, and the behaviour of every module before 0.38).
    EverySecond,
    /// At the next wall-clock minute. Every module on this cadence (and the
    /// clock) shares one wake-up a minute.
    Minute,
    /// At this instant, unless something wakes the bar earlier.
    At(Instant),
    /// Only when woken: its source thread or [`Module::watches`] report a
    /// change.
    OnChange,
}

impl Refresh {
    /// The instant this asks for, given the last full render and now.
    pub fn due(self, rendered: Instant, now: Instant) -> Option<Instant> {
        match self {
            Refresh::EverySecond => Some(rendered + Duration::from_secs(1)),
            Refresh::Minute => Some(now + until_next_minute()),
            Refresh::At(at) => Some(at),
            Refresh::OnChange => None,
        }
    }
}

/// Time to the next wall-clock minute (plus a few milliseconds, so the
/// clock reads the new minute when it renders).
pub fn until_next_minute() -> Duration {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let into = Duration::from_millis((now.as_millis() % 60_000) as u64);
    Duration::from_secs(60).saturating_sub(into) + Duration::from_millis(5)
}

/// Whether a strftime/chrono format shows seconds (or finer), so the clock
/// must be rendered every second: `%S`, `%T`, `%X`, `%r`, `%c`, `%s`, `%+`,
/// `%f` and its `%.3f`-style forms.
pub fn format_shows_seconds(format: &str) -> bool {
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            continue;
        }
        // Padding flags, widths, `.` and `:` modifiers come before the
        // specifier itself.
        for spec in chars.by_ref() {
            if matches!(spec, '-' | '_' | '0'..='9' | '^' | '#' | '.' | ':') {
                continue;
            }
            if matches!(spec, 'S' | 'T' | 'X' | 'r' | 'c' | 's' | '+' | 'f') {
                return true;
            }
            break;
        }
    }
    false
}

/// One piece of the bar.
pub trait Module {
    /// Stable name used in the config.
    #[allow(dead_code)] // used by tests and for future modules
    fn name(&self) -> &'static str;
    /// Which side of the bar it belongs to.
    fn side(&self) -> Side;
    /// Current text, or an empty string when it has nothing to show.
    fn render(&mut self) -> String;
    /// Title and body for the click popup, or `None` when it has no popup.
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        None
    }
    /// The popup with optional markers and links (the calendar's events).
    fn popup_decorated(
        &mut self,
        _palette: &crate::calendar::Palette,
    ) -> Option<(String, Vec<String>, crate::popup::Decor)> {
        self.popup()
            .map(|(title, lines)| (title, lines, crate::popup::Decor::default()))
    }
    /// Whether its text changes without anything happening in the session.
    ///
    /// Only the media title does: it moves while it plays. The bar repaints on
    /// a timer for these modules, and stays idle for every other one.
    fn scrolling(&self) -> bool {
        false
    }
    /// How far the module's own progress is, 0..=1, when it shows one.
    fn progress(&self) -> Option<f32> {
        None
    }
    /// Shapes this module draws in place of its mark, when it has one.
    ///
    /// `None` means "the text is complete, draw it as it is".
    fn mark(&self) -> Option<av::MediaIcons> {
        None
    }
    /// Re-read files the module was built from when they changed (the
    /// calendar feeds). Called every few seconds, never per frame. Returns
    /// true when something was re-read and the bar should repaint.
    fn check_files(&mut self) -> bool {
        false
    }
    /// Navigate an open panel, e.g. the calendar. Return true when the panel
    /// content changed and should be reopened.
    fn popup_navigate(&mut self, _delta: i32) -> bool {
        false
    }
    /// Convert an explicit non-left input into a bounded helper command.
    /// Reading a panel never reaches this method.
    fn control(&mut self, _input: Input) -> Option<Control> {
        None
    }
    /// The colour of the module's text.
    fn tint(&self) -> Tint {
        Tint::Normal
    }
    /// The existing control view this module can open, if it has one.
    ///
    /// Reading a panel stays side-effect free; Return or a click on the
    /// footer uses this explicit action instead of pretending informational
    /// text is a button.
    fn controls(&self) -> Option<Control> {
        None
    }
    /// Called after `controls` started its command (a click, Return or the
    /// panel footer), so the module can look again sooner.
    fn controlled(&mut self) {}
    /// True once when a background probe for the panel's rows (a Wi-Fi
    /// scan, `du`) brought something new: the bar draws the open panel again.
    fn menu_changed(&mut self) -> bool {
        false
    }
    /// A left click runs `controls` directly, and a right click opens the
    /// panel instead.
    fn panel_on_right(&self) -> bool {
        false
    }
    /// A right click opens the panel because the module has nothing better
    /// to do with it right now (the layout module without NIRULAYOUT).
    fn right_opens_panel(&self) -> bool {
        false
    }
    /// What the panel offers to do, shown under its information. The bar
    /// adds the module's `controls` view as a last row by itself.
    fn actions(&mut self) -> Vec<Action> {
        Vec::new()
    }
    /// A key pressed in the module's open panel (X keycode). The timer reads
    /// typed minutes this way.
    fn panel_key(&mut self, _keycode: u8) -> PanelKey {
        PanelKey::Ignored
    }
    /// A scroll step of `delta` units (several wheel clicks while the last
    /// command still ran, added up instead of dropped).
    fn step(&mut self, _delta: i32) -> Option<Control> {
        None
    }
    /// When the text has to be rendered again without an event (see
    /// [`Refresh`]). Asked after each full render.
    fn refresh(&self) -> Refresh {
        Refresh::EverySecond
    }
    /// The files, device events and network changes that can change the
    /// text. Asked once when the bar starts or reloads. When the bar cannot
    /// watch one of them, the module is rendered every second instead.
    fn watches(&self) -> Vec<crate::watch::Watch> {
        Vec::new()
    }
    /// Something in [`Module::watches`] changed (any module's): a sampler
    /// can look again now.
    fn woken(&mut self) {}
    /// A contextual module (`[bar.contextual]`) is shown while it has text;
    /// this can narrow that (media: only while something plays). None
    /// lets the text decide.
    fn relevant(&self) -> Option<bool> {
        None
    }
}

/// `$XDG_STATE_HOME/<rest>` (default `~/.local/state/<rest>`).
pub(crate) fn state_dir(rest: &str) -> std::path::PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".local/state")
        })
        .join(rest)
}

/// `$XDG_CONFIG_HOME` (default `~/.config`).
pub(crate) fn config_home() -> std::path::PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        })
}

/// `$XDG_CACHE_HOME/<rest>` (default `~/.cache/<rest>`).
pub(crate) fn cache_dir(rest: &str) -> std::path::PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache")
        })
        .join(rest)
}

/// A workspace cell. Kept separate from the text modules because the bar draws
/// each cell as a block.
pub struct Workspaces {
    pub names: Vec<String>,
    /// Active workspace local to this monitor.
    pub active: u32,
    pub occupied: Vec<bool>,
    /// A window on the workspace asked for attention (`_NIRUWM_URGENT`).
    pub urgent: Vec<bool>,
    /// A scratchpad (or a dialog of one) asked for attention.
    pub scratch_urgent: bool,
    /// The theme's attention colour, looked up while something is urgent.
    pub urgent_colour: u32,
    /// First global EWMH desktop owned by this monitor.
    pub offset: u32,
    /// The `retro` style's transition of the active workspace.
    pub anim: crate::retro_ws::Anim,
}

impl Workspaces {
    pub fn new(cfg: &config::Bar) -> Self {
        let mut names = cfg.effective_tags();
        // Standalone use keeps ten cells; a running WM replaces both names and
        // count from `_NIRUWM_MONITORS`.
        while names.len() < 10 {
            names.push((names.len() + 1).to_string());
        }
        for (i, n) in names.iter_mut().enumerate() {
            if n.is_empty() {
                *n = (i + 1).to_string();
            }
        }
        let occupied = vec![false; names.len()];
        let urgent = vec![false; names.len()];
        Self {
            names,
            active: 0,
            occupied,
            urgent,
            scratch_urgent: false,
            urgent_colour: 0,
            offset: 0,
            anim: Default::default(),
        }
    }

    /// Apply the WM's monitor-local state. Names are optional so a standalone
    /// bar without a WM keeps its configured labels.
    pub fn update(
        &mut self,
        offset: u32,
        active: u32,
        names: Option<Vec<String>>,
        occupied: Vec<bool>,
    ) {
        self.offset = offset;
        if let Some(names) = names {
            if !names.is_empty() {
                self.names = names;
            }
        }
        let count = self.names.len();
        self.active = active.min(count.saturating_sub(1) as u32);
        self.occupied.clear();
        self.occupied.extend(occupied);
        self.occupied.resize(count, false);
        self.urgent.resize(count, false);
    }

    /// Mark the cells that hold a window asking for attention. `desktops`
    /// are the global `_NET_WM_DESKTOP` values of those windows; 0xFFFFFFFF
    /// is a scratchpad, which belongs to no cell.
    pub fn set_urgent(&mut self, desktops: &[u32]) {
        let count = self.names.len();
        self.urgent = vec![false; count];
        self.scratch_urgent = false;
        for &d in desktops {
            if d == 0xFFFF_FFFF {
                self.scratch_urgent = true;
            } else if d >= self.offset && d < self.offset + count as u32 {
                self.urgent[(d - self.offset) as usize] = true;
            }
        }
    }
}

/// The screen a bar draws on, as the window manager named it.
///
/// A workspace cell or a clock looks the same on every screen; the display
/// module does not, because it says which of the two screens this bar is.
#[derive(Clone, Debug, Default)]
pub struct Screen {
    /// The RandR output name, when the window manager passed one.
    pub name: Option<String>,
}

pub struct Clock {
    pub format_date: String,
    pub format_time: String,
    pub show: Show,
    calendar_year: i32,
    calendar_month: u32,
    /// Events from configured ICS feeds, re-read when their files change.
    events: crate::calendar::Watch,
    /// The configured browser, for a reminder's "open calendar" action.
    browser: Vec<String>,
    /// The format shows seconds: render every second.
    seconds: bool,
    /// The last render, for the calendar's 20-second reminder cadence.
    rendered: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    DateAndTime,
    Date,
    Time,
}

impl Clock {
    pub fn new(cfg: &config::Bar) -> Self {
        let now = chrono::Local::now();
        Self {
            format_date: cfg.date_format.clone(),
            format_time: cfg.time_format.clone(),
            calendar_year: now.year(),
            calendar_month: now.month(),
            events: crate::calendar::Watch::load(),
            browser: Vec::new(),
            seconds: (cfg.show_time && format_shows_seconds(&cfg.time_format))
                || (cfg.show_date && format_shows_seconds(&cfg.date_format)),
            rendered: Instant::now(),
            show: match (cfg.show_date, cfg.show_time) {
                (true, true) => Show::DateAndTime,
                (true, false) => Show::Date,
                (false, true) => Show::Time,
                (false, false) => Show::Time,
            },
        }
    }
}

impl Clock {
    /// The browser a reminder's "open calendar" action uses (`browser` in
    /// the shared config; empty means `xdg-open`).
    pub fn with_browser(mut self, browser: &[String]) -> Self {
        self.browser = browser.to_vec();
        self
    }
}

impl Module for Clock {
    fn name(&self) -> &'static str {
        "clock"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        self.rendered = Instant::now();
        let now = chrono::Local::now();
        let d = now.format(&self.format_date).to_string();
        let t = now.format(&self.format_time).to_string();
        let clock = match self.show {
            Show::DateAndTime => format!("{d}  {t}"),
            Show::Date => d,
            Show::Time => t,
        };
        let Some(events) = self.events.calendar() else {
            return clock;
        };
        events.tick();
        events.remind(&self.browser);
        if !events.show_in_bar() {
            return clock;
        }
        match events.bar_text() {
            next if next.is_empty() => clock,
            next => format!("{next}  ·  {clock}"),
        }
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        Some(crate::popup::calendar_for(
            self.calendar_year,
            self.calendar_month,
            &self.format_date,
        ))
    }
    fn popup_decorated(
        &mut self,
        palette: &crate::calendar::Palette,
    ) -> Option<(String, Vec<String>, crate::popup::Decor)> {
        let (title, mut lines) = self.popup()?;
        let mut decor = crate::popup::Decor::default();
        if let Some(events) = self.events.calendar() {
            events.tick();
            events.decorate(
                self.calendar_year,
                self.calendar_month,
                &mut lines,
                &mut decor,
                palette,
            );
        }
        Some((title, lines, decor))
    }
    fn check_files(&mut self) -> bool {
        self.events.check_files()
    }
    fn refresh(&self) -> Refresh {
        if self.seconds {
            return Refresh::EverySecond;
        }
        // Calendars: reminders are looked for every 20 seconds, as before.
        if self.events.configured() {
            let reminders = self.rendered + Duration::from_secs(20);
            let minute = Instant::now() + until_next_minute();
            return Refresh::At(reminders.min(minute));
        }
        Refresh::Minute
    }
    fn watches(&self) -> Vec<crate::watch::Watch> {
        // calendars.toml and config.toml: added, edited or chmod-ed.
        vec![crate::watch::Watch::Folder(crate::calendar::config_base())]
    }
    fn popup_navigate(&mut self, delta: i32) -> bool {
        let mut year = self.calendar_year;
        let mut month = self.calendar_month as i32 + delta;
        while month < 1 {
            month += 12;
            year -= 1;
        }
        while month > 12 {
            month -= 12;
            year += 1;
        }
        self.calendar_year = year;
        self.calendar_month = month as u32;
        true
    }
    fn actions(&mut self) -> Vec<Action> {
        let state = crate::timer::load(&crate::timer::Settings::load());
        crate::menus::extra::clock(&state.run, crate::menus::present("nirulauncher"))
    }
}

pub struct Battery {
    pub icons: status::Icons,
    pub low: bool,
}

/// At or below this, discharging, the battery turns red and says so once.
pub(crate) const BATTERY_LOW: u8 = 15;
pub(crate) const BATTERY_CRITICAL: u8 = 7;

/// One notice per discharge, whichever bar sees it first: a marker file in
/// the runtime folder, removed when the battery charges again.
fn battery_notice(percent: u8, charging: bool) {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let uid = unsafe { libc::getuid() };
    for (level, urgency, text) in [
        (
            BATTERY_LOW,
            "normal",
            "Battery low: plug in the charger soon.",
        ),
        (
            BATTERY_CRITICAL,
            "critical",
            "Battery almost empty: plug in the charger now.",
        ),
    ] {
        let marker = dir.join(format!("nirubar-battery-{level}-{uid}"));
        if charging || percent > level + 5 {
            let _ = std::fs::remove_file(&marker);
        } else if percent <= level
            && !cfg!(test)
            && std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&marker)
                .is_ok()
        {
            if let Ok(mut child) = std::process::Command::new("notify-send")
                .args([
                    "-a",
                    "NIRUX",
                    "-u",
                    urgency,
                    &format!("Battery {percent}%"),
                    text,
                ])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                std::thread::spawn(move || child.wait());
            }
        }
    }
}

impl Module for Battery {
    fn name(&self) -> &'static str {
        "battery"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // Plugging in or out is a uevent; the charge itself is read at each
        // minute (some batteries report every percent, many do not).
        Refresh::Minute
    }
    fn watches(&self) -> Vec<crate::watch::Watch> {
        vec![crate::watch::Watch::Uevent("power_supply")]
    }
    fn render(&mut self) -> String {
        match status::battery() {
            Some(b) => {
                self.low = !b.charging && b.percent <= BATTERY_LOW;
                battery_notice(b.percent, b.charging);
                status::battery_text(&b, &self.icons)
            }
            None => {
                self.low = false;
                String::new()
            }
        }
    }
    fn tint(&self) -> Tint {
        if self.low {
            Tint::Alert
        } else {
            Tint::Normal
        }
    }
    fn actions(&mut self) -> Vec<Action> {
        if status::battery().is_none() {
            return Vec::new();
        }
        vec![Action::ui(
            crate::menus::label(crate::nf::POWER_BALANCED, "Power profile…"),
            "powerprofile-selector",
            "nirulauncher",
            &["--power"],
        )]
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        // Always open. A machine without a battery explains that instead of
        // ignoring the click.
        match status::battery() {
            Some(b) => {
                let mut lines = status::battery_detail(&b);
                if let Some(health) = status::battery_health() {
                    lines.extend(status::health_detail(&health));
                }
                Some(("Battery".into(), lines))
            }
            None => Some((
                "Battery".into(),
                vec!["no battery in this machine".to_string()],
            )),
        }
    }
}

/// Current NIRUWM layout: from NIRUWM's event stream when it has one, else
/// from the root properties (`_NIRUWM_MONITORS`, `_NIRUWM_LAYOUT`).
///
/// Left click opens the quick list (`niructl layouts --json`), the wheel
/// cycles layouts, right click opens NIRULAYOUT (or the quick list when it
/// is not installed).
/// The classic layout glyph (Font Awesome 4 th-large) and mode glyph (clock):
/// present in every Nerd Font and in plain Font Awesome 4.
pub const LAYOUT_GLYPH: &str = "\u{f009}";
pub const MODE_GLYPH: &str = "\u{f017}";

/// `[bar] layout_icon = "per-layout"`: the layout module shows each
/// layout's own glyph. Set once from the config in `build`.
static PER_LAYOUT_ICONS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_layout_icon_style(style: &str) {
    PER_LAYOUT_ICONS.store(style == "per-layout", std::sync::atomic::Ordering::Relaxed);
}

/// The layout module's icon. Classic: the configured layout icon (one
/// stable glyph, or the word with plain icons). Per-layout: the layout's
/// own glyph, or the classic one where no font has it.
pub fn layout_module_icon(classic: &str, own: Option<&str>, per_layout: bool) -> String {
    let plain = classic == "layout";
    match own.filter(|_| per_layout && !plain) {
        Some(own) => crate::render::icon_or(own, classic),
        None if plain => classic.to_string(),
        None => crate::render::icon_or(classic, ""),
    }
}

pub struct LayoutMode {
    icons: status::Icons,
    value: Arc<Mutex<String>>,
    screen: Screen,
}

/// Width presets for the Scroll layout's columns.
pub const SCROLL_WIDTHS: [&str; 4] = ["1/3", "1/2", "2/3", "full"];

impl LayoutMode {
    /// The layout name and, for Scroll, its column width.
    fn state(&self) -> (String, Option<String>) {
        let streamed = crate::wmstate::shared()
            .lock()
            .ok()
            .and_then(|s| s.layout_for(self.screen.name.as_deref()).cloned());
        if let Some(l) = streamed.filter(|l| !l.layout.is_empty()) {
            return (l.layout, l.column_width);
        }
        let text = self
            .value
            .lock()
            .map(|v| v.trim().to_string())
            .unwrap_or_default();
        (text, None)
    }

    fn current(&self) -> String {
        self.state().0
    }
}

/// The layout module's text: icon, name, Scroll's column width, and a
/// binding mode when one is on.
pub fn layout_text(icon: &str, name: &str, width: Option<&str>, binding: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    let mut text = format!("{icon} {name}");
    if let Some(width) = width.filter(|w| !w.is_empty()) {
        text.push(' ');
        text.push_str(width);
    }
    if !binding.is_empty() {
        text.push_str(&format!(" [{binding}]"));
    }
    text
}

/// A layout's icon in a panel: Nirufont's by the layout's name, else the
/// glyph NIRUWM lists, else the classic layout glyph.
fn layout_entry_icon(l: &crate::wmstate::LayoutEntry) -> String {
    crate::nf::layout(&l.name, None)
        .and_then(crate::nf::usable)
        .map(String::from)
        .unwrap_or_else(|| crate::render::icon_or(&l.icon, LAYOUT_GLYPH))
}

/// The quick list's rows: every layout (icon, label, key; the current one
/// marked), then Scroll's column controls when Scroll is on.
pub fn layout_rows(
    list: &[crate::wmstate::LayoutEntry],
    current: &str,
    width: Option<&str>,
) -> Vec<(String, Vec<String>)> {
    let label_width = list
        .iter()
        .map(|l| l.label.chars().count())
        .max()
        .unwrap_or(0);
    let mut rows: Vec<(String, Vec<String>)> = list
        .iter()
        .map(|l| {
            let on = current == l.name || current.split_whitespace().next() == Some(&l.name);
            let label = if l.label.is_empty() {
                &l.name
            } else {
                &l.label
            };
            let pad = label_width.saturating_sub(label.chars().count());
            let icon = layout_entry_icon(l);
            let text = format!("{icon} {label}{}  {}", " ".repeat(pad), l.key);
            (
                chosen(on, text.trim_end()),
                vec!["layout".into(), "set".into(), l.name.clone()],
            )
        })
        .collect();
    if current.starts_with("scroll") {
        for w in SCROLL_WIDTHS {
            let label = if w == "full" {
                "Column width: full".to_string()
            } else {
                format!("Column width: {w}")
            };
            let label = match crate::nf::layout("scroll", Some(w)).and_then(crate::nf::usable) {
                Some(icon) => format!("{icon} {label}"),
                None => label,
            };
            rows.push((
                chosen(width == Some(w), &label),
                vec!["layout".into(), "scroll".into(), "width".into(), w.into()],
            ));
        }
        rows.push((
            "One column".into(),
            vec!["layout".into(), "columns".into(), "1".into()],
        ));
        rows.push((
            "Two columns".into(),
            vec!["layout".into(), "columns".into(), "2".into()],
        ));
    }
    rows
}

/// `delta` wheel steps on the layout module as one command: up (positive)
/// is the previous layout, down the next, each step one `niructl layout
/// prev|next` in a row, at most 20.
pub fn layout_step_command(niructl: &str, delta: i32) -> (String, Vec<String>) {
    let verb = if delta > 0 { "prev" } else { "next" };
    let count = delta.unsigned_abs().min(20);
    (
        "sh".to_string(),
        vec![
            "-c".into(),
            "n=$1; shift; i=0; while [ \"$i\" -lt \"$n\" ]; do \"$@\" || exit; i=$((i + 1)); done"
                .into(),
            "nirubar-layout-step".into(),
            count.to_string(),
            niructl.to_string(),
            "layout".into(),
            verb.into(),
        ],
    )
}

impl Module for LayoutMode {
    fn name(&self) -> &'static str {
        "layout"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        let (current, width) = self.state();
        let per_layout = PER_LAYOUT_ICONS.load(std::sync::atomic::Ordering::Relaxed);
        // The layout's own glyph from `niructl layouts --json`, when asked for.
        let own = per_layout
            .then(|| {
                crate::wmstate::cached_layouts()
                    .into_iter()
                    .find(|l| l.name == current)
                    .map(|l| l.icon)
            })
            .flatten();
        // Nirufont has an icon for every layout and Scroll column width.
        let nirufont = per_layout
            .then(|| crate::nf::layout(&current, width.as_deref()))
            .flatten()
            .and_then(crate::nf::usable)
            .map(String::from);
        let icon = nirufont
            .unwrap_or_else(|| layout_module_icon(self.icons.layout, own.as_deref(), per_layout));
        // A binding mode (NIRUWM 0.41) changes what the keys do: say so.
        layout_text(&icon, &current, width.as_deref(), &status::binding_mode())
    }
    fn refresh(&self) -> Refresh {
        // Set from the event stream or a root property: both wake the bar.
        Refresh::OnChange
    }
    fn control(&mut self, input: Input) -> Option<Control> {
        let niructl =
            |args: &[&str]| crate::wmstate::niructl().map(|p| command(&p.to_string_lossy(), args));
        match input {
            Input::ScrollUp => Some(Control::run("layout-step", niructl(&["layout", "prev"]))),
            Input::ScrollDown => Some(Control::run("layout-step", niructl(&["layout", "next"]))),
            Input::Right => crate::wmstate::find_in_path("nirulayout")
                .map(|p| Control::ui("nirulayout", Some(command(&p.to_string_lossy(), &[])))),
            Input::Middle => None,
        }
    }
    fn right_opens_panel(&self) -> bool {
        crate::wmstate::find_in_path("nirulayout").is_none()
    }
    /// Wheel clicks that arrive while the last layout change still runs are
    /// added up (by the bar) and applied here as one command.
    fn step(&mut self, delta: i32) -> Option<Control> {
        let niructl = crate::wmstate::niructl()?;
        Some(Control::run(
            "layout-step",
            Some(layout_step_command(&niructl.to_string_lossy(), delta)),
        ))
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        let current = self.current();
        let list = crate::wmstate::layouts();
        if !list.is_empty() {
            let mut lines = vec![];
            if let Some(entry) = list.iter().find(|l| l.name == current) {
                let label = if entry.label.is_empty() {
                    &entry.name
                } else {
                    &entry.label
                };
                let icon = layout_entry_icon(entry);
                lines.push(format!("{icon} {label}").trim_start().to_string());
                if !entry.description.is_empty() {
                    lines.push(entry.description.clone());
                }
            } else {
                lines.push(format!("Current: {current}"));
            }
            lines.push("Wheel: next or previous layout".into());
            lines.push("Right click: NIRULAYOUT".into());
            return Some(("Layout".into(), lines));
        }
        // An older NIRUWM without `niructl layouts --json`.
        let mut lines = vec![
            format!("Current: {current}"),
            String::new(),
            "tile          master left + stack".into(),
            "left          master right + stack".into(),
            "monocle       one window fills".into(),
            "centered      master in middle".into(),
            "centeredfloat centred master + float".into(),
            "fibonacci     spiral split".into(),
            "floating      windows keep size".into(),
            "scroll        one/two columns, side scroll".into(),
            String::new(),
            "Cycle: Super+Ctrl+period".into(),
            "Set: niructl layout NAME".into(),
        ];
        if current.starts_with("scroll") {
            lines.insert(1, "Columns: Super+Ctrl+Shift+S".into());
            lines.insert(2, "Set: niructl layout columns 1|2|toggle".into());
        }
        if current == "floating" {
            lines.insert(1, String::new());
        }
        Some(("Layout".into(), lines))
    }
    fn actions(&mut self) -> Vec<Action> {
        let list = crate::wmstate::layouts();
        if list.is_empty() {
            return Vec::new();
        }
        let (current, width) = self.state();
        let Some(niructl) = crate::wmstate::niructl() else {
            return Vec::new();
        };
        let program = niructl.to_string_lossy().to_string();
        layout_rows(&list, &current, width.as_deref())
            .into_iter()
            .map(|(label, args)| {
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                Action::run(label, "layout-set", &program, &args)
            })
            .collect()
    }
}

/// The mode picker: one icon that always shows the active mode (normal
/// included, unless `[bar] mode_visibility = "active"`), and a panel to
/// choose another. Driven by NIRUWM's `mode` event; an older NIRUWM without
/// the event stream gets the studio and timed-mode text it had before.
pub struct WorkMode {
    pub icons: status::Icons,
    /// `mode_visibility = "active"`: nothing while the mode is normal.
    pub hide_normal: bool,
}

/// Minutes offered for a mode that takes them.
pub const MODE_MINUTES: [u32; 3] = [25, 50, 90];

impl WorkMode {
    fn streamed(&self) -> Option<crate::wmstate::Mode> {
        crate::wmstate::shared()
            .lock()
            .ok()
            .filter(|s| s.connected)
            .and_then(|s| s.mode.clone())
    }

    fn icon_for(&self, name: &str) -> String {
        if self.icons.mode == "mode" {
            // Plain icons: the mode's name in words.
            return name.to_string();
        }
        let default = crate::wmstate::is_default_mode(name);
        let listed = crate::wmstate::cached_modes()
            .into_iter()
            .find(|m| m.name == name);
        // Nirufont: the mode's own icon (the list's `nirufont` name first),
        // Solid while a mode is on.
        let nirufont = listed
            .as_ref()
            .and_then(|m| crate::nf::by_name(&m.nirufont))
            .or_else(|| crate::nf::mode(name))
            .map(|c| if default { c } else { crate::nf::solid(c) })
            .and_then(crate::nf::usable);
        if let Some(icon) = nirufont {
            return icon.to_string();
        }
        let listed = listed
            .filter(|m| !m.icon.is_empty())
            .map(|m| crate::render::icon_or(&m.icon, self.icons.mode))
            .filter(|i| !i.is_empty());
        listed.unwrap_or_else(|| match name {
            "studio" => self.icons.studio.to_string(),
            _ => self.icons.mode.to_string(),
        })
    }
}

/// Whole minutes left until `until` (unix seconds), rounded up.
pub fn minutes_left(until: u64, now: u64) -> u64 {
    until.saturating_sub(now).div_ceil(60)
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The Nirufont icon of a mode: its `nirufont` name from the list, else
/// the built-in one for its name.
fn mode_icon(m: &crate::wmstate::ModeEntry) -> Option<char> {
    crate::nf::by_name(&m.nirufont).or_else(|| crate::nf::mode(&m.name))
}

/// A mode's row label: its icon (Solid when it is the active one) and
/// label, with the old `●`/`○` marks and glyph without Nirufont.
fn mode_choice(icon: Option<char>, glyph: &str, on: bool, text: &str) -> String {
    match icon.and_then(crate::nf::usable) {
        Some(_) => crate::menu::choice(icon, on, text),
        None if glyph.is_empty() => chosen(on, text),
        None => chosen(on, &format!("{glyph} {text}")),
    }
}

/// The mode panel's rows: each mode as a quick choice (icon, label,
/// description; the active one marked, with its source), 25/50/90 minute
/// choices under a mode that takes minutes, and "Default" at the end. The
/// second item is the `niructl` arguments, None for a row that cannot be
/// used now.
pub fn mode_rows(
    list: &[crate::wmstate::ModeEntry],
    active: &str,
    source: &str,
) -> Vec<(String, Option<Vec<String>>)> {
    let modes: Vec<&crate::wmstate::ModeEntry> = list
        .iter()
        .filter(|m| !crate::wmstate::is_default_mode(&m.name))
        .collect();
    let label_of = |m: &crate::wmstate::ModeEntry| {
        if m.label.is_empty() {
            m.name.clone()
        } else {
            m.label.clone()
        }
    };
    let label_width = modes
        .iter()
        .map(|m| label_of(m).chars().count())
        .max()
        .unwrap_or(0);
    let mut rows = Vec::new();
    for m in &modes {
        let on = m.name == active;
        let label = label_of(m);
        let pad = label_width.saturating_sub(label.chars().count());
        let mut text = format!("{label}{}  {}", " ".repeat(pad), m.description);
        if on {
            text.push_str(&format!(" [{}]", crate::wmstate::describe_source(source)));
        }
        let glyph = crate::render::icon_or(&m.icon, MODE_GLYPH);
        rows.push((
            mode_choice(mode_icon(m), &glyph, on, text.trim_end()),
            Some(vec!["mode".into(), "set".into(), m.name.clone()]),
        ));
        if m.takes_minutes {
            for minutes in MODE_MINUTES {
                rows.push((
                    format!("      {label} for {minutes} min"),
                    Some(vec![
                        "mode".into(),
                        "set".into(),
                        m.name.clone(),
                        "--minutes".into(),
                        minutes.to_string(),
                    ]),
                ));
            }
        }
    }
    let normal = crate::wmstate::is_default_mode(active);
    // NIRUWM 0.47 calls it `mode default`; an older one knows `mode clear`.
    let verb = if list.iter().any(|m| m.name == "default") {
        "default"
    } else {
        "clear"
    };
    let default_label = list
        .iter()
        .find(|m| m.name == "default")
        .map(label_of)
        .unwrap_or_else(|| "Default".into());
    rows.push((
        mode_choice(Some(crate::nf::MODE_NORMAL), "", normal, &default_label),
        (!normal).then(|| vec!["mode".into(), verb.into()]),
    ));
    rows
}

impl Module for WorkMode {
    fn name(&self) -> &'static str {
        "mode"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // A timed mode shows whole minutes left: render when that changes.
        let left = match self.streamed() {
            Some(mode) => mode.until.map(|u| u.saturating_sub(unix_now())),
            None => status::mode_status().map(|(_, seconds)| seconds),
        };
        match left {
            Some(seconds) if seconds > 0 => {
                let into = seconds % 60;
                Refresh::At(Instant::now() + Duration::from_secs(if into == 0 { 60 } else { into }))
            }
            // The event stream, studio's root property and the watched mode
            // file all wake the bar.
            _ => Refresh::OnChange,
        }
    }
    fn watches(&self) -> Vec<crate::watch::Watch> {
        vec![crate::watch::Watch::Folder(state_dir("niruwm"))]
    }
    fn tint(&self) -> Tint {
        match self.streamed() {
            Some(mode) if !mode.is_normal() => Tint::Accent,
            Some(_) => Tint::Normal,
            None if status::studio_on() || status::mode_status().is_some() => Tint::Accent,
            None => Tint::Normal,
        }
    }
    fn render(&mut self) -> String {
        if let Some(mode) = self.streamed() {
            if mode.is_normal() {
                return if self.hide_normal {
                    String::new()
                } else {
                    self.icon_for("normal")
                };
            }
            let icon = self.icon_for(&mode.active);
            return match mode.until {
                Some(until) if until > unix_now() => {
                    format!("{icon} {}m", minutes_left(until, unix_now()))
                }
                _ => icon,
            };
        }
        let timed = status::mode_status().map(|(name, seconds)| {
            format!("{} {} {}m", self.icons.mode, name, seconds.div_ceil(60))
        });
        match (status::studio_on(), timed) {
            (true, Some(timed)) => format!("{} studio {timed}", self.icons.studio),
            (true, None) => format!("{} studio", self.icons.studio),
            (false, Some(timed)) => timed,
            (false, None) if self.hide_normal => String::new(),
            (false, None) => self.icons.mode.to_string(),
        }
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        let list = crate::wmstate::modes();
        if !list.is_empty() {
            let (active, source, until) = match self.streamed() {
                Some(m) => (m.active, m.source, m.until),
                None => (
                    list.iter()
                        .find(|m| m.active)
                        .map(|m| m.name.clone())
                        .unwrap_or_else(|| "normal".into()),
                    "manual".to_string(),
                    None,
                ),
            };
            let label = list
                .iter()
                .find(|m| m.name == active)
                .map(|m| {
                    if m.label.is_empty() {
                        m.name.clone()
                    } else {
                        m.label.clone()
                    }
                })
                .unwrap_or_else(|| active.clone());
            let entry = list.iter().find(|m| m.name == active);
            let mut lines = vec![if crate::wmstate::is_default_mode(&active) {
                "Default: this computer's own settings".to_string()
            } else {
                format!("{label}, {}", crate::wmstate::describe_source(&source))
            }];
            if let Some(until) = until.filter(|u| *u > unix_now()) {
                lines.push(format!("{} min left", minutes_left(until, unix_now())));
            }
            if let Some(d) = entry
                .map(|m| m.description.clone())
                .filter(|d| !d.is_empty() && !crate::wmstate::is_default_mode(&active))
            {
                lines.push(d);
            }
            return Some(("Mode".into(), lines));
        }
        if status::studio_on() {
            let mut lines = vec![
                "Studio mode is on".to_string(),
                "no screen saver, idle lock or popups;".to_string(),
                "compositor stopped, performance profile".to_string(),
                String::new(),
                "niructl studio status".to_string(),
                "niructl studio off".to_string(),
            ];
            if let Some((name, seconds)) = status::mode_status() {
                lines.insert(3, format!("also {name} mode, {} min", seconds.div_ceil(60)));
            }
            return Some(("Studio mode".into(), lines));
        }
        match status::mode_status() {
            Some((name, seconds)) => Some((
                "Work mode".into(),
                vec![
                    format!("mode: {name}"),
                    format!("remaining: {} min", seconds.div_ceil(60)),
                    String::new(),
                    "niructl mode stop".to_string(),
                ],
            )),
            None => Some((
                "Work mode".into(),
                vec![
                    "no active work mode".to_string(),
                    String::new(),
                    "niructl mode focus".to_string(),
                    "niructl mode presentation".to_string(),
                    "niructl studio on".to_string(),
                ],
            )),
        }
    }
    fn actions(&mut self) -> Vec<Action> {
        let list = crate::wmstate::cached_modes();
        let Some(niructl) = crate::wmstate::niructl() else {
            return Vec::new();
        };
        if list.is_empty() {
            return Vec::new();
        }
        let (active, source) = match self.streamed() {
            Some(m) => (m.active, m.source),
            None => (
                list.iter()
                    .find(|m| m.active)
                    .map(|m| m.name.clone())
                    .unwrap_or_else(|| "normal".into()),
                "manual".into(),
            ),
        };
        let program = niructl.to_string_lossy().to_string();
        let mut rows: Vec<Action> = mode_rows(&list, &active, &source)
            .into_iter()
            .map(|(label, args)| match args {
                Some(args) => {
                    let args: Vec<&str> = args.iter().map(String::as_str).collect();
                    Action::run(label, "mode-set", &program, &args)
                }
                None => Action::from_control(label, None),
            })
            .collect();
        rows.push(crate::menu::separator());
        rows.push(crate::menu::more_row("modes"));
        rows
    }
}

pub struct Display {
    pub icons: status::Icons,
    checked: Option<std::time::Instant>,
    outputs: Option<Vec<status::DisplayOutput>>,
    /// `niructl display status --json`, read while the panel is open.
    layouts: crate::menus::OnDemand<crate::menus::display::State>,
    /// This bar's screen, the one the module should name.
    pub screen: Screen,
}

impl Display {
    fn reread(&mut self) {
        let now = std::time::Instant::now();
        // RandR events keep the list current, so reading it is free; only
        // the xrandr fallback is throttled.
        if crate::displays::live()
            || self
                .checked
                .map(|then| now.duration_since(then).as_secs() >= 5)
                .unwrap_or(true)
        {
            self.checked = Some(now);
            self.outputs = status::display_outputs();
        }
    }
}

impl Module for Display {
    fn name(&self) -> &'static str {
        "display"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // RandR events wake the bar; the xrandr fallback is read each second
        // (and throttled to five).
        if crate::displays::live() {
            Refresh::OnChange
        } else {
            Refresh::EverySecond
        }
    }
    fn render(&mut self) -> String {
        self.reread();
        match &self.outputs {
            Some(outputs) => status::display_text(outputs, self.icons.display, &self.screen),
            None => String::new(),
        }
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        self.reread();
        let mut lines = match &self.outputs {
            Some(outputs) => status::display_detail(outputs),
            None => vec!["display information unavailable (xrandr)".to_string()],
        };
        lines.extend([String::new(), "middle-click: display profiles".into()]);
        Some(("Displays".into(), lines))
    }
    fn control(&mut self, input: Input) -> Option<Control> {
        match input {
            Input::Middle => Some(Control::ui(
                "display-profiles",
                Some(("nirulauncher".into(), vec!["--displays".into()])),
            )),
            _ => None,
        }
    }
    fn controls(&self) -> Option<Control> {
        Some(Control::ui(
            "display-controls",
            Some(("nirulauncher".into(), vec!["--displays".into()])),
        ))
    }
    fn actions(&mut self) -> Vec<Action> {
        if !command_present("niructl") {
            return Vec::new();
        }
        crate::menus::finish(
            crate::menus::display::rows(self.layouts.get().as_ref()),
            "displays",
        )
    }
    fn menu_changed(&mut self) -> bool {
        self.layouts.take_changed()
    }
    fn controlled(&mut self) {
        self.layouts.kick();
    }
}

pub struct Network {
    pub icons: status::Icons,
    pub use_icons: bool,
    /// True when a dedicated Wi-Fi segment owns the wireless state.
    pub hide_wifi: bool,
}

impl Module for Network {
    fn name(&self) -> &'static str {
        "network"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        Refresh::OnChange
    }
    fn watches(&self) -> Vec<crate::watch::Watch> {
        vec![crate::watch::Watch::Network]
    }
    fn render(&mut self) -> String {
        let state = if self.hide_wifi {
            status::network_wired()
        } else {
            status::network()
        };
        status::network_text(state, &self.icons, self.use_icons)
    }
    fn actions(&mut self) -> Vec<Action> {
        if status::wifi_present() {
            vec![Action::ui(
                crate::menus::label(crate::nf::VIEW_WIFI, "Choose a Wi-Fi network…"),
                "wifi-selector",
                "nirulauncher",
                &["--wifi"],
            )]
        } else {
            Vec::new()
        }
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        // Always open, even when offline: a click that does nothing looks
        // broken, and people want to know why the icon is missing.
        match status::network() {
            Some(link) => Some(("Network".into(), status::network_detail(link))),
            None => Some((
                "Network".into(),
                vec![
                    "no wired or wireless connection".to_string(),
                    String::new(),
                    "check the cable or the wireless switch".to_string(),
                ],
            )),
        }
    }
}

/// Tailscale peers, visible only when the command is installed.
pub struct Tailscale {
    pub icons: status::Icons,
    pub use_icons: bool,
    snapshot: Cached<tailscale::Snapshot>,
    /// The whole status (offline peers, exit nodes), while the panel is open.
    menu: crate::menus::OnDemand<crate::menus::tailscale::Status>,
}

impl Tailscale {
    pub fn new(icons: status::Icons, use_icons: bool) -> Self {
        // tailscaled tells its IPN bus watchers about every state and
        // network map change; the bus kicks this sampler. With the bus, a
        // look a minute is only a safety net; without it (the CLI), every
        // five seconds as before.
        let interval = if tailscale::bus_available() {
            std::time::Duration::from_secs(60)
        } else {
            std::time::Duration::from_secs(5)
        };
        let snapshot = Cached::new(interval, || {
            tailscale::installed().then(tailscale::snapshot).flatten()
        });
        if tailscale::bus_available() {
            snapshot.kick_on(tailscale::watch_bus);
        }
        Self {
            icons,
            use_icons,
            snapshot,
            menu: crate::menus::tailscale::reader(),
        }
    }
}

impl Module for Tailscale {
    fn name(&self) -> &'static str {
        "tailscale"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        let snapshot = self.snapshot.get();
        let icon = match snapshot.as_ref() {
            Some(s) if s.backend != "Running" => self.icons.tailscale_off,
            _ => self.icons.tailscale,
        };
        tailscale::text(snapshot.as_ref(), icon, self.use_icons)
    }
    fn refresh(&self) -> Refresh {
        Refresh::OnChange
    }
    fn watches(&self) -> Vec<crate::watch::Watch> {
        vec![crate::watch::Watch::Network]
    }
    fn woken(&mut self) {
        self.snapshot.kick();
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        if let Some(status) = self.menu.get() {
            return Some((
                "Tailscale".into(),
                crate::menus::tailscale::lines(&status, chrono::Utc::now()),
            ));
        }
        let snapshot = self.snapshot.get();
        let lines = match &snapshot {
            Some(snapshot) => tailscale::detail(snapshot),
            None => vec!["tailscale is not running".into()],
        };
        Some(("Tailscale".into(), lines))
    }
    fn actions(&mut self) -> Vec<Action> {
        let rows = crate::menus::tailscale::rows(
            self.menu.get().as_ref(),
            crate::menus::present("tailscale"),
        );
        crate::menus::finish(rows, "tailscale")
    }
    fn menu_changed(&mut self) -> bool {
        self.menu.take_changed()
    }
    fn controlled(&mut self) {
        self.menu.kick();
        self.snapshot.kick();
    }
    fn controls(&self) -> Option<Control> {
        Some(Control::ui(
            "tailscale",
            Some(("nirulauncher".into(), vec!["--tailscale".into()])),
        ))
    }
}

/// The root window's name, as a status script sets it with `xsetroot -name`
/// (dwm style). Off by default: add `rootname` to `[bar] modules`. Read when
/// the root changes, never polled.
pub struct RootName;

/// The longest root name shown, in characters.
const ROOT_NAME_MAX: usize = 120;

impl Module for RootName {
    fn name(&self) -> &'static str {
        "rootname"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        let name = status::root_name();
        if name.chars().count() > ROOT_NAME_MAX {
            let mut cut: String = name.chars().take(ROOT_NAME_MAX - 1).collect();
            cut.push('…');
            cut
        } else {
            name
        }
    }
    fn refresh(&self) -> Refresh {
        // Set from the root window's name (an X event), like the layout.
        Refresh::OnChange
    }
}

/// A compact entry point to the launcher's combined Quick Settings view.
pub struct QuickSettings {
    pub icons: status::Icons,
}

impl Module for QuickSettings {
    fn name(&self) -> &'static str {
        "quicksettings"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        self.icons.quicksettings.to_string()
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        Some((
            "Quick Settings".into(),
            vec![
                "volume, microphone and night light".into(),
                "Wi-Fi, Bluetooth, displays and power".into(),
                "themes, DND, idle inhibition and lock".into(),
                String::new(),
                "click: open Quick Settings".into(),
            ],
        ))
    }
    fn controls(&self) -> Option<Control> {
        Some(Control::ui(
            "quick-settings",
            Some(("nirulauncher".into(), vec!["--quick".into()])),
        ))
    }
}

/// A compact entry point to NIRUSHARE. The inbox itself lives in the launcher.
pub struct Share {
    pub icons: status::Icons,
}

impl Module for Share {
    fn name(&self) -> &'static str {
        "share"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        self.icons.share.to_string()
    }
    fn refresh(&self) -> Refresh {
        Refresh::OnChange
    }
    fn controls(&self) -> Option<Control> {
        Some(Control::ui(
            "share-inbox",
            Some(("nirulauncher".into(), vec!["--share".into()])),
        ))
    }
}

/// A compact NIRUSEC state mark. The checker owns expensive work; the bar only
/// reads one shared cache and, when it is stale, asks a short-lived checker to
/// refresh it. Multiple monitors cannot start duplicate package checks because
/// NIRUSEC itself takes the check lock.
pub struct Nirusec {
    pub icons: status::Icons,
    next_spawn: Instant,
}

fn nirusec_cache_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".local/state")
        });
    Some(base.join("nirusec/status.json"))
}

fn nirusec_installed() -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|path| path.join("nirusec").is_file()))
        .unwrap_or(false)
}

fn nirusec_cache() -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(nirusec_cache_path()?).ok()?;
    serde_json::from_str(&text).ok()
}

impl Module for Nirusec {
    fn name(&self) -> &'static str {
        "nirusec"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        if !nirusec_installed() {
            return String::new();
        }
        let cache = nirusec_cache();
        let age = cache
            .as_ref()
            .and_then(|value| value.get("checked_at"))
            .and_then(|value| value.as_i64())
            .map(|checked| {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|duration| duration.as_secs() as i64)
                    .unwrap_or(0);
                (now - checked).max(0)
            });
        if age.is_none_or(|age| age > 300) && self.next_spawn <= Instant::now() {
            self.next_spawn = Instant::now() + Duration::from_secs(300);
            if let Ok(mut child) = std::process::Command::new("nirusec")
                .args(["--check", "--if-stale", "300", "--quiet"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
        }
        let state = cache
            .as_ref()
            .and_then(|value| value.get("state"))
            .and_then(|value| value.as_str())
            .unwrap_or("");
        match state {
            "ok" | "good" | "secure" => self.icons.nirusec_ok,
            "warn" | "warning" => self.icons.nirusec_warn,
            "fail" | "failed" | "error" | "bad" | "critical" | "off" => self.icons.nirusec_fail,
            _ => self.icons.nirusec,
        }
        .to_string()
    }
    fn refresh(&self) -> Refresh {
        // The cache is looked at (and a stale one refreshed) each minute.
        Refresh::Minute
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        if !nirusec_installed() {
            return None;
        }
        let mut lines = Vec::new();
        if let Some(cache) = nirusec_cache() {
            let state = cache
                .get("state")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown");
            let summary = cache.get("summary").and_then(|v| v.as_str()).unwrap_or("");
            let checked = cache
                .get("checked_at")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_secs() as i64)
                .unwrap_or(0);
            let age = (now - checked).max(0);
            lines.push(format!("State: {}", state.to_uppercase()));
            if !summary.is_empty() {
                lines.push(summary.into());
            }
            lines.push(format!("Checked {} min ago", age / 60));
        } else {
            lines.push("Status has not been checked yet.".into());
        }
        lines.push(String::new());
        lines.push("click: open NIRUSEC".into());
        Some(("NIRUSEC".into(), lines))
    }
    fn controls(&self) -> Option<Control> {
        if !nirusec_installed() {
            return None;
        }
        Some(Control::ui("nirusec", Some(("nirusec".into(), Vec::new()))))
    }
}

/// A compact entry point to OpenCode. The icon is deliberately action-only:
/// clicking it opens the launcher's prompt view, which owns the text input.
pub struct Agent {
    pub icons: status::Icons,
}

impl Module for Agent {
    fn name(&self) -> &'static str {
        "agent"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        self.icons.agent.to_string()
    }
    fn controls(&self) -> Option<Control> {
        Some(Control::ui(
            "agent-prompt",
            Some(("nirulauncher".into(), vec!["--agent".into()])),
        ))
    }
}

/// A separate Wi-Fi segment. It exists only when the machine has a wireless
/// adapter, and it opens the launcher's Wi-Fi view on left click.
pub struct Wifi {
    pub icons: status::Icons,
    pub use_icons: bool,
    sample: Cached<status::WifiState>,
    /// Networks nearby, read only while the panel is open.
    scan: crate::menus::OnDemand<crate::menus::wifi::Scan>,
}

impl Wifi {
    fn new(icons: status::Icons, use_icons: bool) -> Self {
        Self {
            icons,
            use_icons,
            // The bar shows connected or not; links, addresses and radio
            // switches wake the bar and kick this sampler. The signal for
            // the panel is read again when the panel opens.
            sample: Cached::new(Duration::from_secs(30), || Some(status::wifi_state())),
            scan: crate::menus::wifi::scanner(),
        }
    }
}

impl Module for Wifi {
    fn name(&self) -> &'static str {
        "wifi"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn panel_on_right(&self) -> bool {
        true
    }
    fn render(&mut self) -> String {
        self.sample
            .get()
            .map(|state| status::wifi_text(state, &self.icons, self.use_icons))
            .unwrap_or_default()
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        // The sample is at most half a minute old; look again for the next
        // time the panel opens.
        self.sample.kick();
        let state = self.sample.get()?;
        if !state.present {
            return None;
        }
        Some(("Wi-Fi".into(), status::wifi_detail(state)))
    }
    fn refresh(&self) -> Refresh {
        Refresh::OnChange
    }
    fn watches(&self) -> Vec<crate::watch::Watch> {
        vec![
            crate::watch::Watch::Network,
            crate::watch::Watch::Uevent("rfkill"),
        ]
    }
    fn woken(&mut self) {
        self.sample.kick();
    }
    fn actions(&mut self) -> Vec<Action> {
        crate::menus::finish(crate::menus::wifi::rows(self.scan.get().as_ref()), "wifi")
    }
    fn menu_changed(&mut self) -> bool {
        self.scan.take_changed()
    }
    fn controlled(&mut self) {
        self.scan.kick();
        self.sample.kick();
    }
    fn controls(&self) -> Option<Control> {
        status::wifi_present()
            .then(|| Control::ui("wifi", Some(("nirulauncher".into(), vec!["--wifi".into()]))))
    }
}

/// One bounded background refresher per module.
///
/// Render only clones the latest snapshot. A slow provider can therefore make
/// its module show an older value, but cannot stop the bar from painting or
/// handling input. Each enabled module owns one long-lived worker thread, not
/// one thread per frame.
pub(crate) struct Cached<T> {
    value: std::sync::Arc<std::sync::Mutex<Option<T>>>,
    /// (stopped, look again now), and the condition that wakes the worker.
    stop: std::sync::Arc<(std::sync::Mutex<(bool, bool)>, std::sync::Condvar)>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl<T> Cached<T>
where
    T: Clone + PartialEq + Send + 'static,
{
    pub(crate) fn new(
        interval: std::time::Duration,
        probe: impl Fn() -> Option<T> + Send + 'static,
    ) -> Self {
        let value = std::sync::Arc::new(std::sync::Mutex::new(None));
        let stop = std::sync::Arc::new((
            std::sync::Mutex::new((false, false)),
            std::sync::Condvar::new(),
        ));
        let shared = value.clone();
        let stopping = stop.clone();
        let worker = std::thread::Builder::new()
            .name("nirubar-sample".into())
            .spawn(move || loop {
                let sample = probe();
                if let Ok(mut latest) = shared.lock() {
                    // The bar no longer renders every second: a new value
                    // wakes it.
                    if *latest != sample {
                        *latest = sample;
                        drop(latest);
                        crate::wake_update();
                    }
                }
                let (lock, wake) = &*stopping;
                let Ok(state) = lock.lock() else {
                    return;
                };
                let Ok((mut state, _)) =
                    wake.wait_timeout_while(state, interval, |(stop, kick)| !*stop && !*kick)
                else {
                    return;
                };
                if state.0 {
                    return;
                }
                state.1 = false;
            })
            .ok();
        Self {
            value,
            stop,
            worker,
        }
    }

    pub(crate) fn get(&self) -> Option<T> {
        self.value.lock().ok().and_then(|value| value.clone())
    }

    /// Look again now (after an action changed what it shows).
    pub(crate) fn kick(&self) {
        Self::kick_shared(&self.stop);
    }

    fn kick_shared(stop: &(std::sync::Mutex<(bool, bool)>, std::sync::Condvar)) {
        let (lock, wake) = stop;
        if let Ok(mut state) = lock.lock() {
            state.1 = true;
            wake.notify_one();
        }
    }

    /// Run `watch` on its own thread and look again whenever it reports a
    /// change (`true`). It is asked to stop (its callback returns false) on
    /// its next call after this sampler is gone.
    pub(crate) fn kick_on(&self, watch: fn(&dyn Fn(bool) -> bool)) {
        let stop = std::sync::Arc::downgrade(&self.stop);
        let _ = std::thread::Builder::new()
            .name("nirubar-watch".into())
            .spawn(move || {
                watch(&|changed| match stop.upgrade() {
                    Some(stop) => {
                        if stop.0.lock().is_ok_and(|state| state.0) {
                            return false;
                        }
                        if changed {
                            Self::kick_shared(&stop);
                        }
                        true
                    }
                    None => false,
                })
            });
    }
}

impl<T> Drop for Cached<T> {
    fn drop(&mut self) {
        let (lock, wake) = &*self.stop;
        if let Ok(mut state) = lock.lock() {
            state.0 = true;
            wake.notify_one();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub struct Volume {
    pub icons: av::VolumeIcons,
    sample: crate::audio_monitor::Monitor,
    outputs: DeviceList,
}

impl Volume {
    pub fn new(icons: av::VolumeIcons) -> Self {
        Self {
            icons,
            sample: crate::audio_monitor::Monitor::new(),
            outputs: device_list("outputs"),
        }
    }
}

pub struct PowerProfile {
    pub icons: status::Icons,
    monitor: crate::powerprofile::Monitor,
}

impl Module for PowerProfile {
    fn name(&self) -> &'static str {
        "powerprofile"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        let snapshot = self.monitor.snapshot();
        let icon = match snapshot.active.as_deref() {
            Some("power-saver") => self.icons.power_saver,
            Some("performance") => self.icons.power_performance,
            _ => self.icons.powerprofile,
        };
        crate::powerprofile::text(&snapshot, icon)
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        Some((
            "Power profile".into(),
            crate::powerprofile::detail(&self.monitor.snapshot()),
        ))
    }
    fn control(&mut self, input: Input) -> Option<Control> {
        match input {
            Input::Right => Some(Control::run(
                "powerprofile-next",
                Some(("niructl".into(), vec!["powerprofile".into(), "next".into()])),
            )),
            Input::Middle => Some(Control::ui(
                "powerprofile-selector",
                Some(("nirulauncher".into(), vec!["--power".into()])),
            )),
            _ => None,
        }
    }
    fn controls(&self) -> Option<Control> {
        Some(Control::ui(
            "powerprofile-controls",
            Some(("nirulauncher".into(), vec!["--power".into()])),
        ))
    }
    fn actions(&mut self) -> Vec<Action> {
        let snap = self.monitor.snapshot();
        if snap.error.is_some() {
            return Vec::new();
        }
        let mut rows: Vec<Action> = snap
            .profiles
            .iter()
            .map(|p| {
                let icon = match p.as_str() {
                    "power-saver" => crate::nf::POWER_SAVER,
                    "performance" => crate::nf::POWER_PERFORMANCE,
                    _ => crate::nf::POWER_BALANCED,
                };
                Action::toggle(
                    crate::menus::pick(icon, snap.active.as_deref() == Some(p.as_str()), p),
                    "powerprofile-set",
                    "niructl",
                    &["powerprofile", "set", p],
                )
            })
            .collect();
        rows.push(Action::toggle(
            crate::menus::label(crate::nf::POWER_AUTO, "Automatic (follow the charger)"),
            "powerprofile-auto",
            "niructl",
            &["powerprofile", "auto"],
        ));
        crate::menus::finish(rows, "power")
    }
    fn controlled(&mut self) {
        self.monitor.kick();
    }
}

pub struct Bluetooth {
    pub icons: status::Icons,
    monitor: crate::bluetooth::Monitor,
    connected: bool,
}

impl Module for Bluetooth {
    fn name(&self) -> &'static str {
        "bluetooth"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // BlueZ signals (or the CLI sampler) wake the bar.
        Refresh::OnChange
    }
    fn render(&mut self) -> String {
        let snap = self.monitor.snapshot();
        self.connected = snap.powered && snap.devices.iter().any(|d| d.connected);
        crate::bluetooth::text(&snap, &self.icons)
    }
    fn tint(&self) -> Tint {
        if self.connected {
            Tint::Accent
        } else {
            Tint::Normal
        }
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        Some((
            "Bluetooth".into(),
            crate::bluetooth::detail(&self.monitor.snapshot()),
        ))
    }
    fn control(&mut self, input: Input) -> Option<Control> {
        match input {
            Input::Right => Some(Control::run(
                "bluetooth-power",
                Some((
                    "niructl".into(),
                    vec!["bluetooth".into(), "power".into(), "toggle".into()],
                )),
            )),
            Input::Middle => Some(Control::ui(
                "bluetooth-selector",
                Some(("nirulauncher".into(), vec!["--bluetooth".into()])),
            )),
            _ => None,
        }
    }
    fn controls(&self) -> Option<Control> {
        Some(Control::ui(
            "bluetooth-controls",
            Some(("nirulauncher".into(), vec!["--bluetooth".into()])),
        ))
    }
    fn actions(&mut self) -> Vec<Action> {
        let snap = self.monitor.snapshot();
        if snap.adapter.is_none() || snap.error.is_some() {
            return Vec::new();
        }
        let mut rows = vec![Action::toggle(
            if snap.powered {
                crate::menus::label(crate::nf::BLUETOOTH_OFF, "Turn Bluetooth off")
            } else {
                crate::menus::label(crate::nf::BLUETOOTH, "Turn Bluetooth on")
            },
            "bluetooth-power",
            "niructl",
            &[
                "bluetooth",
                "power",
                if snap.powered { "off" } else { "on" },
            ],
        )];
        if snap.powered {
            let mut devices = Vec::new();
            for d in snap.devices.iter().take(8) {
                let (verb, cmd) = if d.connected {
                    ("Disconnect", "disconnect")
                } else {
                    ("Connect", "connect")
                };
                devices.push(Action::toggle(
                    crate::menus::pick(
                        crate::nf::BLUETOOTH_CONNECTED,
                        d.connected,
                        &format!("{verb} {}", d.name),
                    ),
                    "bluetooth-device",
                    "niructl",
                    &["bluetooth", cmd, &d.mac],
                ));
            }
            crate::menus::section(&mut rows, "Devices", devices);
            rows.push(Action::ui(
                crate::menus::label(crate::nf::BLUETOOTH_SEARCHING, "Pair a new device…"),
                "bluetooth-pair",
                "nirulauncher",
                &["--bluetooth-pair"],
            ));
        }
        crate::menus::finish(rows, "bluetooth")
    }
}

/// NIRUDICTATE: a red dot while recording, an accent mark while transcribing
/// (`AI` after either while the dictation goes to the opencode agent).
pub struct Dictation {
    reader: crate::dictation::Reader,
    view: crate::dictation::View,
}

impl Dictation {
    pub fn new() -> Self {
        Self {
            reader: crate::dictation::Reader::new(),
            view: crate::dictation::View::Hidden,
        }
    }
}

impl Module for Dictation {
    fn name(&self) -> &'static str {
        "dictation"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        Refresh::OnChange
    }
    fn watches(&self) -> Vec<crate::watch::Watch> {
        crate::dictation::state_folder()
            .map(crate::watch::Watch::Folder)
            .into_iter()
            .collect()
    }
    fn render(&mut self) -> String {
        self.view = self.reader.view();
        let text = crate::dictation::text(self.view, self.reader.agent());
        // Nirufont: the listening microphone (Solid) and the busy one.
        let text = crate::nf::swap_lead(
            text,
            "\u{25cf}",
            crate::nf::solid(crate::nf::DICTATION_RECORDING),
        );
        crate::nf::swap_lead(&text, "\u{2026}", crate::nf::DICTATION_BUSY)
    }
    fn tint(&self) -> Tint {
        match self.view {
            crate::dictation::View::Recording => Tint::Alert,
            crate::dictation::View::Transcribing => Tint::Accent,
            crate::dictation::View::Hidden => Tint::Normal,
        }
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        Some(("NIRUDICTATE".into(), self.reader.detail()))
    }
    fn control(&mut self, input: Input) -> Option<Control> {
        match input {
            Input::Right if self.view == crate::dictation::View::Recording => Some(Control::run(
                "dictation-stop",
                Some(("nirudictate".into(), vec!["stop".into()])),
            )),
            Input::Middle => Some(Control::ui(
                "dictation-settings",
                Some(("nirudictate".into(), vec!["settings".into()])),
            )),
            _ => None,
        }
    }
    fn controls(&self) -> Option<Control> {
        Some(Control::ui(
            "dictation-settings",
            Some(("nirudictate".into(), vec!["settings".into()])),
        ))
    }
    fn actions(&mut self) -> Vec<Action> {
        crate::menus::extra::dictation(
            self.reader.view(),
            crate::menus::extra::dictation_history().is_file(),
            command_present("nirudictate"),
        )
    }
}

/// NIRUVAULT: one icon for the sync of DAW projects and libraries (calm
/// in sync, accent while sending or fetching with the transfer as the
/// progress line, red when a conflict or error waits, a struck cloud while
/// the server is away). The panel lists the projects that need a look.
pub struct Vault {
    reader: crate::vault::Reader,
    view: crate::vault::View,
}

impl Vault {
    pub fn new() -> Self {
        Self {
            reader: crate::vault::Reader::new(),
            view: crate::vault::View::Hidden,
        }
    }
}

impl Module for Vault {
    fn name(&self) -> &'static str {
        "vault"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        Refresh::OnChange
    }
    fn watches(&self) -> Vec<crate::watch::Watch> {
        crate::vault::state_folder()
            .map(crate::watch::Watch::Folder)
            .into_iter()
            .collect()
    }
    fn render(&mut self) -> String {
        use crate::vault::View;
        self.view = if command_present("niruvault") {
            self.reader.view()
        } else {
            View::Hidden
        };
        let icon = match self.view {
            View::Hidden => return String::new(),
            View::Ok => crate::nf::SYNC,
            View::Syncing { up: true } => crate::nf::SYNC_PUSH,
            View::Syncing { up: false } => crate::nf::SYNC_PULL,
            View::Attention => crate::nf::solid(crate::nf::SYNC_CONFLICT),
            View::Offline | View::AgentDown => crate::nf::CLOUD_OFF,
            View::Paused => crate::nf::PAUSE,
        };
        crate::nf::or(icon, crate::vault::plain(self.view))
    }
    fn tint(&self) -> Tint {
        match self.view {
            crate::vault::View::Attention => Tint::Alert,
            crate::vault::View::Syncing { .. } => Tint::Accent,
            _ => Tint::Normal,
        }
    }
    fn progress(&self) -> Option<f32> {
        match self.view {
            crate::vault::View::Syncing { .. } => self.reader.progress(),
            _ => None,
        }
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        let view = self.reader.view();
        Some((
            "NIRUVAULT".into(),
            crate::vault::detail(view, self.reader.state(), crate::vault::now()),
        ))
    }
    fn control(&mut self, input: Input) -> Option<Control> {
        match input {
            Input::Middle => Some(Control::run(
                "vault-sync",
                Some((
                    "niruvault".into(),
                    vec!["sync".into(), "--background".into()],
                )),
            )),
            _ => None,
        }
    }
    fn controls(&self) -> Option<Control> {
        Some(Control::ui(
            "vault-open",
            Some(("niruvault".into(), Vec::new())),
        ))
    }
    fn actions(&mut self) -> Vec<Action> {
        let view = self.reader.view();
        let conflicts: Vec<(String, String)> = self
            .reader
            .state()
            .map(|s| {
                s.projects
                    .iter()
                    .filter(|p| p.status == "conflict")
                    .map(|p| (p.id.clone(), p.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        crate::menus::extra::vault(view, &conflicts, command_present("niruvault"))
    }
}

/// Privacy dot: hidden until an app uses the microphone, a camera or
/// records the screen, always in the warning colour (the accent of the
/// monochrome themes is too faint for this). The panel lists the apps.
///
/// It also shows when this machine is being viewed through NIRUREMOTE (who
/// and what, from `niruremote host sessions --json`), with a Disconnect row
/// per session.
/// The privacy dot, or with Nirufont one Solid icon per kind in use:
/// microphone, camera, screen and remote viewers.
fn privacy_text(usage: &crate::privacy::Usage) -> String {
    let dot = crate::privacy::text(usage);
    if dot.is_empty() {
        return String::new();
    }
    let icons: String = [
        (!usage.microphone.is_empty(), crate::nf::PRIVACY_MIC),
        (!usage.camera.is_empty(), crate::nf::PRIVACY_CAMERA),
        (!usage.screen.is_empty(), crate::nf::PRIVACY_SCREEN),
        (!usage.remote.is_empty(), crate::nf::PRIVACY_REMOTE),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .filter_map(|(_, icon)| crate::nf::usable(crate::nf::solid(*icon)))
    .collect();
    if icons.is_empty() {
        dot.to_string()
    } else {
        icons
    }
}

pub struct Privacy {
    monitor: crate::privacy::Monitor,
    dictation: crate::dictation::Reader,
    usage: crate::privacy::Usage,
    viewers: crate::remote::Host,
}

impl Privacy {
    pub fn new() -> Self {
        Self {
            monitor: crate::privacy::Monitor::new(),
            dictation: crate::dictation::Reader::new(),
            usage: crate::privacy::Usage::default(),
            viewers: crate::remote::Host::start(),
        }
    }

    fn reread(&mut self) {
        self.usage = crate::privacy::Usage::new(
            self.monitor.snapshot(),
            self.dictation.view() == crate::dictation::View::Recording,
            crate::recording::capturing(),
        );
        self.usage.remote = self.viewers.sessions();
    }
}

impl Module for Privacy {
    fn name(&self) -> &'static str {
        "privacy"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // PipeWire's follower wakes the bar; dictation and recording state
        // files are watched.
        Refresh::OnChange
    }
    fn watches(&self) -> Vec<crate::watch::Watch> {
        let mut watches: Vec<crate::watch::Watch> = crate::dictation::state_folder()
            .map(crate::watch::Watch::Folder)
            .into_iter()
            .collect();
        watches.push(crate::watch::Watch::Folder(state_dir("niruclip")));
        watches
    }
    fn render(&mut self) -> String {
        self.reread();
        privacy_text(&self.usage)
    }
    fn tint(&self) -> Tint {
        Tint::Alert
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        self.reread();
        Some(("Privacy".into(), crate::privacy::detail(&self.usage)))
    }
    fn actions(&mut self) -> Vec<Action> {
        self.reread();
        remote_host_actions(&self.usage.remote)
    }
}

/// Disconnect rows for the sessions that view this machine.
pub(crate) fn remote_host_actions(viewers: &[crate::remote::HostSession]) -> Vec<Action> {
    let mut rows: Vec<Action> = viewers
        .iter()
        .map(|v| {
            Action::toggle(
                format!("Disconnect {}", v.who),
                &format!("remote-host-disconnect-{}", v.id),
                crate::remote::PROGRAM,
                &["host", "disconnect", &v.id],
            )
        })
        .collect();
    if viewers.len() > 1 {
        rows.push(Action::toggle(
            "Disconnect everyone",
            "remote-host-disconnect-all",
            crate::remote::PROGRAM,
            &["host", "disconnect", "all"],
        ));
    }
    rows
}

/// NIRUREMOTE sessions this machine views: hidden while there is none.
/// Otherwise a screen mark and the count, coloured by the worst link (the
/// accent while every link is good, the normal colour while one is fair, the
/// warning colour while one is poor). The panel lists each session with its
/// round trip, frame rate, bit rate and codec, and a Disconnect row each.
/// Nothing polls: `niruremote sessions --watch --json` wakes the bar, and
/// only while NIRUREMOTE is installed (`crate::remote`).
pub struct Remote {
    icons: status::Icons,
    client: crate::remote::Client,
    sessions: Vec<crate::remote::Session>,
}

impl Remote {
    pub fn new(icons: status::Icons) -> Self {
        Self {
            icons,
            client: crate::remote::Client::start(),
            sessions: Vec::new(),
        }
    }

    fn reread(&mut self) {
        self.sessions = self.client.state().sessions;
    }
}

/// The bar text for these sessions: nothing, or the mark and the count.
pub(crate) fn remote_text(icon: &str, sessions: &[crate::remote::Session]) -> String {
    if sessions.is_empty() {
        String::new()
    } else {
        format!("{icon} {}", sessions.len())
    }
}

pub(crate) fn remote_tint(sessions: &[crate::remote::Session]) -> Tint {
    match crate::remote::worst(sessions) {
        crate::remote::Health::Poor => Tint::Alert,
        crate::remote::Health::Fair => Tint::Normal,
        crate::remote::Health::Good | crate::remote::Health::Unknown => Tint::Accent,
    }
}

pub(crate) fn remote_detail(sessions: &[crate::remote::Session]) -> Vec<String> {
    if sessions.is_empty() {
        return vec!["no remote sessions".into()];
    }
    let mut lines = Vec::new();
    for session in sessions {
        lines.push(format!(
            "{} · {}",
            session.title(),
            crate::remote::Health::of(&session.stats).word()
        ));
        let (link, stream) = session.stats_lines();
        lines.push(format!("  {link}"));
        if !stream.is_empty() {
            lines.push(format!("  {stream}"));
        }
    }
    lines
}

pub(crate) fn remote_actions(sessions: &[crate::remote::Session]) -> Vec<Action> {
    let mut rows: Vec<Action> = sessions
        .iter()
        .map(|s| {
            Action::toggle(
                format!("Disconnect {}", s.title()),
                &format!("remote-disconnect-{}", s.id),
                crate::remote::PROGRAM,
                &["disconnect", &s.id],
            )
        })
        .collect();
    if sessions.len() > 1 {
        rows.push(Action::toggle(
            "Disconnect all",
            "remote-disconnect-all",
            crate::remote::PROGRAM,
            &["disconnect", "all"],
        ));
    }
    rows
}

impl Module for Remote {
    fn name(&self) -> &'static str {
        "remote"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // The watch child's reader wakes the bar.
        Refresh::OnChange
    }
    fn render(&mut self) -> String {
        self.reread();
        remote_text(self.icons.remote, &self.sessions)
    }
    fn tint(&self) -> Tint {
        remote_tint(&self.sessions)
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        self.reread();
        Some(("Remote sessions".into(), remote_detail(&self.sessions)))
    }
    fn actions(&mut self) -> Vec<Action> {
        self.reread();
        crate::menus::finish(remote_actions(&self.sessions), "remote")
    }
    fn controls(&self) -> Option<Control> {
        Some(Control::ui(
            "remote-view",
            Some(("nirulauncher".into(), vec!["--remote".into()])),
        ))
    }
}

/// NIRUWM scratchpads: a terminal mark while at least one exists, with a count
/// when there are several, in the accent colour while one is shown. A click
/// opens a panel that lists them; the bar handles that panel itself because
/// each row is an action (show or hide that scratchpad).
pub struct Scratchpad {
    icons: status::Icons,
    shown: bool,
    urgent: bool,
}

impl Scratchpad {
    pub fn new(icons: status::Icons) -> Self {
        Self {
            icons,
            shown: false,
            urgent: false,
        }
    }
}

impl Module for Scratchpad {
    fn name(&self) -> &'static str {
        "scratchpad"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // From the window manager's root properties (X events).
        Refresh::OnChange
    }
    fn render(&mut self) -> String {
        let slots = crate::scratchpad::current();
        self.shown = slots.iter().any(|s| s.shown);
        self.urgent = slots.iter().any(|s| s.urgent);
        let icon = if self.urgent {
            self.icons.scratchpad_attention
        } else {
            self.icons.scratchpad
        };
        let text = crate::scratchpad::text(icon, &slots);
        // A scratchpad that asks for attention is marked, also in the text
        // so it reads without colour.
        if self.urgent && !text.is_empty() {
            format!("{text}!")
        } else {
            text
        }
    }
    fn tint(&self) -> Tint {
        if self.urgent {
            Tint::Alert
        } else if self.shown {
            Tint::Accent
        } else {
            Tint::Normal
        }
    }
    fn control(&mut self, input: Input) -> Option<Control> {
        // Right-click: the default scratchpad, like Super+Shift+S.
        match input {
            Input::Right => Some(Control::run(
                "scratchpad-default",
                Some(("niructl".into(), vec!["scratchpad".into()])),
            )),
            _ => None,
        }
    }
}

pub struct Recording {
    /// The last render showed a running recording (its clock ticks).
    running: bool,
}

impl Module for Recording {
    fn name(&self) -> &'static str {
        "recording"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // A running recording shows its seconds; otherwise the state file
        // is watched.
        if self.running {
            Refresh::EverySecond
        } else {
            Refresh::OnChange
        }
    }
    fn watches(&self) -> Vec<crate::watch::Watch> {
        vec![crate::watch::Watch::Folder(state_dir("niruclip"))]
    }
    fn render(&mut self) -> String {
        let text = crate::recording::text();
        self.running = text.starts_with("● rec ");
        // Nirufont: recording (Solid), paused, failed (Solid).
        let lead = if text.starts_with("● rec ") {
            crate::nf::solid(crate::nf::RECORD)
        } else if text.starts_with("● failed") {
            crate::nf::solid(crate::nf::RECORD_FAILED)
        } else if text.starts_with("● recover") {
            crate::nf::RECORD_FAILED
        } else {
            crate::nf::RECORD_PAUSED
        };
        let text = crate::nf::swap_lead(&text, "\u{25cf}", lead);
        crate::nf::swap_lead(&text, "\u{25cb}", crate::nf::RECORD_PAUSED)
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        Some(("NIRUCLIP recording".into(), crate::recording::detail()))
    }
    fn control(&mut self, input: Input) -> Option<Control> {
        match input {
            Input::Right if crate::recording::can_stop() => Some(Control::run(
                "clip-stop",
                Some(("niruclip".into(), vec!["--stop".into()])),
            )),
            Input::Right if crate::recording::can_recover() => Some(Control::run(
                "clip-recover",
                Some(("niruclip".into(), vec!["--recover".into()])),
            )),
            Input::Middle => Some(Control::ui(
                "clip-panel",
                Some(("nirulauncher".into(), vec!["--clip".into()])),
            )),
            _ => None,
        }
    }
    fn controls(&self) -> Option<Control> {
        Some(Control::ui(
            "clip-controls",
            Some(("nirulauncher".into(), vec!["--clip".into()])),
        ))
    }
    fn actions(&mut self) -> Vec<Action> {
        if !command_present("niruclip") {
            return Vec::new();
        }
        let (running, paused, recover, last) = crate::recording::menu_state();
        let fm = command_present("nirufm").then_some("nirufm");
        crate::menus::finish(
            crate::menus::extra::recording(running, paused, recover, last.as_deref(), fm),
            "clip",
        )
    }
}

pub struct Microphone {
    pub icons: status::Icons,
    monitor: crate::microphone::Monitor,
    visibility: String,
    sources: DeviceList,
}

impl Module for Microphone {
    fn name(&self) -> &'static str {
        "microphone"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // PipeWire's follower (or the fallback sampler) wakes the bar.
        Refresh::OnChange
    }
    fn render(&mut self) -> String {
        let snapshot = self.monitor.snapshot();
        let icon = match snapshot {
            crate::microphone::Snapshot::Ready { muted: true, .. } => self.icons.microphone_muted,
            _ => self.icons.microphone,
        };
        crate::microphone::text(&snapshot, icon, &self.visibility)
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        Some((
            "Microphone".into(),
            crate::microphone::detail(&self.monitor.snapshot()),
        ))
    }
    fn control(&mut self, input: Input) -> Option<Control> {
        let (key, program, args): (&str, &str, &[&str]) = match input {
            Input::Right => ("mic-mute", "niructl", &["audio", "mic-mute"]),
            Input::ScrollUp => ("mic-level", "niructl", &["audio", "mic-level", "up"]),
            Input::ScrollDown => ("mic-level", "niructl", &["audio", "mic-level", "down"]),
            Input::Middle => ("mic-selector", "nirulauncher", &["--microphone"]),
        };
        let control = Some((
            program.into(),
            args.iter().map(|arg| (*arg).into()).collect(),
        ));
        if matches!(input, Input::Middle) {
            Some(Control::ui(key, control))
        } else {
            Some(Control::run(key, control))
        }
    }
    fn controls(&self) -> Option<Control> {
        Some(Control::ui(
            "mic-controls",
            Some(("nirulauncher".into(), vec!["--microphone".into()])),
        ))
    }
    fn actions(&mut self) -> Vec<Action> {
        let (percent, muted) = match self.monitor.snapshot() {
            crate::microphone::Snapshot::Ready { percent, muted, .. } => (percent, muted),
            _ => return Vec::new(),
        };
        let mut rows = vec![Action::toggle(
            if muted {
                crate::menus::label(crate::nf::MIC, "Unmute the microphone")
            } else {
                crate::menus::label(crate::nf::MIC_MUTE, "Mute the microphone")
            },
            "mic-mute",
            "niructl",
            &["audio", "mic-mute", if muted { "off" } else { "on" }],
        )];
        rows.extend(crate::menus::extra::mic_levels(percent, muted));
        if command_present("niructl") {
            rows.extend(crate::menus::extra::mic_test());
        }
        crate::menus::section(
            &mut rows,
            "Input devices",
            device_rows(&self.sources.get(), "source"),
        );
        crate::menus::finish(rows, "microphone")
    }
    fn controlled(&mut self) {
        self.sources.kick();
    }
}

/// One audio device as `niructl audio outputs` lists it: `*38<TAB>Name`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Device {
    id: String,
    name: String,
    default: bool,
}

pub(crate) fn parse_devices(text: &str) -> Vec<Device> {
    text.lines()
        .filter_map(|line| {
            let (id, name) = line.split_once('\t')?;
            let default = id.starts_with('*');
            let id = id.trim_start_matches('*').trim();
            (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then(|| Device {
                id: id.to_string(),
                name: name.trim().to_string(),
                default,
            })
        })
        .collect()
}

/// The devices of one kind (`outputs` or `sources`), fetched only when a
/// panel asks for them: on a worker, never while idle, and the first panel
/// waits at most a moment for the answer.
/// When the list was read, the list, and whether a read is under way.
type DeviceState = (Option<Instant>, Vec<Device>, bool);

pub(crate) struct DeviceList {
    kind: &'static str,
    state: Arc<(Mutex<DeviceState>, std::sync::Condvar)>,
}

pub(crate) fn device_list(kind: &'static str) -> DeviceList {
    DeviceList {
        kind,
        state: Arc::new((
            Mutex::new((None, Vec::new(), false)),
            std::sync::Condvar::new(),
        )),
    }
}

impl DeviceList {
    /// The list, refreshed in the background when it is older than a few
    /// seconds (or was never read: then wait up to 400 ms for it).
    pub(crate) fn get(&self) -> Vec<Device> {
        let (lock, done) = &*self.state;
        let Ok(mut st) = lock.lock() else {
            return Vec::new();
        };
        let stale = st.0.is_none_or(|t| t.elapsed() > Duration::from_secs(5));
        if stale && !st.2 {
            st.2 = true;
            let shared = self.state.clone();
            let kind = self.kind;
            let _ = std::thread::Builder::new()
                .name("nirubar-devices".into())
                .spawn(move || {
                    let list = crate::probe::run(
                        "niructl",
                        &["audio", kind],
                        &[],
                        Duration::from_secs(3),
                        16 * 1024,
                    )
                    .filter(|out| out.status.success())
                    .map(|out| parse_devices(&String::from_utf8_lossy(&out.stdout)))
                    .unwrap_or_default();
                    let (lock, done) = &*shared;
                    if let Ok(mut st) = lock.lock() {
                        *st = (Some(Instant::now()), list, false);
                    }
                    done.notify_all();
                });
        }
        if st.0.is_none() {
            if let Ok((woken, _)) =
                done.wait_timeout_while(st, Duration::from_millis(400), |s| s.0.is_none())
            {
                st = woken;
            } else {
                return Vec::new();
            }
        }
        st.1.clone()
    }

    /// Read again on the next look (after a device was chosen).
    pub(crate) fn kick(&self) {
        if let Ok(mut st) = self.state.0.lock() {
            st.0 = st.0.map(|_| Instant::now() - Duration::from_secs(60));
        }
    }
}

/// The output icon for a device name: headphones, HDMI, Bluetooth or the
/// speaker.
fn device_icon(name: &str) -> char {
    let n = name.to_lowercase();
    if n.contains("headset") || n.contains("headphone") || n.contains("airpods") {
        crate::nf::OUTPUT_HEADPHONES
    } else if n.contains("hdmi") || n.contains("displayport") {
        crate::nf::OUTPUT_HDMI
    } else if n.contains("bluez") || n.contains("bluetooth") {
        crate::nf::OUTPUT_BLUETOOTH
    } else {
        crate::nf::OUTPUT_SPEAKER
    }
}

/// A row per device to switch to, when there is more than one.
fn device_rows(devices: &[Device], verb: &str) -> Vec<Action> {
    if devices.len() < 2 {
        return Vec::new();
    }
    devices
        .iter()
        .take(8)
        .map(|d| {
            let label: String = d.name.chars().take(34).collect();
            let icon = if verb == "source" {
                crate::nf::MIC_DEVICE
            } else {
                device_icon(&d.name)
            };
            Action::toggle(
                crate::menus::pick(icon, d.default, &label),
                "audio-device",
                "niructl",
                &["audio", verb, &d.id],
            )
        })
        .collect()
}

impl Module for Volume {
    fn name(&self) -> &'static str {
        "volume"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // The audio monitor wakes the bar on every change.
        Refresh::OnChange
    }
    fn render(&mut self) -> String {
        match self.sample.snapshot() {
            Some(v) => av::volume_text(&v, &self.icons),
            // No audio server answers. Showing the speaker with a dash says
            // "the module is here, the sound is not", which is truer than the
            // silence of a module that vanishes.
            None => format!("{} --", self.icons.muted),
        }
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        let lines = match self.sample.snapshot() {
            Some(v) => vec![
                if v.muted {
                    "muted".to_string()
                } else {
                    format!("{}%", v.percent)
                },
                format!(
                    "microphone: {}",
                    match self.sample.mic_muted() {
                        Some(true) => "muted",
                        Some(false) => "on",
                        None => "unknown",
                    }
                ),
                "scroll: louder or softer (up to 100%)".to_string(),
                "right-click: mute · middle-click: microphone".to_string(),
            ],
            None => vec![
                "no audio server answers".to_string(),
                String::new(),
                "on Void the session starts PipeWire at login".to_string(),
                "elsewhere check: wpctl status".to_string(),
            ],
        };
        Some(("Volume".into(), lines))
    }
    fn control(&mut self, input: Input) -> Option<Control> {
        match input {
            Input::Right => Some(Control::run("volume-mute", av::Volume::mute_command())),
            Input::Middle => Some(Control::run("mic-mute", av::Volume::mic_mute_command())),
            Input::ScrollUp => Some(Control::run("volume-up", av::Volume::step_command(5))),
            Input::ScrollDown => Some(Control::run("volume-down", av::Volume::step_command(-5))),
        }
    }
    fn step(&mut self, delta: i32) -> Option<Control> {
        let command = av::Volume::step_capped(delta.clamp(-20, 20) * 5)?;
        Some(Control::run("volume-step", Some(command)))
    }
    fn actions(&mut self) -> Vec<Action> {
        let Some(v) = self.sample.snapshot() else {
            return Vec::new();
        };
        let mut mute = Action::from_control(
            if v.muted {
                crate::menus::label(crate::nf::VOLUME_HIGH, "Unmute")
            } else {
                crate::menus::label(crate::nf::VOLUME_MUTE, "Mute")
            },
            Some(Control::run("volume-mute", av::Volume::mute_command())),
        );
        mute.stay = true;
        let mut rows = vec![mute];
        for level in [25u32, 50, 75, 100] {
            if let Some(cmd) = av::Volume::set_command(level) {
                let mut a = Action::from_control(
                    crate::menus::level(!v.muted && v.percent == level, &format!("{level}%")),
                    Some(Control::run("volume-set", Some(cmd))),
                );
                a.stay = true;
                rows.push(a);
            }
        }
        crate::menus::section(
            &mut rows,
            "Output devices",
            device_rows(&self.outputs.get(), "output"),
        );
        if command_present("pavucontrol") {
            rows.push(Action::ui(
                crate::menus::label(crate::nf::MIXER, "Mixer…"),
                "mixer",
                "pavucontrol",
                &[],
            ));
        }
        crate::menus::finish(rows, "sound")
    }
    fn controlled(&mut self) {
        self.outputs.kick();
    }
}

/// Placeholder for the drawn music mark. The em space keeps the layout honest
/// where the text width is measured; the bar paints shapes over it.
pub struct Media {
    sample: crate::media_monitor::Monitor,
    /// Selected MPRIS player; None follows the active player.
    pub player: Option<String>,
    /// Appearance contract: stop non-essential title movement.
    pub reduced_motion: bool,
    pub music: &'static str,
    /// Scrolls a long title instead of cutting it off.
    pub scroller: crate::scroll::Scroller,
    /// Where the track is, 0..=1, for the thin line under the title.
    ///
    /// It follows the track, so it moves even while the title rests at its
    /// beginning: something small that tells you the player is alive.
    pub progress: Option<f32>,
}

impl Media {
    pub fn new(
        player: Option<String>,
        reduced_motion: bool,
        music: &'static str,
        width: usize,
    ) -> Self {
        let sample = crate::media_monitor::Monitor::new(player.clone());
        Self {
            sample,
            player,
            reduced_motion,
            music,
            scroller: crate::scroll::Scroller::new(width),
            progress: None,
        }
    }

    fn select_player(&mut self, player: Option<String>) {
        self.player = player.clone();
        self.sample.select(player);
    }
}

/// The part of the track line the bar shows now. Kept still (reduced
/// motion, frugal mode on battery), a long line is cut to `media_width` with
/// an ellipsis: drawn whole, it crowded other modules off the bar.
fn media_window(scroller: &crate::scroll::Scroller, m: &av::Media, still: bool) -> String {
    let full = m.line(usize::MAX);
    if !scroller.needs_scroll(&full) {
        full
    } else if still {
        m.line(scroller.visible())
    } else {
        scroller.frame(&full)
    }
}

impl Module for Media {
    fn name(&self) -> &'static str {
        "media"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // The playerctl follower wakes the bar (once a second while playing,
        // for the progress line); a moving title has its own frame timer.
        Refresh::OnChange
    }
    fn render(&mut self) -> String {
        let Some(m) = self.sample.snapshot() else {
            // Nothing plays: let the next track start from its beginning, and
            // stop asking the bar to repaint.
            self.scroller.observe("");
            self.progress = None;
            return String::new();
        };
        self.progress = m
            .position
            .and_then(|(pos, len)| (len > 0).then(|| (pos as f32 / len as f32).clamp(0.0, 1.0)));
        let full = m.line(usize::MAX);
        // The scroller compares this string to decide whether the track
        // changed, so the icon and the scroll window must not be part of it.
        // Including them (as the first version did) made every frame look like
        // a new track: the position reset to the start and the title froze.
        self.scroller.observe(&full);
        let still = self.reduced_motion || status::frugal_on();
        format!("{} {}", self.music, media_window(&self.scroller, &m, still))
    }
    fn scrolling(&self) -> bool {
        // Playback position is sampled once/second. Only moving text needs
        // the animation cadence; reduced motion keeps it still.
        !self.reduced_motion && !status::frugal_on() && self.scroller.moving()
    }
    fn progress(&self) -> Option<f32> {
        self.progress
    }
    fn relevant(&self) -> Option<bool> {
        Some(self.sample.snapshot().is_some_and(|m| m.playing))
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        let players = av::Media::players();
        let lines = match self.sample.snapshot() {
            Some(m) => vec![
                m.title.clone(),
                m.artist.clone(),
                String::new(),
                if m.playing {
                    "playing".to_string()
                } else {
                    "paused".to_string()
                },
                format!("player: {}", self.player.as_deref().unwrap_or("active")),
                String::new(),
                "right-click: play/pause".to_string(),
                "scroll: previous / next track".to_string(),
                "middle-click: next MPRIS player".to_string(),
            ],
            None => vec![
                "no player running".to_string(),
                String::new(),
                "a player must support MPRIS, for example mpv, VLC or Firefox".to_string(),
                "install playerctl to expose player controls".to_string(),
            ],
        };
        if !players.is_empty() {
            let mut lines = lines;
            lines.push(String::new());
            lines.push(format!("players: {}", players.join(", ")));
            return Some(("Media".into(), lines));
        }
        Some(("Media".into(), lines))
    }
    fn control(&mut self, input: Input) -> Option<Control> {
        let player = self.player.as_deref();
        match input {
            Input::Right => Some(Control::run(
                "media-playpause",
                Some(av::player_command(player, "play-pause")),
            )),
            Input::ScrollUp => Some(Control::run(
                "media-previous",
                Some(av::player_command(player, "previous")),
            )),
            Input::ScrollDown => Some(Control::run(
                "media-next",
                Some(av::player_command(player, "next")),
            )),
            Input::Middle => {
                let players = av::Media::players();
                if players.is_empty() {
                    return None;
                }
                let next = match self.player.as_deref() {
                    Some(current) => players
                        .iter()
                        .position(|player| player == current)
                        .map(|index| (index + 1) % players.len())
                        .unwrap_or(0),
                    None => 0,
                };
                self.select_player(Some(players[next].clone()));
                // Player selection changes what the next render reads.
                Some(Control::run("media-player", None))
            }
        }
    }
    fn actions(&mut self) -> Vec<Action> {
        if self.sample.snapshot().is_none() {
            return Vec::new();
        }
        let player = self.player.clone();
        let row = |label: &str, verb: &str| {
            let mut a = Action::from_control(
                label,
                Some(Control::run(
                    "media-action",
                    Some(av::player_command(player.as_deref(), verb)),
                )),
            );
            a.stay = true;
            a
        };
        vec![
            row(
                &crate::menus::label(crate::nf::PLAY_PAUSE, "Play or pause"),
                "play-pause",
            ),
            row(&crate::menus::label(crate::nf::NEXT, "Next"), "next"),
            row(
                &crate::menus::label(crate::nf::PREV, "Previous"),
                "previous",
            ),
        ]
    }
}

pub struct Updates {
    pub icons: status::Icons,
    pub terminal: Vec<String>,
    pub every: std::time::Duration,
    /// Also show NIRUX releases. Off when the bar has `niruxupdate` too, so the
    /// same notice (and its sound) is not shown twice.
    pub nirux: bool,
}

impl Module for Updates {
    fn name(&self) -> &'static str {
        "updates"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // The counts are cached files (watched) refreshed by checks that
        // are started from here when due: look each minute.
        Refresh::Minute
    }
    fn watches(&self) -> Vec<crate::watch::Watch> {
        let mut watches = vec![crate::watch::Watch::Folder(cache_dir("nirubar"))];
        watches.extend(
            crate::nirux_update::folders()
                .into_iter()
                .map(crate::watch::Watch::Folder),
        );
        watches
    }
    fn render(&mut self) -> String {
        let mut parts = Vec::new();
        if let Some(n) = updates::cached(self.every) {
            let text = updates::text(n, self.icons.updates);
            if !text.is_empty() {
                parts.push(text);
            }
        }
        if !self.nirux {
            return parts.join("  ");
        }
        if let Some(version) = crate::nirux_update::activation_pending() {
            parts.push(crate::nirux_update::activation_text(
                Some(&version),
                self.icons.updates,
            ));
        } else if let Some(latest) = crate::nirux_update::available() {
            crate::nirux_update::play_update_sound(&latest);
            parts.push(crate::nirux_update::text(
                Some(&latest),
                self.icons.download,
            ));
        }
        parts.join("  ")
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        let manager = updates::Manager::detect();
        let how = match manager {
            updates::Manager::Xbps => "sudo xbps-install -Su",
            updates::Manager::Pacman => "sudo pacman -Syu",
            updates::Manager::Apt => "sudo apt upgrade",
            updates::Manager::Unknown => "no package manager found",
        };
        let mut lines = vec![
            // The cached answer: a click must not wait for the package
            // manager either.
            match updates::cached(self.every) {
                Some(0) => "everything is up to date".to_string(),
                Some(1) => "1 package can be upgraded".to_string(),
                Some(n) => format!("{n} packages can be upgraded"),
                None if manager == updates::Manager::Unknown => {
                    "cannot read the package database".to_string()
                }
                None => "checking the package database, try again shortly".to_string(),
            },
            String::new(),
            how.to_string(),
        ];
        if !self.nirux {
            return Some(("Updates".into(), lines));
        }
        if let Some(version) = crate::nirux_update::activation_pending() {
            lines.push(format!("NIRUX {version} is installed"));
            lines.push("log out and back in to activate it".into());
        } else if let Some(latest) = crate::nirux_update::available() {
            lines.push(format!("NIRUX {latest} is available"));
        }
        Some(("Updates".into(), lines))
    }
    fn actions(&mut self) -> Vec<Action> {
        let mut rows = Vec::new();
        if let Some(cmd) = self_command(&["--check-updates"]) {
            let mut a = Action::from_control(
                crate::menus::label(crate::nf::REFRESH, "Check now"),
                Some(Control::run("updates-check", Some(cmd))),
            );
            a.stay = true;
            rows.push(a);
        }
        let upgrade = match updates::Manager::detect() {
            updates::Manager::Xbps => Some("sudo xbps-install -Su"),
            updates::Manager::Pacman => Some("sudo pacman -Syu"),
            updates::Manager::Apt => Some("sudo apt update && sudo apt upgrade"),
            updates::Manager::Unknown => None,
        };
        if let Some(how) = upgrade {
            rows.push(Action::from_control(
                crate::menus::label(crate::nf::PACKAGE, "Upgrade the system in a terminal…"),
                Some(Control::ui(
                    "updates-upgrade",
                    crate::disk::terminal_command(
                        &self.terminal,
                        &format!("{how}; nirubar --check-updates"),
                    ),
                )),
            ));
        }
        if self.nirux && crate::nirux_update::available().is_some() && command_present("nirux") {
            rows.push(Action::from_control(
                crate::menus::label(crate::nf::NIRUX_UPDATE, "Update NIRUX in a terminal…"),
                Some(Control::ui(
                    "nirux-update",
                    crate::disk::terminal_command(&self.terminal, "nirux update"),
                )),
            ));
        }
        rows
    }
}

/// Disk space warning. Hidden until `/` or `$HOME` is at least `warn`
/// percent full, then a red disk mark with the percentage. The panel lists
/// both filesystems; it lists the biggest folders and offers `nirux clean` (after a Confirm).
pub struct Disk {
    pub icons: status::Icons,
    pub warn: u8,
    pub terminal: Vec<String>,
    /// The biggest folders and what `nirux clean` can free, measured only
    /// while the panel is open.
    probes: crate::menus::disk::Probes,
}

impl Module for Disk {
    fn name(&self) -> &'static str {
        "disk"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // Sampled by its own thread, which wakes the bar on a change.
        Refresh::OnChange
    }
    fn render(&mut self) -> String {
        let usages = crate::disk::snapshot();
        // Nearly full (95 % or more, or past a higher warning): Solid.
        let full = !crate::disk::over(&usages, self.warn.max(95)).is_empty();
        let icon = if full {
            self.icons.disk_full
        } else {
            self.icons.disk
        };
        crate::disk::text(&usages, self.warn, icon)
    }
    fn tint(&self) -> Tint {
        Tint::Alert
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        Some((
            "Disk space".into(),
            crate::disk::detail(
                &crate::disk::snapshot(),
                self.warn,
                command_present("nirux"),
            ),
        ))
    }
    fn actions(&mut self) -> Vec<Action> {
        use crate::menus::disk;
        let can_clean = command_present("nirux");
        // "Clean up…" was chosen: this opening shows Confirm and Cancel once.
        let confirming = crate::menus::memo(disk::MEMO, Duration::from_secs(120)).is_some();
        if confirming {
            let _ = crate::menus::set_memo(disk::MEMO, "");
        }
        let clean = if can_clean {
            self.probes.clean.get()
        } else {
            None
        };
        disk::rows(
            self.probes.folders.get().as_deref(),
            clean.as_deref(),
            can_clean,
            confirming,
            crate::disk::terminal_command(&self.terminal, "nirux clean --yes"),
        )
    }
    fn menu_changed(&mut self) -> bool {
        self.probes.folders.take_changed() | self.probes.clean.take_changed()
    }
    fn controlled(&mut self) {
        self.probes.clean.kick();
    }
}

/// Removable drives (USB sticks, SD cards, external disks). Hidden while
/// none is attached. Opening and ejecting run in `nirubar --drives`, a
/// process of their own, so a busy drive never holds the bar.
pub struct Drives {
    pub icons: status::Icons,
    monitor: crate::drives::Monitor,
}

impl Drives {
    pub fn new(icons: status::Icons) -> Self {
        Self {
            icons,
            monitor: crate::drives::Monitor::new(),
        }
    }
}

fn self_command(args: &[&str]) -> Option<(String, Vec<String>)> {
    let exe = std::env::current_exe().ok()?;
    Some((
        exe.to_string_lossy().into_owned(),
        args.iter().map(|a| a.to_string()).collect(),
    ))
}

impl Module for Drives {
    fn name(&self) -> &'static str {
        "drives"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // UDisks2 signals wake the bar (the sampler thread); a test fixture
        // is read every second.
        match self.monitor {
            crate::drives::Monitor::Watched(_) => Refresh::OnChange,
            crate::drives::Monitor::Fixture(_) => Refresh::EverySecond,
        }
    }
    fn render(&mut self) -> String {
        crate::drives::text(&self.monitor.volumes(), self.icons.drives)
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        Some((
            "Drives".into(),
            crate::drives::detail(&self.monitor.volumes()),
        ))
    }
    fn control(&mut self, input: Input) -> Option<Control> {
        match input {
            Input::Right => Some(Control::ui(
                "drives-eject",
                self_command(&["--drives", "eject"]),
            )),
            Input::Middle => Some(Control::ui(
                "drives-open",
                self_command(&["--drives", "open"]),
            )),
            _ => None,
        }
    }
    fn actions(&mut self) -> Vec<Action> {
        crate::menus::extra::drives(&self.monitor.volumes())
    }
}

/// Focus and egg timer; the state is shared by every bar (see `timer.rs`).
pub struct TimerModule {
    pub icons: status::Icons,
    timer: crate::timer::Timer,
    /// Minutes typed in the open panel, started with Return.
    typed: String,
    /// The timer ran at the last render (it then repaints each second).
    running: bool,
}

/// A digit from an X keycode: the number row and the keypad.
fn digit_of(keycode: u8) -> Option<u32> {
    match keycode {
        10..=18 => Some(u32::from(keycode) - 9),
        19 | 90 => Some(0),
        87 => Some(1),
        88 => Some(2),
        89 => Some(3),
        83 => Some(4),
        84 => Some(5),
        85 => Some(6),
        79 => Some(7),
        80 => Some(8),
        81 => Some(9),
        _ => None,
    }
}

fn timer_command(args: &[&str]) -> Option<Control> {
    let mut all = vec!["--timer"];
    all.extend_from_slice(args);
    self_command(&all).map(|c| Control::run("timer-action", Some(c)))
}

impl Module for TimerModule {
    fn name(&self) -> &'static str {
        "timer"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // A running timer counts down each second; the chosen length shows
        // for a moment after a scroll; otherwise the shared state file only
        // changes when someone acts (watched, see `watches`).
        if self.running {
            return Refresh::EverySecond;
        }
        match self.timer.adjusted {
            Some(at) if at.elapsed() < Duration::from_secs(3) => {
                Refresh::At(at + Duration::from_secs(3))
            }
            _ => Refresh::OnChange,
        }
    }
    fn watches(&self) -> Vec<crate::watch::Watch> {
        vec![crate::watch::Watch::Folder(crate::timer::state_folder())]
    }
    fn render(&mut self) -> String {
        self.running = self.timer.running();
        self.timer.text(self.icons.timer, self.icons.pause)
    }
    fn tint(&self) -> Tint {
        if self.timer.running() {
            Tint::Accent
        } else {
            Tint::Normal
        }
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        let mut lines = self.timer.detail();
        if !self.typed.is_empty() {
            lines.insert(0, format!("start {} min: press Return", self.typed));
        }
        Some(("Timer".into(), lines))
    }
    fn actions(&mut self) -> Vec<Action> {
        use crate::timer::Run;
        let state = crate::timer::load(&self.timer.settings);
        let row = |label: String, args: &[&str]| Action {
            label,
            control: timer_command(args),
            stay: true,
            ..Action::default()
        };
        match state.run {
            Run::Idle => {
                let mut rows = Vec::new();
                let mut presets = vec![5u32, 15, 25, 45, 60];
                if !presets.contains(&state.minutes) {
                    presets.insert(0, state.minutes);
                }
                for m in presets {
                    let label = if m == state.minutes {
                        format!("Start {m} min (last used)")
                    } else {
                        format!("Start {m} min")
                    };
                    rows.push(row(label, &["start", &m.to_string()]));
                }
                rows
            }
            Run::Running { .. } => vec![
                row("Pause".into(), &["pause"]),
                row("5 minutes more".into(), &["add", "5"]),
                row("1 minute more".into(), &["add", "1"]),
                row("5 minutes less".into(), &["add", "-5"]),
                row("Stop and reset".into(), &["reset"]),
            ],
            Run::Paused { .. } => vec![
                row("Resume".into(), &["start"]),
                row("5 minutes more".into(), &["add", "5"]),
                row("Stop and reset".into(), &["reset"]),
            ],
        }
    }
    fn panel_key(&mut self, keycode: u8) -> PanelKey {
        if let Some(d) = digit_of(keycode) {
            if self.typed.len() < 3 && !(self.typed.is_empty() && d == 0) {
                self.typed.push(char::from_digit(d, 10).unwrap_or('0'));
            }
            return PanelKey::Refresh;
        }
        match keycode {
            // BackSpace
            22 if !self.typed.is_empty() => {
                self.typed.pop();
                PanelKey::Refresh
            }
            // Return / KP_Enter with typed minutes
            36 | 104 if !self.typed.is_empty() => {
                let m: u32 = self.typed.parse().unwrap_or(0);
                self.typed.clear();
                match m.clamp(1, crate::timer::MAX_MINUTES) {
                    m if m > 0 => timer_command(&["start", &m.to_string()])
                        .map_or(PanelKey::Refresh, PanelKey::Run),
                    _ => PanelKey::Refresh,
                }
            }
            // Space: start, pause or resume
            65 => timer_command(&["toggle"]).map_or(PanelKey::Ignored, PanelKey::Run),
            _ => PanelKey::Ignored,
        }
    }
    fn control(&mut self, input: Input) -> Option<Control> {
        use crate::timer::Action;
        let action = match input {
            Input::Right => Action::Toggle,
            Input::Middle => Action::Reset,
            Input::ScrollUp => Action::Longer,
            Input::ScrollDown => Action::Shorter,
        };
        crate::timer::act(action, &self.timer.settings);
        if matches!(input, Input::ScrollUp | Input::ScrollDown) {
            self.timer.adjusted = Some(Instant::now());
        }
        // A small file write; the bar repaints right after.
        None
    }
}

/// Battery of connected Bluetooth devices; hidden without one.
pub struct Headset {
    pub icons: status::Icons,
    monitor: crate::headset::Monitor,
    /// The audio outputs (headset or speakers), read while the panel is open.
    outputs: DeviceList,
}

impl Module for Headset {
    fn name(&self) -> &'static str {
        "headset"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // BlueZ signals wake the bar (the sampler thread); a test fixture is
        // read every second.
        match self.monitor {
            crate::headset::Monitor::Watched(_) => Refresh::OnChange,
            crate::headset::Monitor::Fixture(_) => Refresh::EverySecond,
        }
    }
    fn render(&mut self) -> String {
        let devices = self.monitor.devices();
        let icon = if crate::headset::low(&devices) {
            self.icons.headset_low
        } else {
            self.icons.headset
        };
        crate::headset::text(&devices, icon)
    }
    fn tint(&self) -> Tint {
        if crate::headset::low(&self.monitor.devices()) {
            Tint::Alert
        } else {
            Tint::Normal
        }
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        Some((
            "Device batteries".into(),
            crate::headset::detail(&self.monitor.devices()),
        ))
    }
    fn actions(&mut self) -> Vec<Action> {
        // Sound to the headset or the speakers.
        if !command_present("niructl") {
            return Vec::new();
        }
        let mut rows = Vec::new();
        crate::menus::section(
            &mut rows,
            "Play sound on",
            device_rows(&self.outputs.get(), "output"),
        );
        crate::menus::finish(rows, "bluetooth")
    }
    fn controlled(&mut self) {
        self.outputs.kick();
    }
    fn control(&mut self, input: Input) -> Option<Control> {
        match input {
            Input::Middle => Some(Control::ui(
                "bluetooth-selector",
                Some(("nirulauncher".into(), vec!["--bluetooth".into()])),
            )),
            _ => None,
        }
    }
    fn controls(&self) -> Option<Control> {
        Some(Control::ui(
            "bluetooth-controls",
            Some(("nirulauncher".into(), vec!["--bluetooth".into()])),
        ))
    }
}

/// Programs that still run from an older NIRUX version; hidden when none.
///
/// A left click runs `nirux stale restart` (it restarts the ones NIRUX can
/// and names the ones to reopen); a right click opens the list.
pub struct Restart {
    pub icons: status::Icons,
    monitor: crate::restart::Monitor,
    pub terminal: Vec<String>,
}

impl Module for Restart {
    fn name(&self) -> &'static str {
        "restart"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // The check runs on a worker when due (eight seconds after start,
        // then every ten minutes) and wakes the bar when it has answered.
        match self.monitor.next_due() {
            Some(at) => Refresh::At(at),
            None => Refresh::OnChange,
        }
    }
    fn render(&mut self) -> String {
        crate::restart::label(&self.monitor.entries(), self.icons.restart)
    }
    fn tint(&self) -> Tint {
        Tint::Alert
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        Some((
            "Restart needed".into(),
            crate::restart::detail(&self.monitor.entries()),
        ))
    }
    fn controls(&self) -> Option<Control> {
        // Long-lived: an in-place restart must never be cut off by the short
        // control timeout. The key keeps a second click from running it twice.
        Some(Control::ui(
            "nirux-stale-restart",
            Some(("nirux".into(), vec!["stale".into(), "restart".into()])),
        ))
    }
    fn controlled(&mut self) {
        self.monitor.check_in(crate::restart::AFTER_CLICK);
    }
    fn panel_on_right(&self) -> bool {
        true
    }
    fn actions(&mut self) -> Vec<Action> {
        if self.monitor.entries().is_empty() || !command_present("nirux") {
            return Vec::new();
        }
        // The panel's own action (a left click runs it too), so the bar
        // adds no second row for it.
        let mut restart = Action::from_control(
            crate::menus::label(crate::nf::RESTART_NEEDED, "Restart them now"),
            self.controls(),
        );
        if let Some(c) = restart.control.as_mut() {
            c.key = crate::menu::MORE_KEY.into();
        }
        let mut rows = vec![restart];
        rows.extend(crate::menus::extra::whats_new_row(&self.terminal));
        rows
    }
}

/// A newer NIRUX release than the one installed.
///
/// Silent when there is nothing to say, so the bar looks the same on a machine
/// that is up to date and on one that has no suite installed.
pub struct NiruxUpdate {
    pub icons: status::Icons,
    pub terminal: Vec<String>,
}

impl Module for NiruxUpdate {
    fn name(&self) -> &'static str {
        "niruxupdate"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        Refresh::Minute
    }
    fn watches(&self) -> Vec<crate::watch::Watch> {
        crate::nirux_update::folders()
            .into_iter()
            .map(crate::watch::Watch::Folder)
            .collect()
    }
    fn render(&mut self) -> String {
        if let Some(version) = crate::nirux_update::activation_pending() {
            return crate::nirux_update::activation_text(Some(&version), self.icons.updates);
        }
        let latest = crate::nirux_update::available();
        if let Some(version) = latest.as_deref() {
            crate::nirux_update::play_update_sound(version);
        }
        crate::nirux_update::text(latest.as_deref(), self.icons.download)
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        if let Some(version) = crate::nirux_update::activation_pending() {
            return Some((
                "NIRUX activation".into(),
                vec![
                    format!("NIRUX {version} is installed"),
                    "log out and back in to activate it".into(),
                ],
            ));
        }
        let latest = crate::nirux_update::available()?;
        let mut lines = vec![format!("version {latest} is available")];
        let notes = crate::nirux_update::notes(&latest);
        if !notes.is_empty() {
            lines.push(String::new());
            lines.push("what's new:".into());
            lines.extend(notes.into_iter().map(|n| format!("· {n}")));
        }
        lines.extend([
            String::new(),
            "update when you can log out afterwards".into(),
        ]);
        if let Some(on) = crate::nirux_update::nightly() {
            lines.push(if on {
                "or tonight's update does it (03:00, locked)".into()
            } else {
                "the nightly update is off".into()
            });
        }
        Some(("NIRUX update".into(), lines))
    }
    fn actions(&mut self) -> Vec<Action> {
        if crate::nirux_update::activation_pending().is_some() {
            return Vec::new();
        }
        if crate::nirux_update::available().is_none() || !command_present("nirux") {
            return Vec::new();
        }
        let nightly = crate::nirux_update::nightly();
        crate::menus::extra::nirux_update(
            crate::disk::terminal_command(&self.terminal, "nirux update"),
            command_present("niructl"),
            nightly,
            crate::disk::terminal_command(&self.terminal, "nirux autoupdate enable"),
        )
    }
}

/// How long the machine has been up, and how the memory and disk look.
pub struct Uptime {
    pub icons: status::Icons,
}

impl Module for Uptime {
    fn name(&self) -> &'static str {
        "uptime"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        match ambient::uptime_text() {
            // The clock icon sits before the age, the way the battery icon
            // sits before a percentage: same family, so the bar reads as one
            // set rather than three unrelated strings.
            Some(t) => format!("{} {t}", self.icons.uptime),
            None => String::new(),
        }
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        let mut lines = Vec::new();
        match ambient::uptime_text() {
            Some(t) => lines.push(format!("up {t}")),
            None => lines.push("cannot read /proc/uptime".to_string()),
        }
        lines.push(String::new());
        lines.push(match crate::pulse::memory_percent() {
            Some(m) => format!("memory in use: {m}%"),
            None => "memory: unknown".to_string(),
        });
        lines.push(match crate::pulse::disk_percent() {
            Some(d) => format!("fullest filesystem: {d}% used"),
            None => "disk: unknown".to_string(),
        });
        Some(("Uptime".into(), lines))
    }
}

#[derive(Default)]
struct PulseState {
    samples: Vec<crate::pulse::Sample>,
    latest: crate::pulse::Sample,
}

/// A small graph of CPU and memory, drawn with block characters.
///
/// Sampling runs on one bounded worker thread: `/proc`, statvfs and filesystem
/// scans never execute inside rendering or input handling.
pub struct Pulse {
    state: std::sync::Arc<std::sync::Mutex<PulseState>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
    width: usize,
    pub icons: status::Icons,
    pub terminal: Vec<String>,
}

impl Pulse {
    pub fn new(width: usize, icons: status::Icons) -> Self {
        let state = std::sync::Arc::new(std::sync::Mutex::new(PulseState::default()));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_state = state.clone();
        let worker_stop = stop.clone();
        let worker = std::thread::Builder::new()
            .name("nirubar-load".into())
            .spawn(move || {
                let mut previous = crate::pulse::CpuCounters::read().unwrap_or_default();
                let mut disk = 0u8;
                let mut disk_at: Option<Instant> = None;
                while !worker_stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let now = crate::pulse::CpuCounters::read().unwrap_or_default();
                    // Filesystems fill slowly: a look once a minute.
                    if disk_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(60)) {
                        disk = crate::pulse::disk_percent().unwrap_or(0);
                        disk_at = Some(Instant::now());
                    }
                    let sample = crate::pulse::sample(&now, &previous, disk);
                    previous = now;
                    if let Ok(mut state) = worker_state.lock() {
                        state.latest = sample;
                        state.samples.push(sample);
                        if state.samples.len() > 240 {
                            state.samples.remove(0);
                        }
                    }
                    // One wake-up a second; Drop unparks the thread to end it.
                    std::thread::park_timeout(std::time::Duration::from_secs(1));
                }
            })
            .ok();
        Self {
            state,
            stop,
            worker,
            width: width.clamp(6, 60),
            icons,
            terminal: Vec::new(),
        }
    }

    fn latest(&self) -> crate::pulse::Sample {
        self.state.lock().map(|s| s.latest).unwrap_or_default()
    }

    #[cfg(test)]
    fn sample_count(&self) -> usize {
        self.state.lock().map(|s| s.samples.len()).unwrap_or(0)
    }
}

impl Drop for Pulse {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

impl Module for Pulse {
    fn name(&self) -> &'static str {
        "pulse"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        format!(
            "{} {}",
            self.icons.cpu,
            crate::pulse::summary(self.latest())
        )
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        let sample = self.latest();
        let samples = self
            .state
            .lock()
            .map(|s| s.samples.clone())
            .unwrap_or_default();
        let rows = crate::pulse::graph_rows(&samples, self.width.min(40));
        let temp = if sample.temp > 0 {
            format!("   {}°C", sample.temp)
        } else {
            String::new()
        };
        Some((
            "Load".into(),
            vec![
                format!(
                    "cpu {}%{temp}   memory {}%   disk {}%",
                    sample.cpu, sample.memory, sample.disk
                ),
                String::new(),
                rows[0].clone(),
                rows[1].clone(),
                rows[2].clone(),
                String::new(),
                "cpu, memory, fullest filesystem".to_string(),
                "each block covers one second".to_string(),
            ],
        ))
    }
    fn tint(&self) -> Tint {
        // Hot: red from 90 °C, the accent from 80 °C.
        match self.latest().temp {
            t if t >= 90 => Tint::Alert,
            t if t >= 80 => Tint::Accent,
            _ => Tint::Normal,
        }
    }
    fn actions(&mut self) -> Vec<Action> {
        system_monitor_actions(&self.terminal)
    }
}

/// "System monitor…": NIRUSYS (the NIRUX system monitor extra, a window of
/// its own), else btop, htop or top in a terminal; nothing without any.
pub(crate) fn system_monitor_actions(terminal: &[String]) -> Vec<Action> {
    if command_present("nirusys") {
        return vec![Action::ui(
            crate::menus::label(crate::nf::ACTIVITY, "System monitor…"),
            "system-monitor",
            "nirusys",
            &[],
        )];
    }
    let Some(tool) = ["btop", "htop", "top"]
        .into_iter()
        .find(|t| command_present(t))
    else {
        return Vec::new();
    };
    vec![Action::from_control(
        crate::menus::label(crate::nf::ACTIVITY, "System monitor…"),
        Some(Control::ui(
            "system-monitor",
            crate::disk::terminal_command(terminal, tool),
        )),
    )]
}

/// Laptop backlight level. Hidden automatically on machines without one.
pub struct Brightness {
    pub icons: status::Icons,
    /// `[brightness] device` and `dim_below_floor` from the shared config.
    pub device: String,
    pub dim_below_floor: bool,
    /// `niructl brightness list --json`, read while the panel is open.
    screens: crate::menus::OnDemand<Vec<crate::menus::brightness::Screen>>,
}

impl Brightness {
    pub fn new(icons: status::Icons, full: &crate::config::Config) -> Self {
        let b = &full.brightness;
        Self {
            icons,
            device: b
                .get("device")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            dim_below_floor: b
                .get("dim_below_floor")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            screens: crate::menus::brightness::lister(),
        }
    }

    fn percent(&self) -> Option<u32> {
        status::backlight_percent(&self.device, self.dim_below_floor)
    }
}

impl Module for Brightness {
    fn name(&self) -> &'static str {
        "brightness"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // A brightness change through sysfs or a hotkey is a backlight uevent.
        Refresh::OnChange
    }
    fn watches(&self) -> Vec<crate::watch::Watch> {
        // The software dim below the floor is a file niructl writes.
        let dim = crate::backlight::dim_path();
        let mut w = vec![crate::watch::Watch::Uevent("backlight")];
        if let Some(folder) = dim.parent() {
            w.push(crate::watch::Watch::Folder(folder.to_path_buf()));
        }
        w
    }
    fn render(&mut self) -> String {
        match self.percent() {
            Some(percent) => {
                let icon = match percent {
                    0..=33 => self.icons.brightness_levels[0],
                    34..=66 => self.icons.brightness_levels[1],
                    _ => self.icons.brightness_levels[2],
                };
                format!("{icon} {percent}%")
            }
            // A desktop without a backlight still has night light (and
            // DDC monitors when they are set up): the icon alone opens it.
            None if command_present("gammastep") => self.icons.brightness_levels[2].to_string(),
            None => String::new(),
        }
    }
    fn actions(&mut self) -> Vec<Action> {
        use crate::menus::brightness;
        let screens = if command_present("niructl") {
            self.screens.get()
        } else {
            None
        };
        let builtin = self.percent();
        crate::menus::finish(
            brightness::rows(&brightness::Input {
                screens: screens.as_deref(),
                builtin: builtin.filter(|_| command_present("niructl")),
                night_light: command_present("gammastep") && command_present("niructl"),
                night: brightness::night(),
            }),
            "displays",
        )
    }
    fn menu_changed(&mut self) -> bool {
        self.screens.take_changed()
    }
    fn controlled(&mut self) {
        self.screens.kick();
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        Some((
            "Brightness".into(),
            match self.percent() {
                Some(percent) => vec![
                    format!("{percent}%"),
                    if self.dim_below_floor && percent < crate::backlight::DIM_ZONE {
                        "below the backlight floor: dimmed in software".to_string()
                    } else {
                        String::new()
                    },
                    "laptop keys change the backlight".to_string(),
                    "Super+N toggles night light".to_string(),
                ],
                None => {
                    let screens = if command_present("niructl") {
                        self.screens.get().unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    crate::menus::brightness::status_lines(&screens, command_present("gammastep"))
                }
            },
        ))
    }
}

/// When the sun rises and sets, from `latitude` and `longitude`.
pub struct Notifications {
    pub icons: status::Icons,
    count: Cached<usize>,
}

/// NIRUNOTIFY's control socket, as `nirunotify` itself finds it.
fn nirunotify_socket() -> std::path::PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp"));
    runtime.join(format!("nirunotify-{}.sock", unsafe { libc::getuid() }))
}

/// One bounded request on the control socket (the daemon answers and
/// closes), or `None` when it is not running or does not answer in time.
fn nirunotify_request(command: &str, cap: u64) -> Option<String> {
    use std::io::{Read, Write};
    let mut stream = std::os::unix::net::UnixStream::connect(nirunotify_socket()).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .ok()?;
    stream
        .set_write_timeout(Some(Duration::from_millis(200)))
        .ok()?;
    stream.write_all(format!("{command}\n").as_bytes()).ok()?;
    let mut reply = Vec::new();
    stream.take(cap).read_to_end(&mut reply).ok()?;
    Some(String::from_utf8_lossy(&reply).into_owned())
}

/// A helper program as the fallback when NIRUNOTIFY's socket does not answer
/// (the daemon is not running): at most every 15 seconds, the last answer
/// kept in between, so a session without it does not start a process a
/// second.
fn throttled<T: Clone>(
    slot: &std::sync::Mutex<(Option<Instant>, Option<T>)>,
    run: impl FnOnce() -> Option<T>,
) -> Option<T> {
    let mut s = slot.lock().ok()?;
    if s.0.is_some_and(|t| t.elapsed() < Duration::from_secs(15)) {
        return s.1.clone();
    }
    s.0 = Some(Instant::now());
    s.1 = run();
    s.1.clone()
}

static COUNT_FALLBACK: std::sync::Mutex<(Option<Instant>, Option<usize>)> =
    std::sync::Mutex::new((None, None));
static DND_FALLBACK: std::sync::Mutex<(Option<Instant>, Option<bool>)> =
    std::sync::Mutex::new((None, None));

fn notification_count() -> Option<usize> {
    // The socket first, like the DND module: no process every second.
    if let Some(reply) = nirunotify_request("visible", 64) {
        if let Ok(count) = reply.trim().parse() {
            return Some(count);
        }
    }
    throttled(&COUNT_FALLBACK, notification_count_cli)
}

fn notification_count_cli() -> Option<usize> {
    let out = crate::probe::run(
        "nirunotify",
        &["--count"],
        &[],
        std::time::Duration::from_secs(1),
        64,
    )?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

fn history_lines(text: &str) -> Vec<String> {
    text.lines()
        .take(10)
        .map(|line| {
            let mut fields = line.splitn(4, '\t');
            let _id = fields.next();
            let app = fields.next().unwrap_or("");
            let summary = fields.next().unwrap_or("");
            let body = fields.next().unwrap_or("");
            if body.is_empty() {
                format!("{app}: {summary}")
            } else {
                format!("{app}: {summary} — {body}")
            }
        })
        .collect()
}

/// The history, read when the panel opens instead of every three seconds.
fn notification_history() -> Vec<String> {
    if let Some(reply) = nirunotify_request("history", 65536) {
        return history_lines(&reply);
    }
    let Some(out) = crate::probe::run(
        "nirunotify",
        &["--history"],
        &[],
        std::time::Duration::from_secs(1),
        65536,
    ) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    history_lines(&String::from_utf8_lossy(&out.stdout))
}

impl Notifications {
    pub fn new(icons: status::Icons) -> Self {
        Self {
            icons,
            count: Cached::new(std::time::Duration::from_secs(1), notification_count),
        }
    }
}

impl Module for Notifications {
    fn name(&self) -> &'static str {
        "notifications"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        match self.count.get() {
            Some(0) | None => String::new(),
            Some(n) => format!("{} {n}", self.icons.notifications),
        }
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        let history = notification_history();
        let lines = if history.is_empty() {
            vec!["no notifications".to_string()]
        } else {
            history
        };
        Some(("Notifications".into(), lines))
    }
    fn actions(&mut self) -> Vec<Action> {
        if !command_present("nirunotify") {
            return Vec::new();
        }
        let dnd = notification_dnd();
        vec![
            Action::ui(
                crate::menus::label(crate::nf::NOTIFICATION_CENTRE, "Notification centre…"),
                "notify-center",
                "nirunotify",
                &["--center"],
            ),
            Action::toggle(
                crate::menus::label(crate::nf::CLEAR_ALL, "Clear all"),
                "notify-clear",
                "nirunotify",
                &["--clear"],
            ),
            Action::toggle(
                if dnd == Some(true) {
                    crate::menus::label(crate::nf::BELL, "Turn Do Not Disturb off")
                } else {
                    crate::menus::label(crate::nf::DND, "Turn Do Not Disturb on")
                },
                "dnd-toggle",
                "niructl",
                &["dnd", "toggle"],
            ),
        ]
    }
    fn control(&mut self, input: Input) -> Option<Control> {
        // A right click opens the notification centre (its own window, with
        // the whole history and Open and Dismiss per notification).
        match input {
            Input::Right if command_present("nirunotify") => Some(notification_center()),
            _ => None,
        }
    }
    fn controlled(&mut self) {
        self.count.kick();
    }
}

/// NIRUNOTIFY's notification centre (`nirunotify --center`, a toggle).
fn notification_center() -> Control {
    Control::ui(
        "notify-center",
        Some(("nirunotify".into(), vec!["--center".into()])),
    )
}

/// Do Not Disturb state, backed by the NIRUNOTIFY control socket.
pub struct Dnd {
    pub icons: status::Icons,
    sample: Cached<bool>,
}

/// The whole Do Not Disturb state (meeting, hold, until when), for the
/// panel: the socket first, then `niructl dnd status`.
fn dnd_words() -> Option<crate::menus::dnd::Dnd> {
    let words = read_dnd_reply(&nirunotify_socket())
        .or_else(|| crate::menus::output("niructl", &["dnd", "status"], 1, 64))?;
    crate::menus::dnd::parse(&words)
}

fn read_dnd_reply(path: &std::path::Path) -> Option<String> {
    use std::io::{Read, Write};
    let mut stream = std::os::unix::net::UnixStream::connect(path).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .ok()?;
    stream
        .set_write_timeout(Some(Duration::from_millis(200)))
        .ok()?;
    stream.write_all(b"dnd status\n").ok()?;
    let mut reply = String::new();
    stream.take(64).read_to_string(&mut reply).ok()?;
    Some(reply)
}

fn read_dnd_socket(path: &std::path::Path) -> Option<bool> {
    use std::io::{Read, Write};
    let mut stream = std::os::unix::net::UnixStream::connect(path).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .ok()?;
    stream
        .set_write_timeout(Some(Duration::from_millis(200)))
        .ok()?;
    stream.write_all(b"dnd status\n").ok()?;
    let mut reply = String::new();
    stream.take(64).read_to_string(&mut reply).ok()?;
    parse_dnd_status(&reply)
}

fn parse_dnd_status(text: &str) -> Option<bool> {
    // `dnd meeting`, `dnd hold` and ` until HH:MM` (NIRUNOTIFY 0.15.24) are
    // on as well.
    crate::menus::dnd::parse(text).map(|d| d.on())
}

pub(crate) fn notification_dnd() -> Option<bool> {
    // This is the same native provider selected first by niructl dnd, but a
    // direct bounded socket query avoids launching two processes every second.
    // If it is absent, stalled or returns an invalid response, retain niructl's
    // provider-aware Dunst/unavailable fallback (throttled).
    if let Some(state) = read_dnd_socket(&nirunotify_socket()) {
        return Some(state);
    }
    throttled(&DND_FALLBACK, dnd_cli)
}

fn dnd_cli() -> Option<bool> {
    let out = crate::probe::run(
        "niructl",
        &["dnd", "status"],
        &[],
        std::time::Duration::from_secs(1),
        64,
    )?;
    if !out.status.success() {
        return None;
    }
    parse_dnd_status(&String::from_utf8_lossy(&out.stdout))
}

/// NIRUNOTIFY writes (or, for off, removes) its DND file here on every
/// change, so a watch on this folder replaces sampling every second.
fn nirunotify_state_dir() -> std::path::PathBuf {
    state_dir("nirunotify")
}

impl Dnd {
    pub fn new(icons: status::Icons) -> Self {
        // The folder must exist for the watch; NIRUNOTIFY creates it only
        // when DND first goes on.
        let _ = std::fs::create_dir_all(nirunotify_state_dir());
        Self {
            icons,
            // The watched folder wakes the sampler at once; the slow interval
            // only catches a notifier that started or stopped, and Dunst.
            sample: Cached::new(std::time::Duration::from_secs(30), notification_dnd),
        }
    }
}

impl Module for Dnd {
    fn name(&self) -> &'static str {
        "dnd"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        match self.sample.get() {
            Some(true) => self.icons.dnd_on.to_string(),
            Some(false) => self.icons.dnd_off.to_string(),
            None => String::new(),
        }
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        let line = match self.sample.get() {
            Some(_) => crate::menus::dnd::line(dnd_words().as_ref()),
            None => crate::menus::dnd::line(None),
        };
        Some((
            "Do Not Disturb".into(),
            vec![
                line,
                String::new(),
                "left click: toggle".into(),
                "middle click: the notification centre".into(),
            ],
        ))
    }
    fn actions(&mut self) -> Vec<Action> {
        if self.sample.get().is_none() {
            return Vec::new();
        }
        let (timed, program, lead) = crate::menus::dnd::backend();
        let mut rows = crate::menus::dnd::rows(dnd_words().as_ref(), timed, program, lead);
        // Quick Settings closes the panel. It carries the More key, so the
        // bar adds no "Open settings…" row (that would be the toggle).
        if command_present("nirulauncher") && !rows.is_empty() {
            let mut quick = Action::from_control(
                crate::menus::label(crate::nf::SETTINGS, "Quick Settings…"),
                Some(Control::ui(
                    crate::menu::MORE_KEY,
                    Some(("nirulauncher".into(), vec!["--quick".into()])),
                )),
            );
            quick.stay = false;
            rows.push(crate::menu::separator());
            rows.push(quick);
        }
        rows
    }
    fn controlled(&mut self) {
        self.sample.kick();
    }
    fn refresh(&self) -> Refresh {
        // The sampler wakes the bar when the state changes.
        Refresh::OnChange
    }
    fn watches(&self) -> Vec<crate::watch::Watch> {
        vec![crate::watch::Watch::Folder(nirunotify_state_dir())]
    }
    fn woken(&mut self) {
        self.sample.kick();
    }
    /// A left click toggles; a right click opens this panel.
    fn panel_on_right(&self) -> bool {
        true
    }
    fn controls(&self) -> Option<Control> {
        Some(Control::run(
            "dnd-toggle",
            Some(("niructl".into(), vec!["dnd".into(), "toggle".into()])),
        ))
    }
    fn control(&mut self, input: Input) -> Option<Control> {
        match input {
            Input::Middle if command_present("nirunotify") => Some(notification_center()),
            _ => None,
        }
    }
}

/// What holds the idle ladder (NIRUIDLE's `_NIRUIDLE_HOLDERS`): hidden
/// while nothing does, an eye while something keeps the screen awake. The
/// panel says who and why, and offers to ignore one program's request
/// (`niructl idle ignore COOKIE`) until that program ends it.
pub struct Awake {
    pub icons: status::Icons,
}

/// Minutes left of a keep-awake switch that ends at `until` (0: never).
fn keep_awake_line(until: u64, now: u64) -> String {
    if until == 0 {
        "Keep awake: on until turned off".into()
    } else {
        let left = until.saturating_sub(now).div_ceil(60);
        format!("Keep awake: on, {left} min left")
    }
}

fn session_line(holder: &str) -> String {
    match holder {
        "studio" => "Studio mode (a DAW is open, or turned on by hand)".into(),
        "present" | "presenting" => "Presenting".into(),
        other => format!("Session: {other}"),
    }
}

fn app_line(app: &str, reason: &str) -> String {
    if reason.is_empty() {
        app.to_string()
    } else {
        format!("{app}: {reason}")
    }
}

/// The panel's text: one line per holder, ignored requests last.
fn awake_lines(holders: &[status::IdleHolder], now: u64) -> Vec<String> {
    use status::IdleHolder as H;
    let mut lines = Vec::new();
    for h in holders {
        match h {
            H::KeepAwake(until) => lines.push(keep_awake_line(*until, now)),
            H::Session(s) => lines.push(session_line(s)),
            H::App {
                ignored: false,
                app,
                reason,
                ..
            } => lines.push(app_line(app, reason)),
            H::App { .. } => {}
        }
    }
    let ignored: Vec<String> = holders
        .iter()
        .filter_map(|h| match h {
            H::App {
                ignored: true,
                app,
                reason,
                ..
            } => Some(format!("Ignored: {}", app_line(app, reason))),
            _ => None,
        })
        .collect();
    if !ignored.is_empty() {
        lines.push(String::new());
        lines.extend(ignored);
    }
    lines
}

/// The panel's rows: ignore each request that holds, end keep awake or
/// studio mode.
fn awake_actions(holders: &[status::IdleHolder]) -> Vec<Action> {
    use status::IdleHolder as H;
    let mut rows = Vec::new();
    for h in holders {
        match h {
            H::App {
                cookie,
                ignored: false,
                app,
                reason,
            } => {
                let cookie = cookie.to_string();
                rows.push(Action::toggle(
                    crate::menus::label(
                        crate::nf::EYE_OFF,
                        &format!("Ignore {}", app_line(app, reason)),
                    ),
                    &format!("awake-ignore-{cookie}"),
                    "niructl",
                    &["idle", "ignore", &cookie],
                ));
            }
            H::KeepAwake(_) => rows.push(Action::toggle(
                crate::menus::label(crate::nf::EYE_OFF, "Turn keep awake off"),
                "awake-idle-off",
                "niructl",
                &["idle", "off"],
            )),
            H::Session(s) if s == "studio" => rows.push(Action::toggle(
                crate::menus::label(crate::nf::MODE_STUDIO, "Turn studio mode off"),
                "awake-studio-off",
                "niructl",
                &["studio", "off"],
            )),
            _ => {}
        }
    }
    rows
}

impl Module for Awake {
    fn name(&self) -> &'static str {
        "awake"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        if status::idle_holders().iter().any(status::IdleHolder::holds) {
            self.icons.awake.to_string()
        } else {
            String::new()
        }
    }
    fn tint(&self) -> Tint {
        Tint::Accent
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        let holders = status::idle_holders();
        if !holders.iter().any(status::IdleHolder::holds) {
            return None;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mut lines = vec!["The screensaver, lock and display-off wait for:".to_string()];
        lines.extend(awake_lines(&holders, now));
        Some(("Kept awake".into(), lines))
    }
    fn actions(&mut self) -> Vec<Action> {
        awake_actions(&status::idle_holders())
    }
    fn refresh(&self) -> Refresh {
        // From NIRUIDLE's root property (an X event).
        Refresh::OnChange
    }
}

/// Studio mode's xrun warning (NIRUWM's `_NIRUWM_XRUNS`): hidden while
/// there is none, a warning sign while there is. The panel has the count,
/// the buffer and the advice, and a Dismiss row (`niructl studio xruns
/// dismiss`). NIRUWM updates the text when more xruns come and removes it
/// when studio mode ends.
pub struct Xruns {
    pub icons: status::Icons,
}

/// The panel's title and lines from the warning's text, the advice wrapped
/// to the panel's width.
fn xruns_panel(text: &str) -> Option<(String, Vec<String>)> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let title = lines.next()?.to_string();
    let mut body = Vec::new();
    for line in lines {
        body.extend(wrap_words(line, 64));
    }
    Some((title, body))
}

/// Break `text` into lines of at most `width` characters, at spaces.
fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

impl Module for Xruns {
    fn name(&self) -> &'static str {
        "xruns"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        if status::xruns().trim().is_empty() {
            String::new()
        } else {
            self.icons.xruns.to_string()
        }
    }
    fn tint(&self) -> Tint {
        Tint::Alert
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        xruns_panel(&status::xruns())
    }
    fn actions(&mut self) -> Vec<Action> {
        if status::xruns().trim().is_empty() {
            return Vec::new();
        }
        vec![Action::run(
            crate::menus::label(crate::nf::CLOSE, "Dismiss"),
            "xruns-dismiss",
            "niructl",
            &["studio", "xruns", "dismiss"],
        )]
    }
    fn refresh(&self) -> Refresh {
        // From NIRUWM's root property (an X event).
        Refresh::OnChange
    }
}

pub struct WeatherModule {
    weather: weather::Weather,
    icons: status::Icons,
    /// The legacy coordinates, to build the settings again after a place
    /// was chosen in the menu.
    legacy: (f64, f64),
    /// When the chosen place's file last changed.
    place: Option<std::time::SystemTime>,
}

impl WeatherModule {
    pub fn new(full: &config::Config, icons: status::Icons) -> Self {
        Self {
            weather: weather::Weather::new(weather::settings(
                full.weather_latitude,
                full.weather_longitude,
            )),
            icons,
            legacy: (full.weather_latitude, full.weather_longitude),
            place: place_stamp(),
        }
    }

    /// A place chosen in the menu (any bar's): read the settings again.
    fn follow_place(&mut self) {
        let stamp = place_stamp();
        if stamp != self.place {
            self.place = stamp;
            self.weather = weather::Weather::new(weather::settings(self.legacy.0, self.legacy.1));
        }
    }
}

fn place_stamp() -> Option<std::time::SystemTime> {
    std::fs::metadata(crate::menus::extra::place_path())
        .and_then(|m| m.modified())
        .ok()
}

impl Module for WeatherModule {
    fn name(&self) -> &'static str {
        "weather"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn refresh(&self) -> Refresh {
        // Fetches are started from here when due and wake the bar when done.
        Refresh::Minute
    }
    fn render(&mut self) -> String {
        self.follow_place();
        self.weather.summary(&self.icons)
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        self.follow_place();
        Some(self.weather.panel())
    }
    fn actions(&mut self) -> Vec<Action> {
        let config = crate::module::config_home().join("nirubar/config.toml");
        let places =
            crate::menus::extra::parse_places(&std::fs::read_to_string(config).unwrap_or_default());
        crate::menus::extra::weather(&places, self.weather.location())
    }
}

pub struct Sun {
    pub latitude: f64,
    pub longitude: f64,
    pub icons: status::Icons,
}

impl Module for Sun {
    fn name(&self) -> &'static str {
        "sun"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn render(&mut self) -> String {
        // An empty bar is quiet; a missing location is explained in the popup.
        match ambient::sun_times(self.latitude, self.longitude) {
            // The sun carries both times; the arrows say which is which. The
            // sun is the icon users asked for, and pairing it with the times
            // it explains beats a second, unlabelled sun.
            Some((rise, set)) => format!(
                "{} {} {rise} {} {set}",
                self.icons.sun,
                char::from_u32(0x2191).unwrap_or('^'),
                char::from_u32(0x2193).unwrap_or('v')
            ),
            None => String::new(),
        }
    }
    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        let lines = match ambient::sun_times(self.latitude, self.longitude) {
            Some((rise, set)) => {
                use chrono::Timelike;
                let now = chrono::Local::now();
                vec![
                    format!("sunrise {rise}"),
                    format!("sunset  {set}"),
                    weather::daylight_line(&rise, &set, now.hour() * 60 + now.minute()),
                    String::new(),
                    format!("at {:.1}, {:.1}", self.latitude, self.longitude),
                ]
            }
            None => vec![
                "no sunrise or sunset today".to_string(),
                String::new(),
                "the sun stays up, or stays down, all day".to_string(),
            ],
        };
        Some(("Sun".into(), lines))
    }
}

/// Build the active modules in the order the config lists them.
///
/// An unknown name is reported once and skipped, so a typo in the config does
/// not stop the bar from starting.
/// Recent deterministic/OpenCode task state written by `niructl`.
#[derive(Clone, Debug, serde::Deserialize)]
struct TaskRecord {
    label: String,
    state: String,
    updated: u64,
    #[serde(default)]
    detail: String,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

pub(crate) fn command_present(program: &str) -> bool {
    std::env::var("PATH")
        .map(|path| {
            path.split(':')
                .filter(|dir| !dir.is_empty())
                .any(|dir| std::path::Path::new(dir).join(program).is_file())
        })
        .unwrap_or(false)
}

fn tasks_path() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".local/state")
        });
    base.join("niruwm/tasks.json")
}

fn read_tasks() -> Vec<TaskRecord> {
    std::fs::read_to_string(tasks_path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub struct Tasks {
    active: usize,
}

impl Tasks {
    fn state_icon(state: &str) -> &'static str {
        match state {
            "running" => "…",
            "waiting" => "?",
            "failed" => "!",
            _ => "✓",
        }
    }
}

impl Module for Tasks {
    fn name(&self) -> &'static str {
        "tasks"
    }

    fn side(&self) -> Side {
        Side::Right
    }

    fn render(&mut self) -> String {
        let tasks = read_tasks();
        self.active = tasks
            .iter()
            .filter(|task| task.state == "running" || task.state == "waiting")
            .count();
        if self.active == 0 {
            String::new()
        } else {
            format!(
                "{} {}",
                crate::nf::or(crate::nf::TASK_RUNNING, "tasks"),
                self.active
            )
        }
    }

    fn popup(&mut self) -> Option<(String, Vec<String>)> {
        let tasks = read_tasks();
        let mut lines = Vec::new();
        for task in tasks.iter().take(8) {
            let age = now_secs().saturating_sub(task.updated);
            let age = if age < 120 {
                format!("{age}s ago")
            } else if age < 7200 {
                format!("{}m ago", age / 60)
            } else {
                format!("{}h ago", age / 3600)
            };
            let detail = if task.detail.is_empty() {
                String::new()
            } else {
                format!(" · {}", task.detail)
            };
            lines.push(format!(
                "{} {:<8}  {}{}",
                Self::state_icon(&task.state),
                task.state,
                task.label,
                detail
            ));
            lines.push(format!("             {age}"));
        }
        if lines.is_empty() {
            lines.push("No recent NIRU tasks.".into());
        }
        Some(("NIRU tasks".into(), lines))
    }

    fn controls(&self) -> Option<Control> {
        if command_present("nirulauncher") {
            Some(Control::ui(
                "launcher-actions",
                Some(("nirulauncher".into(), vec!["--system-actions".into()])),
            ))
        } else {
            None
        }
    }
}

/// Modules that describe the screen their bar is on: the display module
/// names it, the layout module shows its workspace's layout. A bar process
/// with several windows keeps one of each per window; every other module is
/// shared by all of them.
pub fn per_screen(name: &str) -> bool {
    matches!(name, "display" | "layout")
}

/// A module that describes one screen (see `per_screen`), or `None` for any
/// other name.
pub fn screen_module(
    name: &str,
    icons: status::Icons,
    layout: Arc<Mutex<String>>,
    screen: Screen,
) -> Option<Box<dyn Module>> {
    match name {
        "display" => Some(Box::new(Display {
            icons,
            checked: None,
            outputs: None,
            layouts: crate::menus::display::reader(),
            screen,
        })),
        "layout" => Some(Box::new(LayoutMode {
            icons,
            value: layout,
            screen,
        })),
        _ => None,
    }
}

pub fn build(
    full: &config::Config,
    icons: status::Icons,
    layout: Arc<Mutex<String>>,
    screen: Screen,
) -> Vec<Box<dyn Module>> {
    let cfg = &full.bar;
    set_layout_icon_style(&cfg.layout_icon);
    let mut out: Vec<Box<dyn Module>> = Vec::new();
    for name in &cfg.modules {
        // Visibility flags must remove the module and its click target, not
        // merely paint an empty label that can still open a popup.
        if matches!(name.as_str(), "battery") && !cfg.battery
            || matches!(name.as_str(), "network") && !cfg.network
            || matches!(name.as_str(), "clock") && !cfg.show_date && !cfg.show_time
        {
            continue;
        }
        match name.as_str() {
            "clock" => out.push(Box::new(Clock::new(cfg).with_browser(&full.browser))),
            "battery" => {
                crate::battery_history::start();
                out.push(Box::new(Battery { icons, low: false }));
            }
            "display" | "layout" => {
                if let Some(module) = screen_module(name, icons, layout.clone(), screen.clone()) {
                    out.push(module);
                }
            }
            "mode" => out.push(Box::new(WorkMode {
                icons,
                hide_normal: cfg.mode_visibility == "active",
            })),
            "rootname" => out.push(Box::new(RootName)),
            "tasks" => out.push(Box::new(Tasks { active: 0 })),
            "quicksettings" => out.push(Box::new(QuickSettings { icons })),
            "nirusec" => out.push(Box::new(Nirusec {
                icons,
                next_spawn: Instant::now() - Duration::from_secs(300),
            })),
            "agent" => out.push(Box::new(Agent { icons })),
            "share" => out.push(Box::new(Share { icons })),
            "tailscale" => out.push(Box::new(Tailscale::new(icons, cfg.icons))),
            "network" => {
                out.push(Box::new(Network {
                    icons,
                    use_icons: cfg.icons,
                    hide_wifi: cfg.wifi && status::wifi_present(),
                }));
                if cfg.wifi
                    && status::wifi_present()
                    && !cfg.modules.iter().any(|module| module == "wifi")
                {
                    out.push(Box::new(Wifi::new(icons, cfg.icons)));
                }
            }
            "wifi" => {
                if cfg.wifi && status::wifi_present() {
                    out.push(Box::new(Wifi::new(icons, cfg.icons)));
                }
            }
            "updates" => out.push(Box::new(Updates {
                icons,
                terminal: full.terminal.clone(),
                every: std::time::Duration::from_secs(u64::from(cfg.update_check_minutes) * 60),
                nirux: !cfg.modules.iter().any(|m| m == "niruxupdate"),
            })),
            "niruxupdate" => out.push(Box::new(NiruxUpdate {
                icons,
                terminal: full.terminal.clone(),
            })),
            "disk" => out.push(Box::new(Disk {
                icons,
                warn: cfg.disk_warn,
                terminal: full.terminal.clone(),
                probes: crate::menus::disk::probes(),
            })),
            "drives" => out.push(Box::new(Drives::new(icons))),
            "timer" => out.push(Box::new(TimerModule {
                icons,
                timer: crate::timer::Timer::new(),
                typed: String::new(),
                running: false,
            })),
            "restart" => out.push(Box::new(Restart {
                icons,
                monitor: crate::restart::Monitor::new(),
                terminal: full.terminal.clone(),
            })),
            "headset" => out.push(Box::new(Headset {
                icons,
                monitor: crate::headset::Monitor::new(),
                outputs: device_list("outputs"),
            })),
            "volume" => out.push(Box::new(Volume::new(cfg.volume_icons()))),
            "powerprofile" => out.push(Box::new(PowerProfile {
                icons,
                monitor: crate::powerprofile::Monitor::new(),
            })),
            "bluetooth" => out.push(Box::new(Bluetooth {
                icons,
                monitor: crate::bluetooth::Monitor::new(),
                connected: false,
            })),
            "recording" => out.push(Box::new(Recording { running: false })),
            "scratchpad" => out.push(Box::new(Scratchpad::new(icons))),
            "dictation" => out.push(Box::new(Dictation::new())),
            "vault" => out.push(Box::new(Vault::new())),
            "privacy" => out.push(Box::new(Privacy::new())),
            "remote" => out.push(Box::new(Remote::new(icons))),
            "microphone" => out.push(Box::new(Microphone {
                icons,
                monitor: crate::microphone::Monitor::new(),
                visibility: cfg.microphone_visibility.clone(),
                sources: device_list("sources"),
            })),
            "media" => out.push(Box::new(Media::new(
                None,
                config::appearance_reduced_motion(),
                icons.music,
                cfg.media_width,
            ))),
            "pulse" => {
                let mut pulse = Pulse::new(cfg.graph_width, icons);
                pulse.terminal = full.terminal.clone();
                out.push(Box::new(pulse))
            }
            "uptime" => out.push(Box::new(Uptime { icons })),
            "brightness" => out.push(Box::new(Brightness::new(icons, full))),
            "weather" => out.push(Box::new(WeatherModule::new(full, icons))),
            "notifications" => out.push(Box::new(Notifications::new(icons))),
            "dnd" => out.push(Box::new(Dnd::new(icons))),
            "awake" => out.push(Box::new(Awake { icons })),
            "xruns" => out.push(Box::new(Xruns { icons })),
            "buffer" => out.push(Box::new(crate::studio_buffer::BufferModule::new(full))),
            "powerhog" => {
                let mut hog = crate::powerhog::PowerHogModule::new(&cfg.powerhog, icons);
                hog.terminal = full.terminal.clone();
                out.push(Box::new(hog))
            }
            "sun" => out.push(Box::new(Sun {
                latitude: full.weather_latitude,
                longitude: full.weather_longitude,
                icons,
            })),
            // `workspaces` and the tab row are drawn separately, not as
            // text modules.
            "workspaces" | "tabs" => {}
            other => eprintln!("nirubar: unknown module {other:?} in [bar] modules"),
        }
    }
    out
}

/// Month grid for the calendar popup, Monday first with ISO week numbers.
pub fn month_grid(year: i32, month: u32) -> Vec<String> {
    use chrono::{Datelike, NaiveDate, Weekday};
    let first = NaiveDate::from_ymd_opt(year, month, 1)
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(year, 1, 1).expect("valid date"));
    let mut day = first;
    let mut cells: Vec<Option<NaiveDate>> = Vec::new();
    let lead = match first.weekday() {
        Weekday::Mon => 0,
        Weekday::Tue => 1,
        Weekday::Wed => 2,
        Weekday::Thu => 3,
        Weekday::Fri => 4,
        Weekday::Sat => 5,
        Weekday::Sun => 6,
    };
    for _ in 0..lead {
        cells.push(None);
    }
    loop {
        cells.push(Some(day));
        match day.succ_opt() {
            Some(next) if next.month() == month => day = next,
            _ => break,
        }
    }
    while cells.len() % 7 != 0 {
        cells.push(None);
    }
    let mut rows = Vec::new();
    for chunk in cells.chunks(7) {
        let week = chunk
            .iter()
            .flatten()
            .next()
            .map(|d| d.iso_week().week())
            .unwrap_or(0);
        let days = chunk
            .iter()
            .map(|c| match c {
                Some(d) => format!("{:>3}", d.day()),
                None => "   ".to_string(),
            })
            .collect::<Vec<_>>()
            .join(" ");
        rows.push(format!("{week:>2}  {days}"));
    }
    rows
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_layout_module_shows_the_classic_glyph_by_default() {
        // Classic ignores the layout's own glyph.
        assert_eq!(
            super::layout_module_icon("\u{f009}", None, false),
            "\u{f009}"
        );
        // Per-layout uses it (every glyph draws before a renderer exists).
        assert_eq!(
            super::layout_module_icon("\u{f009}", Some("\u{f0bd8}"), true),
            "\u{f0bd8}"
        );
        // A layout without a glyph keeps the classic one, never a letter.
        assert_eq!(
            super::layout_module_icon("\u{f009}", Some(""), true),
            "\u{f009}"
        );
        // Plain icons keep the word.
        assert_eq!(
            super::layout_module_icon("layout", Some("\u{f0bd8}"), true),
            "layout"
        );
        assert_eq!(
            super::layout_text(
                &super::layout_module_icon("\u{f009}", None, false),
                "tile",
                None,
                ""
            ),
            "\u{f009} tile"
        );
    }

    #[test]
    fn audio_devices_are_read_and_offered_only_when_there_is_a_choice() {
        let d = parse_devices("*38\tRyzen Analog\n41\tHDMI 1\nnoise\nx\ty\n");
        assert_eq!(d.len(), 2);
        assert!(d[0].default && d[0].id == "38" && d[0].name == "Ryzen Analog");
        assert!(!d[1].default && d[1].id == "41");
        let rows = device_rows(&d, "output");
        assert_eq!(rows.len(), 2);
        assert!(rows[0].label.starts_with('●') && rows[1].label.starts_with('○'));
        assert!(rows.iter().all(|r| r.stay));
        assert!(device_rows(&d[..1], "output").is_empty());
    }

    #[test]
    fn urgent_windows_mark_only_this_screens_cells() {
        let mut ws = super::Workspaces::new(&config::Bar::default());
        // This bar owns global desktops 10..13 (the second screen).
        ws.update(
            10,
            0,
            Some(vec!["a".into(), "b".into(), "c".into()]),
            vec![],
        );
        ws.set_urgent(&[2, 11, 0xFFFF_FFFF]);
        assert_eq!(ws.urgent, vec![false, true, false]);
        assert!(ws.scratch_urgent, "a scratchpad is marked apart");
        ws.set_urgent(&[]);
        assert_eq!(ws.urgent, vec![false, false, false]);
        assert!(!ws.scratch_urgent);
    }

    /// A module name in the config must become a module in the bar. Without
    /// this, a config can list a module that never appears and nothing says so.
    #[test]
    fn a_configured_module_is_built() {
        use std::sync::{Arc, Mutex};
        let mut cfg = config::Config::default();
        cfg.bar.modules = vec!["workspaces".into(), "niruxupdate".into(), "clock".into()];
        let layout = Arc::new(Mutex::new("tile".to_string()));
        let built = super::build(&cfg, status::Icons::plain(), layout, Screen::default());
        let names: Vec<&str> = built.iter().map(|m| m.name()).collect();
        assert!(
            names.contains(&"niruxupdate"),
            "configured module missing from the bar: {names:?}"
        );
    }

    use super::*;

    #[test]
    fn native_dnd_socket_reads_status_without_spawning_a_helper() {
        use std::io::{BufRead, BufReader, Write};
        let socket =
            std::env::temp_dir().join(format!("nirubar-dnd-test-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let server = std::thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(client.try_clone().unwrap())
                .read_line(&mut request)
                .unwrap();
            assert_eq!(request, "dnd status\n");
            client.write_all(b"dnd on").unwrap();
        });
        assert_eq!(read_dnd_socket(&socket), Some(true));
        server.join().unwrap();
        std::fs::remove_file(socket).unwrap();
        assert_eq!(parse_dnd_status("dnd off\n"), Some(false));
        assert_eq!(parse_dnd_status("unexpected"), None);
        // NIRUNOTIFY 0.15.24: meeting and hold are on, with or without an end.
        assert_eq!(parse_dnd_status("dnd meeting\n"), Some(true));
        assert_eq!(parse_dnd_status("dnd hold until 07:00\n"), Some(true));
        assert_eq!(parse_dnd_status("dnd on until 23:30"), Some(true));
        assert_eq!(parse_dnd_status("dnd off until 07:00"), Some(false));
    }

    #[test]
    fn wifi_redraws_use_cached_state_without_repeating_the_probe() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let sample = Cached::new(Duration::from_secs(30), move || {
            counted.fetch_add(1, Ordering::SeqCst);
            Some(status::WifiState {
                present: true,
                powered: true,
                connected: true,
                hard_blocked: false,
                soft_blocked: false,
                ssid: Some("test network".into()),
                signal: Some(75),
            })
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        while sample.get().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut wifi = Wifi {
            icons: status::Icons::plain(),
            use_icons: false,
            sample,
            scan: crate::menus::wifi::scanner(),
        };
        for _ in 0..100 {
            assert_eq!(wifi.render(), "wifi");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(wifi
            .popup()
            .unwrap()
            .1
            .iter()
            .any(|line| line.contains("test network")));
        let started = Instant::now();
        drop(wifi);
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "worker shutdown must wake promptly"
        );
    }

    #[test]
    fn scratchpad_draws_nothing_until_niruwm_reports_one() {
        let mut m = Scratchpad::new(status::Icons::plain());
        *crate::scratchpad::shared().lock().unwrap() = Vec::new();
        assert_eq!(m.render(), "");
        *crate::scratchpad::shared().lock().unwrap() =
            crate::scratchpad::parse("0\thidden\t11\tkitty scratchpad\n");
        assert_eq!(m.render(), ">_");
        assert_eq!(m.tint(), Tint::Normal);
        *crate::scratchpad::shared().lock().unwrap() =
            crate::scratchpad::parse("0\thidden\t11\tk\n3\tshown\t12\tx\n");
        assert_eq!(m.render(), ">_ 2");
        assert_eq!(m.tint(), Tint::Accent, "a shown scratchpad is marked");
        *crate::scratchpad::shared().lock().unwrap() = Vec::new();
    }

    #[test]
    fn dictation_is_empty_without_nirudictate_and_tinted_when_active() {
        let mut d = Dictation::new();
        // No NIRUDICTATE state in a test environment: nothing to draw.
        if d.render().is_empty() {
            assert_eq!(d.tint(), Tint::Normal);
        }
        d.view = crate::dictation::View::Recording;
        assert_eq!(d.tint(), Tint::Alert);
        assert!(d.control(Input::Right).is_some());
        d.view = crate::dictation::View::Transcribing;
        assert_eq!(d.tint(), Tint::Accent);
        assert!(d.control(Input::Right).is_none());
        assert!(d.control(Input::Middle).is_some());
    }

    #[test]
    fn vault_is_empty_without_niruvault_and_tinted_by_state() {
        let mut v = Vault::new();
        // No NIRUVAULT in a test environment: nothing to draw.
        if v.render().is_empty() {
            assert_eq!(v.tint(), Tint::Normal);
            assert!(v.progress().is_none());
        }
        v.view = crate::vault::View::Attention;
        assert_eq!(v.tint(), Tint::Alert);
        v.view = crate::vault::View::Syncing { up: true };
        assert_eq!(v.tint(), Tint::Accent);
        v.view = crate::vault::View::Offline;
        assert_eq!(v.tint(), Tint::Normal);
        assert!(v.control(Input::Middle).is_some());
        assert!(v.control(Input::Right).is_none());
        assert!(v.controls().is_some());
        assert_eq!(crate::vault::plain(crate::vault::View::Attention), "vault!");
    }

    #[test]
    fn task_state_icons_are_not_colour_only() {
        assert_eq!(Tasks::state_icon("running"), "…");
        assert_eq!(Tasks::state_icon("waiting"), "?");
        assert_eq!(Tasks::state_icon("failed"), "!");
        assert_eq!(Tasks::state_icon("completed"), "✓");
    }

    fn layout_list() -> Vec<crate::wmstate::LayoutEntry> {
        [
            ("tile", "Tile", "Super+T", "T"),
            ("scroll", "Scroll", "Super+S", "S"),
        ]
        .iter()
        .map(|(n, l, k, i)| crate::wmstate::LayoutEntry {
            name: n.to_string(),
            label: l.to_string(),
            key: k.to_string(),
            icon: i.to_string(),
            description: String::new(),
        })
        .collect()
    }

    #[test]
    fn wheel_steps_on_layout_are_summed_into_one_command() {
        let (program, args) = layout_step_command("/bin/niructl", -3);
        assert_eq!(program, "sh");
        assert_eq!(args[3..], ["3", "/bin/niructl", "layout", "next"]);
        let (_, args) = layout_step_command("niructl", 2);
        assert_eq!(args[3..], ["2", "niructl", "layout", "prev"]);
        assert_eq!(layout_step_command("niructl", 99).1[3], "20");
        // The script runs the command that many times.
        let dir = std::env::temp_dir().join(format!("nirubar-step-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("log");
        let fake = dir.join("niructl");
        std::fs::write(
            &fake,
            format!("#!/bin/sh\necho \"$*\" >> {}\n", log.display()),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
        let (program, args) = layout_step_command(&fake.to_string_lossy(), -3);
        assert!(std::process::Command::new(program)
            .args(&args)
            .status()
            .unwrap()
            .success());
        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            "layout next\nlayout next\nlayout next\n"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_layout_quick_list_marks_the_current_one() {
        let rows = layout_rows(&layout_list(), "tile", None);
        assert_eq!(rows.len(), 2, "no column rows outside scroll");
        assert_eq!(rows[0].0, "● T Tile    Super+T");
        assert_eq!(rows[1].0, "○ S Scroll  Super+S");
        assert_eq!(rows[1].1, ["layout", "set", "scroll"]);
    }

    #[test]
    fn scroll_adds_width_presets_and_columns() {
        let rows = layout_rows(&layout_list(), "scroll", Some("1/2"));
        let labels: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
        assert!(labels.contains(&"● Column width: 1/2"));
        assert!(labels.contains(&"○ Column width: full"));
        assert!(labels.contains(&"Two columns"));
        let full = rows.iter().find(|r| r.0.contains("full")).unwrap();
        assert_eq!(full.1, ["layout", "scroll", "width", "full"]);
        assert_eq!(layout_text("S", "scroll", Some("1/2"), ""), "S scroll 1/2");
        assert_eq!(layout_text("T", "tile", None, "resize"), "T tile [resize]");
        assert_eq!(layout_text("T", "", None, ""), "");
    }

    #[test]
    fn the_mode_panel_lists_modes_minutes_and_normal() {
        let entry = |n: &str, minutes: bool| crate::wmstate::ModeEntry {
            name: n.into(),
            label: n.into(),
            icon: "I".into(),
            description: format!("{n} things"),
            active: false,
            takes_minutes: minutes,
            bar: String::new(),
            nirufont: String::new(),
            custom: false,
        };
        let list = vec![
            entry("normal", false),
            entry("focus", true),
            entry("studio", false),
        ];
        let rows = mode_rows(&list, "studio", "auto:reaper");
        let labels: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(labels[0], "○ I focus   focus things");
        assert!(labels.contains(&"      focus for 25 min"));
        assert!(labels.contains(&"● I studio  studio things [auto (REAPER)]"));
        let minutes = rows.iter().find(|r| r.0.contains("50 min")).unwrap();
        assert_eq!(
            minutes.1.as_deref().unwrap(),
            ["mode", "set", "focus", "--minutes", "50"]
        );
        let back = rows.last().unwrap();
        assert_eq!(back.0, "○ Default");
        assert_eq!(back.1.as_deref().unwrap(), ["mode", "clear"]);
        // Already normal: the row is shown, marked, and does nothing.
        let rows = mode_rows(&list, "normal", "manual");
        assert_eq!(rows.last().unwrap().0, "● Default");
        assert!(rows.last().unwrap().1.is_none());
        // NIRUWM 0.47: `default` is in the list, and ends a mode by name.
        let mut new = list.clone();
        new[0] = entry("default", false);
        new.push(entry("strict", false));
        let rows = mode_rows(&new, "strict", "manual");
        assert_eq!(
            rows.last().unwrap().1.as_deref().unwrap(),
            ["mode", "default"]
        );
        assert!(rows.iter().all(|r| !r.0.contains("default things")));
        assert!(rows.iter().any(|r| r.0.starts_with("● I strict")));
        assert!(mode_rows(&new, "default", "manual")
            .last()
            .unwrap()
            .1
            .is_none());
        assert_eq!(minutes_left(1_000_061, 1_000_000), 2);
    }

    #[test]
    fn every_module_in_the_example_config_is_known() {
        // A typo in the example would teach every user the same mistake.
        let text = include_str!("../config.example.toml");
        let value: toml::Value = text.parse().expect("example config parses");
        let list = value["bar"]["modules"]
            .as_array()
            .expect("bar.modules is a list");
        let built = build(
            &config::Config::default(),
            status::Icons::plain(),
            Arc::new(Mutex::new(String::new())),
            Screen::default(),
        );
        for name in list {
            let name = name.as_str().expect("module names are strings");
            assert!(
                matches!(
                    name,
                    "workspaces"
                        | "tabs"
                        | "clock"
                        | "battery"
                        | "tailscale"
                        | "quicksettings"
                        | "nirusec"
                        | "agent"
                        | "share"
                        | "network"
                        | "wifi"
                        | "volume"
                        | "media"
                        | "updates"
                        | "pulse"
                        | "uptime"
                        | "sun"
                        | "weather"
                        | "notifications"
                        | "dnd"
                        | "powerhog"
                        | "brightness"
                        | "display"
                        | "microphone"
                        | "bluetooth"
                        | "powerprofile"
                        | "mode"
                        | "tasks"
                        | "layout"
                        | "dictation"
                        | "vault"
                        | "privacy"
                        | "remote"
                        | "scratchpad"
                        | "recording"
                        | "niruxupdate"
                        | "disk"
                        | "drives"
                        | "timer"
                        | "headset"
                        | "restart"
                        | "awake"
                        | "xruns"
                        | "buffer"
                ),
                "example config names an unknown module {name:?}"
            );
        }
        // The example leaves the new modules out, so they must not be built;
        // and a hand-made config that asks for all of them builds each once.
        assert!(built.len() <= list.len());
        let mut all = config::Config::default();
        all.bar.modules = vec![
            "pulse".into(),
            "uptime".into(),
            "sun".into(),
            "weather".into(),
            "notifications".into(),
            "clock".into(),
        ];
        assert_eq!(
            build(
                &all,
                status::Icons::plain(),
                Arc::new(Mutex::new(String::new())),
                Screen::default()
            )
            .len(),
            6
        );
    }

    #[test]
    fn the_new_modules_always_open_a_panel() {
        let mut pulse = Pulse::new(10, status::Icons::plain());
        pulse.render();
        pulse.render();
        let (title, lines) = pulse.popup().expect("pulse has a panel");
        assert_eq!(title, "Load");
        assert!(lines.iter().any(|l| l.starts_with("cpu ")));

        let (title, lines) = Uptime {
            icons: status::Icons::plain(),
        }
        .popup()
        .expect("uptime has a panel");
        assert_eq!(title, "Uptime");
        assert!(lines[0].starts_with("up "));

        // A locationless sun module shows whatever the equator has today.
        let mut sun = Sun {
            latitude: 0.0,
            longitude: 0.0,
            icons: status::Icons::plain(),
        };
        let _ = sun.render();
        let (_, lines) = sun.popup().expect("sun has a panel");
        assert!(lines[0].starts_with("sunrise") || lines[0].starts_with("no sunrise"));
    }

    #[test]
    fn calendar_navigation_changes_the_month() {
        let mut clock = Clock::new(&config::Bar::default());
        let (before, _) = clock.popup().expect("calendar");
        assert!(clock.popup_navigate(1));
        let (after, _) = clock.popup().expect("calendar");
        assert_ne!(before, after);
        assert!(clock.popup_navigate(-1));
        let (back, _) = clock.popup().expect("calendar");
        assert_eq!(before, back);
    }

    #[test]
    fn calendar_starts_on_monday_with_iso_week() {
        // 2026-10-01 is a Thursday, so the first row has three blanks after
        // the ISO week prefix.
        let rows = month_grid(2026, 10);
        assert!(rows[0].contains("     1"), "row: {:?}", rows[0]);
        assert_eq!(&rows[0][..2], "40", "row: {:?}", rows[0]);
    }

    #[test]
    fn calendar_has_full_weeks_with_iso_numbers() {
        // Week prefix (2) + two spaces + seven 3-char cells + six separators.
        for m in 1..=12 {
            for r in month_grid(2026, m) {
                assert_eq!(r.chars().count(), 31, "row {:?} in month {m}", r);
            }
        }
    }

    #[test]
    fn pulse_samples_once_per_second_not_once_per_repaint() {
        let mut pulse = Pulse::new(10, status::Icons::plain());
        let before = pulse.sample_count();
        for _ in 0..50 {
            let _ = pulse.render();
        }
        assert!(
            pulse.sample_count() <= before + 1,
            "fast repaints multiplied /proc and filesystem samples"
        );
    }

    #[test]
    fn workspace_labels_default_to_numbers() {
        let cfg = config::Bar::default();
        let ws = Workspaces::new(&cfg);
        assert_eq!(ws.names[0], "1");
        assert_eq!(ws.names[9], "10");
    }

    #[test]
    fn workspace_layout_selects_the_rendered_labels() {
        let cfg = config::Bar {
            workspace_layout: Some(1),
            ..Default::default()
        };
        let ws = Workspaces::new(&cfg);
        assert_eq!(ws.names[0], "1");
        assert_eq!(ws.names[9], "10");

        let cfg = config::Bar {
            workspace_layout: Some(2),
            ..Default::default()
        };
        let ws = Workspaces::new(&cfg);
        assert_eq!(ws.names.len(), 10);
        assert_ne!(ws.names[0], "1", "the icon preset is not numeric");
        assert!(
            ws.names.iter().all(|n| !n.is_empty()),
            "every icon cell must have a label"
        );

        let cfg = config::Bar {
            workspace_layout: Some(3),
            ..Default::default()
        };
        let ws = Workspaces::new(&cfg);
        assert_eq!(ws.names[0], "web");
        assert_eq!(ws.names[4], "term");
        assert_eq!(ws.names[9], "term");

        // An unknown preset falls back to numbers instead of panicking.
        let cfg = config::Bar {
            workspace_layout: Some(42),
            ..Default::default()
        };
        let ws = Workspaces::new(&cfg);
        assert_eq!(ws.names[0], "1");
    }

    #[test]
    fn explicit_tags_still_reach_the_bar() {
        let cfg = config::Bar {
            tags: vec!["a".into(), "b".into(), "c".into()],
            ..Default::default()
        };
        let ws = Workspaces::new(&cfg);
        assert_eq!(&ws.names[..3], &["a", "b", "c"]);
        assert_eq!(ws.names.len(), 10, "cells are padded to ten");
    }

    #[test]
    fn monitor_workspaces_are_not_hardcoded_to_ten() {
        let cfg = config::Bar::default();
        let mut ws = Workspaces::new(&cfg);
        ws.update(
            3,
            1,
            Some(vec!["web".into(), "code".into()]),
            vec![true, false],
        );
        assert_eq!(ws.offset, 3);
        assert_eq!(ws.active, 1);
        assert_eq!(ws.names, vec!["web", "code"]);
        assert_eq!(ws.occupied, vec![true, false]);
    }

    #[test]
    fn workspace_labels_can_be_renamed() {
        let cfg = config::Bar {
            tags: vec!["web".into(), "code".into(), "chat".into()],
            ..Default::default()
        };
        let ws = Workspaces::new(&cfg);
        assert_eq!(ws.names[0], "web");
        assert_eq!(ws.names[2], "chat");
        // Unset entries keep their number.
        assert_eq!(ws.names[3], "4");
    }

    #[test]
    fn unknown_modules_are_skipped() {
        let cfg = config::Config {
            bar: config::Bar {
                modules: vec!["clock".into(), "nonsense".into(), "battery".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        let mods = build(
            &cfg,
            status::Icons::plain(),
            Arc::new(Mutex::new(String::new())),
            Screen::default(),
        );
        assert_eq!(mods.len(), 2);
        assert_eq!(mods[0].name(), "clock");
        assert_eq!(mods[1].name(), "battery");
    }

    #[test]
    fn a_still_media_title_is_cut_to_media_width() {
        // niruxwork 2026-12-08: on battery (frugal) the whole title was drawn.
        let track = av::Media {
            artist: "Riks".into(),
            title: "Morgongänget: Centern rasar i ny mätning".into(),
            playing: true,
            position: None,
        };
        let mut scroller = crate::scroll::Scroller::new(32);
        scroller.observe(&track.line(usize::MAX));
        let still = media_window(&scroller, &track, true);
        assert_eq!(still.chars().count(), 32, "{still}");
        assert!(still.ends_with('…'));
        assert!(media_window(&scroller, &track, false).chars().count() <= 32);
        let short = av::Media {
            title: "Short".into(),
            ..track
        };
        assert_eq!(media_window(&scroller, &short, true), "Riks - Short");
    }

    #[test]
    fn media_controls_are_explicit_and_player_aware() {
        let mut media = Media::new(Some("mpv".into()), false, ">", 10);
        let right = media.control(Input::Right).and_then(|c| c.command);
        assert_eq!(
            right,
            Some((
                "playerctl".into(),
                vec!["-p".into(), "mpv".into(), "play-pause".into()]
            ))
        );
        let up = media.control(Input::ScrollUp).and_then(|c| c.command);
        assert_eq!(
            up,
            Some((
                "playerctl".into(),
                vec!["-p".into(), "mpv".into(), "previous".into()]
            ))
        );
        let down = media.control(Input::ScrollDown).and_then(|c| c.command);
        assert_eq!(
            down,
            Some((
                "playerctl".into(),
                vec!["-p".into(), "mpv".into(), "next".into()]
            ))
        );
    }

    #[test]
    fn volume_controls_exist_even_when_the_provider_is_missing() {
        let mut volume = Volume::new(crate::av::VolumeIcons::plain());
        for input in [
            Input::Right,
            Input::Middle,
            Input::ScrollUp,
            Input::ScrollDown,
        ] {
            assert!(
                volume.control(input).is_some(),
                "control mapping is missing for {input:?}"
            );
        }
    }

    #[test]
    fn disabled_status_modules_have_no_render_or_popup_targets() {
        let mut cfg = config::Config::default();
        cfg.bar.modules = vec![
            "battery".into(),
            "network".into(),
            "clock".into(),
            "volume".into(),
        ];
        cfg.bar.battery = false;
        cfg.bar.network = false;
        cfg.bar.show_date = false;
        cfg.bar.show_time = false;
        let modules = build(
            &cfg,
            status::Icons::plain(),
            Arc::new(Mutex::new(String::new())),
            Screen::default(),
        );
        assert_eq!(modules.len(), 1);
        assert_eq!(modules[0].name(), "volume");
        cfg.bar.show_time = true;
        let modules = build(
            &cfg,
            status::Icons::plain(),
            Arc::new(Mutex::new(String::new())),
            Screen::default(),
        );
        assert_eq!(modules.len(), 2);
        assert_eq!(modules[0].name(), "clock");
    }

    #[test]
    fn the_remote_module_shows_sessions_and_disconnects_them() {
        let mut sessions = Vec::new();
        assert_eq!(remote_text("rd", &sessions), "");
        assert!(remote_actions(&sessions).is_empty());
        assert!(crate::remote::apply_line(
            &mut sessions,
            r#"[{"id":"s1","target":"othala","kind":"desktop","protocol":"nirux","stats":{"rtt_ms":15,"fps":60}},
                {"id":"s2","target":"winhost","kind":"screen","protocol":"rdp","stats":{"rtt_ms":400}}]"#
        ));
        assert_eq!(remote_text("rd", &sessions), "rd 2");
        assert_eq!(remote_tint(&sessions), Tint::Alert);
        assert_eq!(remote_tint(&sessions[..1]), Tint::Accent);
        let detail = remote_detail(&sessions);
        assert_eq!(detail[0], "othala (own desktop) · good link");
        assert_eq!(detail[1], "  15 ms · 60 fps");
        assert!(detail.iter().all(|l| l.chars().count() <= 40), "{detail:?}");
        let argv: Vec<(String, Vec<String>)> = remote_actions(&sessions)
            .into_iter()
            .map(|a| a.control.unwrap().command.unwrap())
            .collect();
        assert_eq!(argv.len(), 3);
        assert_eq!(argv[0].0, "niruremote");
        assert_eq!(argv[0].1, ["disconnect", "s1"]);
        assert_eq!(argv[2].1, ["disconnect", "all"]);
        let viewers =
            crate::remote::parse_host(r#"[{"id":"7","user":"niru","from":"laptop"}]"#).unwrap();
        let host: Vec<_> = remote_host_actions(&viewers)
            .into_iter()
            .map(|a| a.control.unwrap().command.unwrap().1)
            .collect();
        assert_eq!(host, [["host", "disconnect", "7"]]);
    }
}

#[cfg(test)]
mod awake_tests {
    use super::*;
    use crate::status::{parse_idle_holders, IdleHolder};

    #[test]
    fn the_awake_panel_says_who_and_offers_to_ignore_a_request() {
        let holders = parse_idle_holders(
            "file\t1000\nsession\tstudio\napp\t5\ton\tHelium\tVideo Wake Lock\napp\t6\tignored\tmpv\tvideo\nnonsense",
        );
        assert_eq!(holders.len(), 4);
        assert!(holders
            .iter()
            .all(|h| h.holds() || matches!(h, IdleHolder::App { cookie: 6, .. })));
        assert_eq!(
            awake_lines(&holders, 1000 - 125),
            vec![
                "Keep awake: on, 3 min left",
                "Studio mode (a DAW is open, or turned on by hand)",
                "Helium: Video Wake Lock",
                "",
                "Ignored: mpv: video",
            ]
        );
        let rows = awake_actions(&holders);
        let commands: Vec<Vec<String>> = rows
            .iter()
            .map(|r| {
                r.control
                    .as_ref()
                    .unwrap()
                    .command
                    .as_ref()
                    .unwrap()
                    .1
                    .clone()
            })
            .collect();
        assert_eq!(
            commands,
            vec![
                vec!["idle".to_string(), "off".into()],
                vec!["studio".to_string(), "off".into()],
                vec!["idle".to_string(), "ignore".into(), "5".into()],
            ]
        );
        assert!(rows.iter().all(|r| r.stay), "the panel shows the new state");
        assert!(rows[2].label.ends_with("Ignore Helium: Video Wake Lock"));
    }

    #[test]
    fn nothing_holding_hides_the_module() {
        let mut m = Awake {
            icons: status::Icons::plain(),
        };
        *status::IDLE_HOLDERS.lock().unwrap() = "app\t6\tignored\tmpv\tvideo".into();
        assert_eq!(m.render(), "", "only an ignored request");
        assert!(m.popup().is_none());
        *status::IDLE_HOLDERS.lock().unwrap() = "app\t7\ton\tmpv\tvideo".into();
        assert_eq!(m.render(), "awake");
        assert_eq!(m.popup().unwrap().0, "Kept awake");
        status::IDLE_HOLDERS.lock().unwrap().clear();
        assert_eq!(m.render(), "");
        assert_eq!(
            parse_idle_holders("app\t5\ton\tA\u{7}pp\t"),
            vec![IdleHolder::App {
                cookie: 5,
                ignored: false,
                app: "App".into(),
                reason: String::new()
            }]
        );
    }
}

#[cfg(test)]
mod xruns_tests {
    use super::*;

    const WARNING: &str = "Audio dropouts: 4 xruns in 30 s\nalsa_output.usb-Focusrite_Scarlett_4i4 runs a buffer of 256 frames at 48000 Hz (5.3 ms).\nTry a larger buffer, 512 frames: [studio] pipewire_quantum = 512 (Settings, Studio mode), or the DAW's own buffer setting. A larger buffer adds latency.";

    #[test]
    fn the_xruns_panel_has_the_summary_as_title_and_the_advice_wrapped() {
        let (title, lines) = xruns_panel(WARNING).unwrap();
        assert_eq!(title, "Audio dropouts: 4 xruns in 30 s");
        assert!(lines.iter().all(|l| l.chars().count() <= 64), "{lines:?}");
        assert_eq!(
            lines.join(" "),
            WARNING.lines().skip(1).collect::<Vec<_>>().join(" ")
        );
        assert!(xruns_panel("").is_none());
        assert!(xruns_panel("\n\n").is_none());
    }

    #[test]
    fn the_xruns_module_shows_only_with_a_warning_and_dismisses_it() {
        let mut m = Xruns {
            icons: status::Icons::plain(),
        };
        status::XRUNS.lock().unwrap().clear();
        assert_eq!(m.render(), "");
        assert!(m.popup().is_none());
        assert!(m.actions().is_empty());
        *status::XRUNS.lock().unwrap() = WARNING.into();
        assert_eq!(m.render(), "xruns");
        assert_eq!(m.popup().unwrap().0, "Audio dropouts: 4 xruns in 30 s");
        let rows = m.actions();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].label.ends_with("Dismiss"));
        assert_eq!(
            rows[0].control.as_ref().unwrap().command.as_ref().unwrap(),
            &(
                "niructl".to_string(),
                vec!["studio".to_string(), "xruns".into(), "dismiss".into()]
            )
        );
        status::XRUNS.lock().unwrap().clear();
    }
}
