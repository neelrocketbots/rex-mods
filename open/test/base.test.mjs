// The base "Changed" compares with, against real-shaped PR lists (from
// storefront's `gh pr list`: sync PRs with master as head, stacked
// checkout PRs, bot PRs) and a gh that answers like the real one.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, mkdirSync, writeFileSync, rmSync, readdirSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { createHash } from "node:crypto";
import { repo, put, lines, fake, rxo } from "./helpers.mjs";

// pickPr and baseLabel are Rust unit tests (open/src/base.rs), with the
// same fixture. Here rxo list, as the palette asks for it.
function listAll(r, cwd) {
  const o = rxo(["list", "--cwd", cwd, "--json"], { cwd: r.d, env: r.env });
  assert.equal(o.code, 0, o.stderr);
  return o.out;
}
const branchBase = (r, cwd) => listAll(r, cwd).base;
const changedFiles = (r, cwd) => listAll(r, cwd).items.filter((i) => i.kind === "changed");
// wt's PR cache file for a repo (prs-<sha1 of its root>.json).
const prsName = (root) => `prs-${createHash("sha1").update(root).digest("hex").slice(0, 12)}.json`;

const FIX = join(dirname(fileURLToPath(import.meta.url)), "fixtures", "prs-storefront.json");
const PRS = JSON.parse(readFileSync(FIX, "utf8"));
const S2 = "feature/checkout-redesign-cart-and-payment-slice-2-address-form";
const S4 = "feature/checkout-redesign-cart-and-payment-slice-4-payment-step";
const S3F = "flight/product-reviews-phase-1";

// A repo whose origin looks like github.com (insteadOf points it at a local
// bare repo), and a gh that answers `pr list --head B` from the fixture
// (logging each call). flight/uploads… has 20 files, then master 3 more; the
// stack: master -> S2 (2 files) -> S4 (1 file).
function ghRepo({ ghFails = false } = {}) {
  const r = repo();
  r.run(`git remote set-url origin https://github.com/acme/web.git && git config --global url.${r.bare}.insteadOf https://github.com/acme/web.git`);
  const log = join(r.d, "gh.log");
  fake(r.d, "gh", ghFails ? `echo "$*" >> ${log}; echo 'dial tcp: i/o timeout' >&2; exit 1` :
    `echo "$*" >> ${log}\nexec ${JSON.stringify(process.execPath)} -e '
const a = process.argv.slice(1), head = a[a.indexOf("--head") + 1];
const prs = JSON.parse(require("fs").readFileSync(${JSON.stringify(FIX)}, "utf8"));
console.log(JSON.stringify(prs.filter((p) => p.headRefName === head)));' -- "$@"`);
  put(join(r.dir, "a.js"), lines(5));
  r.run("git add . && git commit -qm init && git push -q origin master");
  r.run(`git checkout -qb ${S3F}`);
  for (let i = 0; i < 20; i++) put(join(r.dir, "uploads", `f${i}.ts`), lines(3));
  r.run(`git add . && git commit -qm uploads && git push -q origin ${S3F}`);
  // master moves on after the flight branched (the sync PR's reason).
  r.run("git checkout -q master");
  for (let i = 0; i < 3; i++) { put(join(r.dir, "m", `hot${i}.ts`), lines(2)); r.run(`git add . && git commit -qm m${i}`); }
  r.run(`git push -q origin master && git checkout -qb ${S2}`);
  put(join(r.dir, "ring.js"), lines(4)); put(join(r.dir, "accept.js"), lines(4));
  r.run(`git add . && git commit -qm s2 && git push -q origin ${S2}`);
  r.run(`git checkout -qb ${S4}`);
  put(join(r.dir, "payment.js"), lines(4));
  r.run(`git add . && git commit -qm s4 && git push -q origin ${S4} && git checkout -q master && git fetch -q`);
  return { ...r, log, gh: () => { try { return readFileSync(log, "utf8"); } catch { return ""; } } };
}

test("the main checkout on master: no committed section, gh not asked", async () => {
  const r = ghRepo();
  // wt's PR cache is warm with the real list (master -> flight/uploads… is open).
  mkdirSync(r.env.REX_MODS_CACHE, { recursive: true });
  writeFileSync(join(r.env.REX_MODS_CACHE, prsName(r.dir)), JSON.stringify({ list: PRS.map((p) => ({ ...p, author: p.author.login })) }));
  const base = branchBase(r, r.dir);
  assert.deepEqual([base.ref, base.from, base.label], [null, "base-branch", "uncommitted only: master is a base branch"]);
  assert.deepEqual(changedFiles(r, r.dir), []);
  assert.equal(r.gh(), "");
});

// The palette never waits on gh: what isn't known yet is asked by a
// detached `rxo base-refresh`; wait for it (its lock goes away).
async function settled(r) {
  const cache = r.env.REX_MODS_CACHE;
  for (let i = 0; i < 100; i++) {
    await new Promise((res) => setTimeout(res, 100));
    let files = [];
    try { files = readdirSync(cache); } catch { /* not yet */ }
    if (files.includes("open-bases.json") && !files.some((f) => f.endsWith(".lock"))) return;
  }
  throw new Error("rxo base-refresh didn't finish");
}

