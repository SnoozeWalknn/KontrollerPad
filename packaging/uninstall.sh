#!/usr/bin/env bash
# Removes what install.sh installed. Never runs sudo: the udev step is printed.
# Backups under $XDG_DATA_HOME/kontrollerpad are kept.
set -euo pipefail

data="${XDG_DATA_HOME:-$HOME/.local/share}"

rm -f "$HOME/.local/bin/kontrollerpad" \
      "$data/applications/kontrollerpad.desktop" \
      "$data/icons/hicolor/scalable/apps/kontrollerpad.svg"

cat <<MSG
Removed kontrollerpad. Your backups in $data/kontrollerpad/ were kept.

To remove the udev rule too, run these yourself:
  sudo rm /etc/udev/rules.d/70-gamesir.rules
  sudo udevadm control --reload-rules && sudo udevadm trigger
MSG
