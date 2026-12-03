// Records the official profile codec (`Tn.fromBytes` / `Tn.fromModel`, prettified 10683-10859, with
// `vn` 10565-10660 and its helpers 5314-5960) field by field, as parity fixtures for `profile::FieldId`.
// Usage: node tools/parity/gen-fields.mjs
//   writes, under crates/gamesir-proto/tests/fixtures/:
//   fields/{name,motor,audio,extend,keys,macro,analog}.json  records { base, path, value, diff, js_value }
//   fields/bases.json        the base images, their js_noop, and every field as fromBytes reads it
//   fields/keycodes.json     [code, name] for every code `Pn.getButtonKey` knows
//   fields/name_decode.json  [32 name bytes, ProfileName] for names a base image cannot hold
//   app_paths.json           sorted leaf paths of fromBytes over every base and every record's js_bytes
//
// For each base image and each field f (named by its app-profile path) and value class v:
//   js_bytes = Tn.fromModel(set(Tn.fromBytes(base), f, v))
//   js_value = get(Tn.fromBytes(js_bytes), f)
// `js_bytes` is stored as its difference from `js_noop = Tn.fromModel(Tn.fromBytes(base))`, so a record's
// `diff` is exactly the set of bytes the official codec changes when only f changes. The Rust tests
// require `FieldId::byte_ranges()` to equal the union of those bytes.
//
// Controller descriptor (second argument of fromBytes/fromModel): both only store it in `Ln`
// (prettified 10688, 10765) and nothing reads `Ln`, so `{}` is passed.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./load.mjs";

const { Tn, hn } = load();
const fixtures = join(dirname(fileURLToPath(import.meta.url)), "../../crates/gamesir-proto/tests/fixtures");
const outDir = join(fixtures, "fields");

const LEN = 680;
const plain = (x) => JSON.parse(JSON.stringify(x)); // out of the vm realm; NaN becomes null
const decode = (bytes) => plain(Tn.fromBytes(bytes.slice(), {}));
const encode = (model) => Array.from(Tn.fromModel(model, {}));
const hex = (a) => Buffer.from(a).toString("hex");

const getPath = (o, path) => path.split(".").reduce((x, k) => (x === undefined ? x : x[k]), o);
const setPath = (o, path, v) => {
  const keys = path.split(".");
  const last = keys.pop();
  const parent = keys.reduce((x, k) => x[k], o);
  if (!(last in parent)) throw new Error(`no such app-profile path: ${path}`);
  parent[last] = plain(v);
};

const isByte = (b) => Number.isInteger(b) && b >= 0 && b <= 255;

// Deterministic xorshift32.
let state = 0x2545f491;
const rand = (n) => {
  state ^= state << 13; state >>>= 0;
  state ^= state >>> 17;
  state ^= state << 5; state >>>= 0;
  return state % n;
};

// ---- Base images -------------------------------------------------------------------------------
// Pad dumps from hardware checkpoint 1, plus two synthetic images that reach the lossy decode paths.
const utf8Name = (s) => {
  const b = Array.from(Buffer.from(s, "utf8"));
  if (b.length > 32) throw new Error("synthetic name too long");
  return b.concat(new Array(32 - b.length).fill(0));
};
const bases = [];
for (const id of [1, 2, 3, 4, 5]) {
  bases.push({ name: `pad bank-${id}`, img: Array.from(readFileSync(join(fixtures, `pad/bank-${id}.bin`))) });
}
{
  // Random bytes everywhere. The name stays valid UTF-8 (whitespace-padded, so it shows the trim) because
  // an invalid name re-encodes longer than 32 bytes and shifts the whole JS image (see deviations).
  const img = Array.from({ length: LEN }, () => rand(256));
  img.splice(0, 32, ...utf8Name("  Zufällig 😀\u3000"));
  img[176 + 7] |= 1; img[176 + 10] = 200; // FL1 macro on, step count above 30
  img[335 + 7] |= 1; img[335 + 10] = 7; // FR1 macro on, 7 steps
  bases.push({ name: "random", img });
}
{
  // Pad bank 2 with modules the official app reads as off: stick_en, map_en and both hair triggers clear,
  // and an active_axis with neither low bit. (A clear dead_en or linear_module_en makes the official
  // app re-derive the curve from other bytes; `fidelity.rs` covers those.)
  const img = bases[1].img.slice();
  for (const s of [550, 582]) { img[s] = 0; img[s + 20] = 0; } // sticks: stick_en, map_en
  for (const m of [614, 647]) { img[m + 2] = 4; img[m + 21] = 0; } // motion: active_axis, map_en
  for (const t of [494, 522]) img[t + 12] = 0x7f; // quick_trigger_status without bit 7
  bases.push({ name: "modules off", img });
}
{
  const img = new Array(LEN).fill(0xff);
  img.splice(0, 32, ...new Array(32).fill(0));
  bases.push({ name: "all 0xff", img });
}
for (const b of bases) {
  if (b.img.length !== LEN) throw new Error(`${b.name}: ${b.img.length} bytes`);
}

