//! Configuration shared by NIRUWM and NIRUBAR.
//!
//! The file lives in `~/.config/niruwm/config.toml` (or `$XDG_CONFIG_HOME`).
//! Both programs read it; unknown keys are ignored so that installing NIRUBAR
//! before or after NIRUWM never rejects the other program's settings.
//!
//! The old 0.1 path `~/.config/niru/config.toml` is still read when the new
//! file does not exist, so an existing alpha configuration keeps working.
use serde::{Deserialize, Serialize};
use std::{error::Error, fs, path::PathBuf};

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn parse_clock(s: &str) -> Option<(u32, u32)> {
    let (hour, minute) = s.trim().split_once(':')?;
    let hour: u32 = hour.parse().ok()?;
    let minute: u32 = minute.parse().ok()?;
    (hour < 24 && minute < 60).then_some((hour, minute))
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub theme: String,
    pub gap: u16,
    pub border_width: u16,
    pub bar_height: u16,
    pub master_ratio: f32,
    pub terminal: Vec<String>,
    /// NIRUWM-only: second terminal. Read-only here so the shared file is
    /// accepted unchanged; NIRUBAR never starts programs from it.
    pub terminal_alt: Vec<String>,
    /// NIRUWM-only: browser command.
    pub browser: Vec<String>,
    pub launcher: Vec<String>,
    pub font_path: Option<String>,
    pub font_size: f32,
    pub bar: Bar,
    /// NIRUWM-only key bindings. Parsed as an opaque value: the bar must not
    /// reject a configuration that mentions keys it does not use.
    pub keys: Vec<toml::Value>,
    /// NIRUWM-only wallpaper settings. Parsed as an opaque value for the same
    /// reason as `keys`: one shared file must be accepted by both programs.
    pub wallpaper: toml::Value,
    /// NIRUWM-only login autostart entries; accepted opaquely here.
    pub autostart: toml::Value,
    /// NIRUWM/niructl launcher recipes; accepted opaquely here.
    pub recipes: toml::Value,
    /// NIRUWM-only monitor settings. Opaque here for the same reason as keys:
    /// the bar must accept the shared file whatever the window manager stores.
    pub monitors: toml::Value,
    /// NIRUWM/niructl night-light settings; accepted but not used by the bar.
    pub nightlight: toml::Value,
    /// NIRUWM/niructl brightness device and step; accepted but not used here.
    pub brightness: toml::Value,
    /// NIRUWM/niructl battery charge limit; accepted but not used here.
    pub battery: toml::Value,
    /// NIRUIDLE screensaver/lock timers; accepted but not used by the bar.
    pub idle: toml::Value,
    /// NIRUWM-only scratchpad settings.
    pub scratchpad: toml::Value,
    /// NIRUWM-only window swallowing (`[swallow]`, NIRUWM 0.19.0).
    pub swallow: toml::Value,
    /// NIRUWM-only studio mode (`[studio]`, NIRUWM 0.20.0).
    pub studio: toml::Value,
    /// NIRUWM-only picture-in-picture (`[pip]`, NIRUWM 0.32.0).
    pub pip: toml::Value,
    /// NIRUWM's notices about automatic changes (`[notices]`).
    pub notices: toml::Value,
    /// NIRUWM-only Scroll columns (`[scroll]`, NIRUWM 0.43.0).
    pub scroll: toml::Value,
    /// NIRUWM-only reopening of closed windows (`[reopen]`, NIRUWM 0.49.0).
    pub reopen: toml::Value,
    /// NIRUWM-only desktop modes (`[modes.NAME]` overrides and
    /// `[[modes.custom]]`, NIRUWM 0.47). Accepted opaquely so the shared
    /// file loads; the bar learns the modes from `niructl mode list`.
    pub modes: toml::Value,
    /// NIRUWM-only: no gaps or border with one tiled window (NIRUWM 0.32.0).
    /// Accepted so the shared file loads; the bar does not use it.
    pub smart_gaps: bool,
    /// NIRUWM-only window rules.
    pub rules: Vec<toml::Value>,
    /// The `sun` module's location: degrees, north and east positive. Set both
    /// to 0 to hide the times and explain it in the popup instead.
    ///
    /// Read only by NIRUWM, which saves and returns the windows of a session.
    /// Accepted here because the bar reads the same document and refuses
    /// fields it does not know: this one stopped every bar from starting on
    /// 18 October, one release after the same mistake with weather_latitude.
    pub restore_session: bool,
    /// Read only by NIRUBAR, but it lives at the top level of the file so that
    /// NIRUWM accepts the same document. A setting only one of the two
    /// programs knows is a config the other one refuses to start with, and a
    /// window manager that will not start is a session that will not start.
    pub weather_latitude: f64,
    pub weather_longitude: f64,
    /// Per-panel timeouts from `[popup_timeout]` in NIRUBAR's own file,
    /// `~/.config/nirubar/config.toml`. Never part of the shared document.
    #[serde(skip)]
    pub popup_timeouts: crate::popup_timeout::Overrides,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bar {
    /// Where the machine is, for the `sun` module: the sunrise and sunset times.
    /// Degrees, north and east positive. Set both to 0 to hide the times and
    /// explain it in the popup instead.
    ///
    /// Read only by NIRUBAR, but it lives at the top level of the file so NIRUWM
    /// accepts the same document. A setting that only one of the two programs
    /// knows is a config the other one refuses to start with, and a window
    /// manager that will not start is a session that will not start.
    /// `true` renders the bar as a dock window (NIRUWM only). Ignored by
    /// standalone use.
    pub enabled: bool,
    /// Screen edge: `top` (default) or `bottom`. NIRUWM tells NIRUBAR which
    /// edge to use; an unknown value behaves as `top`.
    pub position: String,
    /// Show a short hint of the focused window's title between the tags and
    /// the clock. Both `show_title` and `title` are accepted in the file.
    #[serde(alias = "title")]
    pub show_title: bool,
    /// Maximum number of characters kept from the window title.
    pub title_max: usize,
    /// Width reserved per workspace cell, in pixels.
    pub cell_width: u16,
    /// Draw the bar see-through instead of opaque. The bar has no alpha of its
    /// own on X11: this sets `_NET_WM_WINDOW_OPACITY`, which the compositor
    /// (picom in NIRUX) applies. Without a compositor the bar stays opaque,
    /// which is also what `false` gives.
    pub transparent: bool,
    /// Window opacity used when `transparent` is true, 0-100. Out-of-range
    /// values fall back to `DEFAULT_BAR_OPACITY`.
    pub opacity: u32,
    /// Separator drawn between the status groups.
    pub separator: String,
    /// Modules to show, in order: workspaces, network, battery, clock.
    pub modules: Vec<String>,
    /// Modules hidden while NIRUWM's root property `_NIRUWM_PRESENTING` is 1
    /// (`niructl present on`): private status such as media titles,
    /// notifications and updates stays off a shared screen. Hidden modules
    /// lose their click targets too, exactly as when they have nothing to show.
    pub presenting_hide: Vec<String>,
    /// Modules hidden while a desktop mode with `bar = "quiet"` is on (focus).
    /// `tray` and `title` may be listed too. Strict modes show only the clock
    /// whatever this says.
    pub quiet_hide: Vec<String>,
    /// `[bar.contextual]`: modules that show only while they are relevant.
    pub contextual: Contextual,
    /// `[bar.history]`: the once-a-minute sampler behind the panel graphs.
    pub history: History,
    /// Read by `nirux update` only: `true` keeps `modules` on the NIRUX
    /// default list and order at every update; `false` keeps your own list.
    pub follow_default_modules: bool,
    /// Always show input state, or hide healthy unmuted input until muted.
    pub microphone_visibility: String,
    /// The `mode` module: `always` (default) shows the mode icon also while
    /// the mode is normal, `active` only while another mode is on. An
    /// unknown value warns and behaves as `always`.
    pub mode_visibility: String,
    /// The `layout` module's icon: `classic` (default) shows one layout
    /// icon (Nirufont's `layout`, else Font Awesome's th-large) and the
    /// layout's name; `per-layout` shows each layout's own Nirufont icon
    /// (`layout-tile`, `layout-monocle`, `scroll-1-3` and so on). Without
    /// Nirufont it uses NIRUWM's Material glyph (needs Nerd Fonts 3) and
    /// falls back to the classic glyph where no font has it. Unknown values
    /// behave as `classic`.
    pub layout_icon: String,
    /// Workspace labels shown instead of 1..9.
    pub tags: Vec<String>,
    /// Preset for the workspace labels: 1 numbers, 2 icons, 3 text. Wins over
    /// `tags` when it names a known preset; absent or unknown keeps `tags`.
    pub workspace_layout: Option<u32>,
    /// `[bar.workspaces]`: which workspaces the module shows and in which
    /// style (NIRUBAR 0.45). Super+Alt+W and Super+Alt+Shift+W change them
    /// for the session (kept in ~/.local/state/nirubar/workspaces.toml);
    /// these keys are the defaults.
    pub workspaces: WorkspacesView,
    /// `[bar.powerhog]`: when the `powerhog` module shows a program that
    /// costs too much power on battery (NIRUBAR 0.46).
    pub powerhog: PowerHog,
    pub show_date: bool,
    pub show_time: bool,
    pub date_format: String,
    pub time_format: String,
    pub popups: bool,
    /// Seconds before an open panel closes itself. 0 keeps it until dismissed.
    pub popup_timeout_seconds: u32,
    /// Show a battery segment on laptops. Machines without a battery never
    /// show one, whatever this is set to.
    pub battery: bool,
    /// Show a network icon while a wired or wireless link is up.
    pub network: bool,
    /// Show a dedicated Wi-Fi segment when an adapter is present. The segment
    /// opens the Wi-Fi selector, including while the radio is off.
    pub wifi: bool,
    /// Use icons: Nirufont icons, else the old Font Awesome / Nerd Font
    /// glyphs, each checked against the loaded font. `false` gives plain
    /// ASCII labels.
    pub icons: bool,
    /// Characters kept from the media title before an ellipsis.
    pub media_width: usize,
    /// Minutes between package update checks. 0 asks every redraw, which is
    /// never a good idea; 30 is the default.
    pub update_check_minutes: u32,
    /// The `disk` module appears when `/` or `$HOME` is at least this full,
    /// in percent (1-99).
    pub disk_warn: u8,
    /// Minutes the focused window must stay the same before its title is
    /// shown. 0 shows it at once. A title that appears while you are still
    /// switching windows is noise; a short delay makes it a reward.
    #[serde(default)]
    pub title_delay_seconds: u32,
    /// Width of the graph in the `pulse` popup, in characters.
    #[serde(default)]
    pub graph_width: usize,
    /// Own a system tray. The bar becomes the tray for the session, so
    /// applications that show an icon are visible in it.
    pub tray: bool,
    /// Whether the volume and media icons use glyphs. Follows `icons`; the
    /// bar narrows it per glyph to what the font can draw.
    #[serde(skip)]
    pub volume_icons: Option<crate::av::VolumeIcons>,
    #[serde(skip)]
    pub media_icons: Option<crate::av::MediaIcons>,
}

/// `[bar.workspaces]`. Unknown keys and values are accepted (an unknown
/// value warns and behaves as the default), so an older or newer file never
/// stops the bar.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct WorkspacesView {
    /// `all` (default), `occupied` (workspaces with windows and the active
    /// one), `active` (only the active one) or `none` (the module hidden).
    /// A workspace asking for attention is always shown.
    pub show: String,
    /// `numbers` (default: the labels as before, `tags`), `retro` (chrome
    /// block digits), `icons`, `words` or `roman` (I to X).
    pub style: String,
    /// `retro`: the active workspace lights up and grows in 150 ms. `false`
    /// changes at once.
    pub animate: bool,
    /// `icons`: one Nirufont icon name (or a glyph) per workspace. Missing
    /// or unknown entries show the number.
    pub icons: Vec<String>,
    /// `words`: one short word per workspace; missing entries show the number.
    pub words: Vec<String>,
}

