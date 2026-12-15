//! The workspaces module's view: which workspaces it shows (`show`) and how
//! their labels look (`style`), from `[bar.workspaces]` and the session
//! choice Super+Alt+W and Super+Alt+Shift+W make.
//!
//! The choice lives in `~/.local/state/nirubar/workspaces.toml`, which every
//! bar watches, so one change reaches every monitor at once and survives a
//! restart. It remembers the configured value it was made over: once the
//! configuration says something else (NIRUSETTINGS, an edit), the
//! configuration wins again.
use crate::config::WorkspacesView;
use std::path::PathBuf;

/// `[bar.workspaces] icons` when the file has none, workspace 1 to 10.
pub const DEFAULT_ICONS: [&str; 10] = [
    "web",
    "ai",
    "ai",
    "ai",
    "terminal",
    "teams",
    "outlook",
    "mail",
    "chat",
    "filemanager",
];

/// `[bar.workspaces] words` when the file has none.
pub const DEFAULT_WORDS: [&str; 10] = [
    "w", "ai1", "ai2", "ai3", "term", "twrk", "mwrk", "mail", "chat", "fm",
];

/// Which workspaces the module shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Show {
    #[default]
    All,
    Occupied,
    Active,
    None,
}

/// How a workspace label looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Style {
    #[default]
    Numbers,
    Retro,
    Icons,
    Words,
    Roman,
}

impl Show {
    pub const ALL: [Show; 4] = [Show::All, Show::Occupied, Show::Active, Show::None];

    pub fn name(self) -> &'static str {
        match self {
            Show::All => "all",
            Show::Occupied => "occupied",
            Show::Active => "active",
            Show::None => "none",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == text.trim())
    }

    /// The menu row.
    pub fn label(self) -> &'static str {
        match self {
            Show::All => "All workspaces",
            Show::Occupied => "With windows (and the active one)",
            Show::Active => "Only the active one",
            Show::None => "None (hide the workspaces)",
        }
    }
}

impl Style {
    pub const ALL: [Style; 5] = [
        Style::Numbers,
        Style::Retro,
        Style::Icons,
        Style::Words,
        Style::Roman,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Style::Numbers => "numbers",
            Style::Retro => "retro",
            Style::Icons => "icons",
            Style::Words => "words",
            Style::Roman => "roman",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == text.trim())
    }

    /// The menu row.
    pub fn label(self) -> &'static str {
        match self {
            Style::Numbers => "Numbers",
            Style::Retro => "Retro (chrome digits)",
            Style::Icons => "Icons",
            Style::Words => "Words",
            Style::Roman => "Roman (I to X)",
        }
    }
}

/// The next (`step` 1) or previous (-1) entry of `all` after `current`.
fn cycle<T: Copy + PartialEq>(all: &[T], current: T, step: i32) -> T {
    let n = all.len() as i32;
    let at = all.iter().position(|v| *v == current).unwrap_or(0) as i32;
    all[(at + step).rem_euclid(n) as usize]
}

/// What the configuration says, an unknown value read as the default.
pub fn configured(cfg: &WorkspacesView) -> (Show, Style) {
    (
        Show::parse(&cfg.show).unwrap_or_default(),
        Style::parse(&cfg.style).unwrap_or_default(),
    )
}

/// Warnings for `--check-config` and the bar's log.
pub fn check(cfg: &WorkspacesView) -> Vec<String> {
    let mut out = Vec::new();
    if Show::parse(&cfg.show).is_none() {
        out.push(format!(
            "bar.workspaces.show {:?} is not all, occupied, active or none; using all",
            cfg.show
        ));
    }
    if Style::parse(&cfg.style).is_none() {
        out.push(format!(
            "bar.workspaces.style {:?} is not numbers, retro, icons, words or roman; using numbers",
            cfg.style
        ));
    }
    out
}

/// The session choice, as kept in the state file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub show: Option<String>,
    pub style: Option<String>,
    /// The configured value each choice was made over.
    pub base_show: Option<String>,
    pub base_style: Option<String>,
}

pub fn state_path() -> PathBuf {
    crate::module::state_dir("nirubar/workspaces.toml")
}

/// The folder the bar watches for the state file.
pub fn state_folder() -> PathBuf {
    crate::module::state_dir("nirubar")
}

impl State {
    pub fn parse(text: &str) -> Self {
        let table: toml::Table = text.parse().unwrap_or_default();
        let get = |k: &str| table.get(k).and_then(|v| v.as_str()).map(str::to_string);
        Self {
            show: get("show"),
            style: get("style"),
            base_show: get("base_show"),
            base_style: get("base_style"),
        }
    }

