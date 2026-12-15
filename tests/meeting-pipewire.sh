#!/bin/sh
# Automatic meeting mode against a real, private PipeWire (run locally, not
# in CI: it needs pipewire, wireplumber, pw-cat, bwrap and Xvfb).
#
# PipeWire and WirePlumber run in a bubblewrap sandbox with an empty /dev
# (no sound card, no camera) and their own runtime directory, so nothing of
# this computer's audio is seen or touched. NIRUBAR reads that graph with
# its privacy reader and publishes `_NIRUBAR_AUDIO`; NIRUWM switches modes.
# Fake powerprofilesctl and nirunotify record what the modes did.
#
# - pw-cat copied as `helium` records from a virtual microphone: the bar
#   names it (app and binary) and NIRUWM turns meeting mode on, then off
#   again after the recording stops;
# - the same recorder as `reaper` (and `wine64-preloader`) changes nothing.
#
# Usage: tests/meeting-pipewire.sh NIRUBAR NIRUWM_BINDIR
#        (DISPLAY must be a private X server started with -noreset)
# shellcheck disable=SC1091
. "$(dirname "$0")/pgroup.sh"
set -eu
BAR_BIN=$(CDPATH='' cd -- "$(dirname "${1:?usage: meeting-pipewire.sh NIRUBAR NIRUWM_BINDIR}")" && pwd)/$(basename "$1")
WMBIN=$(CDPATH='' cd -- "${2:?usage: meeting-pipewire.sh NIRUBAR NIRUWM_BINDIR}" && pwd)
[ -n "${DISPLAY:-}" ] || { printf 'meeting-pipewire: not-run (no DISPLAY)\n'; exit 0; }
case "$DISPLAY" in :0|:0.0) printf 'meeting-pipewire: refusing to run on :0\n' >&2; exit 2 ;; esac
for p in pipewire wireplumber pw-cat pw-cli bwrap xprop; do
    command -v "$p" >/dev/null 2>&1 || { printf 'meeting-pipewire: not-run (no %s)\n' "$p"; exit 0; }
done

T=$(mktemp -d "${TMPDIR:-/tmp}/meeting-pw.XXXXXX")
PIDS=
cleanup() {
    for p in $PIDS; do kill "$p" 2>/dev/null || :; done
    for p in $PIDS; do wait "$p" 2>/dev/null || :; done
    rm -rf "$T"
}
trap cleanup EXIT HUP INT TERM
mkdir -p "$T/run" "$T/pwconf" "$T/wpconf/wireplumber/wireplumber.conf.d" "$T/bin" "$T/home/.config/niruwm" \
    "$T/state" "$T/s" "$T/backlight" "$T/dev"
chmod 700 "$T/run"
S=$T/s
LOG=$T/calls.log
: > "$LOG"
echo power-saver > "$S/power"
echo off > "$S/dnd"

cat > "$T/pwconf/pipewire.conf" <<'CONF'
context.properties = { core.daemon = true core.name = pipewire-0 support.dbus = false mem.allow-mlock = false }
context.spa-libs = { audio.convert.* = audioconvert/libspa-audioconvert support.* = support/libspa-support }
context.modules = [
  { name = libpipewire-module-protocol-native }
  { name = libpipewire-module-access args = { } }
  { name = libpipewire-module-client-node }
  { name = libpipewire-module-adapter }
  { name = libpipewire-module-link-factory }
  { name = libpipewire-module-metadata }
  { name = libpipewire-module-spa-node-factory }
  { name = libpipewire-module-session-manager }
]
context.objects = [
  { factory = spa-node-factory args = { factory.name = support.node.driver node.name = Dummy-Driver priority.driver = 20000 } }
]
CONF
cat > "$T/wpconf/wireplumber/wireplumber.conf.d/90-test.conf" <<'CONF'
wireplumber.profiles = {
  main = {
    monitor.alsa = disabled
    monitor.alsa-midi = disabled
    monitor.bluez = disabled
    monitor.bluez.seat-monitoring = disabled
    monitor.v4l2 = disabled
    monitor.libcamera = disabled
    support.reserve-device = disabled
    support.portal-permissionstore = disabled
    support.logind = disabled
  }
}
CONF

