#!/bin/sh
# One file, two programs.
#
# NIRUWM and NIRUBAR read the same ~/.config/niruwm/config.toml, and both are
# strict about unknown fields so a typo is caught rather than ignored. That
# makes a setting that only one of them knows a session that will not start:
# 0.14.0 put the bar's `weather_latitude` under `[bar]`, and NIRUWM refused the
# whole file, so the desktop never came up. This script is the check that
# catches it before a release does.
#
#   sh tests/config-agreement.sh BINDIR
set -eu

BINDIR="${1:?usage: config-agreement.sh BINDIR}"
HERE="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
HOME=$(mktemp -d)
export HOME
export XDG_CONFIG_HOME="$HOME/.config"
mkdir -p "$XDG_CONFIG_HOME/niruwm/themes"
cp "$HERE/config.example.toml" "$XDG_CONFIG_HOME/niruwm/config.toml"
cp "$HERE/themes/niru-noir.toml" "$XDG_CONFIG_HOME/niruwm/themes/"

fail() { echo "FAIL $*"; exit 1; }
ok() { echo "OK   $*"; }

# The example, exactly as shipped.
"$BINDIR/nirubar" --check-config >/tmp/agree-bar.out 2>&1 ||
  { cat /tmp/agree-bar.out; fail "nirubar refuses config.example.toml"; }
"$BINDIR/niruwm" --check-config >/tmp/agree-wm.out 2>&1 ||
  { cat /tmp/agree-wm.out; fail "niruwm refuses config.example.toml"; }
ok "config.example.toml is accepted by both programs"

# NIRUWM writes workspace layouts into [monitors] and every [[monitors.profiles]]
# entry. The bar must load that file: if it does not, it stops starting after
# the first workspace layout change.
layouts="$XDG_CONFIG_HOME/niruwm/config.toml.layouts"
awk '
  { print }
  !done && $0 == "[monitors]" { print "layouts = [\"tile\", \"monocle\"]"; done = 1 }
' "$XDG_CONFIG_HOME/niruwm/config.toml" > "$layouts"
cat >> "$layouts" <<'EOF'

[[monitors.profiles]]
name = "DP-2"
workspaces = ["1", "2"]
primary = false
layouts = ["fibonacci", "tile"]
EOF
cp "$layouts" "$XDG_CONFIG_HOME/niruwm/config.toml"
"$BINDIR/nirubar" --check-config >/tmp/agree-bar.out 2>&1 ||
  { cat /tmp/agree-bar.out; fail "nirubar refuses the layouts NIRUWM writes"; }
"$BINDIR/niruwm" --check-config >/tmp/agree-wm.out 2>&1 ||
  { cat /tmp/agree-wm.out; fail "niruwm refuses its own generated layouts"; }
ok "generated workspace layouts load in both programs"

