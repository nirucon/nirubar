#!/bin/sh
# The `remote` module and the privacy module's remote viewers, end to end in
# a private Xvfb with a fake `niruremote` (or the real one, see below):
#
# - no NIRUREMOTE on PATH: no child process, the module is hidden;
# - NIRUREMOTE appears on PATH: one `sessions --watch --json` child starts
#   (inotify, no polling);
# - a session line shows the module, a stats line recolours it, the panel's
#   Disconnect row runs `niruremote disconnect ID`;
# - a record in the runtime folder makes the privacy dot show the viewer, and
#   its Disconnect row runs `niruremote host disconnect ID`;
# - a watch child that ends is started again (backoff), and none is started
#   once NIRUREMOTE is gone.
#
# Usage: remote-e2e.sh /absolute/path/to/nirubar [OUT_DIR] [DISPLAY_NUMBER]
# OUT_DIR receives screenshots of the bar and the panels.
# Its own process group: whatever it starts ends with it (tests/pgroup.sh).
# shellcheck disable=SC1091
. "$(dirname "$0")/pgroup.sh"
set -eu
BIN=${1:?usage: remote-e2e.sh /absolute/path/to/nirubar [OUT_DIR] [DISPLAY]}
OUT=${2:-}
N=${3:-${XVFB_DISPLAY:-661}}
T=$(mktemp -d)
BAR=""; XVFB=""
cleanup() {
  [ -z "$BAR" ] || kill "$BAR" 2>/dev/null || :
  [ -z "$XVFB" ] || kill "$XVFB" 2>/dev/null || :
  wait 2>/dev/null || :
  rm -rf "$T"
}
trap cleanup EXIT INT TERM
fail() { echo "FAIL $*"; sed 's/^/  bar: /' "$T/bar.err" | grep -v 'nirubar: hits' | tail -20; exit 1; }
ok() { echo "OK   $*"; }

export HOME=$T/home XDG_CONFIG_HOME=$T/home/.config XDG_STATE_HOME=$T/state \
  XDG_CACHE_HOME=$T/cache XDG_RUNTIME_DIR=$T/run FAKE=$T/fake NIRUBAR_TRACE_HITS=1 \
  NIRUBAR_NO_UPDATE_CHECK=1 TZ=UTC
export PATH=$T/bin:$PATH
mkdir -p "$XDG_CONFIG_HOME/niruwm" "$T/bin" "$FAKE" "$XDG_STATE_HOME" "$XDG_CACHE_HOME"
mkdir -m 700 "$XDG_RUNTIME_DIR"
printf '[bar]\nmodules = ["privacy", "remote", "clock"]\nicons = false\ntray = false\npopup_timeout_seconds = 0\n' \
  > "$XDG_CONFIG_HOME/niruwm/config.toml"
# PipeWire stays out of it: a pw-dump that never answers.
printf '#!/bin/sh\nexec sleep 1000\n' > "$T/bin/pw-dump"
printf '#!/bin/sh\nexit 0\n' > "$T/bin/nirulauncher"
chmod +x "$T/bin/pw-dump" "$T/bin/nirulauncher"
: > "$FAKE/watch.lines"
: > "$FAKE/log"
printf '[]\n' > "$FAKE/host.json"
# The fake NIRUREMOTE, installed later (it is not on PATH at first).
cat > "$T/niruremote" <<'EOF'
#!/bin/sh
printf '%s\n' "$*" >> "$FAKE/log"
case "$*" in
  'sessions --watch --json') exec tail -n +1 -f "$FAKE/watch.lines" ;;
  'sessions --json') printf '[]\n' ;;
  'host sessions --json') cat "$FAKE/host.json" ;;
  'disconnect '*|'host disconnect '*) : ;;
  *) echo "niruremote: unknown command" >&2; exit 2 ;;
esac
EOF
chmod +x "$T/niruremote"
if [ -n "${REAL_NIRUREMOTE:-}" ]; then
  echo "note: the module test always uses the fake; REAL_NIRUREMOTE is for remote-real.sh"
fi

Xvfb ":$N" -screen 0 1400x400x24 -nolisten tcp -noreset >"$T/xvfb.log" 2>&1 & XVFB=$!
i=0
while [ ! -S "/tmp/.X11-unix/X$N" ]; do
  i=$((i + 1)); [ "$i" -lt 100 ] || { cat "$T/xvfb.log"; exit 1; }
  sleep 0.05
done
export DISPLAY=":$N"
"$BIN" >"$T/bar.out" 2>"$T/bar.err" & BAR=$!
WIN=""; i=0
while [ -z "$WIN" ]; do
  WIN=$(xwininfo -root -tree 2>/dev/null | awk '/"NIRUBAR"/ {print $1; exit}')
  i=$((i + 1)); [ "$i" -lt 100 ] || fail "no bar window"
  sleep 0.05
done
sleep 1

watchers() { pgrep -P "$BAR" -f 'watch.lines' 2>/dev/null | wc -l; }
hits() { grep 'nirubar: hits' "$T/bar.err" | tail -1; }
# The x of the middle of module NAME in the newest hit line.
mid() { hits | tr ' ' '\n' | awk -F'[@+]' -v n="$1" '$1 == n {print $2 + int($3 / 2); exit}'; }
wait_for() { # DESCRIPTION COMMAND...
  what=$1; shift; i=0
  until "$@"; do
    i=$((i + 1)); [ "$i" -lt 60 ] || fail "$what"
    sleep 0.1
  done
}
shot() { [ -z "$OUT" ] || { mkdir -p "$OUT"; import -window root -crop 1400x400+0+0 "$OUT/$1.png" 2>/dev/null || :; }; }
crop_sum() { import -window "$WIN" "$T/crop.png" 2>/dev/null && md5sum < "$T/crop.png" | cut -c1-12; }

