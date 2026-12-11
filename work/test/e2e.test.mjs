// ⌘E end to end: the real work, wt, ql and rxo in the demo world (a
// throwaway repo with fake GitHub and Linear, a Rex server of its own; see
// scripts/screenshots/world.mjs). Nothing opens: macOS open, rex open and
// the clipboard only log. (The speed of ⌘E is in speed.serial.test.mjs.)
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync, writeFileSync, existsSync, rmSync, readdirSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { build, cleanup } from "../../scripts/screenshots/world.mjs";
import { binOf, fake, until, shellReady } from "../../shared/test/helpers.mjs";

const REX = spawnSync("sh", ["-c", "command -v rex"], { encoding: "utf8" }).status === 0;
let w;
const log = (f) => (existsSync(join(w.d, f)) ? readFileSync(join(w.d, f), "utf8") : "");
const work = (...args) => w.rex(["do", "work_open", "-s", w.sid, "-b", w.block, ...args]);
const act = (req, env = {}) => {
  const r = spawnSync(binOf("work", "work"), ["act"], { env: { ...w.env, ...env }, input: JSON.stringify(req), encoding: "utf8" });
  return { code: r.status, out: JSON.parse(r.stdout) };
};
// The answer work now gives for the focused tab (MOSS-438) on the Mac.
// need: a row to wait for (after a re-run the PR's cache is forgotten, so
// the next answers say loading until GitHub is read again).
const pause = (ms) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
const now = (need) => {
  let a;
  for (let i = 0; i < 60; i++) {
    a = nowOnce();
    if (!need || a.rows?.[need]) return a;
    pause(250);
  }
  return a;
};
// Extra environment for the work now these helpers run (a test may wait for slow sources).
const nowEnv = {};
const nowOnce = () => {
  const views = w.rex(["api", "call", "-s", w.sid, "session.view"], { json: false });
  const win = JSON.parse(views.stdout).windows.find((x) => x.layers.some((l) => l.blocks.some((b) => b.block_id === w.block)));
  const req = { v: 1, target: { session_id: w.sid, window_id: win.window_id, block_id: w.block, label: win.label, cwd: w.wts["MOSS-438"] }, client: {}, screen: "", tabs: [] };
  return JSON.parse(spawnSync(binOf("work", "work"), ["now"], { env: { ...w.env, ...nowEnv }, input: JSON.stringify(req), encoding: "utf8" }).stdout);
};

before(async () => {
  if (!REX) return;
  w = await build();
  await w.settle("links_open");
});
after(() => { if (w) { w.stop(); cleanup(w.d); } });

test("⌘E in MOSS-438: categories only", { skip: !REX }, () => {
  const r = work("picks=");
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.deepEqual(r.out.views[0].ids, ["menu:worktrees", "menu:files", "menu:pr", "menu:issues", `edit:${w.wts["MOSS-438"]}`, "menu:links", "menu:copy"]);
});

test("PR #912 opens the PR; Open in Zed opens the folder", { skip: !REX }, () => {
  rmSync(join(w.d, "open.log"), { force: true });
  const r = work("picks=menu:pr,pr:acme/storefront#912");
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.ok(log("open.log").split("\n").includes("open https://github.com/acme/storefront/pull/912"), log("open.log"));
  const z = work(`picks=edit:${w.wts["MOSS-438"]}`);
  assert.equal(z.code, 0, z.stdout + z.stderr);
  assert.ok(log("open.log").includes(`zed ${w.wts["MOSS-438"]}`), log("open.log"));
});