// ---- Fields ------------------------------------------------------------------------------------
// C2 `CanMappingKeys` (descriptor Yp[0], prettified ~29690). PS is in the image but not editable there.
const BUTTONS = ["CRO", "CIR", "SQU", "TRI", "L1", "L2", "L3", "R1", "R2", "R3", "Up", "Under", "Left", "Right", "FL1", "FR1", "Sel", "Sta", "Camera"];
const BYTE_CLASSES = [0, 1, 2, 3, 50, 100, 127, 128, 254, 255];
const BOOL_CLASSES = [false, true];

const steps = (n, f) => Array.from({ length: n }, (_, i) => f(i));
// Codes that are all known, nonzero and distinct from the image byte they replace.
const STEP_KEYS = ["CRO", "KB_A", "MS_LEFT_CLICK", "KB_SPACE", "Up", "R2", "KB_NUM_9", "Mute", "Shift", "NC"];
const MACRO_CLASSES = [
  { isPressToTrigger: false, cycle: false, cycleTime: 0, steps: [] },
  { isPressToTrigger: false, cycle: false, cycleTime: 0, steps: [{ key: "CRO", hold: 100, delay: 50 }] },
  {
    isPressToTrigger: true, cycle: true, cycleTime: 0x1234,
    steps: [{ key: "KB_LCTRL", hold: 30, delay: 0 }, { key: "KB_C", hold: 300, delay: 1000 }, { key: "MS_WHEEL_DOWN", hold: 1, delay: 65535 }],
  },
  {
    // Every byte of the macro block nonzero and unlike any base: 30 steps, 16-bit times.
    isPressToTrigger: true, cycle: false, cycleTime: 65535,
    steps: steps(30, (i) => ({ key: STEP_KEYS[i % STEP_KEYS.length], hold: 0x0101 * (i + 2), delay: 0x0203 * (i + 1) })),
  },
  { isPressToTrigger: false, cycle: true, cycleTime: 500, steps: steps(30, () => ({ key: "", hold: 0, delay: 0 })) },
  { isPressToTrigger: true, cycle: true, cycleTime: 1, steps: [] },
];
const KEYMAP_CLASSES = [
  [], ["CRO"], ["KB_A"], ["MS_WHEEL_UP"], ["NC"], ["Mute"], ["L2", "R2"],
  ["KB_LCTRL", "KB_LSHIFT", "KB_ESC"], ["FL1", "FR1", "PS"],
];
const NAME_CLASSES = [
  "", "A", "Profile 1", "  padded  ", "ABCDEFGHIJKLMNOPQRSTUVWXYZ012345", "Ünïcødé", "游戏手柄配置",
  "😀😀😀😀😀😀😀😀", "a\u0000b", "\u3000\u00a0x\u2028", "   ",
];

