import { test } from "node:test";
import assert from "node:assert/strict";
import { join } from "node:path";
import { utimesSync, readFileSync } from "node:fs";
import { repo, put, lines, sh, fake, rxo } from "./helpers.mjs";

// rxo list, as the palette asks for it: { root, base, counts, items }.
// age, changeDetail and iconFor are Rust unit tests (open/src/format.rs).
function listAll(r, cwd, screenText) {
  const args = ["list", "--cwd", cwd];
  if (screenText != null) { put(join(r.d, "screen.txt"), screenText); args.push("--screen-file", join(r.d, "screen.txt")); }
  const o = rxo([...args, "--json"], { cwd: r.d, env: r.env });
  assert.equal(o.code, 0, o.stderr);
  return o.out;
}
const changedFiles = (r, cwd) => listAll(r, cwd).items.filter((i) => i.kind === "changed");
const markdownFiles = (r, cwd) => listAll(r, cwd).items.filter((i) => i.kind === "markdown");

const MIN = 60_000, H = 60 * MIN;

// master on origin: a.js (20 lines), gone.js (8), old.js, b.js (10).
// Branch feat: b.js changed (+5 −1) and committed. Then uncommitted changes.
function changedRepo() {
  const r = repo();
  put(join(r.dir, "a.js"), lines(20));
  put(join(r.dir, "gone.js"), lines(8));
  put(join(r.dir, "old.js"), lines(30, "old"), 2 * H);
  put(join(r.dir, "b.js"), lines(10));
  r.run("git add . && git commit -qm init && git push -q origin master && git checkout -qb feat");
  put(join(r.dir, "b.js"), lines(9) + lines(5, "new"));
  r.run("git commit -qam b");
  // uncommitted
  put(join(r.dir, "a.js"), lines(17) + lines(12, "y"), 5 * MIN);
  put(join(r.dir, "new.js"), lines(40), 1 * MIN);
  r.run("git add new.js && rm gone.js && git mv old.js ren.js");
  put(join(r.dir, "dir x", "note ü.txt"), "n\n", 3 * MIN);
  return r;
}

test("changedFiles: uncommitted newest first with details, then branch files", async () => {
  const r = changedRepo();
  const items = changedFiles(r, r.dir);
  const got = items.map((i) => [i.title, i.subtitle, i.detail]);
  assert.deepEqual(got.slice(0, 5), [["new.js", "", "uncommitted · A +40"], ["note ü.txt", "dir x", "uncommitted · new"],
    ["a.js", "", "uncommitted · M +12 −3"], ["ren.js", "", "uncommitted · R"], ["gone.js", "", "uncommitted · D −8"]]);
  assert.deepEqual(got.slice(5), [["b.js", "", "committed · +5 −1"]]);
  assert.deepEqual(items.map((i) => i.icon), ["code", "document", "code", "code", "code", "code"]);
  const gone = items.find((i) => i.title === "gone.js");
  assert.equal(gone.deleted, true);
  assert.equal(gone.id, `changed:${join(r.dir, "gone.js")}`);
  assert.equal(items.find((i) => i.title === "note ü.txt").path, join(r.dir, "dir x", "note ü.txt"));
  assert.ok(items.every((i) => i.kind === "changed"));
});

test("changedFiles: the recorded herdrBase is the branch's base", async () => {
  const r = changedRepo();
  // origin/feat-base already has b.js's change: nothing committed on top of it.
  r.run("git push -q origin feat:feat-base && git fetch -q && git config branch.feat.herdrBase origin/feat-base");
  const items = changedFiles(r, r.dir);
  assert.ok(!items.some((i) => i.detail.startsWith("committed")), items.map((i) => i.detail).join(", "));
});

test("changedFiles: a repo with no commits and no origin lists uncommitted only", async () => {
  const r = repo();
  r.run("git remote remove origin");
  put(join(r.dir, "x.js"), lines(3));
  put(join(r.dir, "y.js"), lines(2));
  r.run("git add x.js");
  const items = changedFiles(r, r.dir);
  assert.deepEqual(items.map((i) => [i.title, i.detail]).sort(), [["x.js", "uncommitted · A +3"], ["y.js", "uncommitted · new"]]);
});

