// Test helpers: temp folders, fake programs on PATH, throwaway repos.
import { mkdtempSync, writeFileSync, chmodSync, mkdirSync, realpathSync, utimesSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

// rxo is a Rust binary: `cargo build --release` puts it in target/release
// (REX_MODS_TARGET points the tests elsewhere).
const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
export const RXO = join(process.env.REX_MODS_TARGET || join(ROOT, "target", "release"), "rxo");

export const tmp = (prefix = "rxo-test-") => realpathSync(mkdtempSync(join(tmpdir(), prefix)));

// A fake program: a sh script in dir/bin/<name>.
export function fake(dir, name, script) {
  mkdirSync(join(dir, "bin"), { recursive: true });
  const p = join(dir, "bin", name);
  writeFileSync(p, `#!/bin/sh\n${script}\n`);
  chmodSync(p, 0o755);
  return p;
}

// An env that keeps rxo away from the real config, cache, Herdr app and Rex.
export function isolatedEnv(dir, extra = {}) {
  return {
    PATH: `${join(dir, "bin")}:/usr/bin:/bin:/usr/sbin:/sbin`,
    HOME: join(dir, "home"),
    REX_MODS_HOME: join(dir, "rex-mods"),
    REX_MODS_CACHE: join(dir, "cache"),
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

// Write a file (folders made), its mtime agoMs in the past.
export function put(file, text, agoMs = 0) {
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, text);
  if (agoMs) { const t = new Date(Date.now() - agoMs); utimesSync(file, t, t); }
}

export const lines = (n, w = "x") => Array.from({ length: n }, (_, i) => `${w}${i}`).join("\n") + "\n";

// A throwaway repo "demo" whose origin is a local bare repo with master.
export function repo() {
  const d = tmp();
  const env = isolatedEnv(d);
  mkdirSync(env.HOME, { recursive: true });
  const bare = join(d, "origin.git"), dir = join(d, "demo");
  const run = (cmd, cwd = dir) => sh(cmd, cwd, env);
  sh(`git init -q --bare -b master ${bare} && git clone -q ${bare} ${dir} 2>/dev/null`, d, env);
  return { d, env, dir, bare, run };
}

// Run rxo; { code, out (parsed JSON when --json), stdout, stderr }.
export function rxo(args, { cwd, env }) {
  const r = spawnSync(RXO, args, { cwd, env, encoding: "utf8", timeout: 60_000 });
  let out = null;
  if (args.includes("--json")) { try { out = JSON.parse(r.stdout); } catch { out = null; } }
  return { code: r.status, out, stdout: r.stdout, stderr: r.stderr };
}
