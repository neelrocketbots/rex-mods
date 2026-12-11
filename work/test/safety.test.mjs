// Round-3 fix, group 1: the changes ⌘E makes (remove, clean up, push, sync)
// act on exactly what was confirmed, checked again at run time, through
// `work act` as the palette calls it. A demo world of its own (it removes
// and rewrites worktrees); fake gh only.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { writeFileSync, existsSync, mkdirSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { build, cleanup } from "../../scripts/screenshots/world.mjs";
import { binOf, fake, until } from "../../shared/test/helpers.mjs";

const REX = spawnSync("sh", ["-c", "command -v rex"], { encoding: "utf8" }).status === 0;
let w;
const act = (action, env = {}, client = {}) => {
  const r = spawnSync(binOf("work", "work"), ["act"], { env: { ...w.env, ...env }, input: JSON.stringify({ v: 1, id: "x", action, client }), encoding: "utf8" });
  return { code: r.status, out: JSON.parse(r.stdout) };
};
const git = (args, cwd) => spawnSync("git", args, { cwd, env: w.env, encoding: "utf8" }).stdout.trim();
const sh = (cmd, cwd) => { const r = spawnSync("sh", ["-c", cmd], { cwd, env: w.env, encoding: "utf8" }); assert.equal(r.status, 0, cmd + r.stderr); return r.stdout; };
// The captured tab: the demo's MOSS-438 terminal (work act checks it first).
const target = (label = "MOSS-438") => {
  const view = JSON.parse(w.rex(["api", "call", "-s", w.sid, "session.view"], { json: false }).stdout);
  const win = label === "MOSS-438" ? view.windows.find((x) => x.layers.some((l) => l.blocks.some((b) => b.block_id === w.block))) : view.windows.find((x) => x.label === label);
  const block = label === "MOSS-438" ? w.block : win.layers[0].blocks[0].block_id;
  return { session_id: w.sid, window_id: win.window_id, block_id: block, path: w.wts[label], branch: label, label };
};
// gh for the steps: no PR yet, and a created one logs.
function stepGh() {
  const dir = join(w.d, "stepgh");
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "gh"), `#!/bin/sh
echo "$*" >> ${join(dir, "gh.log")}
case "$1 $2" in
  "pr list") echo '[]'; exit 0;;
  "pr create") echo "https://github.com/acme/storefront/pull/930"; exit 0;;
esac
exit 1
`, { mode: 0o755 });
  return { PATH: `${dir}:${w.env.PATH}` };
}

before(async () => {
  if (!REX) return;
  w = await build();
});
after(() => { if (w) { w.stop(); cleanup(w.d); } });