// ---- Analog inputs: sticks, triggers, motion (prettified 5314-5398, 5481-5565, 5623-5648) ----
const STICKS = ["Left", "Right"];
const MOTIONS = ["Aim", "Tilt"];
const TRIGGERS = ["L2", "R2"];
const ANALOGS = [...STICKS.map((s) => `Sticks.${s}`), ...TRIGGERS.map((t) => `KeyProfiles.${t}`), ...MOTIONS.map((m) => `Motion.${m}`)];
const dz = (beginDeadzone, endDeadzone, beginAntiDeadzone, endAntiDeadzone) => ({ beginDeadzone, endDeadzone, beginAntiDeadzone, endAntiDeadzone });
// The official defaults (resetProfile, prettified ~12020-12100) and ranges that move every dead and curve byte.
const DEADZONE_CLASSES = [dz(10, 100, 0, 100), dz(5, 95, 0, 100), dz(0, 100, 0, 100), dz(20, 80, 30, 70), dz(1, 99, 2, 98), dz(0, 255, 0, 255), dz(12, 90, 7, 93)];
const pts = (...p) => p.map(([x, y]) => ({ x, y }));
const CURVE_CLASSES = [
  { type: 0, curvature: 100, points: pts([25, 25], [50, 50], [75, 75]) },
  { type: 1, curvature: 50, points: pts([30, 20], [55, 60], [90, 95]) },
  { type: 2, curvature: 0, points: pts([40, 10], [60, 40], [80, 70]) },
  { type: 3, curvature: 1, points: pts([33, 33], [66, 66], [99, 99]) },
  { type: 128, curvature: 254, points: pts([20, 5], [45, 30], [70, 50]) },
  { type: 255, curvature: 255, points: pts([50, 50], [51, 51], [52, 52]) },
];
const HAIR_CLASSES = [
  { enabled: false, mode: 1, beginRange: 1, endRange: 100 },
  { enabled: true, mode: 1, beginRange: 10, endRange: 90 },
  { enabled: true, mode: 2, beginRange: 0, endRange: 255 },
  { enabled: true, mode: 0, beginRange: 5, endRange: 6 },
  { enabled: true, mode: 3, beginRange: 255, endRange: 254 },
];
const wheel = (outline, up, under, left, right) => ({ outline, up, under, left, right });
const OUTPUT_CLASSES = [
  { outputType: 1, reverseHorizontal: false, reverseVertical: false, cross: 0, axisRatio: 50, mouseDpi: 50, wheelMapping: wheel("", "", "", "", "") },
  { outputType: 2, reverseHorizontal: true, reverseVertical: false, cross: 1, axisRatio: 0, mouseDpi: 100, wheelMapping: wheel("CRO", "KB_W", "KB_S", "KB_A", "KB_D") },
  { outputType: 3, reverseHorizontal: false, reverseVertical: true, cross: 2, axisRatio: 100, mouseDpi: 0, wheelMapping: wheel("KB_SPACE", "Up", "Under", "Left", "Right") },
  { outputType: 4, reverseHorizontal: true, reverseVertical: true, cross: 255, axisRatio: 255, mouseDpi: 255, wheelMapping: wheel("NC", "MS_WHEEL_UP", "MS_WHEEL_DOWN", "Mute", "L2") },
  { outputType: 0, reverseHorizontal: false, reverseVertical: false, cross: 128, axisRatio: 7, mouseDpi: 9, wheelMapping: wheel("KB_ESC", "KB_NUM_9", "MS_LEFT_CLICK", "R2", "FL1") },
];

