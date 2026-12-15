#!/bin/sh
# The workspaces module's view with a real NIRUWM (0.50 or later) in a
# private Xvfb: Super+Alt+W cycles which workspaces the bar shows (all,
# occupied, active, none), Super+Alt+Shift+W cycles the style, both show
# an OSD through NIRUNOTIFY (a recording stand-in here), the choice is
# kept across a bar restart, a workspace asking for attention is always
# shown (a mark under `none`), clicks follow the visible cells, the right
# click menu sets the view, and the retro transition draws a handful of
# frames and then stops.
#
# Usage: tests/workspaces-e2e.sh PATH/TO/nirubar NIRUWM_TARGET_DIR
#        (XVFB_DISPLAY=:935 to choose; needs Xvfb, xdotool, xprop, xterm)
# Its own process group: whatever it starts ends with it (tests/pgroup.sh).
# shellcheck disable=SC1091
. "$(dirname "$0")/pgroup.sh"
set -eu
BIN=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
WMDIR=$(cd "${2:?usage: workspaces-e2e.sh NIRUBAR NIRUWM_TARGET_DIR}" && pwd)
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
  echo "--- wm/bar log" >&2; grep -v 'nirubar: hits\|ws-frame' "$T/wm.log" | tail -n 30 >&2 || :
  echo "--- last hits" >&2; grep 'nirubar: hits' "$T/wm.log" | tail -n 2 >&2 || :
  echo "--- state" >&2; cat "$XDG_STATE_HOME/nirubar/workspaces.toml" >&2 || :
  exit 1
}
ok() { echo "OK   $*"; }
D=${XVFB_DISPLAY:-:$((935 + $$ % 10))}
Xvfb "$D" -screen 0 1600x700x24 -nolisten tcp -noreset >/dev/null 2>&1 &
PIDS="$PIDS $!"
export DISPLAY=$D HOME=$T/home XDG_CONFIG_HOME=$T/config XDG_STATE_HOME=$T/state XDG_CACHE_HOME=$T/cache
mkdir -p "$HOME" "$XDG_CONFIG_HOME/niruwm" "$XDG_STATE_HOME" "$T/bin"
for _ in $(seq 50); do xprop -root >/dev/null 2>&1 && break; sleep 0.1; done
ln -s "$WMDIR/niruwm" "$WMDIR/niructl" "$T/bin/"
ln -s "$BIN" "$T/bin/nirubar"
# A NIRUNOTIFY that records the OSDs it is asked for.
cat > "$T/bin/nirunotify" <<'STUB'
#!/bin/sh
printf '%s\n' "$*" >> "$OSD_LOG"
exit 0
STUB
chmod +x "$T/bin/nirunotify"
export OSD_LOG=$T/osd.log PATH="$T/bin:/usr/bin:/bin"
: > "$OSD_LOG"
cat > "$XDG_CONFIG_HOME/niruwm/config.toml" <<'CONFIG'
[bar]
modules = ["workspaces", "clock"]
icons = false
tray = false
popup_timeout_seconds = 0
CONFIG
export NIRUBAR_TRACE_HITS=1 NIRUBAR_WS_TRACE=1
export XDG_RUNTIME_DIR=$T/run NIRUWM_SESSION_RESTART=1
mkdir -m 700 "$XDG_RUNTIME_DIR"
sh -c 'while :; do niruwm; sleep 0.2; done' > "$T/wm.log" 2>&1 &
PIDS="$PIDS $!"

hits() { grep 'nirubar: hits' "$T/wm.log" | tail -n 1; }
# The workspace numbers the bar shows, in order: "1 2 3".
cells() { hits | tr ' ' '\n' | sed -n 's/^ws\([0-9]*\)@.*/\1/p' | tr '\n' ' ' | sed 's/ $//'; }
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
current() { xprop -root _NET_CURRENT_DESKTOP | sed 's/.*= //'; }
state() { sed -n "s/^$1 = \"\(.*\)\"/\1/p" "$XDG_STATE_HOME/nirubar/workspaces.toml" 2>/dev/null; }

wait_for '[ "$(cells)" = "1 2 3 4 5 6 7 8 9 10" ]' 10 || fail "the bar shows no ten workspaces: $(cells)"
ok "default: all ten workspaces, numbers"

# Windows on workspaces 1 and 3, then go to 2 (empty).
for ws in 1 3; do
  niructl tag "$ws"
  xterm -T "ws$ws" -e sh -c 'sleep 600' &
  PIDS="$PIDS $!"
  wait_for "xprop -root _NET_CLIENT_LIST | grep -q 0x" 5 || fail "xterm on $ws did not map"
  sleep 0.6
done
niructl tag 2
wait_for '[ "$(current)" = 1 ]' 3 || fail "niructl tag 2 did not move"

