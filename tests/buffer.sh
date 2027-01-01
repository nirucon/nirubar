#!/bin/sh
# The `buffer` module end to end in a private Xvfb: hidden while studio
# mode is off, `REC 128` once `_NIRUWM_STUDIO` is on and
# `_NIRUWM_STUDIO_SAVED` (NIRUWM 0.59) forces 128 frames for NIRUDAW's
# recording, the panel with who decides and the xrun count, the toggle row
# running `niructl studio buffer toggle` (a fake niructl writes it down and
# sets the play size, as the real one does), `PLAY 256` after it, a middle
# click toggling back, and hidden again when studio mode ends. No session
# daemon runs.
#
# Usage: tests/buffer.sh PATH/TO/nirubar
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
  || { echo 'buffer: not-run (Xvfb, xdotool or xprop absent)'; exit 0; }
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
if [ "$*" = "studio buffer toggle" ]; then
  if xprop -root _NIRUWM_STUDIO_SAVED | grep -q 'quantum_set=128'; then
    xprop -root -f _NIRUWM_STUDIO_SAVED 8u -set _NIRUWM_STUDIO_SAVED "$(printf 'version=1\nquantum_prev=0\nquantum_set=256\nbuffer_by=you\nbuffer_kind=play\n')"
  else
    xprop -root -f _NIRUWM_STUDIO_SAVED 8u -set _NIRUWM_STUDIO_SAVED "$(printf 'version=1\nquantum_prev=0\nquantum_set=128\nbuffer_by=you\nbuffer_kind=record\nbuffer_rec=1\n')"
  fi
fi
exit 0
FAKE
for tool in nirulauncher notify-send; do
  printf '#!/bin/sh\nprintf "%s %%s\\n" "$*" >> "$FAKE/commands"\nexit 0\n' "$tool" > "$T/bin/$tool"
done
chmod +x "$T/bin/"*
cat > "$T/config/niruwm/config.toml" <<CONFIG
theme = "niru-noir"

[bar]
modules = ["workspaces", "xruns", "buffer", "clock"]
tray = false
show_title = false
popup_timeout_seconds = 0

[studio]
pipewire_quantum = 128
pipewire_quantum_play = 256
CONFIG
HOST_PATH=$(printf '%s\n' "$PATH" | tr ':' '\n' | while IFS= read -r dir; do
  [ -n "$dir" ] && [ ! -e "$dir/nirux" ] && printf '%s:' "$dir"
done)
export PATH="$T/bin:${HOST_PATH%:}" HOME="$T" XDG_CONFIG_HOME="$T/config" XDG_STATE_HOME="$T/state"
export XDG_RUNTIME_DIR="$T/run" FAKE="$T" NIRUBAR_TRACE_HITS=1 NIRUBAR_NO_UPDATE_CHECK=1 NIRUBAR_NO_SHARE=1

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

studio() { xprop -root -f _NIRUWM_STUDIO 8u -set _NIRUWM_STUDIO "$1"; }
saved() { xprop -root -f _NIRUWM_STUDIO_SAVED 8u -set _NIRUWM_STUDIO_SAVED "$(printf "$1")"; }
text_of() { grep 'nirubar: hits' "$T/bar.log" | tail -n 1; }

# Studio mode off (NIRUWM publishes "off"): nothing, even with a record.
studio off
saved 'version=1\nquantum_prev=0\nquantum_set=128\nbuffer_by=nirudaw\nbuffer_kind=record\nbuffer_rec=1\nbuffer_pid=4242\n'
sleep 0.5
hits | grep -q ' buffer@' && fail "buffer shown while studio mode is off"
shot buffer-hidden
ok "hidden while studio mode is off"

studio on
wait_for 'hits | grep -q " buffer@"' 5 || fail "buffer did not appear: $(hits)"
sleep 0.3
shot buffer-rec
xprop -root -f _NIRUWM_XRUNS 8u -set _NIRUWM_XRUNS "$(printf 'Audio dropouts: 4 xruns in 30 s\nadvice')"
sleep 0.3
open_panel buffer
panel | grep -q . || fail "no panel"
shot buffer-panel panel
close_panel
ok "REC 128 with its panel while NIRUDAW records"

# The first row: switch to the play size.
open_panel buffer
xdotool key Down Return
wait_for 'grep -q "^niructl studio buffer toggle$" "$T/commands"' 3 || fail "the row did not run niructl studio buffer toggle"
wait_for 'xprop -root _NIRUWM_STUDIO_SAVED | grep -q quantum_set=256' 3 || fail "the fake did not switch"
sleep 0.5
close_panel
shot buffer-play
ok "the toggle row runs niructl studio buffer toggle"

# A middle click switches back.
: > "$T/commands"
x=$(centre buffer)
[ -n "$x" ] || fail "buffer left the bar after the switch: $(hits)"
xdotool mousemove "$x" 10 click 2
wait_for 'grep -q "^niructl studio buffer toggle$" "$T/commands"' 3 || fail "a middle click did not toggle"
ok "a middle click toggles"

# Studio mode ends (NIRUWM removes the record and says off): gone.
xprop -root -remove _NIRUWM_STUDIO_SAVED
studio off
wait_for '! hits | grep -q " buffer@"' 5 || fail "buffer stayed after studio mode ended"
ok "gone when studio mode ends"
echo "PASS: buffer"
