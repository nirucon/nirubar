# NIRUBAR

Native X11 status bar for the NIRUX desktop: one bar per monitor, clickable panels and a system tray.

**Status: beta** · Part of the [NIRUX](https://github.com/nirucon/nirux) suite · [MIT License](LICENSE)

![NIRUBAR](docs/screenshots/main.png)

## About

NIRUBAR is the bar of NIRUX. It runs as its own process next to NIRUWM, draws
only when a value changes, reserves screen space with an X11 strut and reads
system state directly from `/sys` where it can. It needs no extra daemon and no
NetworkManager.

It shares its configuration, theme and font with NIRUWM, so there is one file
to edit and no duplicated palette. Panels never become a second settings app:
where a real control view exists, the panel hands over to NIRU Launcher.

## Features

- One bar per monitor with monitor-local workspace cells and its own clock,
  all drawn by one process (`--all-monitors`) that follows monitor changes.
- A workspace holding a window that asked for attention (NIRUWM 0.19
  urgency) is painted in the theme's attention colour.
- Font-aware layout and semantic theme colours from the active NIRUX theme,
  with the ten built-in palettes when NIRUX is not installed.
- Panels with measured hitboxes (a module is clickable across its whole cell),
  Escape/click-outside dismissal and a timeout.
- XEmbed and D-Bus StatusNotifierItem trays with real icons and menus, on the
  primary monitor. The bar is its own `org.kde.StatusNotifierWatcher`, served
  on a separate connection and thread, so an application that hangs or is
  killed delays only its own icon.
- Narrow-width overflow: low-priority modules collapse into a clickable `+N`.
- Event-driven media (MPRIS via `playerctl --follow`), volume, microphone and
  privacy dot (one shared `pw-dump --monitor` for all bars), drives and
  headset batteries (D-Bus signals) and displays (RandR events), with bounded
  polling fallbacks where a provider is missing.
- Bounded, cached provider queries for package updates and weather.
- Read-only calendar events (ICS feeds such as Google Calendar's secret iCal
  address) in the clock's calendar: day markers, an agenda and click-to-open,
  and a reminder notification before each timed event.
- Optional transparency through the compositor and HiDPI scaling from `Xft.dpi`.
- Panels in one pattern: status lines, quick choices, devices, then More…
  to the launcher view. Sliders for volume, microphone and brightness, a live
  microphone level meter, and 1 h, 6 h and 24 h graphs of CPU, temperature,
  memory, network and battery from a small on-disk history.
- Contextual modules (headset, drives, recording, dictation, media) that show
  only while relevant, and the quiet and strict bars of NIRUWM's desktop modes.

## Requirements

- Debian, Arch or Void Linux (glibc), x86_64, with X11.
- NIRUWM for the workspace cells and dock behaviour (the bar can also run on
  its own).
- Optional providers per module: `playerctl` (media), PipeWire's `pw-dump`
  (volume, microphone, privacy; `pactl`, `wpctl` or `amixer` without it), BlueZ (Bluetooth), `power-profiles-daemon`
  (power profiles), `tailscale` (Tailscale), `picom` (transparency).
- Nirufont (installed by NIRUX) for text and icons: the bar uses Nirufont
  Mono and its icons by default. Without it the bar falls back per glyph to
  JetBrains Mono / a Nerd Font or Font Awesome 4 glyph, then to plain words;
  set `icons = false` for plain ASCII labels.
- Building from source: a Rust toolchain (`cargo`).

## Installation

### With NIRUX

NIRUBAR is a core component. `nirux install` installs it with the rest of the
suite and `nirux update` keeps it current. See the
[NIRUX README](https://github.com/nirucon/nirux#installation).

### Standalone

```sh
git clone https://github.com/nirucon/nirubar
cd nirubar
./install.sh
```

`install.sh` builds the release binary with `cargo build --release --locked`
and installs it into `~/.local/bin` (override with `NIRUBAR_PREFIX`). Existing
configuration is preserved. On a NIRUX system use `nirux update` instead.

## Usage

NIRUWM starts one bar process at login (`nirubar --all-monitors`), with a bar
window on every monitor; an older NIRUWM starts one process per monitor with
`--monitor X,Y,W,H,NAME`, which still works. The `--all-monitors` process
follows RandR and NIRUWM's monitor list as they change: a monitor that is
plugged in gets a bar, one that leaves takes its bar with it, and a bar whose
screen changed size or was replaced (a laptop panel switched off for a wider
external screen) is laid out and drawn again across its new width, without a
restart. Mouse conventions are the same in every module:

- **Left click** opens the module's panel: what it shows, and under it the
  things you can do (mute, a volume level, an output, a power profile, a
  Bluetooth device, clear notifications, check for updates…). Click a row, or
  choose one with Up/Down and Return; the row under the pointer is marked.
  Rows that change a state show the panel again with the new state.
- **Right click** and **scroll** perform the quick actions (play/pause, mute,
  volume, next profile). Scrolling the volume never goes past 100 % and
  unmutes on the way up; fast wheel clicks are added up, never dropped.
- **Scroll over the workspaces** moves to the next or previous one; a
  **right click** on them chooses which workspaces are shown and their style.
- **Middle click** opens the keyboard-first detail view where one exists; on
  a tray icon it is the icon's secondary action.
- One panel is open at a time; Escape or a click elsewhere closes it.

### Modules

Add, remove or reorder modules in `[bar] modules`:

| Module | Shows |
|---|---|
| `workspaces` | Ten workspace cells with active/occupied/urgent state; click to switch |
| `media` | Playing title with a progress hairline; right-click play/pause, scroll previous/next |
| `volume` | Output level or mute; scroll to change, right-click mute, middle-click microphone mute; the panel mutes, sets 25/50/75/100 %, switches the output and opens a mixer |
| `microphone` | Input mute and gain; right-click mute, scroll gain, middle-click source selector; the panel mutes, sets 25/50/75/100 %, switches the input and tests the microphone (3 s recorded and played back) |
| `brightness` | Backlight percentage on the eye's scale (as niructl shows it, including NIRUWM's software dim below the backlight floor); the panel has a slider per display (built-in or DDC monitors from `niructl brightness list`), 10/25/50/75/100 % for all displays, and night light on/off and 4500/3500/2700 K. Without a backlight it shows only when night light is available |
| `display` | This bar's screen position; the panel picks laptop screen only, external only, mirror, extend or a saved profile |
| `tailscale` | Tailscale peers, only when Tailscale is installed; the panel connects or disconnects, chooses the exit node, copies this machine's IP and lists every peer with when it was last seen |
| `network` | Wired link (`!` = link up without a default route) |
| `wifi` | Wi-Fi radio and connection; click opens the Wi-Fi selector, right-click the panel: Wi-Fi on/off and the networks nearby (signal, lock, current marked) to connect to |
| `bluetooth` | On by default, hidden on a computer without Bluetooth. A mark for off, on and connected (the device's name and battery, in the accent colour); right-click power; the panel turns it on or off, connects or disconnects paired devices and pairs a new one (`nirulauncher --bluetooth-pair`). Follows BlueZ's signals, no polling |
| `powerprofile` | Active power profile; right-click next profile; the panel sets any profile or Automatic |
| `battery` | Aggregated battery charge and state, red at 15 % or less while discharging, with one notice at 15 % and at 7 %; the panel adds battery health, charge cycles and a 24 h charge graph |
| `powerhog` | Hidden normally. On battery, a red icon (no name) once one process has averaged at least 80 % of a core or 2000 wake-ups a second over two minutes; it leaves under 50 % (hysteresis). A browser's normal load never lights it. A click lists the costliest programs with System monitor and Power profile. On AC nothing is sampled. `[bar.powerhog]`: `cpu_percent`, `wakeups`, `window_seconds`, `clear_percent`, `min_shown_seconds`, `interval_seconds`, `ignore` |
| `updates` | Available package upgrades (`apt`, `pacman` or `xbps`); the panel checks now or upgrades in a terminal |
| `niruxupdate` | A newer NIRUX release, or one that needs a new login; the panel lists what's new and offers Update now, Update every night (turns on nightly updates) and Update and shut down |
| `restart` | Programs still running from an older NIRUX version after an update; hidden when none. Left click runs `nirux stale restart`, right click lists which restart automatically and which to reopen, with Restart them now and What's new |
| `pulse` | CPU and memory, in the accent from 80 °C and red from 90 °C; click for the CPU temperature, a one-minute graph and a system monitor |
| `uptime`, `sun`, `weather` | Uptime, sunrise/sunset, cached weather (icon and temperature) with an eight-hour rain timeline; the weather panel switches between `[weather] places` |
| `tabs` | The windows of a monocle or deck workspace as a tab row where the title goes; click focuses, middle click closes, scroll moves between tabs (NIRUWM 0.43) |
| `layout` | Current NIRUWM layout; click for the quick list of layouts (and Scroll's column widths), scroll for next/previous, right click for NIRULAYOUT |
| `mode` | The mode picker: an icon for the active mode; click to choose normal, focus (with minutes), meeting, present, studio or game |
| `tasks`, `agent` | NIRU/OpenCode task status; OpenCode prompt entry |
| `scratchpad` | NIRUWM scratchpads; click a row to show or hide one |
| `dictation` | NIRUDICTATE recording/transcribing mark; the panel stops, cancels or starts, copies the last text and opens the history |
| `vault` | NIRUVAULT, the sync of DAW projects and sample libraries through a home server: a sync icon when everything is in sync, an arrow up or down in the accent colour while sending or fetching (the transfer is the progress line), red while a conflict, an error or a held folder waits, a struck cloud while the server is away, a pause mark when paused. The panel says when it last synced and lists the projects that need a look first (conflicts, transfers, newer versions, projects open on another computer; at most eight), with a row per conflict that opens NIRUVAULT on it, Sync now, Pause or Resume and Open NIRUVAULT. Middle click syncs now. Hidden without NIRUVAULT or while it is off. Reads the agent's `$XDG_RUNTIME_DIR/niruvault/bar.json` through the file watch, no polling |
| `privacy` | A dot while an app uses the microphone, a camera or NIRUCLIP records the screen, or someone views this machine through NIRUREMOTE; click lists the apps and viewers, with Disconnect per viewer |
| `remote` | NIRUREMOTE sessions this machine views: a mark and the count, coloured by link health; the panel shows round trip, fps, bit rate and codec, and disconnects. Hidden without a session |
| `recording` | NIRUCLIP recording timer; right-click stop and save; the panel stops, pauses or resumes, recovers and opens the last recording |
| `share`, `nirusec` | NIRUSHARE inbox entry; NIRUSEC state mark |
| `awake` | Hidden unless something keeps the screen awake (the screensaver, lock and display-off wait): a program's request such as a browser's video wake lock, studio mode or presenting, or `niructl idle on`. Then an eye; the panel says who and why, and has rows to ignore one program's request until that program ends it (`niructl idle ignore COOKIE`), turn keep awake off, or turn studio mode off. Reads NIRUIDLE's `_NIRUIDLE_HOLDERS` (NIRUWM 0.57 and later) |
| `buffer` | Hidden unless studio mode forces the audio buffer (NIRUWM 0.59 and later). Then `REC 128` or `PLAY 256`: the size and which of studio mode's two sizes it is, red while a recording holds it. The panel says who decides it (NIRUDAW while it records, a hold by hand for REAPER, studio mode's own setting), the two sizes and the xrun count, and switches the size (`niructl studio buffer toggle`) or gives it back to studio mode (`release`); a middle click switches too |
| `xruns` | Hidden unless studio mode saw repeated audio dropouts (NIRUWM's `_NIRUWM_XRUNS`, NIRUWM 0.57 and later). Then a red warning sign; the panel shows the count (`Audio dropouts: 4 xruns in 30 s`), the buffer in use and advice, and *Dismiss* (`niructl studio xruns dismiss`). Later bursts update it; it goes when dismissed or when studio mode ends |
| `dnd`, `notifications` | Do Not Disturb toggle; right click for the panel (30 min, 1 h, until tomorrow morning, until turned off, calls and reminders only, off, Quick Settings); notification history, with the notification centre, Clear all and Do Not Disturb in the panel (a right click on `notifications` or a middle click on `dnd` opens the centre) |
| `disk` | Red disk mark and percentage, only while `/` or your home is at least `disk_warn` (90) percent full; the panel lists the biggest folders in your home and cleans up with `nirux clean` after a Confirm |
| `drives` | USB sticks, SD cards and external disks, only while one is attached; middle-click opens, right-click ejects all safely; the panel opens or ejects each drive |
| `timer` | Focus and egg timer; the panel starts 5, 15, 25, 45 or 60 minutes, pauses, adds or takes minutes and resets; type minutes in it and press Return, Space pauses. On the bar: scroll sets minutes, right-click start/pause, middle-click reset. A notice and the `timer-done` sound at the end |
| `headset` | Battery of connected Bluetooth devices (headsets, mice); red and one notice at 15 % or less; the panel plays sound on the headset or the speakers |
| `quicksettings` | Gear that opens Quick Settings (volume, Wi-Fi, Bluetooth, displays, power, theme, DND, idle, lock) |
| `clock` | Date and time; click for a Monday-first calendar with ISO week numbers and, when configured, calendar events, a quick note and a 5/10/25 minute timer |

The full module and panel reference is in
[docs/CONFIGURATION.md](docs/CONFIGURATION.md).

### Commands

```sh
nirubar --check-config   # validate the [bar] settings
nirubar --reset-config   # only [bar] back to the defaults (NIRUWM's template with comments), then reload; undo with niructl config undo
nirubar --version
nirubar --modules                    # the modules on the bar, in order
nirubar --modules all                # every module: name, on/off, what it shows
nirubar --modules add pulse 3        # add a module (last, or at a position)
nirubar --modules remove pulse       # also: toggle NAME
nirubar --modules move clock up      # up, down, first, last or a position
nirubar --modules default            # the NIRUX list again, followed by updates
nirubar --settings                   # position, title, icons, date, time, tray, popups
nirubar --set position bottom        # change one of them
nirubar --timer start                # also status, pause, toggle, reset, set MINUTES
nirubar --drives eject               # also list, open
nirubar --workspaces show next       # all, occupied, active, none, next, prev
nirubar --workspaces style retro     # numbers, retro, icons, words, roman, next, prev
niructl restart-bar      # restart all bars
niructl bar top|bottom|hide|show|toggle
```

`--modules` and `--set` edit `[bar]` in the shared file and keep its comments
and every other key; the whole file must still load before it is replaced, and
the session reloads at once (`niructl config undo` goes back). A list arranged
this way is your own: `follow_default_modules` becomes `false`, so `nirux
update` keeps it. NIRULAUNCHER's Bar view (`nirulauncher --bar`, also under
NIRUX Settings) does the same with the keyboard.

### Workspaces: which and how

Two settings decide the workspaces module, one for every screen (each screen
keeps its own workspaces):

- **show**: `all` (default), `occupied` (workspaces with windows and the
  active one, even when it is empty), `active` (only the active one) or
  `none` (the module is hidden). **Super+Alt+W** cycles them.
- **style**: `numbers` (default, the labels as before), `retro` (block
  digits in the chrome of the NIRUX logo: polished metal over the theme's
  accent; the active workspace lights up and grows in 150 ms while the one
  before fades down), `icons` (Nirufont icons: web, AI, terminal, a video
  call for meetings, a calendar for the work mail and calendar, mail, chat,
  files), `words` (w, ai1, ai2, ai3, term, twrk, mwrk, mail, chat, fm) or
  `roman` (I to X). **Super+Alt+Shift+W** cycles them.

Each change shows a short OSD (NIRUNOTIFY) and is kept in
`~/.local/state/nirubar/workspaces.toml` across restarts and logins.
`[bar.workspaces]` sets the defaults (see config.example.toml), and once it
says something else, it wins again. `niructl bar workspaces show|style VALUE`
and the right click menu choose directly; NIRUSETTINGS edits the defaults and
the icon and word lists.

A workspace whose window asks for attention is always shown and marked, in
every style; with `none` it leaves a small mark that leads to it. Desktop
modes (strict focus and the others) hide the workspaces as before, whatever
these say. Clicks and the wheel work in every style. The retro transition
redraws only while it runs (about ten frames) and adds no timer at rest.

## Configuration

Bar settings live in the `[bar]` table of the shared NIRUWM file,
`~/.config/niruwm/config.toml`; colours and font come from the shared theme.
Start from [config.example.toml](config.example.toml).

```toml
theme = "niru-noir"
font_size = 15.0
weather_latitude = 59.33     # for the sun module
weather_longitude = 18.07

[bar]
position = "top"             # or "bottom"; popups then open above
modules = ["workspaces", "media", "volume", "network", "wifi", "battery", "quicksettings", "clock"]
workspace_layout = 1         # 1 numbers (default), 2 icons, 3 text
icons = true
popups = true
popup_timeout_seconds = 4    # quick panels; 0 keeps them open until dismissed
tray = true
transparent = true           # see-through through the compositor
opacity = 94                 # 1-100
```

Other useful keys: `show_title`, `title_max`, `cell_width`, `separator`,
`date_format`, `time_format`, `media_width`, `update_check_minutes`,
`graph_width`, `microphone_visibility` (`always` or `muted`),
`follow_default_modules` (NIRUX keeps the default module list; `false` keeps
yours), `disk_warn` (1-99, default 90: when the `disk` module appears),
`presenting_hide` (modules hidden while `niructl present on` is active, such as
media titles, notifications and updates; see
[Hidden while presenting](docs/CONFIGURATION.md#hidden-while-presenting)), and
`battery`/`network`/`wifi` switches. `quiet_hide` lists what a quiet desktop mode
hides, `[bar.contextual]` chooses which modules show only while relevant, and
`[bar.history]` turns the graphs' history off or shortens it; see
[Quiet and strict bars](docs/CONFIGURATION.md#quiet-and-strict-bars),
[Contextual modules](docs/CONFIGURATION.md#contextual-modules) and
[History graphs](docs/CONFIGURATION.md#history-graphs). Set `NIRU_UI_SCALE` (0.75 to 2.5) to
override HiDPI detection.

Panels close on a click on the same module, a click elsewhere or Escape.
Quick-glance panels (volume, network, battery, media, ...) also close after
`popup_timeout_seconds`. Reading panels stay open until you dismiss them:
the clock's calendar, `weather` (rain timeline), `tasks`, `pulse` (the load
graph) and `notifications` (history). Give any panel its own timeout in
NIRUBAR's own file, `~/.config/nirubar/config.toml` (not the shared NIRUWM
file), using the names from `[bar] modules`, `calendar` for the clock's panel,
`tray` for tray menus and `overflow` for the `+N` list:

```toml
[popup_timeout]
calendar = 0   # until dismissed (already the default)
volume = 2
weather = 20
```

An override wins over the reading-panel default, which wins over
`popup_timeout_seconds`. See [Panels](docs/CONFIGURATION.md#display-and-panels).

Weather is opt-in: add `weather` to `modules` and create
`~/.config/nirubar/config.toml` from [weather.example.toml](weather.example.toml).

Calendar events are opt-in too: put ICS feed URLs in
`~/.config/nirubar/calendars.toml` (mode 0600, see
[calendars.example.toml](calendars.example.toml)). The clock popup then marks
days with events, lists today and the next `days_ahead` days, and opens the
calendar's page for a clicked day or event in the configured `browser`.
Timed events get a reminder notification with the `reminder` sound 10 minutes before they start
(`remind_minutes` in `calendars.toml`, per calendar or for all, 0 is off). See
[Calendar events](docs/CONFIGURATION.md#calendar-events). Changes to
`calendars.toml` take effect within a few seconds on their own, and at once
with `niructl reload` or `Super+R`; a new or changed calendar is fetched
straight away.

After editing, press `Super+R` or run `niructl reload`.

## Files and paths

| Path | Purpose |
|---|---|
| `~/.config/niruwm/config.toml` | Shared configuration, `[bar]` table |
| `~/.config/nirubar/config.toml` | Optional weather, `[calendar]` and `[popup_timeout]` settings |
| `~/.config/nirubar/calendars.toml` | Calendar feed URLs (secret, mode 0600) |
| `~/.cache/nirubar/calendar/` | Parsed calendar events for offline use (mode 0600) |
| `~/.local/state/nirubar/reminders.json` | Calendar reminders already sent, as hashes (mode 0600) |
| `~/.local/state/niruwm/config-history/` | Earlier versions, one per load and before each reset (shared with NIRUWM) |
| `~/.cache/nirubar/updates` | Cached package-update result |
| `~/.local/state/nirux/power/YYYY-MM-DD.tsv` | Day totals per program name (CPU seconds, wake-ups, seconds sampled) while `powerhog` samples on battery, for `nirux report week`; kept 15 days |
| `~/.local/bin/nirubar` | Program |

## Troubleshooting

- **Icons show as boxes.** No installed font has the icon. Install Nirufont
  (`nirux doctor` checks it), or a Nerd Font for the old glyphs, or set
  `icons = false`. A `font_path` font without the icons still gets them from
  Nirufont Icons when Nirufont is installed.
- **The bar is not transparent.** Transparency needs a compositor (picom);
  without one the bar stays opaque.
- **A module is missing.** Modules without a provider hide themselves
  (brightness without a backlight, battery on a desktop, Bluetooth without an
  adapter). Unknown module names are reported on stderr.
- **A setting has no effect.** Run `nirubar --check-config`.
- **The bar runs an old version after an update.** `niructl restart-bar`
  restarts it; a new NIRUWM still needs a new login.
- **A tray icon is missing or stale.** Since 0.34.3 a tray item that stops
  answering can no longer freeze the tray: every call to an item gives up
  after two seconds, and an item is dropped as soon as its program leaves the
  bus. `busctl --user get-property org.kde.StatusNotifierWatcher
  /StatusNotifierWatcher org.kde.StatusNotifierWatcher
  RegisteredStatusNotifierItems` lists what the bar knows; it should answer at
  once.

## Uninstall

With NIRUX, use `nirux uninstall`. A standalone install is one file:

```sh
rm ~/.local/bin/nirubar
```

## Performance

NIRUWM starts one bar process for every monitor (since 0.37.0): one set of
data sources and one D-Bus runtime thread however many monitors there are.
Since 0.32.0 an idle bar runs no helper process on a timer:

- Volume, microphone and the privacy dot read one `pw-dump --monitor` stream
  (default sink and source from the `default` metadata, volume and mute from
  the node `Props`, with `wpctl`'s rounding). The bars on a display elect one
  of them through an X selection to run it and publish the snapshot in a root
  property; the others read that property, and take over when the leader
  exits. Without `pw-dump` the old providers are used (`pactl subscribe`,
  `wpctl`, `amixer`, `niructl audio mic-status`).
- Tailscale asks tailscaled's LocalAPI socket instead of running
  `tailscale version` and `tailscale status --json` every five seconds.
- Notification count and history use the NIRUNOTIFY control socket (the
  history only when the panel opens).
- Displays follow RandR events instead of `xrandr --current` every 5 s.
- Drives and headset batteries are read when UDisks2 or BlueZ signal a change.
- Wi-Fi runs `iw` only when the interface state changes (or every 30 s) and
  takes the signal from `/proc/net/wireless` in between.
- The `nirux stale` check (half a second of CPU) and the activation check
  (a scan of `/proc`) no longer run every two minutes or every second: they
  wait for a NIRUX generation to change.

Measured on othala (two 2560x1440 monitors, the full NIRUX module list, a
private Xvfb, the real PipeWire session), CPU of both bars together:

| | 0.31.0 | 0.32.0 |
| --- | --- | --- |
| Idle CPU, two bars | 5.9 to 10.8 % of a core | 0.57 % |
| Helper processes per minute | about 150 (`niructl`, `wpctl`, `tailscale`, `xrandr`) | none |
| `pw-dump` processes | one per bar | one per display |
| RSS per bar | 9.4 MB | 9.0 to 9.4 MB |

Since 0.40.0 the `tabs`, `layout` and `mode` modules follow NIRUWM's
`niructl subscribe` event stream (one blocked reader thread, no timer).
Idle over 30 s under NIRUWM 0.43 in a private Xvfb on othala, a monocle
workspace with a tab row, same five modules:

| | 0.39.2 | 0.40.0 |
| --- | --- | --- |
| Context switches, all bar threads | 0 | 0 |
| CPU ticks | 0 | 0 |
| RSS of the bar | 6.1 MB | 6.5 MB |
| `niructl subscribe` child | none | 0 wake-ups, 4.7 MB RSS |

`tests/subscribe.sh PATH/TO/nirubar` checks the stream end to end with a fake
`niructl`: tabs, clicks, the layout and mode panels, reconnecting, and an older
NIRUWM without `subscribe`. `tests/niruwm-e2e.sh PATH/TO/nirubar NIRUWM_DIR`
runs the same against a real NIRUWM 0.43 build, `niructl restart-wm` included.

`tests/xvfb.sh PATH/TO/nirubar` checks this end to end with a fake `pw-dump`:
two bars, one reader, volume, mute and default-device events on both, the
hand-over, and two idle bars using at most 10 ticks in 10 seconds.

## Building from source

```sh
cargo build --release --locked
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
sh tests/config-agreement.sh
```

## Status, disclaimer and how it's made

**Status: beta.** NIRUBAR is on every screen I use, every day; new modules
arrive often and some of them are still rough.

NIRUX and every niru* project are made by me, Nicklas Rudolfsson
([@nirucon](https://github.com/nirucon)), for me. They are tailored to my own
needs, preferences and workflows, on my own machines. If they fit yours too,
that's a nice bonus.

- **Free and open source.** Anyone is free to use, study, change and share
  it under the [MIT License](LICENSE).
- **No guarantees.** There is no warranty of any kind. Use it at your own
  risk, read what you install and keep backups of anything that matters.
- **How it's made.** Some of these projects I built from scratch by hand. In
  more recent releases I have used Claude, Anthropic's AI, to do much of the
  heavy lifting under my direction: I decide what to build and how it should
  behave, and I test it on my own machines. It saves me a lot of time, and
  the result is quite OK.
- **Alpha, beta, dev, and maybe forever.** Most things here are alpha, beta
  or dev, and may stay that way. Maybe one day there will be a real stable
  release, but given how fast development moves, and how I am as a person,
  maybe never :)

| Label | Meaning |
|---|---|
| dev | Under active construction; may not build, install or work yet. |
| alpha | Works on my machines, but incomplete or rough; expect breaking changes. |
| beta | In daily use on my machines and mostly complete; rough edges remain. |

## License

MIT License, see [LICENSE](LICENSE). Copyright (c) 2026 Nicklas Rudolfsson.
