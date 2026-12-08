#!/bin/sh
# One bar process for every monitor, in a private Xvfb: RandR 1.5 monitors
# (xrandr --setmonitor) give one window each, two monitors on the same
# rectangle (mirrored outputs) give one, and a monitor that is added, moved
# or removed changes the windows in place without a new process. The window
# manager's own list (_NIRUWM_MONITORS with heights) wins over RandR.
# Usage: tests/all-monitors.sh PATH/TO/nirubar   (XVFB_DISPLAY=:62 to choose)
# Its own process group: whatever it starts ends with it (tests/pgroup.sh).
# shellcheck disable=SC1091
. "$(dirname "$0")/pgroup.sh"
set -eu
BIN=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
T=$(mktemp -d)
XVFB=""
BAR=""
cleanup() {
  [ -z "$BAR" ] || kill "$BAR" 2>/dev/null || :
  [ -z "$XVFB" ] || kill "$XVFB" 2>/dev/null || :
  sleep 0.2
  rm -rf "$T"
}
trap cleanup EXIT INT TERM
fail() {
  echo "FAIL: $*" >&2
  cat "$T/bar.log" >&2
  exit 1
}
D=${XVFB_DISPLAY:-:$((40 + $$ % 20))}
N=${D#:}
Xvfb "$D" -screen 0 3840x1080x24 -nolisten tcp -noreset >/dev/null 2>&1 &
XVFB=$!
export DISPLAY=$D
i=0
while [ ! -S "/tmp/.X11-unix/X$N" ]; do
  i=$((i + 1)); [ "$i" -gt 100 ] && fail "Xvfb did not start"
  sleep 0.05
done
mkdir -p "$T/config/niruwm" "$T/bin"
for tool in pw-dump wpctl niructl pactl amixer tailscale; do
  printf '#!/bin/sh\nexit 1\n' > "$T/bin/$tool"
done
chmod +x "$T/bin/"*
cat > "$T/config/niruwm/config.toml" <<'CONFIG'
[bar]
modules = ["workspaces", "layout", "display", "clock"]
icons = false
tray = false
CONFIG
export PATH="$T/bin:$PATH" XDG_CONFIG_HOME="$T/config" HOME="$T" NIRUBAR_NO_SHARE=1
xprop -root -f _NET_CURRENT_DESKTOP 32c -set _NET_CURRENT_DESKTOP 0
xprop -root -f _NET_CLIENT_LIST 32x -set _NET_CLIENT_LIST 0x0

# The geometry of every NIRUBAR window, sorted: "WxH+X+Y" lines.
bars() {
  xwininfo -root -children 2>/dev/null | awk '/"NIRUBAR"/ && !/1x1\+/ {print $(NF-1)}' | sort
}
expect() {
  want=$1; what=$2
  i=0
  while [ "$(bars | tr '\n' ' ')" != "$want" ]; do
    i=$((i + 1))
    [ "$i" -gt 40 ] && fail "$what: want '$want', have '$(bars | tr '\n' ' ')'"
    sleep 0.1
  done
  kill -0 "$BAR" 2>/dev/null || fail "$what: the bar exited"
  echo "ok   $what"
}

xrandr --setmonitor LEFT 1920/508x1080/286+0+0 screen >/dev/null
xrandr --setmonitor RIGHT 1920/508x1080/286+1920+0 none >/dev/null
"$BIN" --all-monitors --position top >"$T/bar.log" 2>&1 &
BAR=$!
expect "1920x28+0+0 1920x28+1920+0 " "two RandR monitors give two bars"
PID=$BAR

# A split monitor: the right half becomes two.
xrandr --delmonitor RIGHT >/dev/null
xrandr --setmonitor RIGHT-A 960/254x1080/286+1920+0 none >/dev/null
xrandr --setmonitor RIGHT-B 960/254x1080/286+2880+0 none >/dev/null
expect "1920x28+0+0 960x28+1920+0 960x28+2880+0 " "a split monitor gets a bar per half"

# Mirrored: two monitors on the same rectangle are one screen.
xrandr --delmonitor RIGHT-A >/dev/null
xrandr --delmonitor RIGHT-B >/dev/null
xrandr --setmonitor MIRROR 1920/508x1080/286+0+0 none >/dev/null
expect "1920x28+0+0 " "mirrored monitors give one bar"
xrandr --delmonitor MIRROR >/dev/null

# The window manager's list (with heights) wins and is followed in place.
xprop -root -f _NIRUWM_MONITORS 8u -set _NIRUWM_MONITORS "$(printf 'A\t0\t0\t1280\t0\t9\t0\ttile\t1080\nB\t1280\t0\t2560\t9\t9\t0\tmonocle\t1080\n')"
expect "1280x28+0+0 2560x28+1280+0 " "the window manager's monitors win"
# An older window manager (eight fields): RandR answers again.
xprop -root -f _NIRUWM_MONITORS 8u -set _NIRUWM_MONITORS "$(printf 'LEFT\t0\t0\t3840\t0\t9\t0\ttile\n')"
expect "1920x28+0+0 " "eight fields fall back to RandR"

[ "$(pgrep -x nirubar | while read -r p; do tr '\0' '\n' < /proc/$p/environ | grep -qx "DISPLAY=$D" && echo "$p"; done | wc -l)" = 1 ] \
  || fail "more than one bar process"
kill -0 "$PID" 2>/dev/null || fail "the process was replaced"

# A second all-monitors bar on the same display refuses to start.
if "$BIN" --all-monitors >"$T/second.log" 2>&1; then
  fail "a second --all-monitors bar started"
fi
grep -q "already running on every monitor" "$T/second.log" || fail "second bar: $(cat "$T/second.log")"
echo "ok   a second all-monitors bar refuses to start"

# A click goes to the window it landed on: the clock panel of the right
# bar opens on the right monitor.
xprop -root -f _NIRUWM_MONITORS 8u -remove _NIRUWM_MONITORS 2>/dev/null || :
xprop -root -remove _NIRUWM_MONITORS 2>/dev/null || :
xrandr --setmonitor RIGHT 1920/508x1080/286+1920+0 none >/dev/null
expect "1920x28+0+0 1920x28+1920+0 " "the right monitor came back"
xwininfo -root -children | awk '/^ +0x/ {print $1}' | sort > "$T/before"
xdotool mousemove 3830 12 click 1
i=0
while :; do
  xwininfo -root -children | awk '/^ +0x/ {print $1}' | sort > "$T/after"
  NEW=$(comm -13 "$T/before" "$T/after")
  [ -n "$NEW" ] && break
  i=$((i + 1)); [ "$i" -gt 30 ] && fail "no panel opened"
  sleep 0.1
done
for w in $NEW; do
  geo=$(xwininfo -id "$w" | awk '/Absolute upper-left X/ {x=$NF} /Width/ {w=$NF} END {print x, w}')
  set -- $geo
  echo "     new window $w x=$1 width=$2"
  # The panel itself (not its screen-wide catch window) sits on the right.
  if [ "$2" -lt 1920 ] && [ "$1" -lt 1920 ]; then
    fail "the clock panel of the right bar opened at x=$1"
  fi
done
echo "ok   a click opens the panel of the window it landed on"
xdotool key Escape
kill "$BAR"; wait "$BAR" 2>/dev/null || :

# The bottom edge on every monitor.
"$BIN" --all-monitors --position bottom >"$T/bar.log" 2>&1 &
BAR=$!
expect "1920x28+0+1052 1920x28+1920+1052 " "bottom bars on every monitor"
echo "PASS all-monitors"
