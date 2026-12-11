// Test helpers shared by every unit: temp folders, fake programs on PATH, an
// isolated env, running a unit's CLI.
import { mkdtempSync, writeFileSync, chmodSync, mkdirSync, realpathSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

export const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
// The CLIs are Rust binaries: `cargo build --release` (npm test does it first)
// puts them in target/release; REX_MODS_TARGET points the tests elsewhere.
export const TARGET = process.env.REX_MODS_TARGET || join(ROOT, "target", "release");
export const binOf = (_unit, name) => {
  const p = join(TARGET, name);
  if (!existsSync(p)) throw new Error(`${p} is missing: run cargo build --release first`);
  return p;
};

// Polls fn (sync or async) until it gives something truthy; throws "timed out
// waiting for <what>" after ms. Use it instead of a fixed sleep: it ends as
// soon as the thing is there, and waits at least as long when it is slow.
export async function until(what, fn, ms = 30_000, every = 50) {
  const end = Date.now() + ms;
  for (;;) {
    const v = await fn();
    if (v) return v;
    if (Date.now() >= end) throw new Error(`timed out waiting for ${what}`);
    await new Promise((r) => setTimeout(r, every));
  }
}
// A terminal's shell has started once something is on its screen (capture
// returns that screen's text). Gives up quietly after ms: what follows asserts.
export async function shellReady(capture, ms = 5000) {
  try { await until("a prompt", () => capture().trim(), ms); } catch { /* the test's own assertion says what is missing */ }
}

export const tmp = (prefix = "wt-test-") => realpathSync(mkdtempSync(join(tmpdir(), prefix)));

// A fake program: a sh script in dir/bin/<name>.
export function fake(dir, name, script) {
  mkdirSync(join(dir, "bin"), { recursive: true });
  const p = join(dir, "bin", name);
  writeFileSync(p, `#!/bin/sh\n${script}\n`);
  chmodSync(p, 0o755);
  return p;
}

// An env that keeps the CLIs away from the real config, cache, state, Herdr app and Rex.
export function isolatedEnv(dir, extra = {}) {
  return {
    PATH: `${join(dir, "bin")}:/usr/bin:/bin:/usr/sbin:/sbin`,
    HOME: join(dir, "home"),
    REX_MODS_HOME: join(dir, "rex-mods"),
    REX_MODS_CACHE: join(dir, "cache"),
    REX_MODS_STATE: join(dir, "state"),
    HERDR_APP_HOME: join(dir, "herdr-app"),
    GIT_CONFIG_GLOBAL: join(dir, "gitconfig"),
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_AUTHOR_NAME: "T", GIT_AUTHOR_EMAIL: "t@example.com", GIT_COMMITTER_NAME: "T", GIT_COMMITTER_EMAIL: "t@example.com",
    REX_BIN: join(dir, "bin", "rex-absent"),
    ...extra,
  };
}

export function sh(cmd, cwd, env) {
  const r = spawnSync("sh", ["-c", cmd], { cwd, env, encoding: "utf8" });
  if (r.status !== 0) throw new Error(`${cmd}: ${r.stderr || r.stdout}`);
  return r.stdout;
}

// Run a CLI (absolute path); { code, out (parsed JSON when --json), stdout, stderr }.
export function cli(bin, args, { cwd, env, input }) {
  const r = spawnSync(bin, args, { cwd, env, input, encoding: "utf8", timeout: 60_000 });
  let out = null;
  if (args.includes("--json")) { try { out = JSON.parse(r.stdout); } catch { out = null; } }
  return { code: r.status, out, stdout: r.stdout, stderr: r.stderr };
}
