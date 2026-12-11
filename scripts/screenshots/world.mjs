// The demo world the screenshots are taken in: a throwaway repo
// acme/storefront (its origin a local bare repo) with a few worktrees, fake
// gh and Linear answers, and a Rex server of its own on a temporary socket,
// with every rex-mods unit loaded. Nothing in it is real work.
import { writeFileSync, mkdirSync, readFileSync, rmSync, existsSync } from "node:fs";
import { join, dirname } from "node:path";
import { spawn, spawnSync } from "node:child_process";
import { createServer } from "node:net";
import { fileURLToPath } from "node:url";
import { tmp, fake, isolatedEnv, sh, binOf, ROOT, until, shellReady } from "../../shared/test/helpers.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const GH = join(ROOT, "shared", "test", "fakes", "gh.mjs");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const DAY = 86_400_000;
const iso = (agoMs) => new Date(Date.now() - agoMs).toISOString();
const day = (aheadDays) => new Date(Date.now() + aheadDays * DAY).toISOString().slice(0, 10);

export const REPO = "acme/storefront";
const ME = "sam-demo";

// Checks: n of them, the first `failed` failing, the next `running` running.
function checks(n, { failed = 0, running = 0, run = 7781 } = {}) {
  return Array.from({ length: n }, (_, i) => {
    const name = ["lint", "typecheck", "unit (1/4)", "unit (2/4)", "unit (3/4)", "unit (4/4)", "e2e checkout", "e2e cart", "build", "bundle size",
      "storybook", "a11y", "licenses", "preview"][i] ?? `check ${i}`;
    const state = i < failed ? "FAILURE" : i < failed + running ? null : "SUCCESS";
    return { __typename: "CheckRun", name, status: state ? "COMPLETED" : "IN_PROGRESS", conclusion: state,
      startedAt: iso(20 * 60_000), completedAt: state ? iso(5 * 60_000) : "0001-01-01T00:00:00Z",
      detailsUrl: `https://github.com/${REPO}/actions/runs/${run}/job/${90210 + i}` };
  });
}

const issue = (id, title, { state = "In Progress", type = "started", color = "#f2c94c", project = null, mine = true, ago = DAY } = {}) => ({
  identifier: id, title, url: `https://linear.app/acme/issue/${id}/${title.toLowerCase().replace(/[^a-z0-9]+/g, "-")}`, priority: 2, priorityLabel: "High",
  dueDate: null, state: { name: state, type, color }, assignee: { displayName: "Sam" }, cycle: null,
  project: project ? { name: project.name, url: project.url, targetDate: project.targetDate, progress: project.progress, status: project.status } : null,
  updatedAt: iso(ago), team: { key: id.split("-")[0] }, mine });