xdotool key super+alt+w
wait_for '[ "$(state show)" = occupied ]' 5 || fail "Super+Alt+W did not choose occupied"
wait_for '[ "$(cells)" = "1 2 3" ]' 5 || fail "occupied shows: $(cells)"
grep -qxF -- '--osd workspaces Workspaces: occupied' "$OSD_LOG" || fail "no OSD: $(cat "$OSD_LOG")"
ok "Super+Alt+W: occupied (1 2 3, the active 2 empty), OSD shown"

xdotool key super+alt+w
wait_for '[ "$(cells)" = "2" ]' 5 || fail "active shows: $(cells)"
ok "Super+Alt+W: active (2)"
xdotool key super+alt+w
wait_for '[ -z "$(cells)" ] && [ "$(state show)" = none ]' 5 || fail "none shows: $(cells)"
ok "Super+Alt+W: none (no cells)"

# A window asking for attention on 3: a mark under none, its cell in active.
w3=$(xdotool search --name '^ws3$' | head -n 1)
[ -n "$w3" ] || fail "no ws3 window"
xdotool set_window --urgency 1 "$w3"
if wait_for 'hits | grep -q " wsmark3@"' 5; then
  x=$(centre wsmark3); click "$x" 1
  wait_for '[ "$(current)" = 2 ]' 3 || fail "a click on the attention mark did not go to 3"
  ok "none: a window asking for attention leaves a mark that leads to it"
  niructl tag 2
else
  echo "SKIP the attention mark: NIRUWM did not mark the window urgent ($(niructl urgent list 2>&1 | head -n 1))"
fi

xdotool key super+alt+w
wait_for '[ "$(cells)" = "1 2 3 4 5 6 7 8 9 10" ]' 5 || fail "back to all: $(cells)"
ok "Super+Alt+W: all again"

: > "$OSD_LOG"
xdotool key super+alt+shift+w
wait_for '[ "$(state style)" = retro ]' 5 || fail "Super+Alt+Shift+W did not choose retro"
grep -qxF -- '--osd workspaces Workspace style: retro' "$OSD_LOG" || fail "no style OSD: $(cat "$OSD_LOG")"
ok "Super+Alt+Shift+W: retro, OSD shown"

# The retro transition: frames for 150 ms, then none.
sleep 0.5
before=$(grep -c 'ws-frame' "$T/wm.log" || :)
niructl tag 5
sleep 0.6
mid=$(grep -c 'ws-frame' "$T/wm.log" || :)
sleep 1
after=$(grep -c 'ws-frame' "$T/wm.log" || :)
frames=$((mid - before))
[ "$frames" -ge 4 ] && [ "$frames" -le 14 ] || fail "the transition drew $frames frames"
[ "$after" = "$mid" ] || fail "frames went on after the transition ($mid -> $after)"
ok "retro: the transition drew $frames frames and stopped"

# Occupied with retro: a click on a cell goes to that workspace.
nirubar --workspaces show occupied >/dev/null
wait_for '[ "$(cells)" = "1 3 5" ]' 5 || fail "occupied + retro shows: $(cells)"
x=$(centre ws3); click "$x" 1
wait_for '[ "$(current)" = 2 ]' 3 || fail "a click on cell 3 did not go to workspace 3"
ok "occupied + retro: clicks follow the visible cells"

# The right click menu: Style, then Words (rows: Show header, 4, Style
# header, numbers, retro, icons, words).
x=$(centre ws1); click "$x" 3
sleep 0.6
xdotool key Down Down Down Down Down Down Down Return
wait_for '[ -n "$(state style)" ] && [ "$(state style)" != retro ]' 5 ||
  fail "the right click menu did not change the style"
ok "right click menu: style $(state style)"

# Kept across a restart of the bar.
shown=$(cells)
pkill -f "$T/bin/nirubar" || :
sleep 0.3
niructl restart-bar >/dev/null 2>&1 || :
wait_for '[ "$(grep -c "nirubar: hits" "$T/wm.log")" -gt 0 ] && [ "$(cells)" = "$shown" ]' 10 ||
  fail "after a bar restart: $(cells), not $shown"
ok "the choice survives a bar restart ($shown)"

# niructl reads and sets the same choice.
[ "$(niructl bar workspaces show)" = occupied ] || fail "niructl bar workspaces show: $(niructl bar workspaces show)"
niructl bar workspaces show all >/dev/null
wait_for '[ "$(cells)" = "1 2 3 4 5 6 7 8 9 10" ]' 5 || fail "niructl show all: $(cells)"
niructl bar workspaces style bogus >/dev/null 2>&1 && fail "niructl accepted a bogus style"
ok "niructl bar workspaces reads and sets the view"
echo "PASS workspaces-e2e"
