#!/bin/sh
# The `xruns` module end to end in a private Xvfb: hidden without a
# warning, a warning sign once `_NIRUWM_XRUNS` (NIRUWM 0.57's session
# daemon, while studio mode is on) holds one, the panel with the count and
# the advice, the text updated in place by a later burst, and Dismiss
# running `niructl studio xruns dismiss` (a fake niructl writes it down and
# removes the property, as the real one does). No session daemon runs.
#
# Usage: tests/xruns.sh PATH/TO/nirubar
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
  || { echo 'xruns: not-run (Xvfb, xdotool or xprop absent)'; exit 0; }
D=${XVFB_DISPLAY:-:$((980 + $$ % 20))}
Xvfb "$D" -screen 0 1600x900x24 -nolisten tcp -noreset >/dev/null 2>&1 &
PIDS="$PIDS $!"
export DISPLAY=$D
for _ in $(seq 50); do xprop -root >/dev/null 2>&1 && break; sleep 0.1; done

mkdir -p "$T/bin" "$T/config/niruwm/themes" "$T/run" "$T/state"
chmod 700 "$T/run"
cp "$HERE/themes/"*.toml "$T/config/niruwm/themes/"
: > "$T/commands"
cat > "$T/bin/niructl" <<'FAKE'
#!/bin/sh
printf "niructl %s\n" "$*" >> "$FAKE/commands"
[ "$*" = "studio xruns dismiss" ] && xprop -root -remove _NIRUWM_XRUNS
exit 0
FAKE
for tool in nirulauncher notify-send; do
  printf '#!/bin/sh\nprintf "%s %%s\\n" "$*" >> "$FAKE/commands"\nexit 0\n' "$tool" > "$T/bin/$tool"
done
chmod +x "$T/bin/"*
cat > "$T/config/niruwm/config.toml" <<CONFIG
theme = "niru-noir"

[bar]
modules = ["workspaces", "awake", "xruns", "clock"]
tray = false
show_title = false
popup_timeout_seconds = 0
CONFIG
HOST_PATH=$(printf '%s\n' "$PATH" | tr ':' '\n' | while IFS= read -r dir; do
  [ -n "$dir" ] && [ ! -e "$dir/nirux" ] && printf '%s:' "$dir"
done)
export PATH="$T/bin:${HOST_PATH%:}" HOME="$T" XDG_CONFIG_HOME="$T/config" XDG_STATE_HOME="$T/state"
export XDG_RUNTIME_DIR="$T/run" FAKE="$T" NIRUBAR_TRACE_HITS=1 NIRUBAR_NO_UPDATE_CHECK=1 NIRUBAR_NO_SHARE=1

# What the session daemon writes: the summary, then the advice.
warning() { # COUNT
  xprop -root -f _NIRUWM_XRUNS 8u -set _NIRUWM_XRUNS "$(printf 'Audio dropouts: %s xruns in 30 s\nalsa_output.usb-Focusrite_Scarlett_4i4 runs a buffer of 256 frames at 48000 Hz (5.3 ms).\nTry a larger buffer, 512 frames: [studio] pipewire_quantum = 512 (Settings, Studio mode), or the DAW'"'"'s own buffer setting. A larger buffer adds latency.' "$1")"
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

# No warning: nothing shown.
hits | grep -q ' xruns@' && fail "xruns shown without a warning"
shot xruns-hidden
ok "hidden without a warning"

warning 4
wait_for 'hits | grep -q " xruns@"' 5 || fail "xruns did not appear: $(hits)"
sleep 0.3
shot xruns-shown
open_panel xruns
panel | grep -q . || fail "no panel"
shot xruns-panel panel
close_panel
ok "a warning sign and its panel"

# A later burst: the same module, new text (the panel shows 9).
warning 9
sleep 0.5
[ "$(hits | tr ' ' '\n' | grep -c '^xruns@')" = 1 ] || fail "more than one warning: $(hits)"
open_panel xruns
shot xruns-panel-updated panel
# The one row: Dismiss.
xdotool key Down Return
wait_for 'grep -q "^niructl studio xruns dismiss$" "$T/commands"' 3 || fail "Dismiss did not run niructl studio xruns dismiss"
wait_for '! hits | grep -q " xruns@"' 5 || fail "xruns stayed after Dismiss"
shot xruns-dismissed
ok "a later burst updates it; Dismiss removes it"

# Studio mode ending (the daemon removes the property): gone as well.
warning 5
wait_for 'hits | grep -q " xruns@"' 5 || fail "xruns did not come back: $(hits)"
xprop -root -remove _NIRUWM_XRUNS
wait_for '! hits | grep -q " xruns@"' 5 || fail "xruns stayed after the property went"
ok "gone when the warning is removed"
echo "PASS: xruns"
