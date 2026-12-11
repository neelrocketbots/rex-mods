// wt and the palette action against an isolated Rex server (its own socket,
// state and config, no saved sessions), never the Rex app's. Skipped when
// rex isn't installed (CI).
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { writeFileSync, existsSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { setup } from "./fixture.mjs";
import { WT, fake } from "./helpers.mjs";
import { until, shellReady } from "../../shared/test/helpers.mjs";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const which = spawnSync("sh", ["-c", "command -v rex"], { encoding: "utf8" });
const REX = which.status === 0 ? which.stdout.trim() : null;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let t, sock, server;
const rex = (args, { json = true } = {}) => {
  const r = spawnSync(REX, ["-S", sock, "--autostart=false", ...args, ...(json ? ["--json"] : [])], { env: t.env, encoding: "utf8", timeout: 30_000 });
  return { code: r.status, out: json && r.status === 0 ? JSON.parse(r.stdout || "null") : null, stdout: r.stdout, stderr: r.stderr };
};
const windows = (label) => {
  const s = rex(["ls"]).out.sessions.find((x) => x.label === label);
  return s ? rex(["session", "inspect", s.session_id]).out.windows.map((w) => w.label) : null;
};

before(async () => {
  if (!REX) return;
  t = setup();
  sock = `unix://${t.d}/s.sock`;
  Object.assign(t.env, { REX_BIN: REX, REX_SERVER: sock, SHELL: "/bin/sh" });
  const pathsFile = join(t.d, "paths.lua");
  // rex open only logs here: nothing reaches a real app.
  const wrap = fake(t.d, "rex-wrap", `if [ "$1" = open ]; then echo "$@" >> "${t.d}/open.log"; exit 0; fi\nexec "${REX}" "$@"`);
  // So does macOS open (what a link opens with on this Mac).
  fake(t.d, "open", `echo "open $@" >> "${t.d}/open.log"`);
  writeFileSync(pathsFile, `return { wt = ${JSON.stringify(WT)}, rex = ${JSON.stringify(wrap)}, path = ${JSON.stringify(t.env.PATH)} }\n`);
  // As install.sh writes it: no key (⌘E is the key now).
  writeFileSync(join(t.d, "init.lua"), `package.path = ${JSON.stringify(ROOT + "/?.lua;")} .. package.path\nrequire("worktree.rex.worktree").setup{ paths = ${JSON.stringify(pathsFile)} }\n`);
  server = spawn(REX, ["server", "run", "--listen", sock, "--state-dir", join(t.d, "rex-state"), "--restore=false", "--config", join(t.d, "init.lua"), "--max-sessions", "8"],
    { env: t.env, stdio: "ignore" });
  for (let i = 0; i < 50 && rex(["ls"]).code !== 0; i++) await sleep(100);
});
after(() => { server?.kill("SIGTERM"); });

test("the config loads: the action is defined, on no key; Close is Rex's again", { skip: !REX }, () => {
  const check = spawnSync(REX, ["config", "check", join(t.d, "init.lua")], { env: t.env, encoding: "utf8" });
  assert.equal(check.status, 0, check.stdout + check.stderr);
  assert.match(check.stdout, /actions: 1/);
  assert.match(check.stdout, /bindings: 0/);
  const keys = rex(["keymap"]).out.bindings.map((b) => `${b.keys.join(" ")}=${b.action}`);
  assert.ok(!keys.some((k) => k.endsWith("=worktree_open") || k.startsWith("ctrl+cmd+w=")), keys.join(", "));
});

test("palette action outside a repo, with no known repos: a clear error", { skip: !REX }, () => {
  const s = rex(["new", "elsewhere", "-c", t.d]).out;
  const r = rex(["do", "worktree_open", "-s", s.session_id, "-b", s.initial_windows[0].block_ids[0]]);
  assert.notEqual(r.code, 0);
  assert.match(r.stderr + r.stdout, /Open it from a terminal in a repo/);
});

test("create --open makes the repo's session and the worktree's tab; open finds it again", { skip: !REX }, async () => {
  const c = t.wt(["create", "fix-r", "--open", "--setup", "echo ran > marker", "--json"]);
  assert.equal(c.code, 0, c.stdout + c.stderr);
  assert.equal(c.out.rex.created_session, true);
  assert.deepEqual(windows("demo"), ["fix-r"]);
  // Registered for quick-links' label updater: the label wt gave the tab.
  const known = JSON.parse(readFileSync(join(t.env.REX_MODS_STATE, "tabs.json"), "utf8"));
  assert.deepEqual([known[c.out.rex.window_id].lastLabel, known[c.out.rex.window_id].owner], ["fix-r", "worktree"]);
  await until("the setup to run in the new tab", () => existsSync(join(c.out.path, "marker")), 15_000).catch(() => {}); // the assertion below says what is missing
  assert.ok(existsSync(join(c.out.path, "marker")), "the setup ran in the new tab");
  const o = t.wt(["open", "fix-r", "--json"]);
  assert.equal(o.code, 0, o.stdout + o.stderr);
  assert.equal(o.out.created_tab, false);
  assert.equal(o.out.window_id, c.out.rex.window_id);
  const c2 = t.wt(["create", "fix-s", "--open", "--json"]);
  assert.equal(c2.out.rex.created_session, false);
  assert.deepEqual(windows("demo"), ["fix-r", "fix-s"]);
});

test("remove names the tab it closes, and closes it", { skip: !REX }, async () => {
  const dry = t.wt(["remove", "fix-s", "--json"]);
  assert.equal(dry.code, 2);
  assert.deepEqual(dry.out.plan.tabs, ["fix-s"]);
  assert.match(dry.out.error, /closes tab fix-s/);
  const yes = t.wt(["remove", "fix-s", "--yes", "--json"]);
  assert.equal(yes.code, 0, yes.stdout + yes.stderr);
  assert.deepEqual(yes.out.closedTabs, ["fix-s"]);
  assert.deepEqual(windows("demo"), ["fix-r"]);
});

test("remove closes only the worktree's pane in a tab that holds other work", { skip: !REX }, async () => {
  const c = t.wt(["create", "fix-m", "--open", "--json"]);
  assert.equal(c.code, 0, c.stdout + c.stderr);
  const sid = c.out.rex.session_id;
  const tab = rex(["session", "inspect", sid]).out.windows.find((w) => w.window_id === c.out.rex.window_id);
  const first = tab.layers[0].blocks[0].block_id;
  const split = rex(["split", "-s", sid, "-b", first, "--split", "right", "-c", t.repo, "--focus=false"]);
  assert.equal(split.code, 0, split.stderr);
  await until("the new pane in the tab", () => rex(["session", "inspect", sid]).out.windows.find((w) => w.window_id === c.out.rex.window_id)?.layers[0].blocks.length === 2);
  await shellReady(() => rex(["capture", "-s", sid, "-b", split.out.block_ids[0]], { json: false }).stdout);
  const yes = t.wt(["remove", "fix-m", "--yes", "--json"]);
  assert.equal(yes.code, 0, yes.stdout + yes.stderr);
  assert.deepEqual(yes.out.closedTabs, ["a pane in fix-m"]);
  const after = rex(["session", "inspect", sid]).out.windows.find((w) => w.window_id === c.out.rex.window_id);
  assert.ok(after, "the tab stays");
  assert.deepEqual(after.layers[0].blocks.map((b) => b.block_id), [split.out.block_ids[0]]);
  rex(["window", "close", "-s", sid, c.out.rex.window_id], { json: false });
});

test("a worktree's tab in a session not named after the repo (dev) is found, not made again; remove closes it", { skip: !REX }, async () => {
  const c = t.wt(["create", "fix-d", "--json"]);
  const dev = rex(["new", "dev", "-c", c.out.path, "--window", "mine"]).out;
  await shellReady(() => rex(["capture", "-s", dev.session_id, "-b", dev.initial_windows[0].block_ids[0]], { json: false }).stdout);
  const o = t.wt(["open", "fix-d", "--json"]);
  assert.equal(o.code, 0, o.stdout + o.stderr);
  assert.deepEqual([o.out.created_tab, o.out.session_id, o.out.window_id], [false, dev.session_id, dev.initial_windows[0].window_id]);
  assert.deepEqual(windows("demo"), ["fix-r"], "no duplicate tab in the repo's session");
  const dry = t.wt(["remove", "fix-d", "--json"]);
  assert.deepEqual(dry.out.plan.tabs, ["mine"]);
  rex(["kill", dev.session_id], { json: false });
  assert.equal(t.wt(["remove", "fix-d", "--yes", "--json"]).code, 0);
});

test("palette action from a terminal in a worktree creates and opens in the repo's session", { skip: !REX }, async () => {
  // The fix-r tab's terminal is inside .worktrees/fix-r: it still means the repo.
  const view = rex(["session", "inspect", rex(["ls"]).out.sessions.find((x) => x.label === "demo").session_id]).out;
  const block = view.windows[0].layers[0].blocks[0].block_id;
  const r = rex(["do", "worktree_open", "-s", view.session_id, "-b", block, "choice=issue:MOSS-438"]);
  // No app is connected, so the queued session.select isn't delivered; the action itself ran.
  assert.match(r.stdout + r.stderr, /MOSS-438|not delivered|no client/, r.stdout + r.stderr);
  assert.ok(existsSync(join(t.repo, ".worktrees", "MOSS-438")));
  assert.equal(spawnSync("git", ["config", "branch.MOSS-438.herdrBase"], { cwd: t.repo, env: t.env, encoding: "utf8" }).stdout.trim(), "origin/flight/checkout-redesign");
  assert.deepEqual(windows("demo"), ["fix-r", "MOSS-438"]);
  // Again: no new tab.
  rex(["do", "worktree_open", "-s", view.session_id, "-b", block, "choice=issue:MOSS-438"]);
  assert.deepEqual(windows("demo"), ["fix-r", "MOSS-438"]);
});

test("palette views: All starts with the three sources; a source re-opens alone under ← All", { skip: !REX }, () => {
  const view = rex(["session", "inspect", rex(["ls"]).out.sessions.find((x) => x.label === "demo").session_id]).out;
  const block = view.windows[0].layers[0].blocks[0].block_id;
  // Answers instead of a person: Linear issues, back to All, Pull requests, then cancel.
  const r = rex(["do", "worktree_open", "-s", view.session_id, "-b", block, "picks=tab:issue,tab:all,tab:pr"]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  const views = r.out.views;
  assert.deepEqual(views.map((v) => v.title), ["demo", "Linear issues · demo", "demo", "Pull requests · demo"]);
  const wt = (label) => `wt:${t.repo}/.worktrees/${label}`;
  // MOSS-438 has a worktree: it's that row, not a Linear row too.
  // Worktrees: here (fix-r), then those with a tab, then the rest (the main checkout has none).
  const ids = views[0].ids;
  assert.deepEqual(ids.slice(0, 4), ["tab:worktree", "tab:issue", "tab:pr", "tab:project"]);
  assert.deepEqual(ids.slice(4, 7), [wt("fix-r"), wt("MOSS-438"), `wt:${t.repo}`]);
  assert.match(views[0].details[5], /^tab/, "MOSS-438 has a tab");
  assert.doesNotMatch(views[0].details[6], /^tab/);
  assert.deepEqual(ids.slice(7), ["issue:MOSS-9", "pr:7"]);
  assert.deepEqual(views[1].ids, ["tab:all", "issue:MOSS-9"]);
  assert.deepEqual(views[3].ids, ["tab:all", "pr:7"]);
  // From a scoped view, an issue creates its worktree in one go.
  const c = rex(["do", "worktree_open", "-s", view.session_id, "-b", block, "picks=tab:issue,issue:MOSS-9"]);
  assert.match(c.stdout + c.stderr, /MOSS-9|not delivered|no client/);
  assert.ok(existsSync(join(t.repo, ".worktrees", "MOSS-9")));
  // Typed text in a scoped view is a new branch.
  rex(["do", "worktree_open", "-s", view.session_id, "-b", block, "picks=tab:pr,text:typed-x"]);
  assert.ok(existsSync(join(t.repo, ".worktrees", "typed-x")));
});

test("palette on a cold cache: opens at once, sources loading, title updating; picking one looks again", { skip: !REX }, async () => {
  const view = rex(["session", "inspect", rex(["ls"]).out.sessions.find((x) => x.label === "demo").session_id]).out;
  const block = view.windows[0].layers[0].blocks[0].block_id;
  for (const f of readdirSync(t.env.REX_MODS_CACHE)) rmSync(join(t.env.REX_MODS_CACHE, f), { force: true });
  const started = Date.now();
  const r = rex(["do", "worktree_open", "-s", view.session_id, "-b", block, "picks=tab:issue"]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.ok(Date.now() - started < 3000, `opened in ${Date.now() - started} ms`);
  const [all] = r.out.views;
  assert.equal(all.title, "demo · updating");
  assert.deepEqual(all.ids.slice(0, 4), ["tab:worktree", "tab:issue", "tab:pr", "tab:project"]);
  assert.deepEqual(all.details.slice(1, 4), ["loading…", "loading…", "loading…"]);
  assert.ok(all.details.slice(4).every((d) => d.endsWith("…")), all.details.join(" | "));
  // Once the refresh is done, the same palette has it all.
  for (let i = 0; i < 50 && readdirSync(t.env.REX_MODS_CACHE).some((f) => f.endsWith(".lock")); i++) await sleep(100);
  const warm = rex(["do", "worktree_open", "-s", view.session_id, "-b", block, "picks="]).out.views[0];
  assert.equal(warm.title, "demo");
  assert.ok(!warm.details.includes("loading…"));
});

test("palette counts and details come from one suggest answer", { skip: !REX }, () => {
  const s = t.wt(["suggest", "--cwd", join(t.repo, ".worktrees", "fix-r"), "--json"]).out;
  assert.deepEqual(s.counts, { worktree: 5, issue: 0, pr: 1, project: 1 }, "4 worktrees and the main checkout");
  const fixr = s.items.find((i) => i.title === "fix-r");
  assert.match(fixr.detail, /^here/);
  assert.equal(s.items.find((i) => i.title === "MOSS-438").subtitle, "Summary card");
});

test("Projects: grouped by Linear project; a project's view opens its Linear page and its worktrees that have no tab", { skip: !REX }, () => {
  const view = rex(["session", "inspect", rex(["ls"]).out.sessions.find((x) => x.label === "demo").session_id]).out;
  const block = view.windows[0].layers[0].blocks[0].block_id;
  // A flight worktree with no tab; refresh so its project is cached.
  assert.equal(t.wt(["create", "flight/checkout-redesign", "--json"]).code, 0);
  assert.equal(t.wt(["refresh", "--json"]).code, 0);
  const wt = (label) => `wt:${t.repo}/.worktrees/${label}`;
  const before = windows("demo");
  const r = rex(["do", "worktree_open", "-s", view.session_id, "-b", block, "picks=tab:project,tab:proj:checkout-redesign,tab:project,tab:all"]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  const v = r.out.views;
  assert.deepEqual(v.map((x) => x.title), ["demo", "Projects · demo", "Checkout redesign · 2 worktrees", "Projects · demo", "demo"]);
  assert.ok(!v[0].ids.some((id) => id.startsWith("tab:proj:")), "All doesn't repeat the grouped rows");
  assert.deepEqual(v[1].ids.slice(0, 2), ["tab:all", "tab:proj:checkout-redesign"]);
  assert.ok(v[1].ids.includes("tab:proj:none"));
  assert.deepEqual(v[2].ids.slice(0, 3), ["tab:project", "openall:checkout-redesign", "linear:checkout-redesign"]);
  assert.deepEqual(v[2].ids.slice(3).sort(), [wt("MOSS-438"), wt("checkout-redesign")].sort());
  // Open project in Linear: rex open with the project's URL.
  const l = rex(["do", "worktree_open", "-s", view.session_id, "-b", block, "picks=tab:project,tab:proj:checkout-redesign,linear:checkout-redesign"]);
  assert.equal(l.out.url, "https://linear.app/x/project/checkout-redesign-abc123def456");
  assert.match(readFileSync(join(t.d, "open.log"), "utf8"), /open https:\/\/linear\.app\/x\/project\/checkout-redesign-abc123def456/);
  // Open all: only checkout-redesign has no tab; it opens, nothing is created.
  const dirs = readdirSync(join(t.repo, ".worktrees")).sort();
  const o = rex(["do", "worktree_open", "-s", view.session_id, "-b", block, "picks=tab:project,tab:proj:checkout-redesign,openall:checkout-redesign"]);
  // No app is connected, so the queued session.select isn't delivered; the action itself ran.
  assert.ok(o.code === 0 || /not delivered/.test(o.stderr), o.stdout + o.stderr);
  assert.deepEqual(JSON.parse(o.stdout).opened, ["checkout-redesign"]);
  assert.deepEqual(windows("demo"), [...before, "checkout-redesign"]);
  assert.deepEqual(readdirSync(join(t.repo, ".worktrees")).sort(), dirs);
  // Now all are open: no Open all row.
  const again = rex(["do", "worktree_open", "-s", view.session_id, "-b", block, "picks=tab:project,tab:proj:checkout-redesign"]);
  assert.deepEqual(again.out.views[2].ids.slice(0, 2), ["tab:project", "linear:checkout-redesign"]);
});

// The palette's views of a real suggest answer (storefront from KITE-47,
// 2026-12-10) with the real tabs' folders: the main checkout, the flight
// worktree and search-spike had tabs (plus KITE-47, here).
const REAL = join(dirname(fileURLToPath(import.meta.url)), "data", "suggest-kite-47.json");
const W = "/Users/alex/Dev/storefront";
const REAL_CWDS = [W, `${W}/.worktrees/checkout-redesign-cart-and-payment`, `${W}/.worktrees/search-spike/src`, `${W}/.worktrees/KITE-47`];
const views = (code) => {
  const r = rex(["do", "-e", `package.path = ${JSON.stringify(ROOT + "/?.lua;")} .. package.path
local M = require("worktree.rex.worktree")
local f = io.open(${JSON.stringify(REAL)}); local s = rex.json.decode(f:read("*a")); f:close()
s._cwds = rex.json.decode(${JSON.stringify(JSON.stringify(REAL_CWDS))})
${code}`]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  return r.out;
};
const brief = (items) => items.map((i) => [i.title, i.detail ?? ""]);

test("a project's view: Open all leaves out finished worktrees; rows marked and ordered as in All", { skip: !REX }, () => {
  const key = "checkout-redesign-cart-payment";
  const out = views(`return M.view_items(s, "proj:${key}", M.not_open(s, "${key}"))`);
  // Which tabs it opens, in the subtitle: the phone cuts a detail at its start.
  assert.equal(out[1].subtitle, "opens KITE-44 · 2 done not shown");
  assert.deepEqual(brief(out), [
    ["← Projects", ""],
    ["Open all worktrees", ""],
    ["Open project in Linear", ""],
    ["KITE-47", "here · In Review · #961 merged · done · ±2"],
    ["checkout-redesign-cart-and-payment", "tab · #849 draft ✕ 1/15"],
    ["KITE-44", "In Review · #962 ✓"],
    ["KITE-45", "In Review · #957 merged · done · clean up"],
    ["KITE-43", "In Review · #948 merged · done · clean up"],
  ]);
  // The Projects list: each project's rows the same way; No project too.
  const list = brief(views(`return M.view_items(s, "project")`));
  const at = (t) => list.findIndex(([x]) => x === t);
  assert.ok(at("KITE-47") < at("checkout-redesign-cart-and-payment") && at("checkout-redesign-cart-and-payment") < at("KITE-44")
    && at("KITE-44") < at("KITE-45"), list.map((x) => x[0]).join(", "));
  assert.deepEqual(list[at("checkout-redesign-cart-and-payment")][1], "tab · #849 draft ✕ 1/15");
  assert.deepEqual(list[at("search-spike")][1], "tab · no commits");
  assert.ok(at("search-spike") < at("http-client-bump"), "open before finished under No project");
});

test("the confirm button: Go where a pick may open, create or check out; the source's word in its own view", { skip: !REX }, () => {
  const out = views(`return { all = M.confirm_of("all"), project = M.confirm_of("project"), proj = M.confirm_of("proj:x"), worktree = M.confirm_of("worktree"),
    issue = M.confirm_of("issue"), pr = M.confirm_of("pr") }`);
  assert.deepEqual(out, { all: "Go", project: "Go", proj: "Go", worktree: "Open", issue: "Create", pr: "Check out" });
});

test("a repo with no GitHub origin (rex-mods): All has no Pull requests source", { skip: !REX }, () => {
  const ids = views(`s.github = false; s.linear = false; local out = {} for _, it in ipairs(M.view_items(s, "all")) do out[#out + 1] = it.id end return out`);
  assert.deepEqual(ids.filter((id) => id.startsWith("tab:")), ["tab:worktree"]);
});
