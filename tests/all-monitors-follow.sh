#!/bin/sh
# A bar process that joins after the leader published (here an
# --all-monitors process beside a --monitor leader) shows the leader's
# volume and microphone at once on every window, without starting its own
# PipeWire reader. Uses a fake pw-dump; never touches the machine's audio.
# Usage: tests/all-monitors-follow.sh PATH/TO/nirubar   (XVFB_DISPLAY=:63 to choose)
# Its own process group: whatever it starts ends with it (tests/pgroup.sh).
# shellcheck disable=SC1091
. "$(dirname "$0")/pgroup.sh"
set -eu
BIN=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
T=$(mktemp -d)
PIDS=""
cleanup() {
  for p in $PIDS; do kill "$p" 2>/dev/null || :; done
  sleep 0.2
  rm -rf "$T"
}
trap cleanup EXIT INT TERM
fail() {
  echo "FAIL: $*" >&2
  for f in "$T"/bar*.log; do echo "--- $f"; cat "$f"; done >&2
  exit 1
}
D=${XVFB_DISPLAY:-:$((40 + $$ % 20))}
Xvfb "$D" -screen 0 2400x900x24 -nolisten tcp -noreset >/dev/null 2>&1 &
PIDS="$PIDS $!"
export DISPLAY=$D
mkdir -p "$T/bin" "$T/config/niruwm"
mkfifo "$T/pw-events"
cat > "$T/graph.json" <<'JSON'
[
 {"id": 40, "type": "PipeWire:Interface:Metadata", "props": {"metadata.name": "default"},
  "metadata": [{"subject": 0, "key": "default.audio.sink", "value": {"name": "speaker"}},
               {"subject": 0, "key": "default.audio.source", "value": {"name": "mic"}}]},
 {"id": 66, "type": "PipeWire:Interface:Node", "info": {"state": "suspended",
  "props": {"media.class": "Audio/Sink", "node.name": "speaker", "node.description": "Test speaker"},
  "params": {"Props": [{"mute": false, "channelVolumes": [0.064, 0.064]}]}}},
 {"id": 65, "type": "PipeWire:Interface:Node", "info": {"state": "suspended",
  "props": {"media.class": "Audio/Source", "node.name": "mic", "node.description": "Test mic"},
  "params": {"Props": [{"mute": false, "channelVolumes": [0.729, 0.729]}]}}}
]
JSON
cat > "$T/bin/pw-dump" <<'EOF'
#!/bin/sh
[ "$1" = --monitor ] || exit 1
printf '%s\n' "$$" >> "$PW_PIDS"
cat "$PW_GRAPH"
exec 3<> "$PW_EVENTS"
while IFS= read -r line <&3; do printf '%s\n' "$line"; done
EOF
for tool in wpctl niructl pactl amixer tailscale; do
  printf '#!/bin/sh\nprintf "%%s %%s\\n" "%s" "$*" >> "$PROBES"\nexit 1\n' "$tool" > "$T/bin/$tool"
done
chmod +x "$T/bin/"*
cat > "$T/config/niruwm/config.toml" <<'CONFIG'
[bar]
modules = ["workspaces", "privacy", "volume", "microphone", "display", "clock"]
icons = false
tray = false
CONFIG
export PATH="$T/bin:$PATH" XDG_CONFIG_HOME="$T/config" HOME="$T"
export PW_PIDS="$T/pw.pids" PW_GRAPH="$T/graph.json" PW_EVENTS="$T/pw-events" PROBES="$T/probes"
export NIRUBAR_TRACE_AUDIO=1 NIRUBAR_NO_UPDATE_CHECK=1
: > "$PROBES"
sleep 1
wait_log() { i=0; while ! grep -q "$2" "$1"; do i=$((i + 1)); [ "$i" -lt 100 ] || fail "$3"; sleep 0.05; done; }
"$BIN" --monitor 0,0,1200,900,LEFT > "$T/bar1.log" 2>&1 &
PIDS="$PIDS $!"
wait_log "$T/bar1.log" 'audio volume=40 ' "leader volume"
wait_log "$T/bar1.log" 'audio input=90$' "leader mic"
sleep 0.5
xrandr --setmonitor L 1200/300x900/225+0+0 screen >/dev/null
xrandr --setmonitor R 1200/300x900/225+1200+0 none >/dev/null
"$BIN" --all-monitors > "$T/bar2.log" 2>&1 &
PIDS="$PIDS $!"
i=0; while [ "$(xwininfo -root -tree 2>/dev/null | grep -c '"NIRUBAR"')" -lt 3 ]; do i=$((i+1)); [ $i -lt 300 ] || fail "follower windows"; sleep 0.01; done
wait_log "$T/bar2.log" 'audio volume=40 ' "follower (all-monitors) volume from the leader's snapshot"
wait_log "$T/bar2.log" 'audio input=90$' "follower (all-monitors) mic from the leader's snapshot"
[ "$(wc -l < "$PW_PIDS")" = 1 ] || fail "follower started its own pw-dump"
echo PASS
