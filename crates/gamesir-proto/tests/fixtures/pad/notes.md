# Pad fixtures: hardware checkpoint 1

Captured read-only with `gamesir-probe` on 2026-12-03.

## PID behaviour
- `3537:0575` is the 2.4 GHz dongle on its own, with the pad asleep. It streams all-zero `0x12`
  reports and answers no `0x0F` command.
- When the pad is woken in XInput mode, it re-enumerates as `3537:100b`
  "Xbox 360 Controller for Windows", uniq `00006F64096B22E7`, on `/dev/hidraw11`. The config
  protocol works on this interface.

## Firmware (R9)
- Device firmware is `3.5.2` and dongle firmware is `1.2.1`.
- `3.5.2` is the official C2 ADC package (`GS_C2_ADC_DEVICE_V352`), so the version is known.
- No other process held the node. The active profile was Profile 1.

## Bank images
- `bank-1..5.bin` are 680 bytes each and `bank-32.bin` is 635 bytes. A second read of every
  bank matched the first.
- `node tools/parity/selftest.mjs --decode crates/gamesir-proto/tests/fixtures/pad` decodes
  every bank without throwing. The profile names are empty strings.

## Key state (`keys.bin`)
- The file holds 265 raw 64-byte `0x12` frames, deduplicated from a capture of 2000 frames.
  The capture lasted about 14.7 s, roughly 136 Hz while the pad was awake.
- During the capture the user pressed, in order: A, L4, R4, LT fully, left stick up then right,
  L3.
- Bytes that varied:

  | Bytes | Meaning |
  | --- | --- |
  | 1–2 | left stick |
  | 3–4 | right-stick noise |
  | 5 | values {0, 2, 4, 6, 15, 31, 47, 79, 143} |
  | 6 | values {0, 4} |
  | 8 | LT, analog 0..255 |
  | 10–24 | IMU and timestamp |
  | 36 | 47, probably battery (the JS reads charge from byte 35 and battery from byte 36) |

## Hardware checkpoint 2 (writes, Task 11)
- Run with `gamesir-probe --scratch-test` on 2026-12-03 against `/dev/hidraw11` (`3537:100b`,
  uniq `00006F64096B22E7`, firmware `3.5.2` / dongle `1.2.1`, no other holders).
- Profile 4 (bank 4) and Light (bank 32) only; pre-write backups written before the first op-3.
- Every field family passed `apply` → worker `Save` → `Verified ok` → full-bank `Reread` with only
  its own byte range(s) changed:
  - `name` (`FieldId::Name`): `ok`
  - `keymap` (`FieldId::KeyMap(Button::L4)`): `ok`
  - `motor` (`FieldId::Motor(Motor::Left)`): `ok`
  - `stick_deadzone` (`FieldId::Deadzone(Analog::Stick(Stick::Left))`): `ok`
  - `motion` (`FieldId::MotionOrientation(MotionKind::Aim)`): `ok`
  - `extend` (`FieldId::Extend(Extend::DpadDiagonalLock)`): `ok`
  - `light` (`LightField::Kind(0)` solid + `LightField::Frame { slot: 0, frame: 0, zone: LeftGrip }`): `ok`
- Restore of both Profile 4 and Light 32 from their pre-write backups passed `Verified ok` and
  full-bank `Reread` byte-for-byte equal to the pre-test dumps (`restored`).

## Op-6 ack payloads (R10)
- Captured 19 op-6 write acks across all Profile 4 and Light 32 writes and restores; all 19/19
  shared the exact same 16-byte prefix:
  `10 06 00 00 00 00 00 00 00 00 00 00 00 00 00 00`
- Firmware `3.5.2` sends bare `[0x10, 0x06, 0x00, ...]` without echoing bank, offset, or length.
  `Session` therefore keeps its existing op-6 ack match for in-flight writes/switches, relying on
  `Request::Verify` (op-16 read-back) as the correctness net.