    pub fn load() -> Self {
        std::fs::read_to_string(state_path())
            .map(|t| Self::parse(&t))
            .unwrap_or_default()
    }

    pub fn text(&self) -> String {
        let mut out = String::from(
            "# The workspace view chosen with Super+Alt+W, Super+Alt+Shift+W or\n# `niructl bar workspaces`. Written by NIRUBAR; [bar.workspaces] in\n# ~/.config/niruwm/config.toml sets the default.\n",
        );
        for (k, v) in [
            ("show", &self.show),
            ("style", &self.style),
            ("base_show", &self.base_show),
            ("base_style", &self.base_style),
        ] {
            if let Some(v) = v {
                out.push_str(&format!("{k} = {}\n", toml::Value::String(v.clone())));
            }
        }
        out
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = state_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, self.text())?;
        std::fs::rename(tmp, path)
    }
}

/// What the module shows now: the session choice while the configuration
/// still says what it said when the choice was made, else the configuration.
pub fn effective(cfg: &WorkspacesView, state: &State) -> (Show, Style) {
    let (mut show, mut style) = configured(cfg);
    if state.base_show.as_deref() == Some(cfg.show.as_str()) {
        if let Some(s) = state.show.as_deref().and_then(Show::parse) {
            show = s;
        }
    }
    if state.base_style.as_deref() == Some(cfg.style.as_str()) {
        if let Some(s) = state.style.as_deref().and_then(Style::parse) {
            style = s;
        }
    }
    (show, style)
}

/// The workspaces (indexes) the module shows: `show` decides, and a
/// workspace asking for attention is always one of them. `None` shows only
/// those, which the bar draws as a small marker.
pub fn visible(
    show: Show,
    count: usize,
    active: usize,
    occupied: &[bool],
    urgent: &[bool],
) -> Vec<usize> {
    let at = |v: &[bool], i: usize| v.get(i).copied().unwrap_or(false);
    (0..count)
        .filter(|&i| match show {
            Show::All => true,
            Show::Occupied => i == active || at(occupied, i) || at(urgent, i),
            Show::Active => i == active || at(urgent, i),
            Show::None => at(urgent, i),
        })
        .collect()
}

/// `n` in Roman numerals (1 = I, 10 = X, 14 = XIV); 0 and below are "0".
pub fn roman(n: usize) -> String {
    if n == 0 {
        return "0".into();
    }
    const TABLE: [(usize, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut n = n.min(3999);
    let mut out = String::new();
    for (value, text) in TABLE {
        while n >= value {
            out.push_str(text);
            n -= value;
        }
    }
    out
}

/// The Nirufont icon name for an `icons` entry: the role names of the
/// default list, else the entry itself (any Nirufont icon name). No brand
/// logos: Teams is a video call, Outlook the calendar.
pub fn icon_name(entry: &str) -> &str {
    match entry.trim() {
        "web" | "browser" => "ws-web",
        "ai" | "agent" | "robot" => "agent",
        "terminal" | "term" | "shell" => "ws-terminal",
        "teams" | "meeting" | "video" => "video-call",
        "outlook" | "calendar" => "calendar",
        "mail" | "email" => "ws-mail",
        "chat" => "ws-chat",
        "filemanager" | "files" | "fm" | "folder" => "ws-folder",
        "code" | "editor" => "ws-code",
        "music" => "music-notes",
        other => other,
    }
}

/// The glyph of an `icons` entry: one non-ASCII character as it is, else a
/// Nirufont icon by (role) name.
pub fn icon_char(entry: &str) -> Option<char> {
    let entry = entry.trim();
    let mut chars = entry.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if !c.is_ascii() {
            return Some(c);
        }
    }
    crate::nf::by_name(icon_name(entry))
}

/// How one workspace cell is labelled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Label {
    /// Text drawn with the bar font.
    Text(String),
    /// Chrome block digits.
    Retro(String),
}

/// The label of workspace `index` (0-based). `name` is its name from the
/// window manager (the `numbers` label, as before); `drawable` says whether
/// the bar can draw an icon glyph (it picks the old glyph otherwise).
pub fn label(
    style: Style,
    index: usize,
    name: &str,
    cfg: &WorkspacesView,
    drawable: impl Fn(char) -> Option<char>,
) -> Label {
    let number = (index + 1).to_string();
    match style {
        Style::Numbers => Label::Text(if name.is_empty() {
            number
        } else {
            name.to_string()
        }),
        Style::Retro => Label::Retro(number),
        Style::Roman => Label::Text(roman(index + 1)),
        Style::Words => Label::Text(
            cfg.words
                .get(index)
                .map(|w| w.trim())
                .filter(|w| !w.is_empty())
                .map(str::to_string)
                .unwrap_or(number),
        ),
        Style::Icons => Label::Text(
            cfg.icons
                .get(index)
                .and_then(|e| icon_char(e))
                .and_then(drawable)
                .map(|c| c.to_string())
                .unwrap_or(number),
        ),
    }
}

