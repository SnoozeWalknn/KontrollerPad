// Records the official command builders and reply classifier as parity fixtures.
// Usage: node tools/parity/gen-commands.mjs   (writes crates/gamesir-proto/tests/fixtures/)
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./load.mjs";

const { ia, ga, hn } = load();
const outDir = join(dirname(fileURLToPath(import.meta.url)), "../../crates/gamesir-proto/tests/fixtures");

// Copy out of the vm realm; holes and undefined become 0, padded to 64 bytes.
const pad = (a) => {
  const out = new Array(64).fill(0);
  for (let i = 0; i < a.length; i++) out[i] = a[i] ?? 0;
  if (a.length > 64) throw new Error(`report longer than 64: ${a.length}`);
  return out;
};
const one = (r) => [pad(r)];
const many = (rs) => Array.from(rs, pad);

const BANKS = [1, 2, 3, 4, 5, 32];
const bytes = (n, seed) => Array.from({ length: n }, (_, i) => (i * 7 + seed) & 255);

const commands = [];
const rec = (builder, args, reports) => commands.push({ builder, args, reports });

for (const s of [0, 1, 7, 255]) rec("heartbeat", [s], one(ia.getHeartBeatCommand(s)));
for (const b of BANKS) rec("read_image", [b], many(ia.getReadProfileCommand(b)));
// Rust asserts offset + len <= bank image length, so only in-image ranges are recorded.
const imageLen = (b) => (b === 32 ? 635 : 680);
for (const b of BANKS) {
  for (const [off, len] of [[0, 1], [0, 58], [0, 59], [0, 680], [10, 3], [57, 116], [256, 58], [600, 80], [0, 635], [577, 58]]) {
    if (off + len > imageLen(b)) continue;
    const data = bytes(len, off + b);
    rec("write_range", [b, off, data], many(ia.getWriteProfileCommand(data, b, off)));
  }
  for (const [off, len] of [[0, 1], [0, 58], [0, 680], [5, 117], [300, 59], [0, 635], [622, 58]]) {
    if (off + len > imageLen(b)) continue;
    rec("refresh_range", [b, off, len], many(ia.getRefreshProfileCommandByOffset(b, off, len)));
  }
}
for (const b of [1, 2, 3, 4]) rec("switch_profile", [b], one(ia.getSwitchProfileCommand(b)));
rec("switch_profile", ["Shift"], one(ia.getSwitchProfileCommand("Shift")));
rec("read_fw_version", [], one(ia.getReadFWVersionCommand()));
rec("read_current_profile", [], one(ia.getReadCurrentProfileCommand()));
for (const on of [false, true]) {
  for (const m of [0, 1, 5, 255]) rec("set_light_status", [on, m], one(ia.getSetLightStatusCommand(on, m)));
}
for (const [l, r] of [[0, 0], [100, 50], [255, 1]]) rec("vibrate", [l, r], one(ia.getVibrationCommand(l, r)));
for (const [name, key] of [["L4", hn.Button.FL1], ["R4", hn.Button.FR1]]) {
  for (const t of [0, 1, 2]) rec("set_macro_record", [name, t], one(ia.getSetMacroStatusCommand(key, t)));
}

// Classifier: every op over a neutral body, plus the shapes with special rules.
const classify = [];
const cls = (report) => {
  const kind = ga(report);
  classify.push({ report, js: kind === undefined ? null : kind });
};
for (let op = 0; op < 256; op++) cls(pad([16, op]));
cls(pad([16, 5, 1, 0, 40, 5])); // audio ack shape with e[6..9] = 0
cls(pad([16, 5, 1, 0, 40, 5, 0, 40, 5])); // audio ack per ga's predicate
for (const b of [1, 2, 3, 4, 5]) cls(pad([16, 5, b, 2, 126, 42])); // last 680 frame
cls(pad([16, 5, 32, 2, 68, 55])); // last 635 frame
cls(pad([16, 5, 32, 2, 126, 42])); // 680 sum on Light bank is not complete
cls(pad([16, 5, 1, 2, 68, 55])); // 635 sum on profile bank is not complete
cls(pad([16, 6, 1])); // busy ack
cls(pad([16, 6, 2]));
cls(pad([16, 17, 1, 0, 58, 58]));

mkdirSync(outDir, { recursive: true });
const dump = (name, v) => writeFileSync(join(outDir, name), JSON.stringify(v) + "\n");
dump("commands.json", commands);
dump("classify.json", classify);
console.log(`wrote ${commands.length} command cases, ${classify.length} classify cases`);
