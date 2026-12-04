# KontrollerPad 0.1.0

**Private build: contains GameSir artwork.** This release and the repository are
private. Do not share the binary.

## What works

- Cyclone 2 only, through the 2.4 GHz dongle in XInput mode (`3537:100B`). If
  only `3537:0575` shows up, the dongle is alone or the pad is asleep: press
  Home.
- The USB cable is also supported (`3537:101D` and `3537:1053`), but it is
  untested on this pad.
- Editing the four profiles, the Shift layer and the lights.
- Button mapping to gamepad, keyboard, numpad, and mouse outputs via both quick
  pickers and a visual mapping modal, with multi-button combos (up to 3),
  toggle/continuous trigger, adjustable turbo, and editable L4/R4 paddle macro
  steps, timing, and loop options.
- Stick and trigger curves, deadzones, output limits, raw stick input,
  stick-to-keys/mouse output, hair-trigger modes, and live controller feedback
  (including both analog sticks, triggers, and a dedicated Controller Test view
  with stick circularity error readout).
- Profile names, profile copy across slots, local preset library with official
  Cyclone 2 JSON import/export, the Shift button, targeted resets, vibration
  motor controls, motion settings, and global lighting with four LED slots,
  saved custom swatches, editable animation frames, speed, and playback preview.
- Saving only the changes you make, each checked by reading it back.
- A backup of each profile before its first write in every connection, under
  `$XDG_DATA_HOME/kontrollerpad/backups/` (`~/.local/share/kontrollerpad/backups/` by
  default), restorable from Settings.
- `kontrollerpad --demo` to try the app without a controller.
- Staged changes survive profile switches and disconnects. Save waits for fresh
  controller data after reconnecting and rejects a stale base instead of
  overwriting settings changed elsewhere.

Not included: firmware updates. Use the official app for those.

## Install

From the release tarball, unpack it and run:

```sh
./install.sh
```

From a source checkout:

```sh
cargo build --release --locked -p kontrollerpad
packaging/install.sh
```

`install.sh` installs `kontrollerpad` to `~/.local/bin` and the launcher and icon to
`~/.local/share`, then prints the udev commands to run with `sudo`, like these:

```sh
sudo install -Dm644 70-gamesir.rules /etc/udev/rules.d/70-gamesir.rules
sudo udevadm control --reload-rules && sudo udevadm trigger
```

Unplug and replug the dongle afterwards. `uninstall.sh` (in the tarball or `packaging/`) removes what
`install.sh` installed and keeps your backups. On Arch, `makepkg -si` builds
and installs a package from the `v0.1.0` tag, udev rule included.

## Differences from the official app

- Untouched settings keep their exact stored values, including curve points,
  disabled settings, unknown mappings and profile names.
- The app never forces Profile 1 when the controller reports another profile.
- A failed save keeps your staged edits; a successful save is checked by
  reading the written bytes back.
- “Play animation” previews the selected animation frame; it is not a global
  light-power switch.

The full [compatibility differences](https://github.com/SnoozeWalknn/KontrollerPad/blob/v0.1.0/docs/deviations.md)
are documented in the private repository.