test("markdownFiles: tracked, untracked and the ignored plans; never node_modules or worktrees", async () => {
  const r = repo();
  put(join(r.dir, ".gitignore"), "docs/superpowers/\nCLAUDE.md\nnode_modules/\n.worktrees/\nignored.md\n");
  put(join(r.dir, "README.md"), "r\n", 5 * H);
  put(join(r.dir, "docs", "guide.md"), "g\n", 3 * H);
  r.run("git add . && git commit -qm init");
  put(join(r.dir, "docs", "guide.md"), "g2\n", 2 * H); // changed in git: first
  put(join(r.dir, "docs", "superpowers", "plans", "x.md"), "p\n", 10 * MIN);
  put(join(r.dir, "CLAUDE.md"), "c\n", 1 * MIN);
  put(join(r.dir, "notes.md"), "n\n", 4 * H);
  put(join(r.dir, "ignored.md"), "i\n");
  put(join(r.dir, "node_modules", "x.md"), "x\n");
  put(join(r.dir, ".worktrees", "a", "README.md"), "x\n");
  const items = markdownFiles(r, r.dir);
  assert.deepEqual(items.map((i) => i.path.slice(r.dir.length + 1)),
    ["CLAUDE.md", "docs/superpowers/plans/x.md", "docs/guide.md", "notes.md", "README.md"]);
  const x = items[1];
  assert.equal(x.title, "x.md");
  assert.equal(x.subtitle, "docs/superpowers/plans");
  assert.equal(x.detail, "10m ago");
  assert.equal(items[0].detail, "being edited");
  assert.equal(x.id, `md:${join(r.dir, "docs/superpowers/plans/x.md")}`);
  assert.equal(x.kind, "markdown");
});

test("listAll: counts and items of all three, screen from text", async () => {
  const r = changedRepo();
  put(join(r.dir, "README.md"), "r\n"); // untracked: changed and markdown
  const s = listAll(r, r.dir, "error at a.js:42\nsee missing.js:3\n");
  assert.equal(s.root, r.dir);
  assert.equal(s.name, "demo");
  assert.deepEqual(s.counts, { changed: 7, markdown: 1, screen: 1 });
  const sc = s.items.find((i) => i.kind === "screen");
  assert.deepEqual([sc.id, sc.title, sc.detail, sc.line, sc.icon], [`screen:${join(r.dir, "a.js")}:42`, "a.js", ":42", 42, "code"]);
  assert.equal(s.items.find((i) => i.kind === "markdown").icon, "document");
  assert.deepEqual(s.base, { ref: "origin/master", from: "default", branch: "feat", label: "vs master" });
});

test("listAll outside a repo: no changed or markdown, screen still works", async () => {
  const r = repo();
  put(join(r.d, "plain", "f.py"), "x\n");
  const s = listAll(r, join(r.d, "plain"), 'File "f.py", line 7\n');
  assert.equal(s.root, null);
  assert.deepEqual(s.counts, { changed: 0, markdown: 0, screen: 1 });
  assert.equal(s.items[0].path, join(r.d, "plain", "f.py"));
  assert.equal(s.base, null);
  const bare = listAll(r, join(r.d, "plain"), "ran f.py\n");
  assert.equal(bare.items[0].detail, "on screen");
});

// A worktree as `git worktree add` leaves it: every file's mtime is the
// checkout time (a day ago), so only git history tells old from new. Like
// storefront: READMEs across src/, rules, skills, flight plans; specs
// under docs/superpowers (ignored).
test("markdownFiles in a fresh worktree: by last commit, plans and specs first, uncommitted on top", async () => {
  const r = repo();
  const D = 24 * H, day = (n) => `@${Math.floor((Date.now() - n * D) / 1000)} +0000`;
  const commit = (files, daysAgo) => {
    for (const f of files) put(join(r.dir, f), `${f} ${daysAgo}\n`);
    r.run(`git add . && GIT_AUTHOR_DATE='${day(daysAgo)}' GIT_COMMITTER_DATE='${day(daysAgo)}' git commit -qm c${daysAgo}`);
  };
  put(join(r.dir, ".gitignore"), "docs/superpowers/\n");
  commit(["src/store/cart/README.md", "src/router/README.md", "src/locales/README.md", ".claude/skills/screenshots/SKILL.md"], 300);
  commit(["docs/flight/plans/old-flight/plan.md"], 200);
  commit([".claude/rules/general.md"], 40);
  commit(["docs/conventions/verification.md"], 30);
  commit(["docs/flight/plans/checkout-redesign/plan.md"], 3);
  commit(["src/router/README.md"], 2);
  // a file that only a merge commit brought in (a conflict fix while syncing master)
  r.run(`git checkout -qb side && echo s > side.txt && git add side.txt && GIT_COMMITTER_DATE='${day(6)}' git commit -qm side && git checkout -q master`);
  r.run(`GIT_COMMITTER_DATE='${day(5)}' GIT_AUTHOR_DATE='${day(5)}' git merge -q --no-ff --no-commit side`);
  put(join(r.dir, "docs/conventions/merged.md"), "m\n");
  r.run(`git add . && GIT_COMMITTER_DATE='${day(5)}' GIT_AUTHOR_DATE='${day(5)}' git commit -qm 'Merge side'`);
  r.run("git push -q origin master");
  const wt = join(r.d, "wt");
  r.run(`git worktree add -q ${wt} -b feat`);
  put(join(wt, "docs/superpowers/specs/2026-12-01-checkout.md"), "s\n", 9 * D);
  put(join(wt, "docs/superpowers/plans/2026-12-09-checkout.md"), "p\n", 1 * D);
  // the checkout: every tracked file a day old
  const t = new Date(Date.now() - D);
  for (const f of sh("git ls-files", wt, r.env).trim().split("\n")) utimesSync(join(wt, f), t, t);
  put(join(wt, "src/locales/README.md"), "edited\n", 5 * MIN); // uncommitted
  const items = markdownFiles(r, wt);
  assert.deepEqual(items.map((i) => [i.path.slice(wt.length + 1), i.detail]), [
    ["src/locales/README.md", "5m ago"],
    ["docs/superpowers/plans/2026-12-09-checkout.md", "1d ago"],
    ["docs/flight/plans/checkout-redesign/plan.md", "3d ago"],
    ["docs/superpowers/specs/2026-12-01-checkout.md", "9d ago"],
    ["docs/flight/plans/old-flight/plan.md", "200d ago"],
    ["src/router/README.md", "2d ago"],
    ["docs/conventions/merged.md", "5d ago"],
    ["docs/conventions/verification.md", "30d ago"],
    [".claude/rules/general.md", "40d ago"],
    [".claude/skills/screenshots/SKILL.md", "300d ago"],
    ["src/store/cart/README.md", "300d ago"],
  ]);
});

