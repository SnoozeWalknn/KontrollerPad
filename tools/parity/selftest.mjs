// Sanity check that load() exposes the official codec from the pinned bundle.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { load } from "./load.mjs";

const { En, ia, Tn, va } = load();

// `--decode DIR`: decode the pad dumps with the official codec instead of the self-test.
const decodeAt = process.argv.indexOf("--decode");
if (decodeAt >= 0) {
  const dir = process.argv[decodeAt + 1];
  if (!dir) throw new Error("usage: selftest.mjs --decode DIR");
  for (const id of [1, 2, 3, 4, 5, 32]) {
    const bytes = readFileSync(join(dir, `bank-${id}.bin`));
    // Tn.fromBytes returns an empty object for a wrong length instead of throwing.
    const want = id === 32 ? En.Values.LightProfilePacketLength : En.Values.EveryPacketLength;
    assert.equal(bytes.length, want, `bank-${id}.bin length`);
    const decoded = id === 32 ? va.fromBytes(Array.from(bytes)) : Tn.fromBytes(Array.from(bytes), {});
    const keys = Object.keys(decoded);
    assert.ok(keys.length > 0, `bank-${id}.bin decoded to nothing`);
    const name = decoded.ProfileName === undefined ? "" : ` name=${JSON.stringify(decoded.ProfileName)}`;
    console.log(`bank ${id}: ${bytes.length} bytes, ${keys.length} fields${name}`);
  }
  process.exit(0);
}

// The codec runs in its own vm realm; copy arrays into this realm before deep comparison.
const plain = (a) => Array.from(a);

const p1 = ia.getReadProfileCommand(1);
assert.equal(p1.length, 12);
assert.deepEqual(plain(p1[0]), [15, 4, 1, 0, 0, 58]);
assert.deepEqual(plain(p1.at(-1)), [15, 4, 1, 2, 126, 42]);

const p32 = ia.getReadProfileCommand(32);
assert.equal(p32.length, 11);
assert.deepEqual(plain(p32.at(-1)), [15, 4, 32, 2, 68, 55]);

assert.deepEqual(plain(ia.getVibrationCommand(100, 50)), [15, 32, 102, 85, 100, 50]);

assert.ok(En.Values.EveryPacketLength === 680 && En.Values.LightProfilePacketLength === 635);

console.log("selftest ok");