# The sandbox: an empty /dev, its own runtime directory, no session bus.
sandbox() {
    bwrap --dev-bind / / --dev /dev --die-with-parent \
        env -i HOME="$T/home" PATH=/usr/bin:/bin XDG_RUNTIME_DIR="$T/run" PIPEWIRE_RUNTIME_DIR="$T/run" \
        PIPEWIRE_CONFIG_DIR="$T/pwconf" XDG_CONFIG_HOME="$T/wpconf" XDG_STATE_HOME="$T/state" "$@"
}
pw() { env -i HOME="$T/home" PATH=/usr/bin:/bin XDG_RUNTIME_DIR="$T/run" PIPEWIRE_RUNTIME_DIR="$T/run" "$@"; }

fail() {
    printf 'FAIL: %s\n' "$*" >&2
    printf -- '--- calls ---\n' >&2; tail -n 20 "$LOG" >&2
    printf -- '--- niruwm ---\n' >&2; tail -n 20 "$T/wm.log" >&2 2>/dev/null || :
    printf -- '--- bar ---\n' >&2; tail -n 10 "$T/bar.log" >&2 2>/dev/null || :
    printf -- '--- _NIRUBAR_AUDIO ---\n' >&2; xprop -root _NIRUBAR_AUDIO >&2 2>/dev/null || :
    exit 1
}
ok() { printf 'OK   %s\n' "$*"; }

sandbox pipewire >"$T/pw.log" 2>&1 &
PIDS="$PIDS $!"
i=0
until [ -S "$T/run/pipewire-0" ]; do i=$((i + 1)); [ $i -lt 50 ] || fail 'private pipewire did not start'; sleep 0.1; done
sandbox wireplumber >"$T/wp.log" 2>&1 &
PIDS="$PIDS $!"
sleep 1
pw pw-cli create-node adapter '{ factory.name = support.null-audio-sink node.name = test-mic node.description = "Test microphone" media.class = Audio/Source/Virtual audio.position = [ MONO ] object.linger = true }' >/dev/null ||
    fail 'cannot make the virtual microphone'
sleep 1
pw pw-dump | grep -q '"alsa' && fail 'the private graph sees an ALSA device'
ok 'private PipeWire with a virtual microphone, no devices'

cat > "$T/bin/powerprofilesctl" <<EOF
#!/bin/sh
echo "powerprofilesctl \$*" >> "$LOG"
case "\$1" in
  get) cat "$S/power" ;;
  list) printf '  performance:\n    Driver: fake\n\n  balanced:\n    Driver: fake\n\n  power-saver:\n    Driver: fake\n' ;;
  set) echo "\$2" > "$S/power" ;;
  *) exit 1 ;;
esac
EOF
cat > "$T/bin/nirunotify" <<EOF
#!/bin/sh
echo "nirunotify \$*" >> "$LOG"
[ "\$1" = --dnd ] || exit 0
case "\$2" in
  status) echo "dnd \$(cat $S/dnd)" ;;
  on|off|meeting|hold) echo "\$2" > "$S/dnd"; echo "dnd \$2" ;;
  *) exit 2 ;;
