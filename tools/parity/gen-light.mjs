// Records the official Light bank codec (`va.fromBytes` / `va.fromModel`, prettified 6105-6162,
// 11713-11780) field by field, as parity fixtures for `light::LightField`.
// Usage: node tools/parity/gen-light.mjs
//   writes, under crates/gamesir-proto/tests/fixtures/light/:
//   bases.json    base 635-byte images, their js_noop, and every field as va.fromBytes reads it
//   records.json  records { base, path, value, diff, js_value }
//   paths.json    sorted leaf paths of va.fromBytes over every base and every record's js_bytes
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./load.mjs";

const { En, va } = load();
const fixtures = join(
  dirname(fileURLToPath(import.meta.url)),
  "../../crates/gamesir-proto/tests/fixtures",
);
const outDir = join(fixtures, "light");

const LEN = En.Values.LightProfilePacketLength;
if (LEN !== 635) throw new Error(`unexpected LightProfilePacketLength: ${LEN}`);

const plain = (x) => JSON.parse(JSON.stringify(x));
const decode = (bytes) => plain(va.fromBytes(bytes.slice()));
const encode = (model) => Array.from(va.fromModel(model));
const hex = (a) => Buffer.from(a).toString("hex");
const isByte = (b) => Number.isInteger(b) && b >= 0 && b <= 255;

const getPath = (o, path) => path.split(".").reduce((x, k) => (x === undefined ? x : x[k]), o);
const setPath = (o, path, v) => {
  const keys = path.split(".");
  const last = keys.pop();
  const parent = keys.reduce((x, k) => x[k], o);
  if (!(last in parent)) throw new Error(`no such light path: ${path}`);
  parent[last] = plain(v);
};

// Deterministic xorshift32.
let state = 0x517cc1b7;
const rand = (n) => {
  state ^= state << 13;
  state >>>= 0;
  state ^= state >>> 17;
  state ^= state << 5;
  state >>>= 0;
  return state % n;
};

// ---- Base images -------------------------------------------------------------------------------
const bases = [
  {
    name: "pad bank-32",
    img: Array.from(readFileSync(join(fixtures, "pad/bank-32.bin"))),
  },
  {
    name: "random",
    img: Array.from({ length: LEN }, () => rand(256)),
  },
  {
    name: "all 0x00",
    img: new Array(LEN).fill(0x00),
  },
  {
    name: "all 0xff",
    img: new Array(LEN).fill(0xff),
  },
];
for (const b of bases) {
  if (b.img.length !== LEN) throw new Error(`${b.name}: ${b.img.length} bytes`);
}

// ---- Fields ------------------------------------------------------------------------------------
const BYTE_CLASSES = [0, 1, 2, 5, 8, 50, 100, 101, 128, 254, 255];
const SPEED_CLASSES = [0, 1, 5, 10, 17, 20, 21, 35, 40, 128, 255];
const RGB_CLASSES = ["#000000", "#ffffff", "#ff0000", "#00ff00", "#0000ff", "#12abcd", "#fe7f01"];
const BOOL_CLASSES = [false, true];

const fields = [{ path: "Light.ConfigIndex", values: [0, 1, 2, 3, 4, 255] }];
for (let s = 0; s < 5; s++) {
  fields.push(
    { path: `Light.Animation${s}.KeyFrameCount`, values: [0, 1, 5, 8, 9, 255] },
    { path: `Light.Animation${s}.EffectCount`, values: [0, 1, 5, 10, 255] },
    { path: `Light.Animation${s}.Speed`, values: SPEED_CLASSES },
    { path: `Light.Animation${s}.Brightness`, values: BYTE_CLASSES },
  );
  for (let f = 0; f < 8; f++) {
    for (let z = 0; z < 5; z++) {
      // Every (slot, frame, zone) gets 2 distinct non-trivial colors on every base so all 3 bytes
      // always change relative to js_noop and byte_ranges_are_the_bytes_js_writes has zero gaps.
      const vals = s === 0 && f === 0 ? RGB_CLASSES : ["#12abcd", "#fe7f01"];
      fields.push({ path: `Light.Animation${s}.Frame${f}.RGB${z}`, values: vals });
    }
  }
}
fields.push(
  { path: "Light.AudioReactiveMode", values: BOOL_CLASSES },
  { path: "Light.UserEffectIndex", values: BYTE_CLASSES },
  { path: "Light.ProfileLed", values: RGB_CLASSES },
  { path: "Light.RaiseWakeUp", values: BOOL_CLASSES },
  { path: "Light.StandbyTime", values: BYTE_CLASSES },
);

const allPaths = fields.map((f) => f.path);

// ---- Records -----------------------------------------------------------------------------------
const baseOut = bases.map((b) => {
  const model = decode(b.img);
  const noop = encode(model);
  if (noop.length !== LEN) throw new Error(`${b.name}: js_noop is ${noop.length} bytes`);
  if (!noop.every(isByte)) throw new Error(`${b.name}: js_noop holds a non-byte`);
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

const lightPaths = new Set();
const walk = (o, p) => {
  if (o !== null && typeof o === "object") {
    for (const k of Object.keys(o)) walk(o[k], p ? `${p}.${k}` : k);
  } else {
    lightPaths.add(p);
  }
};

const records = [];
for (let bi = 0; bi < bases.length; bi++) {
  const { b, noop } = baseOut[bi];
  walk(decode(b.img), "");
  for (const f of fields) {
    for (const value of f.values) {
      const m = decode(b.img);
      setPath(m, f.path, value);
      const js = encode(m);
      if (js.length !== LEN) {
        throw new Error(`${b.name} ${f.path}=${JSON.stringify(value)}: ${js.length} bytes`);
      }
      const diff = [];
      for (let i = 0; i < LEN; i++) {
        if (js[i] === noop[i]) continue;
        if (!isByte(js[i])) throw new Error(`${f.path}: byte ${i} is ${js[i]}`);
        diff.push([i, js[i]]);
      }
      const after = decode(js);
      walk(after, "");
      records.push({ base: bi, path: f.path, value, diff, js_value: getPath(after, f.path) });
    }
  }
}

mkdirSync(outDir, { recursive: true });
writeFileSync(join(outDir, "bases.json"), JSON.stringify(baseOut.map((x) => x.out)) + "\n");
writeFileSync(join(outDir, "records.json"), JSON.stringify(records) + "\n");
writeFileSync(join(outDir, "paths.json"), JSON.stringify([...lightPaths].sort()) + "\n");
console.log(
  `wrote ${bases.length} light bases, ${records.length} light records, ${lightPaths.size} light paths`,
);
