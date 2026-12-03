#!/usr/bin/env bash
# Installs eyewall for the current user. Never runs sudo: the udev step is printed.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(dirname "$here")"
if [[ $# -ge 1 ]]; then
    bin="$1"
elif [[ -x "$here/eyewall" ]]; then
    bin="$here/eyewall"
else
    bin="$root/target/release/eyewall"
fi
data="${XDG_DATA_HOME:-$HOME/.local/share}"

if [[ ! -x "$bin" ]]; then
    echo "eyewall binary not found at $bin" >&2
    echo "Build it first: cargo build --release --locked -p eyewall" >&2
    exit 1
fi

install -Dm755 "$bin" "$HOME/.local/bin/eyewall"
install -Dm644 "$here/eyewall.desktop" "$data/applications/eyewall.desktop"
install -Dm644 "$here/icon.svg" "$data/icons/hicolor/scalable/apps/eyewall.svg"

command -v update-desktop-database >/dev/null && update-desktop-database "$data/applications" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -qtf "$data/icons/hicolor" || true

cat <<MSG
Installed eyewall to $HOME/.local/bin/eyewall.

To let your user open the controller without root, run these yourself:
  sudo install -Dm644 '$here/70-gamesir.rules' /etc/udev/rules.d/70-gamesir.rules
  sudo udevadm control --reload-rules && sudo udevadm trigger
Then unplug and replug the dongle.
MSG
