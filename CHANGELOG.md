# Changelog

Earlier releases are described in their release notes and commit messages.

## Unreleased (p4-session)

- **Frugal mode.** When NIRUWM 0.40 (and later) sets the root property
  `_NIRUX_FRUGAL` to "1" (on battery, `[battery] frugal`), the media title
  stops scrolling, as with reduced motion. The bar reads the property with
  the other root properties it already watches. Without it nothing changes.

## 0.36.0

- Built on NIRUKIT's theme and text layers (roadmap phase 2, step 7). The
  windowing, event loop, modules, panels, IPC and polling are unchanged.
- Text: the font, its glyph masks and the `fc-match` answers come from
  NIRUKIT. The font files are mapped instead of read into memory, the
  `fc-match` answers are cached between starts (and asked again when
  fontconfig's caches change, so a font installed later is still found),
  the icon font (a Nerd Fonts symbols package or Font Awesome, as before)
  is loaded only when a character first needs it, and the panels reuse
  the bar's font and glyphs instead of loading the font again each time
  one is painted. The bar still blends each glyph over its known
  background and uploads it to its pixmap itself.
- Theme: the built-in palettes come from NIRUKIT (the same table as
  NIRUWM's); a test checks they equal the theme files in `themes/`, which
  are still installed for users to copy and tweak. User theme files,
  `appearance.toml` and the attention colours work as before.
- Same look: the 21 golden images of NIRUKIT's `golden/nirubar.sh` (the
  bar with fixture modules in text and in icons, with the given font and
  the one fontconfig picks, the battery, drives and Bluetooth panels, and a
  theme changed while the bar runs, in three themes) are identical, pixel
  for pixel, to 0.35.0.
- Numbers (othala, the NIRUX default bar with JetBrainsMono Nerd Font,
  interleaved runs while other builds ran): memory after start 10.4 MB ->
  8.3 MB (anonymous 3.5 MB -> 0.9 MB); first frame, medians of 10 starts
  in three rounds, 116/73/61 ms -> 35/74/45 ms; idle wakeups unchanged
  (context switches over 60 s side by side: 687 and 667 -> 685 and 661,
  the same CPU ticks); binary 5,770,152 -> 5,804,872 bytes (+0.6 %).
- Rust 1.85 or newer (NIRUKIT's minimum); clippy's `unnecessary_map_or`
  suggestions for that version applied.