impl Default for WorkspacesView {
    fn default() -> Self {
        Self {
            show: "all".into(),
            style: "numbers".into(),
            animate: true,
            icons: crate::wsview::DEFAULT_ICONS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            words: crate::wsview::DEFAULT_WORDS
                .iter()
                .map(|s| s.to_string())
                .collect(),
        }
    }
}

/// `[bar.powerhog]`. Unknown keys are accepted, so an older or newer file
/// never stops the bar; out-of-range numbers are clamped.
///
/// Since NIRUBAR 0.47 a program must stay busy on average over a long window
/// (`window_seconds`, default two minutes) before the bar shows a red icon,
/// and it leaves only once its average falls under `clear_percent`
/// (hysteresis), so a browser's normal bursts never light it up.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct PowerHog {
    /// `false` keeps the module hidden and samples nothing, also while it
    /// stays in `modules` (which `nirux update` keeps on the default list).
    pub enabled: bool,
    /// A program whose average over `window_seconds` reaches this share of
    /// one CPU core (percent; several busy threads can go over 100)...
    pub cpu_percent: u32,
    /// ...or this many wake-ups a second on average over the window (how
    /// often its threads were put on a CPU). 0 turns this test off...
    pub wakeups: u32,
    /// ...is shown. The window, in seconds (30-900; tests may go down to 4).
    pub window_seconds: Option<u32>,
    /// A shown program leaves once its window average is under this share
    /// of a core (and under the same fraction of `wakeups`); must be below
    /// `cpu_percent`.
    pub clear_percent: u32,
    /// A shown program stays at least this many seconds, so the icon never
    /// flickers.
    pub min_shown_seconds: u32,
    /// Seconds between two looks at /proc, on battery only (2-60).
    pub interval_seconds: u32,
    /// Program names (as `ps -o comm` shows them) never shown.
    pub ignore: Vec<String>,
    /// NIRUBAR 0.46 name of the window. Still read: it is the window when
    /// `window_seconds` is not set (at least 60 s).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sustain_seconds: Option<u32>,
}

impl PowerHog {
    /// The averaging window in seconds: `window_seconds`, else the old
    /// `sustain_seconds` (at least 60), else 120.
    pub fn window(&self) -> u32 {
        match (self.window_seconds, self.sustain_seconds) {
            (Some(w), _) => w.clamp(4, 900),
            (None, Some(s)) => s.clamp(60, 900),
            (None, None) => 120,
        }
    }

    /// The share of a core under which a shown program leaves.
    pub fn clear(&self) -> u32 {
        self.clear_percent.min(self.cpu_percent.max(1) - 1).max(1)
    }
}

impl Default for PowerHog {
    fn default() -> Self {
        Self {
            enabled: true,
            cpu_percent: 80,
            wakeups: 2000,
            window_seconds: None,
            clear_percent: 50,
            min_shown_seconds: 60,
            interval_seconds: 10,
            ignore: Vec::new(),
            sustain_seconds: None,
        }
    }
}

/// `[bar.contextual]`: true (the default) shows a module only while it has
/// something to say; false shows it all the time, with an idle icon.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Contextual {
    /// Headset batteries: only while a device reports one.
    pub headset: bool,
    /// Removable drives: only while one is plugged in.
    pub drives: bool,
    /// NIRUCLIP: only while a recording runs (or needs attention).
    pub recording: bool,
    /// NIRUDICTATE: only while it listens or transcribes.
    pub dictation: bool,
    /// Media: only while something plays (and a short while after a pause).
    pub media: bool,
}

impl Default for Contextual {
    fn default() -> Self {
        Self {
            headset: true,
            drives: true,
            recording: true,
            dictation: true,
            media: true,
        }
    }
}

impl Contextual {
    /// Whether `module` is contextual under this configuration.
    #[allow(dead_code)]
    pub fn on(&self, module: &str) -> bool {
        match module {
            "headset" => self.headset,
            "drives" => self.drives,
            "recording" => self.recording,
            "dictation" => self.dictation,
            "media" => self.media,
            _ => false,
        }
    }
}

/// `[bar.history]`: CPU, temperature, memory, network and battery, one
/// sample a minute, kept in memory and in a small state file.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct History {
    pub enabled: bool,
    /// Hours kept, 1 to 24 (the graphs offer 1 h, 6 h and 24 h).
    pub keep_hours: u32,
}

impl Default for History {
    fn default() -> Self {
        Self {
            enabled: true,
            keep_hours: 24,
        }
    }
}

/// The modules `[bar] quiet_hide` lists when the file does not: everything
/// that invites a look away from the work. Volume, microphone, network,
/// battery, the mode itself and the clock stay.
pub fn default_quiet_hide() -> Vec<String> {
    [
        "media",
        "weather",
        "sun",
        "updates",
        "niruxupdate",
        "restart",
        "nirusec",
        "notifications",
        "tasks",
        "agent",
        "share",
        "pulse",
        "uptime",
        "tray",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// The modules `[bar] presenting_hide` lists when the file does not.
pub fn default_presenting_hide() -> Vec<String> {
    [
        "media",
        "notifications",
        "agent",
        "share",
        "tailscale",
        "updates",
        "niruxupdate",
        "nirusec",
        "dictation",
        "tasks",
        "weather",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

impl Bar {
    /// True when `module` is hidden from the bar right now: presenting is on
    /// and the module is listed in `presenting_hide`.
    pub fn hidden_while_presenting(&self, module: &str, presenting: bool) -> bool {
        presenting && self.presenting_hide.iter().any(|m| m == module)
    }

    /// Volume icons resolved against the loaded font.
    pub fn volume_icons(&self) -> crate::av::VolumeIcons {
        self.volume_icons
            .clone()
            .unwrap_or_else(crate::av::VolumeIcons::plain)
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            weather_latitude: 0.0,
            weather_longitude: 0.0,
            restore_session: false,
            theme: "niru-noir".into(),
            gap: 8,
            border_width: 2,
            bar_height: 28,
            master_ratio: 0.55,
            terminal: vec!["kitty".into()],
            terminal_alt: Vec::new(),
            browser: vec!["brave".into()],
            launcher: vec!["nirulauncher".into(), "--apps".into()],
            font_path: None,
            font_size: 15.0,
            bar: Bar::default(),
            keys: Vec::new(),
            wallpaper: toml::Value::Table(Default::default()),
            autostart: toml::Value::Table(Default::default()),
            recipes: toml::Value::Array(Default::default()),
            monitors: toml::Value::Table(Default::default()),
            nightlight: toml::Value::Table(Default::default()),
            brightness: toml::Value::Table(Default::default()),
            battery: toml::Value::Table(Default::default()),
            idle: toml::Value::Table(Default::default()),
            scratchpad: toml::Value::Table(Default::default()),
            swallow: toml::Value::Table(Default::default()),
            studio: toml::Value::Table(Default::default()),
            pip: toml::Value::Table(Default::default()),
            notices: toml::Value::Table(Default::default()),
            scroll: toml::Value::Table(Default::default()),
            reopen: toml::Value::Table(Default::default()),
            modes: toml::Value::Table(Default::default()),
            smart_gaps: true,
            rules: Vec::new(),
            popup_timeouts: Default::default(),
        }
    }
}

/// Workspace label presets selected by `[bar] workspace_layout`.
pub const WORKSPACE_LAYOUTS: u32 = 3;

/// Opacity used when the bar is transparent but `opacity` is out of range.
/// One definition for the default, the validator and the fallback.
pub const DEFAULT_BAR_OPACITY: u32 = 94;

/// Labels for a preset. `1` numbers, `2` icons, `3` text. Must match NIRUWM's
/// table: both programs render the same shared configuration.
pub fn workspace_layout_tags(layout: u32) -> Vec<String> {
    match layout {
        2 => [
            "\u{f0ac}", "\u{f121}", "\u{f086}", "\u{e795}", "\u{f075}", "\u{f0e0}", "\u{f07b}",
            "\u{f086}", "\u{f0e0}", "\u{f07b}",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
        3 => [
            "web", "ai", "ai", "ai", "term", "chat", "mail", "folder", "pchat", "term",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
        _ => (1..=10).map(|n| n.to_string()).collect(),
    }
}

impl Bar {
    /// Labels to render. `workspace_layout` wins when it names a known preset;
    /// otherwise the explicit `tags` list is used, which defaults to numbers.
    pub fn effective_tags(&self) -> Vec<String> {
        match self.workspace_layout {
            Some(n) if (1..=WORKSPACE_LAYOUTS).contains(&n) => workspace_layout_tags(n),
            _ => self.tags.clone(),
        }
    }

    /// Opacity to publish, or `None` when the bar must stay opaque.
    /// Out-of-range `opacity` falls back to `DEFAULT_BAR_OPACITY` rather than
    /// making the bar vanish or fail to start.
    pub fn effective_opacity(&self) -> Option<u32> {
        if !self.transparent {
            return None;
        }
        let percent = if (1..=100).contains(&self.opacity) {
            self.opacity
        } else {
            DEFAULT_BAR_OPACITY
        };
        // _NET_WM_WINDOW_OPACITY is a 32-bit fraction of 0xffffffff. Multiply in
        // u64 so a large percentage cannot overflow.
        let fraction = u64::from(percent) * u64::from(u32::MAX) / 100;
        Some(fraction as u32)
    }
}

impl Default for Bar {
    fn default() -> Self {
        Self {
            enabled: true,
            position: "top".into(),
            show_title: true,
            title_max: 20,
            cell_width: 30,
            transparent: true,
            opacity: DEFAULT_BAR_OPACITY,
            separator: "|".into(),
            follow_default_modules: true,
            presenting_hide: default_presenting_hide(),
            quiet_hide: default_quiet_hide(),
            contextual: Contextual::default(),
            history: History::default(),
            modules: vec![
                "workspaces".into(),
                "tabs".into(),
                "dictation".into(),
                "privacy".into(),
                "recording".into(),
                "scratchpad".into(),
                "layout".into(),
                "media".into(),
                "volume".into(),
                "microphone".into(),
                "brightness".into(),
                "display".into(),
                "remote".into(),
                "tailscale".into(),
                "network".into(),
                "wifi".into(),
                "bluetooth".into(),
                "mode".into(),
                "dnd".into(),
                "awake".into(),
                "xruns".into(),
                "buffer".into(),
                "powerhog".into(),
                "battery".into(),
                "updates".into(),
                "niruxupdate".into(),
                "restart".into(),
                "nirusec".into(),
                "vault".into(),
                "disk".into(),
                "share".into(),
                "weather".into(),
                "clock".into(),
            ],
            tags: (1..=10).map(|n| n.to_string()).collect(),
            workspace_layout: None,
            workspaces: WorkspacesView::default(),
            powerhog: PowerHog::default(),
            microphone_visibility: "always".into(),
            mode_visibility: "always".into(),
            layout_icon: "classic".into(),
            show_date: true,
            show_time: true,
            date_format: "%Y-%m-%d".into(),
            time_format: "%H:%M".into(),
            popups: true,
            popup_timeout_seconds: 6,
            battery: true,
            network: true,
            wifi: true,
            icons: true,
            media_width: 32,
            update_check_minutes: 30,
            disk_warn: 90,
            title_delay_seconds: 0,
            graph_width: 24,
            tray: true,
            volume_icons: None,
            media_icons: None,
        }
    }
}

/// The directory that holds `config.toml` and `themes/`.
pub fn directory() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        })
        .join("niruwm")
}

pub fn active_path() -> PathBuf {
    let primary = directory().join("config.toml");
    if primary.exists() {
        primary
    } else {
        let legacy = legacy_path();
        if legacy.exists() {
            legacy
        } else {
            primary
        }
    }
}

/// Toggle the focused-window title segment in the shared `[bar]` table.
///
/// The edit keeps comments and unrelated keys. Enabling also selects the
/// compact 20-character form, including the ellipsis when the title is longer.
pub fn toggle_title() -> Result<bool> {
    let path = active_path();
    let original = fs::read_to_string(&path).unwrap_or_default();
    let mut document: toml_edit::DocumentMut = original
        .parse()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let item = document
        .entry("bar")
        .or_insert(toml_edit::Item::Table(toml_edit::Table::new()));
    let table = item.as_table_mut().ok_or("bar must be a TOML table")?;
    let enabled = !table
        .get("title")
        .or_else(|| table.get("show_title"))
        .and_then(toml_edit::Item::as_bool)
        .unwrap_or(false);
    table["title"] = toml_edit::value(enabled);
    if enabled {
        table["title_max"] = toml_edit::value(20);
    }
    let parent = path.parent().ok_or("configuration directory is missing")?;
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(".config.toml.{}", std::process::id()));
    fs::write(&temp, document.to_string())?;
    fs::rename(&temp, &path)?;
    Ok(enabled)
}

/// Replace only the shared `[bar]` table with current compiled defaults.
/// Returns the backup path when an existing file was preserved.
pub fn reset_bar() -> Result<(PathBuf, Option<PathBuf>)> {
    reset_bar_at(&active_path(), &history_dir())
}

/// NIRUWM's history of working versions; a reset keeps the old file there
/// under its own time, so a second reset never replaces the first backup.
fn history_dir() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
        })
        .join("niruwm/config-history")
}

