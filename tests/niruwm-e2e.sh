#!/bin/sh
# End to end with a real NIRUWM (0.43 or later) in a private Xvfb: the bar
# NIRUWM starts follows `niructl subscribe`; monocle shows the tab row, a
# click focuses a tab, a middle click closes one, the wheel on the layout
# module changes the layout, the mode panel sets a mode, and after
# `niructl restart-wm` the bar reconnects and shows the tabs again.
#
# Usage: tests/niruwm-e2e.sh PATH/TO/nirubar NIRUWM_TARGET_DIR
#        (XVFB_DISPLAY=:925 to choose; needs Xvfb, xdotool, xprop, xterm)
# Its own process group: whatever it starts ends with it (tests/pgroup.sh).
# shellcheck disable=SC1091
. "$(dirname "$0")/pgroup.sh"
set -eu
BIN=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
WMDIR=$(cd "${2:?usage: niruwm-e2e.sh NIRUBAR NIRUWM_TARGET_DIR}" && pwd)
T=$(mktemp -d)
PIDS=""
cleanup() {
  for p in $PIDS; do kill "$p" 2>/dev/null || :; done
  sleep 0.3
  rm -rf "$T"
}
trap cleanup EXIT INT TERM
fail() {
  echo "FAIL: $*" >&2
  echo "--- wm/bar log" >&2; grep -v 'nirubar: hits' "$T/wm.log" | tail -n 30 >&2 || :
  echo "--- last hits" >&2; grep 'nirubar: hits' "$T/wm.log" | tail -n 2 >&2 || :
  echo "--- events" >&2; tail -n 20 "$T/events.log" >&2 || :
  exit 1
}
ok() { echo "OK   $*"; }
D=${XVFB_DISPLAY:-:$((925 + $$ % 10))}
Xvfb "$D" -screen 0 1600x700x24 -nolisten tcp -noreset >/dev/null 2>&1 &
PIDS="$PIDS $!"
export DISPLAY=$D HOME=$T/home XDG_CONFIG_HOME=$T/config XDG_STATE_HOME=$T/state XDG_CACHE_HOME=$T/cache
mkdir -p "$HOME" "$XDG_CONFIG_HOME/niruwm" "$XDG_STATE_HOME" "$T/bin"
for _ in $(seq 50); do xprop -root >/dev/null 2>&1 && break; sleep 0.1; done
ln -s "$WMDIR/niruwm" "$WMDIR/niructl" "$T/bin/"
ln -s "$BIN" "$T/bin/nirubar"
# Only these and the system's own tools: no session helper of the machine.
export PATH="$T/bin:/usr/bin:/bin"
cat > "$XDG_CONFIG_HOME/niruwm/config.toml" <<'CONFIG'
[bar]
modules = ["workspaces", "tabs", "layout", "mode", "clock"]
icons = false
tray = false
popup_timeout_seconds = 0
CONFIG
export NIRUBAR_TRACE_HITS=1
# What niruwm-session does for `niructl restart-wm`: start NIRUWM again when
# it exits for a restart in place.
export XDG_RUNTIME_DIR=$T/run NIRUWM_SESSION_RESTART=1
mkdir -m 700 "$XDG_RUNTIME_DIR"
sh -c 'while :; do niruwm; sleep 0.2; done' > "$T/wm.log" 2>&1 &
WM=$!; PIDS="$PIDS $WM"

hits() { grep 'nirubar: hits' "$T/wm.log" | tail -n 1; }
centre() {
  hits | tr ' ' '\n' | grep "^$1@" | head -n 1 |
    sed 's/^[^@]*@\(-*[0-9]*\)+\([0-9]*\)$/\1 \2/' | awk '{print $1 + int($2 / 2)}'
}
wait_for() { # CONDITION, seconds
  i=0
  while [ "$i" -lt $(( $2 * 10 )) ]; do
    if eval "$1"; then return 0; fi
    sleep 0.1; i=$((i + 1))
  done
  return 1
}
click() { xdotool mousemove "$1" 5 click "$2"; }
active() { xprop -root _NET_ACTIVE_WINDOW | sed 's/.*# //'; }
clients() { xprop -root _NET_CLIENT_LIST | tr ',' '\n' | grep -c 0x || :; }

