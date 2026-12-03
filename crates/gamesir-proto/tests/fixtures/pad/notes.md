# Pad fixtures: hardware checkpoint 1

Captured read-only with `gamesir-probe` on 2026-12-03.

- Interface: `/dev/hidraw11`, `3537:0575`, "Guangzhou Chicken Run Network Technology Co., Ltd.
  GameSir-Cyclone 2", USB interface 0, empty `uniq`. The report descriptor has a top-level
  collection on usage page `0xFFF0` with input reports `0x10`, `0x12` and output report `0x0F`
  (63 data bytes each).
- Other holders of the node: none.
- Result: **no reply**. The pad streams report `0x12` at about 1 kHz (all-zero payload with no
  buttons held), but no report `0x10` arrived for a heartbeat (op 242), firmware read (op 9),
  active-profile read (op 11) or image read (op 4, bank 1). Both 64-byte padded writes and
  short writes (as node-hid sends them) were accepted by the kernel and went unanswered.
- `0x0575` is not in the official app's C2 table: its `ConfigModePid`s are `0x101D`, `0x102A`,
  `0x10B3` and `0x100B` (prettified line 29723 onward). The dongle may need a different mode to
  expose the configuration protocol.
- No bank images, firmware strings or active profile were captured; `bank-*.bin` are absent.
- Op-6 ack payloads cannot be observed read-only (reads answer with op 5); ack capture is
  deferred to Task 11.
