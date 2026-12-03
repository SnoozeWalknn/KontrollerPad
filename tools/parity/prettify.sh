#!/usr/bin/env bash
# Writes tools/parity/main.pretty.js (gitignored) from the pinned official bundle,
# so "prettified line N" references in the plan resolve.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
main_js="${GS_MAIN_JS:-/home/snoozewalknn/gamesir-connect/resources/app/dist/electron/main.js}"
expected=249eb4dd6bcad605471820ef21e83f84e0cde305749b5295ce834979bdd9ea9d
actual="$(sha256sum "$main_js" | cut -d' ' -f1)"
if [[ "$actual" != "$expected" ]]; then
  echo "prettify: $main_js has sha256 $actual, expected $expected" >&2
  exit 1
fi
npx -y prettier@3 --parser babel "$main_js" > "$here/main.pretty.js"
