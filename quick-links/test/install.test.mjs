// install.sh for quick-links, on a copy of the repo with its own init.lua,
// bin folder and LaunchAgents folder; launchctl is a fake that logs (and,
// like the real one, fails to boot out what isn't loaded).
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync, existsSync, cpSync, statSync, readlinkSync } from "node:fs";
import { join } from "node:path";
import { tmp, fake, ROOT, TARGET } from "../../shared/test/helpers.mjs";

const which = spawnSync("sh", ["-c", "command -v rex"], { encoding: "utf8" });

test("install.sh quick-links: init.lua lines, ql linked (the built binary), the LaunchAgent; again changes nothing; uninstall takes it all out", { skip: which.status !== 0 }, () => {
  const d = tmp("ql-install-");
  const repo = join(d, "rex-mods");
  for (const p of ["install.sh", "Cargo.toml", "shared", "quick-links"]) cpSync(join(ROOT, p), join(repo, p), { recursive: true, filter: (f) => !f.endsWith("paths.lua") });
  fake(join(d, "fakes"), "launchctl", `echo "$@" >> "${d}/launchctl.log"; case $1 in bootout) [ -f "${d}/loaded" ] || exit 3; rm -f "${d}/loaded" ;; bootstrap) touch "${d}/loaded" ;; print) [ -f "${d}/loaded" ] || exit 113 ;; esac`);
  const { REX_MODS_NO_LAUNCHCTL, ...base } = process.env;
  const env = { ...base, PATH: `${join(d, "fakes", "bin")}:${process.env.PATH}`, REX_CONFIG: join(d, "init.lua"), REX_MODS_BIN: join(d, "bin"), REX_MODS_AGENTS: join(d, "agents"), REX_MODS_LOGS: join(d, "logs"),
    REX_MODS_TARGET: TARGET }; // built already (npm test builds first): no cargo build here
  const calls = () => readFileSync(join(d, "launchctl.log"), "utf8").trim().split("\n").map((l) => l.split(" ")[0]);
  const install = (...args) => spawnSync("sh", [join(repo, "install.sh"), "--no-reload", ...args], { env, encoding: "utf8" });

  const r = install("quick-links");
  assert.equal(r.status, 0, r.stdout + r.stderr);
  const init = readFileSync(join(d, "init.lua"), "utf8");
  assert.match(init, /require\("quick-links\.rex\.quick-links"\)\.setup\{ paths = ".*quick-links\/rex\/paths\.lua" \} -- rex-mods:quick-links/);
  assert.doesNotMatch(init, /rex\.bind/, "no key: ⌘E is the key now");
  assert.doesNotMatch(init, /labels/, "labels.lua isn't required from init.lua");
  assert.equal(readlinkSync(join(d, "bin", "ql")), join(TARGET, "ql"));
  const paths = readFileSync(join(repo, "quick-links", "rex", "paths.lua"), "utf8");
  assert.ok(paths.includes(`["ql"] = ${JSON.stringify(join(TARGET, "ql"))}`), paths);
  assert.doesNotMatch(paths, /node/, "no node: ql is a binary");
  assert.match(paths, /root = /);
  const plistFile = join(d, "agents", "com.rex-mods.labels.plist");
  const plist = readFileSync(plistFile, "utf8");
  assert.match(plist, /<string>--autostart=false<\/string>\s*<string>do<\/string>\s*<string>.*quick-links\/rex\/labels\.lua<\/string>\s*<string>--all<\/string>\s*<string>paths=.*paths\.lua<\/string>/);
  assert.match(plist, /<key>KeepAlive<\/key><true\/>/);
  assert.match(plist, /<key>ThrottleInterval<\/key><integer>30<\/integer>/);
  assert.match(plist, new RegExp(`${join(d, "logs")}/labels\\.log`));
  assert.match(r.stdout, /Started the tab label updater/);
  assert.deepEqual(calls(), ["bootout", "bootstrap"]);
  const lint = spawnSync("plutil", ["-lint", plistFile], { encoding: "utf8" });
  assert.equal(lint.status, 0, lint.stdout + lint.stderr);

  const at = statSync(plistFile).mtimeMs;
  const again = install("quick-links");
  assert.equal(again.status, 0, again.stdout + again.stderr);
  assert.equal(readFileSync(join(d, "init.lua"), "utf8"), init);
  assert.equal(statSync(plistFile).mtimeMs, at, "the plist isn't rewritten");
  assert.deepEqual(calls(), ["bootout", "bootstrap", "print"], "loaded and unchanged: left running");

  const un = install("--uninstall", "quick-links");
  assert.equal(un.status, 0, un.stdout + un.stderr);
  assert.doesNotMatch(readFileSync(join(d, "init.lua"), "utf8"), /quick-links/);
  assert.equal(existsSync(plistFile), false);
  assert.equal(calls().at(-1), "bootout");
  assert.equal(existsSync(join(d, "bin", "ql")), false);
});

test("shared isn't a unit", () => {
  const r = spawnSync("sh", [join(ROOT, "install.sh"), "shared"], { encoding: "utf8", env: { ...process.env, REX_MODS_NO_LAUNCHCTL: "1" } });
  assert.equal(r.status, 1);
  assert.match(r.stderr, /shared isn't a unit/);
});
