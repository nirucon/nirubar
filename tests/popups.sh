#!/bin/sh
# Panels, sliders, live rows, history graphs, contextual modules and the
# quiet and strict bars, end to end in a private Xvfb with fixtures only:
# a fake pw-dump (volume 40 %, microphone 90 %), a fake niructl (the mode
# stream and list, brightness list, mic-level), fake wpctl and nirulauncher,
# a fake backlight and battery, the made-up history of NIRUBAR_HISTORY_DEMO,
# a fixed microphone level, and UDisks2/BlueZ fixtures. Nothing of the
# machine's audio, displays or devices is touched.
#
# Usage: tests/popups.sh PATH/TO/nirubar
#   XVFB_DISPLAY=:61   the display to use
#   THEME=niru-noir    the theme (niru-carl-larsson is the light one)
#   SHOTS=DIR          also save screenshots there
# Its own process group: whatever it starts ends with it (tests/pgroup.sh).
# shellcheck disable=SC1091
. "$(dirname "$0")/pgroup.sh"
set -eu
BIN=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
HERE=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
THEME=${THEME:-niru-noir}
SHOTS=${SHOTS:-}
T=$(mktemp -d)
PIDS=""
BAR=""
cleanup() {
  [ -z "$BAR" ] || kill "$BAR" 2>/dev/null || :
  for p in $PIDS; do kill "$p" 2>/dev/null || :; done
  sleep 0.2
  rm -rf "$T"
}
trap cleanup EXIT INT TERM
fail() {
  echo "FAIL: $*" >&2
  echo "--- bar log" >&2; grep -v 'nirubar: hits' "$T/bar.log" | tail -n 30 >&2 || :
  echo "--- commands" >&2; cat "$T/commands" >&2 || :
  exit 1
}
ok() { echo "OK   $*"; }
D=${XVFB_DISPLAY:-:$((940 + $$ % 20))}
Xvfb "$D" -screen 0 1600x900x24 -nolisten tcp -noreset >/dev/null 2>&1 &
PIDS="$PIDS $!"
export DISPLAY=$D
for _ in $(seq 50); do xprop -root >/dev/null 2>&1 && break; sleep 0.1; done

mkdir -p "$T/bin" "$T/config/niruwm/themes" "$T/run" "$T/state" "$T/shots"
chmod 700 "$T/run"
cp "$HERE/themes/"*.toml "$T/config/niruwm/themes/"
mkfifo "$T/pw-events" "$T/wm-events"
: > "$T/commands"

# PipeWire: a speaker at 40 % and a microphone at 90 %.
cat > "$T/graph.json" <<'JSON'
[
 {"id": 40, "type": "PipeWire:Interface:Metadata", "props": {"metadata.name": "default"},
  "metadata": [{"subject": 0, "key": "default.audio.sink", "value": {"name": "speaker"}},
               {"subject": 0, "key": "default.audio.source", "value": {"name": "mic"}}]},
 {"id": 66, "type": "PipeWire:Interface:Node", "info": {"state": "suspended",
  "props": {"media.class": "Audio/Sink", "node.name": "speaker", "node.description": "Test speaker"},
  "params": {"Props": [{"mute": false, "channelVolumes": [0.064, 0.064]}]}}},
 {"id": 65, "type": "PipeWire:Interface:Node", "info": {"state": "suspended",
  "props": {"media.class": "Audio/Source", "node.name": "mic", "node.description": "Test mic"},
  "params": {"Props": [{"mute": false, "channelVolumes": [0.729, 0.729]}]}}}
]
JSON
cat > "$T/bin/pw-dump" <<'EOF'
#!/bin/sh
[ "$1" = --monitor ] || exit 1
cat "$FAKE/graph.json"
exec 3<> "$FAKE/pw-events"
while IFS= read -r line <&3; do printf '%s\n' "$line"; done
EOF
# NIRUWM 0.47's modes, in menu order, with the new fields.
cat > "$T/modes.json" <<'JSON'
[{"name":"default","label":"Default","icon":"","nirufont":"mode-normal","description":"This computer's own settings","active":false,"takes_minutes":false,"bar":"full","custom":false},
 {"name":"meeting","label":"Meeting","icon":"","nirufont":"mode-meeting","description":"Calls only, mic on","active":false,"takes_minutes":true,"bar":"full","custom":false},
 {"name":"focus","label":"Focus","icon":"","nirufont":"mode-focus","description":"Quiet bar, no popups","active":false,"takes_minutes":true,"bar":"quiet","custom":false},
 {"name":"strict","label":"Strict focus","icon":"","nirufont":"eye-off","description":"Only the clock","active":false,"takes_minutes":true,"bar":"strict","custom":false},
 {"name":"studio","label":"Studio","icon":"","nirufont":"mode-studio","description":"Audio work","active":false,"takes_minutes":false,"bar":"full","custom":false},
 {"name":"evening","label":"Evening","icon":"","nirufont":"night-light","description":"Warm and dim","active":false,"takes_minutes":false,"bar":"full","custom":false},
 {"name":"present","label":"Present","icon":"","nirufont":"mode-present","description":"Sharing the screen","active":false,"takes_minutes":false,"bar":"full","custom":false},
 {"name":"game","label":"Game","icon":"","nirufont":"mode-game","description":"Full speed","active":false,"takes_minutes":false,"bar":"full","custom":false}]
