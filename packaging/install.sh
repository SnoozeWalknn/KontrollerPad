#!/usr/bin/env bash
# Installs kontrollerpad for the current user. Never runs sudo: the udev step is printed.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(dirname "$here")"
if [[ $# -ge 1 ]]; then
    bin="$1"
elif [[ -x "$here/kontrollerpad" ]]; then
    bin="$here/kontrollerpad"
else
    bin="$root/target/release/kontrollerpad"
fi
data="${XDG_DATA_HOME:-$HOME/.local/share}"

if [[ ! -x "$bin" ]]; then
    echo "kontrollerpad binary not found at $bin" >&2
    echo "Build it first: cargo build --release --locked -p kontrollerpad" >&2
    exit 1
fi

install -Dm755 "$bin" "$HOME/.local/bin/kontrollerpad"
install -Dm644 "$here/kontrollerpad.desktop" "$data/applications/kontrollerpad.desktop"
install -Dm644 "$here/icon.svg" "$data/icons/hicolor/scalable/apps/kontrollerpad.svg"

printf 'Installed kontrollerpad to %s.\n\n' "$HOME/.local/bin/kontrollerpad"
echo "To let your user open the controller without root, run these yourself:"
printf '  sudo install -Dm644 %q /etc/udev/rules.d/70-gamesir.rules\n' "$here/70-gamesir.rules"
echo "  sudo udevadm control --reload-rules && sudo udevadm trigger"
echo "Then unplug and replug the dongle."