test("a stacked branch: its PR's base, asked in the background, whatever wt cached", async () => {
  const r = ghRepo();
  r.run(`git checkout -q ${S4}`);
  // wt's PR cache says something else: it isn't read.
  mkdirSync(r.env.REX_MODS_CACHE, { recursive: true });
  writeFileSync(join(r.env.REX_MODS_CACHE, prsName(r.dir)), JSON.stringify({ list: [{ headRefName: S4, baseRefName: "master" }] }));
  const cold = listAll(r, r.dir);
  assert.deepEqual([cold.base.ref, cold.base.label], ["origin/master", "vs master · looking up its PR"]);
  await settled(r);
  const warm = listAll(r, r.dir);
  assert.equal(warm.base.ref, `origin/${S2}`);
  assert.equal(warm.base.label, "vs checkout-redesign-cart-and-payment-slice-2-address-form");
  assert.deepEqual(warm.items.filter((i) => i.kind === "changed").map((i) => i.title), ["payment.js"]);
  assert.equal(r.gh().split("\n").filter(Boolean).length, 1);
  assert.deepEqual(listAll(r, r.dir), warm);
  assert.equal(r.gh().split("\n").filter(Boolean).length, 1, "the second list uses open's own cache");
});

test("a branch without a PR compares with origin's default; that answer is cached too", async () => {
  const r = ghRepo();
  r.run("git checkout -qb other/checkout-redesign-http-client-4 && echo x > b.js && git add b.js && git commit -qm b");
  branchBase(r, r.dir); await settled(r);
  const base = branchBase(r, r.dir);
  assert.deepEqual([base.ref, base.from, base.label], ["origin/master", "default", "vs master"]);
  branchBase(r, r.dir);
  assert.equal(r.gh().split("\n").filter(Boolean).length, 1);
});

test("the recorded herdrBase wins over the PR, without asking gh", async () => {
  const r = ghRepo();
  r.run(`git checkout -q ${S4} && git config branch.${S4}.herdrBase origin/master`);
  const base = branchBase(r, r.dir);
  assert.deepEqual([base.ref, base.from], ["origin/master", "recorded"]);
  assert.equal(r.gh(), "");
});

test("gh offline: the default base, said to be unsure", async () => {
  const r = ghRepo({ ghFails: true });
  r.run(`git checkout -q ${S4}`);
  branchBase(r, r.dir); await settled(r);
  const base = branchBase(r, r.dir);
  assert.deepEqual([base.ref, base.from, base.unsure, base.label], ["origin/master", "default", true, "vs master · GitHub unreachable"]);
});

test("a PR base that isn't fetched: no committed section, said so", async () => {
  const r = ghRepo();
  r.run(`git checkout -q ${S4} && git update-ref -d refs/remotes/origin/${S2}`);
  listAll(r, r.dir); await settled(r);
  const s = listAll(r, r.dir);
  assert.equal(s.base.label, "vs checkout-redesign-cart-and-payment-slice-2-address-form (not fetched)");
  assert.deepEqual(s.items.filter((i) => i.kind === "changed"), []);
});

// KITE-45's PR (#957) merged; Changed fell back to master (41 files,
// pnpm-lock.yaml among them). The store (ql.json) the labels keep has it,
// merged, with its base, as for real.
test("a branch whose PR merged: that PR's base, said so, from the labels' store without asking gh", async () => {
  const r = ghRepo();
  r.run(`git checkout -q ${S4}`);
  mkdirSync(r.env.REX_MODS_CACHE, { recursive: true });
  writeFileSync(join(r.env.REX_MODS_CACHE, "ql.json"), JSON.stringify({ prs: { [`acme/web#${S4}`]: { at: Date.now(),
    value: { number: 957, state: "MERGED", base: S2, repo: "acme/web", statusCheckRollup: [] } } } }));
  const s = listAll(r, r.dir);
  assert.deepEqual([s.base.ref, s.base.from, s.base.label], [`origin/${S2}`, "pr", "vs checkout-redesign-cart-and-payment-slice-2-address-form · its PR merged"]);
  assert.deepEqual(s.items.filter((i) => i.kind === "changed").map((i) => i.title), ["payment.js"]);
  assert.equal(r.gh(), "", "nothing asked: the store is fresh");
});

test("gh knows only a merged PR: its base; open-bases files of gone folders are dropped", async () => {
  const r = ghRepo();
  // gh pr list --state all: the branch's only PR, merged.
  writeFileSync(join(r.d, "bin", "gh"), `#!/bin/sh\necho "$*" >> ${r.log}\necho '[{"number":957,"state":"MERGED","headRefName":"${S4}","baseRefName":"${S2}","isCrossRepository":false,"author":{"login":"alex","is_bot":false}}]'\n`);
  mkdirSync(r.env.REX_MODS_CACHE, { recursive: true });
  writeFileSync(join(r.env.REX_MODS_CACHE, "open-bases-0a7f7f83cb1c.json"), JSON.stringify({ x: { base: null, at: 1 } }));
  writeFileSync(join(r.env.REX_MODS_CACHE, "open-bases.json"), JSON.stringify({ "/gone/folder": { x: { base: null, at: 1 } } }));
  r.run(`git checkout -q ${S4}`);
  branchBase(r, r.dir); await settled(r);
  const base = branchBase(r, r.dir);
  assert.deepEqual([base.ref, base.label], [`origin/${S2}`, "vs checkout-redesign-cart-and-payment-slice-2-address-form · its PR merged"]);
  assert.match(r.gh(), /--state all/);
  const files = readdirSync(r.env.REX_MODS_CACHE).filter((f) => f.startsWith("open-bases"));
  assert.deepEqual(files, ["open-bases.json"]);
  assert.deepEqual(Object.keys(JSON.parse(readFileSync(join(r.env.REX_MODS_CACHE, "open-bases.json"), "utf8"))), [r.dir]);
});

