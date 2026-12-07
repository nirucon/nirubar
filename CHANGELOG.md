# Changelog

Earlier releases are described in their release notes and commit messages.

## Unreleased (p5-wm)

- The `layout` module shows NIRUWM's binding mode beside the layout, for
  example `tile [resize]`, while a mode is in effect or NIRUWM waits for the
  next key of a chord or a mark (`[chord]`, `[mark set]`). It reads the
  `_NIRUWM_MODE` root property (UTF8_STRING, set by NIRUWM 0.41 and later)
  when the root changes; an older NIRUWM never sets it and nothing changes.
- New module `rootname`, off by default: the root window's name as a status
  script sets it with `xsetroot -name` (dwm style), Latin-1 or UTF-8, one
  line, at most 120 characters. Add `rootname` to `[bar] modules` to show
  it. It is read when the root changes, never polled, and only when the
  module is in the list.

## 0.37.0 (2026-12-07)

- One process for every monitor: `nirubar --all-monitors [--position
  top|bottom]` opens one bar window per monitor with one set of data
  sources, and opens, moves, resizes and closes windows in place when a
  monitor is added, moved or removed (no restart). NIRUWM 0.40.0 and later
  start the bar this way. Monitors come from NIRUWM's `_NIRUWM_MONITORS`
  when it carries each screen's height, else from RandR 1.5 `GetMonitors`
  (mirrored outputs get one bar, an `xrandr --setmonitor` split gets two),
  else from the CRTCs. Each window keeps its own workspace cells, layout
  and display modules, panels and position; the tray stays on the primary
  monitor's window and moves with it.
- The `--monitor X,Y,W,H,NAME` form is unchanged, so an older NIRUWM that
  starts one bar per monitor works with this release.
- One D-Bus stack per process: BlueZ, power profiles, UDisks, the MPRIS
  position reader, the tray host and watcher and calendar reminders share
  one Tokio runtime driven by one thread (`nirubar-rt`), instead of each
  building its own runtime and thread.
- Two monitors, default modules, idle in Xvfb over 60 s (two processes
  before, one after): RSS 17.7 -> 8.6 MB, threads 17 -> 8, wakeups
  7.3 -> 3.7 per second, CPU 0.05 -> 0.02 s. Same look: the golden images
  on one and two monitors in three themes are identical.
- **Frugal mode.** When NIRUWM 0.40 (and later) sets the root property
  `_NIRUX_FRUGAL` to "1" (on battery, `[battery] frugal`), the media title
  stops scrolling, as with reduced motion. The bar reads the property with
  the other root properties it already watches. Without it nothing changes.
- Fix: a bar process that starts while another bar already reads PipeWire
  (a restarted bar, or one bar per monitor under an older NIRUWM) shows
  volume and microphone at once instead of only after the next audio
  change. The snapshot it read while joining was dropped because its
  modules did not exist yet. With `--all-monitors` every window of the
  process shares that one snapshot.
- Tests: the smoke scripts and CI start Xvfb with `-noreset`, so a poll
  that disconnects during the bar's handshake no longer resets the server.
  CI also runs `tests/all-monitors.sh` and the new
  `tests/all-monitors-follow.sh` (an `--all-monitors` bar that joins after
  the leader published shows its volume and microphone at once).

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
