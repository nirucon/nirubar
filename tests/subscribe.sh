#!/bin/sh
# End-to-end check of NIRUWM's event stream in a private Xvfb, against a fake
# `niructl` that speaks the phase 9 contract: the tab row appears with a
# `tabs` event, clicks focus and close tabs, the wheel moves between tabs and
# layouts, the layout and mode panels run the right commands, a closed stream
# reconnects, and an older `niructl` without `subscribe` leaves the bar on its
# root properties without asking again and again.
#
# Usage: tests/subscribe.sh PATH/TO/nirubar   (XVFB_DISPLAY=:920 to choose)
# Its own process group: whatever it starts ends with it (tests/pgroup.sh).
# shellcheck disable=SC1091
. "$(dirname "$0")/pgroup.sh"
set -eu
BIN=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
T=$(mktemp -d)
PIDS=""
BAR=""
cleanup() {
  [ -n "$BAR" ] && kill "$BAR" 2>/dev/null || :
  for p in $PIDS; do kill "$p" 2>/dev/null || :; done
  sleep 0.2
  rm -rf "$T"
}
trap cleanup EXIT INT TERM
fail() {
  echo "FAIL: $*" >&2
  echo "--- bar log" >&2; tail -n 30 "$T/bar.log" >&2 || :
  echo "--- niructl log" >&2; cat "$T/niructl.log" >&2 || :
  exit 1
}
ok() { echo "OK   $*"; }
D=${XVFB_DISPLAY:-:$((920 + $$ % 20))}
Xvfb "$D" -screen 0 1600x600x24 -nolisten tcp -noreset >/dev/null 2>&1 &
PIDS="$PIDS $!"
export DISPLAY=$D
for _ in $(seq 50); do xprop -root >/dev/null 2>&1 && break; sleep 0.1; done

mkdir -p "$T/bin" "$T/config/niruwm"
mkfifo "$T/events"
cat > "$T/layouts.json" <<'JSON'
[{"name":"tile","label":"Tile","key":"Super+Ctrl+T","icon":"T","description":"Master left, stack right"},
 {"name":"monocle","label":"Monocle","key":"Super+Ctrl+M","icon":"M","description":"One window fills"},
 {"name":"scroll","label":"Scroll","key":"Super+Ctrl+S","icon":"S","description":"Columns that scroll"}]
JSON
cat > "$T/modes.json" <<'JSON'
[{"name":"normal","label":"Normal","icon":"N","description":"No mode","active":true,"takes_minutes":false},
 {"name":"focus","label":"Focus","icon":"F","description":"Do not disturb","active":false,"takes_minutes":true},
 {"name":"studio","label":"Studio","icon":"R","description":"Audio work","active":false,"takes_minutes":false}]
JSON
cat > "$T/bin/niructl" <<'EOF'
#!/bin/sh
printf '%s\n' "$*" >> "$NIRUCTL_LOG"
# A slow window manager: the wheel steps that come meanwhile must add up.
if [ -e "$FAKE_DIR/slow" ]; then
  case "$1 $2" in "layout next"|"layout prev"|"window focus") sleep 0.5 ;; esac
fi
case "$1" in
  subscribe)
    if [ -n "${FAKE_OLD:-}" ]; then
      echo "niructl: unknown command subscribe" >&2
      exit 2
    fi
    printf '%s\n' "$$" >> "$SUB_PIDS"
    printf '%s\n' '{"event":"hello","version":1,"state":{"monitors":[{"index":0,"name":"default","workspace":0,"layout":"monocle","master_ratio":0.55,"master_count":1}],"focused":"0x1","mode":{"event":"mode","active":"normal","source":"manual","until":null,"available":["normal","focus","studio"]}}}'
    exec 3<> "$SUB_EVENTS"
    while IFS= read -r line <&3; do printf '%s\n' "$line"; done
    ;;
  layouts) cat "$FAKE_DIR/layouts.json" ;;
  mode) [ "$2" = list ] && cat "$FAKE_DIR/modes.json" ;;
