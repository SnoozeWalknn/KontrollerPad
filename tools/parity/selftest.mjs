// Sanity check that load() exposes the official codec from the pinned bundle.
import assert from "node:assert/strict";
import { load } from "./load.mjs";

const { En, ia } = load();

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
