//! Nirufont icons for the bar, with the old glyphs as fallback.
//!
//! Every module asks for a Nirufont icon by its stable name (through
//! `nirukit::icons`). When the bar cannot draw it (Nirufont is not
//! installed, or `[bar] icons = false`), the module's old Font Awesome 4 or
//! Nerd Font glyph is used, and the plain text when that is missing too.
//! The choice is made per glyph against the font actually loaded.
use nirukit::icons as nf;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

pub use nf::*;

/// Set by `choose_icons` once a renderer exists and icons are wanted. Off
/// in unit tests and with `[bar] icons = false`: the modules then keep
/// their old glyphs or words, exactly as before Nirufont.
static ENABLED: AtomicBool = AtomicBool::new(false);

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// One icon as a `&'static str`. The bar's icon sets are string slices; an
/// icon is interned once, so a reload never leaks more.
pub fn s(c: char) -> &'static str {
    static INTERNED: Mutex<Option<HashMap<char, &'static str>>> = Mutex::new(None);
    let mut map = INTERNED.lock().unwrap_or_else(|e| e.into_inner());
    map.get_or_insert_with(HashMap::new)
        .entry(c)
        .or_insert_with(|| Box::leak(c.to_string().into_boxed_str()))
}

/// The Solid drawing of `c`, as a string (alert and active states).
pub fn solid_s(c: char) -> &'static str {
    s(nf::solid(c))
}

/// `icon` when Nirufont icons are on and the bar can draw it, else `None`.
pub fn usable(icon: char) -> Option<char> {
    (enabled() && crate::render::drawable(&icon.to_string())).then_some(icon)
}

/// `icon` when it can be drawn, else `fallback` (the module's old glyph or
/// its words).
pub fn or(icon: char, fallback: &str) -> String {
    match usable(icon) {
        Some(c) => c.to_string(),
        None => fallback.to_string(),
    }
}

/// `text` with its leading `old` mark (a dot, an ellipsis) replaced by
/// `icon` when the bar draws it; unchanged otherwise.
pub fn swap_lead(text: &str, old: &str, icon: char) -> String {
    match (text.strip_prefix(old), usable(icon)) {
        (Some(rest), Some(icon)) => format!("{icon}{rest}"),
        _ => text.to_string(),
    }
}

/// The Nirufont icon of a NIRUWM layout, by the name `niructl layouts`
/// gives it; Scroll by its column width when that is known.
pub fn layout(name: &str, width: Option<&str>) -> Option<char> {
    let name = name.split_whitespace().next().unwrap_or(name);
    Some(match name {
        "tile" => nf::LAYOUT_TILE,
        "left" => nf::LAYOUT_LEFT,
        "bstack" => nf::LAYOUT_BSTACK,
        "bstack-horizontal" | "bstackhoriz" | "bstack-horiz" => nf::LAYOUT_BSTACK_HORIZ,
        "monocle" => nf::LAYOUT_MONOCLE,
        "deck" => nf::LAYOUT_DECK,
        "centered" => nf::LAYOUT_CENTERED,
        "centeredfloat" | "centered-float" => nf::LAYOUT_CENTERED_FLOAT,
        "grid" => nf::LAYOUT_GRID,
        "gaplessgrid" | "gapless-grid" => nf::LAYOUT_GAPLESS_GRID,
        "fibonacci" => nf::LAYOUT_FIBONACCI,
        "floating" => nf::LAYOUT_FLOATING,
        "scroll" => match width {
            Some("1/3") => nf::SCROLL_1_3,
            Some("1/2") => nf::SCROLL_1_2,
            Some("2/3") => nf::SCROLL_2_3,
            Some("full") => nf::SCROLL_FULL,
            _ => nf::LAYOUT_SCROLL,
        },
        _ => return None,
    })
}

/// The Nirufont icon of a NIRUWM work mode, by its name.
pub fn mode(name: &str) -> Option<char> {
    Some(match name {
        "normal" | "default" | "clear" => nf::MODE_NORMAL,
        "strict" => nf::EYE_OFF,
        "evening" => nf::NIGHT_LIGHT,
        "focus" => nf::MODE_FOCUS,
        "meeting" => nf::MODE_MEETING,
        "present" => nf::MODE_PRESENT,
        "studio" => nf::MODE_STUDIO,
        "game" => nf::MODE_GAME,
        _ => return None,
    })
}