const families = {
  name: [{ path: "ProfileName", values: NAME_CLASSES }],
  motor: ["leftMotor", "rightMotor", "ltMotor", "rtMotor"].map((k) => ({ path: `BasicInfo.motor.${k}`, values: [0, 1, 2, 3, 4] })),
  audio: [
    { path: "BasicInfo.audio.audioEnable", values: BOOL_CLASSES },
    ...["audioVolume", "audioMixer", "micMute", "micSensitivity"].map((k) => ({ path: `BasicInfo.audio.${k}`, values: BYTE_CLASSES })),
  ],
  extend: [
    ...["shiftEnable", "dpadDiagonalLockEnable", "xinputAbxyChange", "switchAbxyChange"].map((k) => ({ path: `BasicInfo.extend.${k}`, values: BOOL_CLASSES })),
    ...["shiftValue", "reportRate"].map((k) => ({ path: `BasicInfo.extend.${k}`, values: BYTE_CLASSES })),
  ],
  keys: BUTTONS.flatMap((b) => [
    { path: `KeyProfiles.${b}.key.mapKeys`, values: KEYMAP_CLASSES },
    { path: `KeyProfiles.${b}.key.turbo`, values: [0, 1, 2, 10, 128, 255] },
    { path: `KeyProfiles.${b}.key.toggleOnPress`, values: BOOL_CLASSES },
  ]),
  macro: ["FL1", "FR1"].map((p) => ({ path: `KeyProfiles.${p}.macro`, values: MACRO_CLASSES })),
  analog: [
    ...ANALOGS.flatMap((a) => [
      { path: `${a}.deadzone`, values: DEADZONE_CLASSES },
      { path: `${a}.curve`, values: CURVE_CLASSES },
    ]),
    ...STICKS.flatMap((s) => [
      { path: `Sticks.${s}.rawEnabled`, values: BOOL_CLASSES },
      { path: `Sticks.${s}.advanceMap`, values: OUTPUT_CLASSES },
    ]),
    ...TRIGGERS.map((t) => ({ path: `KeyProfiles.${t}.hairTrigger`, values: HAIR_CLASSES })),
    ...MOTIONS.flatMap((m) => [
      { path: `Motion.${m}.activateBehavior`, values: BYTE_CLASSES },
      { path: `Motion.${m}.orientation`, values: [0, 1, 2, 3, 255] },
      { path: `Motion.${m}.triggerKey`, values: ["", "NC", "CRO", "KB_A", "L3", "Mute"] },
      { path: `Motion.${m}.advanceMap`, values: OUTPUT_CLASSES },
    ]),
  ],
};
// Curve points are stored relative to the deadzone (`P`, prettified 5542-5544); a point outside the new
// range encodes as a number outside 0..=255 (or Infinity for an empty range). The official app would put
// that on the wire as is; such records are skipped and counted, and `profile` clamps instead.
const MAY_LEAVE_BYTES = new Set(["analog"]);

// ---- Key codes (`Sn`, prettified 10296-10495) -------------------------------------------------
// Decode every code through map_value1 of `Up`; encode every `hn.Button` name back through fromModel.
const UP_MAP = 64 + 2; // Up is the first 7-byte key packet after the 32-byte name and 32-byte Fun_Data
const keycodes = [];
for (let code = 0; code < 256; code++) {
  const img = bases[0].img.slice();
  img.splice(UP_MAP, 4, 1, code, 0, 0);
  const keys = decode(img).KeyProfiles.Up.key.mapKeys;
  if (keys.length > 1) throw new Error(`code ${code} decoded to ${keys}`);
  if (keys.length === 1) keycodes.push([code, keys[0]]);
}
for (const name of Object.values(hn.Button)) {
  const m = decode(bases[0].img);
  m.KeyProfiles.Up.key.mapKeys = [name];
  const code = encode(m)[UP_MAP + 1];
  const known = keycodes.find(([, n]) => n === name);
  if (known ? known[0] !== code : code !== 0) throw new Error(`name ${name} encodes to ${code}`);
}

// ---- Records -----------------------------------------------------------------------------------
const allPaths = Object.values(families).flatMap((fs) => fs.map((f) => f.path));
const baseOut = bases.map((b) => {
  const noop = encode(decode(b.img));
  if (noop.length !== LEN) throw new Error(`${b.name}: js_noop is ${noop.length} bytes`);
  if (!noop.every(isByte)) throw new Error(`${b.name}: js_noop holds a non-byte`);
  const model = decode(b.img);
  return {
    b,
    noop,
    out: {
      name: b.name,
      img: hex(b.img),
      js_noop: hex(noop),
      js_values: Object.fromEntries(allPaths.map((p) => [p, getPath(model, p)])),
    },
  };
});

const appPaths = new Set();
const walk = (o, p) => {
  if (o !== null && typeof o === "object") for (const k of Object.keys(o)) walk(o[k], p ? `${p}.${k}` : k);
  else appPaths.add(p);
};

