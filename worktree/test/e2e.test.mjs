// End to end: wt against a throwaway repo whose origin is a local bare repo
// (its URL looks like GitHub through url.<bare>.insteadOf), with fake gh and
// Linear. Never touches a real repo, config or Rex.
import { test } from "node:test";
import assert from "node:assert/strict";
import { writeFileSync, readFileSync, existsSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { createHash } from "node:crypto";
import { setup } from "./fixture.mjs";
import { fake } from "../../shared/test/helpers.mjs";

// Wait for the background wt refresh (its lock goes away).
async function settled(t) {
  for (let i = 0; i < 100; i++) {
    await new Promise((r) => setTimeout(r, 100));
    if (!readdirSync(t.env.REX_MODS_CACHE).some((f) => f.endsWith(".lock"))) return;
  }
  throw new Error("wt refresh didn't finish");
}

test("suggest never waits: a cold cache says loading and updating, then the refresh's answers", async () => {
  const t = setup();
  t.wt(["create", "fix-c", "--json"]);
  const started = Date.now();
  const cold = t.wt(["suggest", "--json"]);
  assert.equal(cold.code, 0, cold.stderr);
  assert.ok(Date.now() - started < 3000, "no wait for the network");
  assert.deepEqual(cold.out.loading, { issue: true, pr: true, project: true });
  assert.equal(cold.out.updating, true);
  assert.deepEqual(cold.out.items.map((i) => [i.id, i.detail]), [[`wt:${t.repo}/.worktrees/fix-c`, "…"], [`wt:${t.repo}`, "here · …"]],
    "the main checkout is a row too");
  await settled(t);
  const warm = t.wt(["suggest", "--json"]);
  assert.deepEqual(warm.out.loading, { issue: false, pr: false, project: false });
  assert.equal(warm.out.updating, false);
  assert.equal(warm.out.items.find((i) => i.id === `wt:${t.repo}/.worktrees/fix-c`).detail, "no commits");
  assert.ok(warm.out.items.some((i) => i.id === "issue:MOSS-438"));
  // Uncommitted counts come from the cache only (up to a minute old), never live.
  writeFileSync(join(t.repo, ".worktrees", "fix-c", "new.txt"), "x");
  assert.equal(t.wt(["suggest", "--json"]).out.items.find((i) => i.id === `wt:${t.repo}/.worktrees/fix-c`).detail, "no commits");
});

test("suggest while a refresh is running: updating, the last answers, and no second refresh", async () => {
  const t = setup();
  t.wt(["suggest", "--json"]); await settled(t);
  const cache = t.env.REX_MODS_CACHE;
  // Every answer stale, and a refresh in flight (its lock, just taken).
  for (const f of readdirSync(cache).filter((f) => f.endsWith(".json"))) {
    const p = join(cache, f), v = JSON.parse(readFileSync(p, "utf8"));
    if (v && typeof v === "object" && "at" in v) writeFileSync(p, JSON.stringify({ ...v, at: 1 }));
  }
  writeFileSync(join(cache, `refresh-${createHash("sha1").update(t.repo).digest("hex").slice(0, 12)}.lock`), "1");
  const prLists = () => readFileSync(join(t.d, "gh.log"), "utf8").split("\n").filter((l) => l === "pr list").length;
  const before = prLists();
  const r = t.wt(["suggest", "--json"]);
  assert.equal(r.out.updating, true);
  assert.deepEqual(r.out.loading, { issue: false, pr: false, project: false }, "stale isn't loading: the last answers show");
  assert.ok(r.out.items.some((i) => i.id === "issue:MOSS-438"));
  await new Promise((res) => setTimeout(res, 1500));
  assert.equal(prLists(), before, "no second refresh");
});

test("suggest: a branch merged into the main checkout's branch says so and goes last; untouched says no commits", async () => {
  const t = setup();
  const m = t.wt(["create", "fix-m", "--json"]).out.path;
  t.wt(["create", "fix-u", "--json"]);
  t.run("echo m > m.txt && git add . && git commit -qm m", m);
  t.run("git merge -q --no-edit fix-m", t.repo);
  t.wt(["suggest", "--json"]); await settled(t);
  const rows = t.wt(["suggest", "--json"]).out.items.filter((i) => i.kind === "worktree").map((i) => [i.title, i.detail]);
  assert.deepEqual(rows, [["fix-u", "no commits"], ["demo", "here"], ["fix-m", "merged into master · clean up"]]);
});

test("suggest in a repo outside linear.githubOrgs: no Linear issues, projects or lookups", async () => {
  const t = setup();
  writeFileSync(join(t.env.REX_MODS_HOME, "config.json"), JSON.stringify({ linear: { workspace: "acme", githubOrgs: ["other-org"] } }));
  t.wt(["create", "MOSS-438", "--json"]);
  rmSync(join(t.d, "curl.log"), { force: true });
  t.wt(["suggest", "--json"]); await settled(t);
  const r = t.wt(["suggest", "--json"]).out;
  assert.equal(r.linear, false);
  assert.equal(r.counts.issue, 0);
  assert.equal(r.counts.project, 0);
  assert.deepEqual(r.loading, { issue: false, pr: false, project: false });
  assert.ok(!r.items.some((i) => i.kind === "issue"));
  assert.ok(!existsSync(join(t.d, "curl.log")), "Linear was never asked");
});

// rex-mods has no remote; gh said "no git remotes found" in the PR source's note.
test("suggest in a repo with no GitHub remote: no Pull requests source and no gh error", async () => {
  const t = setup();
  t.run("git remote remove origin", t.repo);
  writeFileSync(join(t.d, "bin", "gh"), `#!/bin/sh\necho 'no git remotes found' >&2\nexit 1\n`);
  t.wt(["suggest", "--json"]); await settled(t);
  const r = t.wt(["suggest", "--json"]).out;
  assert.equal(r.github, false);
  assert.equal(r.notes.pr, undefined);
  assert.equal(r.loading.pr, false);
  assert.equal(r.counts.pr, 0);
});

test("suggest says why a source is empty: no Linear key, GitHub unreachable (and how old the PRs are)", async () => {
  const t = setup({ linear: false });
  t.wt(["suggest", "--json"]); await settled(t);
  assert.equal(t.wt(["suggest", "--json"]).out.notes.issue, "no Linear API key (see README)");
  // gh offline, as seen for real: the last PRs stay, with their age.
  const cache = t.env.REX_MODS_CACHE;
  const f = readdirSync(cache).find((x) => x.startsWith("prs-"));
  const prs = JSON.parse(readFileSync(join(cache, f), "utf8"));
  writeFileSync(join(cache, f), JSON.stringify({ ...prs, at: 1, okAt: Date.now() - 12 * 60_000 }));
  writeFileSync(join(t.d, "bin", "gh"), `#!/bin/sh\necho 'Post "https://api.github.com/graphql": dial tcp 20.205.243.168:443: connect: operation timed out' >&2\nexit 1\n`);
  t.wt(["suggest", "--json"]); await settled(t);
  const r = t.wt(["suggest", "--json"]).out;
  assert.equal(r.notes.pr, "GitHub unreachable · 12m old");
  assert.ok(r.items.some((i) => i.id === "pr:7"), "the last answer still shows");
});

test("one PR store: wt's refresh fills the one the labels read, and a newer label lookup shows in suggest", async () => {
  const t = setup();
  const p = t.wt(["create", "#7", "--json"]).out.path;
  t.wt(["suggest", "--json"]); await settled(t);
  const storeFile = join(t.env.REX_MODS_CACHE, "ql.json");
  const store = JSON.parse(readFileSync(storeFile, "utf8"));
  assert.equal(store.prs["acme/demo#feature/pr-7"].value.number, 7, "wt's answer is in quick-links' store");
  const row = () => t.wt(["suggest", "--json"]).out.items.find((i) => i.id === `wt:${p}`).detail;
  assert.match(row(), /#7 ✕ 1\/1/);
  // quick-links looked it up again since: CI went green.
  store.prs["acme/demo#feature/pr-7"] = { at: Date.now() + 1000, value: { ...store.prs["acme/demo#feature/pr-7"].value,
    statusCheckRollup: [{ __typename: "CheckRun", name: "ci", status: "COMPLETED", conclusion: "SUCCESS", completedAt: "2026-12-10T01:00:00Z" }] } };
  writeFileSync(storeFile, JSON.stringify(store));
  assert.match(row(), /#7 ✓/);
});

test("create wt:<main checkout> opens the main checkout as it is", () => {
  const t = setup();
  const r = t.wt(["create", `wt:${t.repo}`, "--json"]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.deepEqual([r.out.path, r.out.created, r.out.label, r.out.branch], [t.repo, false, "demo", "master"]);
});

test("suggest: issues, PRs and the typed branch; the second call uses the cache", async () => {
  const t = setup();
  t.wt(["suggest", "--json"]); await settled(t);
  const r = t.wt(["suggest", "--json"]);
  assert.equal(r.code, 0, r.stderr);
  assert.equal(r.out.repo.root, t.repo);
  assert.equal(r.out.repo.name, "demo");
  const ids = r.out.items.map((i) => i.id);
  assert.ok(ids.includes("issue:MOSS-438"), ids.join(","));
  assert.ok(ids.includes("pr:7"));
  assert.ok(!ids.some((i) => i.startsWith("new:")));
  const issue = r.out.items.find((i) => i.id === "issue:MOSS-438");
  assert.equal(issue.title, "MOSS-438");
  assert.equal(issue.subtitle, "Summary card");
  assert.equal(issue.detail, "In Progress");
  const typed = t.wt(["suggest", "fix login", "--json"]);
  assert.ok(typed.out.items.some((i) => i.id === "new:fix login"));
  assert.equal(readFileSync(join(t.d, "gh.log"), "utf8").split("\n").filter((l) => l === "pr list").length, 2, "one refresh: open PRs, and those asking for your review");
});

test("suggest without gh or a Linear key still offers worktrees and the typed branch", () => {
  const t = setup({ gh: false, linear: false });
  t.wt(["create", "fix-a", "--json"]);
  const r = t.wt(["suggest", "x", "--json"]);
  assert.equal(r.code, 0, r.stderr);
  assert.deepEqual(r.out.items.map((i) => i.id), [`wt:${t.repo}/.worktrees/fix-a`, "new:x"]);
});

test("create a branch: fresh base, recorded, .env copied, .worktrees/ excluded; again is a no-op", () => {
  const t = setup();
  const r = t.wt(["create", "fix-x", "--json"]);
  assert.equal(r.code, 0, r.stderr);
  const path = join(t.repo, ".worktrees", "fix-x");
  assert.deepEqual({ ...r.out, guessedSetup: undefined }, { path, branch: "fix-x", base: "origin/master", created: true, tracks: false, startCommand: null,
    label: "fix-x", repo: { root: t.repo, name: "demo" }, guessedSetup: undefined });
  assert.equal(t.run("git config branch.fix-x.herdrBase", t.repo).trim(), "origin/master");
  assert.equal(readFileSync(join(path, ".env"), "utf8"), "SECRET=1\n");
  assert.ok(existsSync(join(path, ".env.local")));
  assert.match(readFileSync(join(t.repo, ".git", "info", "exclude"), "utf8"), /^\.worktrees\/$/m);
  assert.equal(t.run("git status --porcelain --untracked-files=all", t.repo).includes(".worktrees"), false);
  const again = t.wt(["create", "fix-x", "--json"]);
  assert.equal(again.out.created, false);
  assert.equal(again.out.path, path);
  // From inside the worktree, the repo is still the main checkout.
  assert.equal(t.wt(["create", "fix-x", "--json"], path).out.path, path);
});

test("create a branch origin already has: it tracks origin's, not a new branch from the base", () => {
  const t = setup();
  const r = t.wt(["create", "flight/checkout-redesign", "--json"]);
  assert.equal(r.code, 0, r.stderr);
  assert.equal(r.out.created, true);
  assert.equal(r.out.tracks, true);
  assert.equal(r.out.path, join(t.repo, ".worktrees", "checkout-redesign"));
  assert.equal(t.run("git rev-parse --abbrev-ref @{u}", r.out.path).trim(), "origin/flight/checkout-redesign");
  assert.equal(t.run("git rev-parse HEAD", r.out.path).trim(), t.run("git rev-parse origin/flight/checkout-redesign", t.repo).trim());
  // Its base (where the work lands) is still the repo's default.
  assert.equal(r.out.base, "origin/master");
  assert.equal(t.run("git config branch.flight/checkout-redesign.herdrBase", t.repo).trim(), "origin/master");
});

test("create a branch only origin has (no remote-tracking ref here yet): asked of origin, then tracked", () => {
  const t = setup();
  t.run("git branch flight/loyalty-points && git push -q origin flight/loyalty-points && git branch -D flight/loyalty-points && git update-ref -d refs/remotes/origin/flight/loyalty-points", t.repo);
  assert.equal(t.run("git branch -r", t.repo).includes("loyalty-points"), false);
  const r = t.wt(["create", "flight/loyalty-points", "--json"]);
  assert.equal(r.code, 0, r.stderr);
  assert.equal(r.out.tracks, true);
  assert.equal(t.run("git rev-parse --abbrev-ref @{u}", r.out.path).trim(), "origin/flight/loyalty-points");
});

test("create a branch origin hasn't: a new local branch from the base, nothing pushed", () => {
  const t = setup();
  const r = t.wt(["create", "flight/cart-polish", "--json"]);
  assert.equal(r.code, 0, r.stderr);
  assert.equal(r.out.tracks, false);
  assert.equal(r.out.base, "origin/master");
  assert.equal(t.run("git rev-parse --abbrev-ref --symbolic-full-name @{u} 2>/dev/null || echo none", r.out.path).trim(), "none");
  assert.equal(t.run("git ls-remote --heads origin flight/cart-polish", t.repo).trim(), "");
});

test("create --expect-tracking: refused (nothing created) when origin's branch isn't as the list said", () => {
  const t = setup();
  const a = t.wt(["create", "flight/cart-polish", "--expect-tracking", "yes", "--json"]);
  assert.equal(a.code, 1);
  assert.match(a.out.error, /origin/);
  assert.equal(existsSync(join(t.repo, ".worktrees", "cart-polish")), false);
  const b = t.wt(["create", "flight/checkout-redesign", "--expect-tracking", "no", "--json"]);
  assert.equal(b.code, 1);
  assert.equal(existsSync(join(t.repo, ".worktrees", "checkout-redesign")), false);
  assert.equal(t.wt(["create", "flight/cart-polish", "--expect-tracking", "no", "--json"]).code, 0);
  assert.equal(t.wt(["create", "flight/checkout-redesign", "--expect-tracking", "yes", "--json"]).code, 0);
});

test("create: a prefixed name lands in the last part's folder; bad names are refused", () => {
  const t = setup();
  const r = t.wt(["create", "hotfix/REEF-140", "--json"]);
  assert.equal(r.code, 0, r.stderr);
  assert.equal(r.out.path, join(t.repo, ".worktrees", "REEF-140"));
  assert.equal(r.out.branch, "hotfix/REEF-140");
  const bad = t.wt(["create", "a/../b", "--json"]);
  assert.equal(bad.code, 1);
  assert.match(bad.out.error, /letters, numbers/);
});

test("suggest: the Projects source groups worktrees by Linear project (issue or flight branch), from the cache", () => {
  const t = setup();
  for (const n of ["MOSS-438", "flight/checkout-redesign", "fix-a"]) assert.equal(t.wt(["create", n, "--json"]).code, 0);
  assert.equal(t.wt(["refresh", "--json"]).code, 0);
  const r = t.wt(["suggest", "--json"]);
  assert.equal(r.code, 0, r.stderr);
  const wt = (label) => `wt:${t.repo}/.worktrees/${label}`;
  assert.equal(r.out.counts.project, 1);
  // Worktrees share a commit here, so their order within a group isn't fixed.
  const ids = r.out.projects.items.map((i) => i.id);
  assert.deepEqual([ids[0], ids.slice(1, 3).sort(), ids[3], ids[4]],
    ["tab:proj:checkout-redesign", [wt("MOSS-438"), wt("checkout-redesign")].sort(), "tab:proj:none", wt("fix-a")]);
  assert.equal(r.out.projects.items[0].detail, "2 worktrees");
  const v = r.out.projects.views["checkout-redesign"];
  assert.equal(v.url, "https://linear.app/x/project/checkout-redesign-abc123def456");
  assert.deepEqual(v.worktrees.map((w) => w.label).sort(), ["MOSS-438", "checkout-redesign"]);
  // The All view's rows are unchanged: no project rows among them.
  assert.ok(!r.out.items.some((i) => i.kind === "project"));
});

test("suggest: projects.list has the projects with a flight worktree or one of your issues, from the cache", () => {
  const t = setup();
  assert.equal(t.wt(["create", "flight/checkout-redesign", "--json"]).code, 0);
  assert.equal(t.wt(["refresh", "--json"]).code, 0);
  const r = t.wt(["suggest", "--json"]);
  assert.equal(r.code, 0, r.stderr);
  const p = r.out.projects.list.find((x) => x.key === "checkout-redesign");
  assert.ok(p, JSON.stringify(r.out.projects.list));
  assert.equal(p.name, "Checkout redesign");
  assert.deepEqual(p.worktree, { path: join(t.repo, ".worktrees", "checkout-redesign"), label: "checkout-redesign", branch: "flight/checkout-redesign" });
  assert.ok(p.issues >= 1, "your open issues in it");
  assert.ok(r.out.items.filter((i) => i.kind === "issue").every((i) => "project" in i));
  assert.ok(r.out.items.some((i) => i.kind === "issue" && i.project === "Checkout redesign"));
});

test("create an issue: its Linear project's flight branch is the base", () => {
  const t = setup();
  const r = t.wt(["create", "MOSS-438", "--json"]);
  assert.equal(r.code, 0, r.stderr);
  assert.equal(r.out.base, "origin/flight/checkout-redesign");
  assert.equal(r.out.branch, "MOSS-438");
  const plain = t.wt(["create", "MOSS-9", "--json"]);
  assert.equal(plain.out.base, "origin/master");
  const based = t.wt(["create", "MOSS-10", "--base", "origin/flight/checkout-redesign", "--json"]);
  assert.equal(based.out.base, "origin/flight/checkout-redesign");
});

test("create a PR: its own branch, tracking origin's", () => {
  const t = setup();
  const r = t.wt(["create", "#7", "--json"]);
  assert.equal(r.code, 0, r.stderr);
  assert.equal(r.out.branch, "feature/pr-7");
  assert.equal(r.out.path, join(t.repo, ".worktrees", "pr-7"));
  assert.equal(t.run("git rev-parse --abbrev-ref @{u}", r.out.path).trim(), "origin/feature/pr-7");
  assert.ok(existsSync(join(r.out.path, "pr.txt")));
});

test("after-creating choices: saved per repo, used by create, overridable per create", () => {
  const t = setup();
  const set = t.wt(["after", "--setup", "echo hi", "--agent", "on", "--json"]);
  assert.deepEqual(set.out.after, { env: true, setup: true, agent: true, cmd: "echo hi" });
  const r = t.wt(["create", "fix-y", "--json"]);
  assert.deepEqual(r.out.startCommand, ["sh", "-c", "echo hi && exec claude"]);
  const r2 = t.wt(["create", "fix-z", "--no-setup", "--no-agent", "--no-env", "--json"]);
  assert.equal(r2.out.startCommand, null);
  assert.equal(existsSync(join(r2.out.path, ".env")), false);
  t.wt(["after", "--setup", "off", "--agent", "off"]);
  assert.deepEqual(t.wt(["after", "--json"]).out.after, { env: true, setup: false, agent: false, cmd: "echo hi" });
  assert.equal(t.wt(["after", "--agent", "maybe"]).code, 1);
  // The header line is gone: --header says so and changes nothing.
  const h = t.wt(["after", "--header", "on"]);
  assert.equal(h.code, 1);
  assert.match(h.stderr, /--header was removed/);
  assert.equal("header" in t.wt(["after", "--json"]).out.after, false);
});

test("list: state, PR with CI, Linear status, merged and clean", () => {
  const t = setup();
  t.wt(["create", "MOSS-438", "--json"]);
  const pr = t.wt(["create", "#7", "--json"]).out.path;
  writeFileSync(join(pr, "new.txt"), "x");
  const r = t.wt(["list", "--json"]);
  assert.equal(r.code, 0, r.stderr);
  const byLabel = Object.fromEntries(r.out.worktrees.map((w) => [w.label, w]));
  assert.equal(byLabel["pr-7"].dirty, 1);
  assert.equal(byLabel["pr-7"].pr.number, 7);
  assert.equal(byLabel["pr-7"].pr.ci, "failing");
  assert.equal(byLabel["MOSS-438"].linear.id, "MOSS-438");
  assert.equal(byLabel["MOSS-438"].linear.status, "In Progress");
  assert.equal(byLabel["MOSS-438"].base, "origin/flight/checkout-redesign");
  assert.equal(byLabel["MOSS-438"].merged, false);
  // Human output names each worktree.
  assert.match(t.wt(["list"]).stdout, /MOSS-438/);
});

test("push sets the upstream; sync refuses dirty, and rebase of a pushed branch needs --yes", () => {
  const t = setup();
  const p = t.wt(["create", "fix-p", "--json"]).out.path;
  t.run("echo a > a.txt && git add . && git commit -qm a", p);
  const push = t.wt(["push", "fix-p", "--json"]);
  assert.equal(push.code, 0, push.stderr);
  assert.equal(t.run("git rev-parse --abbrev-ref @{u}", p).trim(), "origin/fix-p");
  assert.ok(t.run(`git --git-dir=${t.bare} branch --list fix-p`).includes("fix-p"));
  // origin/master moves on.
  t.run(`git clone -q ${t.bare} s2 && cd s2 && echo b > b.txt && git add . && git commit -qm b && git push -q origin master`);
  const rebase = t.wt(["sync", "fix-p", "--rebase", "--json"]);
  assert.equal(rebase.code, 2);
  assert.match(rebase.out.error, /pushed/);
  writeFileSync(join(p, "dirty.txt"), "x");
  const dirty = t.wt(["sync", "fix-p", "--merge", "--json"]);
  assert.equal(dirty.code, 1);
  assert.match(dirty.out.error, /uncommitted/);
  t.run("rm dirty.txt", p);
  const merge = t.wt(["sync", "fix-p", "--merge", "--json"]);
  assert.equal(merge.code, 0, merge.stdout + merge.stderr);
  assert.ok(existsSync(join(p, "b.txt")));
});

test("sync: a conflict is undone, or kept with --keep-conflicts", () => {
  const t = setup();
  const p = t.wt(["create", "fix-c", "--json"]).out.path;
  t.run("echo mine > README.md && git commit -qam mine", p);
  t.run(`git clone -q ${t.bare} s3 && cd s3 && echo theirs > README.md && git commit -qam theirs && git push -q origin master`);
  const r = t.wt(["sync", "fix-c", "--rebase", "--json"]);
  assert.equal(r.code, 1);
  assert.match(r.out.error, /conflicts/);
  assert.equal(t.run("git status --porcelain", p), "");
  const k = t.wt(["sync", "fix-c", "--rebase", "--keep-conflicts", "--json"]);
  assert.equal(k.code, 1);
  assert.deepEqual(k.out.conflicts, ["README.md"]);
  t.run("git rebase --abort", p);
});

test("remove: dry run names what goes and exits 2; --yes removes worktree, branch and base", () => {
  const t = setup();
  const p = t.wt(["create", "feat/MOSS-1/web", "--json"]).out.path;
  assert.equal(p, join(t.repo, ".worktrees", "web"));
  writeFileSync(join(p, "wip.txt"), "x");
  t.run("echo c > c.txt && git add c.txt && git commit -qm c", p);
  const dry = t.wt(["remove", "web", "--json"]);
  assert.equal(dry.code, 2);
  assert.deepEqual(dry.out.plan.dirty, ["wip.txt"]);
  assert.equal(dry.out.plan.unpushed, 1);
  assert.equal(dry.out.plan.branch, "feat/MOSS-1/web");
  assert.ok(existsSync(p));
  assert.match(dry.out.plan.token, /^[0-9a-f]{10}$/);
  // It would lose work: --yes alone isn't enough.
  const bare = t.wt(["remove", "web", "--yes", "--json"]);
  assert.equal(bare.code, 2);
  assert.match(bare.out.error, /--plan/);
  // A change after the dry run invalidates its token.
  writeFileSync(join(p, "later.txt"), "x");
  const stale = t.wt(["remove", "web", "--yes", "--plan", dry.out.plan.token, "--json"]);
  assert.equal(stale.code, 2);
  assert.match(stale.out.error, /changed since that dry run/);
  assert.deepEqual(stale.out.plan.dirty, ["later.txt", "wip.txt"]);
  assert.ok(existsSync(p));
  const yes = t.wt(["remove", "web", "--yes", "--plan", stale.out.plan.token, "--json"]);
  assert.equal(yes.code, 0, yes.stdout + yes.stderr);
  assert.equal(existsSync(p), false);
  assert.equal(t.run("git branch --list feat/MOSS-1/web", t.repo), "");
  assert.equal(t.run("git config --get branch.feat/MOSS-1/web.herdrBase || true", t.repo), "");
  assert.ok(existsSync(join(t.repo, ".worktrees")));
});

test("remove: a clean, pushed worktree goes with --yes alone", () => {
  const t = setup();
  const p = t.wt(["create", "fix-clean", "--json"]).out.path;
  const r = t.wt(["remove", "fix-clean", "--yes", "--json"]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(existsSync(p), false);
});

test("create: a folder holding another branch is refused, not opened", () => {
  const t = setup();
  t.wt(["create", "hotfix/REEF-140", "--json"]);
  const r = t.wt(["create", "feature/REEF-140", "--json"]);
  assert.equal(r.code, 1);
  assert.match(r.out.error, /already holds hotfix\/REEF-140/);
});

test("default base follows origin/HEAD", () => {
  const t = setup();
  t.run(`git push -q ${t.bare} origin/master:refs/heads/main && git fetch -q origin && git remote set-head origin main`, t.repo);
  assert.equal(t.wt(["create", "on-main", "--json"]).out.base, "origin/main");
});

test("remove: refused from inside the worktree, and for unknown names", () => {
  const t = setup();
  const p = t.wt(["create", "fix-in", "--json"]).out.path;
  const r = t.wt(["remove", "fix-in", "--yes", "--json"], p);
  assert.equal(r.code, 1);
  assert.match(r.out.error, /inside/);
  assert.ok(existsSync(p));
  assert.equal(t.wt(["remove", "nope", "--json"]).code, 1);
});

test("cleanup-merged: removes merged clean ones, skips one with work in it", () => {
  const t = setup();
  const a = t.wt(["create", "done-a", "--json"]).out.path;
  const b = t.wt(["create", "done-b", "--json"]).out.path;
  t.wt(["create", "open-c", "--json"]);
  for (const p of [a, b]) t.run("echo x > x.txt && git add . && git commit -qm x && git push -q -u origin HEAD", p);
  const oid = (p) => t.run("git rev-parse HEAD", p).trim();
  writeFileSync(join(t.d, "merged.json"), JSON.stringify({ "done-a": oid(a), "done-b": oid(b) }));
  writeFileSync(join(b, "wip.txt"), "x");
  const dry = t.wt(["cleanup-merged", "--json"]);
  assert.equal(dry.code, 2);
  assert.deepEqual(dry.out.remove.map((x) => x.label), ["done-a"]);
  assert.deepEqual(dry.out.skip.map((x) => [x.label, x.why]), [["done-b", "1 uncommitted change"]]);
  const yes = t.wt(["cleanup-merged", "--yes", "--plan", dry.out.token, "--json"]);
  assert.equal(yes.code, 0, yes.stdout + yes.stderr);
  assert.deepEqual(yes.out.removed, ["done-a"]);
  assert.equal(existsSync(a), false);
  assert.ok(existsSync(b));
});

// Round-3 fix (Codex 3): wt never removes a worktree outside <repo>/.worktrees/.
test("remove and cleanup-merged: never a worktree outside .worktrees/", () => {
  const t = setup();
  const away = join(t.d, "elsewhere", "task");
  t.run(`git worktree add -q -b task ${away} origin/master && cd ${away} && echo x > x.txt && git add . && git commit -qm x && git push -q -u origin task`, t.repo);
  writeFileSync(join(t.d, "merged.json"), JSON.stringify({ task: t.run("git rev-parse HEAD", away).trim() }));
  const dry = t.wt(["remove", away, "--json"]);
  assert.equal(dry.code, 1, dry.stdout);
  assert.match(dry.out.error, /isn't inside .*\.worktrees/);
  const yes = t.wt(["remove", "task", "--yes", "--json"]);
  assert.equal(yes.code, 1, yes.stdout);
  assert.ok(existsSync(away), "still there");
  const c = t.wt(["cleanup-merged", "--json"]);
  assert.deepEqual(c.out.skip.map((x) => [x.label, x.why]), [["task", "outside .worktrees/"]]);
  assert.equal(c.out.remove.length, 0);
  assert.ok(existsSync(away));
});

// Codex 2: an absolute path names that folder, never a label or branch that reads the same.
test("a worktree named by its absolute path is that folder, not a label or branch", async () => {
  const t = setup();
  const a = t.wt(["create", "feature/MOSS-438", "--json"]).out.path;
  const b = t.wt(["create", "MOSS-438x", "--json"]).out.path;
  t.run("git branch -m MOSS-438x MOSS-438-b", b);
  // Through a symlink to the repo: the same folder, by its canonical path.
  const { symlinkSync } = await import("node:fs");
  symlinkSync(t.repo, join(t.d, "link"));
  const r = t.wt(["remove", join(t.d, "link", ".worktrees", "MOSS-438x"), "--json"]);
  assert.equal(r.code, 2, r.stdout);
  assert.equal(r.out.plan.path, b);
  const gone = t.wt(["remove", join(t.repo, ".worktrees", "nope"), "--json"]);
  assert.equal(gone.code, 1);
  assert.match(gone.out.error, /No worktree at/);
  assert.ok(existsSync(a));
});

// Codex 10: --clean-only refuses what would lose work, even with the dry run's own token.
test("remove --clean-only: a dirty or unpushed worktree stays, whatever the token", () => {
  const t = setup();
  const p = t.wt(["create", "fix-dirty", "--json"]).out.path;
  writeFileSync(join(p, "wip.txt"), "x");
  const dry = t.wt(["remove", "fix-dirty", "--json"]);
  const r = t.wt(["remove", "fix-dirty", "--yes", "--plan", dry.out.plan.token, "--clean-only", "--json"]);
  assert.equal(r.code, 2, r.stdout);
  assert.match(r.out.error, /1 uncommitted change; nothing was removed/);
  assert.ok(existsSync(join(p, "wip.txt")));
  rmSync(join(p, "wip.txt"));
  t.run("echo c > c.txt && git add c.txt && git commit -qm c", p);
  const dry2 = t.wt(["remove", "fix-dirty", "--json"]);
  const r2 = t.wt(["remove", "fix-dirty", "--yes", "--plan", dry2.out.plan.token, "--clean-only", "--json"]);
  assert.equal(r2.code, 2, r2.stdout);
  assert.match(r2.out.error, /unpushed commit/);
  assert.ok(existsSync(p));
});

// Audit 6: Needs you… → Merged… counts only what can go; the cache says what a merged one still has.
test("suggest: a merged worktree carries the commits its PR doesn't have", async () => {
  const t = setup();
  const a = t.wt(["create", "done-u", "--json"]).out.path;
  t.run("echo x > x.txt && git add . && git commit -qm x && git push -q -u origin HEAD", a);
  writeFileSync(join(t.d, "merged.json"), JSON.stringify({ "done-u": t.run("git rev-parse HEAD", a).trim() }));
  t.run("echo y > y.txt && git add . && git commit -qm y", a);
  t.wt(["suggest", "--json"]); await settled(t);
  const row = t.wt(["suggest", "--json"]).out.items.find((i) => i.path === a);
  assert.equal(row.done, true);
  assert.equal(row.unpushed, 1);
});

// A fake lsof: nothing runs anywhere until its n-th call, then `then` runs once
// (a program starting, a commit landing between the check and the removal).
function lsofAfter(t, n, then) {
  const count = join(t.d, "lsof.count");
  writeFileSync(count, "0");
  fake(t.d, "lsof", `c=$(($(cat ${count}) + 1)); echo $c > ${count}; if [ $c -ge ${n} ]; then ${then}; fi; exit 0`);
}

// Codex 1: clean-up checks each worktree again right before removing it.
test("cleanup-merged: a program that starts there after the check keeps that worktree", async () => {
  const t = setup();
  const a = t.wt(["create", "done-a", "--json"]).out.path;
  t.run("echo x > x.txt && git add . && git commit -qm x && git push -q -u origin HEAD", a);
  writeFileSync(join(t.d, "merged.json"), JSON.stringify({ "done-a": t.run("git rev-parse HEAD", a).trim() }));
  const { spawn } = await import("node:child_process");
  const sleeper = spawn("sleep", ["30"], { cwd: t.d, stdio: "ignore" });
  try {
    // Calls: 1 the dry run, 2 the run's plan, 3 the check right before removing.
    lsofAfter(t, 3, `printf 'p${sleeper.pid}\\ncsleep\\nn${a}\\n'`);
    const dry = t.wt(["cleanup-merged", "--json"]);
    assert.deepEqual(dry.out.remove.map((x) => x.label), ["done-a"]);
    const yes = t.wt(["cleanup-merged", "--yes", "--plan", dry.out.token, "--json"]);
    assert.equal(yes.code, 0, yes.stdout);
    assert.deepEqual(yes.out.removed, []);
    assert.match(yes.out.skip.find((x) => x.label === "done-a")?.why ?? "", /running: sleep/);
    assert.ok(existsSync(a), "kept");
    assert.equal(sleeper.exitCode, null, "and not stopped");
  } finally { sleeper.kill(); }
});

// Codex 1: the branch is deleted only at the commit that was checked.
test("cleanup-merged: a commit that lands on the branch after the check keeps the branch", () => {
  const t = setup();
  const a = t.wt(["create", "done-b", "--json"]).out.path;
  t.run("echo x > x.txt && git add . && git commit -qm x && git push -q -u origin HEAD", a);
  // The PR merged a commit one on (the same tree): it lands on the branch
  // after the last check, so the folder is clean and nothing is unpushed,
  // but the branch isn't at the commit that was checked.
  const later = t.run("git commit-tree HEAD^{tree} -p HEAD -m later", a).trim();
  writeFileSync(join(t.d, "merged.json"), JSON.stringify({ "done-b": later }));
  lsofAfter(t, 3, `[ -f ${t.d}/moved ] || { touch ${t.d}/moved; git -C ${a} update-ref refs/heads/done-b ${later}; }`);
  const dry = t.wt(["cleanup-merged", "--json"]);
  const yes = t.wt(["cleanup-merged", "--yes", "--plan", dry.out.token, "--json"]);
  assert.equal(yes.code, 0, yes.stdout);
  assert.equal(existsSync(a), false, "the clean folder went");
  assert.equal(t.run("git log -1 --format=%s done-b", t.repo).trim(), "later", "the branch and its new commit stay");
});

// Codex 6/7: push and sync do exactly what was confirmed.
test("push --expect-head pushes only that commit; sync --base/--expect-base merges the pinned commit", () => {
  const t = setup();
  const p = t.wt(["create", "fix-pin", "--json"]).out.path;
  t.run("echo a > a.txt && git add . && git commit -qm a", p);
  const head = t.run("git rev-parse HEAD", p).trim();
  t.run("git commit -q --amend -m a2", p);
  const r = t.wt(["push", "fix-pin", "--expect-head", head, "--json"]);
  assert.equal(r.code, 2, r.stdout);
  assert.match(r.out.error, /nothing was pushed/);
  assert.equal(t.run("git ls-remote origin fix-pin", t.repo).trim(), "");
  const now = t.run("git rev-parse HEAD", p).trim();
  assert.equal(t.wt(["push", "fix-pin", "--expect-head", now, "--json"]).code, 0);
  assert.match(t.run("git ls-remote origin fix-pin", t.repo), new RegExp(now));
  assert.equal(t.run("git rev-parse --abbrev-ref fix-pin@{u}", p).trim(), "origin/fix-pin");
  // The base: flight/checkout-redesign (not the recorded origin/master), at the commit confirmed.
  const seed = join(t.d, "seed");
  t.run("git checkout -q flight/checkout-redesign && echo f1 > f1.txt && git add . && git commit -qm f1 && git push -q origin flight/checkout-redesign", seed);
  t.run("git fetch -q origin", p);
  const pinned = t.run("git rev-parse origin/flight/checkout-redesign", p).trim();
  t.run("echo f2 > f2.txt && git add . && git commit -qm f2 && git push -q origin flight/checkout-redesign", seed);
  t.run("git fetch -q origin", p);
  const stale = t.wt(["sync", "fix-pin", "--merge", "--base", "origin/flight/checkout-redesign", "--expect-head", head, "--expect-base", pinned, "--json"]);
  assert.equal(stale.code, 2, stale.stdout);
  const s = t.wt(["sync", "fix-pin", "--merge", "--base", "origin/flight/checkout-redesign", "--expect-head", now, "--expect-base", pinned, "--json"]);
  assert.equal(s.code, 0, s.stdout);
  assert.equal(t.run("git rev-parse HEAD^2", p).trim(), pinned);
  assert.ok(!existsSync(join(p, "f2.txt")), "the newer commit isn't merged");
  assert.equal(t.run("git log -1 --format=%s", p).trim(), "Merge remote-tracking branch 'origin/flight/checkout-redesign' into fix-pin");
});

test("rename: branch renamed with its base; --move moves the folder", () => {
  const t = setup();
  t.wt(["create", "old-name", "--json"]);
  const r = t.wt(["rename", "old-name", "fix/new-name", "--move", "--json"]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(r.out.path, join(t.repo, ".worktrees", "new-name"));
  assert.equal(t.run("git config branch.fix/new-name.herdrBase", t.repo).trim(), "origin/master");
  assert.equal(t.run("git branch --show-current", r.out.path).trim(), "fix/new-name");
});

test("repos: outside a repo, suggest lists the repos wt has seen", () => {
  const t = setup();
  t.wt(["suggest", "--json"]);
  const r = t.wt(["suggest", "--json"], t.d);
  assert.equal(r.code, 0, r.stderr);
  assert.equal(r.out.repo, null);
  assert.deepEqual(r.out.repos.map((x) => x.root), [t.repo]);
});

// The iPhone audit: asked from the phone (its client on another device),
// the rows are compact: no PR numbers in details, they're in subtitles.
test("suggest --client: from another device, compact rows and remote", async () => {
  const t = setup();
  t.wt(["create", "fix-c", "--json"]);
  t.env.REX_BIN = fake(t.d, "rex-clients", `[ "$*" = "client ls --json" ] && echo '{"clients":[{"client_id":"client:phone","info":{"label":"Alex’s iPhone"},"principal":{"transport":"tailscale"}},{"client_id":"client:mac","principal":{"transport":"unix"}}]}'`);
  const phone = t.wt(["suggest", "--client", "client:phone", "--json"]).out;
  assert.deepEqual([phone.remote, phone.device], [true, "Alex’s iPhone"]);
  const mac = t.wt(["suggest", "--client", "client:mac", "--json"]).out;
  assert.deepEqual([mac.remote, mac.device], [false, null]);
  assert.equal(t.wt(["suggest", "--json"]).out.remote, false, "a script: this Mac");
  await settled(t);
});