fn reset_bar_at(
    path: &std::path::Path,
    history: &std::path::Path,
) -> Result<(PathBuf, Option<PathBuf>)> {
    let path = path.to_path_buf();
    let original = match fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let mut document: toml_edit::DocumentMut = original
        .as_deref()
        .unwrap_or("")
        .parse()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let defaults = toml::to_string(&Bar::default())?;
    let fragment: toml_edit::DocumentMut = format!("[bar]\n{defaults}")
        .parse()
        .map_err(|e| format!("internal bar defaults: {e}"))?;
    document["bar"] = fragment["bar"].clone();
    let parent = path.parent().ok_or("configuration directory is missing")?;
    fs::create_dir_all(parent)?;
    let backup = match original.as_deref() {
        Some(text) => {
            fs::create_dir_all(history)?;
            let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
            // The same names as NIRUWM's history, so they sort in order.
            let mut n = 0;
            let mut backup = history.join(format!("{stamp}-{n:02}.toml"));
            while backup.exists() {
                n += 1;
                backup = history.join(format!("{stamp}-{n:02}.toml"));
            }
            fs::write(&backup, text)?;
            Some(backup)
        }
        None => None,
    };
    let temp = parent.join(format!(".config.toml.{}", std::process::id()));
    fs::write(&temp, document.to_string())?;
    fs::rename(&temp, &path)?;
    Ok((path, backup))
}

fn legacy_path() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        })
        .join("niru")
        .join("config.toml")
}

/// Tell the person once per error, also when NIRUWM accepted the file (a
/// key only the bar rejects). A marker in the runtime directory keeps the
/// bars of several screens and restarts from repeating it.
fn notify_fallback(error: &str) {
    let first = error.lines().next().unwrap_or(error);
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let marker = base.join("nirubar-config-error");
    if fs::read_to_string(&marker).ok().as_deref() == Some(first) {
        return;
    }
    let _ = fs::write(&marker, first);
    let body = format!(
        "{first}\nThe bar uses the last working settings until config.toml is fixed; then Super+Shift+R."
    );
    let _ = std::process::Command::new("notify-send")
        .args([
            "-u",
            "critical",
            "-a",
            "NIRUBAR",
            "Bar settings error",
            &body,
        ])
        .spawn();
}

impl Config {
    /// The shared file plus NIRUBAR's own per-panel timeouts.
    pub fn load() -> Result<Self> {
        let mut c = Self::load_shared()?;
        c.popup_timeouts = crate::popup_timeout::Overrides::load();
        Ok(c)
    }

    /// Seconds before the panel of `module` closes itself (0: until dismissed).
    pub fn popup_timeout(&self, module: &str) -> u32 {
        self.popup_timeouts
            .resolve(module, self.bar.popup_timeout_seconds)
    }

    fn load_shared() -> Result<Self> {
        let primary = directory().join("config.toml");
        let text = match fs::read_to_string(&primary) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                match fs::read_to_string(legacy_path()) {
                    Ok(s) => s,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        let value = toml::Value::Table(Default::default());
                        let mut c: Self = value.clone().try_into()?;
                        apply_appearance_defaults(&mut c, &value);
                        c.validate()?;
                        apply_ui_scale(&mut c);
                        return Ok(c);
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            Err(e) => return Err(e.into()),
        };
        Self::from_text(&text)
    }

    pub(crate) fn from_text(text: &str) -> Result<Self> {
        let value: toml::Value = text.parse()?;
        let mut c: Self = value.clone().try_into()?;
        apply_appearance_defaults(&mut c, &value);
        c.validate()?;
        apply_ui_scale(&mut c);
        Ok(c)
    }