wait_for 'hits | grep -q " layout@"' 10 || fail "the bar NIRUWM started shows no layout"
niructl subscribe > "$T/events.log" 2>&1 &
PIDS="$PIDS $!"
wait_for 'grep -q "\"hello\"" "$T/events.log"' 5 || fail "no hello from niructl subscribe"
ok "NIRUWM 0.43 runs NIRUBAR; subscribe says hello"

for n in one two three; do
  xterm -T "term $n" -e sh -c 'sleep 600' &
  PIDS="$PIDS $!"
done
wait_for '[ "$(clients)" -ge 3 ]' 10 || fail "the xterms did not map"
niructl layout set monocle
wait_for 'hits | grep -q " tab2@"' 5 || fail "monocle: no tab row with three tabs"
ok "monocle: tab row with three tabs"

# The first tab that is not the focused one, from the last tabs event.
other() {
  grep '"event":"tabs"' "$T/events.log" | tail -n 1 | tr '{' '\n' | grep '"id"' |
    awk '!/"focused":true/ {print NR - 1; exit}'
}
sleep 0.5
before=$(active)
x=$(centre "tab$(other)"); click "$x" 1
wait_for '[ "$(active)" != "$before" ]' 3 || fail "a left click on another tab did not move the focus"
ok "left click focuses a tab ($before -> $(active))"
x=$(centre tab2); click "$x" 2
wait_for '[ "$(clients)" -eq 2 ]' 5 || fail "a middle click did not close a window"
wait_for '! hits | grep -q " tab2@"' 3 || fail "the closed window kept its tab"
ok "middle click closes a tab's window"
before=$(active)
x=$(centre tab0); click "$x" 5
wait_for '[ "$(active)" != "$before" ]' 3 || fail "the wheel did not move between tabs"
ok "the wheel moves between tabs"

x=$(centre layout); click "$x" 5
wait_for 'grep "\"event\":\"layout\"" "$T/events.log" | tail -n 1 | grep -vq "\"layout\":\"monocle\""' 3 ||
  fail "the wheel on the layout module did not change the layout"
now=$(grep '"event":"layout"' "$T/events.log" | tail -n 1 | sed 's/.*"layout":"\([^"]*\)".*/\1/')
case $now in
  deck) hits | grep -q " tab0@" || fail "deck: no tab row" ;;
  *) wait_for '! hits | grep -q " tab0@"' 3 || fail "$now: the tab row stayed" ;;
esac
ok "wheel on the layout module: monocle -> $now, tab row follows"

x=$(centre mode); click "$x" 1
sleep 0.6
# The panel: the first mode's row is the first usable row.
xdotool key Down Return
wait_for 'grep "\"event\":\"mode\"" "$T/events.log" | tail -n 1 | grep -vq "\"active\":\"normal\""' 5 ||
  fail "the mode panel did not set a mode"
ok "mode panel sets $(grep '"event":"mode"' "$T/events.log" | tail -n 1 | sed 's/.*"active":"\([^"]*\)".*/\1/')"
niructl mode clear

niructl layout set monocle
wait_for 'hits | grep -q " tab1@"' 5 || fail "monocle again: no tab row"
subs_before=$(pgrep -f "$T/bin/niructl subscribe --events" -d ' ' || :)
niructl restart-wm > "$T/restart.log" 2>&1 || fail "restart-wm: $(cat "$T/restart.log")"
wait_for '[ "$(pgrep -f "$T/bin/niructl subscribe --events" -d " " || :)" != "$subs_before" ] && [ -n "$(pgrep -f "$T/bin/niructl subscribe --events" || :)" ]' 10 ||
  fail "after restart-wm the bar did not subscribe again"
niructl layout set tile
wait_for '! hits | grep -q " tab1@"' 5 || fail "after restart-wm the bar does not follow layout changes"
niructl layout set monocle
wait_for 'hits | grep -q " tab1@"' 10 || fail "after restart-wm the tab row did not come back"
ok "restart-wm: the bar reconnects and follows"
echo "PASS niruwm-e2e"
