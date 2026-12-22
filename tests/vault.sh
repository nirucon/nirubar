#!/bin/sh
# The NIRUVAULT module end to end in a private Xvfb: a fake `niruvault`
# and the agent's bar.json written by this script. Hidden without the file,
# the icon follows the state, the panel lists the projects that need a look,
# and its rows run niruvault.
#
# Usage: tests/vault.sh PATH/TO/nirubar
#   XVFB_DISPLAY=:62   the display to use
#   THEME=niru-noir    the theme
#   SHOTS=DIR          also save screenshots there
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
D=${XVFB_DISPLAY:-:$((962 + $$ % 20))}
Xvfb "$D" -screen 0 1600x900x24 -nolisten tcp -noreset >/dev/null 2>&1 &
PIDS="$PIDS $!"
export DISPLAY=$D
for _ in $(seq 50); do xprop -root >/dev/null 2>&1 && break; sleep 0.1; done

mkdir -p "$T/bin" "$T/config/niruwm/themes" "$T/run/niruvault" "$T/state"
chmod 700 "$T/run"
cp "$HERE/themes/"*.toml "$T/config/niruwm/themes/"
: > "$T/commands"
printf '#!/bin/sh\nprintf "niruvault %%s\\n" "$*" >> "$FAKE/commands"\nexit 0\n' > "$T/bin/niruvault"
chmod +x "$T/bin/niruvault"
cat > "$T/config/niruwm/config.toml" <<CONFIG
theme = "$THEME"
[bar]
modules = ["workspaces", "vault", "clock"]
tray = false
show_title = false
popup_timeout_seconds = 0
CONFIG
HOST_PATH=$(printf '%s\n' "$PATH" | tr ':' '\n' | while IFS= read -r dir; do
  [ -n "$dir" ] && [ ! -e "$dir/niruvault" ] && [ ! -e "$dir/nirulauncher" ] && printf '%s:' "$dir"
done)
export PATH="$T/bin:${HOST_PATH%:}" HOME="$T" XDG_CONFIG_HOME="$T/config" XDG_STATE_HOME="$T/state"
export XDG_RUNTIME_DIR="$T/run" FAKE="$T" NIRUBAR_TRACE_HITS=1 NIRUBAR_NO_UPDATE_CHECK=1 NIRUBAR_NO_SHARE=1
# The agent's pid file names this shell, so the file counts as live.
echo $$ > "$T/run/niruvault/agent.pid"

now=$(date +%s)
state() { # SUMMARY [TRANSFER-JSON] [PROJECTS-JSON]
  transfer=${2:-null}
  projects=${3:-'[{"id":"reaper/TFO 2027","name":"TFO 2027","kind":"project","status":"in-sync"},{"id":"drum-machines","name":"drum-machines","kind":"library","status":"in-sync"}]'}
  printf '{"agent":"0.1.0","host":"othala","server":"nifelheim","enabled":true,"online":true,"paused":false,"summary":"%s","last_sync":%s,"transfer":%s,"held":[],"skipped":[],"messages":[],"projects":%s}\n' \
    "$1" "$((now - 300))" "$transfer" "$projects" > "$T/run/niruvault/bar.json.tmp"
  mv "$T/run/niruvault/bar.json.tmp" "$T/run/niruvault/bar.json"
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
open_panel() {
  x=$(centre "$1")
  [ -n "$x" ] || fail "$1 is not on the bar: $(hits)"
  before=$(grep -c 'nirubar: panel' "$T/bar.log" || :)
  xdotool mousemove "$x" 10 click 1
  wait_for '[ "$(grep -c "nirubar: panel" "$T/bar.log")" -gt "$before" ]' 3 || fail "no panel for $1"
  sleep 0.4
}
shot() { # NAME [panel]
  [ -n "$SHOTS" ] || return 0
  if [ "${2:-}" = panel ]; then
    geo=$(panel | awk '{print $3}')
    px=${geo%%,*}; rest=${geo#*,}; py=${rest%%,*}; rest=${rest#*,}; pw=${rest%%,*}; ph=${rest#*,}
    x0=$(( px > 160 ? px - 160 : 0 ))
    import -window root -crop "$(( pw + 320 ))x$(( py + ph + 8 ))+$x0+0" "$SHOTS/$1.png"
  else
    import -window root -crop 1600x30+0+0 "$SHOTS/$1.png"
  fi
}
commands_have() { grep -q "$1" "$T/commands"; }

# No file: nothing on the bar.
hits | grep -q ' vault@' && fail "vault shown without NIRUVAULT's file"
ok "hidden without the agent's file"

# In sync: the icon appears through the file watch.
state ok
wait_for 'hits | grep -q " vault@"' 5 || fail "vault did not appear: $(hits)"
sleep 0.3
shot vault-bar-ok
open_panel vault
shot vault-panel-ok panel
xdotool key Down Return
wait_for 'commands_have "niruvault sync --background"' 3 || fail "Sync now did not run"
ok "in sync: icon, panel, Sync now"

# Sending, with progress.
state syncing '{"project":"reaper/TFO 2027","dir":"up","done":300000000,"total":800000000}' \
  '[{"id":"reaper/TFO 2027","name":"TFO 2027","kind":"project","status":"uploading"},{"id":"drum-machines","name":"drum-machines","kind":"library","status":"in-sync"}]'
sleep 0.6
shot vault-bar-syncing
open_panel vault
shot vault-panel-syncing panel
xdotool key Escape; sleep 0.3
ok "syncing"

# A conflict and a project open elsewhere: red, the conflict first.
state attention null '[{"id":"reaper/Song","name":"Song","kind":"project","status":"conflict","detail":"changed here and on niruxwork"},{"id":"nirudaw/NIRUX TEST","name":"NIRUX TEST","kind":"project","status":"in-sync","lock":{"host":"niruxwork","app":"nirudaw","since":1,"mine":false}},{"id":"samples","name":"samples","kind":"library","status":"newer"}]'
sleep 0.6
shot vault-bar-attention
open_panel vault
shot vault-panel-attention panel
xdotool key Down Return
wait_for 'commands_have "niruvault window --project reaper/Song"' 3 || fail "the conflict row did not open NIRUVAULT"
ok "attention: the conflict row opens the window"

# Offline and paused.
state offline
sleep 0.6
shot vault-bar-offline
state paused
sleep 0.6
open_panel vault
shot vault-panel-paused panel
xdotool key Down Return
wait_for 'commands_have "niruvault resume"' 3 || fail "Resume did not run"
xdotool key Escape; sleep 0.3
ok "offline and paused"

# Off on this computer: gone again.
printf '{"summary":"off","enabled":false,"projects":[]}\n' > "$T/run/niruvault/bar.json"
wait_for '! hits | grep -q " vault@"' 5 || fail "vault stayed while off"
ok "hidden while off"
