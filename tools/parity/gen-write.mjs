// Records the official write plan (`on.bytesDiff` + `getWriteProfileCommand`, as `Ha.writeProfile`
// chains them) for seeded edits of the real pad images.
// Usage: node tools/parity/gen-write.mjs   (writes crates/gamesir-proto/tests/fixtures/write.json)
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { load, PINNED_MAIN_JS } from "./load.mjs";

const { ia } = load(); // also verifies the pinned hash
const fixtures = join(dirname(fileURLToPath(import.meta.url)), "../../crates/gamesir-proto/tests/fixtures");

// `on.bytesDiff` is not reachable from the loaded codec; evaluate its exact source text.
const src = readFileSync(PINNED_MAIN_JS, "utf8");
const m = src.match(/bytesDiff:(\(e,t\)=>\{.*?return i\}),buildGuid:/);
if (!m || src.indexOf("bytesDiff:") !== src.lastIndexOf("bytesDiff:")) throw new Error("bytesDiff not found once");
const bytesDiff = (0, eval)(m[1]);

// Deterministic xorshift32.
let state = 0x9e3779b9;
const rand = (n) => {
  state ^= state << 13; state >>>= 0;
  state ^= state >>> 17;
  state ^= state << 5; state >>>= 0;
  return state % n;
};
const flip = (b) => (b + 1 + rand(255)) & 255; // always differs from b

const pad = (a) => {
  const out = new Array(64).fill(0);
  for (let i = 0; i < a.length; i++) out[i] = a[i] ?? 0;
  return out;
};

const cases = [];
const record = (name, bank, old, edit) => {
  const neu = old.slice();
  edit(neu);
  const d = bytesDiff(neu, old);
  const c = { name, bank, old, new: neu, start: d.StartDiffIndex, end: d.EndDiffIndex, reports: [] };
  if (!(d.StartDiffIndex === -1 && d.EndDiffIndex === -1)) {
    const u = neu.slice(d.StartDiffIndex, d.EndDiffIndex + 1); // inclusive of EndDiffIndex
    c.reports = Array.from(ia.getWriteProfileCommand(u, bank, d.StartDiffIndex), (r) => pad(Array.from(r)));
  }
  cases.push(JSON.parse(JSON.stringify(c)));
};

for (const bank of [1, 2, 3, 4, 5, 32]) {
  const old = Array.from(readFileSync(join(fixtures, `pad/bank-${bank}.bin`)));
  const n = old.length;
  record("identical", bank, old, () => {});
  record("first byte", bank, old, (a) => { a[0] = flip(a[0]); });
  record("middle byte", bank, old, (a) => { const i = n >> 1; a[i] = flip(a[i]); });
  record("last byte", bank, old, (a) => { a[n - 1] = flip(a[n - 1]); });
  record("scattered", bank, old, (a) => {
    for (let k = 0; k < 6; k++) { const i = 40 + rand(n - 80); a[i] = flip(a[i]); }
  });
  record("chunk boundary", bank, old, (a) => { a[57] = flip(a[57]); a[58] = flip(a[58]); });
  record("full image", bank, old, (a) => { for (let i = 0; i < n; i++) a[i] = flip(a[i]); });
}

writeFileSync(join(fixtures, "write.json"), JSON.stringify(cases) + "\n");
console.log(`wrote ${cases.length} write cases`);
