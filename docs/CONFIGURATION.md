# Configuration

NIRUBAR shares theme, font and layout settings with NIRUWM in
`~/.config/niruwm/config.toml`. Weather, calendar and per-panel timeout
options have their own optional file: `~/.config/nirubar/config.toml`. Calendar feed URLs live in
`~/.config/nirubar/calendars.toml`.

## Modules

| Module | Shows |
|---|---|
| `tabs` | The tab row: while the workspace a screen shows is monocle or deck, its windows as tabs where the window title goes. The focused tab sits on the active workspace colour with an accent line; titles are cut with an ellipsis to fit; a window without a title shows its class. Left click focuses (`niructl window focus ID`), middle click closes (`niructl window close ID`), the wheel moves between tabs. Hidden when the list is empty, and without NIRUWM 0.43's `niructl subscribe`. Remove `tabs` from `modules` to turn it off; it is on by default. Its position in the list does not matter |
| `workspaces` | Ten workspace cells; click to switch. A small accent marker shows occupied non-active workspaces. A cell with a window that asked for attention is filled with the theme's attention colour (see below); NIRUWM 0.19 lists those windows in `_NIRUWM_URGENT`, and each bar marks only its own screen's cells |
| `network` | Wired link; `!` means link up without a default route. Wireless appears here only with `wifi = false`; click for interface, route and address |
| `wifi` | Wi-Fi radio and connection; `!` means radio off or not connected; click to open the Wi-Fi selector |
| `battery` | Aggregated battery packs; panel shows charge, state and remaining time when available, then `health: N% of design capacity` (`energy_full`/`energy_full_design`, or the `charge_*` pair; hidden without a design value), `cycles: N` (when the driver reports more than 0) and `last 24 h:` with one block character per hour from the charge history. NIRUBAR samples the charge every 10 minutes into `$XDG_STATE_HOME/nirubar/battery-history` (48 hours kept); an hour without samples is blank |
| `volume` | Output level or mute of the default sink, from the shared PipeWire reader (events, no polling; `pactl subscribe`, `wpctl` or `amixer` without PipeWire); click for info, scroll to change, right-click mute, middle-click microphone mute |
| `microphone` | Input mute and gain; right-click mute, scroll gain, middle-click source selector |
| `scratchpad` | NIRUWM scratchpads: a terminal mark (nf-fa-terminal, plain `>_`) while at least one exists, the mark and a count for several, accent while one is shown, nothing otherwise. Click: panel with key, slot, title and state per scratchpad; a row shows or hides it. Right-click: the default scratchpad. Reads the `_NIRUWM_SCRATCHPADS` root property (NIRUWM 0.17.4) only when it changes. A scratchpad that asked for attention turns the mark into the alert colour with a `!` (and its row starts with `!`); without this module a line in the attention colour under the workspace cells says the same |
| `dictation` | NIRUDICTATE: a red `●` while recording, an accent `…` while transcribing, followed by `AI` while the dictation goes to the opencode agent (NIRUDICTATE 0.2 agent mode, Shift+Alt+Space), nothing when idle or not installed; right-click stops and inserts (or sends), middle-click opens its settings. Reads `$XDG_RUNTIME_DIR/nirudictate/state.json` only when it changed and repaints at once on the `_NIRUDICTATE_STATE` root property |
| `privacy` | Privacy dot, hidden while nothing is in use. A `●` in the warning colour while an app records from a microphone, a camera is in use or NIRUCLIP records the screen; a click lists the apps. Microphone: running PipeWire capture streams linked to an audio source, from one `pw-dump --monitor` child (event driven, no polling); captures of a sink monitor (CAVA, visualisers, the lock screen bars) and peak meters are not counted, and NIRUDICTATE recording counts. Camera: running PipeWire camera nodes plus processes of your user that hold `/dev/video*` open, rescanned only when inotify reports an open or close. Screen recording: NIRUCLIP only, because X11 cannot tell when another program captures the screen. Without PipeWire's `pw-dump` the microphone part is unknown and the panel says so. While someone views this machine through NIRUREMOTE the dot shows too, and the panel names who views what (`niruremote host sessions --json`, read only when NIRUREMOTE's runtime folder changes) with a Disconnect row per session (`niruremote host disconnect ID`) |
| `recording` | NIRUCLIP indicator: `● rec MM:SS` while recording, `○ paused MM:SS` while paused (recorded time, pauses excluded), with `· cam off` (camera privacy image or switch) or `· cam !` (frozen picture, no frames, camera busy) when NIRUCLIP 0.4+ reports a camera problem; the popup names it; right-click stop and save, middle-click capture panel |
| `brightness` | Backlight percentage; hidden without a readable backlight |
| `media` | Playing title; right-click play/pause, scroll previous/next, middle-click next player |
| `powerprofile` | Active power profile; right-click next profile, middle-click launcher selector |
| `layout` | Current NIRUWM layout: one icon and its name (`layout_icon = "per-layout"` uses each layout's icon from `niructl layouts --json`); Scroll adds its column width (`scroll 1/2`), and a NIRUWM binding mode is shown after it, as `tile [resize]`. Left click: the quick list, one row per layout (icon, label, key; the current one marked) and, while Scroll is on, the column widths 1/3, 1/2, 2/3 and full and one or two columns. Scroll wheel: next or previous layout (`niructl layout next`/`prev`). Right click: NIRULAYOUT, or the quick list when it is not installed. With NIRUWM 0.43 it follows the `niructl subscribe` event stream; an older NIRUWM keeps the root properties and the fixed list |
| `bluetooth` | Adapter/device state; right-click power, middle-click device selector |
| `updates` | Available package updates; click for details and command |
| `pulse` | CPU and memory; click for a graph of the last minute |
| `uptime` | Uptime; panel also shows memory use and fullest filesystem |
| `rootname` | Off by default. The root window name a status script sets with `xsetroot -name`, at most 120 characters |
| `sun` | Sunrise and sunset for the configured coordinates |
| `weather` | An icon for the sky (sun, moon, cloud, rain, snow, storm) and the temperature; the panel shows the place, conditions and an eight-hour rain timeline |
| `clock` | Date and time |
| `display` | This bar's screen position (from RandR events, no `xrandr` polling) (`Left`, `Center`, `Right`, `Top`, `Bottom`, diagonals or `Mirror`); click for outputs, Return/Open controls for display profiles |
| `remote` | NIRUREMOTE sessions this machine views (client side). Hidden while there is none and when NIRUREMOTE is not installed. Otherwise a screen mark and the count, in the accent colour while every link is good, the normal colour while one is fair (100 ms or more, 1 % loss or under 20 fps) and the warning colour while one is poor (250 ms, 5 % loss or under 8 fps). The panel lists each session (target, kind, round trip, frame rate, bit rate, codec) with a Disconnect row each; Open controls opens `nirulauncher --remote`. Event driven: one `niruremote sessions --watch --json` child per bar that prints nothing while there is no session; it runs only while `niruremote` is on `PATH` (inotify on the `PATH` folders notices an install) and is restarted with a backoff of 1 to 60 s if it ends |
| `tailscale` | Tailscale peers from tailscaled's LocalAPI socket every 5 seconds (no process; the `tailscale` CLI only without the socket); shown only when Tailscale is installed. Click for peer state, Open controls opens `nirulauncher --tailscale` |
| `mode` | The mode picker: one icon for the active mode (normal, focus, meeting, present, studio, game), in the accent colour while a mode other than normal is on, with the minutes left of a timed mode. `mode_visibility = "active"` hides it while the mode is normal. Click: a panel from `niructl mode list --json` with every mode (icon, label, description), the active one marked with its source, for example `auto (REAPER)`, 25, 50 and 90 minute rows for modes that take minutes, and Back to normal. Follows the `mode` event of `niructl subscribe` (NIRUWM 0.43); with an older NIRUWM it shows the work mode and studio mode as before |
| `tasks` | Running or waiting NIRU/OpenCode tasks from `niructl task list`; click for recent states, Open controls opens NIRU Actions |
| `agent` | OpenCode entry; click to type a short prompt and start OpenCode in a centred floating terminal |
| `awake` | Hidden unless something holds NIRUIDLE's idle ladder; then an eye. The panel lists each holder: a program's `org.freedesktop.ScreenSaver` request (`Helium: Video Wake Lock`), studio mode or presenting (`_NIRU_IDLE_INHIBIT`), keep awake (`niructl idle on`, with the minutes left), and requests ignored before. Rows: *Ignore APP: REASON* runs `niructl idle ignore COOKIE` (that one request stops counting until the program ends it; the program's next request counts again), *Turn keep awake off* (`niructl idle off`), *Turn studio mode off* (`niructl studio off`). Read from the root property `_NIRUIDLE_HOLDERS` when it changes (NIRUWM 0.57 and later; hidden with an older NIRUIDLE) |
| `buffer` | Hidden unless studio mode is on and forces PipeWire's buffer (NIRUWM 0.59 and later). Then the size and which of studio mode's two sizes it is: `REC 128` (the record size, `[studio] pipewire_quantum`), `PLAY 256` (the play size, `pipewire_quantum_play`), `BUF 512` (another size), in red while a recording holds it. Panel: `Studio buffer`, the size (`128 frames (2.7 ms at 48 kHz)`), who decides it (NIRUDAW while it records or asks for its play size, a hold by hand for REAPER and other DAWs that cannot ask, or studio mode's own setting), the two sizes and the xrun count of studio mode's warning. Rows: *Switch to the play size* or *record size* (`niructl studio buffer toggle`) and, when a program or you chose it, *Give it back to studio mode* (`niructl studio buffer release`). A middle click switches the size. Read from the root properties `_NIRUWM_STUDIO`, `_NIRUWM_STUDIO_SAVED` and `_NIRUWM_XRUNS` when they change: no polling |
| `xruns` | Hidden unless NIRUWM's session daemon saw more than `[studio] xrun_limit` xruns within `xrun_window_seconds` while studio mode is on; then a red warning sign. Panel: the title `Audio dropouts: N xruns in 30 s`, then the driver's buffer (`DRIVER runs a buffer of 256 frames at 48000 Hz (5.3 ms).`) and advice, and a *Dismiss* row (`niructl studio xruns dismiss`). Later bursts update the same warning; it goes when dismissed or when studio mode ends. Read from the root property `_NIRUWM_XRUNS` when it changes (NIRUWM 0.57 and later) |
| `dnd` | Bell or slashed bell; left click toggles DND, middle click opens the notification centre (`nirunotify --center`), right click opens Quick Settings |
| `notifications` | NIRUNOTIFY history count, read on its control socket; click for recent notifications (read when the panel opens), right click for the notification centre |
| `disk` | Hidden until `/` or `$HOME` (listed once when they share a filesystem) is at least `disk_warn` percent used, measured like `df` every 60 seconds off the drawing thread. Then a disk mark and the fullest percentage in the warning colour, e.g. `93%`. The panel lists used, free and total space per filesystem; a click on it (or Return) opens your `terminal` running `nirux clean`, which shows what can be freed and asks once |
| `drives` | Removable drives (USB sticks, SD cards, external disks) from UDisks2, read with one D-Bus call when UDisks2 signals a change; hidden while none is attached. One drive shows its label, several a count. The panel lists label, size, mount point and free space. Middle click (or Return in the panel) mounts the first drive if needed and opens it with `xdg-open`; right click ejects all of them safely: unmounted (which waits for writing to finish), then powered off, with a notification "LABEL can be removed" or why not (for example a file still open). A drive with a filesystem in `/etc/fstab` or `/etc/crypttab`, or mounted outside `/media`, is the system's and never listed. Also `nirubar --drives list\|open\|eject` |
| `timer` | Focus and egg timer. Idle it is an hourglass; scroll sets the length (1-minute steps below 5, 5 up to 60, 15 above, at most 180), shown for a moment; right click starts, pauses and resumes; middle click resets. Running it shows the time left, e.g. `24:13`, repainted once a second only while it runs. At the end: a notification that stays and NIRUX's `timer-done` sound (see Sounds below). Scroll while it runs adds or takes a minute. Every bar shows the same timer, and it survives a bar restart (state in `$XDG_RUNTIME_DIR`). Settings in `[timer]`, see below. Also `nirubar --timer status\|start\|pause\|toggle\|reset\|set MINUTES` for key bindings |
| `headset` | Battery of connected Bluetooth devices from BlueZ (`org.bluez.Battery1`, read when BlueZ signals a change); hidden when no connected device reports one. Shows the lowest, e.g. `64%`; at 15 % or less it turns red and one notification is shown per device until it is charged above 20 %. The panel lists every device; middle click opens the Bluetooth devices. The `bluetooth` panel also shows each device's battery |
| `quicksettings` | Gear entry that opens Quick Settings in the launcher |
| `share` | NIRUSHARE entry; opens the inbox with `nirulauncher --share` |
| `nirusec` | NIRUSEC state mark from its shared cache (refreshed with `nirusec --check --if-stale 300`) |
| `niruxupdate` | A newer NIRUX release than the installed one, or an installed release that needs a new login; silent otherwise |
| `restart` | Programs that still run from an older NIRUX version after an update (a browser started before the update, NIRUWM, ...), from `nirux stale --json`. Hidden when there are none (and on a NIRUX without the command). One program shows a circular arrow and its name, e.g. `Helium`; several show the arrow and a count, in the warning colour. Asked off the drawing thread shortly after the bar starts, 3 seconds after a click, every 10 minutes while something is stale, and when a NIRUX generation (suite, browser, LocalSend, OpenCode) changes; otherwise once every half hour, so it costs nothing while idle. A left click runs `nirux stale restart`: it restarts the programs NIRUX can restart in place and shows a notice for the ones you must close and reopen. A right click opens the panel, which lists each program with "restarts automatically" or "close and reopen it"; Return or a click on the panel's footer runs the restart too |

The `updates` module uses `xbps-install -un` on Void, `pacman -Qu` on Arch and
`apt list --upgradable` on Debian. Results are cached in
`~/.cache/nirubar/updates` for `update_check_minutes`. When the bar also has
`niruxupdate`, `updates` shows only the package count, so a NIRUX release is
not announced twice.

## Timer

The `timer` module reads `[timer]` from NIRUBAR's own
`~/.config/nirubar/config.toml` (not the shared file, so NIRUWM's check never
sees it):

```toml
[timer]
minutes = 25    # the length a reset timer starts with, 1 to 180
sound = true    # the timer-done sound at the end
dnd = false     # Do Not Disturb while it runs, put back afterwards
```

`dnd = true` turns Do Not Disturb on with `niructl dnd on` when the timer
starts, but only if it was off, and turns it off again when the timer ends or
is reset. `nirubar --check-config` reports an entry it ignores.

### Sounds

A finished timer plays NIRUX's `timer-done` sound and a calendar reminder
plays `reminder` (both in the `notifications` category, on by default; turn
them off or change them with `nirux sounds`). The bar plays them with
`nirux sounds play EVENT`, so the sound settings, volume and mute apply. The
notification itself carries the standard `suppress-sound` hint, so the
notification service does not add its own notification sound: one event, one
sound. A reminder is silent while Do Not Disturb is on, like other
notifications; several reminders due at once play the sound once. Without
`nirux` the timer falls back to the freedesktop alarm sound (`pw-play` or
`paplay`), and an older NIRUX that does not know the event stays silent.

## Disk warning threshold

`disk_warn = 90` (1-99) is the percentage used at which the `disk` module
appears. Lower it to be warned earlier.

## Following the NIRUX default list

`follow_default_modules = true` (the default) lets `nirux update` set
`modules` to the NIRUX default list and order at every update, so every
machine shows the same bar. The previous list stays in the settings history
(`niructl config undo`). Set it to `false` to keep a list of your own. NIRUBAR
itself only accepts the key; it does not change anything.

## Hidden while presenting

`presenting_hide` lists the modules that disappear while NIRUWM's root
property `_NIRUWM_PRESENTING` is 1, which `niructl present on` sets (NIRUPRES
does it when a presentation starts, NIRUWM 0.28). A hidden module draws
nothing and has no click target, exactly like a module with nothing to show;
the bar keeps running, and the modules come back when presenting ends. A panel
open on a hidden module closes when presenting starts. The default:

```toml
[bar]
presenting_hide = ["media", "notifications", "agent", "share", "tailscale", "updates", "niruxupdate", "nirusec", "dictation", "tasks", "weather"]
```

`presenting_hide = []` keeps every module. The bar shows no presenting mark of
its own; the privacy dot still shows NIRUCLIP screen recording.

## Quiet and strict bars

`quiet_hide`, `[bar.contextual]` and `[bar.history]` sit in the shared
NIRUWM file and need NIRUWM 0.47 or later: an older NIRUWM refuses unknown
`[bar]` keys and would not start. Without them the defaults below apply.

A NIRUWM desktop mode can ask for a smaller bar with its `bar` field
(`niructl mode list --json`, NIRUWM 0.47): `full`, `quiet` or `strict`. The
default mode always gets the full bar.

- `quiet` hides the modules in `quiet_hide` (`tray`, `title` and `tabs` are
  accepted as names too). The default keeps what you need while working
  (workspaces, layout, mode, volume, microphone, brightness, network, battery,
  clock) and hides the rest:

  ```toml
  [bar]
  quiet_hide = ["media", "weather", "sun", "updates", "niruxupdate", "restart", "nirusec", "notifications", "tasks", "agent", "share", "pulse", "uptime", "tray"]
  ```

- `strict` shows only the clock (no workspaces, title, tray or other
  module). The clock's panel then has one choice, End strict focus, which
  runs `niructl mode default`, and a More row to the launcher's modes view.

## Contextual modules

Some modules matter only now and then. With `[bar.contextual]` (all on by
default) they show only while relevant and leave about a second after
(media: 20 seconds after it stops playing, so a short pause does not move the
bar). A module set to `false` stays on the bar with an idle icon.

```toml
[bar.contextual]
headset = true     # while a Bluetooth device reports its battery
drives = true      # while a USB stick or SD card is plugged in
recording = true   # while NIRUCLIP records (or needs attention)
dictation = true   # while NIRUDICTATE listens or transcribes
media = true       # while something plays
```

## History graphs

The bar keeps one sample a minute of CPU use, CPU temperature, memory, swap,
network traffic and battery charge, read from /proc and /sys in its own event
loop (no thread, no extra process). The rings hold `keep_hours` hours (at
most 24) and are written to `~/.local/state/nirubar/history` every 15 minutes
and at exit, so a restart keeps them. The `pulse`, `uptime`, `network` and
`battery` panels draw them as graphs with a 1 h, 6 h or 24 h range (click the
range, or Left and Right) and min, max and now labels.

Network totals count the real interfaces only. Loopback and virtual
interfaces (docker, veth, br-, virbr, vnet, tun, tap, wg, vmnet, vboxnet, zt,
lxc) are ignored. Tailscale (`tailscale0`) is listed on its own line and is
not part of the totals, since its traffic also passes the physical interface.

```toml
[bar.history]
enabled = true
keep_hours = 24
```

## Sliders and live rows

The volume, microphone and brightness panels have sliders: click or drag on
the track, scroll (2 % a step), or focus one with Up and Down and move it with
Left and Right (5 %). The value goes out while you drag, at most about eight
times a second, and the last value always goes out when you let go. Volume
uses `wpctl set-volume`, the microphone `niructl audio mic-level set`, and
brightness `niructl brightness set N [--display NAME]`, one slider per display
from `niructl brightness list --json` (the built-in backlight without it).
While the microphone panel is open, a level meter shows the input from a small
`pw-record` stream (8 kHz, mono); it stops when the panel closes and is not
counted by the privacy dot.

## Attention colour

Urgent workspace cells use a semantic attention colour. The ten built-in
themes each have one (an amber or orange that differs from the theme's focus
colour). A user theme may set `urgent = "rrggbb"` in its theme file (read by
NIRUWM and NIRUBAR 0.19 and later; other programs that read theme files may
not know the key yet), or `[colors] urgent` or `warning` in
`~/.config/niruwm/appearance.toml` sets it for the built-in themes. Without
either, a user theme gets an amber derived from its background.

## Shared example

```toml
theme = "niru-noir"
font_size = 15.0
weather_latitude = 59.33
weather_longitude = 18.07

[bar]
modules = ["workspaces", "network", "wifi", "battery", "clock"]
tags = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"]
date_format = "%Y-%m-%d"
time_format = "%H:%M"
icons = true
popups = true
popup_timeout_seconds = 8
media_width = 32
update_check_minutes = 30
tray = true
title_delay_seconds = 0
graph_width = 24
microphone_visibility = "always"
mode_visibility = "always"
layout_icon = "classic"
```

`tray = true` shows both XEmbed and D-Bus StatusNotifierItem icons on the
primary monitor. SNI menus open in a selectable bar panel; left click activates
an item, right click opens its menu when it has one, and items without a menu
receive the secondary action. The strip scales with the normal bar geometry.
The bar runs the `org.kde.StatusNotifierWatcher` registry itself, apart from
the code that reads the items. Each item is read in its own task with a two
second limit per call, so an application that hangs, or is killed while a
second instance starts, delays only its own icon; its entry disappears when it
leaves the bus, and a restarted instance replaces it.

On high-DPI displays the bar reads `Xft.dpi` at startup and scales `font_size`,
`bar_height` and `bar.cell_width`. Set `NIRU_UI_SCALE` (for example `1.25`) to
override detection, or `1` to disable it. The value is bounded to 0.75 to 2.5.

`tags` accepts words or glyphs, for example `["web", "code", "chat"]`, a
Nirufont icon code point or an old Font Awesome code point (drawn as its
Nirufont icon when Nirufont is installed; `workspace_layout = 2` does this).
`icons = true` (default) picks per glyph a Nirufont icon, else the old Font
Awesome / Nerd Font glyph, else the plain word; the text font is Nirufont Mono
unless `font_path` names another (Nirufont icons then still come from
Nirufont Icons). `microphone_visibility = "muted"` hides a healthy unmuted
input; missing providers remain visible. `mode_visibility = "active"` hides
the mode icon while the mode is normal (`always` is the default; any other value
warns and behaves as `always`). It needs NIRUWM 0.43 or later, which knows the
key: NIRUWM refuses a `[bar]` table with keys it does not know.
`layout_icon = "classic"` (default) shows one layout icon (Nirufont's
`layout`, else Font Awesome's th-large) and the layout's name; `"per-layout"`
shows each layout's own Nirufont icon (`layout-tile`, `layout-monocle`,
`scroll-1-2` for Scroll at half width ...), without Nirufont NIRUWM's Material
glyph, and the classic icon where no installed font has either. It needs
NIRUWM 0.43.2 or later.

### NIRUWM's event stream

With NIRUWM 0.43 or later the `tabs`, `layout` and `mode` modules follow
`niructl subscribe`: one `niructl` child per bar process, read by a thread that
blocks on its output, so an idle bar does not wake for it. When the stream ends
(`niructl restart-wm`, a crash) the bar reconnects after 0.25 s, doubling to
at most 30 s, and the pause starts over once a connection works. A `niructl`
that has no `subscribe` (an older NIRUWM) is asked again every ten minutes;
meanwhile the bar reads NIRUWM's root properties exactly as 0.39 did, so a new
bar on an older window manager keeps working without the tab row and the mode
picker. `NIRUBAR_NO_SUBSCRIBE=1` turns the stream off. The workspace cells and
scratchpads stay on the root properties: they carry names, occupied and urgent
state the stream does not.

## Optional modules

### Wi-Fi

The `wifi` module appears automatically after `network` when an adapter exists,
including while the radio is off. Left click opens `nirulauncher --wifi` and
right click shows the connection's details; the bar does not keep a separate
network editor. Set `wifi = false` in `[bar]` to
keep wireless state in the combined `network` module instead.

### Microphone

The default input, its gain and mute come from the shared PipeWire reader
(one `pw-dump --monitor` for all bars, see Performance in the README), so a
change shows at once and nothing is polled. Without PipeWire's `pw-dump` the
module asks `niructl audio mic-status` every two seconds instead (WirePlumber's
`wpctl` and `niructl audio` support required); the X11 thread never waits for
the audio provider. Gain is the configured input level, not a recording
indicator.

```sh
niructl audio mic-status
niructl audio mic-mute on
niructl audio mic-level up
nirulauncher --microphone
```

### Bluetooth

Requires BlueZ and the distribution Bluetooth service. The module is hidden
when no adapter exists. The service is enabled by a normal NIRUX install. The
state comes from BlueZ's own signals on the system bus (a device connects,
the power changes), so nothing is polled. The panel turns Bluetooth on or off
and connects or disconnects each paired device. **Pair a new device…** opens
the launcher's search (`nirulauncher --bluetooth-pair`): ten seconds of
scanning, the devices nearby with their kind and signal, and Enter pairs,
trusts and connects one. `bluetooth` is in the default module list; a computer
without an adapter shows nothing.

```sh
niructl bluetooth status
niructl bluetooth power toggle
nirulauncher --bluetooth
```

### Power profiles

Requires `power-profiles-daemon` and `powerprofilesctl`. Only profiles reported
by the provider are offered; unsupported or denied changes are reported. The
panel sets any of them, or Automatic (follow the charger); the state is read
every 20 seconds and at once after a change from the bar.

```sh
niructl powerprofile status
niructl powerprofile set balanced
nirulauncher --power
```

### Display profiles

The display panel opens `nirulauncher --displays`, which lists saved
`niructl display` profiles with preview, keep and revert actions. Opening the
panel never applies a layout.

## Display and panels

A panel shows what the module knows and, under it, what can be done: click a
row, or choose one with Up/Down and Return (the chosen row has a bar in the
accent colour). A row that changes a state (mute, a level, a device, a
profile) shows the panel again with the new state. The module's own control
window, where it has one, is the last row, Open settings.

| Module | Panel actions |
| --- | --- |
| `volume` | mute or unmute, 25/50/75/100 %, the output device, a mixer (`pavucontrol`) |
| `microphone` | mute or unmute, the input device |
| `media` | play or pause, next, previous |
| `bluetooth` | on or off, connect or disconnect each paired device, pair a new device |
| `powerprofile` | each profile, Automatic |
| `battery` | the power profile selector |
| `network` | choose a Wi-Fi network |
| `updates` | check now, upgrade the system in a terminal, update NIRUX in a terminal |
| `notifications` | the notification centre, clear all, Do Not Disturb on or off |
| `pulse` | NIRUSYS when installed, otherwise a system monitor (`btop`, `htop` or `top`) in a terminal |
| `timer` | start 5, 15, 25, 45 or 60 minutes; pause or resume, a minute or five more or less, reset. Typed digits and Return start that many minutes, Space pauses |

Panels close on a click on the same module, a click elsewhere or Escape.
A panel with actions waits at least 10 seconds, counted from the last move
of the pointer in it.
Quick-glance panels also close after `popup_timeout_seconds` (default 6;
0 keeps them open until dismissed). Reading panels ignore that timeout and
stay open until dismissed:

| Stays open until dismissed | Closes after `popup_timeout_seconds` |
| --- | --- |
| `clock` (calendar), `weather` (rain timeline), `tasks`, `pulse` (load graph), `notifications` (history) | every other panel: `volume`, `microphone`, `network`, `battery`, `bluetooth`, `media`, `powerprofile`, `brightness`, `updates`, `niruxupdate`, `restart`, `disk`, `uptime`, `display`, `sun`, `tailscale`, `quicksettings`, `mode`, `layout`, `recording`, `dictation`, `privacy`, `remote`, `scratchpad`, tray menus, the `+N` list |

(`wifi`, `agent`, `share`, `nirusec`, `dnd` and `quicksettings` open their
own control window on a click rather than a panel, so no timeout applies to
them.
`restart` runs its action on a left click and opens its panel on a right
click.)

Any panel can have its own timeout in NIRUBAR's own file,
`~/.config/nirubar/config.toml`. Keys are the names from `[bar] modules`;
`calendar` is accepted for the clock's panel, `tray` for tray menus and
`overflow` for the `+N` list. Values are whole seconds, 0 to 86400, and 0
means until dismissed:

```toml
# ~/.config/nirubar/config.toml
[popup_timeout]
calendar = 0
volume = 2
weather = 20
```

Precedence: a `[popup_timeout]` entry, then the reading-panel default (0),
then `[bar] popup_timeout_seconds`. Without the table nothing changes for
quick panels. NIRUWM never reads this file, so its strict check of the shared
config is not affected; do not put `[popup_timeout]` in
`~/.config/niruwm/config.toml`, where both programs would reject it. Unknown
names and bad values are ignored and listed by `nirubar --check-config`.
`niructl reload` applies changes.

Media titles longer than `media_width` scroll and rest
at the beginning. At narrow widths, low-priority modules collapse into `+N`.
Battery packs are aggregated by energy when available. Weather is opt-in and
keeps its last successful result. The bar shows an icon and the temperature
(`icons = false`, or a font without the glyphs, writes the condition out
instead). The panel names the place from `[weather] location` in
`~/.config/nirubar/config.toml` (NIRUSETTINGS: Bar, Weather place name) and
otherwise shows the coordinates.

Reload after editing with `niructl reload` or Super+R. Validate with
`nirubar --check-config`.

## Calendar events

The clock's calendar popup can show events from read-only iCalendar (ICS)
feeds. There is no account login: each calendar is one URL.

1. Get the URL. Google Calendar: open calendar.google.com on a computer,
   Settings (gear) > under "Settings for my calendars" pick the calendar >
   "Integrate calendar" > copy "Secret address in iCal format". Nextcloud,
   iCloud (public link) and Outlook (published ICS link) work the same way.
2. Create `~/.config/nirubar/calendars.toml` with mode 0600, for example
   `install -m 600 calendars.example.toml ~/.config/nirubar/calendars.toml`,
   and fill in `name`, `url` and optionally `color` and `open`.
3. Run `nirubar --check-config`. The running bar notices the new or edited
   file within a few seconds by itself; `niructl reload` (or `Super+R`)
   applies it at once. A new or changed calendar is fetched straight away.

```toml
[[calendar]]
name = "Privat"
url = "https://calendar.google.com/calendar/ical/.../private-.../basic.ics"
color = "#7aa2f7"   # optional; else the theme accent, attention colour, foreground
open = "https://calendar.google.com/calendar/r/day/{yyyy}/{m}/{d}"  # optional
```

The secret address gives read access to anyone who has it. NIRUBAR refuses
the file unless only you can read it (mode 0600, owned by you) and says so in
`--check-config` and in the popup. It never logs, prints or shows a URL, and
passes it to curl on standard input rather than on the command line. If an
address leaks, reset it in Google Calendar's settings.

Non-secret options go in `~/.config/nirubar/config.toml` (NIRUWM does not read
that file, so the shared config is unchanged):

```toml
[calendar]
refresh_minutes = 15   # 5 to 1440
days_ahead = 7         # agenda: today and the next N days, 0 to 31
show_in_bar = false    # show the next event within 12 hours before the clock
```

Feeds are fetched in the background with curl (25 s limit, 16 MiB cap), never
while drawing. Parsed events are cached in `~/.cache/nirubar/calendar/`
(mode 0600) and stay visible offline; the popup says when they are stale.
Bars on several monitors share that cache: one fetches, the others wait for
it and read the result.

The bar re-reads `calendars.toml` and the `[calendar]` options on
`niructl reload` and whenever either file's size, modification or change
time, mode or inode changes (checked every 3 seconds, outside drawing; an
editor that saves through a new file is noticed too). Calendars whose URL
did not change keep their events; added or changed ones are fetched at once.
The 0600 check applies to every re-read: `chmod 644` turns calendars off
again, `chmod 600` turns them back on.

The popup marks each day that has events with a dot per calendar, lists
today and the next `days_ahead` days (time or "all day", title, a square in
the calendar's colour), and a click on a day or event opens the calendar's
`open` page for that date in the shared config's `browser`. Google feeds
open Google's day view by default.

### Reminders

Each timed event gets a notification before it starts, through the session's
notification service (NIRUNOTIFY, or any freedesktop notification daemon):
the title, the start time and how long until it, the location and the
calendar's name. A click on it opens the calendar's `open` page for that day
in the configured `browser`, like a click in the clock's panel.

```toml
remind_minutes = 10     # top of calendars.toml: every calendar, 0 to 1440; 0 is off

[[calendar]]
name = "Jobb"
url = "https://..."
remind_minutes = 15     # optional: this calendar only; 0 turns its reminders off
```

- Without the key a calendar is reminded 10 minutes before each event, so an
  existing `calendars.toml` gets reminders after an update. Set
  `remind_minutes = 0` at the top to turn them all off.
- All-day events have no reminder. The feed's own alarms (VALARM) are not
  used; `remind_minutes` decides.
- Every occurrence of a recurring event is reminded once. Times follow the
  event's time zone (TZID, UTC or floating) and daylight saving.
- A bar that starts within the lead time still reminds of an event that has
  not begun; an event that has started is not reminded.
- Bars on several monitors share the reminders, and a restarted bar does not
  repeat one: what was sent is kept in `~/.local/state/nirubar/reminders.json`
  (mode 0600) as hashes, without event titles, and forgotten three days after
  the event. Reminders are not logged.
- The clock module drives them: the bar looks for due reminders every 20
  seconds from the clock's once-a-second update, without another timer or
  network request. The clock must be in `[bar] modules`.
- A click works while the bar that sent the reminder runs; after a bar
  restart the notification still shows, but a click only closes it.
- `nirubar --check-config` lists each calendar's reminder time.
- A reminder plays NIRUX's `reminder` sound instead of the plain notification
  sound (see [Sounds](#sounds)).

Supported iCalendar: VEVENT with DATE and DATE-TIME start/end (UTC, TZID or
floating), DURATION, all-day and multi-day events, line folding and text
escapes, SUMMARY and LOCATION, STATUS:CANCELLED, RRULE with
FREQ=DAILY/WEEKLY/MONTHLY/YEARLY, INTERVAL, COUNT, UNTIL, BYDAY (with
ordinals such as `-1FR`), BYMONTHDAY, BYMONTH, BYSETPOS and WKST, plus
EXDATE, RDATE and RECURRENCE-ID overrides (moved or cancelled instances).
TZIDs are read from the system zone database, including vendor-prefixed
names and common Windows names. A rule NIRUBAR does not understand (for
example FREQ=HOURLY or BYWEEKNO) shows the first instance only.

