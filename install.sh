#!/usr/bin/env bash
# Installs Gryzoń for the current user. Run it again to update.
#   ./install.sh              program, menu entry, udev rule and the Omarchy bar widget
#   ./install.sh --uninstall  removes all of that, keeps your preferences
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"

id=io.github.qwerpik.gryzon
data="${XDG_DATA_HOME:-$HOME/.local/share}"
plugins="${XDG_CONFIG_HOME:-$HOME/.config}/omarchy/plugins"
rule=/etc/udev/rules.d/70-gryzon.rules

if [[ ${1:-} == --uninstall ]]; then
  if [[ -d $plugins/qwerpik.gryzon ]]; then
    omarchy plugin remove qwerpik.gryzon --yes
  fi
  rm -f ~/.local/bin/gryzon "$data/applications/$id.desktop" "$data/icons/hicolor/scalable/apps/$id.svg"
  [[ ! -e $rule ]] || sudo rm "$rule"
  echo "Removed."
  exit
fi

# A release archive has the program next to this script; a checkout builds it.
binary=./gryzon
if [[ ! -x $binary ]]; then
  cargo build --release --locked
  binary=${CARGO_TARGET_DIR:-target}/release/gryzon
fi

# Renamed into place, so a running copy keeps its file.
mkdir -p ~/.local/bin
install -m755 "$binary" ~/.local/bin/.gryzon.new
mv ~/.local/bin/.gryzon.new ~/.local/bin/gryzon
# The bar starts the new one within seconds.
pkill -f '^gryzon watch$' || true
install -Dm644 packaging/$id.desktop "$data/applications/$id.desktop"
install -Dm644 packaging/$id.svg "$data/icons/hicolor/scalable/apps/$id.svg"
if command -v update-desktop-database >/dev/null; then update-desktop-database "$data/applications"; fi

if ! cmp -s packaging/70-gryzon.rules "$rule"; then
  echo "The udev rule needs your password (sudo):"
  sudo install -Dm644 packaging/70-gryzon.rules "$rule"
  sudo udevadm control --reload
  sudo udevadm trigger --subsystem-match=hidraw --action=change
fi

if command -v omarchy >/dev/null; then
  plugin=$plugins/qwerpik.gryzon
  if [[ ! -d $plugin ]]; then
    mkdir -p "$plugin"
    cp -r omarchy-plugin/qwerpik.gryzon/. "$plugin/"
    # Only the first time: where it sits afterwards is up to you. The shell needs a moment
    # to find a new plugin.
    omarchy-shell shell reloadPlugins >/dev/null || true
    placed=
    for _ in {1..10}; do
      if omarchy bar put qwerpik.gryzon --section right 2>/dev/null; then placed=1 && break; fi
      sleep 0.5
    done
    [[ -n $placed ]] || echo "Could not reach the bar. Later: omarchy bar put qwerpik.gryzon --section right"
  elif ! diff -rq omarchy-plugin/qwerpik.gryzon "$plugin" >/dev/null; then
    rm -r "$plugin"
    mkdir -p "$plugin"
    cp -r omarchy-plugin/qwerpik.gryzon/. "$plugin/"
    # The running shell keeps the old widget in memory.
    omarchy restart shell
  fi
fi

echo "Installed. Start it from the menu or with: gryzon"
[[ :$PATH: == *":$HOME/.local/bin:"* ]] || echo "Note: ~/.local/bin is not in your PATH."