    /// The configuration for starting the bar, which a typing error must not
    /// stop: the last working copy NIRUWM keeps, else the defaults. NIRUWM
    /// tells the person about the error, so the bar only logs it.
    pub fn load_resilient() -> Self {
        match Self::load() {
            Ok(c) => c,
            Err(e) => {
                eprintln!(
                    "nirubar: config.toml has an error, using the last working settings: {e}"
                );
                notify_fallback(&e.to_string());
                let last = std::env::var_os("XDG_STATE_HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| {
                        PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                            .join(".local/state")
                    })
                    .join("niruwm/config.last-good.toml");
                let mut c = fs::read_to_string(last)
                    .ok()
                    .and_then(|text| Self::from_text(&text).ok())
                    .unwrap_or_else(|| {
                        let value = toml::Value::Table(Default::default());
                        let mut c: Self = value.clone().try_into().unwrap_or_default();
                        apply_appearance_defaults(&mut c, &value);
                        apply_ui_scale(&mut c);
                        c
                    });
                c.popup_timeouts = crate::popup_timeout::Overrides::load();
                c
            }
        }
    }

    fn validate(&self) -> Result<()> {
        use std::fmt::Write as _;

        if !(8.0..=40.0).contains(&self.font_size)
            || !(0.1..=0.9).contains(&self.master_ratio)
            || self.gap > 100
            || self.border_width > 20
            || !(18..=100).contains(&self.bar_height)
            || self.terminal.is_empty()
            || self.launcher.is_empty()
        {
            return Err("Invalid geometry or empty command".into());
        }
        if self.bar.cell_width < 12 || self.bar.cell_width > 200 {
            return Err("bar.cell_width must be between 12 and 200".into());
        }
        if self.bar.title_max > 512 {
            return Err("bar.title_max must be at most 512".into());
        }
        for (name, format) in [
            ("date_format", &self.bar.date_format),
            ("time_format", &self.bar.time_format),
        ] {
            // Token parsing alone accepts parse-only directives such as %#z.
            // Exercise formatting through a fallible sink: to_string() would
            // panic on fmt::Error instead of returning a config diagnostic.
            if format.is_empty()
                || write!(
                    &mut String::new(),
                    "{}",
                    chrono::Local::now().format(format)
                )
                .is_err()
            {
                return Err(format!("bar.{name} must be a valid nonempty strftime format").into());
            }
        }
        if self.bar.tags.len() > 10 {
            return Err("bar.tags has more than ten entries".into());
        }
        for module in &self.bar.modules {
            // NIRUWM owns the shaped-name rule; the bar owns which names exist.
            // A future module must still be accepted by both programs.
            if module.is_empty() || !module.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                return Err(format!("unknown bar module {module:?}").into());
            }
        }
        if !matches!(self.bar.microphone_visibility.as_str(), "always" | "muted") {
            return Err("bar.microphone_visibility must be always or muted".into());
        }
        if !(1..=99).contains(&self.bar.disk_warn) {
            return Err("bar.disk_warn must be between 1 and 99".into());
        }
        let hog = &self.bar.powerhog;
        if hog.cpu_percent == 0
            || !(2..=60).contains(&hog.interval_seconds)
            || hog.clear_percent >= hog.cpu_percent
        {
            eprintln!(
                "nirubar: bar.powerhog needs cpu_percent above 0 and above clear_percent, and interval_seconds 2-60; out-of-range values are clamped"
            );
        }
        for line in crate::wsview::check(&self.bar.workspaces) {
            eprintln!("nirubar: {line}");
        }
        if !matches!(self.bar.mode_visibility.as_str(), "always" | "active") {
            eprintln!(
                "nirubar: bar.mode_visibility {:?} is not always or active; using always",
                self.bar.mode_visibility
            );
        }
        if !matches!(self.bar.layout_icon.as_str(), "classic" | "per-layout") {
            eprintln!(
                "nirubar: bar.layout_icon {:?} is not classic or per-layout; using classic",
                self.bar.layout_icon
            );
        }

        let wallpaper: WallpaperValidation = self.wallpaper.clone().try_into()?;
        if !["random", "fixed", "single"].contains(&wallpaper.mode.as_str()) {
            return Err("wallpaper.mode must be random, fixed or single".into());
        }
        if !["smart", "fill", "fit", "stretch", "center"].contains(&wallpaper.scale.as_str()) {
            return Err("wallpaper.scale must be smart, fill, fit, stretch or center".into());
        }
        if wallpaper.rotation_minutes > 100_000 {
            return Err("wallpaper.rotation_minutes is too large".into());
        }
        if !["art", "signature"].contains(&wallpaper.theme_style.as_str()) {
            return Err("wallpaper.theme_style must be art or signature".into());
        }
        if wallpaper.follow_theme && wallpaper.theme_dir.trim().is_empty() {
            return Err("wallpaper.theme_dir must not be empty when follow_theme is true".into());
        }

        let monitors: MonitorsValidation = self.monitors.clone().try_into()?;
        if monitors.workspaces == 0 || monitors.workspaces > 32 {
            return Err("monitors.workspaces must be between 1 and 32".into());
        }
        for profile in &monitors.profiles {
            if profile.name.is_empty() || profile.workspaces.is_empty() {
                return Err("monitors.profiles entries need a name and workspaces".into());
            }
        }
        // The same names NIRUWM accepts; a typo is refused here too, so the two
        // programs can never disagree about a file they share.
        // NIRUWM 0.43 added bstack, bstack-horizontal, deck, grid and
        // gaplessgrid (and NIRUWM writes the layout a workspace uses back into
        // this file), so they must be known here as well.
        let known = |name: &String| KNOWN_LAYOUTS.contains(&name.as_str());
        if let Some(bad) = monitors.layouts.iter().find(|l| !known(l)) {
            return Err(format!("monitors.layouts: unknown layout {bad}").into());
        }
        for profile in &monitors.profiles {
            if let Some(bad) = profile.layouts.iter().find(|l| !known(l)) {
                return Err(
                    format!("monitors.profiles {}: unknown layout {bad}", profile.name).into(),
                );
            }
        }

        let nightlight: NightlightValidation = self.nightlight.clone().try_into()?;
        if !(-90.0..=90.0).contains(&nightlight.latitude)
            || !(-180.0..=180.0).contains(&nightlight.longitude)
            || !(1000..=10_000).contains(&nightlight.temperature)
            || !(1000..=10_000).contains(&nightlight.day_temperature)
        {
            return Err("nightlight latitude/longitude/temperature out of range".into());
        }
        if !(1000..=10_000).contains(&nightlight.start_temperature) {
            return Err("nightlight.start_temperature must be 1000..10000 K".into());
        }
        if !matches!(
            nightlight.mode.as_str(),
            "manual" | "fixed" | "solar" | "gradual"
        ) {
            return Err("nightlight.mode must be manual, fixed, solar or gradual".into());
        }
        if parse_clock(&nightlight.on).is_none() || parse_clock(&nightlight.off).is_none() {
            return Err("nightlight.on/off must be HH:MM".into());
        }
        if parse_clock(&nightlight.not_before).is_none()
            || parse_clock(&nightlight.deepest_at).is_none()
        {
            return Err("nightlight.not_before/deepest_at must be HH:MM".into());
        }

        let scratchpad: ScratchpadValidation = self.scratchpad.clone().try_into()?;
        if !(0.1..=0.95).contains(&scratchpad.width) || !(0.1..=0.95).contains(&scratchpad.height) {
            return Err("scratchpad.width and height must be between 0.1 and 0.95".into());
        }
        if scratchpad.command.is_empty() {
            return Err("scratchpad.command must not be empty".into());
        }
        let Some(default_class) = scratchpad_class(&scratchpad.command) else {
            return Err(
                "scratchpad.command needs a window class, for example [\"kitty\", \"--class\", \"scratchpad\"]"
                    .into(),
            );
        };
        // The same rules, and messages, as NIRUWM: both programs read this
        // file and must accept and refuse exactly the same scratchpads.
        let mut seen = Vec::new();
        let mut classes = vec![default_class];
        let size_ok = |v: f32| (0.1..=0.95).contains(&v);
        for slot in &scratchpad.slot {
            let n = slot.number;
            if !(1..=9).contains(&n) {
                return Err(format!(
                    "scratchpad.slot number must be 1 to 9 (Super+Alt+1..9), got {n}"
                )
                .into());
            }
            if seen.contains(&n) {
                return Err(format!("scratchpad.slot {n} is listed twice").into());
            }
            seen.push(n);
            for (name, value) in [("width", slot.width), ("height", slot.height)] {
                if value.is_some_and(|v| !size_ok(v)) {
                    return Err(format!(
                        "scratchpad.slot {n}: {name} must be between 0.1 and 0.95"
                    )
                    .into());
                }
            }
            if slot.command.is_empty() {
                continue;
            }
            let Some(class) = scratchpad_class(&slot.command) else {
                return Err(format!(
                    "scratchpad.slot {n}: command needs a window class, for example [\"kitty\", \"--class\", \"scratch-{n}\", \"-e\", \"btop\"]"
                )
                .into());
            };
            if classes.contains(&class) {
                return Err(format!(
                    "scratchpad.slot {n}: class {class:?} is already used by another scratchpad; give each one its own --class"
                )
                .into());
            }
            classes.push(class);
        }

        for value in &self.rules {
            let rule: RuleValidation = value.clone().try_into()?;
            if rule.class.is_empty() {
                return Err("rules entries need a class".into());
            }
        }
        Ok(())
    }
}

/// Read the versioned appearance contract. Invalid files are ignored so a bad
/// edit never replaces the currently working theme.
fn appearance_value() -> Option<toml::Value> {
    let path = directory().join("appearance.toml");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            eprintln!("nirubar: {}: {e}", path.display());
            return None;
        }
    };
    let value: toml::Value = match text.parse() {
        Ok(value) => value,
        Err(e) => {
            eprintln!("nirubar: {}: {e}", path.display());
            return None;
        }
    };
    if value.get("schema").and_then(|v| v.as_integer()) != Some(1) {
        eprintln!("nirubar: {}: unsupported appearance schema", path.display());
        return None;
    }
    if let Some(colors) = value.get("colors") {
        let Some(colors) = colors.as_table() else {
            eprintln!("nirubar: {}: colors must be a table", path.display());
            return None;
        };
        for colour in colors.values() {
            let Some(text) = colour.as_str() else {
                eprintln!("nirubar: {}: colours must be strings", path.display());
                return None;
            };
            if Theme::pixel(text).is_err() {
                eprintln!("nirubar: {}: invalid colour {text:?}", path.display());
                return None;
            }
        }
    }
    if let Some(size) = value.get("font").and_then(|font| font.get("size")) {
        if !size
            .as_float()
            .is_some_and(|size| size.is_finite() && size > 0.0)
        {
            eprintln!("nirubar: {}: font.size must be positive", path.display());
            return None;
        }
    }
    if let Some(motion) = value.get("motion").and_then(|motion| motion.get("reduced")) {
        if motion.as_bool().is_none() {
            eprintln!(
                "nirubar: {}: motion.reduced must be boolean",
                path.display()
            );
            return None;
        }
    }
    Some(value)
}

fn appearance_colour(value: &toml::Value, key: &str) -> Option<String> {
    value.get("colors")?.get(key)?.as_str().map(str::to_string)
}

/// Scale factor for the bar's default geometry on high-DPI displays.
///
/// `NIRU_UI_SCALE` wins when it is set. Otherwise the X resource `Xft.dpi` is
/// read once at startup and divided by 96. The result is deliberately bounded:
/// a bogus or absent value must not make the bar unusable.
fn ui_scale() -> f32 {
    let explicit = std::env::var("NIRU_UI_SCALE").ok();
    let dpi = if explicit.is_none() {
        std::process::Command::new("xrdb")
            .args(["-query"])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .and_then(|out| {
                String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .find_map(|line| {
                        let (key, value) = line.split_once(':')?;
                        (key.trim() == "Xft.dpi").then(|| value.trim().parse::<f32>().ok())?
                    })
            })
    } else {
        None
    };
    scale_from(explicit.as_deref(), dpi)
}

fn scale_from(explicit: Option<&str>, dpi: Option<f32>) -> f32 {
    explicit
        .and_then(|value| value.trim().parse::<f32>().ok())
        .or_else(|| dpi.map(|dpi| dpi / 96.0))
        .filter(|scale| scale.is_finite())
        .map(|scale| scale.clamp(0.75, 2.5))
        .unwrap_or(1.0)
}

/// Apply the detected scale once, after the user's explicit geometry has been
/// read. Clamping keeps the values inside the same ranges the config accepts.
fn apply_ui_scale(cfg: &mut Config) {
    let scale = ui_scale();
    if (scale - 1.0).abs() < 0.001 {
        return;
    }
    cfg.font_size = (cfg.font_size * scale).clamp(8.0, 40.0);
    cfg.bar_height = (f32::from(cfg.bar_height) * scale)
        .round()
        .clamp(18.0, 100.0) as u16;
    cfg.bar.cell_width = (f32::from(cfg.bar.cell_width) * scale)
        .round()
        .clamp(12.0, 200.0) as u16;
}

