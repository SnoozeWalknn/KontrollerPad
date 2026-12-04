# KontrollerPad

A native Linux configurator for the GameSir Cyclone 2 controller. It replaces
the official GameSir Connect app.

**Private.** This repository and its releases are private and must stay that
way: the app embeds GameSir's controller artwork, which is for personal use
only.

## What it does

- Works with the Cyclone 2 only.
- Edits the four profiles, the Shift layer and the lights.
- Remaps buttons to gamepad, keyboard and mouse outputs, with turbo and editable paddle macros.
- Tunes both sticks and triggers: deadzones, output ranges, response curves and hair-trigger modes.
- Configures motion controls and global lighting, including animation frames, speed and playback preview.
- Renames profiles, chooses the Shift button and stages targeted resets before saving.
- Saves only the changes you make, then reads them back to check they stuck.
- Backs up each profile before its first write in every connection, under
  `$XDG_DATA_HOME/kontrollerpad/backups/` (`~/.local/share/kontrollerpad/backups/` by
  default). Restore a backup from Settings.
- Never changes the active profile unless you ask.
- Keeps edits staged when a profile changes on the controller, and waits for fresh data after reconnecting.
- Does not update firmware. Use the official app for that.

It behaves differently from the official app in a few places, mostly where the
official app rewrites settings you did not touch. See
[docs/deviations.md](docs/deviations.md).

## Connecting

Plug in the 2.4 GHz dongle and put the pad in XInput mode. The pad answers as
`3537:100B`. If kontrollerpad only sees `3537:0575`, the dongle is alone or the pad is
asleep: press Home.

The USB cable is also supported (`3537:101D` and `3537:1053`), but it is untested on this pad.

To try the app without a controller, run `kontrollerpad --demo`.

## Install

Build and install for your user:

```sh
cargo build --release --locked -p kontrollerpad
packaging/install.sh
```

This puts `kontrollerpad` in `~/.local/bin` and the launcher and icon in
`~/.local/share`. It then prints the two `sudo` commands that install the udev
rule so your user can open the controller; run them yourself.
`packaging/uninstall.sh` removes what `install.sh` installed and keeps your
backups.

On Arch you can build a package with `makepkg -si` instead; it installs the
udev rule as well. The `PKGBUILD` builds the tagged release `v0.1.0` from the
private repository, so it works once that release exists.

## Diagnostics

`cargo run -p gamesir-hid --bin gamesir-probe` prints the connected pad, its
firmware, the active profile and any other program holding the device. It only
reads from the pad. (Its `--scratch-test` mode writes to Profile 4 and the
lights; it is a developer check, not something you need.)