[ "$(watchers)" -eq 0 ] || fail "a watch child runs without NIRUREMOTE"
case "$(hits)" in *remote@*) fail "the module shows without NIRUREMOTE" ;; esac
ok "without NIRUREMOTE: no child process, module hidden"

# Install: write elsewhere, then move into a PATH folder (like install.sh).
cp "$T/niruremote" "$T/bin/.niruremote.new" && mv "$T/bin/.niruremote.new" "$T/bin/niruremote"
wait_for "no watch child after NIRUREMOTE appeared" sh -c "[ \"\$(pgrep -P $BAR -f 'watch.lines' | wc -l)\" -eq 1 ]"
ok "NIRUREMOTE on PATH: one watch child"
case "$(hits)" in *remote@*) fail "the module shows without a session" ;; esac
shot bar-idle

printf '%s\n' '[{"id":"s1","target":"othala","kind":"screen","protocol":"nirux","started":1765270000,"stats":{"rtt_ms":18,"fps":60,"kbps":5200,"codec":"h264","loss":0}}]' >> "$FAKE/watch.lines"
wait_for "the module did not appear for a session" sh -c "grep 'nirubar: hits' '$T/bar.err' | tail -1 | grep -q 'remote@'"
sleep 0.3
good=$(crop_sum)
shot bar-session-good
ok "a session shows the module"

printf '%s\n' '{"id":"s1","stats":{"rtt_ms":320,"fps":14,"kbps":700,"codec":"h264","loss":6}}' >> "$FAKE/watch.lines"
sleep 0.6
poor=$(crop_sum)
[ "$good" != "$poor" ] || fail "a poor link did not change the module"
shot bar-session-poor
ok "a poor link recolours the module"

printf '%s\n' '{"event":"started","session":{"id":"s2","target":"winhost","kind":"screen","protocol":"rdp","stats":{"rtt_ms":40,"fps":30,"kbps":2100,"codec":"rdpgfx"}}}' >> "$FAKE/watch.lines"
sleep 0.6
X=$(mid remote); [ -n "$X" ] || fail "no hit box for remote"
xdotool mousemove --window "$WIN" "$X" 10 click 1
sleep 0.5
shot panel-remote
# The first action row is "Disconnect othala (screen)".
xdotool key Down Return
wait_for "Disconnect did not run" grep -qxF 'disconnect s1' "$FAKE/log"
ok "the panel disconnects a session (niruremote disconnect s1)"
xdotool key Escape 2>/dev/null || :
printf '%s\n' '{"event":"ended","id":"s1"}' '{"event":"ended","id":"s2"}' >> "$FAKE/watch.lines"
wait_for "the module stayed after the sessions ended" sh -c "! grep 'nirubar: hits' '$T/bar.err' | tail -1 | grep -q 'remote@'"
ok "the module hides when the last session ends"

# Host side: a served session's record appears in the runtime folder.
printf '%s\n' '[{"id":"7","user":"niru","from":"laptop","kind":"desktop","started":1765270000}]' > "$FAKE/host.json"
mkdir -p "$XDG_RUNTIME_DIR/niruremote"
printf "{}\n" > "$XDG_RUNTIME_DIR/niruremote/session-7.json"
wait_for "the privacy dot did not show the viewer" sh -c "grep 'nirubar: hits' '$T/bar.err' | tail -1 | grep -q 'privacy@'"
grep -qxF 'host sessions --json' "$FAKE/log" || fail "host sessions was not asked"
X=$(mid privacy)
xdotool mousemove --window "$WIN" "$X" 10 click 1
sleep 0.5
shot panel-privacy
xdotool key Down Return
wait_for "host Disconnect did not run" grep -qxF 'host disconnect 7' "$FAKE/log"
ok "the privacy panel names the viewer and disconnects it (host disconnect 7)"
xdotool key Escape 2>/dev/null || :
printf '[]\n' > "$FAKE/host.json"
rm "$XDG_RUNTIME_DIR/niruremote/session-7.json"
wait_for "the privacy dot stayed" sh -c "! grep 'nirubar: hits' '$T/bar.err' | tail -1 | grep -q 'privacy@'"
asked=$(grep -cxF 'host sessions --json' "$FAKE/log")
ok "the dot goes when the record does ($asked host queries in all)"

# The watch child ends: it is started again after the backoff.
starts=$(grep -cxF 'sessions --watch --json' "$FAKE/log")
pkill -P "$BAR" -f 'watch.lines' || :
wait_for "the watch child was not restarted" sh -c "[ \"\$(grep -cxF 'sessions --watch --json' '$FAKE/log')\" -gt $starts ]"
ok "a watch child that ends is restarted"

# NIRUREMOTE removed: once its child ends, nothing is started again.
rm "$T/bin/niruremote"
pkill -P "$BAR" -f 'watch.lines' || :
sleep 3
[ "$(watchers)" -eq 0 ] || fail "a watch child runs after NIRUREMOTE was removed"
ok "no child once NIRUREMOTE is gone"
kill -0 "$BAR" || fail "the bar died"
echo "PASS remote-e2e"
