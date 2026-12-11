// ql end to end: a throwaway repo with a local bare origin, fake gh and
// Linear; lookups go through the detached refresh as they do for real.
import { test, before } from "node:test";
import assert from "node:assert/strict";
import { writeFileSync, readFileSync, existsSync, mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import tls from "node:tls";
import net from "node:net";
import { spawnSync, spawn } from "node:child_process";
import { setup } from "../../shared/test/fixture.mjs";
import { ql, QL, cli, binOf, fake } from "./helpers.mjs";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const FAIL = { __typename: "CheckRun", name: "test", status: "COMPLETED", conclusion: "FAILURE", detailsUrl: "https://github.com/acme/demo/actions/runs/99/job/1", completedAt: "2026-12-10T00:00:00Z" };
const PASS = { __typename: "CheckRun", name: "lint", status: "COMPLETED", conclusion: "SUCCESS", detailsUrl: "https://x/lint", completedAt: "2026-12-10T00:00:00Z" };

let t, wt438, wt9;
const q = (args, cwd = wt438, input) => ql(args, { cwd, env: t.env, input });

// Wait for the detached refresh to finish (its lock goes away).
async function settle() {
  const lock = join(t.env.REX_MODS_CACHE, "ql-refresh.lock");
  for (let i = 0; i < 100; i++) { await sleep(100); if (!existsSync(lock) && existsSync(join(t.env.REX_MODS_CACHE, "ql.json"))) return; }
  throw new Error("ql refresh didn't finish");
}

before(() => {
  t = setup();
  mkdirSync(t.env.REX_MODS_HOME, { recursive: true });
  writeFileSync(join(t.env.REX_MODS_HOME, "config.json"), JSON.stringify({ linear: { workspace: "acme", githubOrgs: ["acme"] },
    links: { "acme/demo": [{ label: "Staging", url: "https://staging.example.dev/{branch}", pin: true }] } }));
  t.run("echo .worktrees/ >> .git/info/exclude && git worktree add -q .worktrees/MOSS-438 -b MOSS-438 origin/master && git worktree add -q .worktrees/MOSS-9 -b MOSS-9 origin/master", t.repo);
  wt438 = join(t.repo, ".worktrees", "MOSS-438"); wt9 = join(t.repo, ".worktrees", "MOSS-9");
  writeFileSync(join(t.d, "prs.json"), JSON.stringify([
    { number: 12, title: "Summary card", headRefName: "MOSS-438", baseRefName: "master", isDraft: false, reviewDecision: "APPROVED", statusCheckRollup: [FAIL, PASS] },
    { number: 55, title: "API side", headRefName: "api-moss-9", baseRefName: "main", isDraft: false, statusCheckRollup: [PASS] },
  ]));
  writeFileSync(join(t.d, "search.json"), JSON.stringify([
    { repository: { nameWithOwner: "acme/api" }, number: 55, url: "https://github.com/acme/api/pull/55", isDraft: false, title: "API side for MOSS-9", body: "", updatedAt: "2026-12-09T00:00:00Z" },
    { repository: { nameWithOwner: "acme/api" }, number: 56, url: "https://github.com/acme/api/pull/56", isDraft: false, title: "MOSS-90 lookalike", body: "", updatedAt: "2026-12-09T00:00:00Z" },
  ]));
  writeFileSync(join(t.d, "deployments.json"), JSON.stringify({ "MOSS-438": [{ id: 5, environment: "preview", url: "https://pr-12.example.dev" }] }));
});

test("label: the folder name at once, then the PR, CI and review once looked up", async () => {
  assert.equal(q(["label"]).stdout.trim(), "MOSS-438");
  await settle();
  assert.equal(q(["label"]).stdout.trim(), "MOSS-438 · #12 ✕ 1/2 approved");
  writeFileSync(join(wt438, "new.txt"), "x");
  assert.equal(q(["label"]).stdout.trim(), "MOSS-438 · #12 ✕ 1/2 approved · ±1", "git counts are never cached");
});

test("links: failing run first, PR, Linear, preview, pinned link, repo, re-run, editor", async () => {
  q(["links", "--json"]); await settle();
  const r = q(["links", "--json"]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.deepEqual(r.out.items.map((i) => i.id), ["ci", "pr", "linear", "project", "preview", "mine-0", "repo", "rerun", "edit"]);
  const by = Object.fromEntries(r.out.items.map((i) => [i.id, i]));
  assert.equal(by.ci.url, "https://github.com/acme/demo/actions/runs/99/job/1");
  assert.equal(by.linear.detail, "In Progress");
  assert.equal(by.preview.url, "https://pr-12.example.dev");
  assert.equal(by["mine-0"].url, "https://staging.example.dev/MOSS-438");
});

test("no PR on the branch: open PRs naming its issue elsewhere in the org", async () => {
  q(["label"], wt9); await settle();
  q(["label"], wt9); await settle(); // the PR lookup said none; now the search
  assert.equal(q(["label"], wt9).stdout.trim(), "MOSS-9 · api#55 ✓");
});

test("rerun: gh run rerun --failed for the failing Actions run", () => {
  const r = q(["rerun", "--json"]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.deepEqual(r.out.rerun, ["99"]);
  assert.match(readFileSync(join(t.d, "gh.log"), "utf8"), /run rerun 99/);
});

test("labels: sets owned tabs only, remembers what it set", async () => {
  q(["label"]); await settle(); // the rerun made it look the PR up again
  const tabs = [
    { session_id: "s", window_id: "window:01-0000000a", label: "Window 0000000a", cwd: wt438, live: true },
    { session_id: "s", window_id: "window:01-0000000b", label: "my notes", cwd: wt438, live: true },
    { session_id: "s", window_id: "window:01-0000000c", label: "Window 0000000c", cwd: t.d, live: true },
  ];
  const r = q(["labels", "--json"], t.d, JSON.stringify(tabs));
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.deepEqual(r.out.set.map((x) => x.window_id), ["window:01-0000000a"]);
  assert.match(r.out.set[0].label, /^MOSS-438 · #12/);
  const known = JSON.parse(readFileSync(join(t.env.REX_MODS_STATE, "tabs.json"), "utf8"));
  assert.equal(known["window:01-0000000a"].lastLabel, r.out.set[0].label);
  // Its own label is still ours next time (a change in state replaces it).
  writeFileSync(join(wt438, "more.txt"), "y");
  const again = q(["labels", "--json"], t.d, JSON.stringify([{ ...tabs[0], label: r.out.set[0].label }]));
  assert.match(again.out.set[0].label, /±2$/);
});

test("a base branch and a folder outside git: no lookups, no label", () => {
  assert.equal(q(["label"], t.repo).stdout.trim(), "demo", "a main checkout on its default branch: the repo");
  const r = q(["label", "--json"], t.d);
  assert.equal(r.code, 1);
  assert.match(r.out.error, /isn't in a git repo/);
});

test("links --stdin: the tab's dev servers and on-screen URLs, in a repo or not", () => {
  const extra = JSON.stringify({ ports: [{ status: "ok", ports: [{ port: 4321, address: "::", protocol: "tcp", pid: 3 }], processes: [{ pid: 3, user_id: 1, name: "astro" }] }],
    screen: "Local: http://localhost:4321/\nsee https://docs.example.dev/x." });
  const r = q(["links", "--stdin", "--json"], t.d, extra);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.deepEqual(r.out.items.map((i) => i.url), ["http://localhost:4321", "https://docs.example.dev/x"]);
  assert.equal(r.out.root, null);
  const inRepo = q(["links", "--stdin", "--json"], wt438, extra);
  assert.ok(inRepo.out.items.findIndex((i) => i.id === "port-4321") > inRepo.out.items.findIndex((i) => i.id === "repo"));
  const none = q(["links", "--stdin", "--json"], t.d, "{}");
  assert.equal(none.code, 1);
  assert.match(none.out.error, /Nothing to open here/);
});

// As `git worktree add -b <b> <path> origin/flight/…` leaves it (wt before
// --no-track, and KITE-44 for real): the branch tracks its flight, is fully
// pushed to origin/<branch>, and has commits the flight doesn't.
test("↑ counts commits not on origin/<branch>, not commits since the base it tracks", () => {
  const b = "feature/checkout-redesign-cart-and-payment-slice-1-cart-summary-card";
  const dir = join(t.repo, ".worktrees", "KITE-44");
  t.run(`git worktree add -q -b ${b} ${dir} origin/flight/checkout-redesign && git -C ${dir} branch -q --set-upstream-to origin/flight/checkout-redesign`, t.repo);
  t.run("for i in 1 2 3; do echo $i > s$i.txt && git add . && git commit -qm s$i; done", dir);
  assert.equal(q(["status", "--json"], dir).out.git.ahead, 3, "never pushed: the commits on no remote branch");
  t.run(`git push -q origin ${b}`, dir);
  const s = q(["status", "--json"], dir).out;
  assert.deepEqual([s.git.ahead, s.git.behind], [0, 0], "pushed: nothing ahead, though it's 3 past its base");
  assert.doesNotMatch(q(["label"], dir).stdout, /↑/);
  t.run("echo 4 > s4.txt && git add . && git commit -qm s4", dir);
  assert.equal(q(["label"], dir).stdout.trim(), "KITE-44 · ↑1");
});

test("a repo with no origin (local only, like rex-mods): its name and changes, nothing to push", () => {
  const dir = join(t.d, "rex-mods");
  t.run(`git init -q -b main ${dir} && cd ${dir} && echo a > a && git add . && git commit -qm a && echo b > b`);
  assert.equal(q(["label"], dir).stdout.trim(), "rex-mods · ±1");
});

test("links before the first lookup says it's loading (no PR row yet isn't no PR)", async () => {
  t.run("git worktree add -q .worktrees/MOSS-77 -b MOSS-77 origin/master", t.repo);
  const dir = join(t.repo, ".worktrees", "MOSS-77");
  await settle();
  const first = q(["links", "--json"], dir);
  assert.equal(first.out.loading, true);
  assert.equal(first.out.items.find((i) => i.id === "linear").detail, "looking up…");
  await settle();
  assert.equal(q(["links", "--json"], dir).out.loading, false);
});

test("lookups asked for while a refresh runs are queued and done by it, not dropped", async () => {
  await settle();
  const lock = join(t.env.REX_MODS_CACHE, "ql-refresh.lock");
  writeFileSync(lock, "1"); // a refresh running
  t.run("git worktree add -q .worktrees/MOSS-88 -b MOSS-88 origin/master", t.repo);
  const dir = join(t.repo, ".worktrees", "MOSS-88");
  q(["label"], dir);
  const queued = JSON.parse(readFileSync(join(t.env.REX_MODS_CACHE, "ql-queue.json"), "utf8"));
  assert.ok(queued.some((j) => j.kind === "pr" && j.branch === "MOSS-88"), JSON.stringify(queued));
  // The running refresh ends by taking up the queue.
  rmSync(lock);
  const r = q(["refresh", "--jobs", "[]"], t.repo);
  assert.equal(r.code, 0, r.stderr);
  assert.ok("acme/demo#MOSS-88" in JSON.parse(readFileSync(join(t.env.REX_MODS_CACHE, "ql.json"), "utf8")).prs);
  assert.deepEqual(JSON.parse(readFileSync(join(t.env.REX_MODS_CACHE, "ql-queue.json"), "utf8")), []);
});

// with a refused key, Cmd-W said "Linear refused the API key" and Cmd-L "no Linear API key".
test("links with a key Linear refuses: the same words as Cmd-W", async () => {
  const u = setup();
  mkdirSync(u.env.REX_MODS_HOME, { recursive: true });
  writeFileSync(join(u.env.REX_MODS_HOME, "config.json"), JSON.stringify({ linear: { workspace: "acme", githubOrgs: ["acme"] } }));
  // Linear's real answer to a bad key.
  writeFileSync(join(u.d, "bin", "curl"), `#!/bin/sh\ncat >/dev/null\necho '{"errors":[{"message":"Authentication required, not authenticated","extensions":{"code":"AUTHENTICATION_ERROR","type":"authentication error","userPresentableMessage":"You need to authenticate to access this operation."}}]}'\n`);
  u.run("echo .worktrees/ >> .git/info/exclude && git worktree add -q .worktrees/MOSS-438 -b MOSS-438 origin/master", u.repo);
  const dir = join(u.repo, ".worktrees", "MOSS-438");
  ql(["links", dir, "--json"], { cwd: dir, env: u.env });
  const lock = join(u.env.REX_MODS_CACHE, "ql-refresh.lock");
  for (let i = 0; i < 100 && (existsSync(lock) || !existsSync(join(u.env.REX_MODS_CACHE, "ql.json"))); i++) await sleep(100);
  const r = ql(["links", dir, "--json"], { cwd: dir, env: u.env }).out;
  assert.equal(r.items.find((i) => i.id === "linear").detail, "Linear refused the API key (see README)");
});

// vite on 8080 served https; the row said http://localhost:8080. A real TLS
// listener (a throwaway cert) and a plain one, in the real vite ports reply's shape.
const openssl = spawnSync("sh", ["-c", "command -v openssl"]).status === 0;
test("links: a dev server that answers TLS is https, a plain one http (not on screen)", { skip: !openssl }, async () => {
  const d = t.d;
  spawnSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", join(d, "key.pem"), "-out", join(d, "cert.pem"), "-days", "1", "-subj", "/CN=localhost"]);
  const tlsServer = tls.createServer({ key: readFileSync(join(d, "key.pem")), cert: readFileSync(join(d, "cert.pem")) }, (s) => s.end());
  const plain = net.createServer((s) => s.end());
  // Dev servers' ports are below the ephemeral range (49152 and up isn't listed).
  const listen = (srv, host) => new Promise((res, rej) => {
    const tryPort = (n) => { srv.once("error", (e) => (n < 20 ? tryPort(n + 1) : rej(e))); srv.listen(20000 + Math.floor(Math.random() * 20000), host, () => res()); };
    tryPort(0);
  });
  await listen(tlsServer, "0.0.0.0"); await listen(plain, "127.0.0.1");
  try {
    const vite = JSON.parse(readFileSync(new URL("./data/ports-vite-https.json", import.meta.url), "utf8"));
    const reply = (port) => ({ ...vite, ports: [{ ...vite.ports[0], port }] });
    const extra = JSON.stringify({ ports: [reply(tlsServer.address().port), reply(plain.address().port)], screen: "" });
    // Not spawnSync: the listeners live in this process's event loop.
    const r = await new Promise((res) => {
      const c = spawn(QL, ["links", "--stdin", "--json"], { cwd: t.d, env: t.env });
      let out = ""; c.stdout.on("data", (b) => { out += b; });
      c.on("close", (code) => res({ code, out: JSON.parse(out || "null"), stdout: out, stderr: "" }));
      c.stdin.end(extra);
    });
    assert.equal(r.code, 0, r.stdout + r.stderr);
    assert.deepEqual(r.out.items.map((i) => i.url).sort(), [`https://localhost:${tlsServer.address().port}`, `http://localhost:${plain.address().port}`].sort());
  } finally { tlsServer.close(); plain.close(); }
});

// tabs.json kept 10 entries for 5 live tabs (closed windows never left).
test("labels from a sweep of every session: tabs.json forgets windows that are gone", () => {
  const file = join(t.env.REX_MODS_STATE, "tabs.json");
  mkdirSync(t.env.REX_MODS_STATE, { recursive: true });
  writeFileSync(file, JSON.stringify({ "window:01-0000000a": { lastLabel: "a", at: 1 }, "window:01-0000000d": { lastLabel: "dark-mode · ±32", at: 1 },
    "window:01-0000000e": { lastLabel: "main · ±8", header: true, at: 1 } }));
  // A sweep of some sessions only (no alive list): nothing is forgotten.
  q(["labels", "--json"], t.d, JSON.stringify([{ session_id: "s", window_id: "window:01-0000000a", label: "a", cwd: t.d }]));
  assert.equal(Object.keys(JSON.parse(readFileSync(file, "utf8"))).length, 3);
  const r = q(["labels", "--json"], t.d, JSON.stringify({ tabs: [{ session_id: "s", window_id: "window:01-0000000a", label: "a", cwd: t.d }],
    alive: ["window:01-0000000a", "window:01-0000000f"] }));
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.deepEqual(Object.keys(JSON.parse(readFileSync(file, "utf8"))), ["window:01-0000000a"]);
});

// Builds abort on a panic; the hook answers first. ql's label paths answer
// "change nothing" (exit 0), the rest an error (exit 1), never a SIGABRT.
test("a bug (a panic) gets a safe answer, not an abort", () => {
  const env = { ...t.env, REX_MODS_TEST_PANIC: "1" };
  const run = (bin, args) => cli(bin, args, { cwd: wt438, env, input: "[]" });
  const labels = run(QL, ["labels", "--json"]);
  assert.equal(labels.code, 0);
  assert.deepEqual(labels.out, { set: [], jobs: 0, refreshing: false, unread: 0 });
  assert.match(labels.stderr, /^ql: internal error: .*REX_MODS_TEST_PANIC/);
  assert.deepEqual(run(QL, ["label", "--json"]).out, { label: null });
  const plain = run(QL, ["label"]);
  assert.deepEqual([plain.code, plain.stdout], [0, "\n"]);
  for (const [bin, name] of [[QL, "ql"], [binOf("worktree", "wt"), "wt"], [binOf("open", "rxo"), "rxo"]]) {
    const r = run(bin, ["list", "--json"]);
    assert.equal(r.code, 1, name);
    assert.match(r.out.error, new RegExp(`^${name}: internal error`), name);
  }
});

// A git call that doesn't run (a spawn failure, a timeout, a signal) says
// nothing about the repo: the tab keeps its label. Before, a failed `git
// status` or origin lookup read as "no branch" or "no origin", and a sweep
// downgraded "MOSS-438 · #12 …" to the bare folder name.
test("labels: a git call that fails to run keeps the tab's label", async () => {
  const tab = { session_id: "s", window_id: "window:01-0000000f", label: "Window 0000000f", cwd: wt438, live: true };
  q(["label"]); await settle(); // the PR looked up
  const good = q(["labels", "--json"], t.d, JSON.stringify([tab]));
  assert.equal(good.code, 0, good.stderr);
  const label = good.out.set[0].label;
  assert.match(label, /^MOSS-438 · #12/);
  const dir = join(t.d, "flaky-git");
  for (const [what, match] of [["status", "status"], ["origin", "remote.origin.url"], ["counts", "rev-list"], ["upstream", "@{u}"]]) {
    rmSync(dir, { recursive: true, force: true });
    // Dies by a signal on the one call (as git does when it can't start or
    // is killed at a timeout); every other call is the real git.
    fake(dir, "git", `case "$*" in *${JSON.stringify(match).slice(1, -1)}*) kill -KILL $$ ;; esac\nexec /usr/bin/git "$@"`);
    const env = { ...t.env, PATH: `${join(dir, "bin")}:${t.env.PATH}` };
    const r = ql(["labels", "--json"], { cwd: t.d, env, input: JSON.stringify([{ ...tab, label }]) });
    assert.equal(r.code, 0, `${what}: ${r.stderr}`);
    assert.deepEqual(r.out.set, [], `${what} failed: the label stays ${label}`);
    assert.equal(r.out.unread, 1, `${what}: the tab counts as unread`);
  }
});
