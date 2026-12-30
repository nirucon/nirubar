#!/bin/sh
# The `awake` module end to end in a private Xvfb: hidden while nothing
# holds the idle ladder, an eye once `_NIRUIDLE_HOLDERS` (NIRUIDLE, NIRUWM
# 0.57) names a holder, a panel that says who and why, and a row that runs
# `niructl idle ignore COOKIE` (a fake niructl writes it down). The root
# property is set with xprop, as NIRUIDLE would; no idle daemon runs.
#
# Usage: tests/awake.sh PATH/TO/nirubar
#   XVFB_DISPLAY=:62   the display to use
#   SHOTS=DIR          also save screenshots there
# Its own process group: whatever it starts ends with it (tests/pgroup.sh).
# shellcheck disable=SC1091
. "$(dirname "$0")/pgroup.sh"
set -eu
BIN=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
HERE=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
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
command -v Xvfb >/dev/null 2>&1 && command -v xdotool >/dev/null 2>&1 && command -v xprop >/dev/null 2>&1 \
  || { echo 'awake: not-run (Xvfb, xdotool or xprop absent)'; exit 0; }
D=${XVFB_DISPLAY:-:$((960 + $$ % 20))}
Xvfb "$D" -screen 0 1600x900x24 -nolisten tcp -noreset >/dev/null 2>&1 &
PIDS="$PIDS $!"
export DISPLAY=$D
for _ in $(seq 50); do xprop -root >/dev/null 2>&1 && break; sleep 0.1; done

mkdir -p "$T/bin" "$T/config/niruwm/themes" "$T/run" "$T/state"
chmod 700 "$T/run"
cp "$HERE/themes/"*.toml "$T/config/niruwm/themes/"
: > "$T/commands"
for tool in niructl nirulauncher notify-send; do
  printf '#!/bin/sh\nprintf "%s %%s\\n" "$*" >> "$FAKE/commands"\nexit 0\n' "$tool" > "$T/bin/$tool"
done
chmod +x "$T/bin/"*
cat > "$T/config/niruwm/config.toml" <<CONFIG
theme = "niru-noir"

[bar]
modules = ["workspaces", "dnd", "awake", "clock"]
tray = false
show_title = false
popup_timeout_seconds = 0
CONFIG
HOST_PATH=$(printf '%s\n' "$PATH" | tr ':' '\n' | while IFS= read -r dir; do
  [ -n "$dir" ] && [ ! -e "$dir/nirux" ] && printf '%s:' "$dir"
done)
export PATH="$T/bin:${HOST_PATH%:}" HOME="$T" XDG_CONFIG_HOME="$T/config" XDG_STATE_HOME="$T/state"
export XDG_RUNTIME_DIR="$T/run" FAKE="$T" NIRUBAR_TRACE_HITS=1 NIRUBAR_NO_UPDATE_CHECK=1 NIRUBAR_NO_SHARE=1

# What NIRUIDLE writes: one line per holder, tabs between the fields.
holders() {
  if [ -z "$1" ]; then
    xprop -root -remove _NIRUIDLE_HOLDERS
  else
    xprop -root -f _NIRUIDLE_HOLDERS 8u -set _NIRUIDLE_HOLDERS "$(printf "$1")"
  fi
}

"$BIN" > "$T/bar.log" 2>&1 & BAR=$!
i=0
until xwininfo -root -tree 2>/dev/null | grep -q '"NIRUBAR"'; do
  i=$((i + 1)); [ "$i" -lt 200 ] || fail "the bar did not map"
  sleep 0.05
done
sleep 1.5

hits() { grep 'nirubar: hits' "$T/bar.log" | tail -n 1; }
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

# Nothing holds: no eye.
hits | grep -q ' awake@' && fail "awake shown with nothing holding"
shot awake-hidden
# Only an ignored request: still nothing.
holders 'app\t6\tignored\tmpv\tvideo'
sleep 1
hits | grep -q ' awake@' && fail "awake shown for an ignored request"
ok "hidden while nothing holds (an ignored request does not count)"

# A video wake lock and an ignored one: the eye, and a panel naming both.
holders 'app\t5\ton\tHelium\tVideo Wake Lock\napp\t6\tignored\tmpv\tvideo'
wait_for 'hits | grep -q " awake@"' 5 || fail "awake did not appear: $(hits)"
sleep 0.3
shot awake-shown
open_panel awake
shot awake-panel panel
# The one row: ignore Helium's request.
xdotool key Down Return
wait_for 'grep -q "^niructl idle ignore 5$" "$T/commands"' 3 || fail "the row did not run niructl idle ignore 5"
grep -q 'ignore 6' "$T/commands" && fail "an ignored request was offered again"
ok "the panel's row runs niructl idle ignore 5"
close_panel

# NIRUIDLE marks it ignored: the eye goes.
holders 'app\t5\tignored\tHelium\tVideo Wake Lock\napp\t6\tignored\tmpv\tvideo'
wait_for '! hits | grep -q " awake@"' 5 || fail "awake stayed after the request was ignored"
ok "ignored: the eye goes"

# Studio mode and keep awake: rows to end them.
holders 'file\t0\nsession\tstudio'
wait_for 'hits | grep -q " awake@"' 5 || fail "awake did not appear for studio mode: $(hits)"
open_panel awake
shot awake-panel-studio panel
xdotool key Down Return
wait_for 'grep -q "^niructl idle off$" "$T/commands"' 3 || fail "the first row did not turn keep awake off"
close_panel
holders ''
wait_for '! hits | grep -q " awake@"' 5 || fail "awake stayed after the holders left"
ok "keep awake and studio mode are named, with a row to end them"
echo "PASS: awake"
