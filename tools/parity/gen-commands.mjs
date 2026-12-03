// Records the official command builders, reply classifier and firmware-version parser as parity fixtures.
// Usage: node tools/parity/gen-commands.mjs   (writes crates/gamesir-proto/tests/fixtures/)
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./load.mjs";

const { ia, ga, hn, Tn } = load();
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

// Firmware version strings: report bytes 4..9 (device) and 12..17 (dongle) through `O`.
// Results are recorded as UTF-16 code units so lone surrogates survive JSON.
const units = (s) => Array.from({ length: s.length }, (_, i) => s.charCodeAt(i));
const fw = [];
const fwCase = (device, dongle, len = 64) => {
  const report = pad([16, 10, 0, 0, ...device, 0, 0, 0, ...dongle]).slice(0, len);
  const { fwVersion, dongleVersion } = Tn.resolveFwVersion(report);
  fw.push({ report, device: units(fwVersion), dongle: units(dongleVersion) });
};
const ascii = (s) => Array.from(s, (ch) => ch.charCodeAt(0));
fwCase(ascii("1027\0"), ascii("0310\0"));
fwCase(ascii("10203"), ascii("99999"));
fwCase(ascii(" 1 0\0"), ascii("\0\0\0\0\0"));
fwCase(ascii("\t1\n2\r"), ascii("\v\f 3 "));
fwCase([0xc2, 0xa0, 0x31, 0xc2, 0xa0], [0xe2, 0x80, 0x8b, 0x31, 0x32]); // NBSP; ZWSP leading
fwCase([0x31, 0xe2, 0x80, 0x8b, 0x32], [0x31, 0x32, 0xe2, 0x80, 0x8b]); // ZWSP inside; trailing
fwCase([0xc2, 0x85, 0x31, 0xc2, 0x85], [0xef, 0xbb, 0xbf, 0x31, 0x32]); // NEL; BOM
fwCase([0xe3, 0x80, 0x80, 0x41, 0x42], [0xe2, 0x80, 0xa8, 0x31, 0x20]); // U+3000; U+2028
fwCase([0xe1, 0x9a, 0x80, 0x31, 0x32], [0xe2, 0x80, 0xaf, 0x31, 0x32]); // U+1680; U+202F
fwCase([0xe2, 0x81, 0x9f, 0x31, 0x32], [0xe2, 0x80, 0x8a, 0x31, 0x32]); // U+205F; U+200A
fwCase([0xff, 0x31, 0xc2, 0x31, 0x32], [0xe2, 0x80, 0x31, 0xed, 0xa0]); // invalid UTF-8
fwCase([0xed, 0xa0, 0x80, 0x31, 0x32], [0xf4, 0x90, 0x80, 0x80, 0x31]); // surrogate; > U+10FFFF
fwCase([0xf0, 0x9f, 0x98, 0x80, 0x31], [0x31, 0xf0, 0x9f, 0x98, 0x80]); // astral char
fwCase([0xc3, 0xa9, 0x31, 0x32, 0xc3], [0x31, 0x32, 0x33, 0x34, 0x35]); // é; cut sequence
fwCase(ascii("1027\0"), ascii("0310\0"), 14); // short report: dongle cut
fwCase(ascii("1027\0"), ascii("0310\0"), 6); // short report: both cut

mkdirSync(outDir, { recursive: true });
const dump = (name, v) => writeFileSync(join(outDir, name), JSON.stringify(v) + "\n");
dump("commands.json", commands);
dump("classify.json", classify);
dump("fw_version.json", fw);
console.log(`wrote ${commands.length} command cases, ${classify.length} classify cases, ${fw.length} fw cases`);