mkdirSync(outDir, { recursive: true });
const counts = {};
for (const [family, fields] of Object.entries(families)) {
  const records = [];
  let skipped = 0;
  const push = (bi, path, value) => {
    const { b, noop } = baseOut[bi];
    const m = decode(b.img);
    setPath(m, path, value);
    const js = encode(m);
    if (js.length !== LEN) throw new Error(`${b.name} ${path}=${JSON.stringify(value)}: ${js.length} bytes`);
    if (MAY_LEAVE_BYTES.has(family) && !js.every(isByte)) {
      skipped++;
      return;
    }
    const diff = [];
    for (let i = 0; i < LEN; i++) {
      if (js[i] === noop[i] || (Number.isNaN(js[i]) && Number.isNaN(noop[i]))) continue;
      if (!isByte(js[i])) throw new Error(`${path}: byte ${i} is ${js[i]}`);
      diff.push([i, js[i]]);
    }
    const after = decode(js);
    walk(after, "");
    records.push({ base: bi, path, value, diff, js_value: getPath(after, path) });
  };
  for (let bi = 0; bi < bases.length; bi++) {
    for (const f of fields) for (const v of f.values) push(bi, f.path, v);
  }
  if (family === "keys") {
    // Every known target once, on one key of one pad image.
    for (const [, name] of keycodes) push(0, "KeyProfiles.Up.key.mapKeys", [name]);
  }
  counts[family] = skipped ? `${records.length} (${skipped} skipped)` : records.length;
  writeFileSync(join(outDir, `${family}.json`), JSON.stringify(records) + "\n");
}

// Name decoding (`on.utf8BytesToStr` + `on.trim`) of raw name fields that the image records cannot hold:
// invalid UTF-8 re-encodes longer than 32 bytes, so a base with such a name shifts the JS image.
const nameDecodes = [];
const nameCase = (bytes) => nameDecodes.push([hex(bytes), decode(bytes.concat(bases[0].img.slice(32))).ProfileName]);
for (let k = 0; k < 24; k++) nameCase(Array.from({ length: 32 }, () => rand(256)));
for (let k = 0; k < 8; k++) nameCase(Array.from({ length: 32 }, () => (rand(4) ? 0x80 + rand(64) : 0xc0 + rand(64))));
const nameBytes = (...parts) => {
  const b = parts.flatMap((p) => (typeof p === "string" ? Array.from(Buffer.from(p, "utf8")) : p));
  return b.concat(new Array(32 - b.length).fill(0));
};
nameCase(new Array(32).fill(0xff));
nameCase(nameBytes("a", [0xed, 0xa0, 0x80], "b")); // UTF-8-encoded surrogate
nameCase(nameBytes([0xc0, 0x80], "x", [0xe0, 0x80, 0x80])); // overlong forms
nameCase(nameBytes([0xf4, 0x90, 0x80, 0x80], [0xf5], "y")); // above U+10FFFF
nameCase(nameBytes("abc", [0xf0, 0x9f, 0x98])); // emoji cut short
nameCase(nameBytes("\t\n\r\v\f x\u00a0\u2000\u200a\u200b\u2028\u2029\u3000")); // every trimmed space
nameCase(nameBytes("\u2000", [0], "z", [0], "\u202f")); // interior NUL kept; U+202F is not trimmed
nameCase(nameBytes(" \u00a0 ")); // whitespace only
writeFileSync(join(outDir, "name_decode.json"), JSON.stringify(nameDecodes) + "\n");

for (const { b } of baseOut) walk(decode(b.img), "");
writeFileSync(join(outDir, "bases.json"), JSON.stringify(baseOut.map((x) => x.out)) + "\n");
writeFileSync(join(outDir, "keycodes.json"), JSON.stringify(keycodes) + "\n");
writeFileSync(join(fixtures, "app_paths.json"), JSON.stringify([...appPaths].sort(), null, 0) + "\n");
console.log(`wrote ${JSON.stringify(counts)}, ${keycodes.length} key codes, ${nameDecodes.length} name decodes, ${appPaths.size} app paths`);
