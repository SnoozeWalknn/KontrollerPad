// Records the official 0x12 key/RGB state parsers (`ie` + `Ba.push` and `Ha.parseGamepadState`,
// prettified 6163-6219, 11783-11796, 12200-12235) over all captured pad frames (`fixtures/pad/keys.bin`)
// plus synthetic edge cases, as parity fixtures for `key_state::KeyState`.
// Usage: node tools/parity/gen-keystate.mjs
//   writes crates/gamesir-proto/tests/fixtures/keystate.json
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { load, PINNED_MAIN_JS } from "./load.mjs";

const { hn } = load(); // also verifies the pinned SHA-256
const fixtures = join(
  dirname(fileURLToPath(import.meta.url)),
  "../../crates/gamesir-proto/tests/fixtures",
);

const src = readFileSync(PINNED_MAIN_JS, "utf8");

function extractOnce(startAnchor, endAnchor) {
  const start = src.indexOf(startAnchor);
  if (start < 0) throw new Error(`anchor not found: ${startAnchor}`);
  if (src.indexOf(startAnchor, start + 1) >= 0) {
    throw new Error(`anchor occurs more than once: ${startAnchor}`);
  }
  const end = src.indexOf(endAnchor, start);
  if (end < 0) throw new Error(`end anchor not found: ${endAnchor}`);
  return src.slice(start, end);
}

const ieSrc = extractOnce("function ie(e){", "async function re(");
const baSrc = extractOnce("var Ba={", "const Oa=");
const parseSrc = extractOnce(
  "parseGamepadState(e){if(!1===this.isLoaded)return;const t=on.isBitSet(e[53],0)",
  "heartBeat(){",
);
const jaMatch = src.match(/Ja=(\["Home",[^\]]+\]);class Ha\{/);
if (!jaMatch) throw new Error("Ja array not found");

let lastKeyState = null;
let lastRgbState = null;
const ctx = vm.createContext({
  Dr: Math.round,
  La: null,
  Da: {
    emit(ev, _err, _path, _old, cur) {
      if (ev === "gamepadStateChanged") lastKeyState = cur;
    },
  },
  on: {
    isBitSet: (e, t) => 0 != (e & (1 << t)),
  },
  hn,
  Ja: JSON.parse(jaMatch[1]),
  ra: { reqGetRgbStateAck: "reqGetRgbStateAck" },
  Ya: { default: { dispatch() {} } },
  Ga: {
    emit(ev, payload) {
      if (ev === "reqGetRgbStateAck") lastRgbState = payload;
    },
  },
});

vm.runInContext(
  `${ieSrc}\n${baSrc}\nvar _Ha = { ${parseSrc} };`,
  ctx,
);

// Prime `La` once so subsequent `Ba.push` calls always emit `gamepadStateChanged` with `cur`.
ctx.Ba.push("dev", Buffer.alloc(64));

function parseOfficial(frame) {
  lastKeyState = null;
  lastRgbState = null;
  ctx.Ba.push("dev", Buffer.from(frame));
  const inst = { isLoaded: true, path: "dev", state: {}, syncRgbCount: 5 };
  ctx._Ha.parseGamepadState.call(inst, Buffer.from(frame));
  if (!lastKeyState || !lastRgbState) throw new Error("official parser did not emit state");
  const k = JSON.parse(JSON.stringify(lastKeyState));
  const st = JSON.parse(JSON.stringify(inst.state));
  const rgb = JSON.parse(JSON.stringify(lastRgbState));
  const toTriple = (c) => [c.R, c.G, c.B];
  return {
    buttons: {
      Up: k.DPad_Up,
      Down: k.DPad_Down,
      Left: k.DPad_Left,
      Right: k.DPad_Right,
      A: k.CRO,
      B: k.CIR,
      X: k.SQU,
      Y: k.TRI,
      L1: k.L1,
      R1: k.R1,
      L2: k.L2,
      R2: k.R2,
      Select: k.Share,
      Start: k.Options,
      L3: k.L3,
      R3: k.R3,
      Capture: k.Camera,
      L4: k.FL1,
      R4: k.FR1,
      Home: k.Home,
      M: k.M,
    },
    ls: [k.ls.x, k.ls.y],
    rs: [k.rs.x, k.rs.y],
    lt: k.LeftTrigger,
    rt: k.RightTrigger,
    charge_state: st.chargeState,
    battery: st.batteryLevel,
    macro_recording: st.macroRecordState,
    recording_paddle: st.recordKey,
    config_index: rgb.ConfigIndex,
    rgb: [
      toTriple(rgb.rgbHome),
      toTriple(rgb.rgbLowerLeft),
      toTriple(rgb.rgbLowerRight),
      toTriple(rgb.rgbUpperLeft),
      toTriple(rgb.rgbUpperRight),
    ],
  };
}

