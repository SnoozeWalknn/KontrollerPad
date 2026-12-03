# KontrollerPad — native Rust replacement for GameSir Connect (Cyclone 2)

Status: draft, awaiting approval · 2026-12-03

## Intent

The user runs GameSir Connect 1.11.10, a Windows Electron 13 app repacked for
Linux in `~/gamesir-connect`. It is 339 MB, needs an `iconv-lite` patch, a glibc
`sem_t` LD_PRELOAD shim (`semt8.so`), a sandbox-fallback launcher, and is pinned
to Electron ≤20 by `ffi-napi`. The user's verdict: "poorly coded". They want a
better app overall — correct, fast, small, no hacks — for the controller they
own. Success = they uninstall the Electron repack and lose nothing they use.

## Goals

- Full feature parity with the official app **for the GameSir Cyclone 2 only**
  (user's choice). Everything the official app's C2 path can read or write:
  - Profiles: read all, switch active, rename, save, reset, back-to-last,
    shift layer (`ShiftProfileNumber` 5), current-profile index
    (`CurrentOfProfileNumber` 48).
  - Button mapping incl. back buttons FL1/FR1, `CanMappingKeys` set, turbo,
    toggle-on-press, macros (on-pad step lists; record on/off via paddles),
    shift (`extend_module.shift_en/shift_value`).
  - Sticks: deadzone and anti-deadzone, response curve, output remap
    (other stick / mouse / wheel), axis inversion; triggers. Stick calibration
    is **not** offered: the official C2 path has no calibration handler.
  - Motors: left/right/LT/RT strength, vibration test.
  - Audio: volume, mic mute, mic sensitivity, mixer, per-profile audio enable.
  - Motion sensor: aim and tilt.
  - Lighting: light profiles (`LightProfileNumber` 32), 5 animations × 8
    frames × 5 RGB zones, light on/off, RGB state read.
  - Extend settings: D-pad diagonal lock, report-rate gears, XInput/Switch
    ABXY swap.
  - Live input view (gamepad key-state report `0x12`, incl. battery level and
    charge state at bytes 35–36), firmware version read, heartbeat/connection
    status, hot-plug.
- All four C2 config PIDs (VID `0x3537` / 13623, usage page `0xFFF0`):
  `0x101D` wired, `0x102A` wireless, `0x1053` wired ADC, `0x100B` wireless
  (dongle). The pad currently enumerates as `3537:0575` through the 2.4 GHz
  dongle (user, 2026-12-03; no firmware update since 2026-11-29, when the
  official app saw it as `0x100B`); see Unknowns.
- Runs unprivileged on Linux via the existing `70-gamesir.rules` (uaccess).
- Wire encoding identical to the official app for every field the app writes
  and every command it sends; decoding identical for every field it reads.
  Fields the user did not edit are never rewritten (see Fidelity rule).

## Non-goals

- Other GameSir models (Cyclone 3, Nova, T3, G7, Tarantula…).
- Firmware/DFU updates, **including "quick update"** (`reqQuickUpdate`, bytes
  `[15,23,85,136]`, drives the UDisk upgrade dialog — it is a flash, not a
  profile operation). *My call:* the Linux repack never supported them, a bad
  flash can brick the pad, and the user is on current firmware. The protocol
  crate must not contain or send these commands; adding them later is a new
  design.
- Cloud, account, Aliyun upload, telemetry, auto-updater, Chinese UI, i18n.
- Windows/macOS builds.

## Anti-goals (failure even if it "works")

- Writing any byte sequence to the pad that has not passed parity tests.
- Needing root, setuid helpers, LD_PRELOAD, or any Node/Electron at runtime.
- UI freezing or stuttering during HID I/O.
- Rewriting settings the user did not touch, or copying a known official bug
  onto the pad.
- Losing a user's on-pad profile without a recoverable backup.

## Constraints

- Rust stable (host has 1.99.1). Linux x86_64, CachyOS, KDE Wayland.
- Source of truth for the protocol: `~/gamesir-connect/resources/app/dist/electron/main.js`
  (minified webpack bundle, 604 092 bytes). Must not be modified; the parity
  harness pins it by SHA-256.
- Prior art to reuse: `~/Projects/lumen/src/gamesir.rs` — hidraw discovery and
  lighting writes on report `0x0F`, replies on `0x10`, confirmed on hardware.
  Bank `0x20` lighting layout there must agree with the ported codec; if they
  disagree, the official codec wins and the discrepancy is recorded.
- lumen may hold the same hidraw node and rewrite lighting bank `0x20`
  concurrently. Every hidraw reader sees every input report.
- Node v26 is available on the host for the parity harness (dev-time only).

## Protocol map (from recon of prettified `main.js`)

Line numbers refer to `npx prettier@3 --parser babel main.js` output (32 280
lines). All of it is the C2 path; ~2 000 lines total.

| Lines | Symbol | Role |
|---|---|---|
| 10 507–10 540 | `En.Values` | Packet constants: `EveryPacketStartIndex` 5, `EveryPacketLength` 680, `EveryOutPacketLength` 58, `LightProfilePacketLength` 635, per-module lengths (Name 32, FunData 32, Mapping 7, FunctionKey 159, Stick 32, Trigger 28, Motor 6, Audio 5, Sensor 33, FW version 8). Tagged `ProductType: T7` — shared with T7 lineage. |
| 10 541–10 564 | `Rn`, `In` | Button order for mapping packets; mouse/wheel target ids |
| 10 565–10 660 | `vn` | `parseRawProfileToAppProfile` / `parseAppProfileToRawProfile` (raw module fields ↔ app model) |
| 10 683–10 859 | `Tn` | `toModel` / `fromModel`: packets ↔ raw profile |
| 11 172–11 282 | `ia` | Command builders: heartbeat, quick update, read current profile, read FW version, read profile, read RGB, set light status, set macro status, switch profile, vibration |
| 11 283–11 331 | `ra` | IPC event names (feature inventory) |
| 11 713–11 780 | `va` | Second `fromModel` (lighting packets) |
| 11 880–12 548 | `class Ha` | C2 device proxy: receive dispatch, profile read/write sequencing, record assembly, heartbeat, gamepad state parse |
| 29 675–29 760 | `Yp[0]` | C2 descriptor: mapping tables, `CanMappingKeys`, modes/PIDs/usage page |

## Approaches considered

1. **Static port** — hand-port the codec. Fast; misread offsets surface only as
   mis-mapped buttons on the pad.
2. **Traffic capture** — log node-hid traffic while clicking through the
   official app. Ground truth, but only for what gets clicked; tedious.
3. **Port + automated cross-check** — port the codec, then run the original JS
   codec under Node on identical inputs and require byte-identical output both
   directions, then round-trip real profiles read from the pad.

**Picked: 3** (user, 2026-12-03). It is the only option that catches a wrong
offset before it reaches the controller, and the complaint is about the app's
engineering, not its byte format, so exact fidelity is the target.

## Fidelity rule

*My call* (user delegated: "do what's best"): **the pad's bytes win over the
official app's save behavior.** The builder check found that the official
codec is lossy on decode→encode, so copying it would change settings on every
Save. Rules:

1. The app keeps the raw profile image read from the pad. Saving computes the
   new image by applying only user-edited fields onto that raw image; untouched
   bytes are written back unchanged (or not written at all, where the protocol
   allows partial writes).
2. Each edited field is encoded exactly as the official codec encodes it
   (parity-tested). Decoding for display is parity-tested too.
3. Known official bugs are fixed, not copied, and each fix is listed in
   `docs/deviations.md` with the JS location and a regression test:
   - Curve-point rounding drift (`Math.round` decode/encode asymmetry) — no
     drift on untouched points.
   - Disabled `stick_en` / `dead_en` / `linear_module_en` / `map_en` coming back
     enabled; motion `active_axis` 0 saved as 2; motor values snapped to
     0/25/50/75/100; turbo speed zeroed when disabled; unknown mapping values
     dropped — all preserved as read unless edited.
   - Names over 32 UTF-8 bytes shifting the image to 679 bytes — names are
     truncated on a UTF-8 boundary to fit the fixed field; image length is
     invariant (680) and asserted before every write.
   - Forced switch to Profile 1 on connect when on Shift / index > 4 — the
     app never changes the active profile unless the user asks.
4. Edits that the official UI can only express in quantized steps (e.g. motor
   25% steps) may be shown that way, but a value read off the pad is displayed
   and preserved exactly.

## Design (decided)

### Workspace

*My call*, so lumen can reuse the protocol later:

- `gamesir-proto` — pure, no I/O, no UI deps. Constants, typed `Profile` and
  module structs, packet builders, report parsers, codec
  (`packets ↔ RawProfile ↔ Profile`). Typed errors (`thiserror`). Fully unit-
  and parity-tested.
- `gamesir-hid` — hidraw transport: discovery by VID/PID + vendor usage page
  from the report descriptor (`HIDIOCGRDESC`), open non-blocking, write
  `EveryOutPacketLength` reports, reply reassembly, hot-plug. Direct hidraw like
  lumen; no hidapi/libusb C dependency. *My call:* every reply is matched to its
  outstanding request (opcode, bank, address, length) before use; unmatched
  reports are discarded, never spliced into a profile image. The official app
  places replies by offset alone, which corrupts images if lumen or another
  reader is active. The app detects other processes holding the node
  (`/proc/*/fd`) and shows a non-blocking warning.
- `kontrollerpad` — eframe/egui GUI binary. All HID I/O on a dedicated device
  thread; UI talks to it over channels and never blocks on the device.

### Parity harness (`tools/parity/`)

- Node script loads the pinned original `main.js` with a stubbed `electron`
  (and any other native requires), reaches the webpack module registry, and
  exposes `En`, `vn`, `Tn`, `va`, `ia` without editing the bundle. If the
  registry cannot be reached cleanly, extracting those modules verbatim (byte
  ranges, pinned) into a harness file is acceptable.
- Generates fixtures: for a seeded corpus of app profiles (defaults, every
  enum value per field, min/max/boundary per numeric field, random mixes) and
  every command builder × argument class, record JS outputs. Fixtures are
  committed JSON; regeneration is a documented script that requires the
  original `main.js` path.
- Rust tests assert: per-field encode bytes identical; decode structurally
  identical; command bytes identical. Where the official codec is lossy, the
  test asserts parity for the edited-field path and the Fidelity-rule
  preservation for untouched fields. A field without parity coverage keeps its
  write path disabled in the app.

### Hardware verification

The user is present for hardware testing (power, mode changes, button presses,
calibration). Test device: Cyclone 2 via 2.4 GHz dongle, `3537:0575`.

1. Read-only first: read every profile slot, light profile, FW version and RGB
   state off the pad; decode in Rust; compare displayed values to the
   official app on the same pad; re-encode with no edits and require identity
   with the raw read (Fidelity rule 1 makes this hold).
2. Before the app's first write to any slot, save the raw slot bytes to
   `~/.local/share/kontrollerpad/backups/<serial-or-pid>/<timestamp>/`; offer
   restore from the UI.
3. Write tests use **Profile 4** as the scratch slot (user, 2026-12-03): back
   up, write each field class, read back, compare, restore original. Lighting
   write tests use light profile 32 with the same backup/restore, with lumen
   stopped.

### UI (approved 2026-12-03 from `mockup/preview.mp4`, source `mockup/index.html`)

The mockup is the visual reference; match it. Information architecture keeps
the official pages (Buttons, Sticks, Triggers, Vibration, Lights, Motion,
Audio, Settings) so nothing is hard to find.

- **Signature:** the window's ambient glow is the pad's current grip-light
  colour (radial glow behind the controller, tinted shell). It follows live
  edits and profile switches. This is the one bold element; everything else
  stays quiet.
- **Controller:** the official C2 vector art (`mockup/c2.svg`) restyled as
  line art on the night background; parts are individually styled: pressed =
  brass fill, selected = signal-red stroke, live stick cap moves. Grip lights
  are drawn as glowing strokes in the light colour. Part index map:
  `GROUPS` in `mockup/index.html`.
- **Tokens:** night `#17121c`, deck `#201929`, seam `#342a3f`, ink `#d9d2e3`,
  dim `#9a90a8`, brass `#d8bf7e` (accent), signal `#ff5a4a` (edited/live),
  ok `#7fd49b`. Fonts (OFL, embedded): Chakra Petch 500/600 for wordmark,
  headings and numbers; IBM Plex Sans for UI text. Sentence case, no all-caps
  labels, no middle-dot meta strings.
- **Layout:** header (wordmark, connection state, profile segmented control
  1–4 + Shift); stage with the controller, L4/R4 leader labels and the page
  tabs under it; right inspector (380 px) for the current page; footer change
  tray (count, one chip per staged change, Revert, Save to Profile N).
- **Press to pick** (new, not in the official app): on the Buttons page a
  physical press (key-state report `0x12`) selects that button.
- **Sticks:** live plot with trail; points inside the inner deadzone render
  dim; deadzone ring updates while dragging.
- **Lights:** hue ring + brightness + Solid/Animated.
- **Save:** no modal. The Save button becomes the progress bar (Writing →
  Checking → Saved to Profile N); the tray states that only the staged
  changes were written.
- Edits stage locally and apply on Save; immediate controls (vibration test,
  light on/off, profile switch) apply at once, as in the official app.

### Packaging

Single release binary, `.desktop` entry, icon, and the existing
`70-gamesir.rules`. Replaces `~/gamesir-connect` once the user confirms parity.

## Unknowns the builder must resolve (with evidence)

- Whether `0x0575` is a dongle PID unknown to app 1.11.10 or a mode the pad
  is in. Builder check found a single HID interface carrying a `0xFFF0` config
  collection (out `0x0F`, in `0x10`/`0x12`, 63 bytes), so the config channel is
  likely reachable; confirm by reading FW version, then one profile read-only,
  before anything else. If the FW version is newer than what 1.11.10 targets,
  stop and report before porting further.
- Command set (resolved): C2 uses `ia` commands enter/exit config (1/2),
  write (3), read (4), switch (7), FW version (9), current profile (11),
  RGB/light status (13), refresh (16), macro status (22), vibration (32),
  heartbeat (242). Excluded: upgrade (252), quick update (23), set device id
  (3 @ 0x039E), calibration (253; unused by the C2 path).
- Turbo and macros (resolved): both live in the profile image
  (`KeyProfiles[*].key.turbo`, `KeyProfiles[*].macro`), encoded by `Tn`;
  macro recording toggles via command 22.
- Profile export/import (resolved): not offered for C2 (clipboard handlers
  exist only for other models); out of scope.

## Left to the builder

Crate/binary naming beyond the working name, widget choices, hot-plug
mechanism (inotify on `/dev` vs udev netlink vs sysfs poll), egui version,
fixture corpus size, logging setup.
