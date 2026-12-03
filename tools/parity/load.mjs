// Loads the official GameSir Connect codec from the pinned, unmodified bundle.
// The bundle is rewritten in memory only so its codec objects land on `globalThis.__gs`.
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import vm from "node:vm";

export const PINNED_MAIN_JS =
  "/home/snoozewalknn/gamesir-connect/resources/app/dist/electron/main.js";
export const PINNED_SHA256 =
  "249eb4dd6bcad605471820ef21e83f84e0cde305749b5295ce834979bdd9ea9d";

const VN_ANCHOR = "var vn={parseRawProfileToAppProfile";

// [anchor, replacement]; each anchor must occur exactly once.
const REWRITES = [
  [VN_ANCHOR, "var vn=globalThis.__gs.vn={parseRawProfileToAppProfile"],
  ["En={Values:{EveryPacketStartIndex", "En=globalThis.__gs.En={Values:{EveryPacketStartIndex"],
  ["var Tn={", "var Tn=globalThis.__gs.Tn={"],
  ["var va={", "var va=globalThis.__gs.va={"],
  ["var ia={getEnterProfileConfigCommand", "var ia=globalThis.__gs.ia={getEnterProfileConfigCommand"],
  ["hn={", "hn=globalThis.__gs.hn={"],
  ["var ma=ga", "var ma=globalThis.__gs.ga=ga"],
  ["var i={};return t.m=e", "var i={};globalThis.__gs.req=t;return t.m=e"],
];

const EXPORTS = ["En", "vn", "Tn", "va", "ia", "hn", "ga"];

function rewrite(src) {
  for (const [anchor, replacement] of REWRITES) {
    const first = src.indexOf(anchor);
    if (first < 0) throw new Error(`parity loader: anchor not found: ${anchor}`);
    if (src.indexOf(anchor, first + 1) >= 0) {
      throw new Error(`parity loader: anchor occurs more than once: ${anchor}`);
    }
    src = src.slice(0, first) + replacement + src.slice(first + anchor.length);
  }
  return src;
}

// Any property get, call or construct yields the stub itself.
function makeStub() {
  const stub = new Proxy(function () {}, {
    get(_target, key) {
      if (key === Symbol.toPrimitive) return () => "";
      if (key === "then") return undefined; // never look like a promise
      return stub;
    },
    apply: () => stub,
    construct: () => stub,
  });
  return stub;
}

export function load(mainJsPath = process.env.GS_MAIN_JS || PINNED_MAIN_JS) {
  const raw = readFileSync(mainJsPath);
  const sha = createHash("sha256").update(raw).digest("hex");
  if (sha !== PINNED_SHA256) {
    throw new Error(`parity loader: ${mainJsPath} has sha256 ${sha}, expected ${PINNED_SHA256}`);
  }
  const src = rewrite(raw.toString("utf8"));

  const moduleObj = { exports: {} };
  const stub = makeStub();
  const noop = () => {};
  const gs = {};
  const context = vm.createContext({
    __gs: gs,
    require: () => stub,
    module: moduleObj,
    exports: moduleObj.exports,
    setInterval: noop,
    setTimeout: noop,
    clearInterval: noop,
    clearTimeout: noop,
    setImmediate: noop,
    console: { log: noop, info: noop, warn: noop, error: noop, debug: noop, trace: noop },
    process: stub,
    Buffer,
    __dirname: "/",
    __filename: "/main.js",
  });

  try {
    vm.runInContext(src, context, { filename: mainJsPath });
  } catch {
    // The entry module touches Electron/HID; its failures are irrelevant to the codec.
  }

  if (!gs.vn) {
    if (!gs.req) throw new Error("parity loader: webpack require was not captured");
    const modules = gs.req.m;
    const id = Object.keys(modules).find((k) =>
      String(modules[k]).includes("globalThis.__gs.vn="),
    );
    if (id === undefined) throw new Error("parity loader: no webpack module holds the vn anchor");
    try {
      delete gs.req.c[id]; // a module that threw mid-evaluation stays cached half-built
      gs.req(id);
    } catch {
      // Same as above: only the codec definitions matter.
    }
  }

  const missing = EXPORTS.filter((name) => gs[name] === undefined);
  if (missing.length) throw new Error(`parity loader: not exposed: ${missing.join(", ")}`);
  return Object.fromEntries(EXPORTS.map((name) => [name, gs[name]]));
}
