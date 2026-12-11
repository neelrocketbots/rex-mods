// The Open… palette action against an isolated Rex server (its own socket,
// state and config), never the Rex app's. Skipped when rex isn't installed.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { writeFileSync, readFileSync, mkdirSync, rmSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { repo, put, lines, fake, RXO } from "./helpers.mjs";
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
// A session with one terminal in cwd, once its shell has started.
const session = async (name, cwd) => {
  const s = rex(["new", name, "-c", cwd]).out;
  const sid = s.session_id, block = s.initial_windows[0].block_ids[0];
  await shellReady(() => rex(["capture", "-s", sid, "-b", block], { json: false }).stdout);
  return { sid, block };
};
const act = (s, ...args) => rex(["do", "open_file", "-s", s.sid, "-b", s.block, ...args]);

before(async () => {
  if (!REX) return;
  t = repo();
  put(join(t.dir, "README.md"), "r\n");
  put(join(t.dir, "src", "a.js"), lines(20));
  put(join(t.dir, "gone.js"), lines(8));
  t.run("git add . && git commit -qm init && git push -q origin master");
  put(join(t.dir, "src", "a.js"), lines(25));
  t.run("rm gone.js");
  sock = `unix://${t.d}/s.sock`;
  Object.assign(t.env, { REX_BIN: REX, REX_SERVER: sock, SHELL: "/bin/sh" });
  const pathsFile = join(t.d, "paths.lua");
  writeFileSync(pathsFile, `return { rxo = ${JSON.stringify(RXO)}, rex = ${JSON.stringify(REX)}, path = ${JSON.stringify(t.env.PATH)} }\n`);
  writeFileSync(join(t.d, "init.lua"), `package.path = ${JSON.stringify(ROOT + "/?.lua;")} .. package.path\nrequire("open.rex.open").setup{ paths = ${JSON.stringify(pathsFile)} }\n`);
  server = spawn(REX, ["server", "run", "--listen", sock, "--state-dir", join(t.d, "rex-state"), "--restore=false", "--config", join(t.d, "init.lua"), "--max-sessions", "8"],
    { env: t.env, stdio: "ignore" });
  for (let i = 0; i < 50 && rex(["ls"]).code !== 0; i++) await sleep(100);
});
after(() => { server?.kill("SIGTERM"); });

// ⌘E is the key now: Open… stays an action, on no key, and ⌘R is Rex's
// Refresh Sessions again.
test("the config loads: open_file on no key, Refresh Sessions back on cmd+r", { skip: !REX }, () => {
  const check = spawnSync(REX, ["config", "check", join(t.d, "init.lua")], { env: t.env, encoding: "utf8" });
  assert.equal(check.status, 0, check.stdout + check.stderr);
  const keys = rex(["keymap"]).out.bindings.map((b) => `${b.keys.join(" ")}=${b.action}`);
  assert.ok(!keys.some((k) => k.endsWith("=open_file")), keys.join(", "));
  assert.ok(!keys.includes("shift+cmd+r=session.refresh"), keys.join(", "));
  assert.ok(rex(["keymap"]).out.actions.some((a) => a.name === "open_file"), "open_file is still an action");
});

test("palette views: All starts with the three sources; a source re-opens alone under ← All", { skip: !REX }, async () => {
  const s = await session("demo", t.dir);
  rex(["send", "-s", s.sid, "-b", s.block, "echo 'boom at src/a.js:12:3'\n"], { json: false });
  await until("the line on the screen", () => rex(["capture", "-s", s.sid, "-b", s.block], { json: false }).stdout.includes("boom at src/a.js:12:3"));
  const r = act(s, "picks=tab:changed,tab:all,tab:screen");
  assert.equal(r.code, 0, r.stdout + r.stderr);
  const views = r.out.views;
  // The view first: the phone's title chip keeps only the start.
  assert.deepEqual(views.map((v) => v.title), ["demo", "Changed · demo", "demo", "On screen · demo"]);
  const a = join(t.dir, "src", "a.js"), gone = join(t.dir, "gone.js"), md = join(t.dir, "README.md");
  assert.deepEqual(views[0].ids, ["tab:changed", "tab:markdown", "tab:screen", `changed:${a}`, `changed:${gone}`, `md:${md}`, `screen:${a}:12`]);
  assert.deepEqual(views[1].ids, ["tab:all", `changed:${a}`, `changed:${gone}`]);
  assert.deepEqual(views[3].ids, ["tab:all", `screen:${a}:12`]);
  // master is a base branch: only uncommitted files; no editor set
  assert.deepEqual(views[0].sources, { changed: "uncommitted only: master is a base branch", markdown: "opens in its default app", screen: "opens in its default app" });
});