/// `nirubar --workspaces …`: show or change the view. Returns the exit code.
pub fn cli(args: &[String]) -> i32 {
    match run_cli(args) {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(e) => {
            eprintln!("nirubar: {e}");
            2
        }
    }
}

pub const USAGE: &str = "usage: nirubar --workspaces [status | show [all|occupied|active|none|next|prev] | style [numbers|retro|icons|words|roman|next|prev]]";

fn run_cli(args: &[String]) -> Result<String, String> {
    let cfg = crate::config::Config::load()
        .map(|c| c.bar.workspaces)
        .unwrap_or_default();
    let mut state = State::load();
    let (show, style) = effective(&cfg, &state);
    let word = args.first().map(|s| s.as_str()).unwrap_or("status");
    let value = args.get(1).map(|s| s.as_str());
    if args.len() > 2 {
        return Err(USAGE.into());
    }
    match (word, value) {
        ("status", None) => Ok(format!("show {}\nstyle {}", show.name(), style.name())),
        ("show", None) => Ok(show.name().into()),
        ("style", None) => Ok(style.name().into()),
        ("show", Some(v)) => {
            let next = match v {
                "next" => cycle(&Show::ALL, show, 1),
                "prev" => cycle(&Show::ALL, show, -1),
                v => Show::parse(v).ok_or_else(|| {
                    format!("show needs all, occupied, active, none, next or prev, not {v:?}")
                })?,
            };
            state.show = Some(next.name().into());
            state.base_show = Some(cfg.show.clone());
            state
                .save()
                .map_err(|e| format!("cannot write {}: {e}", state_path().display()))?;
            osd(&format!("Workspaces: {}", next.name()));
            Ok(next.name().into())
        }
        ("style", Some(v)) => {
            let next = match v {
                "next" => cycle(&Style::ALL, style, 1),
                "prev" => cycle(&Style::ALL, style, -1),
                v => Style::parse(v).ok_or_else(|| {
                    format!(
                        "style needs numbers, retro, icons, words, roman, next or prev, not {v:?}"
                    )
                })?,
            };
            state.style = Some(next.name().into());
            state.base_style = Some(cfg.style.clone());
            state
                .save()
                .map_err(|e| format!("cannot write {}: {e}", state_path().display()))?;
            osd(&format!("Workspace style: {}", next.name()));
            Ok(next.name().into())
        }
        _ => Err(USAGE.into()),
    }
}