const hex = (a) => Buffer.from(a).toString("hex");
const cases = [];

// 1. All 265 real frames from hardware checkpoint 1 (`fixtures/pad/keys.bin`).
const padRaw = readFileSync(join(fixtures, "pad/keys.bin"));
if (padRaw.length % 64 !== 0) throw new Error(`keys.bin length ${padRaw.length} not multiple of 64`);
const padCount = padRaw.length / 64;
for (let i = 0; i < padCount; i++) {
  const frame = Array.from(padRaw.subarray(i * 64, (i + 1) * 64));
  cases.push({ name: `pad frame ${i}`, report: hex(frame), js: parseOfficial(frame) });
}

// 2. Synthetic edge-case frames covering every button, hat direction, stick rounding, triggers,
//    charge/battery, macro recording flags/paddles, config index and RGB triples.
const baseFrame = () => {
  const f = new Array(64).fill(0);
  f[0] = 0x12;
  f[1] = 128;
  f[2] = 128;
  f[3] = 128;
  f[4] = 128;
  f[5] = 0x0f; // hat neutral
  return f;
};
const synth = (name, patch) => {
  const f = baseFrame();
  patch(f);
  cases.push({ name: `synth: ${name}`, report: hex(f), js: parseOfficial(f) });
};

// Every hat value 0..15.
for (let hat = 0; hat < 16; hat++) {
  synth(`hat ${hat}`, (f) => {
    f[5] = hat;
  });
}

// Every single button bit isolated, plus byte-7 FL1/FR1/M ignored when byte-60 is clear.
for (let bit = 4; bit < 8; bit++) {
  synth(`byte5 bit ${bit}`, (f) => {
    f[5] = 0x0f | (1 << bit);
  });
}
for (let bit = 0; bit < 8; bit++) {
  synth(`byte6 bit ${bit}`, (f) => {
    f[6] = 1 << bit;
  });
}
for (let bit = 0; bit < 8; bit++) {
  synth(`byte7 bit ${bit}`, (f) => {
    f[7] = 1 << bit;
  });
}
for (let bit = 0; bit < 8; bit++) {
  synth(`byte60 bit ${bit}`, (f) => {
    f[60] = 1 << bit;
  });
}
synth("all buttons pressed", (f) => {
  f[5] = 0xf1; // Up+Right + X/A/B/Y
  f[6] = 0xff;
  f[7] = 0xff;
  f[60] = 0xff;
});

// Exhaustive stick axis coverage: all 256 raw byte values 0..=255 (including half-way negative rounding).
for (let k = 0; k < 64; k++) {
  const [lx, ly, rx, ry] = [4 * k, 4 * k + 1, 4 * k + 2, 4 * k + 3];
  synth(`sticks (${lx},${ly}) (${rx},${ry})`, (f) => {
    [f[1], f[2], f[3], f[4]] = [lx, ly, rx, ry];
  });
}

// Triggers, charge, battery, config_index, RGB.
synth("triggers charge battery rgb", (f) => {
  f[8] = 200;
  f[9] = 255;
  f[35] = 2;
  f[36] = 80;
  f[37] = 1;
  for (let i = 0; i < 15; i++) f[38 + i] = i * 17;
});

// Macro recording & paddle bits in byte 53 (including both bits 4 & 5 set: FL1 wins).
for (const b53 of [0x00, 0x01, 0x02, 0x03, 0x10, 0x20, 0x30, 0x11, 0x22, 0x33, 0xcc, 0xff]) {
  synth(`byte53 0x${b53.toString(16)}`, (f) => {
    f[53] = b53;
  });
}

writeFileSync(join(fixtures, "keystate.json"), JSON.stringify(cases) + "\n");
console.log(`wrote ${cases.length} keystate cases (${padCount} pad + ${cases.length - padCount} synthetic)`);
