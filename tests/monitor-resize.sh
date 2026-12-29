#!/bin/sh
# The bar follows a monitor that is replaced by a wider one, in a private
# Xvfb: the laptop panel (eDP-1, 1920 wide) gives way to an external
# 3440x1440 screen (DP-1), the way `xrandr --output DP-1 --auto --output
# eDP-1 --off` does on a laptop: one RandR monitor leaves and another,
# wider one arrives. (Xvfb cannot change its screen size, so the screen is
# 5360x1440 throughout and only the RandR 1.5 monitors change.) The bar's window must be 3440 wide and drawn to its
# right edge (the clock at the right end), not only its old 1920 pixels,
# and back again when the panel returns. A second, new monitor beside the
# first gets its own drawn bar. Screenshots of each step go to SHOTS
# (default: the test's temporary folder, removed at the end).
# Usage: tests/monitor-resize.sh PATH/TO/nirubar [SHOTS]
# Needs: Xvfb with RandR 1.5, xrandr, xprop, xwininfo, ImageMagick (import, convert).
# Its own process group: whatever it starts ends with it (tests/pgroup.sh).
# shellcheck disable=SC1091
. "$(dirname "$0")/pgroup.sh"
set -eu
BIN=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
T=$(mktemp -d)
SHOTS=${2:-$T/shots}
mkdir -p "$SHOTS"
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
D=${XVFB_DISPLAY:-:$((60 + $$ % 20))}
N=${D#:}
Xvfb "$D" -screen 0 5360x1440x24 -nolisten tcp -noreset >/dev/null 2>&1 &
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
modules = ["workspaces", "layout", "clock"]
icons = false
tray = false
CONFIG
export PATH="$T/bin:$PATH" XDG_CONFIG_HOME="$T/config" HOME="$T" NIRUBAR_NO_SHARE=1
xprop -root -f _NET_CURRENT_DESKTOP 32c -set _NET_CURRENT_DESKTOP 0
xprop -root -f _NET_NUMBER_OF_DESKTOPS 32c -set _NET_NUMBER_OF_DESKTOPS 5
xprop -root -f _NET_CLIENT_LIST 32x -set _NET_CLIENT_LIST 0x0

bars() {
  xwininfo -root -children 2>/dev/null | awk '/"NIRUBAR"/ && !/1x1\+/ {print $(NF-1)}' | sort
}
expect() {
  want=$1; what=$2
  i=0
  while [ "$(bars | tr '\n' ' ')" != "$want" ]; do
    i=$((i + 1))
    [ "$i" -gt 50 ] && fail "$what: want '$want', have '$(bars | tr '\n' ' ')'"
    sleep 0.1
  done
  kill -0 "$BAR" 2>/dev/null || fail "$what: the bar exited"
  echo "ok   $what"
}
# How many pixel columns of the bar row (the top 28 pixels) in X0..X1 hold
# something other than the most common colour there (the background).
inked() { # NAME X0 X1
  sleep 0.6
  import -window root "$SHOTS/$1.png"
  convert "$SHOTS/$1.png" -crop "$(($3 - $2))x28+$2+0" +repage "$T/crop.png"
  bg=$(convert "$SHOTS/$1.png" -crop "$(($3 - $2))x28+$2+0" +repage -format %c histogram:info:- |
    sort -rn | awk 'NR == 1 { print $3 }')
  convert "$T/crop.png" -fill black -opaque "$bg" -fill white +opaque black \
    -scale "$(($3 - $2))x1!" -format '%[fx:mean*w]' info:
}
drawn_to() { # NAME X0 X1 WHAT
  ink=$(inked "$1" "$2" "$3")
  awk -v v="$ink" 'BEGIN { exit !(v >= 1) }' || fail "$4: nothing drawn in x $2..$3 (shot $1.png)"
  echo "ok   $4 (ink in x $2..$3: $ink)"
}

# Xvfb's one output ("screen") belongs to the monitor that stands for the
# connected screen, so its own screen-wide monitor does not show.
xrandr --setmonitor eDP-1 1920/344x1080/194+0+0 screen >/dev/null
"$BIN" --all-monitors --position top >"$T/bar.log" 2>&1 &
BAR=$!
expect "1920x28+0+0 " "the laptop panel has its bar"
drawn_to 1-panel 1600 1920 "the panel's bar is drawn at its right end"

# DP-1 on, eDP-1 off: a wider screen in its place.
xrandr --setmonitor DP-1 3440/800x1440/335+0+0 screen >/dev/null
xrandr --delmonitor eDP-1 >/dev/null
expect "3440x28+0+0 " "the external screen's bar is 3440 wide"
drawn_to 2-external 3100 3440 "the external screen's bar is drawn to its right end"

# A second screen beside it: its own bar, drawn too.
xrandr --setmonitor eDP-1 1920/344x1080/194+3440+0 none >/dev/null
expect "1920x28+3440+0 3440x28+0+0 " "a second screen gets its own bar"
drawn_to 3-both 5040 5360 "the second screen's bar is drawn at its right end"
drawn_to 3-both 3100 3440 "the first screen's bar is still drawn at its right end"

# Back to the panel alone.
xrandr --delmonitor eDP-1 >/dev/null
xrandr --setmonitor eDP-1 1920/344x1080/194+0+0 screen >/dev/null
xrandr --delmonitor DP-1 >/dev/null
expect "1920x28+0+0 " "back on the panel alone"
drawn_to 4-panel 1600 1920 "the panel's bar is drawn at its right end again"

# The same switch in one step, as NIRUWM publishes it (_NIRUWM_MONITORS,
# which wins over RandR): the panel's line is replaced by the external
# screen's in a single change, so every monitor the bar knew is gone at once.
wm() { xprop -root -f _NIRUWM_MONITORS 8u -set _NIRUWM_MONITORS "$(printf "$1")"; }
wm 'eDP-1\t0\t0\t1920\t0\t9\t0\ttile\t1080\n'
expect "1920x28+0+0 " "NIRUWM: the panel"
drawn_to 5-wm-panel 1600 1920 "NIRUWM: the panel's bar is drawn at its right end"
wm 'DP-1\t0\t0\t3440\t0\t9\t0\ttile\t1440\n'
expect "3440x28+0+0 " "NIRUWM: the external screen in one step"
drawn_to 6-wm-external 3100 3440 "NIRUWM: the external screen's bar is drawn to its right end"
wm 'DP-1\t0\t0\t3440\t0\t9\t0\ttile\t1440\neDP-1\t3440\t0\t1920\t9\t9\t0\ttile\t1080\n'
expect "1920x28+3440+0 3440x28+0+0 " "NIRUWM: both screens"
drawn_to 7-wm-both 5040 5360 "NIRUWM: the panel beside it is drawn at its right end"
wm 'eDP-1\t0\t0\t1920\t0\t9\t0\ttile\t1080\n'
expect "1920x28+0+0 " "NIRUWM: the panel alone again"
drawn_to 8-wm-panel 1600 1920 "NIRUWM: the panel's bar is drawn at its right end again"
kill -0 "$BAR" 2>/dev/null || fail "the bar exited"
echo "PASS monitor-resize"