test("work act refuses a row whose tab changed: a new push, other runs, a gone terminal, another branch", { skip: !REX }, () => {
  const a = now("rerun:acme/storefront#912");
  const rerun = a.rows["rerun:acme/storefront#912"].action;
  const push = act({ v: 1, id: "rerun", action: { ...rerun, head_sha: "0000000" } });
  assert.deepEqual(push.out, { ok: false, stale: true, error: "#912 has a new push since this list was made" });
  const runs = act({ v: 1, id: "rerun", action: { ...rerun, run_ids: [1] } });
  assert.equal(runs.out.stale, true);
  const gone = act({ v: 1, id: "rerun", action: { ...rerun, target: { ...rerun.target, block_id: "block:gone" } } });
  assert.equal(gone.out.stale, true);
  assert.match(gone.out.error, /isn't in that tab any more/);
  const branch = act({ v: 1, id: "rerun", action: { ...rerun, target: { ...rerun.target, branch: "MOSS-999" } } });
  assert.equal(branch.out.stale, true);
  assert.match(branch.out.error, /on MOSS-438 now, not MOSS-999/);
  const unknown = act({ v: 1, id: "x", action: { type: "frobnicate" } });
  assert.equal(unknown.code, 2);
  assert.equal(unknown.out.error, "unknown action");
  const v2 = act({ v: 2, id: "x", action: rerun });
  assert.equal(v2.code, 1);
});

test("Re-run #912's failed checks: checked again (tab, folder, branch, head, runs), then gh run rerun", { skip: !REX }, () => {
  rmSync(join(w.d, "gh.log"), { force: true });
  const r = work("picks=menu:pr,rerun:acme/storefront#912", "confirm=yes");
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(r.out.acted[0].result.ok, true, JSON.stringify(r.out.acted));
  assert.match(log("gh.log"), /run rerun 7781/);
});

// Codex review P1-1: a terminal that moved up into the main checkout is
// still "inside" the captured path's repo, but not the captured worktree.
test("work act refuses a terminal that moved to the main checkout above its worktree", { skip: !REX }, async () => {
  const a = now();
  const rerun = a.rows[Object.keys(a.rows).find((k) => k.startsWith("file:"))].action;
  const r = w.rex(["window", "new", "-s", w.sid, "moved", "-c", w.root, "--focus=false"]).out;
  const block = r.block_ids?.[0] ?? r.initial_block_id ?? r.block_id;
  await shellReady(() => w.rex(["capture", "-s", w.sid, "-b", block], { json: false }).stdout);
  const moved = act({ v: 1, id: "file", action: { ...rerun, target: { ...rerun.target, window_id: r.window_id, block_id: block } } });
  assert.equal(moved.out.stale, true, JSON.stringify(moved.out));
  assert.match(moved.out.error, /is in .*storefront now, not .*MOSS-438/);
});

// P1-2: the re-run reads GitHub now (not the cache) and re-runs only the
// runs it validated; a push since the list refuses.
test("re-run: GitHub's head now, not the cache; a new push refuses and re-runs nothing", { skip: !REX }, () => {
  const a = now("rerun:acme/storefront#912");
  const rerun = a.rows["rerun:acme/storefront#912"].action;
  const prsFile = join(w.d, "prs.json");
  const prs = readFileSync(prsFile, "utf8");
  try {
    writeFileSync(prsFile, JSON.stringify(JSON.parse(prs).map((p) => (p.number === 912 ? { ...p, headRefOid: "f".repeat(40) } : p))));
    rmSync(join(w.d, "gh.log"), { force: true });
    const r = act({ v: 1, id: "rerun", action: rerun });
    assert.deepEqual(r.out, { ok: false, stale: true, error: "#912 has a new push since this list was made" });
    assert.match(log("gh.log"), /^pr view$/m);
    assert.doesNotMatch(log("gh.log"), /run rerun/);
  } finally { writeFileSync(prsFile, prs); }
  rmSync(join(w.d, "gh.log"), { force: true });
  const ok = act({ v: 1, id: "rerun", action: rerun });
  assert.deepEqual(ok.out, { ok: true, rerun: [7781] });
  assert.deepEqual(log("gh.log").trim().split("\n"), ["pr view", "run rerun 7781"]);
  const nohead = act({ v: 1, id: "rerun", action: { ...rerun, head_sha: null } });
  assert.equal(nohead.out.stale, true);
});

// P1-3: checking out a PR needs GitHub to say now it's open at the head
// shown, and wt creates from that head only.
test("check out a PR: GitHub's head now; a moved head or a failed lookup creates nothing", { skip: !REX }, () => {
  const a = now("checkout:acme/storefront#919");
  const co = a.rows["checkout:acme/storefront#919"].action;
  const moved = act({ v: 1, id: "co", action: { ...co, head_sha: "e".repeat(40) } });
  assert.equal(moved.out.stale, true, JSON.stringify(moved.out));
  const nohead = act({ v: 1, id: "co", action: { ...co, head_sha: null } });
  assert.equal(nohead.out.stale, true);
  const gone = act({ v: 1, id: "co", action: { ...co, pr: 9999, choice: "#9999" } });
  assert.equal(gone.out.ok, false);
  assert.match(gone.out.error, /GitHub didn't answer for #9999/);
  assert.equal(existsSync(join(w.root, ".worktrees", "vite-6")), false);
  // wt itself: a fetched head that isn't the expected one.
  const wt = spawnSync(binOf("worktree", "wt"), ["create", "#919", "--repo", w.root, "--expect-head", "deadbeefdeadbeef", "--json"], { env: w.env, encoding: "utf8" });
  assert.equal(wt.status, 1, wt.stdout);
  assert.match(JSON.parse(wt.stdout).error, /PR #919's head is [0-9a-f]{7} now, not deadbee/);
  assert.equal(existsSync(join(w.root, ".worktrees", "vite-6")), false);
});

// P1-4: a file opens in a pane where no app takes it: the tab is checked first.
test("open a file: a row whose terminal is gone is refused before anything opens", { skip: !REX }, () => {
  const a = now();
  const id = Object.keys(a.rows).find((k) => k.startsWith("file:"));
  const f = a.rows[id].action;
  assert.equal(f.mutates, true);
  rmSync(join(w.d, "open.log"), { force: true });
  const r = act({ v: 1, id, action: { ...f, target: { ...f.target, block_id: "block:gone" } } });
  assert.equal(r.out.stale, true);
  assert.equal(log("open.log"), "");
});

// P2-6: with leaf installed a plan opens in a pane beside the terminal; the
// next replaces it, and asking from that pane itself keeps it (it's the anchor).
test("leaf: one view pane, replaced by the next; from inside the view pane it stays", { skip: !REX }, async () => {
  const leafDir = join(w.d, "leaf");
  fake(leafDir, "leaf", "sleep 600");
  const env = { PATH: `${join(leafDir, "bin")}:${w.env.PATH}` };
  const a = now();
  const md = Object.keys(a.rows).find((k) => k.startsWith("md:"));
  const action = a.rows[md].action;
  const panes = () => JSON.parse(w.rex(["api", "call", "-s", w.sid, "session.view"], { json: false }).stdout).windows
    .find((x) => x.window_id === action.target.window_id).layers.flatMap((l) => l.blocks).filter((b) => b.label === "rex-mods-view");
  const first = act({ v: 1, id: md, action }, env);
  assert.deepEqual([first.out.ok, first.out.how], [true, "leaf"], JSON.stringify(first.out));
  await until("the view pane", () => panes().length === 1, 5000).catch(() => {}); // the assertions below say what is missing
  const second = act({ v: 1, id: md, action }, env);
  assert.equal(second.out.ok, true);
  await until("the first pane replaced", () => panes().length === 1 && panes()[0].block_id === second.out.block_id, 5000).catch(() => {});
  assert.deepEqual(panes().map((b) => b.block_id), [second.out.block_id], "the first pane was replaced");
  const inside = act({ v: 1, id: md, action: { ...action, target: { ...action.target, block_id: second.out.block_id } } }, env);
  assert.equal(inside.out.ok, true, JSON.stringify(inside.out));
  await until("the second view pane beside the first", () => panes().length === 2, 5000).catch(() => {});
  const ids = panes().map((b) => b.block_id);
  assert.ok(ids.includes(second.out.block_id), "the anchor stays");
  assert.ok(ids.includes(inside.out.block_id));
  for (const b of ids) w.rex(["block", "close", "-s", w.sid, b]);
});

test("Worktrees… → a worktree with a tab: wt open, and the app is sent there", { skip: !REX }, () => {
  // The select goes to the app that pressed ⌘E; a script has none, so
  // Rex says it wasn't delivered (the answer is printed first).
  const r = work(`picks=menu:worktrees,wt:${w.wts["MOSS-441"]}`);
  assert.match(r.stderr, /not delivered/);
  const res = JSON.parse(r.stdout.slice(0, r.stdout.lastIndexOf("}") + 1)).acted[0].result;
  assert.equal(res.ok, true, JSON.stringify(res));
  assert.equal(res.select.session_id, w.sid);
});

test("Copy…: the PR's link on the Mac's clipboard, then the notice", { skip: !REX }, () => {
  rmSync(join(w.d, "clipboard.log"), { force: true });
  const r = work("picks=menu:copy,copy:pr");
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(log("clipboard.log"), "https://github.com/acme/storefront/pull/912");
  assert.equal(r.out.acted[0].result.notice, "Copied #912 Card form validation");
});

test("typed text: Run runs the command in a new pane after a confirm; Find lists files", { skip: !REX }, async () => {
  const marker = join(w.d, "ran-by-work.txt");
  rmSync(marker, { force: true });
  const no = work(`picks=text:touch ${marker},w:run`, "confirm=no");
  assert.equal(no.code, 0, no.stdout + no.stderr);
  await new Promise((res) => setTimeout(res, 600));
  assert.equal(existsSync(marker), false, "no is no");
  const yes = work(`picks=text:touch ${marker},w:run`, "confirm=yes");
  assert.equal(yes.code, 0, yes.stdout + yes.stderr);
  assert.equal(yes.out?.acted?.[0]?.result?.ok, true, yes.stdout + yes.stderr);
  for (let i = 0; i < 20 && !existsSync(marker); i++) await new Promise((res) => setTimeout(res, 250));
  assert.ok(existsSync(marker), "the command ran in a pane of the tab");
  assert.equal(yes.out.acted[0].result.notice, "Ran in a new pane below MOSS-438");
  const view = JSON.parse(w.rex(["api", "call", "-s", w.sid, "session.view"], { json: false }).stdout);
  for (const b of view.windows.flatMap((x) => x.layers.flatMap((l) => l.blocks))) if (b.label === "rex-mods-run") w.rex(["block", "close", "-s", w.sid, b.block_id]);
  const f = work("picks=text:expiry,w:find:files");
  assert.equal(f.code, 0, f.stdout + f.stderr);
  assert.deepEqual(f.out.views.map((v) => v.view), ["menu", "text", "find"]);
});

// Codex 14: typing again in the text panel keeps its way back.
test("typed text twice, then ..: back to the menu, not the text panel itself", { skip: !REX }, () => {
  const r = work("picks=text:zzqx-nothing,text:zzqy-nothing,text:..");
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.deepEqual(r.out.views.map((v) => v.view), ["menu", "text", "text", "menu"]);
});

// Fake claude and codex (never the real ones): they log what they were given.
test("Ask and Start: the right flags, the listing and the redacted screen; Ask writes its answer", { skip: !REX }, async () => {
  const L = (n) => join(w.d, `${n}.log`);
  const sleep = (ms) => new Promise((res) => setTimeout(res, ms));
  const until = async (f) => { for (let i = 0; i < 40 && !f(); i++) await sleep(250); };
  fake(w.d, "claude", `echo "ARGS $@" >> "${L("claude")}"; case " $* " in *" -p "*) cat >> "${L("claude")}.in"; echo '{"type":"assistant","message":{"content":[{"type":"text","text":"Lint fails on line 42."}]}}'; echo '{"type":"result","result":"done"}';; esac; read x; exit 0`);
  fake(w.d, "codex", `echo "ARGS $@" >> "${L("codex")}"; case " $* " in *" exec "*) cat >> "${L("codex")}.in"; while [ $# -gt 0 ]; do [ "$1" = -o ] && echo "codex says hi" > "$2"; shift; done;; esac; read x; exit 0`);
  w.rex(["send", "-s", w.sid, "-b", w.block, "echo password=hunter2 and the plan\n"], { json: false });
  await until(() => w.rex(["capture", "-s", w.sid, "-b", w.block], { json: false }).stdout.includes("and the plan")); // this test's own until: polls up to 10 s
  const closePanes = () => {
    const view = JSON.parse(w.rex(["api", "call", "-s", w.sid, "session.view"], { json: false }).stdout);
    for (const b of view.windows.flatMap((x) => x.layers.flatMap((l) => l.blocks))) if (/^rex-mods-(view|agent)$/.test(b.label ?? "")) w.rex(["block", "close", "-s", w.sid, b.block_id]);
  };
  try {
    const r = work("picks=text:why does lint fail?,w:ask:claude");
    assert.equal(r.code, 0, r.stdout + r.stderr);
    assert.equal(r.out.acted[0].result.ok, true, JSON.stringify(r.out.acted));
    // A whole line: the fake's echo of a long argument list lands in more than one write, so wait for its newline.
    await until(() => log("claude.log").includes("--restricted") && log("claude.log").endsWith("\n") && log("claude.log.in").includes("</listing>"));
    // Only Ask calls claude: look at its own line.
    const only = (t, needle) => t.split("\nARGS ").map((x) => "ARGS " + x.replace(/^ARGS /, "")).find((l) => l.includes(needle)) ?? "";
    const args = only(log("claude.log"), "--restricted");
    for (const f of ["-p", "--restricted", "--safe-mode", "--strict-mcp-config", "--permission-mode dontAsk", "--permission-prompts none", "--no-session-persistence", "stream-json"]) assert.ok(args.includes(f), `${f} in ${args}`);
    const stdin = log("claude.log.in");
    assert.ok(stdin.includes("why does lint fail?"), stdin.slice(0, 80));
    assert.ok(stdin.includes("<listing>") && stdin.includes("menu:worktrees"), "the listing is sent");
    // The screen is off by default (safety.test.mjs has it switched on and redacted).
    assert.ok(!stdin.includes("hunter2") && !stdin.includes("<screen>"), "the screen stays home");
    const answers = join(w.env.REX_MODS_CACHE, "work", "claude", "answers");
    await until(() => existsSync(answers) && readdirSync(answers).length > 0);
    const md = readFileSync(join(answers, readdirSync(answers)[0]), "utf8");
    assert.ok(md.includes("Lint fails on line 42.") && md.includes("read-only"), md);
    // Start: the user's own settings (no permission flags), the text last.
    rmSync(L("claude"), { force: true });
    const st = work("picks=text:fix the lint failure,w:start:claude");
    assert.equal(st.code, 0, st.stdout + st.stderr);
    await until(() => log("claude.log").includes("--append-system-prompt") && log("claude.log").endsWith("\n"));
    const sargs = only(log("claude.log"), "--append-system-prompt").trim();
    assert.ok(sargs.includes("--name ⌘E · MOSS-438") && sargs.includes("--append-system-prompt") && sargs.trim().endsWith("-- fix the lint failure"), sargs.slice(0, 300) + "…" + sargs.slice(-80));
    assert.ok(!/--permission-mode|--tools|--model/.test(sargs));
    // Codex Ask: read-only exec, the answer from its -o file.
    const cx = work("picks=text:why does lint fail?,w:ask:codex");
    assert.equal(cx.code, 0, cx.stdout + cx.stderr);
    await until(() => existsSync(L("codex")));
    assert.match(log("codex.log"), /exec --sandbox read-only --ephemeral -C \S+ --color never -o \S+ -/);
  } finally { closePanes(); }
});

test("Do: Claude picks, the person confirms, a pane opens; a bad pick opens nothing", { skip: !REX }, () => {
  const tree = w.wts["MOSS-438"];
  const panes = () => JSON.parse(w.rex(["api", "call", "-s", w.sid, "session.view"], { json: false }).stdout).windows.flatMap((x) => x.layers.flatMap((l) => l.blocks)).length;
  const reply = (o) => fake(w.d, "claude", `cat > /dev/null; echo '${JSON.stringify({ type: "result", structured_output: o })}'`);
  const before = panes();
  reply({ rex: "split", direction: "below", cwd: tree, command: "echo from-do", why: "a pane to run it" });
  const r = work("picks=text:open a pane running echo from-do,w:do");
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.equal(r.out.acted.length, 2, JSON.stringify(r.out.acted));
  assert.equal(r.out.acted[1].id, "do:split");
  assert.equal(r.out.acted[1].result.ok, true, JSON.stringify(r.out.acted[1]));
  assert.equal(panes(), before + 1);
  // A declined confirm runs nothing.
  const c = work("picks=text:open a pane running echo from-do,w:do", "confirm=no");
  assert.ok(c.out.cancelled, JSON.stringify(c.out));
  assert.equal(panes(), before + 1);
  // A folder that isn't this repo's, and an unlisted row: nothing happens.
  reply({ rex: "split", cwd: "/etc", why: "x" });
  const bad = work("picks=text:open a pane in etc,w:do");
  assert.equal(bad.out.acted.length, 1, JSON.stringify(bad.out.acted));
  assert.equal(panes(), before + 1);
  reply({ id: "pr:evil/repo#1", why: "x" });
  assert.equal(work("picks=text:open the evil pr,w:do").out.acted.length, 1);
  assert.equal(panes(), before + 1);
});

test("the five Rex actions: tab, session, focus, zoom, and a refused folder", { skip: !REX }, () => {
  const tree = w.wts["MOSS-438"];
  const view = () => JSON.parse(w.rex(["api", "call", "-s", w.sid, "session.view"], { json: false }).stdout);
  const win = view().windows.find((x) => x.layers.some((l) => l.blocks.some((b) => b.block_id === w.block)));
  const target = { session_id: w.sid, window_id: win.window_id, block_id: w.block, path: tree, branch: "MOSS-438", label: "MOSS-438" };
  const go = (type, extra) => act({ v: 1, id: "do:" + type, action: { type, mutates: true, target, ...extra }, client: {} });
  const tabs = () => view().windows.length;
  const n = tabs();
  const t = go("rex_tab", { cwd: tree, label: "from-do", command: "echo hi" });
  assert.equal(t.out.ok, true, JSON.stringify(t.out));
  assert.equal(tabs(), n + 1);
  const f = go("rex_focus", { session_id: w.sid, window_id: win.window_id });
  assert.equal(f.out.ok, true, JSON.stringify(f.out));
  const z = go("rex_zoom", {});
  assert.equal(z.out.ok, true, JSON.stringify(z.out));
  go("rex_zoom", {});
  const s = go("rex_session", { cwd: tree, name: "scratch-from-do" });
  assert.equal(s.out.ok, true, JSON.stringify(s.out));
  // Refused: a folder that isn't a worktree top; a command with a secret; a bad session name.
  for (const [ty, extra] of [["rex_tab", { cwd: "/etc" }], ["rex_tab", { cwd: tree, command: "echo ghp_abcdefghijklmnopqrstuvwxyz0123456789" }], ["rex_session", { cwd: tree, name: "a/b" }], ["rex_split", { cwd: join(tree, "src") }]]) {
    const r = go(ty, extra);
    assert.equal(r.out.ok, false, ty + JSON.stringify(r.out));
  }
  assert.equal(tabs(), n + 1, "nothing else opened");
  // Rex resolves a name the way the Lua asks: by prefix, with the caller's context.
  const c = JSON.parse(w.rex(["api", "call", "-s", w.sid, "target.complete", JSON.stringify({ kinds: ["window", "session"], prefix: "MOSS-44", context: { block_id: w.block } })], { json: false }).stdout);
  assert.deepEqual(c.completions.map((x) => x.target.label), ["MOSS-441"]);
});

test("work now reads no Claude transcript or session file and never starts claude", { skip: !REX }, () => {
  // Two accounts' folders with the files Agents… used to scan (a big transcript with a title, a
  // subagent, a live session in the registry) and the ones Usage… used to read (the usage and spend
  // caches, a Codex sessions folder). None of it may be opened, so none of it shows.
  const marker = "SESSION-MARKER-7f3a9c";
  const accts = [join(w.env.HOME, ".claude"), join(w.env.HOME, ".claude2")];
  const calls = join(w.d, "claude-calls.log");
  rmSync(calls, { force: true });
  fake(w.d, "claude", `echo "\$@" >> "${calls}"; cat > /dev/null; exit 0`);
  // Slow sources answer from their last cache after 200 ms: both runs wait for fresh ones.
  nowEnv.WORK_DEADLINE_MS = "8000";
  now("menu:pr");
  const before = now("menu:pr");
  const codex = join(w.env.HOME, ".codex", "sessions");
  const caches = accts.flatMap((a) => [join(a, ".usage-endpoint-cache.json"), join(a, ".spend-cache.tsv")]);
  const folders = () => [...accts.flatMap((a) => [join(a, "projects"), join(a, "sessions")]), codex, ...caches];
  for (const a of accts) {
    const proj = join(a, "projects", "-demo-MOSS-438");
    mkdirSync(join(proj, "s1", "subagents"), { recursive: true });
    mkdirSync(join(a, "sessions"), { recursive: true });
    writeFileSync(join(proj, "s1.jsonl"), "x".repeat(16 * 1024 * 1024) + "\n" + JSON.stringify({ type: "ai-title", aiTitle: marker }) + "\n");
    writeFileSync(join(proj, "s1", "subagents", "agent-a1.meta.json"), JSON.stringify({ description: marker }));
    writeFileSync(join(proj, "s1", "subagents", "agent-a1.jsonl"), JSON.stringify({ type: "assistant", message: { content: [{ type: "text", text: marker }] } }) + "\n");
    writeFileSync(join(a, "sessions", "1.json"), JSON.stringify({ sessionId: "s1", pid: process.pid, cwd: w.wts["MOSS-438"], status: "busy", name: marker }));
  }
  for (const a of accts) {
    writeFileSync(join(a, ".usage-endpoint-cache.json"), JSON.stringify({ plan: marker, five_hour: { utilization: 99, resets_at: "2026-12-11T18:00:00Z" }, seven_day: { utilization: 99, resets_at: "2026-12-14T00:00:00Z" } }));
    writeFileSync(join(a, ".spend-cache.tsv"), `2026-12-11\t12.5\t${marker}\n`);
  }
  mkdirSync(join(codex, "2026", "12", "11"), { recursive: true });
  writeFileSync(join(codex, "2026", "12", "11", "rollout-1.jsonl"), JSON.stringify({ type: "event_msg", payload: { type: "token_count", note: marker, rate_limits: { primary: { used_percent: 99, window_minutes: 300 } } } }) + "\n");
  const withFiles = now("menu:pr");
  for (const f of folders()) rmSync(f, { recursive: true, force: true });
  delete nowEnv.WORK_DEADLINE_MS;
  const text = JSON.stringify(withFiles);
  assert.ok(!text.includes(marker), "something read a transcript or the session registry");
  assert.ok(!withFiles.rows["menu:usage"] && !withFiles.views.usage && !withFiles.usage && !Object.keys(withFiles.rows).some((id) => id.startsWith("usage:")), "a Usage… view or row is back");
  assert.ok(!withFiles.rows["menu:agents"] && !withFiles.views.agents && !Object.keys(withFiles.rows).some((id) => id.startsWith("ag:") || id.startsWith("claude:")), "an Agents… or Claude… row is back");
  assert.deepEqual(withFiles.views, before.views, "the answer changed with the transcripts there");
  assert.deepEqual(Object.keys(withFiles.rows).sort(), Object.keys(before.rows).sort());
  assert.ok(!existsSync(calls), "work now started claude: " + log("claude-calls.log"));
  // And the caches a background call used to leave aren't made.
  const cache = join(w.env.REX_MODS_CACHE, "work", "claude");
  assert.ok(!existsSync(cache) || !readdirSync(cache).some((f) => /^ideas-/.test(f)), "an ideas cache or lock");
});

test("a markdown plan: View, through Files…'s opener when leaf isn't installed", { skip: !REX }, () => {
  rmSync(join(w.d, "open.log"), { force: true });
  const plan = join(w.wts["MOSS-438"], "docs", "plans", "card-form-validation.md");
  const r = work(`picks=menu:files,md:${plan}`);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.ok(log("open.log").includes(`open ${plan}`), log("open.log"));
});

test("Failing run: ↩ opens the log in one labelled pane that the next log replaces", { skip: !REX }, () => {
  const real = spawnSync("sh", ["-c", "command -v gh"], { env: w.env, encoding: "utf8" }).stdout.trim();
  const dir = join(w.d, "loggh");
  mkdirSync(dir, { recursive: true });
  const raw = ["lint\tSet up job\t2026-12-11T09:14:00.1Z runner", "lint\tRun pnpm lint\t2026-12-11T09:14:02.1Z > pnpm eslint .", "lint\tRun pnpm lint\t2026-12-11T09:14:03.0Z src/checkout/validate.ts:18:12  error  Unexpected any"].join("\n");
  writeFileSync(join(dir, "gh"), `#!/bin/sh
case "$1 $2" in
  "run view") case " $* " in
    *" --log-failed "*) cat <<'EOF'
${raw}
EOF
    ;;
    *) echo '{"status":"completed","conclusion":"failure","updatedAt":"2026-12-11T09:14:00Z","url":"https://github.com/acme/storefront/actions/runs/7781"}';;
  esac; exit 0;;
esac
exec "${real}" "$@"
`, { mode: 0o755 });
  const env = { PATH: `${dir}:${w.env.PATH}` };
  const a = now("run:acme/storefront#912:lint");
  const row = a.rows["run:acme/storefront#912:lint"];
  assert.equal(row.action.type, "log_failed");
  assert.deepEqual([row.action.run, row.action.job, row.action.repo], ["7781", "90210", "acme/storefront"]);
  assert.equal(a.rows["checks:acme/storefront#912"].action.type, "open_url", "the browser stays on Checks");
  // The program, read once when it isn't a terminal.
  const once = spawnSync(binOf("work", "work"), ["log", "7781", "--job", "90210", "--repo", "acme/storefront", "--name", "lint", "--pr", "912"], { env: { ...w.env, ...env }, encoding: "utf8" });
  assert.match(once.stdout, /^lint ✕  #912 · run 7781/);
  assert.match(once.stdout, /▸ Run pnpm lint/);
  assert.match(once.stdout, /error  Unexpected any/);
  assert.doesNotMatch(once.stdout, /runner/, "setup is folded");
  // ↩: a pane labelled rex-mods-log; the second log replaces it.
  const logs = () => JSON.parse(w.rex(["api", "call", "-s", w.sid, "session.view"], { json: false }).stdout).windows.flatMap((x) => x.layers.flatMap((l) => l.blocks)).filter((b) => b.label === "rex-mods-log");
  const open = (action) => act({ v: 1, id: "run", action, client: {} }, env);
  const first = open(row.action);
  assert.equal(first.out.ok, true, JSON.stringify(first.out));
  assert.equal(logs().length, 1);
  const second = open({ ...a.rows["run:acme/storefront#912:typecheck"].action });
  assert.equal(second.out.ok, true, JSON.stringify(second.out));
  assert.equal(logs().length, 1, "replaced, not stacked");
  // A tampered row (a path in the repo, letters in the run id) opens nothing.
  const bad = open({ ...row.action, run: "7781; rm -rf /" });
  assert.equal(bad.out.stale, true, JSON.stringify(bad.out));
  assert.equal(logs().length, 1);
  for (const b of logs()) w.rex(["block", "close", "-s", w.sid, b.block_id]);
});

test("The next step: a draft PR asks first, pushes, and opens one; sync refuses a dirty tree and never forces", { skip: !REX }, () => {
  const dir = join(w.d, "stepgh");
  mkdirSync(dir, { recursive: true });
  const log = join(dir, "gh.log");
  writeFileSync(join(dir, "gh"), `#!/bin/sh
echo "$*" >> ${log}
case "$1 $2" in
  "pr list") echo '[]'; exit 0;;
  "pr create") echo "https://github.com/acme/storefront/pull/920"; exit 0;;
esac
exit 1
`, { mode: 0o755 });
  const env = { PATH: `${dir}:${w.env.PATH}` };
  const path = w.wts["MOSS-445"];
  const target = now().target;
  const base = {
    target, type: "pr_create", mutates: true, two_step: true, repo_root: w.root, path, label: "MOSS-445", branch: "MOSS-445", base: "flight/checkout-redesign",
    slug: "acme/storefront", title: "MOSS-445 Address lookup", issue_url: "https://linear.app/acme/issue/MOSS-445/address-lookup",
  };
  const origin = join(w.d, "origin.git");
  const head = () => spawnSync("git", ["--git-dir", origin, "rev-parse", "MOSS-445"], { encoding: "utf8" }).stdout.trim();
  const before = head();
  // The plan changes nothing, names the branch and base, and counts what it pushes.
  const plan = act({ v: 1, id: "x", action: { ...base, phase: "plan" }, client: {} }, env).out;
  assert.equal(plan.ok, true, JSON.stringify(plan));
  assert.match(plan.confirm.title, /draft PR/);
  assert.match(plan.confirm.item, /MOSS-445/);
  assert.match(plan.confirm.subtitle, /^into flight\/.*redesign · ↑2 to origin$/);
  assert.equal(head(), before, "the plan pushed nothing");
  assert.ok(!existsSync(log) || !/pr create/.test(readFileSync(log, "utf8")));
  // A stale token pushes nothing.
  const stale = act({ v: 1, id: "x", action: { ...base, phase: "run", token: "MOSS-445@99" }, client: {} }, env).out;
  assert.match(stale.notice ?? "", /changed since you looked/, JSON.stringify(stale));
  assert.equal(head(), before);
  // Run: push, then a draft PR, never anything else.
  const ran = act({ v: 1, id: "x", action: { ...base, phase: "run", token: plan.token }, client: {} }, env).out;
  assert.equal(ran.ok, true, JSON.stringify(ran));
  assert.match(ran.created, /pull\/920$/);
  assert.notEqual(head(), before, "the commits are on origin");
  const calls = readFileSync(log, "utf8");
  assert.match(calls, /pr create --draft --base flight\/checkout-redesign --head MOSS-445 -R acme\/storefront --title MOSS-445 Address lookup --body - /);
  assert.match(calls, /Issue: /);
  assert.doesNotMatch(calls, /--admin|--auto|--force|merge/);
  // Sync: this worktree has uncommitted files, so it stops and changes nothing.
  const sync = { target, type: "wt_sync", mutates: true, two_step: true, repo_root: w.root, path, label: "MOSS-445", base: "flight/checkout-redesign" };
  const s1 = act({ v: 1, id: "x", action: { ...sync, phase: "plan" }, client: {} }, env).out;
  assert.match(s1.notice ?? "", /uncommitted/, JSON.stringify(s1));
  // A name that could be a flag is not passed on.
  const bad = act({ v: 1, id: "x", action: { ...sync, label: "--force", phase: "plan" }, client: {} }, env).out;
  assert.equal(bad.ok, false, JSON.stringify(bad));
});

// A project in Issues…: a worktree with a tab is gone to, one without gets its tab,
// none is created (asked once, from origin's branch or new, never pushed).
test("Issues… projects: go to the tab, open it, or create the worktree — checked again, never pushed", { skip: !REX }, () => {
  const a = now("project:cart-polish");
  const issues = a.views.issues.rows;
  assert.deepEqual(issues.slice(0, 3), ["project:checkout-redesign", "project:loyalty-points", "project:cart-polish"]);
  assert.equal(a.rows["menu:issues"].detail.length <= 14, true);
  assert.equal(a.rows["project:checkout-redesign"].action.type, "wt_open");
  assert.equal(a.rows["project:loyalty-points"].action.type, "wt_open");
  assert.equal(a.rows["project:loyalty-points"].subtitle, "project · worktree, no tab · 1 issue");
  assert.equal(a.rows["start:MOSS-452"].subtitle, "to start · Cart polish");
  const create = a.rows["project:cart-polish"].action;
  assert.deepEqual([create.type, create.choice, create.tracks, create.confirm.always], ["wt_create", "flight/cart-polish", false, true]);
  assert.equal(create.confirm.subtitle, "new flight/cart-polish from origin/master");
  const folder = join(w.root, ".worktrees", "cart-polish");
  // origin has the branch now (said so by someone else): the row was made before it, so nothing is created.
  const stale = act({ v: 1, id: "p", action: { ...create, tracks: true }, client: {} });
  assert.equal(stale.out.stale, true, JSON.stringify(stale.out));
  assert.match(stale.out.error, /look again/);
  assert.equal(existsSync(folder), false);
  // The tab it was made for is checked first, as for every change.
  const moved = act({ v: 1, id: "p", action: { ...create, target: { ...create.target, block_id: "block:gone" } }, client: {} });
  assert.equal(moved.out.stale, true);
  assert.equal(existsSync(folder), false);
  const ok = act({ v: 1, id: "p", action: create, client: {} });
  assert.equal(ok.out.ok, true, JSON.stringify(ok.out));
  assert.equal(ok.out.created, true);
  assert.ok(existsSync(folder), "the worktree is there");
  assert.equal(spawnSync("git", ["-C", folder, "rev-parse", "--abbrev-ref", "HEAD"], { encoding: "utf8" }).stdout.trim(), "flight/cart-polish");
  assert.equal(spawnSync("git", ["-C", w.root, "ls-remote", "--heads", "origin", "flight/cart-polish"], { encoding: "utf8", env: w.env }).stdout.trim(), "", "never pushed");
  // Again: the worktree exists now, so it is opened, not created.
  const again = act({ v: 1, id: "p", action: create, client: {} });
  assert.equal(again.out.ok, true, JSON.stringify(again.out));
  assert.equal(again.out.created, false);
});

// Last: it removes a worktree of the demo world.
test("Clean up merged: a dry run names what would go; no removes nothing; yes removes only the merged, clean one", { skip: !REX }, () => {
  const merged = w.wts["MOSS-433"];
  assert.ok(merged && existsSync(merged), "the demo world has a merged worktree");
  const a = now("done:cleanup");
  assert.ok(a.rows["done:cleanup"], "Clean up merged is in Done…");
  assert.ok(a.views.done.rows.includes("done:cleanup"));
  assert.equal(a.rows["done:cleanup"].action.type, "wt_cleanup");
  const no = work("picks=menu:worktrees,menu:done,done:cleanup", "confirm=no");
  assert.equal(no.code, 0, no.stdout + no.stderr);
  assert.ok(no.out.cancelled, JSON.stringify(no.out));
  assert.ok(no.out.planned.confirm.item.includes("MOSS-433"), JSON.stringify(no.out.planned));
  assert.ok(existsSync(merged), "declined: nothing removed");
  const yes = work("picks=menu:worktrees,menu:done,done:cleanup", "confirm=yes");
  assert.equal(yes.code, 0, yes.stdout + yes.stderr);
  assert.equal(yes.out.acted[0].result.ok, true, JSON.stringify(yes.out.acted));
  assert.ok(!existsSync(merged), "the merged worktree is gone");
  for (const k of ["MOSS-438", "MOSS-441"]) assert.ok(existsSync(w.wts[k]), `${k} is untouched`);
});