// Codex 2: a row names its worktree by the folder; the name it shows can be another worktree's folder.
test("remove: the row's folder, not its display name (MOSS-433 is another worktree's folder)", { skip: !REX }, () => {
  const other = join(w.root, ".worktrees", "summary-card");
  sh(`git worktree add -q -b feature/MOSS-433-card ${other} origin/master`, w.root);
  const row = { type: "wt_remove", mutates: true, two_step: true, repo_root: w.root, path: other, label: "MOSS-433", target: target() };
  const plan = act({ ...row, phase: "plan" }).out;
  assert.equal(plan.confirm, undefined, "summary-card isn't merged: nothing to confirm " + JSON.stringify(plan));
  assert.match(plan.notice ?? plan.error ?? "", /isn't merged/);
  // The merged MOSS-433's own token, sent with summary-card's row: nothing goes.
  const token = JSON.parse(spawnSync(binOf("worktree", "wt"), ["remove", "MOSS-433", "--repo", w.root, "--json"], { env: w.env, encoding: "utf8" }).stdout).plan.token;
  const ran = act({ ...row, phase: "run", token }).out;
  assert.notEqual(ran.removed?.[0], "MOSS-433", JSON.stringify(ran));
  assert.ok(existsSync(w.wts["MOSS-433"]), "MOSS-433 is still there");
  assert.ok(existsSync(other));
});

// Codex 10: the run step checks again; a token from a dirty or unmerged worktree's dry run removes nothing.
test("remove, run step: a token from a worktree with work in it removes nothing", { skip: !REX }, () => {
  const tree = w.wts["MOSS-438"]; // not merged; uncommitted files and an unpushed commit
  const wtDry = (p) => JSON.parse(spawnSync(binOf("worktree", "wt"), ["remove", p, "--repo", w.root, "--json"], { env: w.env, encoding: "utf8" }).stdout).plan.token;
  const r = act({ type: "wt_remove", mutates: true, two_step: true, repo_root: w.root, path: tree, label: "MOSS-438", target: target(), phase: "run", token: wtDry(tree) }).out;
  assert.notEqual(r.removed?.length, 1, JSON.stringify(r));
  assert.ok(existsSync(join(tree, "src", "checkout", "expiry.ts")), "its uncommitted file is still there");
  // Merged, but dirty since: its own dry-run token still removes nothing.
  const merged = w.wts["MOSS-433"];
  writeFileSync(join(merged, "wip.txt"), "x");
  try {
    const m = act({ type: "wt_remove", mutates: true, two_step: true, repo_root: w.root, path: merged, label: "MOSS-433", target: target(), phase: "run", token: wtDry(merged) }).out;
    assert.match(m.notice ?? "", /uncommitted/, JSON.stringify(m));
    assert.ok(existsSync(join(merged, "wip.txt")));
  } finally { sh("rm -f wip.txt", merged); }
  // Outside .worktrees/: refused before wt is asked.
  const o = act({ type: "wt_remove", mutates: true, two_step: true, repo_root: w.root, path: w.root, label: "storefront", target: target(), phase: "plan" }).out;
  assert.match(o.notice ?? "", /isn't in .*\.worktrees/, JSON.stringify(o));
});

// Codex 7: the push confirmed is the commit pushed; an amend since pushes nothing.
test("draft PR: an amended commit since the confirm pushes nothing", { skip: !REX }, () => {
  const env = stepGh();
  const path = w.wts["MOSS-445"];
  const row = { type: "pr_create", mutates: true, two_step: true, repo_root: w.root, path, label: "MOSS-445", branch: "MOSS-445", base: "flight/checkout-redesign",
    slug: "acme/storefront", title: "MOSS-445 Address autocomplete", target: target() };
  const plan = act({ ...row, phase: "plan" }, env).out;
  assert.equal(plan.ok, true, JSON.stringify(plan));
  const before = git(["--git-dir", join(w.d, "origin.git"), "rev-parse", "MOSS-445"]);
  sh("git commit -q --amend -m 'debounce, reworded'", path);
  const ran = act({ ...row, phase: "run", token: plan.token }, env).out;
  assert.match(ran.notice ?? "", /changed since you looked/, JSON.stringify(ran));
  assert.equal(git(["--git-dir", join(w.d, "origin.git"), "rev-parse", "MOSS-445"]), before, "nothing pushed");
  assert.ok(!existsSync(join(w.d, "stepgh", "gh.log")) || !/pr create/.test(readFileSync(join(w.d, "stepgh", "gh.log"), "utf8")));
});

// Audit 2: with no PR the draft goes into the branch's recorded base, and the phone's confirm shows it.
test("draft PR: into the recorded base (a flight branch), named on the phone's confirm", { skip: !REX }, () => {
  const path = w.wts["MOSS-445"];
  const t = target();
  const req = { v: 1, target: { ...t, cwd: path, label: "MOSS-445" }, client: {}, screen: "", tabs: [] };
  let a;
  for (let i = 0; i < 40; i++) {
    a = JSON.parse(spawnSync(binOf("work", "work"), ["now"], { env: { ...w.env, WORK_DEADLINE_MS: "8000" }, input: JSON.stringify(req), encoding: "utf8" }).stdout);
    if (a.rows?.["next:create"]) break;
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 250);
  }
  const row = a.rows["next:create"];
  assert.ok(row, Object.keys(a.rows).join(" "));
  assert.equal(row.action.base, "flight/checkout-redesign");
  const plan = act({ ...row.action, target: t, phase: "plan" }, stepGh(), { remote: true }).out;
  assert.equal(plan.ok, true, JSON.stringify(plan));
  assert.ok(plan.confirm.subtitle.length <= 30, plan.confirm.subtitle);
  assert.match(plan.confirm.subtitle, /^into flight\/.*redesign/, plan.confirm.subtitle);
  assert.equal(plan.confirm.item.split("MOSS-445").length, 2, "the label once: " + plan.confirm.item);
});

// Codex 2, 6, 7: sync merges the base that was confirmed, at the commit confirmed, into the row's folder.
test("sync: the confirmed base at the confirmed commit, into the row's folder", { skip: !REX }, () => {
  const path = w.wts["MOSS-441"];
  const seed = join(w.d, "seed");
  // master moves on twice: once before the confirm, once after it.
  sh("git checkout -q master && echo m1 > m1.txt && git add . && git commit -qm m1 && git push -q origin master", seed);
  const row = { type: "wt_sync", mutates: true, two_step: true, repo_root: w.root, path, label: "MOSS-438", base: "master", target: target("MOSS-441") };
  const plan = act({ ...row, phase: "plan" }).out;
  assert.equal(plan.ok, true, JSON.stringify(plan));
  assert.equal(plan.confirm.title, "Merge master into MOSS-438?");
  const pinned = git(["rev-parse", "origin/master"], path);
  sh("echo m2 > m2.txt && git add . && git commit -qm m2 && git push -q origin master", seed);
  sh("git fetch -q origin", w.root);
  const head438 = git(["rev-parse", "HEAD"], w.wts["MOSS-438"]);
  const ran = act({ ...row, phase: "run", token: plan.token }).out;
  assert.equal(ran.ok, true, JSON.stringify(ran));
  assert.equal(git(["rev-parse", "HEAD^2"], path), pinned, "the commit confirmed, not the newer one");
  assert.ok(existsSync(join(path, "m1.txt")) && !existsSync(join(path, "m2.txt")));
  assert.match(git(["log", "-1", "--format=%s"], path), /'origin\/master' into MOSS-441/, "master, not the recorded base");
  assert.equal(git(["rev-parse", "HEAD"], w.wts["MOSS-438"]), head438, "the worktree the row's name reads as is untouched");
  // A commit since the confirm: nothing is merged.
  sh("echo m3 > m3.txt && git add . && git commit -qm m3 && git push -q origin master", seed);
  const plan2 = act({ ...row, phase: "plan" }).out;
  sh("git commit -q --allow-empty -m local", path);
  const head = git(["rev-parse", "HEAD"], path);
  const stale = act({ ...row, phase: "run", token: plan2.token }).out;
  assert.match(stale.notice ?? "", /changed since you looked/, JSON.stringify(stale));
  assert.equal(git(["rev-parse", "HEAD"], path), head);
});

// ---- group 2: Run and Do ----------------------------------------------------

const sleep = (ms) => new Promise((res) => setTimeout(res, ms));
const blocks = () => JSON.parse(w.rex(["api", "call", "-s", w.sid, "session.view"], { json: false }).stdout).windows.flatMap((x) => x.layers.flatMap((l) => l.blocks));
const closeLabelled = (label) => { for (const b of blocks()) if (b.label === label) w.rex(["block", "close", "-s", w.sid, b.block_id]); };

// Codex 4: Run never adds to text already on the terminal's line.
test("Run: a fresh pane runs exactly the confirmed command; text already on the tab's line is never run", { skip: !REX }, async () => {
  const pre = join(w.d, "pre"), ran = join(w.d, "ran.txt");
  w.rex(["send", "-s", w.sid, "-b", w.block, `touch ${pre}`], { json: false }); // typed, not entered
  await until("the typed text on the screen", () => w.rex(["capture", "-s", w.sid, "-b", w.block], { json: false }).stdout.includes("pre"));
  try {
    const r = act({ type: "run_text", mutates: true, text: `touch ${ran}`, target: target() });
    assert.equal(r.out.ok, true, JSON.stringify(r.out));
    assert.match(r.out.notice, /new pane below MOSS-438/);
    for (let i = 0; i < 40 && !existsSync(ran); i++) await sleep(250);
    assert.ok(existsSync(ran), "the confirmed command ran");
    await sleep(500);
    assert.ok(!existsSync(`${pre}touch`), "the line's own text wasn't joined to it and run");
    assert.ok(blocks().some((b) => b.block_id === r.out.block_id && b.label === "rex-mods-run"), "in its own pane");
  } finally {
    w.rex(["send-key", "-s", w.sid, "-b", w.block, "ctrl+c"], { json: false });
    closeLabelled("rex-mods-run");
  }
});

// Codex 5: Run refuses unless Rex says, positively, that the terminal is at a shell.
test("Run: when Rex can't say the terminal is at a shell, nothing runs", { skip: !REX }, async () => {
  const dir = join(w.d, "rexwrap");
  mkdirSync(dir, { recursive: true });
  const n = blocks().length;
  for (const [name, how] of [["fails", "exit 1"], ["empty", "echo '{}'; exit 0"], ["noname", "echo '{\"foreground\":{\"pid\":1}}'; exit 0"]]) {
    const wrap = join(dir, name);
    // The tab check asks Rex first (answered truly); Run's own question gets this answer.
    const n = join(dir, `${name}.n`);
    writeFileSync(wrap, `#!/bin/sh\nfor a in "$@"; do if [ "$a" = process ]; then if [ -e "${n}" ]; then ${how}; fi; touch "${n}"; fi; done\nexec "${w.env.REX_BIN}" "$@"\n`, { mode: 0o755 });
    const marker = join(w.d, `run-${name}.txt`);
    const r = act({ type: "run_text", mutates: true, text: `touch ${marker}`, target: target() }, { REX_BIN: wrap });
    assert.equal(r.out.stale, true, name + JSON.stringify(r.out));
    assert.match(r.out.error, /nothing was run/);
    await sleep(500);
    assert.ok(!existsSync(marker), name);
  }
  assert.equal(blocks().length, n, "no pane opened");
});

// Audit 8: Do answers stale like every other row: Claude isn't asked about a tab that changed.
test("Do: a row whose tab changed is stale and Claude isn't called", { skip: !REX }, () => {
  const log = join(w.d, "claude-do.log");
  fake(w.d, "claude", `echo called >> "${log}"; cat > /dev/null; echo '{"type":"result","structured_output":{"none":true}}'`);
  const r = act({ type: "claude_do", text: "open a pane", target: { ...target(), block_id: "block:gone" }, listing: { rows: {}, views: {} }, screen: "" });
  assert.equal(r.out.stale, true, JSON.stringify(r.out));
  assert.ok(!existsSync(log), "claude wasn't called");
  const moved = act({ type: "claude_do", text: "open a pane", target: { ...target(), branch: "MOSS-999" }, listing: { rows: {}, views: {} }, screen: "" });
  assert.equal(moved.out.stale, true);
  assert.ok(!existsSync(log));
});

// Codex 11: a long Do command is confirmed whole, under where Do resolved it to run.
test("Do: a long command is confirmed whole, with the tab it runs in", { skip: !REX }, () => {
  const cmd = "echo this-command-is-longer-than-thirty-eight-characters";
  fake(w.d, "claude", `cat > /dev/null; echo '${JSON.stringify({ type: "result", structured_output: { rex: "split", direction: "below", in: "MOSS-441", cwd: w.wts["MOSS-441"], command: cmd, why: "x" } })}'`);
  const n = blocks().length;
  const r = w.rex(["do", "work_open", "-s", w.sid, "-b", w.block, "picks=text:open a pane in MOSS-441 running the echo,w:do", "confirm=yes"]);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  const asked = r.out.asked ?? [];
  assert.equal(asked.length, 1, JSON.stringify(r.out));
  assert.match(asked[0].title, /of MOSS-441, in MOSS-441/, asked[0].title);
  assert.equal(asked[0].value, cmd);
  assert.equal(blocks().length, n + 1);
  const no = w.rex(["do", "work_open", "-s", w.sid, "-b", w.block, "picks=text:open a pane in MOSS-441 running the echo,w:do", "confirm=no"]);
  assert.ok(no.out.cancelled, JSON.stringify(no.out));
  assert.equal(blocks().length, n + 1, "no is no");
});

// ---- group 3: what reaches a model ------------------------------------------

const SECRET_SCREEN = [
  "$ curl -H 'Authorization: Bearer abc.def.ghi' https://api.test/me",
  "see https://status.example.test/callback?token=hunter2secret",
  "AWS=AKIAABCDEFGHIJKLMNOP",
  "-----BEGIN OPENSSH PRIVATE KEY-----",
  "MIIEvQshortbody",
  "-----END OPENSSH PRIVATE KEY-----",
  "plain tail line",
].join("\n");
const nowFor = (screen, env = {}) => {
  const t = target();
  const req = { v: 1, target: { ...t, cwd: t.path }, client: {}, screen, tabs: [] };
  const r = spawnSync(binOf("work", "work"), ["now"], { env: { ...w.env, WORK_DEADLINE_MS: "8000", ...env }, input: JSON.stringify(req), encoding: "utf8" });
  return JSON.parse(r.stdout);
};
// The world's own settings, with these on top (`{}`: as the world made them).
let baseConfig;
const config = (c) => {
  const f = join(w.env.REX_MODS_HOME, "config.json");
  baseConfig ??= existsSync(f) ? JSON.parse(readFileSync(f, "utf8")) : {};
  writeFileSync(f, JSON.stringify({ ...baseConfig, ...c }));
};
// Ask through work act; -> what the fake claude got on stdin.
async function askStdin(listing, screen) {
  const got = join(w.d, `ask-in-${Date.now()}.txt`);
  fake(w.d, "claude", `cat > "${got}"; echo '{"type":"result","result":"done"}'; exit 0`);
  const r = act({ type: "claude_ask", text: "why?", target: target(), listing, screen });
  assert.equal(r.out.ok, true, JSON.stringify(r.out));
  for (let i = 0; i < 60 && !existsSync(got); i++) await sleep(250);
  closeLabelled("rex-mods-view");
  return readFileSync(got, "utf8");
}
const screenLink = (a) => Object.entries(a.rows).find(([id, r]) => id.startsWith("link:screen-") && /status\.example\.test/.test(r.action?.url ?? ""));

// Codex 8, 9 and audit 4: off by default, the screen and the rows made from it stay home.
test("Ask: by default neither the screen nor the rows made from it reach the model", { skip: !REX }, async () => {
  config({});
  const a = nowFor(SECRET_SCREEN);
  const link = screenLink(a);
  assert.ok(link, "the screen's URL is a Links… row " + Object.keys(a.rows).join());
  assert.equal(link[1].volatile, true, "and it is marked as made from the screen");
  const copy = Object.entries(a.rows).find(([id, r]) => id.startsWith("copy:") && r.action?.url === link[1].action.url);
  assert.equal(copy?.[1].volatile, true, "its Copy… row too");
  const got = await askStdin(a, SECRET_SCREEN);
  assert.ok(got.includes("<listing>"), got.slice(0, 200));
  assert.ok(!got.includes("<screen>"), "no screen");
  for (const s of ["status.example.test", "hunter2secret", "plain tail line"]) assert.ok(!got.includes(s), s);
});

test("Ask with send_screen on: key blocks, NAME=AKIA… and Authorization values never leave", { skip: !REX }, async () => {
  config({ claude: { send_screen: true } });
  try {
    const a = nowFor(SECRET_SCREEN);
    const got = await askStdin(a, SECRET_SCREEN);
    assert.ok(got.includes("<screen>") && got.includes("plain tail line"), got);
    assert.ok(got.includes("status.example.test"), "the row goes with the screen");
    for (const s of ["hunter2secret", "AKIAABCDEFGHIJKLMNOP", "MIIEvQ", "OPENSSH", "abc.def.ghi"]) assert.ok(!got.includes(s), `${s} reached the model`);
  } finally { config({}); }
});

// ---- group 4: wrong in practice -----------------------------------------------

const wtBin = (args) => spawnSync(binOf("worktree", "wt"), args, { cwd: w.root, env: w.env, encoding: "utf8", timeout: 60_000 });

// Audit 1: the cached PR is gh's own, with reviewDecision.
test("Needs you…: changes requested on #915 is asked, read from gh's reviewDecision", { skip: !REX }, () => {
  const f = join(w.d, "prs.json");
  const orig = readFileSync(f, "utf8");
  const prs = JSON.parse(orig);
  prs.find((p) => p.number === 915).reviewDecision = "CHANGES_REQUESTED";
  writeFileSync(f, JSON.stringify(prs));
  try {
    for (let i = 0; i < 2; i++) wtBin(["refresh", "--repo", w.root, "--json"]);
    const sg = JSON.parse(wtBin(["suggest", "--repo", w.root, "--json"]).stdout);
    const items = (sg.groups ?? [sg]).flatMap((g) => g.items ?? []);
    const it = items.find((x) => x.pr?.number === 915);
    assert.equal(it?.pr?.decision, "CHANGES_REQUESTED", JSON.stringify(it));
    const view = JSON.parse(w.rex(["api", "call", "-s", w.sid, "session.view"], { json: false }).stdout);
    const win = view.windows.find((x) => x.layers.some((l) => l.blocks.some((b) => b.block_id === w.block)));
    const req = { v: 1, target: { session_id: w.sid, window_id: win.window_id, block_id: w.block, cwd: w.env.HOME }, client: {}, screen: "", tabs: [] };
    const a = JSON.parse(spawnSync(binOf("work", "work"), ["now"], { env: { ...w.env, WORK_DEADLINE_MS: "8000" }, input: JSON.stringify(req), encoding: "utf8" }).stdout);
    const asked = Object.entries(a.rows).find(([id]) => id.startsWith("need:") && id.endsWith("MOSS-441"));
    assert.ok(asked, "MOSS-441 needs you " + Object.keys(a.rows).filter((k) => k.startsWith("need:")).join());
    assert.equal(asked[1].detail, "asked");
    assert.match(asked[1].subtitle, /changes requested/);
  } finally {
    writeFileSync(f, orig);
    wtBin(["refresh", "--repo", w.root, "--json"]);
  }
});

// Audit 3: a conflict is the spec's notice; nothing changed, and no flag ⌘E can't pass.
test("sync: a conflict undoes the merge and says so, without --keep-conflicts advice", { skip: !REX }, () => {
  const wt441 = w.wts["MOSS-441"];
  sh("printf 'ours\\n' > conflict.txt && git add conflict.txt && git commit -qm ours && git push -q origin HEAD", wt441);
  const c = join(w.d, "clone-conflict");
  sh(`git clone -q ${join(w.d, "origin.git")} ${c} && cd ${c} && git checkout -q flight/checkout-redesign && printf 'theirs\\n' > conflict.txt && git add conflict.txt && git commit -qm theirs && git push -q origin flight/checkout-redesign`, w.d);
  const row = { type: "wt_sync", mutates: true, two_step: true, repo_root: w.root, path: wt441, label: "MOSS-441", branch: "MOSS-441", base: "flight/checkout-redesign", target: target("MOSS-441") };
  const plan = act({ ...row, phase: "plan" }).out;
  assert.ok(plan.token, JSON.stringify(plan));
  const head = git(["rev-parse", "HEAD"], wt441);
  const ran = act({ ...row, phase: "run", token: plan.token });
  assert.equal(ran.code, 0, JSON.stringify(ran.out));
  assert.equal(ran.out.notice, "1 file conflicts with flight/checkout-redesign · nothing changed · resolve in MOSS-441");
  assert.ok(!JSON.stringify(ran.out).includes("keep-conflicts"));
  assert.equal(git(["rev-parse", "HEAD"], wt441), head);
  assert.equal(git(["status", "--porcelain"], wt441), "");
});

// Codex 15: the deadline still stops a model that runs on, and a quick one isn't waited for.
test("Ask's pane: the deadline stops a model that runs on; a quick answer isn't held to it", { skip: !REX }, () => {
  const bin = join(w.d, "pane-bin");
  mkdirSync(bin, { recursive: true });
  const job = (name, script, seconds) => {
    writeFileSync(join(bin, name), `#!/bin/sh\n${script}\n`, { mode: 0o755 });
    const f = join(w.d, `job-${name}.json`);
    writeFileSync(f, JSON.stringify({ who: "claude", argv: [join(bin, name)], stdin: "q", answer: join(w.d, `answer-${name}.md`), path: w.d, seconds, sent: "test" }));
    const t0 = Date.now();
    const r = spawnSync(binOf("work", "work"), ["pane", f], { env: { ...w.env, PATH: "/usr/bin:/bin" }, input: "\n", encoding: "utf8", timeout: 30_000 });
    return { ms: Date.now() - t0, r, answer: readFileSync(join(w.d, `answer-${name}.md`), "utf8") };
  };
  const slow = job("slow", "cat > /dev/null; exec sleep 30", 1);
  assert.ok(slow.ms < 10_000, `${slow.ms} ms`);
  assert.match(slow.answer, /within 1 s/);
  const quick = job("quick", `cat > /dev/null; echo '{"type":"result","result":"fine"}'`, 30);
  assert.ok(quick.ms < 10_000, `held ${quick.ms} ms`);
  assert.match(quick.answer, /^fine/);
});

// ---- group 7: the program's environment is the pane's -------------------------

test("Do: the listing goes to Claude, the screen and its secrets stay home, and work sets no account", { skip: !REX }, () => {
  const log = join(w.d, "do-claude.log");
  rmSync(log, { force: true });
  fake(w.d, "claude", `echo "DIR=$CLAUDE_CONFIG_DIR" >> "${log}"; cat >> "${log}"; echo '{"type":"result","structured_output":{"id":"none","why":"x"}}'; exit 0`);
  const r = act({ type: "claude_do", text: "open a pane", target: target(), listing: nowFor(SECRET_SCREEN), screen: SECRET_SCREEN }, { CLAUDE_CONFIG_DIR: "/inherited/as-is" });
  assert.equal(r.out.ok, true, JSON.stringify(r.out));
  const sent = readFileSync(log, "utf8");
  assert.ok(sent.startsWith("DIR=/inherited/as-is\n"), sent.slice(0, 120));
  assert.ok(sent.includes("<listing>") && !sent.includes("<screen>"));
  for (const s of ["status.example.test", "hunter2secret", "AKIAABCD"]) assert.ok(!sent.includes(s), s);
});
