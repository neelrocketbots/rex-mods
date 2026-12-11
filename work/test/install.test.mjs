// install.sh for work (⌘E and the ⌘W guard) and the units that lost their
// keys, on a copy of the repo with its own init.lua and bin folder.
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync, writeFileSync, existsSync, cpSync, readlinkSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { tmp, ROOT, TARGET } from "../../shared/test/helpers.mjs";

const which = spawnSync("sh", ["-c", "command -v rex"], { encoding: "utf8" });
// A fixed clock (install.sh's REX_MODS_TODAY) and a fixed zone, far from
// UTC, so the dates never depend on when or where the tests run.
const TZ = "Pacific/Kiritimati"; // UTC+14
const TODAY = "2030-02-20";
const day = (n) => new Date(Date.parse(`${TODAY}T12:00:00Z`) + n * 86_400_000).toISOString().slice(0, 10);
const localToday = (tz) => new Intl.DateTimeFormat("en-CA", { timeZone: tz, year: "numeric", month: "2-digit", day: "2-digit" }).format(new Date());

function setup() {
  const d = tmp("work-install-");
  const repo = join(d, "rex-mods");
  for (const p of ["install.sh", "Cargo.toml", "shared", "work", "worktree", "open"]) cpSync(join(ROOT, p), join(repo, p), { recursive: true, filter: (f) => !f.endsWith("paths.lua") });
  const env = { ...process.env, REX_CONFIG: join(d, "init.lua"), REX_MODS_BIN: join(d, "bin"), REX_MODS_NO_LAUNCHCTL: "1", REX_MODS_TARGET: TARGET, TZ, REX_MODS_TODAY: TODAY };
  const install = (...args) => spawnSync("sh", [join(repo, "install.sh"), "--no-reload", ...args], { env, encoding: "utf8" });
  const init = () => readFileSync(join(d, "init.lua"), "utf8");
  const keys = () => {
    const r = spawnSync(which.stdout.trim(), ["config", "check", join(d, "init.lua")], { env, encoding: "utf8" });
    assert.equal(r.status, 0, r.stdout + r.stderr);
    return r.stdout;
  };
  const installAt = (today, ...args) => spawnSync("sh", [join(repo, "install.sh"), "--no-reload", ...args], { env: { ...env, REX_MODS_TODAY: today }, encoding: "utf8" });
  return { d, repo, env, install, installAt, init, keys };
}

test("install.sh work: ⌘E, and ⌘W guarded until install + 14 days; the old keys go; again changes nothing", { skip: which.status !== 0 }, () => {
  const { d, repo, install, init, keys } = setup();
  // What an older install left: the three palettes on ⌘W, ⌘L, ⌘R, Rex's own moved.
  writeFileSync(join(d, "init.lua"), ["-- mine", 'rex.bind("cmd+w", "worktree_open") -- rex-mods:worktree', 'rex.bind("ctrl+cmd+w", "client.close") -- rex-mods:worktree',
    'rex.bind("cmd+l", "links_open") -- rex-mods:quick-links', 'rex.bind("cmd+r", "open_file") -- rex-mods:open', 'rex.bind("shift+cmd+r", "session.refresh") -- rex-mods:open', ""].join("\n"));
  const r = install("work");
  assert.equal(r.status, 0, r.stdout + r.stderr);
  const text = init();
  assert.match(text, /^-- mine$/m);
  assert.match(text, /require\("work\.rex\.work"\)\.setup\{ paths = ".*work\/rex\/paths\.lua" \} -- rex-mods:work/);
  assert.match(text, /^rex\.bind\("cmd\+e", "work_open"\) -- rex-mods:work$/m);
  assert.ok(text.includes(`rex.bind("cmd+w", "close_guard", { ["until"] = "${day(14)}" }) -- rex-mods:work`), text);
  assert.doesNotMatch(text, /worktree_open|links_open|open_file|session\.refresh|ctrl\+cmd\+w/);
  assert.match(keys(), /bindings: 2/);
  assert.equal(readlinkSync(join(d, "bin", "work")), join(TARGET, "work"));
  assert.ok(readFileSync(join(repo, "work", "rex", "paths.lua"), "utf8").includes(`["work"] = ${JSON.stringify(join(TARGET, "work"))}`));
  assert.equal(install("work").status, 0);
  assert.equal(init(), text, "the same date, nothing added");
});

test("the guard keeps the date it was given; once it's past, the next install drops it for good", { skip: which.status !== 0 }, () => {
  const { d, install, init } = setup();
  writeFileSync(join(d, "init.lua"), `rex.bind("cmd+w", "close_guard", { ["until"] = "${day(3)}" }) -- rex-mods:work\n`);
  assert.equal(install("work").status, 0);
  assert.ok(init().includes(`{ ["until"] = "${day(3)}" }`), init());
  writeFileSync(join(d, "init.lua"), `rex.bind("cmd+w", "close_guard", { ["until"] = "${day(-1)}" }) -- rex-mods:work\n`);
  assert.equal(install("work").status, 0);
  assert.doesNotMatch(init(), /close_guard/);
  assert.match(init(), new RegExp(`^-- ⌘W guard ended ${day(-1)} -- rex-mods:work$`, "m"));
  assert.equal(install("work").status, 0);
  assert.doesNotMatch(init(), /close_guard/, "not back on the next install");
});