esac
exit 0
EOF
chmod +x "$T/bin/niructl"
cat > "$T/config/niruwm/config.toml" <<'CONFIG'
[bar]
modules = ["workspaces", "tabs", "layout", "mode", "clock"]
icons = false
tray = false
popup_timeout_seconds = 0
CONFIG
# Hermetic: a NIRUX install on the test machine has a real nirulayout,
# which the right click below would start instead of the quick list.
HOST_PATH=$(printf '%s\n' "$PATH" | tr ':' '\n' | while IFS= read -r dir; do
  [ -n "$dir" ] && [ ! -e "$dir/nirulayout" ] && printf '%s:' "$dir"
done)
export PATH="$T/bin:${HOST_PATH%:}" XDG_CONFIG_HOME="$T/config" XDG_STATE_HOME="$T/state"
export NIRUCTL_LOG="$T/niructl.log" SUB_PIDS="$T/sub.pids" SUB_EVENTS="$T/events" FAKE_DIR="$T"
export NIRUBAR_TRACE_HITS=1
: > "$NIRUCTL_LOG"

start_bar() {
  : > "$T/bar.log"
  "$BIN" >"$T/bar.log" 2>&1 &
  BAR=$!
}
# The newest hit line, and the x of the middle of NAME in it.
hits() { grep 'nirubar: hits' "$T/bar.log" | tail -n 1; }
centre() {
  hits | tr ' ' '\n' | grep "^$1@" | head -n 1 |
    sed 's/^[^@]*@\(-*[0-9]*\)+\([0-9]*\)$/\1 \2/' | awk '{print $1 + int($2 / 2)}'
}
wait_for() { # CONDITION-COMMAND, seconds
  i=0
  while [ "$i" -lt $(( $2 * 10 )) ]; do
    if eval "$1"; then return 0; fi
    sleep 0.1; i=$((i + 1))
  done
  return 1
}
event() { printf '%s\n' "$1" > "$T/events"; }
click() { xdotool mousemove "$1" 5 click "$2"; }

start_bar
wait_for '[ -s "$SUB_PIDS" ]' 5 || fail "the bar never ran niructl subscribe"
wait_for 'hits | grep -q " layout@"' 5 || fail "no layout module"
wait_for 'hits | grep -q " mode@"' 5 || fail "the mode icon is not shown while normal"
ok "subscribed; layout and the normal-mode icon are shown"

event '{"event":"tabs","monitor":0,"workspace":0,"windows":[{"id":"0xa1","class":"kitty","title":"shell","focused":true},{"id":"0xa2","class":"Helium","title":"A very long browser title that cannot fit in one tab at all, not even close","focused":false},{"id":"0xa3","class":"nirufm","title":"","focused":false}]}'
wait_for 'hits | grep -q " tab2@"' 5 || fail "no tab row after a tabs event"
ok "tab row with three tabs"

x=$(centre tab1); click "$x" 1
wait_for 'grep -q "^window focus 0xa2$" "$NIRUCTL_LOG"' 3 || fail "left click did not focus tab 1"
x=$(centre tab2); click "$x" 2
wait_for 'grep -q "^window close 0xa3$" "$NIRUCTL_LOG"' 3 || fail "middle click did not close tab 2"
sleep 0.3
x=$(centre tab0); click "$x" 5
# The fake never reports the new focus: the step counts from the tab asked
# for last (0xa2), not from the stale focus.
wait_for 'grep -q "^window focus 0xa3$" "$NIRUCTL_LOG"' 3 || fail "wheel down did not move to the next tab"
ok "tabs: click focuses, middle closes, wheel moves"

# Fast wheel clicks while the focus request still runs are added up: three
# clicks from tab 0 are one request for tab 1, then one for 1 + 2 = tab 0.
event '{"event":"tabs","monitor":0,"workspace":0,"windows":[{"id":"0xa1","class":"kitty","title":"shell","focused":true},{"id":"0xa2","class":"Helium","title":"web","focused":false},{"id":"0xa3","class":"nirufm","title":"files","focused":false}]}'
sleep 2.2
touch "$T/slow"
before=$(wc -l < "$NIRUCTL_LOG")
x=$(centre tab0); xdotool mousemove "$x" 5 click --repeat 3 --delay 40 5
sleep 1.6
got=$(tail -n +"$((before + 1))" "$NIRUCTL_LOG" | grep '^window focus' | tr '\n' ' ')
[ "$got" = "window focus 0xa2 window focus 0xa1 " ] || fail "tab wheel steps: $got"
before=$(wc -l < "$NIRUCTL_LOG")
x=$(centre layout); xdotool mousemove "$x" 5 click --repeat 3 --delay 40 5
sleep 1.8
n=$(tail -n +"$((before + 1))" "$NIRUCTL_LOG" | grep -c '^layout next$' || :)
[ "$n" -eq 3 ] || fail "three fast wheel steps on layout ran layout next $n times"
rm "$T/slow"
ok "fast wheel steps on tabs and layout add up, none dropped"

