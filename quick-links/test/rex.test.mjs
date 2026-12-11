// quick-links against an isolated Rex server (its own socket, state and
// config, no saved sessions), never the Rex app's: the label updater and
// the Links palette. `rex open` is a fake that logs. Skipped when rex isn't
// installed (CI).
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { writeFileSync, readFileSync, existsSync, mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { setup } from "../../shared/test/fixture.mjs";
import { fake, ROOT, shellReady } from "../../shared/test/helpers.mjs";
import { QL } from "./helpers.mjs";

const which = spawnSync("sh", ["-c", "command -v rex"], { encoding: "utf8" });
const REX = which.status === 0 ? which.stdout.trim() : null;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let t, sock, server, labels, wt438;
const rex = (args, { json = true } = {}) => {
  const r = spawnSync(REX, ["-S", sock, "--autostart=false", ...args, ...(json ? ["--json"] : [])], { env: t.env, encoding: "utf8", timeout: 30_000 });
  return { code: r.status, out: json && r.status === 0 ? JSON.parse(r.stdout || "null") : null, stdout: r.stdout, stderr: r.stderr };
};
const tabs = (sid) => rex(["session", "inspect", sid]).out.windows;
const labelOf = (sid, wid) => tabs(sid).find((w) => w.window_id === wid)?.label;
async function until(what, fn, ms = 45_000) {
  for (let i = 0; i < ms / 250; i++) { const v = fn(); if (v) return v; await sleep(250); }
  throw new Error(`timed out waiting for ${what}`);
}

before(async () => {
  if (!REX) return;
  t = setup();
  sock = `unix://${t.d}/s.sock`;
  // rex open only logs here: nothing reaches a real app.
  // With a file "phone": every client is Alex’s iPhone, over Tailscale, and
  // its rex open (-C) logs the terminal it runs in too.
  const wrap = fake(t.d, "rex-wrap", `if [ "$1" = open ]; then echo "$@" >> "${t.d}/open.log"; exit 0; fi
if [ -f "${t.d}/phone" ] && [ "$*" = "client ls --json" ]; then "${REX}" "$@" | sed 's/"transport": *"unix"/"transport": "tailscale"/g; s/"kind": *"cli"/"kind": "app", "label": "Alex’s iPhone"/g'; exit 0; fi
if [ -f "${t.d}/phone" ] && [ "$1" = -C ] && [ "$3" = open ]; then echo "phone $REX_BLOCK $4" >> "${t.d}/open.log"; exit 0; fi
exec "${REX}" "$@"`);
  // So does macOS open (what a link opens with on this Mac).
  fake(t.d, "open", `echo "open $@" >> "${t.d}/open.log"`);
  Object.assign(t.env, { REX_BIN: wrap, REX_SERVER: sock, SHELL: "/bin/sh" });
  mkdirSync(t.env.REX_MODS_HOME, { recursive: true });
  writeFileSync(join(t.env.REX_MODS_HOME, "config.json"), JSON.stringify({ linear: { workspace: "acme", githubOrgs: ["acme"] } }));
  t.run("echo .worktrees/ >> .git/info/exclude && git worktree add -q .worktrees/MOSS-438 -b MOSS-438 origin/master", t.repo);
  t.run("git worktree add -q .worktrees/MOSS-461 -b MOSS-461 origin/master", t.repo);
  wt438 = join(t.repo, ".worktrees", "MOSS-438");
  writeFileSync(join(t.d, "prs.json"), JSON.stringify([{ number: 12, title: "Summary card", headRefName: "MOSS-438", baseRefName: "master", isDraft: false,
    reviewDecision: "APPROVED", statusCheckRollup: [{ __typename: "CheckRun", name: "test", status: "COMPLETED", conclusion: "SUCCESS", completedAt: "2026-12-10T00:00:00Z" }] },
  // MOSS-461's CI fails: a re-run row.
  { number: 13, title: "Promo code", headRefName: "MOSS-461", baseRefName: "master", isDraft: false,
    statusCheckRollup: [{ __typename: "CheckRun", name: "test", status: "COMPLETED", conclusion: "FAILURE", completedAt: "2026-12-10T00:00:00Z",
      detailsUrl: "https://github.com/acme/demo/actions/runs/77/job/1" }] }]));
  const pathsFile = join(t.d, "paths.lua");
  writeFileSync(pathsFile, `return { ql = ${JSON.stringify(QL)}, root = ${JSON.stringify(ROOT)}, rex = ${JSON.stringify(wrap)}, path = ${JSON.stringify(t.env.PATH)} }\n`);
  writeFileSync(join(t.d, "init.lua"), `package.path = ${JSON.stringify(ROOT + "/?.lua;")} .. package.path\nrequire("quick-links.rex.quick-links").setup{ paths = ${JSON.stringify(pathsFile)} }\n`);
  server = spawn(REX, ["server", "run", "--listen", sock, "--state-dir", join(t.d, "rex-state"), "--restore=false", "--config", join(t.d, "init.lua"), "--max-sessions", "8"],
    { env: t.env, stdio: "ignore" });
  for (let i = 0; i < 50 && rex(["ls"]).code !== 0; i++) await sleep(100);
});
after(() => { labels?.kill("SIGTERM"); server?.kill("SIGTERM"); });

test("the config loads: Links… is defined, on no key (⌘E is the key now)", { skip: !REX }, () => {
  const check = spawnSync(REX, ["config", "check", join(t.d, "init.lua")], { env: t.env, encoding: "utf8" });
  assert.equal(check.status, 0, check.stdout + check.stderr);
  const keys = rex(["keymap"]).out.bindings.map((b) => `${b.keys.join(" ")}=${b.action}`);
  assert.ok(!keys.some((k) => k.endsWith("=links_open")), keys.join(", "));
  assert.ok(rex(["keymap"]).out.actions.some((a) => a.name === "links_open"), "links_open is still an action");
});

test("labels.lua: labels repo tabs, leaves a typed name and non-repo tabs alone", { skip: !REX }, async () => {
  const s = rex(["new", "demo", "-c", wt438]).out;
  const sid = s.session_id, mine = s.initial_windows[0].window_id;
  const typed = rex(["window", "new", "-s", sid, "my notes", "-c", wt438, "--focus=false"]).out.window_id;
  const plain = rex(["window", "new", "-s", sid, "-c", t.d, "--focus=false"]).out.window_id;
  labels = spawn(REX, ["-S", sock, "--autostart=false", "do", join(ROOT, "quick-links", "rex", "labels.lua"), "--all", "--for", "90s", `paths=${join(t.d, "paths.lua")}`],
    { env: t.env, stdio: "ignore" });
  await until("the PR in the label", () => labelOf(sid, mine) === "MOSS-438 · #12 ✓ approved");
  assert.equal(labelOf(sid, typed), "my notes");
  assert.match(labelOf(sid, plain), /^Window [0-9a-f]{8}$/);
  // A change shows up; a tab you rename stays yours.
  writeFileSync(join(wt438, "new.txt"), "x");
  const other = rex(["window", "new", "-s", sid, "-c", wt438, "--focus=false"]).out.window_id; // an event, so a sweep
  await until("±1", () => labelOf(sid, mine) === "MOSS-438 · #12 ✓ approved · ±1");
  rex(["window", "rename", "-s", sid, mine, "mine"], { json: false });
  writeFileSync(join(wt438, "more.txt"), "y");
  const last = rex(["window", "new", "-s", sid, "-c", wt438, "--focus=false"]).out.window_id;
  // The sweep has run once the tabs made before and after the second change say ±2.
  await until("the second change in the other tabs' labels", () => labelOf(sid, other)?.endsWith("±2") && labelOf(sid, last)?.endsWith("±2"));
  assert.equal(labelOf(sid, mine), "mine");
});

test("Links…: the tab's links, dev server and on-screen URLs; a pick opens with rex open", { skip: !REX }, async () => {
  const s = rex(["new", "links", "-c", wt438]).out;
  const sid = s.session_id, block = s.initial_windows[0].block_ids[0];
  // A dev server in a second pane of the same tab, and a URL on the first's screen.
  const port = 40000 + Math.floor(Math.random() * 9000); // below the ephemeral range, which isn't listed
  rex(["split", "-s", sid, "-b", block, "--focus=false", "-c", wt438, "--", process.execPath, "-e",
    `require("http").createServer((q, r) => r.end("ok")).listen(${port}, "127.0.0.1", () => console.log("up"))`], { json: false });
  await shellReady(() => rex(["capture", "-s", sid, "-b", block], { json: false }).stdout);
  rex(["send", "-s", sid, "-b", block, "echo see https://logs.example.dev/run/5."], { json: false });
  rex(["send-key", "-s", sid, "-b", block, "enter"], { json: false });
  const ids = await until("the port and the URL", () => {
    const r = rex(["do", "links_open", "-s", sid, "-b", block, "pick=repo"]);
    assert.equal(r.code, 0, r.stdout + r.stderr);
    return r.out.ids.includes(`port-${port}`) && r.out.ids.includes("screen-0") ? r.out.ids : null;
  });
  assert.deepEqual(ids.slice(0, 4), ["pr", "linear", "project", "repo"]);
  assert.match(readFileSync(join(t.d, "open.log"), "utf8"), /open https:\/\/github\.com\/acme\/demo/);
  const r = rex(["do", "links_open", "-s", sid, "-b", block, "pick=screen-0"]);
  assert.equal(r.out.opened, "https://logs.example.dev/run/5");
  const p = rex(["do", "links_open", "-s", sid, "-b", block, `pick=port-${port}`]);
  assert.equal(p.out.opened, `http://localhost:${port}`);
  rex(["kill", sid], { json: false });
});

// L5: a phone that refuses rex open gets the link on its clipboard: OSC 52
// written to the asking terminal's tty, which Rex reports to the apps showing
// it as clipboard_written. Here rex open refuses, the client isn't one rex
// lists (so not this Mac: nothing opens here), and no app is attached.
test("ql open: a refused link goes on the asking app's clipboard through the terminal", { skip: !REX }, async () => {
  const s = rex(["new", "clip", "-c", t.d]).out;
  const sid = s.session_id, block = s.initial_windows[0].block_ids[0];
  const refuse = fake(t.d, "rex-refuse", `if [ "$1" = -C ] && [ "$3" = open ]; then echo "$@" >> "${t.d}/refused.log"; echo 'client refused to open the URL' >&2; exit 1; fi\nexec "${REX}" "$@"`);
  const events = spawn(REX, ["-S", sock, "--autostart=false", "events", "-s", sid, "--json"], { env: t.env });
  let seen = "";
  events.stdout.on("data", (b) => { seen += b; });
  try {
    await sleep(500);
    const url = "https://github.com/acme/demo/pull/12";
    const r = spawnSync(QL, ["open", url, "--client", "client:gone", "--session", sid, "--block", block, "--json"],
      { env: { ...t.env, REX_BIN: refuse }, encoding: "utf8", timeout: 30_000 });
    assert.equal(r.status, 0, r.stdout + r.stderr);
    assert.deepEqual(JSON.parse(r.stdout), { opened: url, how: "copied", device: null, why: "client refused to open the URL",
      notice: "Copied link · couldn't open it on that device" });
    assert.match(readFileSync(join(t.d, "refused.log"), "utf8"), /^-C client:gone open https:/);
    await until("clipboard_written", () => seen.split("\n").some((l) => l.includes("clipboard_written") && l.includes(url)), 10_000);
    assert.doesNotMatch(existsSync(join(t.d, "open.log")) ? readFileSync(join(t.d, "open.log"), "utf8") : "", /pull\/12/, "never macOS open");
  } finally { events.kill("SIGTERM"); rex(["kill", sid], { json: false }); }
});

// The iPhone audit: a press in the phone's palette (origin palette, a
// client on another device). Rex runs it on the session's active tab, so
// the rows that change a tab name it and ask once more.
test("Links… from the phone: no editor row, the tab named, a change asked again, rex open in the terminal", { skip: !REX }, async () => {
  const wt461 = join(t.repo, ".worktrees", "MOSS-461");
  const s = rex(["new", "phone", "-c", wt461]).out;
  const sid = s.session_id, wid = s.initial_windows[0].window_id, block = s.initial_windows[0].block_ids[0];
  rex(["window", "rename", wid, "MOSS-461 · #13 ✕ 1/1"], { json: false });
  await until("the shell", () => rex(["do", "links_open", "-s", sid, "-b", block, "pick=nope"]).stderr.includes("No link nope"));
  const call = (args) => rex(["api", "call", "-s", sid, "client.action", JSON.stringify({ action: "links_open", origin: "palette", session_id: sid, args })], { json: false });
  const press = (args) => {
    const r = call(args);
    assert.equal(r.code, 0, r.stdout + r.stderr);
    return JSON.parse(r.stdout).result;
  };
  writeFileSync(join(t.d, "phone"), "");
  try {
    // Once the failing run is looked up: the re-run row, asked again and declined.
    const no = await until("the re-run row", () => {
      const r = call({ pick: "rerun", confirm: "no" });
      try { const x = JSON.parse(r.stdout).result; return r.code === 0 && x?.cancelled ? x : null; } catch { return null; }
    });
    assert.equal(no.picked, "rerun");
    assert.ok(!no.ids.includes("edit"), "Open folder in the editor would open on the Mac");
    const r = press({ pick: "repo" });
    assert.equal(r.how, "rex");
    assert.match(readFileSync(join(t.d, "open.log"), "utf8"), new RegExp(`phone ${block} https://github.com/acme/demo`));
  } finally { rmSync(join(t.d, "phone"), { force: true }); rex(["kill", sid], { json: false }); }
});

test("for_asker and notice: the asking app's client and terminal; a one-row palette when copied", { skip: !REX }, () => {
  const r = rex(["do", "-e", `package.path = ${JSON.stringify(ROOT + "/?.lua;")} .. package.path
local common = require("shared.rex.common")
local key = { client_id = "client:a", origin = "key", session_id = "session:s", block_id = "block:b" }
local shown = {}
local real = rex.ui.pick
rex.ui.pick = function(o) shown[#shown + 1] = o; return "ok" end
common.notice({ how = "copied", notice = "Copied link · couldn't open it on Alex's iPhone", opened = "https://x.dev" })
common.notice({ how = "rex", opened = "https://x.dev" })
rex.ui.pick = real
return {
  key = table.concat(common.for_asker(key, { "open", "u" }), " "),
  script = table.concat(common.for_asker({ session_id = "session:s", block_id = "block:b" }, { "open", "u" }), " "),
  shown = #shown, title = shown[1] and shown[1].title, row = shown[1] and shown[1].items[1].title, icon = shown[1] and shown[1].items[1].icon,
}`]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.deepEqual(r.out, { key: "open u --client client:a --session session:s --block block:b", script: "open u",
    shown: 1, title: "Copied link · couldn't open it on Alex's iPhone", row: "https://x.dev", icon: "link" });
});

// labels.log had 12 lines of "labels: ql labels failed: " (no time, no reason).
test("the labels log's lines: a local time first, and why a run failed", { skip: !REX }, () => {
  const r = rex(["do", "-e", `package.path = ${JSON.stringify(ROOT + "/?.lua;")} .. package.path
local common = require("shared.rex.common")
return {
  stamp = common.stamp("labels: x"),
  timeout = common.failure({ ok = false, code = -1, signal = "SIGTERM", timed_out = true, stdout = "", stderr = "" }, nil, 30),
  exit = common.failure({ ok = false, code = 1, stdout = "", stderr = "" }),
  signal = common.failure({ ok = false, code = -1, signal = "SIGKILL", stdout = "", stderr = "" }),
  json = common.failure({ ok = false, code = 1, stdout = '{"error":"ql.json is locked"}', stderr = "" }),
  stderr = common.failure({ ok = false, code = 1, stdout = "", stderr = "TypeError: x\\n    at y" }),
  nostart = common.failure(nil, "no such file"),
}`]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.match(r.out.stamp, /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d[+-]\d{4} labels: x$/);
  assert.deepEqual({ ...r.out, stamp: undefined }, { stamp: undefined, timeout: "timed out after 30 s", exit: "exit 1", signal: "ended by SIGKILL",
    json: "ql.json is locked (exit 1)", stderr: "TypeError: x (exit 1)", nostart: "didn't start: no such file" });
});
