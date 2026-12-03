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

## Deferred
- Op-6 ack payloads cannot be observed read-only, because reads answer with op 5. Ack capture
  is deferred to Task 11.