fn appearance_font_size(value: &toml::Value) -> Option<f32> {
    value.get("font")?.get("size")?.as_float().map(|v| v as f32)
}

fn appearance_font_path(value: &toml::Value) -> Option<String> {
    value.get("font")?.get("path")?.as_str().map(str::to_string)
}

fn appearance_spacing(value: &toml::Value, key: &str) -> Option<u16> {
    value
        .get("spacing")?
        .get(key)?
        .as_integer()
        .and_then(|n| u16::try_from(n).ok())
}

fn apply_appearance_defaults(cfg: &mut Config, file: &toml::Value) {
    let Some(appearance) = appearance_value() else {
        return;
    };
    if file.get("font_size").is_none() {
        if let Some(size) = appearance_font_size(&appearance) {
            cfg.font_size = size;
        }
    }
    if file.get("font_path").is_none() {
        if let Some(path) = appearance_font_path(&appearance) {
            cfg.font_path = Some(path);
        }
    }
    if file.get("gap").is_none() {
        if let Some(gap) = appearance_spacing(&appearance, "gap") {
            cfg.gap = gap;
        }
    }
    if file.get("border_width").is_none() {
        if let Some(width) = appearance
            .get("focus")
            .and_then(|focus| focus.get("width"))
            .and_then(|width| width.as_integer())
            .and_then(|width| u16::try_from(width).ok())
            .or_else(|| appearance_spacing(&appearance, "border_width"))
        {
            cfg.border_width = width;
        }
    }
    if file.get("bar_height").is_none() {
        if let Some(height) = appearance_spacing(&appearance, "bar_height") {
            cfg.bar_height = height;
        }
    }
}

/// Whether non-essential movement such as the scrolling media title is off.
pub fn appearance_reduced_motion() -> bool {
    appearance_value()
        .and_then(|value| value.get("motion")?.get("reduced")?.as_bool())
        .unwrap_or(false)
}

/// Validation mirrors of NIRUWM's typed shared sections. NIRUBAR stores these
/// sections as opaque TOML so it accepts settings it does not use, but it must
/// reject the same invalid values as the window manager. Keep this in sync with
/// `niruwm/src/config.rs`; the shared config fixture suite checks the contract.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct WallpaperValidation {
    enabled: bool,
    dir: String,
    mode: String,
    file: String,
    rotation_minutes: u32,
    scale: String,
    files: Vec<String>,
    shuffle_on_start: bool,
    follow_theme: bool,
    theme_dir: String,
    /// `art` or `signature` (NIRUWM 0.24.0 and later).
    theme_style: String,
    /// Per-screen pictures; NIRUWM validates them, the bar only has to accept
    /// the shared file unchanged.
    outputs: Vec<toml::Value>,
}

