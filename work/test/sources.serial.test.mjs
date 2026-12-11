// work now's sources (wt, ql, rxo) against slow fakes: the first press
// waits for them, a later one answers from the last answers within its
// deadline while the slow ones finish in the background. And ql's TLS probe
// is bounded. Fakes only: WORK_SIBLINGS points work at them.
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createServer } from "node:net";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { tmp, fake, isolatedEnv, binOf, ROOT } from "../../shared/test/helpers.mjs";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function world() {
  const d = tmp("work-sources-");
  const sib = join(d, "sib");
  fake(sib, "wt", `echo '{"repo":null,"repos":[]}'`);
  fake(sib, "ql", `cat > /dev/null; echo '{"items":[],"status":null}'`);
  // A slow file listing: counts its runs, and shows the screen it was given.
  fake(sib, "rxo", `n=$(( $(cat "${d}/n" 2>/dev/null || echo 0) + 1 )); echo $n > "${d}/n"
f=""; while [ $# -gt 0 ]; do [ "$1" = --screen-file ] && f=$2; shift; done
sleep 1
printf '{"n":%s,"screen":"%s","files":[]}' "$n" "$(cat "$f")"`);
  const env = isolatedEnv(d, { WORK_SIBLINGS: join(sib, "bin"), WORK_DEADLINE_MS: "150" });
  const now = (screen) => {
    const t = Date.now();
    const r = spawnSync(binOf("work", "work"), ["now", "--inputs"], { env, encoding: "utf8", input: JSON.stringify({ v: 1, target: { cwd: d }, client: {}, screen, ports: [], tabs: [] }) });
    assert.equal(r.status, 0, r.stdout + r.stderr);
    return { ms: Date.now() - t, a: JSON.parse(r.stdout) };
  };
  return { d, now };
}

test("the first press waits for a slow source; the next answers from its last answer at once and refreshes it behind", async () => {
  const { now } = world();
  const cold = now("one");
  assert.ok(cold.ms >= 900, `cold ${cold.ms} ms`);
  assert.deepEqual([cold.a.inputs.list.n, cold.a.inputs.list.screen], [1, "one"]);
  assert.equal(cold.a.loading, false);
  const warm = now("two");
  assert.ok(warm.ms < 700, `warm ${warm.ms} ms: it waited for the slow source`);
  assert.equal(warm.a.inputs.list.n, 1, "the last answer");
  assert.equal(warm.a.loading, true, "and says it's still loading");
  await sleep(1500);
  const later = now("three");
  assert.deepEqual([later.a.inputs.list.n, later.a.inputs.list.screen], [2, "two"], "the background run finished, with its own screen");
});

test("ql links: a dev server that never answers the TLS probe costs at most REX_MODS_PROBE_MS", async () => {
  // Below the ephemeral range: ql lists only those as dev servers.
  let silent, port;
  for (let i = 0; i < 20 && !silent; i++) {
    port = 20000 + Math.floor(Math.random() * 20000);
    const s = createServer(() => {});
    const ok = await new Promise((r) => { s.once("error", () => r(false)); s.listen(port, "127.0.0.1", () => r(true)); });
    if (ok) silent = s;
  }
  try {
    const d = tmp("ql-probe-");
    const ports = JSON.parse(readFileSync(join(ROOT, "quick-links", "test", "data", "ports-vite-https.json"), "utf8"));
    ports.ports[0].port = port;
    const input = JSON.stringify({ ports: [ports], screen: "" });
    writeFileSync(join(d, "in.json"), input);
    const run = (extra) => {
      const t = Date.now();
      const r = spawnSync(binOf("quick-links", "ql"), ["links", d, "--stdin", "--json"], { env: isolatedEnv(d, extra), input, encoding: "utf8" });
      assert.equal(r.status, 0, r.stdout + r.stderr);
      return Date.now() - t;
    };
    assert.ok(run({}) >= 300, "the default waits 300 ms");
    const quick = run({ REX_MODS_PROBE_MS: "60" });
    assert.ok(quick < 250, `${quick} ms`);
  } finally { silent.close(); }
});