test("the guard's last day: the date install.sh wrote is still guarded the day before, Close on the day itself", { skip: which.status !== 0 }, () => {
  const { d, install, installAt, init } = setup();
  // 2030-02-20 + 14 days crosses into March.
  assert.equal(install("work").status, 0);
  assert.ok(init().includes('{ ["until"] = "2030-03-06" }'), init());
  assert.equal(installAt("2030-03-05", "work").status, 0);
  assert.ok(init().includes('{ ["until"] = "2030-03-06" }'), "kept the day before");
  assert.equal(installAt("2030-03-06", "work").status, 0);
  assert.doesNotMatch(init(), /close_guard/, "dropped on the day");
  assert.match(init(), /^-- ⌘W guard ended 2030-03-06 -- rex-mods:work$/m);
  // With no fixed clock: today is the local day (TZ), not UTC's.
  writeFileSync(join(d, "init.lua"), "");
  const env = { ...process.env, REX_CONFIG: join(d, "init.lua"), REX_MODS_BIN: join(d, "bin"), REX_MODS_NO_LAUNCHCTL: "1", REX_MODS_TARGET: TARGET, TZ };
  delete env.REX_MODS_TODAY;
  assert.equal(spawnSync("sh", [join(d, "rex-mods", "install.sh"), "--no-reload", "work"], { env, encoding: "utf8" }).status, 0);
  const local = new Date(Date.parse(`${localToday(TZ)}T12:00:00Z`) + 14 * 86_400_000).toISOString().slice(0, 10);
  assert.ok(init().includes(`{ ["until"] = "${local}" }`), init());
});

// Codex P2-10: an uninstall whose config would fail changes nothing.
test("an uninstall that would leave a failing config changes nothing: init.lua, links and paths.lua stay", { skip: which.status !== 0 }, () => {
  const { d, repo, install, init } = setup();
  assert.equal(install("work").status, 0);
  // A line of the person's own that needs the unit (untagged, so it stays).
  writeFileSync(join(d, "init.lua"), init() + `require("work.rex.work").setup{ paths = ${JSON.stringify(join(repo, "work", "rex", "paths.lua"))} }\n`);
  const before = init();
  const r = install("--uninstall", "work");
  assert.equal(r.status, 1, r.stdout + r.stderr);
  assert.match(r.stderr, /nothing was changed/);
  assert.equal(init(), before);
  assert.equal(readlinkSync(join(d, "bin", "work")), join(TARGET, "work"));
  assert.ok(existsSync(join(repo, "work", "rex", "paths.lua")));
});

test("the units without keys install and uninstall as before; uninstall work takes ⌘E and the guard out", { skip: which.status !== 0 }, () => {
  const { d, install, init, keys } = setup();
  for (const u of ["worktree", "open", "work"]) assert.equal(install(u).status, 0, u);
  assert.match(init(), /require\("worktree\.rex\.worktree"\).* -- rex-mods:worktree/);
  assert.match(init(), /require\("open\.rex\.open"\).* -- rex-mods:open/);
  const k = keys();
  assert.match(k, /actions: 4/, k); // worktree_open, open_file: no key; work_open, close_guard
  assert.match(k, /bindings: 2/, k);
  const un = install("--uninstall", "work");
  assert.equal(un.status, 0, un.stdout + un.stderr);
  assert.doesNotMatch(init(), /rex-mods:work$|cmd\+e|close_guard/m);
  assert.match(init(), /rex-mods:worktree/);
  assert.equal(existsSync(join(d, "bin", "work")), false);
  assert.match(keys(), /bindings: 0/);
  assert.equal(install("--uninstall", "worktree", "open").status, 0);
  assert.doesNotMatch(init(), /rex-mods/);
});

test("a config that fails rex config check is put back", { skip: which.status !== 0 }, () => {
  const { d, install, init } = setup();
  writeFileSync(join(d, "init.lua"), "-- mine\n");
  // A broken unit Lua: the require fails the check.
  const broken = join(d, "rex-mods", "work", "rex", "work.lua");
  writeFileSync(broken, "this isn't lua (\n");
  const r = install("work");
  assert.equal(r.status, 1);
  assert.match(r.stderr, /put back as it was/);
  assert.equal(init(), "-- mine\n");
});

test("install.sh keeps the 5 newest init.lua.bak-* it made and never touches other names", { skip: which.status !== 0 }, () => {
  const { d, install } = setup();
  writeFileSync(join(d, "init.lua"), "-- mine\n");
  const made = [1, 2, 3, 4, 5, 6, 7].map((n) => `init.lua.bak-2020010100000${n}`);
  const other = ["init.lua.bak-mine", "init.lua.bak-2020", "init.lua.bak-20200101000009x", "init.lua.backup"];
  for (const f of [...made, ...other]) writeFileSync(join(d, f), "old\n");
  const r = install("work");
  assert.equal(r.status, 0, r.stdout + r.stderr);
  const left = readdirSync(d).filter((f) => f.startsWith("init.lua.bak")).sort();
  const ours = left.filter((f) => /\.bak-\d{14}$/.test(f));
  assert.equal(ours.length, 5, left.join());
  assert.deepEqual(ours.slice(0, 4), made.slice(3), "the 4 newest old ones stay with the new one");
  assert.ok(ours[4] > made[6], "the new backup is the newest");
  for (const f of other) assert.ok(existsSync(join(d, f)), `${f} is not ours`);
  assert.equal(install("work").status, 0);
});