impl Default for WallpaperValidation {
    fn default() -> Self {
        Self {
            enabled: false,
            dir: "~/Pictures/Wallpapers".into(),
            mode: "random".into(),
            file: String::new(),
            rotation_minutes: 10,
            scale: "fill".into(),
            files: Vec::new(),
            shuffle_on_start: true,
            follow_theme: true,
            theme_dir: "~/Pictures/Wallpapers/NIRU".into(),
            theme_style: "art".into(),
            outputs: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct MonitorsValidation {
    workspaces: usize,
    profiles: Vec<MonitorProfileValidation>,
    /// Workspace layouts NIRUWM keeps. The bar shares this file and must
    /// accept what the window manager writes after a workspace change.
    #[serde(default)]
    layouts: Vec<String>,
    /// Per-workspace master ratios written by NIRUWM. Accepted, not used.
    #[serde(default)]
    #[allow(dead_code)]
    master_ratios: Vec<f32>,
    /// Per-workspace master counts written by NIRUWM. Accepted, not used.
    #[serde(default)]
    #[allow(dead_code)]
    nmasters: Vec<usize>,
    /// NIRUWM 0.41's workspace back and forth. Accepted, not used.
    #[serde(default)]
    #[allow(dead_code)]
    back_and_forth: bool,
}

impl Default for MonitorsValidation {
    fn default() -> Self {
        Self {
            workspaces: 10,
            profiles: Vec::new(),
            layouts: Vec::new(),
            master_ratios: Vec::new(),
            nmasters: Vec::new(),
            back_and_forth: false,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)] // fields enforce the shared TOML schema
struct MonitorProfileValidation {
    name: String,
    workspaces: Vec<String>,
    primary: bool,
    /// This screen's own workspace layouts, written by NIRUWM.
    #[serde(default)]
    layouts: Vec<String>,
    /// This screen's per-workspace ratios, written by NIRUWM.
    #[serde(default)]
    #[allow(dead_code)]
    master_ratios: Vec<f32>,
    /// This screen's per-workspace master counts, written by NIRUWM.
    #[serde(default)]
    #[allow(dead_code)]
    nmasters: Vec<usize>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct NightlightValidation {
    latitude: f64,
    longitude: f64,
    temperature: u32,
    mode: String,
    on: String,
    off: String,
    day_temperature: u32,
    /// NIRUWM 0.30 gradual mode: the evening start temperature, the earliest
    /// start and the time the night temperature is reached. Read by NIRUWM
    /// only; accepted and checked here because the file is shared.
    start_temperature: u32,
    not_before: String,
    deepest_at: String,
}

impl Default for NightlightValidation {
    fn default() -> Self {
        Self {
            latitude: 0.0,
            longitude: 0.0,
            temperature: 3400,
            mode: "manual".into(),
            on: "20:00".into(),
            off: "07:00".into(),
            day_temperature: 6500,
            start_temperature: 4500,
            not_before: "19:00".into(),
            deepest_at: "22:00".into(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ScratchpadValidation {
    command: Vec<String>,
    width: f32,
    height: f32,
    /// NIRUWM 0.17.7: hide the shown scratchpad when another window gets the
    /// focus. Read by NIRUWM only; accepted here because the file is shared.
    #[allow(dead_code)]
    hide_on_focus_loss: bool,
    slot: Vec<ScratchpadSlotValidation>,
}

/// `[[scratchpad.slot]]`, NIRUWM 0.17.4: numbered scratchpads 1-9.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ScratchpadSlotValidation {
    number: u8,
    command: Vec<String>,
    width: Option<f32>,
    height: Option<f32>,
}

/// The window class a scratchpad command sets, as NIRUWM reads it.
fn scratchpad_class(command: &[String]) -> Option<String> {
    let flag = |arg: &str| matches!(arg, "--class" | "-class" | "--app-id" | "-name" | "--name");
    let mut args = command.iter().peekable();
    while let Some(arg) = args.next() {
        if let Some((name, value)) = arg.split_once('=') {
            if flag(name) && !value.is_empty() {
                return Some(value.to_ascii_lowercase());
            }
        }
        if flag(arg) {
            if let Some(value) = args.peek().filter(|v| !v.is_empty()) {
                return Some(value.to_ascii_lowercase());
            }
        }
    }
    None
}

impl Default for ScratchpadValidation {
    fn default() -> Self {
        Self {
            command: vec!["kitty".into(), "--class".into(), "scratchpad".into()],
            width: 0.6,
            height: 0.6,
            hide_on_focus_loss: false,
            slot: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)] // fields enforce the shared TOML schema
struct RuleValidation {
    class: String,
    workspace: Option<u32>,
    floating: Option<bool>,
    center: Option<bool>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    pub name: String,
    pub background: String,
    pub foreground: String,
    pub muted: String,
    pub border: String,
    pub focus: String,
    /// The attention colour: a workspace cell holding a window that asked
    /// for attention. Optional, so a theme file without it stays valid for
    /// every program that reads the file; see `urgent_pixel`.
    #[serde(default)]
    pub urgent: Option<String>,
}

/// The attention colour of each built-in theme, the same table as NIRUWM's.
/// Kept in code rather than in the theme files: those are also read by
/// programs that refuse unknown keys.
pub fn builtin_urgent(theme: &str) -> Option<&'static str> {
    Some(match theme {
        "niru-noir" => "d7b36a",
        "niru-nord" => "ebcb8b",
        "niru-satie" => "d4a35a",
        "niru-carl-larsson" => "b7791f",
        "niru-forest-vigil" => "d9a441",
        "niru-blood-of-urdr" => "e0a84e",
        "niru-root-and-stone" => "d9822b",
        "niru-blue-horizon" => "e5b567",
        "niru-the-norns" => "d6a55c",
        "niru-winter-nights" => "e09a5f",
        _ => return None,
    })
}

/// An amber that reads on `background`, for a user theme without its own
/// attention colour: darker on light themes, softer on dark ones.
pub fn derived_urgent(background: u32) -> u32 {
    let (r, g, b) = (
        (background >> 16) & 0xff,
        (background >> 8) & 0xff,
        background & 0xff,
    );
    let luminance = (2126 * r + 7152 * g + 722 * b) / 10_000;
    if luminance > 140 {
        0xb7791f
    } else {
        0xd7b36a
    }
}

/// A built-in theme from NIRUKIT's palette table, with its display name
/// ("niru-root-and-stone" is "Niru Root and Stone", as in its theme file).
fn builtin(id: &str) -> Option<Theme> {
    let [background, foreground, muted, border, focus] =
        nirukit::theme::builtin_colors(id)?.map(|c| format!("{c:06x}"));
    let name = id
        .split('-')
        .map(|word| match word {
            "of" | "and" => word.to_string(),
            _ => {
                let mut chars = word.chars();
                chars.next().map_or_else(String::new, |first| {
                    first.to_uppercase().chain(chars).collect()
                })
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    Some(Theme {
        name,
        background,
        foreground,
        muted,
        border,
        focus,
        urgent: None,
    })
}

impl Theme {
    /// The attention colour for theme `id`: the theme file's own `urgent`,
    /// then `[colors] urgent` or `warning` in appearance.toml (built-in
    /// themes only, like every other appearance colour), then the built-in
    /// value, then an amber derived from the background.
    pub fn urgent_pixel(&self, id: &str) -> u32 {
        if let Some(pixel) = self.urgent.as_deref().and_then(|c| Self::pixel(c).ok()) {
            return pixel;
        }
        let user_file = directory().join("themes").join(format!("{id}.toml"));
        if !user_file.exists() {
            if let Some(appearance) = appearance_value() {
                for key in ["urgent", "warning"] {
                    if let Some(pixel) =
                        appearance_colour(&appearance, key).and_then(|c| Self::pixel(&c).ok())
                    {
                        return pixel;
                    }
                }
            }
        }
        if let Some(pixel) = builtin_urgent(id).and_then(|c| Self::pixel(c).ok()) {
            return pixel;
        }
        derived_urgent(Self::pixel(&self.background).unwrap_or(0))
    }

    pub fn load(name: &str) -> Result<Self> {
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err("Invalid theme name".into());
        }
        // Built-in themes are NIRUKIT's palettes, the same as NIRUWM's; a
        // file of the same name in ~/.config/niruwm/themes takes precedence
        // so a user can tweak one.
        let user_file = directory().join("themes").join(format!("{name}.toml"));
        let mut theme: Self = match builtin(name) {
            Some(theme) if !user_file.exists() => theme,
            _ => toml::from_str(&fs::read_to_string(&user_file)?)?,
        };
        if !user_file.exists() {
            if let Some(appearance) = appearance_value() {
                for (field, key) in [
                    (&mut theme.background, "background"),
                    (&mut theme.foreground, "foreground"),
                    (&mut theme.muted, "muted"),
                    (&mut theme.border, "border"),
                    (&mut theme.focus, "focus"),
                ] {
                    if let Some(colour) = appearance_colour(&appearance, key) {
                        *field = colour;
                    }
                }
            }
        }
        for s in [
            &theme.background,
            &theme.foreground,
            &theme.muted,
            &theme.border,
            &theme.focus,
        ] {
            Self::pixel(s)?;
        }
        if let Some(urgent) = &theme.urgent {
            Self::pixel(urgent)?;
        }
        Ok(theme)
    }

    pub fn pixel(s: &str) -> Result<u32> {
        if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Theme colours must be six hex digits".into());
        }
        Ok(u32::from_str_radix(s, 16)?)
    }
}

/// The layout names NIRUWM accepts in `monitors.layouts`: exactly its
/// `VALID_LAYOUTS` (NIRU Settings' schema test compares the two lists).
pub const KNOWN_LAYOUTS: &[&str] = &[
    "tile",
    "left",
    "bstack",
    "bstack-horizontal",
    "monocle",
    "deck",
    "centered",
    "centeredfloat",
    "grid",
    "gaplessgrid",
    "floating",
    "fibonacci",
    "scroll",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_theme_has_an_attention_colour_that_differs_from_its_palette() {
        for id in [
            "niru-noir",
            "niru-nord",
            "niru-satie",
            "niru-carl-larsson",
            "niru-forest-vigil",
            "niru-blood-of-urdr",
            "niru-root-and-stone",
            "niru-blue-horizon",
            "niru-the-norns",
            "niru-winter-nights",
        ] {
            let urgent = builtin_urgent(id).unwrap_or_else(|| panic!("{id} has none"));
            let pixel = Theme::pixel(urgent).expect("six hex digits");
            let text = match id {
                "niru-noir" => include_str!("../themes/niru-noir.toml"),
                "niru-nord" => include_str!("../themes/niru-nord.toml"),
                "niru-satie" => include_str!("../themes/niru-satie.toml"),
                "niru-carl-larsson" => include_str!("../themes/niru-carl-larsson.toml"),
                "niru-forest-vigil" => include_str!("../themes/niru-forest-vigil.toml"),
                "niru-blood-of-urdr" => include_str!("../themes/niru-blood-of-urdr.toml"),
                "niru-root-and-stone" => include_str!("../themes/niru-root-and-stone.toml"),
                "niru-blue-horizon" => include_str!("../themes/niru-blue-horizon.toml"),
                "niru-the-norns" => include_str!("../themes/niru-the-norns.toml"),
                _ => include_str!("../themes/niru-winter-nights.toml"),
            };
            let theme: Theme = toml::from_str(text).expect("built-in theme parses");
            assert!(
                theme.urgent.is_none(),
                "{id}: the file keeps the shared schema"
            );
            for other in [&theme.background, &theme.focus, &theme.border] {
                assert_ne!(Theme::pixel(other).unwrap(), pixel, "{id}");
            }
        }
        assert_eq!(builtin_urgent("my-own"), None);
        // A user theme without one gets an amber that reads on its background.
        assert_eq!(derived_urgent(0x101010), 0xd7b36a);
        assert_eq!(derived_urgent(0xf0f0f0), 0xb7791f);
        // And a theme file may name its own.
        let own: Theme = toml::from_str(
            "name = \"x\"\nbackground = \"000000\"\nforeground = \"ffffff\"\nmuted = \"888888\"\nborder = \"222222\"\nfocus = \"444444\"\nurgent = \"ff8800\"\n",
        )
        .unwrap();
        assert_eq!(own.urgent_pixel("x-does-not-exist"), 0xff8800);
    }

    #[test]
    fn the_window_manager_studio_table_is_accepted() {
        let cfg: Config = toml::from_str(
            "[studio]\nidle = true\ndnd = false\ncompositor = true\npower_profile = \"keep\"\nauto_enable = true\ndaw_classes = [\"REAPER\"]\n",
        )
        .expect("[studio] belongs to NIRUWM and must not stop the bar");
        assert!(cfg.studio.get("auto_enable").is_some());
    }

    #[test]
    fn the_window_manager_pip_table_and_smart_gaps_are_accepted() {
        let cfg: Config = toml::from_str(
            "smart_gaps = false\n[pip]\nsize = 25\ncorner = \"bottom-right\"\nauto = true\n",
        )
        .expect("[pip] and smart_gaps belong to NIRUWM and must not stop the bar");
        assert!(!cfg.smart_gaps);
        assert_eq!(
            cfg.pip.get("corner").and_then(|v| v.as_str()),
            Some("bottom-right")
        );
        assert!(Config::default().smart_gaps);
    }

    #[test]
    fn the_window_manager_back_and_forth_is_accepted() {
        let cfg: Config = toml::from_str("[monitors]\nback_and_forth = true\n").unwrap();
        cfg.validate()
            .expect("[monitors] back_and_forth belongs to NIRUWM and must not stop the bar");
    }

    #[test]
    fn the_window_manager_scroll_table_is_accepted() {
        let cfg: Config = toml::from_str("[scroll]\nanimation_ms = 160\ncenter = \"always\"\n")
            .expect("[scroll] belongs to NIRUWM and must not stop the bar");
        cfg.validate()
            .expect("[scroll] belongs to NIRUWM and must not stop the bar");
    }

    #[test]
    fn the_window_manager_reopen_table_is_accepted() {
        let cfg: Config = toml::from_str("[reopen]\nenabled = false\n")
            .expect("[reopen] belongs to NIRUWM and must not stop the bar");
        cfg.validate()
            .expect("[reopen] belongs to NIRUWM and must not stop the bar");
    }

    #[test]
    fn the_window_manager_notices_table_is_accepted() {
        let cfg: Config = toml::from_str("[notices]\nauto_changes = false\n")
            .expect("[notices] belongs to NIRUWM and must not stop the bar");
        assert_eq!(
            cfg.notices.get("auto_changes").and_then(|v| v.as_bool()),
            Some(false)
        );
    }

    #[test]
    fn the_window_manager_swallow_table_is_accepted() {
        let cfg: Config = toml::from_str(
            "[swallow]\nenabled = false\nterminals = [\"kitty\"]\nexclude = [\"mpv\"]\n",
        )
        .expect("[swallow] belongs to NIRUWM and must not stop the bar");
        assert!(cfg.swallow.get("enabled").is_some());
    }

    #[test]
    fn ui_scale_prefers_the_explicit_value_and_clamps() {
        assert_eq!(scale_from(Some("2.0"), Some(192.0)), 2.0);
        assert_eq!(scale_from(None, Some(192.0)), 2.0);
        assert_eq!(scale_from(None, Some(96.0)), 1.0);
        assert_eq!(scale_from(Some("99"), None), 2.5);
        assert_eq!(scale_from(Some("0.1"), None), 0.75);
        assert_eq!(scale_from(Some("nonsense"), None), 1.0);
    }

    #[test]
    fn defaults_are_minimal() {
        let c = Config::default();
        assert!(c.bar.enabled);
        assert!(c.bar.show_title, "the bar shows the focused window title");
        assert_eq!(c.bar.cell_width, 30);
    }

    #[test]
    fn workspace_layout_selects_a_preset_and_falls_back_safely() {
        let mut bar = Bar::default();
        assert_eq!(bar.effective_tags()[0], "1", "default layout is numbers");

        bar.workspace_layout = Some(2);
        let icons = bar.effective_tags();
        assert_eq!(icons.len(), 10);
        assert_ne!(icons[0], "1", "layout 2 is not numeric");

        bar.workspace_layout = Some(3);
        assert_eq!(bar.effective_tags()[0], "web");
        assert_eq!(bar.effective_tags()[9], "term");

        // An unknown preset keeps the explicit tags rather than panicking.
        bar.workspace_layout = Some(99);
        assert_eq!(bar.effective_tags()[0], "1");
        bar.workspace_layout = None;
        assert_eq!(bar.effective_tags()[0], "1");
    }

    #[test]
    fn explicit_tags_still_win_when_no_layout_is_set() {
        let bar = Bar {
            tags: vec!["a".into(), "b".into()],
            workspace_layout: None,
            ..Default::default()
        };
        assert_eq!(bar.effective_tags(), vec!["a", "b"]);
    }

    #[test]
    fn bar_opacity_is_opt_in_and_clamped() {
        let mut bar = Bar::default();
        assert!(bar.transparent, "transparent appearance is the default");
        assert_eq!(
            bar.effective_opacity(),
            Some(u64::from(DEFAULT_BAR_OPACITY) * u64::from(u32::MAX) / 100).map(|v| v as u32)
        );

        bar.transparent = false;
        assert_eq!(bar.effective_opacity(), None, "opaque when disabled");

        // Out-of-range values fall back instead of making the bar invisible.
        bar.transparent = true;
        bar.opacity = 0;
        assert_eq!(
            bar.effective_opacity(),
            Some(u64::from(DEFAULT_BAR_OPACITY) * u64::from(u32::MAX) / 100).map(|v| v as u32)
        );
        bar.opacity = 250;
        assert_eq!(
            bar.effective_opacity(),
            Some(u64::from(DEFAULT_BAR_OPACITY) * u64::from(u32::MAX) / 100).map(|v| v as u32)
        );
        bar.opacity = 80;
        assert_eq!(
            bar.effective_opacity(),
            Some(u64::from(80u32) * u64::from(u32::MAX) / 100).map(|v| v as u32)
        );
    }

    #[test]
    fn new_bar_keys_parse_from_toml() {
        let c: Config =
            toml::from_str("[bar]\nworkspace_layout = 3\ntransparent = false\nopacity = 80\n")
                .expect("new keys must parse");
        assert_eq!(c.bar.workspace_layout, Some(3));
        assert!(!c.bar.transparent);
        assert_eq!(c.bar.opacity, 80);
    }

    #[test]
    fn an_absurd_opacity_parses_and_falls_back() {
        // A percentage larger than u8 used to fail the whole config and stop
        // the bar from starting. It must be rejected as a value, not as a file.
        let c: Config = toml::from_str("[bar]\nopacity = 500\n")
            .expect("an out-of-range opacity must not stop the bar");
        assert_eq!(
            c.bar.effective_opacity(),
            Some(u64::from(DEFAULT_BAR_OPACITY) * u64::from(u32::MAX) / 100).map(|v| v as u32)
        );
    }

    #[test]
    fn nirubar_accepts_sections_owned_by_other_programs() {
        // [idle] belongs to NIRUIDLE; refusing it would stop the bar from
        // starting on a config that NIRUWM accepts.
        let c: Config =
            toml::from_str("[idle]\nscreensaver_timeout = 5\nlock_after_screensaver = 2\n")
                .expect("the bar must accept the shared file");
        assert!(c.idle.is_table());
    }

    #[test]
    fn unknown_keys_are_rejected() {
        // deny_unknown_fields keeps a typo from silently doing nothing, but the
        // file is shared, so both programs must describe every key they use.
        let err = toml::from_str::<Config>("gap = 8\nbogus = 1");
        assert!(err.is_err());
    }

    #[test]
    fn accepts_the_signature_wallpaper_style() {
        // `nirux wallpapers style signature` and the theme selector write
        // this key. 0.23.0 rejected it, so a bar started after switching
        // style fell back to the defaults.
        for style in ["art", "signature"] {
            let text = format!("[wallpaper]\nenabled = true\ntheme_style = \"{style}\"\n");
            Config::from_text(&text).unwrap_or_else(|e| panic!("{style}: {e}"));
        }
        assert!(Config::from_text("[wallpaper]\ntheme_style = \"photo\"\n").is_err());
    }

    #[test]
    fn accepts_a_wallpaper_entry_for_one_screen() {
        // NIRUWM writes this section for a per-screen picture. A bar that
        // rejected it would not start at the next login.
        let shared = r#"
[wallpaper]
enabled = true
follow_theme = true

[[wallpaper.outputs]]
output = "DP-1"
mode = "single"
file = "~/Pictures/Wallpapers/mine/tower.png"
scale = "fit"
"#;
        let c: Config = toml::from_str(shared).expect("the bar must accept a per-screen entry");
        c.validate().expect("valid settings");
    }

    #[test]
    fn accepts_the_wm_config_unchanged() {
        // The two programs share one file. If the bar rejects a key the WM
        // writes, the bar dies at login — so every WM key must parse here.
        let shared = r#"
theme = "niru-noir"
terminal = ["kitty"]
terminal_alt = ["alacritty"]
browser = ["brave"]

[bar]
title = true

[[keys]]
keys = "super+Return"
action = "terminal"
"#;
        let c: Config = toml::from_str(shared).expect("shared config must parse");
        assert!(c.bar.show_title);
        assert_eq!(c.terminal_alt, vec!["alacritty"]);
        assert_eq!(c.keys.len(), 1);
    }

    #[test]
    fn tray_is_on_by_default() {
        let c = Config::default();
        assert!(c.bar.tray, "a tray nobody has to enable is the useful one");
    }

    #[test]
    fn accepts_the_shipped_example_file() {
        // The strongest guard against the two programs drifting apart: parse
        // the file NIRUWM ships. This broke three times before the test existed.
        let example = include_str!("../config.example.toml");
        toml::from_str::<Config>(example).expect("config.example.toml must parse in NIRUBAR");
    }

    #[test]
    fn accepts_every_wm_key() {
        // NIRUWM writes this file. If the bar rejects one of its keys the bar
        // dies at login, which happened when the WM gained new settings.
        let shared = r#"
theme = "niru-noir"
gap = 8
border_width = 2
bar_height = 28
master_ratio = 0.55
terminal = ["kitty"]
terminal_alt = []
browser = ["brave"]
launcher = ["nirulauncher", "--apps"]
font_size = 15.0

[wallpaper]
enabled = true
dir = "~/Pictures/Wallpapers"
mode = "random"
file = ""
rotation_minutes = 10

[bar]
title = true

[[keys]]
keys = "super+Return"
action = "terminal"
"#;
        let c: Config = toml::from_str(shared).expect("every WM key must parse");
        assert!(c.bar.show_title);
    }

    #[test]
    fn partial_config_falls_back_to_defaults() {
        let c: Config = toml::from_str("[bar]\ntitle = true\n").unwrap();
        assert!(c.bar.show_title);
        assert_eq!(c.bar.cell_width, 30);
        assert_eq!(c.gap, 8);
    }

    #[test]
    fn all_builtin_themes_load() {
        for name in [
            "niru-noir",
            "niru-nord",
            "niru-satie",
            "niru-carl-larsson",
            "niru-forest-vigil",
            "niru-blood-of-urdr",
            "niru-root-and-stone",
            "niru-blue-horizon",
            "niru-the-norns",
            "niru-winter-nights",
        ] {
            Theme::load(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    #[test]
    fn built_in_themes_are_the_theme_files() {
        // The files are installed for the user to copy and tweak; the bar
        // takes the same palettes from NIRUKIT.
        for (id, file) in [
            ("niru-noir", include_str!("../themes/niru-noir.toml")),
            ("niru-nord", include_str!("../themes/niru-nord.toml")),
            ("niru-satie", include_str!("../themes/niru-satie.toml")),
            (
                "niru-carl-larsson",
                include_str!("../themes/niru-carl-larsson.toml"),
            ),
            (
                "niru-forest-vigil",
                include_str!("../themes/niru-forest-vigil.toml"),
            ),
            (
                "niru-blood-of-urdr",
                include_str!("../themes/niru-blood-of-urdr.toml"),
            ),
            (
                "niru-root-and-stone",
                include_str!("../themes/niru-root-and-stone.toml"),
            ),
            (
                "niru-blue-horizon",
                include_str!("../themes/niru-blue-horizon.toml"),
            ),
            (
                "niru-the-norns",
                include_str!("../themes/niru-the-norns.toml"),
            ),
            (
                "niru-winter-nights",
                include_str!("../themes/niru-winter-nights.toml"),
            ),
        ] {
            let want: Theme = toml::from_str(file).unwrap();
            let got = builtin(id).unwrap_or_else(|| panic!("{id} is not built in"));
            assert_eq!(
                (
                    &got.name,
                    &got.background,
                    &got.foreground,
                    &got.muted,
                    &got.border,
                    &got.focus
                ),
                (
                    &want.name,
                    &want.background,
                    &want.foreground,
                    &want.muted,
                    &want.border,
                    &want.focus
                ),
                "{id}"
            );
        }
        assert!(builtin("my-own").is_none());
    }

    #[test]
    fn reject_bad_theme_name() {
        assert!(Theme::load("../bad").is_err());
    }

    #[test]
    fn accepts_niruwm_gradual_nightlight() {
        // NIRUWM 0.30 writes these keys; the shared file must stay valid here.
        let c: Config = toml::from_str(
            "[scratchpad]\ncommand = [\"kitty\", \"--class\", \"scratchpad\"]\n[nightlight]\nmode = \"gradual\"\nstart_temperature = 4500\nnot_before = \"19:00\"\ndeepest_at = \"22:00\"\n",
        )
        .unwrap();
        c.validate().unwrap_or_else(|e| panic!("{e}"));
    }

    #[test]
    fn accepts_niruwm_workspace_state_arrays() {
        let c: Config = toml::from_str(
            "[scratchpad]\ncommand = [\"kitty\", \"--class\", \"scratchpad\"]\n[monitors]\nmaster_ratios = [0.55, 0.7]\nnmasters = [1, 2]\n",
        )
        .unwrap();
        c.validate().unwrap_or_else(|e| panic!("{e}"));
        let c: Config = toml::from_str(
            "[scratchpad]\ncommand = [\"kitty\", \"--class\", \"scratchpad\"]\n[monitors]\nmaster_ratios = [0.95]\n",
        )
        .unwrap();
        // The bar only has to accept the schema; NIRUWM validates live values.
        assert!(c.validate().is_ok());
    }

    #[test]
    fn reject_bad_cell_width() {
        let mut c = Config::default();
        c.bar.cell_width = 4;
        assert!(c.validate().is_err());
    }

    #[test]
    fn shared_invalid_fixtures_are_rejected_like_niruwm() {
        for (name, text) in [
            ("wallpaper mode", "[wallpaper]\nmode = \"bogus\"\n"),
            ("wallpaper scale", "[wallpaper]\nscale = \"bogus\"\n"),
            (
                "wallpaper rotation",
                "[wallpaper]\nrotation_minutes = 100001\n",
            ),
            ("monitor workspaces", "[monitors]\nworkspaces = 0\n"),
            (
                "monitor profile",
                "[[monitors.profiles]]\nname = \"eDP-1\"\nworkspaces = []\nprimary = true\n",
            ),
            ("nightlight latitude", "[nightlight]\nlatitude = 91.0\n"),
            (
                "nightlight start temperature",
                "[nightlight]\nstart_temperature = 12000\n",
            ),
            ("nightlight not_before", "[nightlight]\nnot_before = \"7pm\"\n"),
            ("nightlight deepest_at", "[nightlight]\ndeepest_at = \"24:00\"\n"),
            ("nightlight mode", "[nightlight]\nmode = \"sometimes\"\n"),
            (
                "nightlight temperature",
                "[nightlight]\ntemperature = 999\n",
            ),
            ("scratchpad width", "[scratchpad]\nwidth = 0.0\n"),
            (
                "scratchpad class",
                "[scratchpad]\ncommand = [\"kitty\"]\n",
            ),
            ("scratchpad slot 0", "[[scratchpad.slot]]\nnumber = 0\n"),
            (
                "scratchpad slot twice",
                "[[scratchpad.slot]]\nnumber = 2\n[[scratchpad.slot]]\nnumber = 2\n",
            ),
            (
                "scratchpad slot class",
                "[[scratchpad.slot]]\nnumber = 1\ncommand = [\"btop\"]\n",
            ),
            (
                "scratchpad slot shared class",
                "[[scratchpad.slot]]\nnumber = 1\ncommand = [\"kitty\", \"--class\", \"scratchpad\"]\n",
            ),
            ("scratchpad slot size", "[[scratchpad.slot]]\nnumber = 1\nwidth = 1.5\n"),
            ("scratchpad slot key", "[[scratchpad.slot]]\nnumber = 1\nicon = \"x\"\n"),
            ("rule class", "[[rules]]\nworkspace = 1\n"),
            (
                "bar tags",
                "[bar]\ntags = [\"1\", \"2\", \"3\", \"4\", \"5\", \"6\", \"7\", \"8\", \"9\", \"10\", \"11\"]\n",
            ),
            ("empty module", "[bar]\nmodules = [\"\"]\n"),
            ("module shape", "[bar]\nmodules = [\"UP\"]\n"),
            ("clock format", "[bar]\ndate_format = \"%Q\"\n"),
        ] {
            let rejected = match toml::from_str::<Config>(text) {
                Ok(c) => c.validate().is_err(),
                Err(_) => true,
            };
            assert!(rejected, "accepted invalid shared fixture: {name}");
        }
    }

    #[test]
    fn numbered_scratchpads_from_niruwm_are_accepted() {
        let c: Config = toml::from_str(
            "[scratchpad]\ncommand = [\"kitty\", \"--class\", \"scratchpad\"]\nhide_on_focus_loss = true\n\n\
             [[scratchpad.slot]]\nnumber = 1\ncommand = [\"kitty\", \"--class\", \"scratch-btop\", \"-e\", \"btop\"]\nwidth = 0.8\nheight = 0.8\n\n\
             [[scratchpad.slot]]\nnumber = 4\n",
        )
        .unwrap();
        c.validate().unwrap();
    }

    #[test]
    fn package_updates_are_in_the_default_bar_and_nirux_keeps_it() {
        let c = Config::default();
        let m = &c.bar.modules;
        let at = |n: &str| m.iter().position(|x| x == n);
        assert!(at("updates").unwrap() + 1 == at("niruxupdate").unwrap());
        assert!(at("disk").unwrap() + 1 == at("share").unwrap());
        assert_eq!(c.bar.disk_warn, 90);
        assert!(c.bar.follow_default_modules);
        let off: Config = toml::from_str("[bar]\nfollow_default_modules = false\n").unwrap();
        assert!(!off.bar.follow_default_modules);
    }

    #[test]
    fn niruwm_modes_are_accepted() {
        let c = Config::from_text(
            "[modes.focus]\nbar = \"quiet\"\nminutes = 25\n\n[[modes.custom]]\nname = \"deep\"\nlabel = \"Deep work\"\nicon = \"eye-off\"\nbar = \"strict\"\ndnd = \"hold\"\n",
        )
        .expect("modes parse");
        assert!(c.modes.get("focus").is_some());
        assert_eq!(c.modes["custom"].as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn quiet_contextual_and_history_keys() {
        let d = Config::default();
        assert_eq!(d.bar.quiet_hide, default_quiet_hide());
        assert!(d.bar.contextual.on("media") && !d.bar.contextual.on("clock"));
        assert!(d.bar.history.enabled);
        assert_eq!(d.bar.history.keep_hours, 24);
        let c = Config::from_text(
            "[bar]\nquiet_hide = [\"weather\"]\n\n[bar.contextual]\nheadset = false\n\n[bar.history]\nenabled = false\nkeep_hours = 6\n",
        )
        .expect("bar keys parse");
        assert_eq!(c.bar.quiet_hide, ["weather"]);
        assert!(!c.bar.contextual.headset && c.bar.contextual.drives);
        assert!(!c.bar.history.enabled);
        assert_eq!(c.bar.history.keep_hours, 6);
        assert!(Config::from_text("[bar.contextual]\nheadsets = true\n").is_err());
        // The example documents the defaults, commented out (an older
        // NIRUWM refuses these keys in the shared file).
        let text = include_str!("../config.example.toml");
        let mut lines = text.lines();
        let quiet = lines
            .find(|l| l.starts_with("# quiet_hide = ["))
            .expect("quiet_hide in the example");
        let mut snippet = format!("[bar]\n{}\n", &quiet[2..]);
        let mut lines = text.lines().skip_while(|l| *l != "# [bar.contextual]");
        for l in lines.by_ref().take_while(|l| !l.is_empty()) {
            snippet.push_str(&l[2..]);
            snippet.push('\n');
        }
        let example = Config::from_text(&snippet).unwrap();
        assert_eq!(example.bar.quiet_hide, default_quiet_hide());
        assert_eq!(example.bar.contextual, Contextual::default());
        assert!(text.contains("# [bar.history]\n# enabled = true\n# keep_hours = 24\n"));
    }

    #[test]
    fn default_modules_are_the_nirux_list() {
        let want = [
            "workspaces",
            "tabs",
            "dictation",
            "privacy",
            "recording",
            "scratchpad",
            "layout",
            "media",
            "volume",
            "microphone",
            "brightness",
            "display",
            "remote",
            "tailscale",
            "network",
            "wifi",
            "bluetooth",
            "mode",
            "dnd",
            "awake",
            "xruns",
            "buffer",
            "powerhog",
            "battery",
            "updates",
            "niruxupdate",
            "restart",
            "nirusec",
            "vault",
            "disk",
            "share",
            "weather",
            "clock",
        ];
        assert_eq!(Config::default().bar.modules, want);
        // The shipped example carries the same list.
        let example = Config::from_text(include_str!("../config.example.toml")).unwrap();
        assert_eq!(example.bar.modules, want);
        assert_eq!(example.bar.disk_warn, 90);
    }

    #[test]
    fn presenting_hides_the_private_modules_only_while_presenting() {
        let bar = Config::default().bar;
        for name in [
            "media",
            "notifications",
            "agent",
            "share",
            "tailscale",
            "updates",
        ] {
            assert!(bar.hidden_while_presenting(name, true), "{name}");
            assert!(!bar.hidden_while_presenting(name, false), "{name}");
        }
        for name in ["workspaces", "clock", "volume", "battery", "privacy", "dnd"] {
            assert!(!bar.hidden_while_presenting(name, true), "{name}");
        }
        // The example ships the default list; an own list replaces it and an
        // empty list keeps everything.
        let example = Config::from_text(include_str!("../config.example.toml")).unwrap();
        assert_eq!(example.bar.presenting_hide, default_presenting_hide());
        let own = Config::from_text("[bar]\npresenting_hide = [\"clock\"]\n").unwrap();
        assert!(own.bar.hidden_while_presenting("clock", true));
        assert!(!own.bar.hidden_while_presenting("media", true));
        let none = Config::from_text("[bar]\npresenting_hide = []\n").unwrap();
        assert!(!none.bar.hidden_while_presenting("media", true));
    }

    #[test]
    fn every_niruwm_layout_is_accepted_in_monitors_layouts() {
        let text = "[monitors]\nlayouts = [\"bstack\", \"bstack-horizontal\", \"deck\", \"grid\", \"gaplessgrid\", \"tile\"]\n";
        assert!(Config::from_text(text).is_ok());
        let bad = "[monitors]\nlayouts = [\"spiral\"]\n";
        assert!(Config::from_text(bad).is_err());
    }

    #[test]
    fn layout_icon_defaults_to_classic_and_never_refuses() {
        assert_eq!(Config::default().bar.layout_icon, "classic");
        let per = Config::from_text("[bar]\nlayout_icon = \"per-layout\"\n").unwrap();
        assert_eq!(per.bar.layout_icon, "per-layout");
        assert!(Config::from_text("[bar]\nlayout_icon = \"fancy\"\n").is_ok());
    }

    #[test]
    fn mode_visibility_defaults_to_always_and_never_refuses() {
        assert_eq!(Config::default().bar.mode_visibility, "always");
        let active = Config::from_text("[bar]\nmode_visibility = \"active\"\n").unwrap();
        assert_eq!(active.bar.mode_visibility, "active");
        // An unknown value warns and behaves as always: never a refused file.
        assert!(Config::from_text("[bar]\nmode_visibility = \"sometimes\"\n").is_ok());
    }

    #[test]
    fn disk_warn_must_be_a_percentage_below_full() {
        for bad in ["0", "100", "250"] {
            let text = format!("[bar]\ndisk_warn = {bad}\n");
            assert!(Config::from_text(&text).is_err(), "{bad} accepted");
        }
        for good in ["1", "75", "99"] {
            let text = format!("[bar]\ndisk_warn = {good}\n");
            assert!(Config::from_text(&text).is_ok(), "{good} rejected");
        }
    }

    #[test]
    fn future_module_names_are_accepted() {
        let c: Config = toml::from_str("[bar]\nmodules = [\"future_module\"]\n").unwrap();
        assert!(c.validate().is_ok());
    }

    #[test]
    fn reset_replaces_only_the_bar_table() {
        let base = std::env::temp_dir().join(format!("nirubar-reset-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let path = base.join("config.toml");
        fs::write(&path, "theme = \"niru-nord\"\n[bar]\ntags = [\"old\"]\n").unwrap();
        let history = base.join("history");
        let (written, backup) = reset_bar_at(&path, &history).unwrap();
        assert_eq!(written, path);
        let first = backup.unwrap();
        assert!(first.exists());
        let (_, second) = reset_bar_at(&path, &history).unwrap();
        let second = second.unwrap();
        assert_ne!(first, second, "a second reset keeps the first backup");
        assert!(fs::read_to_string(&first).unwrap().contains("old"));
        let value: toml::Value = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(value["theme"].as_str(), Some("niru-nord"));
        assert_eq!(value["bar"]["tags"].as_array().unwrap().len(), 10);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn invalid_clock_formats_are_rejected_before_rendering() {
        for bad in ["%", "%Q", "%#", "%#z", ""] {
            let mut c = Config::default();
            c.bar.time_format = bad.into();
            assert!(c.validate().is_err(), "accepted time format {bad:?}");
            c.bar.time_format = "%H:%M".into();
            c.bar.date_format = bad.into();
            assert!(c.validate().is_err(), "accepted date format {bad:?}");
        }
        let mut c = Config::default();
        c.bar.time_format = "%H:%M %% %:z".into();
        assert!(c.validate().is_ok());
    }
}
