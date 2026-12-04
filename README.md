<p align="center">
  <img src="packaging/icon.svg" alt="KontrollerPad logo" width="84" height="84" />
</p>

<h1 align="center">KontrollerPad</h1>

<p align="center">
  A fast, native Linux configurator for the GameSir Cyclone 2 controller, written in Rust and egui.
</p>

<p align="center">
  <img src="docs/preview.gif" alt="20-second preview of KontrollerPad showing live controller input, visual button mapping, stick curves, triggers, RGB lighting, circularity test, and profile settings" width="900" />
</p>

---

## What is KontrollerPad?

KontrollerPad is a native Linux desktop app for configuring the **GameSir Cyclone 2** controller directly over Linux `hidraw`, replacing the Electron-based official companion app with a lightweight Rust binary.

Instead of rewriting full controller profiles blindly, KontrollerPad stages every edit in memory, computes the exact byte diff against your controller's live flash image, writes only the bytes you changed, and reads them back from hardware to verify the save succeeded.

> **Private repository:** This repository and its releases stay private because the app embeds GameSir's controller line artwork for personal use.

## Features

- **Buttons & Visual Mapper:** Remap all 19 configurable inputs (including `L4` / `R4` back paddles) to controller buttons, mouse clicks/scroll, full keyboard, or numpad keys. Supports multi-button combos (up to 3 outputs), continuous toggle, adjustable turbo (up to 30 Hz), and a visual 30-step paddle macro editor with hold/delay timing, live recording, single/long-press triggers, and loop control.
- **Sticks & Response Curves:** Configure inner/outer deadzones, anti-deadzones, circular vs. Raw square input bounds, stick-to-keyboard/mouse output, and custom 3-point Bezier response curves with live stick telemetry.
- **Triggers & Vibration:** Tune `LT` / `RT` travel ranges, response curves, hair-trigger modes, and independent grip/trigger rumble motor levels with live pull preview.
- **Global RGB Lighting:** Edit all four persistent LED slots across Solid and Animated modes with a live hue wheel, saved custom color swatches, per-zone frame editing, brightness/speed sliders, and hardware animation preview.
- **Motion & Audio:** Configure gyro aiming/tilt activation keys, axes, curves, and 3.5 mm headset volume/mic settings.
- **Controller Test:** Live 21-input press grid, real-time `LT`/`RT` analog bars, and dual-stick rim circularity error readout.
- **Profiles, Presets & Safety:**
  - Edit Profiles `1`–`4`, the `Shift` layer, and global `Lights` without ever forcing Profile 1 on connect.
  - Copy settings between profile slots, save/load local presets, and import/export Cyclone 2 profile JSON.
  - Automatic per-connection hardware backups stored in `~/.local/share/kontrollerpad/backups/` before any first write, restorable directly from Settings.
  - Staged changes survive profile switches and disconnects; saves reject stale bases rather than clobbering changes made on the controller.

See [docs/deviations.md](docs/deviations.md) for the exact compatibility differences from the official app.

## Hardware Support

- **2.4 GHz wireless dongle (`3537:100B`, XInput mode):** Hardware-verified end to end (reads, diff writes, read-back verification, live telemetry, RGB, vibration, macros). If only `3537:0575` appears, the controller is asleep or disconnected; press **Home** to wake it.
- **Wired USB (`3537:101D`, `3537:1053`):** Supported in protocol/discovery, not yet hardware-verified on this unit.
- **Firmware updates:** Intentionally omitted. KontrollerPad blocks all firmware-flashing opcodes in software.

To explore the full UI without a controller attached:

```sh
kontrollerpad --demo
```

## Install

### From a release tarball

Download `kontrollerpad-0.1.0-x86_64-linux.tar.gz` from [Releases](https://github.com/SnoozeWalknn/KontrollerPad/releases/tag/v0.1.0), unpack it, and run:

```sh
./install.sh
```

### From source

```sh
cargo build --release --locked -p kontrollerpad
packaging/install.sh
```

`install.sh` installs the binary to `~/.local/bin/kontrollerpad` plus the desktop launcher and SVG icon under `~/.local/share`. It then prints the two `sudo` commands to install `packaging/70-gamesir.rules` into `/etc/udev/rules.d/` so your user can open the `hidraw` device without root:

```sh
sudo install -Dm644 packaging/70-gamesir.rules /etc/udev/rules.d/70-gamesir.rules
sudo udevadm control --reload-rules && sudo udevadm trigger
```

Unplug and replug the dongle once after installing the udev rule. `packaging/uninstall.sh` removes the binary, launcher, and icon while preserving your profiles and backups.

On Arch Linux, `makepkg -si` builds and installs the package (including the udev rule) from the `PKGBUILD`.

## Workspace Layout

| Crate | Purpose |
| --- | --- |
| `crates/gamesir-proto` | Pure-Rust Cyclone 2 HID packet codec, 680-byte profile and 635-byte lighting maps, diff engine, and protocol state machine |
| `crates/gamesir-hid` | Linux `hidraw` discovery, hot-plug watcher, holder detection, backup manager, and background device worker |
| `crates/kontrollerpad` | Native `eframe`/`egui` desktop UI, interactive controller SVG view, visual mapper modal, presets, and `--demo` mode |

### Diagnostics

```sh
cargo run -p gamesir-hid --bin gamesir-probe
```

Prints the connected controller, firmware versions, active profile, and any other process currently holding the `hidraw` device (read-only).