/// A short OSD through NIRUNOTIFY, else an ordinary notification. Tests set
/// NIRUBAR_NO_NOTICES (or NIRUCTL_NO_NOTICES) so nothing reaches a desktop.
fn osd(text: &str) {
    if std::env::var_os("NIRUBAR_NO_NOTICES").is_some()
        || std::env::var_os("NIRUCTL_NO_NOTICES").is_some()
    {
        return;
    }
    let quiet = |program: &str, args: &[&str]| {
        std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    if quiet("nirunotify", &["--osd", "workspaces", text]) {
        return;
    }
    let _ = std::process::Command::new("notify-send")
        .args(["-a", "NIRUBAR", "-r", "9207", "-t", "1200", text])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> WorkspacesView {
        WorkspacesView::default()
    }

    #[test]
    fn show_and_style_names_round_trip_and_cycle() {
        for s in Show::ALL {
            assert_eq!(Show::parse(s.name()), Some(s));
        }
        for s in Style::ALL {
            assert_eq!(Style::parse(s.name()), Some(s));
        }
        assert_eq!(cycle(&Show::ALL, Show::None, 1), Show::All);
        assert_eq!(cycle(&Show::ALL, Show::All, -1), Show::None);
        assert_eq!(cycle(&Style::ALL, Style::Roman, 1), Style::Numbers);
        assert_eq!(cycle(&Style::ALL, Style::Numbers, 1), Style::Retro);
    }

    #[test]
    fn visible_follows_show_and_always_keeps_urgent() {
        let occ = [true, false, true, false, false];
        let urg = [false, false, false, false, true];
        assert_eq!(visible(Show::All, 5, 1, &occ, &urg), vec![0, 1, 2, 3, 4]);
        assert_eq!(visible(Show::Occupied, 5, 1, &occ, &urg), vec![0, 1, 2, 4]);
        assert_eq!(visible(Show::Active, 5, 1, &occ, &urg), vec![1, 4]);
        assert_eq!(visible(Show::None, 5, 1, &occ, &urg), vec![4]);
        assert!(visible(Show::None, 5, 1, &occ, &[false; 5]).is_empty());
        // The active one empty: still shown in occupied.
        assert_eq!(
            visible(Show::Occupied, 5, 3, &occ, &[false; 5]),
            vec![0, 2, 3]
        );
        // Short vectors are read as false.
        assert_eq!(visible(Show::Occupied, 3, 0, &[], &[]), vec![0]);
    }

    #[test]
    fn roman_numerals() {
        let ten: Vec<String> = (1..=10).map(roman).collect();
        assert_eq!(
            ten,
            ["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X"]
        );
        assert_eq!(roman(14), "XIV");
        assert_eq!(roman(0), "0");
    }

    #[test]
    fn labels_per_style_fall_back_to_the_number() {
        let c = cfg();
        let any = |ch: char| Some(ch);
        assert_eq!(
            label(Style::Numbers, 9, "10", &c, any),
            Label::Text("10".into())
        );
        assert_eq!(
            label(Style::Numbers, 2, "", &c, any),
            Label::Text("3".into())
        );
        assert_eq!(
            label(Style::Retro, 9, "x", &c, any),
            Label::Retro("10".into())
        );
        assert_eq!(
            label(Style::Roman, 9, "10", &c, any),
            Label::Text("X".into())
        );
        assert_eq!(
            label(Style::Words, 4, "5", &c, any),
            Label::Text("term".into())
        );
        assert_eq!(
            label(Style::Words, 11, "12", &c, any),
            Label::Text("12".into())
        );
        let mut short = cfg();
        short.words = vec!["a".into(), " ".into()];
        assert_eq!(
            label(Style::Words, 1, "2", &short, any),
            Label::Text("2".into())
        );
        assert_eq!(
            label(Style::Words, 2, "3", &short, any),
            Label::Text("3".into())
        );
        // Icons: a glyph when it can be drawn, the number otherwise.
        let Label::Text(web) = label(Style::Icons, 0, "1", &c, any) else {
            panic!("text")
        };
        assert_eq!(web.chars().count(), 1);
        assert_ne!(web, "1");
        assert_eq!(
            label(Style::Icons, 0, "1", &c, |_| None),
            Label::Text("1".into())
        );
        assert_eq!(
            label(Style::Icons, 10, "11", &c, any),
            Label::Text("11".into())
        );
        let mut odd = cfg();
        odd.icons = vec!["no-such-icon".into(), "\u{f0ac}".into()];
        assert_eq!(
            label(Style::Icons, 0, "1", &odd, any),
            Label::Text("1".into())
        );
        assert_eq!(
            label(Style::Icons, 1, "2", &odd, any),
            Label::Text("\u{f0ac}".into())
        );
    }

    #[test]
    fn every_default_icon_is_a_nirufont_icon() {
        for entry in DEFAULT_ICONS {
            assert!(icon_char(entry).is_some(), "{entry}");
        }
        // No brand: Teams is a video call, Outlook the calendar.
        assert_eq!(icon_name("teams"), "video-call");
        assert_eq!(icon_name("outlook"), "calendar");
    }

    #[test]
    fn the_session_choice_holds_until_the_configuration_changes() {
        let mut c = cfg();
        let mut st = State::default();
        assert_eq!(effective(&c, &st), (Show::All, Style::Numbers));
        st.show = Some("occupied".into());
        st.base_show = Some("all".into());
        st.style = Some("retro".into());
        st.base_style = Some("numbers".into());
        assert_eq!(effective(&c, &st), (Show::Occupied, Style::Retro));
        // NIRUSETTINGS set another default: it wins.
        c.style = "roman".into();
        assert_eq!(effective(&c, &st), (Show::Occupied, Style::Roman));
        // An unknown configured value is the default; an unknown state is ignored.
        c.show = "sometimes".into();
        assert_eq!(effective(&c, &st).0, Show::All);
        st.base_show = Some("sometimes".into());
        st.show = Some("bogus".into());
        assert_eq!(effective(&c, &st).0, Show::All);
    }

    #[test]
    fn the_state_file_round_trips_and_tolerates_junk() {
        let st = State {
            show: Some("active".into()),
            style: Some("words".into()),
            base_show: Some("all".into()),
            base_style: Some("numbers".into()),
        };
        assert_eq!(State::parse(&st.text()), st);
        assert_eq!(State::parse("not = [toml"), State::default());
        assert_eq!(State::parse(""), State::default());
    }

    #[test]
    fn unknown_values_warn_and_never_fail() {
        let mut c = cfg();
        assert!(check(&c).is_empty());
        c.show = "x".into();
        c.style = "y".into();
        assert_eq!(check(&c).len(), 2);
    }
}