esac
EOF
for f in wpctl ddcutil gammastep; do printf '#!/bin/sh\nexit 1\n' > "$T/bin/$f"; done
chmod 755 "$T/bin"/*
cat > "$T/home/.config/niruwm/config.toml" <<'CFG'
terminal = ["true"]
launcher = ["true"]
[wallpaper]
[bar]
enabled = false
modules = ["privacy", "clock"]
icons = false
tray = false
[nightlight]
mode = "manual"
[studio]
auto_enable = false
[modes.auto_meeting]
start_seconds = 1
end_seconds = 2
CFG
export PATH="$T/bin:$WMBIN:/usr/local/bin:/usr/bin:/bin" NIRUCTL_NO_NOTICES=1 HOME="$T/home" \
    XDG_CONFIG_HOME="$T/home/.config" XDG_STATE_HOME="$T/state" XDG_RUNTIME_DIR="$T/run" \
    PIPEWIRE_RUNTIME_DIR="$T/run" NIRUCTL_BACKLIGHT_DIR="$T/backlight" NIRUCTL_DEV_DIR="$T/dev" \
    NIRUBAR_PRIVACY_DEV="$T/dev"
unset DBUS_SESSION_BUS_ADDRESS PIPEWIRE_REMOTE 2>/dev/null || :
for p in _NIRUWM_DESKTOP_MODE _NIRUWM_MODE_SAVED _NIRU_IDLE_INHIBIT _NET_SUPPORTING_WM_CHECK _NIRUBAR_AUDIO; do
    xprop -root -remove "$p" 2>/dev/null || :
done
"$WMBIN/niruwm" >"$T/wm.log" 2>&1 &
PIDS="$PIDS $!"
i=0
until xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q 'window id'; do
    i=$((i + 1)); [ $i -lt 100 ] || fail 'niruwm did not start'; sleep 0.1
done
"$BAR_BIN" >"$T/bar.log" 2>&1 &
PIDS="$PIDS $!"
i=0
until xprop -root _NIRUBAR_AUDIO 2>/dev/null | grep -q audio_known; do
    i=$((i + 1)); [ $i -lt 100 ] || fail 'the bar did not publish the graph'; sleep 0.1
done

mode_is() { # MODE SECONDS
    i=0
    until "$WMBIN/niructl" mode status --json 2>/dev/null | grep -q "\"active\":\"$1\""; do
        i=$((i + 1)); [ $i -lt $(($2 * 10)) ] || fail "mode is not $1 after $2 s: $("$WMBIN/niructl" mode status 2>&1)"
        sleep 0.1
    done
}
applied() { # MODE: niructl mode apply recorded it
    i=0
    until xprop -root _NIRUWM_MODE_SAVED 2>/dev/null | grep -q "applied=$1\\\\n"; do
        i=$((i + 1)); [ $i -lt 100 ] || fail "mode $1 was not applied"; sleep 0.1
    done
    sleep 0.3
}
mode_stays() { # MODE SECONDS
    i=0
    while [ $i -lt $(($2 * 10)) ]; do
        "$WMBIN/niructl" mode status --json 2>/dev/null | grep -q "\"active\":\"$1\"" ||
            fail "mode left $1: $("$WMBIN/niructl" mode status 2>&1)"
        i=$((i + 1)); sleep 0.1
    done
}
record() { # NAME: pw-cat under that program name records from the virtual microphone
    cp "$(command -v pw-cat)" "$T/$1"
    # env execs the recorder: $! is the recorder itself.
    env -i HOME="$T/home" PATH=/usr/bin:/bin XDG_RUNTIME_DIR="$T/run" PIPEWIRE_RUNTIME_DIR="$T/run" \
        "$T/$1" --record --target test-mic --rate 48000 --channels 1 - >/dev/null 2>"$T/$1.log" &
    REC=$!
    PIDS="$PIDS $REC"
}

record helium
i=0
until xprop -root _NIRUBAR_AUDIO 2>/dev/null | grep -q 'captures.*helium'; do
    i=$((i + 1)); [ $i -lt 100 ] || fail 'the bar does not name helium as a capture'; sleep 0.1
done
ok 'the bar publishes the helium capture'
mode_is meeting 6
applied meeting
"$WMBIN/niructl" mode status --json | grep -q '"source":"auto:call"' || fail 'source is not auto:call'
[ "$(cat "$S/dnd")" = meeting ] || fail "dnd is $(cat "$S/dnd")"
ok 'a call app recording turns meeting mode on (auto:call, DND meeting)'
kill "$REC"; wait "$REC" 2>/dev/null || :
mode_is default 8
applied default
[ "$(cat "$S/dnd")" = off ] || fail "dnd after the call is $(cat "$S/dnd")"
[ "$(cat "$S/power")" = power-saver ] || fail "power after the call is $(cat "$S/power")"
ok 'the recording stops: default again, DND off, power-saver'

for daw in reaper wine64-preloader; do
    record "$daw"
    i=0
    until xprop -root _NIRUBAR_AUDIO 2>/dev/null | grep -q "captures.*$daw"; do
        i=$((i + 1)); [ $i -lt 100 ] || fail "the bar does not name $daw as a capture"; sleep 0.1
    done
    mode_stays default 4
    kill "$REC"; wait "$REC" 2>/dev/null || :
    ok "$daw recording from the microphone does not start meeting mode"
done
printf 'meeting-pipewire: all ok\n'
