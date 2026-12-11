// The speed of ⌘E: a wall-clock limit, so it runs alone, after the other test
// files (scripts/check.sh runs *.serial.test.mjs one at a time with nothing
// else going). A demo world of its own, as work/e2e has.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { build, cleanup } from "../../scripts/screenshots/world.mjs";

const REX = spawnSync("sh", ["-c", "command -v rex"], { encoding: "utf8" }).status === 0;
let w;
const work = (...args) => w.rex(["do", "work_open", "-s", w.sid, "-b", w.block, ...args]);

before(async () => {
  if (!REX) return;
  w = await build();
  await w.settle("links_open");
});
after(() => { if (w) { w.stop(); cleanup(w.d); } });

// The speed: rex do work_open with no picks reaches rex.ui.pick (the demo
// world's records it and answers nothing). rex do costs ~0.15 s by itself
// (connecting, a no-op action), so key → visible pick is the difference.
test("speed: ⌘E to a visible pick, warm, ≤ 300 ms (median of 10)", { skip: !REX }, () => {
  const time = (args) => {
    const t = [];
    for (let i = 0; i < 10; i++) {
      const t0 = performance.now();
      const r = w.rex(args);
      t.push(performance.now() - t0);
      assert.ok(r.code === 0 || /not delivered/.test(r.stderr), r.stderr);
    }
    return t.sort((a, b) => a - b)[5];
  };
  const base = time(["do", "noop", "-s", w.sid, "-b", w.block]);
  work(); // warm
  const full = time(["do", "work_open", "-s", w.sid, "-b", w.block]);
  const ms = Math.round(full - base);
  console.log(`speed: rex do noop ${Math.round(base)} ms, rex do work_open ${Math.round(full)} ms → key to pick ~${ms} ms`);
  assert.ok(ms <= 300, `${ms} ms`);
});