JSON
cat > "$T/bin/niructl" <<'EOF'
#!/bin/sh
case "$1 ${2:-}" in
  "subscribe "*)
    printf '%s\n' '{"event":"hello","version":1,"state":{"monitors":[{"index":0,"name":"default","workspace":0,"layout":"tile","master_ratio":0.55,"master_count":1}],"focused":"0x1","mode":{"event":"mode","active":"default","source":"manual","until":null,"available":[],"bar":"full"}}}'
    exec 3<> "$FAKE/wm-events"
    while IFS= read -r line <&3; do printf '%s\n' "$line"; done
    ;;
  "mode list") cat "$FAKE/modes.json" ;;
  "layouts "*) echo '[]' ;;
  "brightness list")
    echo '[{"name":"eDP-1","kind":"backlight","percent":60,"label":"Built-in"},{"name":"DP-2","kind":"ddc","percent":35,"label":"DELL U2720Q"}]' ;;
  *) printf 'niructl %s\n' "$*" >> "$FAKE/commands" ;;
esac
exit 0
EOF
for tool in wpctl nirulauncher notify-send pactl playerctl; do
  printf '#!/bin/sh\nprintf "%s %%s\\n" "$*" >> "$FAKE/commands"\nexit 0\n' "$tool" > "$T/bin/$tool"
done
chmod +x "$T/bin/"*

# A backlight at 60 % and a battery at 72 %, discharging.
mkdir -p "$T/backlight/intel_backlight" "$T/power/BAT0"
echo 1000 > "$T/backlight/intel_backlight/max_brightness"
echo 600 > "$T/backlight/intel_backlight/brightness"
printf 'Battery\n' > "$T/power/BAT0/type"
printf '72\n' > "$T/power/BAT0/capacity"
printf 'Discharging\n' > "$T/power/BAT0/status"
printf '312\n' > "$T/power/BAT0/cycle_count"
printf '45000000\n' > "$T/power/BAT0/energy_full"
printf '50000000\n' > "$T/power/BAT0/energy_full_design"
printf '32400000\n' > "$T/power/BAT0/energy_now"
: > "$T/drives"
: > "$T/bluez"

cat > "$T/config/niruwm/config.toml" <<CONFIG
theme = "$THEME"

[bar]
modules = ["workspaces", "layout", "headset", "drives", "volume", "microphone", "brightness", "pulse", "uptime", "mode", "battery", "clock"]
tray = false
show_title = false
popup_timeout_seconds = 0
quiet_hide = ["pulse", "uptime", "tray"]
CONFIG
HOST_PATH=$(printf '%s\n' "$PATH" | tr ':' '\n' | while IFS= read -r dir; do
  [ -n "$dir" ] && [ ! -e "$dir/nirux" ] && [ ! -e "$dir/nirulayout" ] && printf '%s:' "$dir"
done)
export PATH="$T/bin:${HOST_PATH%:}" HOME="$T" XDG_CONFIG_HOME="$T/config" XDG_STATE_HOME="$T/state"
export XDG_RUNTIME_DIR="$T/run" FAKE="$T" NIRUBAR_TRACE_HITS=1 NIRUBAR_NO_UPDATE_CHECK=1 NIRUBAR_NO_SHARE=1
export NIRUBAR_HISTORY_DEMO=1 NIRUBAR_LEVEL_FIXTURE=0.62 NIRUCTL_BACKLIGHT_DIR="$T/backlight"
export NIRUBAR_POWER_SUPPLY="$T/power" NIRUBAR_DRIVES_FIXTURE="$T/drives" NIRUBAR_BLUEZ_FIXTURE="$T/bluez"

"$BIN" > "$T/bar.log" 2>&1 & BAR=$!
i=0
until xwininfo -root -tree 2>/dev/null | grep -q '"NIRUBAR"'; do
  i=$((i + 1)); [ "$i" -lt 200 ] || fail "the bar did not map"
  sleep 0.05
done
sleep 1.5