event '{"event":"tabs","monitor":0,"workspace":0,"windows":[]}'
wait_for '! hits | grep -q " tab0@"' 3 || fail "the tab row stayed after an empty list"
ok "an empty list hides the tab row"

event '{"event":"layout","monitor":0,"workspace":0,"layout":"scroll","master_ratio":0.55,"master_count":1,"scroll":{"column_width":"1/2"}}'
sleep 0.3
x=$(centre layout); click "$x" 5
wait_for 'grep -q "^layout next$" "$NIRUCTL_LOG"' 3 || fail "wheel on layout did not run layout next"
sleep 0.3
x=$(centre layout); click "$x" 4
wait_for 'grep -q "^layout prev$" "$NIRUCTL_LOG"' 3 || fail "wheel up on layout did not run layout prev"
# Left click: the quick list. Rows: tile, monocle, scroll, 4 widths, 2 columns.
x=$(centre layout); click "$x" 1
sleep 0.5
xdotool key Up Return
wait_for 'grep -q "^layout columns 2$" "$NIRUCTL_LOG"' 3 || fail "the quick list did not run its last row"
ok "layout: wheel next/prev, quick list rows run niructl"
# Right click without NIRULAYOUT opens the quick list too.
sleep 0.3
x=$(centre layout); click "$x" 3
sleep 0.5
xdotool key Down Return
wait_for 'grep -q "^layout set tile$" "$NIRUCTL_LOG"' 3 || fail "right click did not open the quick list"
ok "layout: right click opens the quick list when NIRULAYOUT is missing"

event '{"event":"mode","active":"focus","source":"manual","until":null,"available":["normal","focus","studio"]}'
sleep 0.3
x=$(centre mode); click "$x" 1
sleep 0.5
grep -q "^mode list --json$" "$NIRUCTL_LOG" || fail "the mode panel did not ask for the mode list"
# The last row is More… (the launcher's modes view), Default above it.
xdotool key Up Up Return
wait_for 'grep -q "^mode clear$" "$NIRUCTL_LOG"' 3 || fail "Default did not run mode clear (an older niructl)"
sleep 0.3
x=$(centre mode); click "$x" 1
sleep 0.5
xdotool key Down Down Return
wait_for 'grep -q "^mode set focus --minutes 25$" "$NIRUCTL_LOG"' 3 || fail "a minutes row did not run"
ok "mode: panel from mode list, Default, minutes"

# A restarted window manager: the stream ends and comes back.
first=$(head -n 1 "$SUB_PIDS")
kill "$first"
wait_for '[ "$(wc -l < "$SUB_PIDS")" -ge 2 ]' 5 || fail "no reconnect after the stream ended"
ok "reconnected after the stream ended"
kill "$BAR"; wait "$BAR" 2>/dev/null || :; BAR=""
sleep 0.3
for p in $(cat "$SUB_PIDS"); do
  if kill -0 "$p" 2>/dev/null; then fail "niructl subscribe $p outlived the bar"; fi
done
ok "niructl subscribe ends with the bar"

# An older NIRUWM: no subscribe. The root property still names the layout.
export FAKE_OLD=1
: > "$NIRUCTL_LOG"
xprop -root -f _NIRUWM_LAYOUT 8u -set _NIRUWM_LAYOUT tile
start_bar
wait_for 'hits | grep -q " layout@"' 5 || fail "an old WM left the layout module empty"
sleep 3
n=$(grep -c '^subscribe' "$NIRUCTL_LOG" || :)
[ "$n" -eq 1 ] || fail "an old niructl was asked $n times in 3 s"
ok "old NIRUWM: root properties, subscribe asked once"
echo "PASS subscribe"