/// The Nirufont icon for an old workspace glyph of the `workspace_layout =
/// 2` preset or a hand-written `tags` list (Font Awesome 4 and the Nerd
/// Font terminal), so an existing config gets the new icons too.
pub fn for_legacy(c: char) -> Option<char> {
    Some(match u32::from(c) {
        0xf0ac => nf::WS_WEB,               // globe
        0xf121 => nf::WS_CODE,              // code
        0xf086 => nf::WS_CHAT,              // comments
        0xe795 | 0xf120 => nf::WS_TERMINAL, // terminal
        0xf075 => nf::CHAT,                 // comment
        0xf0e0 => nf::WS_MAIL,              // envelope
        0xf07b => nf::WS_FOLDER,            // folder
        0xf001 => nf::MUSIC_NOTE,           // music
        0xf03d => nf::FILE_VIDEO,           // video camera
        0xf11b => nf::GAMEPAD,              // gamepad
        0xf013 => nf::SETTINGS,             // cog
        0xf108 => nf::DESKTOP,              // desktop
        0xf0c2 => nf::CLOUD,                // cloud
        0xf02d => nf::BOOK,                 // book
        0xf1b6 | 0xf1b7 => nf::GAMEPAD,     // steam
        0xf015 => nf::HOME,                 // home
        0xf0c0 => nf::CONTACTS,             // users
        0xf0f3 => nf::BELL,                 // bell
        _ => return None,
    })
}

/// The old glyph a Nirufont workspace icon stands in for: what an icon in
/// a hand-written `tags` list falls back to without Nirufont.
pub fn legacy_for(c: char) -> Option<char> {
    let c = nf::outline(c);
    Some(match c {
        _ if c == nf::WS_WEB || c == nf::WEB || c == nf::GLOBE => '\u{f0ac}',
        _ if c == nf::WS_CODE || c == nf::CODE => '\u{f121}',
        _ if c == nf::WS_CHAT || c == nf::CHAT_GROUP => '\u{f086}',
        _ if c == nf::WS_TERMINAL || c == nf::TERMINAL => '\u{f120}',
        _ if c == nf::CHAT => '\u{f075}',
        _ if c == nf::WS_MAIL || c == nf::MAIL => '\u{f0e0}',
        _ if c == nf::WS_FOLDER || c == nf::FOLDER => '\u{f07b}',
        _ if c == nf::MUSIC_NOTE => '\u{f001}',
        _ if c == nf::GAMEPAD => '\u{f11b}',
        _ if c == nf::SETTINGS => '\u{f013}',
        _ if c == nf::DESKTOP => '\u{f108}',
        _ if c == nf::HOME => '\u{f015}',
        _ if c == nf::CONTACTS => '\u{f0c0}',
        _ if c == nf::BELL => '\u{f0f3}',
        _ if c == nf::FILE_VIDEO => '\u{f03d}',
        _ if c == nf::BOOK => '\u{f02d}',
        _ if c == nf::CLOUD => '\u{f0c2}',
        _ => return None,
    })
}

/// A workspace label as the bar draws it: each Nirufont icon the bar cannot
/// draw becomes its old glyph, and each old glyph becomes its Nirufont icon
/// when that draws. Text is kept as it is.
pub fn workspace_label(label: &str) -> String {
    label
        .chars()
        .map(|c| {
            if nirukit::text::is_nirufont_icon(c) {
                if usable(c).is_some() || !enabled() && crate::render::drawable(&c.to_string()) {
                    c
                } else {
                    legacy_for(c).unwrap_or(c)
                }
            } else {
                match for_legacy(c) {
                    Some(icon) => usable(icon).unwrap_or_else(|| {
                        // The Nerd terminal (U+E795) is missing from some
                        // fonts: Font Awesome's terminal stands in.
                        legacy_for(icon)
                            .filter(|old| {
                                *old != c
                                    && !crate::render::drawable(&c.to_string())
                                    && crate::render::drawable(&old.to_string())
                            })
                            .unwrap_or(c)
                    }),
                    None => c,
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_layout_and_mode_has_an_icon() {
        for name in [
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
            "fibonacci",
            "floating",
            "scroll",
        ] {
            assert!(layout(name, None).is_some(), "{name}");
        }
        assert_eq!(layout("scroll", Some("1/3")), Some(nf::SCROLL_1_3));
        assert_eq!(layout("tile 3", None), Some(nf::LAYOUT_TILE));
        assert_eq!(layout("spiral", None), None);
        for name in ["normal", "focus", "meeting", "present", "studio", "game"] {
            assert!(mode(name).is_some(), "{name}");
        }
    }

    #[test]
    fn legacy_workspace_glyphs_map_both_ways() {
        for old in crate::config::workspace_layout_tags(2) {
            let c = old.chars().next().unwrap();
            let new = for_legacy(c).expect("mapped");
            let back = legacy_for(new).expect("mapped back");
            // The Nerd terminal (U+E795) comes back as Font Awesome's.
            assert!(back == c || c == '\u{e795}', "{c:?}");
        }
    }

    #[test]
    fn interning_returns_the_same_slice() {
        let a = s(nf::BATTERY_60);
        let b = s(nf::BATTERY_60);
        assert!(std::ptr::eq(a, b));
        assert_eq!(
            solid_s(nf::MIC_OFF).chars().next(),
            Some(nf::solid(nf::MIC_OFF))
        );
    }

    #[test]
    fn disabled_keeps_the_fallback() {
        // ENABLED is off in tests: the old glyph or words stay.
        assert_eq!(or(nf::TASK_RUNNING, "tasks"), "tasks");
        assert_eq!(
            swap_lead("\u{25cf} rec 00:01", "\u{25cf}", nf::RECORD),
            "\u{25cf} rec 00:01"
        );
    }
}