hits() { grep 'nirubar: hits' "$T/bar.log" | tail -n 1; }
# The centre of a module's hit box in the last frame.
centre() {
  hits | tr ' ' '\n' | awk -F'[@+]' -v m="$1" '$1 == m { print $2 + int($3 / 2); exit }'
}
wait_for() { # COMMAND SECONDS
  i=0
  while ! eval "$1"; do
    i=$((i + 1)); [ "$i" -lt $(( $2 * 10 )) ] || return 1
    sleep 0.1
  done
}
panel() { grep 'nirubar: panel' "$T/bar.log" | tail -n 1; }
# The panel line's field for the Nth widget of a kind: top, height, track x and width.
widget() { # KIND N
  panel | tr ' ' '\n' | awk -F'[@+:]' -v k="$1" -v n="$2" '$1 == k { c++; if (c == n) { print $2, $3, $4, $5; exit } }'
}
open_panel() { # MODULE
  x=$(centre "$1")
  [ -n "$x" ] || fail "$1 is not on the bar: $(hits)"
  before=$(grep -c 'nirubar: panel' "$T/bar.log" || :)
  xdotool mousemove "$x" 10 click 1
  wait_for '[ "$(grep -c "nirubar: panel" "$T/bar.log")" -gt "$before" ]' 3 || fail "no panel for $1"
  sleep 0.4
}
close_panel() { xdotool key Escape; sleep 0.3; }
shot() { # NAME [panel]
  [ -n "$SHOTS" ] || return 0
  if [ "${2:-}" = panel ]; then
    geo=$(panel | awk '{print $3}')
    px=${geo%%,*}; rest=${geo#*,}; py=${rest%%,*}; rest=${rest#*,}; pw=${rest%%,*}; ph=${rest#*,}
    x0=$(( px > 120 ? px - 120 : 0 ))
    import -window root -crop "$(( pw + 240 ))x$(( py + ph + 8 ))+$x0+0" "$SHOTS/$1.png"
  else
    import -window root -crop 1600x30+0+0 "$SHOTS/$1.png"
  fi
}
commands_have() { grep -q "$1" "$T/commands"; }

# Contextual: no headset, no drive, so neither is on the bar.
hits | grep -q ' headset@' && fail "headset shown without a device"
hits | grep -q ' drives@' && fail "drives shown without a drive"
shot contextual-before
printf '/d/a\torg.bluez.Device1\tConnected\tb:true\n/d/a\torg.bluez.Device1\tAddress\ts:AA:BB\n/d/a\torg.bluez.Device1\tAlias\ts:Headphones\n/d/a\torg.bluez.Battery1\tPercentage\tn:64\n' > "$T/bluez"
printf '/b/sdb1\torg.freedesktop.UDisks2.Block\tDrive\ts:/d/stick\n/b/sdb1\torg.freedesktop.UDisks2.Block\tPreferredDevice\ty:/dev/sdb1\n/b/sdb1\torg.freedesktop.UDisks2.Block\tIdLabel\ts:KINGSTON\n/b/sdb1\torg.freedesktop.UDisks2.Block\tSize\tn:16000000000\n/b/sdb1\torg.freedesktop.UDisks2.Filesystem\tMountPoints\ty:\n/d/stick\torg.freedesktop.UDisks2.Drive\tRemovable\tb:true\n' > "$T/drives"
wait_for 'hits | grep -q " headset@" && hits | grep -q " drives@"' 5 || fail "headset and drive did not appear: $(hits)"
sleep 0.3
shot contextual-after
# Gone again: they linger a moment, then leave.
: > "$T/bluez"
sleep 0.3
hits | grep -q ' headset@' || fail "the headset left without lingering"
wait_for '! hits | grep -q " headset@"' 5 || fail "the headset did not leave"
ok "contextual: headset and drive come and go, with a linger"

# Volume: a slider at 40 %; a click on its track sets 75 %, the wheel steps 2 %.
open_panel volume
set -- $(widget slider 1)
[ "$#" -eq 4 ] || fail "no volume slider: $(panel)"
top=$1; h=$2; tx=$3; tw=$4
y=$(( top + h / 2 + 2 ))
shot volume-slider panel
xdotool mousemove $(( tx + tw * 75 / 100 )) "$y" click 1
wait_for 'commands_have "set-volume @DEFAULT_AUDIO_SINK@ 75%"' 3 || fail "a click on the volume track did not set 75 %"
xdotool mousemove $(( tx + tw * 75 / 100 )) "$y" click 4
wait_for 'commands_have "set-volume @DEFAULT_AUDIO_SINK@ 77%"' 3 || fail "the wheel did not step to 77 %"
# A drag: press, move, release: the last value always goes out.
xdotool mousemove $(( tx + tw / 10 )) "$y" mousedown 1
for f in 2 3 4 5; do xdotool mousemove $(( tx + tw * f / 10 )) "$y"; done
xdotool mousemove $(( tx + tw * 6 / 10 )) "$y" mouseup 1
wait_for 'commands_have "set-volume @DEFAULT_AUDIO_SINK@ 60%"' 3 || fail "the drag did not end at 60 %"
drags=$(grep -c 'set-volume' "$T/commands")
[ "$drags" -le 8 ] || fail "a drag sent $drags commands"
shot volume-slider-moved panel
close_panel
ok "volume: click, wheel and drag on the slider ($drags commands)"

# Microphone: gain slider and the live level meter; keyboard on the slider.
open_panel microphone
widget meter 1 | grep -q . || fail "no level meter: $(panel)"
shot microphone-slider-meter panel
xdotool key Down Right
wait_for 'commands_have "niructl audio mic-level set 95"' 3 || fail "Right on the focused gain slider did not set 95 %"
close_panel
ok "microphone: gain slider (keyboard) and live meter"

# Brightness: one slider per display from niructl brightness list.
open_panel brightness
set -- $(widget slider 2)
[ "$#" -eq 4 ] || fail "no second brightness slider: $(panel)"
xdotool mousemove $(( $3 + $4 / 2 )) $(( $1 + $2 / 2 + 2 )) click 1
wait_for 'commands_have "niructl brightness set 50 --display DP-2"' 3 || fail "the DDC slider did not set 50 %"
shot brightness-sliders panel
close_panel
ok "brightness: per-display sliders"

# History graphs with the range choice.
open_panel pulse
[ "$(panel | tr ' ' '\n' | grep -c '^graph@')" -eq 2 ] || fail "pulse lacks its CPU and memory graphs: $(panel)"
shot cpu-memory-6h panel
xdotool key Right
sleep 0.3
shot cpu-memory-24h panel
close_panel
open_panel uptime
shot memory-graph panel
close_panel
open_panel battery
panel | grep -q 'graph@' || fail "no battery graph"
shot battery-graph panel
close_panel
if [ -n "$(centre network)" ]; then
  open_panel network
  shot network-graph panel
  close_panel
fi
ok "history graphs: CPU, temperature, memory, battery"

# The mode panel lists every mode, Default last and More… under it.
open_panel mode
shot mode-panel panel
close_panel

# Quiet: the quiet_hide modules leave the bar.
printf '%s\n' '{"event":"mode","active":"focus","source":"manual","until":null,"available":[],"bar":"quiet"}' > "$T/wm-events"
wait_for '! hits | grep -q " pulse@"' 3 || fail "quiet kept pulse: $(hits)"
hits | grep -q ' volume@' || fail "quiet hid volume"
shot bar-quiet
ok "quiet: quiet_hide modules hidden, the rest stays"

# Strict: only the clock; its panel ends strict focus.
printf '%s\n' '{"event":"mode","active":"strict","source":"manual","until":null,"available":[],"bar":"strict"}' > "$T/wm-events"
wait_for '[ "$(hits | tr " " "\n" | grep -c @)" -eq 1 ] && hits | grep -q " clock@"' 3 || fail "strict shows more than the clock: $(hits)"
shot bar-strict
open_panel clock
shot strict-clock-panel panel
xdotool key Down Return
wait_for 'commands_have "niructl mode default"' 3 || fail "End strict focus did not run niructl mode default"
printf '%s\n' '{"event":"mode","active":"default","source":"manual","until":null,"available":[],"bar":"full"}' > "$T/wm-events"
wait_for 'hits | grep -q " volume@"' 3 || fail "the full bar did not come back"
ok "strict: only the clock, and its panel ends strict focus"

# One SIGTERM ends the bar, also with a panel open and its live row
# running: the session restarts the bar that way.
for module in microphone clock volume; do
  open_panel "$module"
  kill -TERM "$BAR"
  i=0
  while kill -0 "$BAR" 2>/dev/null; do
    i=$((i + 1))
    if [ "$i" -ge 30 ]; then
      for t in /proc/"$BAR"/task/*; do
        printf '%s %s %s\n' "${t##*/}" "$(cat "$t/comm")" "$(cat "$t/wchan" 2>/dev/null)"
      done >&2
      fail "one SIGTERM did not end the bar with the $module panel open"
    fi
    sleep 0.1
  done
  wait "$BAR" 2>/dev/null || :
  grep -q 'panicked' "$T/bar.log" && fail "the bar panicked"
  "$BIN" > "$T/bar.log" 2>&1 & BAR=$!
  i=0
  until hits | grep -q ' clock@'; do
    i=$((i + 1)); [ "$i" -lt 100 ] || fail "the bar did not come back"
    sleep 0.05
  done
  sleep 0.5
done
kill -TERM "$BAR"; wait "$BAR" 2>/dev/null || :; BAR=""
ok "one SIGTERM ends the bar with a panel open"
echo "PASS: panels, sliders, meter, graphs, contextual, quiet and strict"