// in the checkout-redesign flight worktree, AGENTS.md and other flights' plans
// came first. Real-shaped names: a REEF-1137 plan, flight plan folders.
test("markdown of this work first: its issue's or project's docs, then what the branch changed, then plans", async () => {
  const r = repo();
  const D = 24 * H, day = (n) => `@${Math.floor((Date.now() - n * D) / 1000)} +0000`;
  const commit = (files, daysAgo) => {
    for (const f of files) put(join(r.dir, f), `${f} ${daysAgo}\n`);
    r.run(`git add . && GIT_AUTHOR_DATE='${day(daysAgo)}' GIT_COMMITTER_DATE='${day(daysAgo)}' git commit -qm c${daysAgo}`);
  };
  commit(["docs/superpowers/plans/2026-10-15-reef-1137-lint-cleanup.md", "docs/flight/plans/wishlist-multiple-lists/plan.md",
    "docs/flight/plans/checkout-redesign-cart-and-payment/plan.md", "docs/conventions/x.md", "src/README.md"], 30);
  commit(["AGENTS.md", "docs/flight/plans/search-filters/design.md"], 1);
  r.run("git push -q origin master");
  const wt = join(r.d, "wt");
  r.run(`git worktree add -q ${wt} -b flight/checkout-redesign-cart-and-payment`);
  put(join(wt, "docs/conventions/x.md"), "changed on the branch\n");
  r.run(`git add . && GIT_AUTHOR_DATE='${day(10)}' GIT_COMMITTER_DATE='${day(10)}' git commit -qm mine`, wt);
  const s = listAll(r, wt);
  const md = s.items.filter((i) => i.kind === "markdown").map((i) => i.path.slice(wt.length + 1));
  assert.deepEqual(md.slice(0, 3), ["docs/flight/plans/checkout-redesign-cart-and-payment/plan.md", "docs/conventions/x.md", "AGENTS.md"]);
  // An issue branch: docs naming the issue first.
  r.run("git checkout -qb hotfix/REEF-1137-lint", wt);
  const w = listAll(r, wt);
  assert.equal(w.items.find((i) => i.kind === "markdown").path, join(wt, "docs/superpowers/plans/2026-10-15-reef-1137-lint-cleanup.md"));
});

// rxo list took 1.4–1.8 s, mostly two `git log --name-only` passes over *.md.
test("markdown commit times are kept per HEAD: a second list runs no git log", async () => {
  const r = repo();
  put(join(r.dir, "a.md"), "a\n"); r.run("git add . && git commit -qm a && git push -q origin master");
  const first = markdownFiles(r, r.dir);
  // A git that logs its log calls, in front of the real one.
  const real = sh("command -v git", r.dir, r.env).trim();
  fake(r.d, "git", `case "$*" in *" log "*) echo log >> ${join(r.d, "git.log")};; esac\nexec ${real} "$@"`);
  assert.deepEqual(markdownFiles(r, r.dir), first);
  assert.throws(() => readFileSync(join(r.d, "git.log")), "no git log on a known HEAD");
  put(join(r.dir, "b.md"), "b\n"); r.run("git add . && git commit -qm b");
  const after = markdownFiles(r, r.dir);
  assert.equal(after.length, 2);
  assert.match(readFileSync(join(r.d, "git.log"), "utf8"), /log/, "a new HEAD reads the log again");
});
