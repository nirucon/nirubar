#!/bin/sh
# Run under xvfb-run. The powerhog module with a fake battery
# (NIRUBAR_POWER_SUPPLY) and a busy loop of our own: hidden on AC, shown on
# battery once the loop has been busy for window_seconds, a panel listing
# it, hidden again on AC. Optional second argument: a folder for the
# screenshots (shown state, open panel).
# Its own process group: whatever it starts ends with it (tests/pgroup.sh).
# shellcheck disable=SC1091
. "$(dirname "$0")/pgroup.sh"
set -eu
BIN=${1:?usage: powerhog-smoke.sh /absolute/path/to/nirubar [shot-dir]}
SHOTS=${2:-}
T=$(mktemp -d)
BAR=""
SPIN=""
stop_bar() { [ -z "$BAR" ] || kill "$BAR" 2>/dev/null || :; [ -z "$BAR" ] || wait "$BAR" 2>/dev/null || :; BAR=""; }
cleanup() {
  stop_bar
  [ -z "$SPIN" ] || kill "$SPIN" 2>/dev/null || :
  rm -rf "$T"
}
trap cleanup EXIT INT TERM
export HOME=$T/home XDG_CONFIG_HOME=$T/home/.config XDG_RUNTIME_DIR=$T/run XDG_STATE_HOME=$T/state
HOST_PATH=$(printf '%s\n' "$PATH" | tr ':' '\n' | while IFS= read -r dir; do
  [ -n "$dir" ] && [ ! -e "$dir/nirux" ] && printf '%s:' "$dir"
done)
export PATH=$T/bin:${HOST_PATH%:}
mkdir -p "$XDG_CONFIG_HOME/niruwm" "$T/bin" "$XDG_RUNTIME_DIR" "$T/ps/BAT0" "$T/ps/AC"
chmod 700 "$XDG_RUNTIME_DIR"
for p in notify-send nirulauncher niructl nirusys; do
  printf '#!/bin/sh\nprintf "%%s %%s\\n" %s "$*" >> "%s/actions"\n' "$p" "$T" > "$T/bin/$p"
  chmod +x "$T/bin/$p"
done
: > "$T/actions"
export NIRUBAR_POWER_SUPPLY=$T/ps NIRUBAR_TRACE_HITS=1 NIRUBAR_NO_NOTICES=1
printf 'Battery\n' > "$T/ps/BAT0/type"
printf '64\n' > "$T/ps/BAT0/capacity"
printf 'Mains\n' > "$T/ps/AC/type"
ac() { # online
  printf '%s\n' "$1" > "$T/ps/AC/online"
  if [ "$1" = 1 ]; then printf 'Charging\n'; else printf 'Discharging\n'; fi > "$T/ps/BAT0/status"
}
ac 1

# The hog: a shell loop under its own name, among the real processes.
# With a screenshot folder the bar reads a made-up /proc instead
# (NIRUBAR_PROC), so no process of the test machine shows in the pictures.
printf '#!/bin/sh\nwhile :; do :; done\n' > "$T/bin/cpu-spinner"
chmod +x "$T/bin/cpu-spinner"
if [ -n "$SHOTS" ]; then
  export NIRUBAR_PROC=$T/proc
  HZ=$(getconf CLK_TCK)
  # name pid cpu-percent wakeups-per-second
  printf '%s\n' 'cpu-spinner 4242 98 40' 'helium 3100 41 860' 'teams 3300 12 420' \
    'pipewire 1800 3 180' 'nextcloud 2200 2 60' 'niruterm 2900 1 20' > "$T/procs"
  # Every second each fake process gets its CPU time and wake-ups.
  (
    n=0
    while :; do
      while read -r name pid cpu wk; do
        mkdir -p "$T/proc/$pid/task/$pid"
        printf '%s (%s) S 1 1 1 0 -1 4194560 0 0 0 0 %s 0 0 0 20 0 1 0 100 0 0\n' \
          "$pid" "$name" $(( n * cpu * HZ / 100 )) > "$T/proc/$pid/stat.new"
        mv "$T/proc/$pid/stat.new" "$T/proc/$pid/stat"
        printf '1 1 %s\n' $(( n * wk )) > "$T/proc/$pid/task/$pid/schedstat"
        printf '/usr/bin/%s\0' "$name" > "$T/proc/$pid/cmdline"
      done < "$T/procs"
      n=$((n + 1))
      sleep 1
    done
  ) & SPIN=$!
else
  "$T/bin/cpu-spinner" & SPIN=$!
fi

cat > "$XDG_CONFIG_HOME/niruwm/config.toml" <<EOF
[bar]
modules = ["workspaces", "powerhog", "battery", "clock"]
tray = false
popup_timeout_seconds = 0
[bar.powerhog]
window_seconds = 4
min_shown_seconds = 0
interval_seconds = 2
EOF
"$BIN" > "$T/bar.log" 2>&1 & BAR=$!
i=0; WIN=""
while [ -z "$WIN" ]; do
  WIN=$(xwininfo -root -tree 2>/dev/null | awk '/"NIRUBAR"/ {print $1; exit}')
  i=$((i + 1)); [ "$i" -lt 100 ] || { cat "$T/bar.log"; exit 1; }
  sleep 0.05
done
shown() { grep 'nirubar: hits' "$T/bar.log" | tail -n 1 | grep -q ' powerhog@'; }

# On AC: hidden, whatever the loop does.
sleep 7
if shown; then echo 'FAIL powerhog shown on AC'; cat "$T/bar.log"; exit 1; fi
echo 'OK   hidden on AC power'

# Unplugged: no uevent comes from a fake tree, so with NIRUBAR_POWER_SUPPLY
# set the sampler looks at it every interval also on AC. Wait for the window
# (4 s) plus a few samples.
ac 0
i=0
until shown; do
  i=$((i + 1)); [ "$i" -lt 150 ] || { echo 'FAIL powerhog never shown on battery'; tail -n 5 "$T/bar.log"; exit 1; }
  sleep 0.2
done
echo 'OK   shown on battery with a busy program'
sleep 0.5
[ -z "$SHOTS" ] || import -window root "$SHOTS/powerhog-shown.png"

HIT=$(grep 'nirubar: hits' "$T/bar.log" | tail -n 1 | tr ' ' '\n' | sed -n 's/^powerhog@\([0-9]*\)+\([0-9]*\)$/\1 \2/p')
set -- $HIT
xdotool mousemove --window "$WIN" $(( $1 + $2 / 2 )) 10 click 1
sleep 1
POP=$(xwininfo -root -tree 2>/dev/null | grep -c '("nirubar" "Nirubar")' || :)
[ "$POP" -ge 2 ] || { echo 'FAIL no panel opened'; xwininfo -root -tree | grep -i niru; exit 1; }
echo 'OK   panel opens'
[ -z "$SHOTS" ] || import -window root "$SHOTS/powerhog-menu.png"
[ ! -s "$T/actions" ] || { echo 'FAIL the panel ran something'; cat "$T/actions"; exit 1; }
xdotool key Escape

# Plugged in again: hidden at the next look (a uevent in real life).
ac 1
i=0
while shown; do
  i=$((i + 1)); [ "$i" -lt 100 ] || { echo 'FAIL powerhog still shown on AC'; exit 1; }
  sleep 0.2
done
echo 'OK   hidden again on AC power'
