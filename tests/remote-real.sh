#!/bin/sh
# The `remote` and `privacy` modules against a real NIRUREMOTE 0.3 build, in
# a private Xvfb and a private runtime folder. No connection is made: a
# session record of each side is written for a live `niruremote` process (a
# `sessions --watch` that only waits), which is what a viewer and a served
# session leave there. Checks the real `sessions --watch --json`,
# `host sessions --json`, `disconnect` and `host disconnect`, and measures
# the idle wake-ups of the bar and of its watch child.
#
# Usage: remote-real.sh /path/to/nirubar /path/to/niruremote [DISPLAY_NUMBER]
# Its own process group: whatever it starts ends with it (tests/pgroup.sh).
# shellcheck disable=SC1091
. "$(dirname "$0")/pgroup.sh"
set -eu
BIN=${1:?usage: remote-real.sh NIRUBAR NIRUREMOTE [DISPLAY]}
NR=${2:?usage: remote-real.sh NIRUBAR NIRUREMOTE [DISPLAY]}
N=${3:-669}
T=$(mktemp -d)
BAR=""; XVFB=""; D1=""; D2=""
cleanup() {
  for p in $BAR $D1 $D2 $XVFB; do kill "$p" 2>/dev/null || :; done
  wait 2>/dev/null || :
  rm -rf "$T"
}
trap cleanup EXIT INT TERM
fail() { echo "FAIL $*"; grep -v 'nirubar: hits' "$T/bar.err" | tail -10; exit 1; }
ok() { echo "OK   $*"; }
export HOME=$T/home XDG_CONFIG_HOME=$T/home/.config XDG_STATE_HOME=$T/state \
  XDG_CACHE_HOME=$T/cache XDG_RUNTIME_DIR=$T/run NIRUBAR_TRACE_HITS=1 NIRUBAR_NO_UPDATE_CHECK=1
mkdir -p "$XDG_CONFIG_HOME/niruwm" "$T/bin" "$XDG_STATE_HOME" "$XDG_CACHE_HOME"
mkdir -m 700 "$XDG_RUNTIME_DIR"
ln -s "$NR" "$T/bin/niruremote"
printf '#!/bin/sh\nexec sleep 1000\n' > "$T/bin/pw-dump"; chmod +x "$T/bin/pw-dump"
printf '#!/bin/sh\nexit 0\n' > "$T/bin/nirulauncher"; chmod +x "$T/bin/nirulauncher"
export PATH=$T/bin:$PATH
printf '[bar]\nmodules = ["privacy", "remote"]\nicons = false\ntray = false\npopup_timeout_seconds = 0\n' \
  > "$XDG_CONFIG_HOME/niruwm/config.toml"
Xvfb ":$N" -screen 0 1400x400x24 -nolisten tcp -noreset >"$T/xvfb.log" 2>&1 & XVFB=$!
i=0; while [ ! -S "/tmp/.X11-unix/X$N" ]; do i=$((i + 1)); [ "$i" -lt 100 ] || exit 1; sleep 0.05; done
export DISPLAY=":$N"
"$BIN" >/dev/null 2>"$T/bar.err" & BAR=$!
WIN=""; i=0
while [ -z "$WIN" ]; do
  WIN=$(xwininfo -root -tree 2>/dev/null | awk '/"NIRUBAR"/ {print $1; exit}')
  i=$((i + 1)); [ "$i" -lt 100 ] || fail "no bar window"; sleep 0.05
done
sleep 3
CHILD=$(pgrep -P "$BAR" -f 'sessions --watch' | head -1)
[ -n "$CHILD" ] || fail "no real watch child"
sw() { cat /proc/"$1"/task/*/status 2>/dev/null | awk '/ctxt_switches/ {s+=$2} END {print s+0}'; }
a=$(sw "$BAR"); c=$(sw "$CHILD"); sleep 30; a=$(( $(sw "$BAR") - a )); c=$(( $(sw "$CHILD") - c ))
echo "idle 30 s, no session: bar $a context switches, niruremote sessions --watch $c"
ok "real watch child runs, idle measured"

hits() { grep 'nirubar: hits' "$T/bar.err" | tail -1; }
mid() { hits | tr ' ' '\n' | awk -F'[@+]' -v n="$1" '$1 == n {print $2 + int($3 / 2); exit}'; }
wait_for() { what=$1; shift; i=0; until "$@"; do i=$((i + 1)); [ "$i" -lt 80 ] || fail "$what"; sleep 0.1; done; }
shows() { hits | grep -q "$1@"; }
hides() { ! shows "$1"; }

# A client session: a live niruremote process and its record.
"$NR" sessions --watch --json >/dev/null 2>&1 & D1=$!
now=$(date +%s)
printf '{"id":"s-%s","pid":%s,"target":"othala.tail.ts.net","name":"othala","kind":"screen","protocol":"nirux","started":%s,"stats":{"rtt_ms":24,"fps":58,"kbps":3900,"codec":"h264","loss":0}}\n' \
  "$D1" "$D1" "$now" > "$XDG_RUNTIME_DIR/niruremote/.c.tmp"
mv "$XDG_RUNTIME_DIR/niruremote/.c.tmp" "$XDG_RUNTIME_DIR/niruremote/client-$D1.json"
wait_for "the module did not show a real session" shows remote
ok "a real sessions --watch line shows the module"
xdotool mousemove --window "$WIN" "$(mid remote)" 10 click 1; sleep 0.4
xdotool key Down Return
wait_for "Disconnect did not end the session" sh -c "! kill -0 $D1 2>/dev/null"
wait_for "the module stayed" hides remote
D1=""
ok "Disconnect ran the real niruremote disconnect; the module hid"

# A served session.
"$NR" sessions --watch --json >/dev/null 2>&1 & D2=$!
printf '{"id":"h-%s","pid":%s,"from":"100.64.0.9","client":"laptop","kind":"desktop","protocol":"nirux","started":%s,"attached":true}\n' \
  "$D2" "$D2" "$now" > "$XDG_RUNTIME_DIR/niruremote/session-$D2.json"
wait_for "the privacy dot did not show the viewer" shows privacy
ok "the privacy dot shows a real host session"
xdotool mousemove --window "$WIN" "$(mid privacy)" 10 click 1; sleep 0.4
xdotool key Down Return
wait_for "host disconnect did not end it" sh -c "! kill -0 $D2 2>/dev/null"
rm -f "$XDG_RUNTIME_DIR/niruremote/session-$D2.json"
wait_for "the privacy dot stayed" hides privacy
D2=""
ok "Disconnect ran the real niruremote host disconnect"
echo "PASS remote-real"