# Leave the generated profile out again: the next section appends ordinary
# top-level settings, which would otherwise land inside that table.
awk '
  /^\[\[monitors.profiles\]\]$/ { skip = 1; next }
  skip && /^[[:space:]]*\[/ { skip = 0 }
  !skip { print }
' "$XDG_CONFIG_HOME/niruwm/config.toml" > "$layouts"
cp "$layouts" "$XDG_CONFIG_HOME/niruwm/config.toml"

# Every top-level and [bar] key the bar knows, written out the way a person
# would, and handed to the window manager. Values are deliberately ordinary.
cat >>"$XDG_CONFIG_HOME/niruwm/config.toml" <<'EOF'

# A bar setting belongs to the bar, but the file is shared.
weather_latitude = 59.33
weather_longitude = 18.07
graph_width = 32
EOF

"$BINDIR/nirubar" --check-config >/tmp/agree-bar.out 2>&1 ||
  { cat /tmp/agree-bar.out; fail "nirubar refuses its own settings"; }
"$BINDIR/niruwm" --check-config >/tmp/agree-wm.out 2>&1 ||
  { cat /tmp/agree-wm.out; fail "niruwm refuses a bar setting"; }
ok "the window manager accepts every setting the bar knows"

# The window manager setting that stopped every bar once (0.16.0): a field
# only NIRUWM reads, written by the installer at the top level.
cat >>"$XDG_CONFIG_HOME/niruwm/config.toml" <<'EOF'

restore_session = true
EOF
"$BINDIR/nirubar" --check-config >/tmp/agree-bar.out 2>&1 ||
  { cat /tmp/agree-bar.out; fail "nirubar refuses restore_session"; }
"$BINDIR/niruwm" --check-config >/tmp/agree-wm.out 2>&1 ||
  { cat /tmp/agree-wm.out; fail "niruwm refuses restore_session"; }
ok "restore_session is accepted by both"

# Every top-level field of the window manager, with a value of the right kind,
# written where the bar must also accept it. A field added later without the
# bar knowing it fails here instead of at a user's login.
cat >>"$XDG_CONFIG_HOME/niruwm/config.toml" <<'EOF'

bar_height = 28
border_width = 2
browser = ["firefox"]
font_size = 15.0
gap = 8
launcher = ["nirulauncher", "--apps"]
master_ratio = 0.55
terminal = ["kitty"]
terminal_alt = ["alacritty"]
EOF
"$BINDIR/nirubar" --check-config >/tmp/agree-bar.out 2>&1 ||
  { cat /tmp/agree-bar.out; fail "nirubar refuses a window-manager field"; }
ok "every window-manager field is accepted by the bar"

# And the other direction: a window-manager setting must not upset the bar.
cat >>"$XDG_CONFIG_HOME/niruwm/config.toml" <<'EOF'

[scratchpad]
command = ["kitty", "--class", "scratchpad"]
hide_on_focus_loss = false
EOF
"$BINDIR/nirubar" --check-config >/tmp/agree-bar.out 2>&1 ||
  { cat /tmp/agree-bar.out; fail "nirubar refuses a window-manager section"; }
ok "the bar accepts every section the window manager knows"

# NIRUBAR 0.45's workspace view, a table inside [bar] that NIRUWM must
# accept too, with a key a later NIRUBAR might add.
cat >>"$XDG_CONFIG_HOME/niruwm/config.toml" <<'EOF2'

[bar.workspaces]
show = "occupied"
style = "retro"
animate = false
icons = ["web", "ai", "terminal", "\uf0ac"]
words = ["w", "ai1"]
future_key = 1
EOF2
"$BINDIR/nirubar" --check-config >/tmp/agree-bar.out 2>&1 ||
  { cat /tmp/agree-bar.out; fail "nirubar refuses [bar.workspaces]"; }
"$BINDIR/niruwm" --check-config >/tmp/agree-wm.out 2>&1 ||
  { cat /tmp/agree-wm.out; fail "niruwm refuses [bar.workspaces]"; }
ok "[bar.workspaces] is accepted by both"

# NIRUBAR 0.46/0.47's power hog thresholds, the same way.
cat >>"$XDG_CONFIG_HOME/niruwm/config.toml" <<'EOF2'

[bar.powerhog]
enabled = true
cpu_percent = 40
wakeups = 300
sustain_seconds = 60
window_seconds = 180
clear_percent = 30
min_shown_seconds = 90
interval_seconds = 10
ignore = ["reaper"]
future_key = 1
EOF2
"$BINDIR/nirubar" --check-config >/tmp/agree-bar.out 2>&1 ||
  { cat /tmp/agree-bar.out; fail "nirubar refuses [bar.powerhog]"; }
"$BINDIR/niruwm" --check-config >/tmp/agree-wm.out 2>&1 ||
  { cat /tmp/agree-wm.out; fail "niruwm refuses [bar.powerhog]"; }
ok "[bar.powerhog] is accepted by both"