// Builds the world; returns { d, env, root, wts, rex(), act(), label(), stop() }.
export async function build({ log = () => {} } = {}) {
  const which = spawnSync("sh", ["-c", "command -v rex"], { encoding: "utf8" });
  if (which.status !== 0) throw new Error("rex isn't installed: the screenshots run the palettes in a Rex server");
  const REX = which.stdout.trim();
  const d = tmp("rex-mods-shots-");
  const env = isolatedEnv(d, { FAKE_DIR: d, LINEAR_API_KEY: "demo-key", SHELL: "/bin/sh", PS1: "$ " });
  mkdirSync(env.HOME, { recursive: true });
  fake(d, "gh", `exec "${process.execPath}" "${GH}" "$@"`);
  fake(d, "curl", `exec "${process.execPath}" "${join(HERE, "linear.mjs")}" "$@"`);
  fake(d, "security", "exit 44");
  fake(d, "node", `exec "${process.execPath}" "$@"`);
  // Nothing opens or lands on a clipboard: macOS open, pbcopy and rex open only log.
  fake(d, "open", `echo "open $*" >> "${d}/open.log"`);
  fake(d, "pbcopy", `cat >> "${d}/clipboard.log"`);
  // The editor (Zed, the demo's setting) only logs too: the real one is on PATH's later folders.
  fake(d, "zed", `echo "zed $*" >> "${d}/open.log"`);
  const rexBin = fake(d, "rex-wrap", `if [ "$1" = open ] || [ "$3" = open ]; then echo "$@" >> "${d}/open.log"; exit 0; fi\nexec "${REX}" "$@"`);
  Object.assign(env, { REX_BIN: rexBin });
  writeFileSync(join(d, "user.txt"), ME);
  mkdirSync(env.REX_MODS_HOME, { recursive: true });
  writeFileSync(join(env.REX_MODS_HOME, "config.json"), JSON.stringify({
    linear: { workspace: "acme", githubOrgs: ["acme"], projectBranchPrefixes: ["flight/"] }, editor: "zed" }));

  // The repo: master, the flight branch, and the work on it.
  log("repo");
  const bare = join(d, "origin.git"), seed = join(d, "seed"), root = join(d, "storefront");
  const run = (cmd, cwd = d, extra = {}) => sh(cmd, cwd, { ...env, ...extra });
  const at = (agoMs) => ({ GIT_AUTHOR_DATE: iso(agoMs), GIT_COMMITTER_DATE: iso(agoMs) });
  const put = (dir, rel, text) => { mkdirSync(dirname(join(dir, rel)), { recursive: true }); writeFileSync(join(dir, rel), text); };
  const code = (n, what) => Array.from({ length: n }, (_, i) => `// ${what} ${i + 1}`).join("\n") + "\n";
  run(`git init -q --bare -b master ${bare} && git clone -q ${bare} ${seed} 2>/dev/null`);
  put(seed, "README.md", "# storefront\n");
  put(seed, "CONTRIBUTING.md", "# Contributing\n");
  put(seed, "src/checkout/CardForm.tsx", code(80, "card form"));
  put(seed, "src/checkout/validate.ts", code(40, "validate"));
  put(seed, "src/cart/Cart.tsx", code(30, "cart"));
  put(seed, ".gitignore", "node_modules\n.env*\n");
  run("git add . && git commit -qm init && git push -q origin master", seed, at(30 * DAY));
  put(seed, "docs/checkout-flow.md", "# Checkout flow\n");
  run("git add . && git commit -qm 'docs: checkout flow' && git push -q origin master", seed, at(12 * DAY));
  run("git checkout -qb flight/checkout-redesign", seed);
  put(seed, "docs/plans/checkout-redesign.md", "# Checkout redesign\n");
  run("git add . && git commit -qm 'flight: checkout redesign' && git push -q origin flight/checkout-redesign", seed, at(6 * DAY));
  const branch = (name, from, files, ago) => {
    run(`git checkout -qb ${name} ${from}`, seed);
    for (const [rel, text] of files) put(seed, rel, text);
    run(`git add . && git commit -qm '${name}' && git push -q origin ${name}`, seed, at(ago));
  };
  branch("MOSS-438", "flight/checkout-redesign", [["src/checkout/CardForm.test.tsx", code(60, "test")]], 2 * DAY);
  branch("MOSS-441", "flight/checkout-redesign", [["src/checkout/SavedCards.tsx", code(40, "saved cards")]], 3 * DAY);
  branch("MOSS-433", "flight/checkout-redesign", [["src/checkout/Summary.tsx", code(20, "summary")]], 8 * DAY);
  branch("MOSS-445", "flight/checkout-redesign", [["src/checkout/Address.tsx", code(20, "address")]], 1 * DAY);
  branch("flight/loyalty-points", "master", [["docs/plans/loyalty-points.md", "# Loyalty points\n"]], 4 * DAY);
  branch("deps/vite-6", "master", [["vite.config.ts", code(5, "vite")]], 1 * DAY);
  branch("maya/webhook-retry", "master", [["src/api/webhooks.ts", code(10, "webhooks")]], 1 * DAY);
  run(`git clone -q ${bare} ${root} 2>/dev/null`);
  run(`git config remote.origin.url https://github.com/${REPO}.git && git config url.${bare}.insteadOf https://github.com/${REPO}.git
    echo .worktrees/ >> .git/info/exclude`, root);

  // Worktrees, as wt create leaves them (folder per branch, base recorded).
  const wts = {};
  const add = (label, br, base) => {
    run(`git worktree add -q .worktrees/${label} -b ${br} origin/${br} 2>/dev/null && git config branch.${br}.herdrBase origin/${base}`, root);
    wts[label] = join(root, ".worktrees", label);
  };
  add("MOSS-438", "MOSS-438", "flight/checkout-redesign");
  add("MOSS-441", "MOSS-441", "flight/checkout-redesign");
  add("MOSS-445", "MOSS-445", "flight/checkout-redesign");
  add("MOSS-433", "MOSS-433", "flight/checkout-redesign");
  add("checkout-redesign", "flight/checkout-redesign", "master");
  add("loyalty-points", "flight/loyalty-points", "master");
  // MOSS-438: a commit not pushed yet, a plan and two files in progress.
  const w = wts["MOSS-438"];
  put(w, "src/checkout/validate.ts", code(44, "validate"));
  run("git commit -qam 'validate expiry'", w, at(40 * 60_000));
  put(w, "src/checkout/CardForm.tsx", code(84, "card form"));
  put(w, "src/checkout/expiry.ts", code(25, "expiry"));
  put(w, "docs/plans/card-form-validation.md", "# Card form validation\n");
  // MOSS-445: two commits to push, three files changed.
  const a = wts["MOSS-445"];
  put(a, "src/checkout/Address.tsx", code(30, "address"));
  run("git commit -qam 'lookup'", a, at(3 * 3_600_000));
  put(a, "src/checkout/Address.tsx", code(36, "address"));
  run("git commit -qam 'debounce'", a, at(3_600_000));
  put(a, "src/checkout/Address.tsx", code(40, "address"));
  put(a, "src/checkout/postcode.ts", code(10, "postcode"));
  put(a, "src/checkout/Address.test.tsx", code(10, "test"));

  // GitHub: open PRs, a merged one, a review request, a preview.
  const sha = (br) => run(`git rev-parse origin/${br}`, root).trim();
  const pr = (number, title, head, base, extra = {}) => ({ number, title, headRefName: head, baseRefName: base, isDraft: false, isCrossRepository: false,
    author: { login: ME }, url: `https://github.com/${REPO}/pull/${number}`, headRefOid: sha(head) || "0", createdAt: iso(2 * DAY), ...extra });
  writeFileSync(join(d, "prs.json"), JSON.stringify([
    pr(904, "Checkout redesign", "flight/checkout-redesign", "master", { isDraft: true, statusCheckRollup: checks(14, { running: 8, run: 7770 }), createdAt: iso(6 * DAY) }),
    pr(912, "Card form validation", "MOSS-438", "flight/checkout-redesign", { statusCheckRollup: checks(14, { failed: 2 }) }),
    pr(915, "Saved cards list", "MOSS-441", "flight/checkout-redesign", { reviewDecision: "APPROVED", statusCheckRollup: checks(14, { run: 7790 }), createdAt: iso(3 * DAY) }),
    pr(919, "Bump Vite to 6", "deps/vite-6", "master", { statusCheckRollup: checks(14, { run: 7795 }), createdAt: iso(DAY) }),
    pr(920, "Retry webhooks on 5xx", "maya/webhook-retry", "master", { author: { login: "maya-k" }, statusCheckRollup: checks(14, { run: 7799 }), createdAt: iso(5 * 3_600_000) }),
  ]));
  writeFileSync(join(d, "merged.json"), JSON.stringify({ "MOSS-433": sha("MOSS-433") }));
  writeFileSync(join(d, "review.json"), JSON.stringify([920]));
  writeFileSync(join(d, "search.json"), "[]");
  writeFileSync(join(d, "deployments.json"), JSON.stringify({ [sha("MOSS-438")]: [{ id: 501, environment: "Preview", url: "https://storefront-moss-438.preview.example.dev" }] }));

  // Linear: the projects, your issues and a finished one.
  const checkout = { name: "Checkout redesign", url: "https://linear.app/acme/project/checkout-redesign-5f2a9c1e7b3d", slugId: "5f2a9c1e7b3d", progress: 0.42,
    targetDate: day(9), lead: { displayName: "Sam" }, status: { name: "In Progress", type: "started", color: "#f2c94c" } };
  const cart = { name: "Cart polish", url: "https://linear.app/acme/project/cart-polish-9a8b7c6d5e4f", slugId: "9a8b7c6d5e4f", progress: 0.1,
    targetDate: day(30), lead: null, status: { name: "Planned", type: "planned", color: "#bec2c8" } };
  const loyalty = { name: "Loyalty points", url: "https://linear.app/acme/project/loyalty-points-3c4d5e6f7a8b", slugId: "3c4d5e6f7a8b", progress: 0.18,
    targetDate: day(40), lead: null, status: { name: "In Progress", type: "started", color: "#f2c94c" } };
  writeFileSync(join(d, "linear.json"), JSON.stringify({ teams: ["MOSS", "API", "KITE"], projects: [checkout, cart, loyalty], issues: [
    issue("MOSS-438", "Card form validation", { project: checkout, ago: 3_600_000 }),
    issue("MOSS-441", "Saved cards list", { state: "In Review", project: checkout, ago: 5 * 3_600_000 }),
    issue("MOSS-445", "Address autocomplete", { project: checkout, ago: 2 * 3_600_000 }),
    issue("MOSS-433", "Order summary", { state: "Done", type: "completed", color: "#5e6ad2", project: checkout, mine: false }),
    issue("MOSS-450", "Promo code field", { state: "Todo", type: "unstarted", color: "#bec2c8", project: checkout, ago: 2 * DAY }),
    issue("MOSS-452", "Empty cart state", { state: "Todo", type: "unstarted", color: "#bec2c8", project: cart, ago: 3 * DAY }),
    issue("KITE-47", "Points preview", { state: "Todo", type: "unstarted", color: "#bec2c8", project: loyalty, ago: 4 * DAY }),
  ] }));

  // A Rex server of our own, every unit loaded. rex.ui.pick is replaced:
  // it writes what the palette would show to picks.jsonl and answers from
  // answers.txt (one id per line; none left: cancel).
  log("rex server");
  const sock = `unix://${d}/s.sock`;
  Object.assign(env, { REX_SERVER: sock });
  const pathsFile = join(d, "paths.lua");
  writeFileSync(pathsFile, `return { wt = ${JSON.stringify(binOf("worktree", "wt"))}, ql = ${JSON.stringify(binOf("quick-links", "ql"))},
  rxo = ${JSON.stringify(binOf("open", "rxo"))}, work = ${JSON.stringify(binOf("work", "work"))}, root = ${JSON.stringify(ROOT)}, rex = ${JSON.stringify(rexBin)}, path = ${JSON.stringify(env.PATH)} }\n`);
  writeFileSync(join(d, "init.lua"), `package.path = ${JSON.stringify(ROOT + "/?.lua;")} .. package.path
local PICKS, ANSWERS = ${JSON.stringify(join(d, "picks.jsonl"))}, ${JSON.stringify(join(d, "answers.txt"))}
rex.ui.pick = function(o)
  local f = io.open(PICKS, "a"); f:write(rex.json.encode(o), "\\n"); f:close()
  local lines = {}
  local a = io.open(ANSWERS, "r")
  if a then for l in a:lines() do if l ~= "" then lines[#lines + 1] = l end end a:close() end
  local answer = table.remove(lines, 1)
  a = io.open(ANSWERS, "w"); a:write(table.concat(lines, "\\n")); a:close()
  -- text:… is typed text (allow_other): { text = … }.
  if answer and answer:match("^text:") then return { text = answer:sub(6) } end
  return answer
end
require("worktree.rex.worktree").setup{ paths = ${JSON.stringify(pathsFile)} }
require("quick-links.rex.quick-links").setup{ paths = ${JSON.stringify(pathsFile)} }
require("open.rex.open").setup{ paths = ${JSON.stringify(pathsFile)} }
require("work.rex.work").setup{ paths = ${JSON.stringify(pathsFile)} }
-- An action that does nothing: what rex do costs by itself (the speed test).
rex.action{ name = "noop", title = "noop", run = function() return {} end }
`);
  const server = spawn(REX, ["server", "run", "--listen", sock, "--state-dir", join(d, "rex-state"), "--restore=false", "--config", join(d, "init.lua"), "--max-sessions", "8"],
    { env, stdio: "ignore" });
  const rex = (args, { json = true } = {}) => {
    const r = spawnSync(REX, ["-S", sock, "--autostart=false", ...args, ...(json ? ["--json"] : [])], { env, encoding: "utf8", timeout: 60_000 });
    return { code: r.status, out: json && r.status === 0 ? JSON.parse(r.stdout || "null") : null, stdout: r.stdout, stderr: r.stderr };
  };
  for (let i = 0; i < 50 && rex(["ls"]).code !== 0; i++) await sleep(100);
  if (rex(["ls"]).code !== 0) { server.kill("SIGTERM"); throw new Error("the demo Rex server didn't start"); }
  const stop = () => { server.kill("SIGTERM"); };

  try {
    // The storefront session: MOSS-438 (focused, with a dev server beside
    // it and a test run on screen), MOSS-441 and the flight worktree.
    log("tabs");
    const s = rex(["new", "storefront", "-c", w, "--window", "MOSS-438"]).out;
    const sid = s.session_id, block = s.initial_windows[0].block_ids[0];
    rex(["window", "new", "-s", sid, "MOSS-441", "-c", wts["MOSS-441"], "--focus=false"]);
    rex(["window", "new", "-s", sid, "checkout-redesign", "-c", wts["checkout-redesign"], "--focus=false"]);
    const port = await freePort(5173);
    // A dev server's pane, the way Vite prints its address.
    put(d, "dev.cjs", `require("http").createServer((q, r) => r.end("ok")).listen(${port}, "127.0.0.1",
  () => console.log("\\n  VITE v6.0.3  ready in 412 ms\\n\\n  ➜  Local:   http://localhost:${port}/\\n"));\n`);
    rex(["split", "-s", sid, "-b", block, "--focus=false", "-c", w, "--", process.execPath, join(d, "dev.cjs")], { json: false });
    put(d, "screen.sh", [
      "clear",
      "printf '$ npm test -- checkout\\n\\n'",
      "printf ' FAIL  src/checkout/CardForm.test.tsx > rejects an expired card\\n'",
      "printf \"AssertionError: expected 'valid' to be 'expired'\\n\"",
      "printf ' > src/checkout/validate.ts:18:12\\n'",
      "printf ' > src/checkout/CardForm.test.tsx:42:7\\n\\n'",
      "printf ' Tests  1 failed | 23 passed (24)\\n'",
      `printf ' CI run: https://github.com/${REPO}/actions/runs/7781/job/90210\\n'`,
      "printf ' Docs:   https://vitest.dev/api/expect\\n'",
    ].join("\n") + "\n");
    const screen = () => rex(["capture", "-s", sid, "-b", block], { json: false }).stdout;
    await shellReady(screen);
    rex(["send", "-s", sid, "-b", block, `sh ${join(d, "screen.sh")}\n`], { json: false });
    await until("the test run on the screen", () => screen().includes("Docs:   https://vitest.dev"), 10_000).catch(() => {});

    // The caches, as a refresh fills them.
    log("refresh");
    const wtRun = (args) => spawnSync(binOf("worktree", "wt"), args, { cwd: root, env, encoding: "utf8", timeout: 60_000 });
    for (let i = 0; i < 2; i++) wtRun(["refresh", "--repo", root, "--json"]);
    const qlRun = (args) => spawnSync(binOf("quick-links", "ql"), args, { env, encoding: "utf8", timeout: 60_000 });
    for (const p of Object.values(wts)) qlRun(["label", p, "--json"]);
    qlRun(["refresh", "--json"]);

    // Runs a palette action with these answers; what each pick showed.
    const act = (action, answers = [], extra = [], at = block) => {
      writeFileSync(join(d, "answers.txt"), answers.join("\n"));
      rmSync(join(d, "picks.jsonl"), { force: true });
      const r = rex(["do", action, "-s", sid, "-b", at, ...extra]);
      if (r.code !== 0 && !/not delivered|no client/.test(r.stderr)) throw new Error(`${action}: ${r.stderr || r.stdout}`);
      return existsSync(join(d, "picks.jsonl")) ? readFileSync(join(d, "picks.jsonl"), "utf8").trim().split("\n").map((l) => JSON.parse(l)) : [];
    };
    // Until nothing says loading, updating or looking up. A palette's
    // placeholder ("PR, issue, …") ends in an ellipsis whatever is loaded, so
    // it isn't read: with it, this never settled and always ran out its 60 tries.
    const settle = async (action, answers = [], extra = [], at = block) => {
      let picks;
      for (let i = 0; i < 60; i++) {
        picks = act(action, answers, extra, at);
        if (!JSON.stringify(picks.map(({ placeholder, ...rest }) => rest)).match(/loading|updating|looking up|…"/)) return picks;
        await sleep(500);
      }
      return picks;
    };
    const label = (path) => JSON.parse(qlRun(["label", path, "--json"]).stdout).label;
    return { d, env, root, wts, port, rex, act, settle, label, stop, sid, block };
  } catch (e) { stop(); throw e; }
}

async function freePort(from) {
  for (let p = from; p < from + 50; p++) {
    const ok = await new Promise((res) => { const s = createServer(); s.once("error", () => res(false)); s.listen(p, "127.0.0.1", () => s.close(() => res(true))); });
    if (ok) return p;
  }
  throw new Error("no free port");
}

export function cleanup(d) { try { rmSync(d, { recursive: true, force: true }); } catch { /* left in tmp */ } }
