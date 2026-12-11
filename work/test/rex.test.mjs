// work.lua against an isolated Rex server (its own socket, state and
// config), with a fake work that answers with the fixtures' answers and
// logs what it was asked. Skipped when rex isn't installed.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { writeFileSync, readFileSync, existsSync, rmSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { tmp, fake, isolatedEnv, ROOT, until, shellReady } from "../../shared/test/helpers.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const which = spawnSync("sh", ["-c", "command -v rex"], { encoding: "utf8" });
const REX = which.status === 0 ? which.stdout.trim() : null;
// The server runs in a zone far from UTC: the guard's dates are local.
const GUARD_TZ = "Pacific/Kiritimati";
const localDay = (n) => {
  const today = new Intl.DateTimeFormat("en-CA", { timeZone: GUARD_TZ, year: "numeric", month: "2-digit", day: "2-digit" }).format(new Date());
  return new Date(Date.parse(`${today}T12:00:00Z`) + n * 86_400_000).toISOString().slice(0, 10);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const fixture = (name) => JSON.parse(readFileSync(join(HERE, "fixtures", `${name}.json`), "utf8"));

let d, env, sock, server, sid, block;
const rex = (args, { json = true } = {}) => {
  const r = spawnSync(REX, ["-S", sock, "--autostart=false", ...args, ...(json ? ["--json"] : [])], { env, encoding: "utf8", timeout: 30_000 });
  let out = null;
  try { out = json ? JSON.parse(r.stdout || "null") : null; } catch { /* not JSON */ }
  return { code: r.status, out, stdout: r.stdout, stderr: r.stderr };
};
const logged = (cmd) => (existsSync(join(d, `${cmd}.log`)) ? readFileSync(join(d, `${cmd}.log`), "utf8").trim().split("\n").filter(Boolean).map((l) => JSON.parse(l)) : []);
// Run work_open with this answer from `work now` (and act answer); { r, now, act }.
const work = (answer, args = [], act = null) => {
  for (const f of ["now.log", "act.log", "act.json"]) rmSync(join(d, f), { force: true });
  writeFileSync(join(d, "answer.json"), JSON.stringify(answer));
  if (act) writeFileSync(join(d, "act.json"), JSON.stringify(act));
  const r = rex(["do", "work_open", "-s", sid, "-b", block, ...args]);
  return { r, now: logged("now"), act: logged("act") };
};
const ids = (view) => view.ids;

before(async () => {
  if (!REX) return;
  d = tmp("work-rex-");
  env = isolatedEnv(d, { FAKE_DIR: d, SHELL: "/bin/sh", TZ: GUARD_TZ });
  const bin = fake(d, "work", `exec "${process.execPath}" "${join(HERE, "fake-work.mjs")}" "$@"`);
  sock = `unix://${d}/s.sock`;
  Object.assign(env, { REX_BIN: REX, REX_SERVER: sock });
  const pathsFile = join(d, "paths.lua");
  writeFileSync(pathsFile, `return { work = ${JSON.stringify(bin)}, rex = ${JSON.stringify(REX)}, path = ${JSON.stringify(env.PATH)} }\n`);
  // As install.sh writes it: the require, the unit's init.lines and a guard line.
  writeFileSync(join(d, "init.lua"), `package.path = ${JSON.stringify(ROOT + "/?.lua;")} .. package.path\nrequire("work.rex.work").setup{ paths = ${JSON.stringify(pathsFile)} }\n`
    + readFileSync(join(ROOT, "work", "rex", "init.lines"), "utf8") + `rex.bind("cmd+w", "close_guard", { ["until"] = "2099-01-01" })\n`);
  server = spawn(REX, ["server", "run", "--listen", sock, "--state-dir", join(d, "rex-state"), "--restore=false", "--config", join(d, "init.lua"), "--max-sessions", "8"], { env, stdio: "ignore" });
  for (let i = 0; i < 50 && rex(["ls"]).code !== 0; i++) await sleep(100);
  const s = rex(["new", "demo", "-c", d]).out;
  sid = s.session_id; block = s.initial_windows[0].block_ids[0];
  await shellReady(() => rex(["capture", "-s", sid, "-b", block], { json: false }).stdout);
});
after(() => { server?.kill("SIGTERM"); });

test("the config loads: ⌘E is Work…, ⌘W the guard; nothing else of Rex's moves", { skip: !REX }, () => {
  const check = spawnSync(REX, ["config", "check", join(d, "init.lua")], { env, encoding: "utf8" });
  assert.equal(check.status, 0, check.stdout + check.stderr);
  const km = rex(["keymap"]).out;
  const keys = km.bindings.map((b) => `${b.keys.join(" ")}=${b.action}`);
  assert.deepEqual(keys.sort(), ["cmd+e=work_open", "cmd+w=close_guard"]);
  assert.deepEqual(km.bindings.find((b) => b.action === "close_guard").args, { until: "2099-01-01" });
});

test("the request: this tab's IDs, folder, screen and every tab; the menu as work now ordered it", { skip: !REX }, async () => {
  rex(["send", "-s", sid, "-b", block, "echo 'boom at src/a.js:12'\n"], { json: false });
  await until("the line on the screen", () => rex(["capture", "-s", sid, "-b", block], { json: false }).stdout.includes("boom at src/a.js:12"));
  const a = fixture("worktree-mac").answer;
  const { r, now } = work(a, ["picks="]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(now.length, 1);
  const q = now[0];
  assert.equal(q.v, 1);
  assert.equal(q.target.session_id, sid);
  assert.equal(q.target.block_id, block);
  assert.equal(q.target.cwd, d);
  assert.match(q.target.window_id, /^window:/);
  assert.match(q.screen, /boom at src\/a\.js:12/);
  assert.ok(q.tabs.some((t) => t.window_id === q.target.window_id && t.block_id === block), JSON.stringify(q.tabs));
  assert.deepEqual(r.out.views.map((v) => v.title), ["MOSS-438"]);
  assert.deepEqual(ids(r.out.views[0]), a.views.menu.rows);
});

test("a panel is a view of the same answer (no second work now); the back row goes back", { skip: !REX }, () => {
  const a = fixture("worktree-mac").answer;
  const { r, now, act } = work(a, ["picks=menu:pr,nav:back,menu:links,nav:back"]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(now.length, 1);
  assert.equal(act.length, 0);
  assert.deepEqual(r.out.views.map((v) => v.view), ["menu", "pr", "menu", "links", "menu"]);
  assert.deepEqual(ids(r.out.views[1]), a.views.pr.rows);
  assert.equal(a.views.pr.rows.at(-1), "nav:back", "the back row is last");
});

test("typed .. or - goes back: from a sub-panel to its panel, from a panel to the top", { skip: !REX }, () => {
  const a = fixture("worktree-mac").answer;
  const { r, act } = work(a, ["picks=menu:worktrees,menu:done,text:..,text:-,text: back "]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(act.length, 0);
  assert.deepEqual(r.out.views.map((v) => v.view), ["menu", "worktrees", "done", "worktrees", "menu", "menu"]);
  const sub = work(a, ["picks=menu:worktrees,menu:done,nav:back:worktrees"]);
  assert.deepEqual(sub.r.out.views.map((v) => v.view), ["menu", "worktrees", "done", "worktrees"]);
});

test("every panel opens on a real row and ends with the back row; back is typed as .., - or back", { skip: !REX }, () => {
  for (const name of ["worktree-mac", "worktree-phone", "main-mac", "other-mac", "busy-mac", "busy-phone"]) {
    const a = fixture(name).answer;
    for (const [key, v] of Object.entries(a.views)) {
      if (key === "menu") continue;
      assert.notEqual(a.rows[v.rows[0]].action.type, "back", `${name} ${key} opens on the back row`);
      assert.equal(a.rows[v.rows.at(-1)].action.type, "back", `${name} ${key}`);
      assert.equal(a.rows[v.rows.at(-1)].subtitle, "back · ..");
    }
    assert.ok(!Object.values(a.rows).some((r) => "selected" in r), "order is the lever, not selected");
  }
  // Each panel of the busy answer, then back by its row: the top again.
  const a = fixture("busy-mac").answer;
  const cats = a.views.menu.rows.filter((id) => a.rows[id].action.type === "view");
  const { r, act } = work(a, [`picks=${cats.flatMap((id) => [id, "nav:back"]).join(",")}`]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(act.length, 0);
  assert.deepEqual(r.out.views.filter((_, i) => i % 2 === 0).map((v) => v.view), Array(cats.length + 1).fill("menu"));
});

test("typed text in a panel opens the free-text pick; its back row returns to that panel", { skip: !REX }, () => {
  const a = fixture("worktree-mac").answer;
  const { r, now, act } = work(a, ["picks=menu:worktrees,text:MOSS-441x,w:back", "confirm=yes"]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(act.length, 0);
  assert.equal(now.length, 1, "built from the answer in hand");
  assert.deepEqual(r.out.views.map((v) => v.view), ["menu", "worktrees", "text", "worktrees"]);
  assert.equal(r.out.views[2].ids.at(-1), "w:back");
});

test("a row with one target acts at once, with the tab the answer captured (never the asking ctx)", { skip: !REX }, () => {
  const a = fixture("worktree-mac").answer;
  const { r, act } = work(a, ["picks=pr:acme/storefront#912"]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(act.length, 1);
  assert.equal(act[0].v, 1);
  assert.equal(act[0].id, "pr:acme/storefront#912");
  assert.deepEqual(act[0].action, a.rows["pr:acme/storefront#912"].action);
  assert.equal(act[0].action.target.block_id, "block:b1");
  assert.notEqual(act[0].action.target.block_id, block);
});

test("Re-run asks on the Mac too, naming the tab; no is no", { skip: !REX }, () => {
  const a = fixture("worktree-mac").answer;
  const no = work(a, ["picks=menu:pr,rerun:acme/storefront#912", "confirm=no"]);
  assert.equal(no.r.code, 0, no.r.stdout + no.r.stderr);
  assert.equal(no.act.length, 0);
  const { r, act } = work(a, ["picks=menu:pr,rerun:acme/storefront#912", "confirm=yes"]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(act.length, 1);
  assert.equal(act[0].action.type, "rerun");
});

test("a row that changes nothing acts at once on the Mac: Open in Zed, a file, a copy", { skip: !REX }, () => {
  const a = fixture("worktree-mac").answer;
  const { r, act } = work(a, ["picks=menu:copy,copy:pr", "confirm=no"]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(act.length, 1);
  assert.equal(act[0].action.type, "copy_url");
  assert.equal(act[0].action.url, "https://github.com/acme/storefront/pull/912");
});

test("the phone: a change confirms (naming the tab) before work act; no is no", { skip: !REX }, () => {
  const a = fixture("worktree-phone").answer;
  assert.match(a.rows["rerun:acme/storefront#912"].action.confirm.subtitle, /^in MOSS-438/);
  const no = work(a, ["remote=yes", "picks=menu:pr,rerun:acme/storefront#912", "confirm=no"]);
  assert.equal(no.r.code, 0, no.r.stdout + no.r.stderr);
  assert.equal(no.r.out.cancelled, "rerun:acme/storefront#912");
  assert.equal(no.act.length, 0);
  const yes = work(a, ["remote=yes", "picks=menu:pr,rerun:acme/storefront#912", "confirm=yes"]);
  assert.equal(yes.act.length, 1);
  assert.deepEqual(yes.act[0].action.run_ids, [7781]);
  assert.equal(yes.now[0].client.remote, true);
});

test("Pick a tab…: the rows are asked again for that tab, with its IDs", { skip: !REX }, () => {
  const a = fixture("worktree-phone").answer;
  const { r, now } = work(a, ["remote=yes", "picks=nav:pick-tab,tab:window:w2"]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(now.length, 2);
  assert.deepEqual([now[1].target.session_id, now[1].target.window_id, now[1].target.block_id], ["session:s1", "window:w2", "block:b2"]);
  assert.deepEqual(r.out.views.map((v) => v.view), ["menu", "tabs", "menu"]);
});

test("typed text: matches, then a new worktree on that branch, always asked first", { skip: !REX }, () => {
  const a = fixture("worktree-mac").answer;
  const no = work(a, ["picks=text:feat/x,w:new", "confirm=no"]);
  assert.equal(no.act.length, 0);
  const { r, act } = work(a, ["picks=text:feat/x,w:new", "confirm=yes"]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(act[0].action.type, "wt_create");
  assert.equal(act[0].action.choice, "feat/x");
  assert.equal(act[0].action.target.block_id, "block:b1");
  // An existing worktree's name goes to that worktree, not to a new one.
  const go = work(a, ["picks=text:MOSS-441,t:wt:/demo/Dev/storefront/.worktrees/MOSS-441"]);
  assert.equal(go.act[0]?.action.type, "wt_open", JSON.stringify(go.r.out) + go.r.stderr);
  assert.ok(!go.r.out.views.at(-1).ids?.includes("w:new"));
  assert.ok(!go.r.out.views[1].ids.includes("w:new"), "no new worktree for an existing name");
});

test("a stale row says why and offers the list again", { skip: !REX }, () => {
  const a = fixture("worktree-mac").answer;
  const stale = { ok: false, stale: true, error: "#912 has a new push since this list was made" };
  const no = work(a, ["picks=rerun:acme/storefront#912", "confirm=yes"], stale);
  assert.equal(no.r.out.stale, stale.error);
  assert.equal(no.now.length, 1);
  const again = work(a, ["picks=rerun:acme/storefront#912", "confirm=yes", "refresh=yes"], stale);
  assert.equal(again.now.length, 2, "asked again");
});

// Codex P2-5: refreshing after Pick a tab… keeps the picked tab.
test("a stale row after Pick a tab…: the list is made again for the picked tab", { skip: !REX }, () => {
  const a = fixture("worktree-phone").answer;
  const stale = { ok: false, stale: true, error: "#912 has a new push since this list was made" };
  const { r, now } = work(a, ["remote=yes", "picks=nav:pick-tab,tab:window:w2,rerun:acme/storefront#912", "confirm=yes", "refresh=yes"], stale);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(now.length, 3);
  assert.deepEqual([now[2].target.session_id, now[2].target.window_id, now[2].target.block_id], ["session:s1", "window:w2", "block:b2"]);
});

// Codex P2-7: only { ok: true } with exit 0 is done; anything else is an error.
test("work act: no ok, or a nonzero exit, is an error, never a success", { skip: !REX }, () => {
  const a = fixture("worktree-mac").answer;
  const noOk = work(a, ["picks=rerun:acme/storefront#912", "confirm=yes"], { rerun: [7781] });
  assert.notEqual(noOk.r.code, 0, noOk.r.stdout);
  assert.match(noOk.r.stdout + noOk.r.stderr, /work act rerun failed/);
  const exit1 = work(a, ["picks=rerun:acme/storefront#912", "confirm=yes"], { ok: true, _exit: 3 });
  assert.notEqual(exit1.r.code, 0, exit1.r.stdout);
  assert.match(exit1.r.stdout + exit1.r.stderr, /work act rerun failed \(exit 3\)/);
  const staleExit = work(a, ["picks=rerun:acme/storefront#912", "confirm=yes"], { ok: false, stale: true, error: "x", _exit: 1 });
  assert.notEqual(staleExit.r.code, 0, staleExit.r.stdout);
  const fine = work(a, ["picks=rerun:acme/storefront#912", "confirm=yes"], { ok: true, rerun: [7781] });
  assert.equal(fine.r.code, 0, fine.r.stdout + fine.r.stderr);
});

test("a row type this Lua doesn't know, and an answer from a newer work: a notice, nothing done", { skip: !REX }, () => {
  const a = structuredClone(fixture("worktree-mac").answer);
  a.rows["menu:files"].action = { type: "frobnicate" };
  const u = work(a, ["picks=menu:files"]);
  assert.equal(u.r.code, 0, u.r.stdout + u.r.stderr);
  assert.equal(u.r.out.unknown, "frobnicate");
  assert.equal(u.act.length, 0);
  const v2 = work({ ...a, v: 2 }, ["picks=menu:files"]);
  assert.equal(v2.r.out.update, true);
  assert.equal(v2.act.length, 0);
});

test("work now's error is the palette's error", { skip: !REX }, () => {
  const { r } = work({ error: "work now speaks v1" }, ["picks="]);
  assert.notEqual(r.code, 0);
  assert.match(r.stdout + r.stderr, /work now speaks v1/);
});

test("the ⌘W guard: before its date it asks (no keeps the pane), then Rex's Close; after it, Close at once", { skip: !REX }, () => {
  const keep = rex(["do", "close_guard", "-s", sid, "-b", block, "until=2099-01-01", "answer=no"]);
  assert.equal(keep.code, 0, keep.stdout + keep.stderr);
  assert.deepEqual(keep.out, { closed: false, asked: true });
  // Close is the app's own action, queued to the app that pressed ⌘W; a
  // script has none, so Rex says it wasn't delivered.
  const close = rex(["do", "close_guard", "-s", sid, "-b", block, "until=2099-01-01", "answer=yes"]);
  assert.match(close.stderr, /client action was not delivered/);
  assert.deepEqual(JSON.parse(close.stdout.slice(0, close.stdout.lastIndexOf("}") + 1)), { closed: true, asked: true });
  const past = rex(["do", "close_guard", "-s", sid, "-b", block, "until=2020-01-01"]);
  assert.match(past.stderr, /client action was not delivered/);
  assert.deepEqual(JSON.parse(past.stdout.slice(0, past.stdout.lastIndexOf("}") + 1)), { closed: true, asked: false });
});

test("the ⌘W guard's last day is the server's local day: the day before asks, the day itself closes", { skip: !REX }, () => {
  const before = rex(["do", "close_guard", "-s", sid, "-b", block, `until=${localDay(1)}`, "answer=no"]);
  assert.deepEqual(before.out, { closed: false, asked: true }, before.stdout + before.stderr);
  const on = rex(["do", "close_guard", "-s", sid, "-b", block, `until=${localDay(0)}`]);
  assert.deepEqual(JSON.parse(on.stdout.slice(0, on.stdout.lastIndexOf("}") + 1)), { closed: true, asked: false });
});
