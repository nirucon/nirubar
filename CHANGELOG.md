# Changelog

Earlier releases are described in their release notes and commit messages.

## 0.50.0 (2027-01-01)

### Added

- **`buffer`: studio mode's buffer on the bar.** A new module, in the
  default list after `xruns`, hidden unless studio mode is on and forces
  PipeWire's buffer (NIRUWM 0.59 and later). Then the size and which of
  studio mode's two sizes it is: `REC 128` (the record size, `[studio]
  pipewire_quantum`), `PLAY 256` (the play size, `pipewire_quantum_play`)
  or `BUF 512` (another size), red while a recording holds it. The panel
  says who decides it (NIRUDAW while it records or asks for its play size,
  a hold by hand for REAPER and other DAWs that cannot ask, or studio
  mode's own setting), the two sizes and the xrun count of studio mode's
  warning, with rows to switch the size (`niructl studio buffer toggle`)
  and to give it back to studio mode (`niructl studio buffer release`). A
  middle click switches the size. It reads NIRUWM's root properties
  `_NIRUWM_STUDIO`, `_NIRUWM_STUDIO_SAVED` and `_NIRUWM_XRUNS` when they
  change, so it costs nothing between changes: no polling, no process.
- **`vault`: the NIRUDAW library.** With NIRUVAULT 0.3 the panel has a
  line for NIRUDAW's user library (presets, phrases, kits, keys, desk
  settings): in sync with its item count, how many changes from other
  computers wait until NIRUDAW is closed, or off on this computer. Older
  agents without it show no line.

### Tests

- `tests/buffer.sh` (private Xvfb, the root properties set with xprop, a
  fake niructl that switches the size): hidden while studio mode is off,
  `REC 128` and its panel while NIRUDAW records, the toggle row and a middle
  click running `niructl studio buffer toggle`, `PLAY 256` after it, and
  gone when studio mode ends. Unit tests for the record, the sizes and the
  rows.

## 0.49.0 (2026-12-30)

### Added

- **`awake`: who keeps the screen awake.** A new module, in the default
  list after `dnd`, hidden while nothing holds the idle ladder. When
  something does (a program's `org.freedesktop.ScreenSaver` request such as
  Helium's video wake lock, studio mode or presenting, or `niructl idle
  on`) it shows an eye. Its panel says who and why, and offers rows to
  ignore one program's request (`niructl idle ignore COOKIE`: that request
  stops counting until the program ends it; its next one counts again),
  to turn keep awake off, and to turn studio mode off. It reads NIRUIDLE's
  root property `_NIRUIDLE_HOLDERS` (NIRUWM 0.57 and later) and costs
  nothing between changes. With an older NIRUWM it stays hidden.

- **`xruns`: audio dropouts in studio mode.** A new module, in the default
  list after `awake`, hidden unless NIRUWM's session daemon saw repeated
  xruns while studio mode is on (the root property `_NIRUWM_XRUNS`, NIRUWM
  0.57 and later). Then a red warning sign; the panel's title is the count
  (`Audio dropouts: 4 xruns in 30 s`), under it the driver's buffer and the
  advice, and a Dismiss row (`niructl studio xruns dismiss`). Later bursts
  update the same warning; it goes when dismissed or when studio mode ends.
  It replaces the notification NIRUWM sent before release, which studio
  mode's DND held back.

### Tests

- `tests/xruns.sh` (private Xvfb, the root property set with xprop, a fake
  niructl that removes it on dismiss): hidden without a warning, the sign
  and its panel, one module updated by a later burst, Dismiss running
  `niructl studio xruns dismiss`, and gone when the property goes.
- `tests/awake.sh` (private Xvfb, the root property set with xprop, a fake
  niructl): hidden with nothing or only an ignored request, the eye and the
  panel for a video wake lock, the row running `niructl idle ignore 5`, and
  keep awake and studio mode with their rows.

## 0.48.1 (2026-12-29)

### Fixed

- A bar whose monitor was replaced in one step by a wider one (a laptop's
  eDP panel switched off for a 3440x1440 external screen, with `xrandr` or
  NIRUDISPLAY) grew its window to the new width but kept drawing on a
  surface of the old width, so only the workspaces showed and the modules
  on the right were cut off until `niructl restart-bar`. The drawing
  surface now always follows the widest bar window, and every bar is laid
  out and drawn again after any monitor change.
- After such a swap, the monitor that left could not get a bar again when it
  came back ("already has a bar; leaving it"): the moved window kept the old
  monitor's selection. It now hands it back and takes the new monitor's.
- Monitor changes measure the screen as it is now, not the size it had when
  the bar started.
- New test: `tests/monitor-resize.sh` (private Xvfb, RandR 1.5 monitors and
  NIRUWM's monitor list, with screenshots).

## 0.48.0 (2026-12-22)

### Added

- `vault`: NIRUVAULT in the bar (sync of DAW projects and sample libraries
  between computers through a home server). One icon in the style of the
  other modules: in sync, sending or fetching (accent, with the transfer as
  the progress line), needs a look (red: a conflict, an error, a held
  folder), server away, paused, or the agent not running. The panel shows
  the last sync and the projects that need a look first (at most eight),
  with a row per conflict that opens NIRUVAULT on it, Sync now, Pause or
  Resume and Open NIRUVAULT; a middle click syncs now. It reads the
  agent's `$XDG_RUNTIME_DIR/niruvault/bar.json` through the bar's file
  watch only when it changes, and it is in the default module list but
  draws nothing without NIRUVAULT or while it is off.

## 0.47.1 (2026-12-22)

### Fixed

- The disk warning (`pulse`) no longer measures network filesystems (NFS,
  SMB, SSHFS and other FUSE network mounts): they are another computer's
  disk, and a server that went away held the sampling thread. The NIRUX
  media share (`/mnt/nifelheim`) is one of them.

## 0.47.0 (2026-12-16)

### Changed

- `powerhog` is much calmer: a browser at work no longer lights it up. It
  now decides on averages over a long window per process: a process is
  shown only after it has been watched for the whole `window_seconds` (120)
  and its average is at least `cpu_percent` of one core (80, was 25) or
  `wakeups` a second (2000, was 200; 0 turns this test off). A browser
  spreads its work over many processes, each well under that and in short
  bursts, so it never qualifies, while a runaway tab or a stuck program
  does. Hysteresis: a shown process stays at least `min_shown_seconds` (60)
  and until its average falls under `clear_percent` (50), then needs a
  whole new window to come back, so the icon never flickers.
- The bar shows only the red icon, no program name. A click opens the same
  panel as before, now with the window averages, the program that turned it
  red and the thresholds in use.
- New keys in `[bar.powerhog]`: `window_seconds`, `clear_percent`,
  `min_shown_seconds`. The old `sustain_seconds` is still read: without
  `window_seconds` it becomes the window (at least 60 s).

### Added

- Day totals for the weekly report (`nirux report week`): while the
  sampler runs on battery, CPU seconds, wake-ups and seconds sampled per
  program name are added up in
  `$XDG_STATE_HOME/nirux/power/YYYY-MM-DD.tsv` (local date; header
  `# program, cpu_seconds, wakeups, sampled_seconds`, tab separated),
  rewritten at most every ten minutes, when AC comes back and when the bar
  ends. Files older than 15 days are removed. Only program names and
  numbers, never window titles or arguments. With one bar per monitor only
  one (holding the folder's lock) writes.

## 0.46.0 (2026-12-15)

### Added

- New `powerhog` module, in the default list after `dnd`. It stays hidden
  until the computer runs on battery and one program has cost too much
  power for a while: over `cpu_percent` of one core (25) or over `wakeups`
  a second (200) for `sustain_seconds` (30). It shows a small icon and the
  program's name and leaves after half that time calm. A click lists the
  costliest programs (name, CPU %, wakeups a second) with System monitor and
  Power profile; it never ends a program. On AC nothing is sampled:
  power_supply uevents from the kernel wake it, with a check every two
  minutes as a safety. On battery /proc is read every `interval_seconds`
  (10); wake-ups come from the threads' schedstat. Kernel threads and the
  bar itself never count; `ignore` lists more. Settings in
  `[bar.powerhog]` (enabled, cpu_percent, wakeups, sustain_seconds,
  interval_seconds, ignore). tests/powerhog-smoke.sh (CI).
- The privacy reader's published snapshot (`_NIRUBAR_AUDIO`) names who
  captures the microphone and cameras (`captures`: kind, app, binary) for
  NIRUWM 0.51's automatic meeting mode, and the reader also runs without
  audio modules while that is on. The mode menu shows "auto (call)" for a
  meeting a call turned on. tests/meeting-pipewire.sh (local) runs against
  a sandboxed private PipeWire.

## 0.45.0 (2026-12-15)

### Added

- `[bar.workspaces] show`: `all` (default), `occupied` (workspaces with
  windows and the active one), `active` or `none`. A workspace whose window
  asks for attention is always shown and marked; with `none` it leaves a
  small mark that leads to it.
- `[bar.workspaces] style`: `numbers` (default, as before), `retro` (chrome
  block digits from NIRUKIT's logo look, with a 150 ms eased transition of
  the active workspace, off with `animate = false`), `icons` (Nirufont,
  `icons` list), `words` (`words` list) or `roman`. A missing entry in a
  list shows the number.
- `nirubar --workspaces [status|show VALUE|style VALUE]` (VALUE may be
  `next` or `prev`): the session choice, kept in
  ~/.local/state/nirubar/workspaces.toml for every screen, with an OSD
  through NIRUNOTIFY. NIRUWM 0.50 binds it to Super+Alt+W and
  Super+Alt+Shift+W and `niructl bar workspaces`. The bar watches the file.
- A right click on the workspaces opens a menu with both choices.
- Workspace cells are as wide as their label needs (at least
  `cell_width`); clicks and the wheel follow the visible cells.

### Changed

- NIRUKIT 0.13.0 (for the chrome palette).

## 0.44.3 (2026-12-14)

### Fixed

- The `dnd` module no longer samples NIRUNOTIFY and renders every second:
  it watches NIRUNOTIFY's state folder (written on every DND change) and
  renders only when the state changes, with a 30 second safety sample for
  a notifier that starts or stops and for Dunst. Now that the bell is in
  the default list, this keeps the idle bar at its old wake-up rate.

## 0.44.2 (2026-12-14)

### Changed

- The `dnd` module (bell or slashed bell; left click toggles Do Not
  Disturb, right click opens its panel) is in the default `modules` list
  again, right after `mode`, in the built-in default and in
  config.example.toml. It stays visible in quiet modes such as focus.

## 0.44.1 (2026-12-14)

### Fixed

- The bar accepts NIRUWM 0.49's `[reopen]` table in the shared
  `config.toml` (turning off Super+Shift+T, reopen the last closed window)
  instead of refusing the file.

## 0.44.0 (2026-12-13)

### Added

- Panels follow one pattern: status lines, quick choices, devices, then a
  More… row that opens the launcher's view. The current choice has the Solid
  icon; sections are separated by thin rules.
- Sliders in the volume, microphone and brightness panels (one per display
  from `niructl brightness list --json`): click, drag, scroll 2 %, or Up/Down
  and Left/Right. The command goes out debounced while dragging and once more
  on release, and only the slider's row repaints.
- A live microphone level meter while the microphone panel is open (a small
  `pw-record` stream, stopped when the panel closes, ignored by the privacy
  dot).
- History graphs: one sample a minute of CPU, temperature, memory, swap,
  network and battery, kept 24 h in `~/.local/state/nirubar/history`, drawn
  in the pulse, uptime, network and battery panels with 1 h, 6 h and 24 h
  ranges. Network totals for today per interface; Tailscale is shown apart
  and not counted. `[bar.history] enabled, keep_hours`.
- Contextual modules, on by default (`[bar.contextual]`): headset, drives,
  recording, dictation and media show only while relevant and leave after a
  short linger, without moving the bar back and forth.
- Quiet and strict bars for NIRUWM desktop modes (the mode's `bar` field):
  quiet hides `[bar] quiet_hide`, strict shows only the clock, whose panel
  ends strict focus (`niructl mode default`).
- The mode panel lists every mode with its Nirufont icon (Solid when active),
  25, 50 and 90 minutes under the modes that take minutes, Default last and
  More… to the launcher's modes view.
- `tests/popups.sh`: panels, sliders, meter, graphs, contextual modules,
  quiet and strict bars and a single SIGTERM with a panel open, in a private
  Xvfb with fixtures only.

### Added (bar menus)

- Every panel now does what it shows, in one pattern: the state at the top,
  quick choices with the current one marked (Solid icon, or a filled dot
  without Nirufont), devices or items under a header, and "More…" (the
  launcher's view) at the bottom. A row whose tool is missing is left out.
  Probes for a menu run only while its panel is open, on a worker, cached.
- Wi-Fi: on or off, the networks nearby (signal, lock for secured, current
  marked) from NetworkManager's last scan; a known network connects with
  `nmcli con up`, an open one with `nmcli dev wifi connect`, a new secured
  one opens the launcher's Wi-Fi view for its password. A rescan is asked
  for at most every 30 seconds, only while the panel is open.
- Tailscale: connect or disconnect, the exit node (none or a peer that
  offers one), "Copy this machine's IP", and every peer with online or when
  it was last seen.
- Display: laptop screen only, external screen only, mirror, extend (side by
  side) and the saved profiles that fit. Layouts go through `niructl display`
  as a preview, kept with "Keep" in the notification (the laptop screen
  alone is kept at once).
- Brightness: 10/25/50/75/100 % for every display at once ("All displays"
  when `niructl brightness list --json` names several; each display keeps
  its own slider), night light on or off and 4500/3500/2700 K, and More….
  Without a backlight the status lists the DDC monitors, or says
  "External monitors: nirux extras install ddc"; the module shows its icon
  there when night light is available.
- Do Not Disturb: for 30 minutes, 1 hour, until tomorrow morning (07:00),
  until turned off, calls and reminders only, and off (NIRUNOTIFY's timed
  words; an older NIRUNOTIFY keeps on and off). The status line names
  meeting, hold and "until HH:MM", and those states count as on. A right
  click on `dnd` now opens this panel (Quick Settings is its last row);
  a left click still toggles.
- Microphone: 25/50/75/100 % and "Test the microphone" (3 seconds recorded
  with `niructl audio mic-test`, played back, verdict in a notice).
- Headset: play sound on the headset or the speakers. Drives: open (in
  NIRUFM) and eject each drive (`nirubar --drives open|eject DEVICE`).
- Disk: the biggest folders in your home (`du` with a 20 second cap, kept for
  ten minutes) and "Clean up…" with a Confirm step showing what `nirux clean`
  can free; it then runs in a terminal.
- Recording: stop, pause or resume, recover, open the last recording and its
  folder. Dictation: stop, cancel or start, copy the last text, history.
- Clock: a quick note or reminder (the launcher's note) and a 5/10/25 minute
  timer, or Stop while it runs.
- Weather: choose between places listed as `[weather] places = [{ name,
  latitude, longitude }, ...]` in `~/.config/nirubar/config.toml`.
- NIRUX update: what's new (the release notes' highlights), Update now (in a
  terminal), Update every night (turns on nightly updates, shown while they
  are off) and Update and shut down. Restart: "Restart them now" and "What's new…".
- `nirubar --menu memo|copy|copy-dictation|mic-test|display|weather-place`:
  the small jobs these rows start, in a process of their own.

### Changed

- The battery panel draws its charge as a graph instead of a line of block
  characters.
- The mode panel's "Back to normal" row is now "Default" (`niructl mode
  default`, or `mode clear` with an older NIRUWM).
- Panels are as wide as their widest row (at least 340 px, at most the
  monitor) and stay inside the monitor; text is cut with "…" only when even
  that is not enough.
- A panel open while its rows are still being read (Wi-Fi networks, the
  biggest folders, displays, Tailscale peers) is drawn again when they
  arrive, unless a row is chosen with the keys or a slider is held.
- The panels that already had rows (volume, power profile, Bluetooth,
  media, updates, system monitor, notifications, recording, remote) use the
  same pattern and Nirufont icons; what they do is unchanged.

## 0.43.0 (2026-12-12)

### Changed

- Nirufont is the bar's look. The text font is Nirufont Mono (through
  NIRUKIT 0.11) and every module draws its icons from Nirufont's icon set:
  workspaces, layout (every layout and Scroll width), mode, display, battery
  (0 to 100 % in steps of 10, charging, full, plugged in, low, critical,
  unknown), network and Wi-Fi (signal in bars, off, blocked, not connected,
  no internet), Tailscale (on, off), Bluetooth (off, on, connected, and the
  device kind: headphones, speaker, mouse, keyboard, phone, gamepad), volume,
  microphone, media, brightness (low, medium, high), sun, weather (clear,
  partly cloudy, overcast, fog, drizzle, rain, heavy rain, snow, storm, day
  and night), updates, NIRUX update, restart, disk, drives, timer (running,
  paused), power profile (saver, balanced, performance), notifications, Do
  Not Disturb, Quick Settings, NIRUSEC (ok, warning, critical), agent, share,
  remote, scratchpad, dictation, privacy (microphone, camera, screen, remote
  viewers), recording (recording, paused, failed), uptime, pulse and tasks,
  and the layout and mode panels.
- Icons are Outline; alert and active states are Solid: a muted microphone or
  speaker, low and critical battery, unread notifications, Do Not Disturb on,
  an active work mode, privacy in use, recording, listening dictation, a
  scratchpad asking for attention, a nearly full disk, a headset with a low
  battery, a failed recording, a critical NIRUSEC check.
- The old fonts stay as fallback, per glyph against the font actually loaded:
  a Nirufont icon the font cannot draw becomes the old Font Awesome 4 / Nerd
  Font glyph, then the plain word, as before. `icons = false` still gives
  plain ASCII labels. A `font_path` font keeps its text, and Nirufont icons
  then come from Nirufont Icons when Nirufont is installed.
- Old settings map onto Nirufont: `layout_icon = "per-layout"` uses Nirufont's
  per-layout icons (no Nerd Fonts 3 needed), and the Font Awesome workspace
  glyphs of `workspace_layout = 2` or a hand-written `tags` list are drawn as
  their Nirufont icons (ws-web, ws-code, ws-chat, ws-terminal, ws-mail,
  ws-folder ...). Every config key is accepted as before.
- Icon widths: a Nirufont icon takes exactly its 1 or 2 cells on the bar and
  in panels (panel lines now give a wide icon two cells too), so nothing
  overlaps or shifts. The fontconfig lookup for an icon the text font lacks
  prefers a Nirufont file for Nirufont icons and a Nerd Font for old glyphs.
- With Nirufont, the Wi-Fi, network and timer states have their own icons, so
  the `!` after an unrouted link and the separate pause glyph are only used
  with the old glyphs.
- NIRUKIT 0.11.0 (from 0.5.0).

## 0.42.0 (2026-12-10)

### Changed

- The `brightness` module shows the backlight on the eye's scale, the same
  number niructl (NIRUWM 0.45) shows: the exponential curve of
  `brightnessctl -e` (exponent 4) instead of the linear raw percent. Half the
  raw range is now about 84 %, and the low end has room for small steps.
- With NIRUWM's `[brightness] dim_below_floor = true` (the default), 0 to
  9 % mean "backlight at its floor, picture dimmed in software"; the bar
  follows the dim through a file niructl writes (an inotify watch on its own
  folder, no polling). The panel says so below 10 %.
- The module honours `[brightness] device` (a name or pattern such as
  `amdgpu_bl*`), as niructl does; empty takes the first device by name.
- src/backlight.rs is the same file as in NIRUWM, so both compute the percent
  the same way.

## 0.41.4 (2026-12-10)

### Fixed

- `monitors.layouts` (and monitor profiles) accept every layout NIRUWM 0.43
  knows: bstack, bstack-horizontal, deck, grid and gaplessgrid, and NIRUWM's
  aliases. Before, a workspace that NIRUWM saved with one of them made the
  shared configuration file invalid for the bar (`nirubar --check-config`
  refused it, and so did NIRU Settings when it checked a change).

## 0.41.3 (2026-12-09)

### Fixed

- Panels with icons (the layout list, the mode panel and others) no longer
  draw a wide Font Awesome glyph over the start of its label. A leading icon
  gets a column as wide as the widest icon in the panel, measured on the font
  that draws it, and the labels start after that column, so they line up
  and never touch the icon. A mode's minute rows stay under its label.

## 0.41.2 (2026-12-09)

### Changed

- The layout module is back to one stable icon (Font Awesome th-large)
  followed by the layout's name, as before 0.38: it draws on every NIRUX
  host, also those with only Font Awesome 4 and no Nerd Font. The
  per-layout Material glyphs are opt-in with `[bar] layout_icon =
  "per-layout"`, and fall back to the classic icon where no font has them.
- The Bluetooth off and connected icons are Font Awesome 4 glyphs (they were
  Material glyphs a Font Awesome 4 host lacks); a test keeps every default
  bar glyph in the Font Awesome 4 range.
- A layout or mode glyph no font has now falls back to the classic layout
  or mode icon (clock) in the bar, the layout quick list and the mode panel,
  never to a lone letter.

## 0.41.1 (2026-12-09)

### Fixed

- **Layout and mode icons drawn as a box** on hosts whose bar font and
  symbol fallback lack the Material Design Nerd Font glyphs NIRUWM 0.43
  uses (Debian with Font Awesome 4 only, an older Symbols Nerd Font): an
  icon the font lacks is now taken from any installed font fontconfig says
  has it (a Nerd Font Mono Regular first, looked up once per icon, never
  on a redraw), and an icon no font has shows the layout's or mode's first
  letter instead of a box. Layout module, mode icon, mode list and layout
  quick list alike.

## 0.41.0 (2026-12-09)

Works with NIRUREMOTE 0.3 (`niruremote sessions --watch --json`, `host
sessions --json`, `disconnect ID|all`, `host disconnect ID|all`). Without
NIRUREMOTE nothing changes and nothing runs.

### Added

- **`remote` module**: the NIRUREMOTE sessions this machine views. Hidden
  without a session. Otherwise a screen mark and the count, in the accent
  colour while every link is good, the normal colour while one is fair and
  the warning colour while one is poor. The panel lists each session (target,
  kind, round trip, frame rate, bit rate, codec, loss) with Disconnect per
  session and Disconnect all; Open settings opens `nirulauncher --remote`.
  One `niruremote sessions --watch --json` child per bar, started only while
  `niruremote` is on `PATH` (inotify on the `PATH` folders notices an
  install), restarted with a 1 to 60 s backoff when it ends, and not
  restarted at all for a NIRUREMOTE without the command. It prints nothing
  without a session, so the module adds no wake-ups (measured: 0 context
  switches in 30 s, as without it). In the default module list before
  `tailscale`.
- **Privacy module**: while someone views this machine through NIRUREMOTE the
  dot shows and the panel says who views what ("viewer: niru@laptop (own
  desktop)") with a Disconnect row per viewer (`niruremote host disconnect
  ID`). Read with `niruremote host sessions --json` only when NIRUREMOTE's
  runtime folder (`$XDG_RUNTIME_DIR/niruremote`) gains or loses a record, at
  most once a second.
- `tests/remote-e2e.sh`: both sides in Xvfb with a fake NIRUREMOTE.

## 0.40.1 (2026-12-09)

### Fixed

- NIRUWM 0.43's `[scroll]` table in the shared configuration no longer stops
  the bar ("unknown field `scroll`"); the bar accepts and ignores it.

## 0.40.0 (2026-12-09)

### Added

- NIRUWM's event stream: the `tabs`, `layout` and `mode` modules follow
  `niructl subscribe` (NIRUWM 0.43) with reconnect and backoff. A NIRUWM
  without it keeps the root-property path, so a new bar on an older window
  manager still works.
- The `tabs` module (on by default): the windows of a monocle or deck
  workspace as a tab row where the title goes. Left click focuses, middle
  click closes, the wheel moves between tabs; hidden when the list is empty.
- The layout quick list: left click on `layout` lists every layout from
  `niructl layouts --json` (icon, label, key, the current one marked) and,
  in Scroll, column widths 1/3, 1/2, 2/3 and full. The wheel cycles layouts;
  right click opens NIRULAYOUT, or the quick list when it is not installed.
- The mode picker: `mode` is one icon for the active mode, always shown
  (`[bar] mode_visibility = "active"` hides it while normal). Its panel lists
  every mode from `niructl mode list --json` with its source (`auto (REAPER)`),
  minute choices for timed modes, and Back to normal.
- Fast wheel scrolling on the tab row and the layout module never drops a
  step: clicks that arrive while the last request still runs are added up
  and sent as one, as the volume module does. Tab steps count from the tab
  last asked for, so a focus the window manager has not reported yet is not
  counted twice.
- `tests/subscribe.sh` (fake `niructl`, in CI) and `tests/niruwm-e2e.sh`
  (a real NIRUWM 0.43 build) check the stream end to end. Idle cost under
  NIRUWM 0.43: no wake-ups; the bar's RSS grows from 6.1 to 6.5 MB, plus one
  `niructl subscribe` child (4.7 MB RSS, no wake-ups).

## 0.39.2 (2026-12-08)

### Fixed

- The bar and its panels set `WM_CLASS` ("nirubar", "Nirubar"), so window
  rules, compositor rules and tools such as `xprop` can match them.

## 0.39.1 (2026-12-08)

### Fixed

- On battery (frugal mode) or with reduced motion, a long media title was
  drawn whole instead of being cut to `media_width`. Before the bar dropped
  it, it pushed every lower-priority module behind the overflow indicator,
  and they did not come back: on a 1920 px laptop the bar showed "+7" beside
  a wide empty gap (seen after a Teams meeting in Helium, when a radio
  stream's title came back). The still title now ends in an ellipsis.
- Fitting the right side gives freed room back: when a wide module has to
  go, the smaller modules dropped before it return if they fit. No single
  module may take more than a third of the module area; a longer text is cut
  with an ellipsis.
- Presenting turned on or off now renders every module and fits the bar
  again at once, instead of reusing the hidden modules' empty text until the
  next full render (up to a minute on an idle bar).

## 0.39.0 (2026-12-08)

### Added

- The notification centre (NIRUNOTIFY's `nirunotify --center`): a right
  click on `notifications`, a middle click on `dnd`, or **Notification
  centre…** in the notifications panel opens it.
- The shared `config.toml` may hold NIRUWM's new `[notices]` table and `[monitors] back_and_forth` (NIRUWM 0.42).

### Changed

- Fewer idle wakeups: the `timer`, `drives` and `headset` modules (all in the
  NIRUX default list) asked for a render every second although nothing
  changed. Drives and headset now render when UDisks2 or BlueZ signal a
  change, and the timer each second only while it runs (otherwise when its
  state file changes, and once 3 s after a scroll). An idle bar now sleeps
  until the next minute instead of waking every second (measured in the
  NIRUX performance VM).

## 0.38.1 (2026-12-08)

Internal cleanup and test hygiene, no change in behaviour. Needs nirux-ipc
0.3.0.

- The device event socket comes from `nirux_ipc::uevent` instead of a
  copied file.
- The shared root properties the bar reads (`_NIRUWM_MODE`, `_NIRUX_FRUGAL`,
  `_NIRUWM_STUDIO`, `_NIRUWM_PRESENTING`, `_NIRUWM_MONITORS`,
  `_NIRU_CONFIG_SERIAL`, `_NIRUWM_COMMAND`) are named by the nirux-ipc
  registry; the names and formats are unchanged.
- Tests: every test that starts helpers (Xvfb, dbus-daemon, dbus-monitor,
  fixtures) runs in a process group of its own (`tests/pgroup.sh`, with
  setsid). When the test ends, fails or is interrupted, whatever is still
  in that group is ended, so a run leaves no orphans behind. Only that
  group is signalled.

## 0.38.0 (2026-12-07)

Works with NIRUWM 0.40.0 and later; nothing has to ship together. The
binding mode in the layout module needs NIRUWM 0.41.0. Golden images are
identical to 0.37.0.

- **The bar sleeps while nothing changes.** It no longer redraws every
  second. Each module says when it can change next: the clock at the next
  minute (every second when its format shows seconds), battery once a
  minute plus on power supply uevents, network, Wi-Fi and Tailscale on
  rtnetlink (and rfkill uevents), brightness on backlight uevents, and the
  state-file modules (mode, dictation, privacy, recording, updates) through
  inotify on their folders. Without a watch (an old kernel, a sandbox) a
  module keeps its one-second refresh.
- **Media position only while playing.** While paused or stopped the
  `playerctl --follow` format leaves out `{{position}}`, so playerctl stops
  its one-second timer; a seek is picked up from the MPRIS `Seeked` signal.
  The follower process exit is watched through a pidfd instead of a
  one-second look. A missing playerctl is looked for again after 2 s up to
  60 s.
- **Tailscale** follows the tailscaled IPN bus when it is reachable (no
  traffic while idle) and polls once a minute as a backstop.
- `NIRUBAR_FILE_CHECK_SECONDS` still sets a fixed calendar file check; by
  default the calendar files are looked at when their folder changes.
- Tests: `tests/drives-timer-headset-smoke.sh` and the X11 test
  `popup_and_reload_cycles_release_server_pixmaps` no longer use a `nirux`
  or `niructl` installed on the test machine (they failed on a developer
  machine with NIRUX installed: the timer sound went through `nirux sounds
  play`, and the volume panel asked the real `niructl audio outputs`).
- Idle wakeups measured in a private Xvfb with the default modules: about
  3.7 per second down to about 0.1.
- **Device events are filtered in the kernel.** Where udev runs, the
  device event socket reads udev's broadcast with a classic BPF filter
  (libudev's own encoding) that passes only the subsystems needed
  (power_supply, backlight, rfkill), so a noisy device (a thermal zone
  reporting every second) no longer wakes the process. Without udev, or
  when the filter is refused, the kernel's broadcast is read unfiltered as
  before. `NIRU_UEVENT_KERNEL=1` forces that. The code is `src/uevent.rs`,
  the same file in NIRUBAR, NIRUNOTIFY and NIRUWM.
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
