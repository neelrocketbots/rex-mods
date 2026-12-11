#!/usr/bin/env node
// Writes work/test/fixtures/*.json: ⌘E's request and what wt, ql and rxo
// answered for it in the demo world (scripts/screenshots/world.mjs), its
// paths rewritten to /demo. Then `UPDATE_FIXTURES=1 cargo test fixtures`
// fills in each answer, which cargo test and the Lua tests check from then on.
//   node work/test/fixtures.mjs
import { writeFileSync, readFileSync, existsSync } from "node:fs";
import { join, dirname } from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { build, cleanup } from "../../scripts/screenshots/world.mjs";
import { binOf } from "../../shared/test/helpers.mjs";

const HERE = join(dirname(fileURLToPath(import.meta.url)), "fixtures");
export const SCREEN = [
  "$ npm test -- checkout",
  " FAIL  src/checkout/CardForm.test.tsx > rejects an expired card",
  " > src/checkout/validate.ts:18:12",
  " > src/checkout/CardForm.test.tsx:42:7",
  " CI run: https://github.com/acme/storefront/actions/runs/7781/job/90210",
  "",
].join("\n");
export const TABS = [
  { session_id: "session:s1", session: "storefront", window_id: "window:w1", block_id: "block:b1", label: "MOSS-438 · #912 ✕ 2/14 · ↑1 ±3" },
  { session_id: "session:s1", session: "storefront", window_id: "window:w2", block_id: "block:b2", label: "MOSS-441 · #915 ✓ approved" },
  { session_id: "session:s1", session: "storefront", window_id: "window:w3", block_id: "block:b3", label: "checkout-redesign · #904 draft ◌ 6/14" },
  { session_id: "session:s1", session: "storefront", window_id: "window:w5", block_id: "block:b5", label: "storefront" },
  { session_id: "session:s2", session: "notes", window_id: "window:w4", block_id: "block:b4", label: "~" },
];

const w = await build({ log: (m) => console.error(`… ${m}`) });
try {
  await w.settle("links_open");
  const req = (cwd, tab, remote, screen) => ({ v: 1,
    target: { session_id: tab.session_id, window_id: tab.window_id, block_id: tab.block_id, label: tab.label, cwd },
    client: { id: remote ? "client:phone" : "client:mac", remote, device: remote ? "Alex’s iPhone" : "Mac" }, screen, ports: null, tabs: TABS });
  const notes = "$ cat notes.md\nincident: https://status.example.dev/incidents/42\n";
  const cases = {
    "worktree-mac": req(w.wts["MOSS-438"], TABS[0], false, SCREEN),
    "worktree-phone": req(w.wts["MOSS-438"], TABS[0], true, SCREEN),
    "green-phone": req(w.wts["MOSS-441"], TABS[1], true, ""),
    "nopr-mac": req(w.wts["MOSS-445"], { ...TABS[0], label: "MOSS-445 · In Progress · ↑2 ±3" }, false, ""),
    "main-mac": req(w.root, TABS[3], false, ""),
    "main-phone": req(w.root, TABS[3], true, ""),
    "other-mac": req(w.env.HOME, TABS[4], false, notes),
    "other-phone": req(w.env.HOME, TABS[4], true, notes),
  };
  const demo = (x) => JSON.parse(JSON.stringify(x).replaceAll(`${w.d}/home`, "/demo").replaceAll(w.d, "/demo/Dev"));
  for (const [name, request] of Object.entries(cases)) {
    const r = spawnSync(binOf("work", "work"), ["now", "--inputs"], { env: w.env, input: JSON.stringify(request), encoding: "utf8" });
    const out = JSON.parse(r.stdout);
    if (out.error) throw new Error(`${name}: ${out.error}`);
    const file = join(HERE, `${name}.json`);
    const old = existsSync(file) ? JSON.parse(readFileSync(file, "utf8")) : {};
    writeFileSync(file, JSON.stringify({ request: demo(request), inputs: demo(out.inputs), answer: old.answer ?? null }, null, 1) + "\n");
    console.log(`${name}.json`);
  }
} finally {
  w.stop();
  cleanup(w.d);
}
