#!/usr/bin/env node
// A fake work for the Lua tests. In $FAKE_DIR: answer.json (what `work now`
// answers: a fixture's answer, or anything), act.json (what `work act`
// answers; default { ok: true }); every request is appended to now.log or
// act.log, one JSON per line. An act.json with "_exit": N exits N.
import { readFileSync, appendFileSync, existsSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { binOf } from "../../shared/test/helpers.mjs";
const dir = process.env.FAKE_DIR;
const cmd = process.argv[2];
const input = readFileSync(0, "utf8");
appendFileSync(`${dir}/${cmd}.log`, input.replace(/\n/g, " ") + "\n");
const read = (f, d) => (existsSync(`${dir}/${f}`) ? readFileSync(`${dir}/${f}`, "utf8") : d);
if (cmd === "now") process.stdout.write(read("answer.json", "{}"));
else if (cmd === "act") {
  const out = JSON.parse(read("act.json", '{"ok":true}'));
  const code = out._exit ?? 0;
  delete out._exit;
  process.stdout.write(JSON.stringify(out));
  process.exitCode = code;
}
else if (cmd === "text" || cmd === "find") {
  // The free-text pick is the real work's, on the answer the request carries.
  const r = spawnSync(binOf("work", "work"), [cmd], { input, encoding: "utf8", env: process.env });
  process.stdout.write(r.stdout);
  process.exitCode = r.status;
}
else { process.stdout.write('{"error":"fake work: unknown command"}'); process.exit(1); }