test("picking a deleted file says so", { skip: !REX }, async () => {
  const s = await session("demo2", t.dir);
  const r = act(s, `picks=changed:${join(t.dir, "gone.js")}`);
  assert.notEqual(r.code, 0);
  assert.match(r.stdout + r.stderr, /gone\.js was deleted/);
});

test("picking markdown opens it with macOS open, no Remote Control needed", { skip: !REX }, async () => {
  fake(t.d, "open", `printf '%s\\n' "$@" >> "${t.d}/open.log"`);
  const s = await session("demo3", t.dir);
  const md = join(t.dir, "README.md");
  const r = act(s, `picks=tab:markdown,md:${md}`);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(readFileSync(join(t.d, "open.log"), "utf8").trim(), md);
});

test("outside a repo: no changed or markdown, no error", { skip: !REX }, async () => {
  mkdirSync(join(t.d, "plain"), { recursive: true });
  const s = await session("plain", join(t.d, "plain"));
  const r = act(s, "picks=tab:screen");
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.deepEqual(r.out.views.map((v) => v.title), ["Open…", "On screen"]);
  assert.deepEqual(r.out.views[0].ids.slice(0, 3), ["tab:changed", "tab:markdown", "tab:screen"]);
  assert.deepEqual(r.out.views[0].sources, { changed: "not in a git repo", markdown: "not in a git repo", screen: "opens in its default app" });
});

test("no app takes the file (open and rex open refuse): it opens in less in a pane beside the block", { skip: !REX }, async () => {
  fake(t.d, "open", "exit 1");
  const s = await session("pane", t.dir);
  const r = act(s, `picks=tab:markdown,md:${join(t.dir, "README.md")}`);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(r.out.result?.how ?? r.out.how, "pane", JSON.stringify(r.out));
  const view = () => rex(["api", "call", "-s", s.sid, "session.view"], { json: false });
  const blocksOf = (v) => JSON.parse(v.stdout).windows.flatMap((w) => (w.layers ?? [w]).flatMap((l) => l.blocks ?? []));
  await until("the pane beside the block", () => blocksOf(view()).length === 2, 5000).catch(() => {}); // the assertion below says what is missing
  const v = view();
  assert.equal(v.code, 0, v.stderr);
  assert.equal(blocksOf(v).length, 2, v.stdout);
});


// The iPhone audit: on the phone the source rows said "opens in Zed" and
// "opens in its default app", where nothing opens. The phone's title chip
// names the tab Rex acts on (the session's active one), with a short
// placeholder so the chip has room.
test("from another device: source rows say it opens there; the title is the tab", { skip: !REX }, () => {
  const r = rex(["do", "-e", `package.path = ${JSON.stringify(ROOT + "/?.lua;")} .. package.path
local open = require("open.rex.open")
local phone = { root = "/r", name = "storefront", editor = "Zed", base = { label = "vs master" }, remote = true, device = "Alex’s iPhone" }
local mac = { root = "/r", name = "storefront", editor = "Zed", base = { label = "vs master" } }
return {
  phone = { open.source_subtitle(phone, "changed"), open.source_subtitle(phone, "markdown"), open.source_subtitle(phone, "screen") },
  unnamed = open.source_subtitle({ root = "/r", remote = true }, "screen"),
  mac = { open.source_subtitle(mac, "markdown"), open.source_subtitle(mac, "screen") },
  titles = { open.view_title(phone, "all", "MOSS-438 · #912 ✕ 2/14"), open.view_title(phone, "changed", "MOSS-438 · #912 ✕ 2/14"), open.view_title(mac, "all", "MOSS-438") },
}`]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.deepEqual(r.out, {
    phone: ["vs master", "opens on Alex’s iPhone", "opens on Alex’s iPhone"],
    unnamed: "opens on that device",
    mac: ["opens in its default app", "opens in Zed at the line"],
    titles: ["MOSS-438 · #912 ✕ 2/14", "Changed · MOSS-438 · #912 ✕ 2/14", "storefront"],
  });
});

test("source rows say which editor a pick opens in", { skip: !REX }, async () => {
  const cfg = join(t.env.REX_MODS_HOME, "config.json");
  mkdirSync(t.env.REX_MODS_HOME, { recursive: true });
  writeFileSync(cfg, JSON.stringify({ editor: "zed" }));
  try {
    const s = await session("editor", t.dir);
    const r = act(s, "picks=");
    assert.equal(r.code, 0, r.stdout + r.stderr);
    assert.equal(r.out.views[0].sources.screen, "opens in Zed at the line");
  } finally { rmSync(cfg); }
});
