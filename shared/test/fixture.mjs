// A throwaway repo whose origin is a local bare repo (its URL looks like
// GitHub through url.<bare>.insteadOf), with fake gh and Linear.
import { writeFileSync, mkdirSync, cpSync, readFileSync, rmSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { tmp, fake, isolatedEnv, sh } from "./helpers.mjs";

const FAKES = join(dirname(fileURLToPath(import.meta.url)), "fakes");

// The repos (origin, seed, clone) are the same for every test, and building
// them is about 25 git starts. A test file builds them once, in a folder of
// its own, and each setup() copies that folder's repos; the only absolute
// path inside them is the folder's own, in two git configs, which is
// rewritten. Each test still gets its own copy: nothing is shared once copied.
let template;
function repos() {
  if (template) return template;
  const d = tmp("rex-mods-template-");
  const env = isolatedEnv(d);
  const bare = join(d, "origin.git"), seed = join(d, "seed"), repo = join(d, "demo");
  const run = (cmd, cwd = d) => sh(cmd, cwd, env);
  run(`git init -q --bare -b master ${bare} && git clone -q ${bare} ${seed}`);
  run(`echo hi > README.md && printf '.env*\\n' > .gitignore && git add . && git commit -qm init && git push -q origin master
    git checkout -qb flight/checkout-redesign && git push -q origin flight/checkout-redesign
    git checkout -qb feature/pr-7 master && echo pr > pr.txt && git add . && git commit -qm pr7 && git push -q origin feature/pr-7
    git checkout -q master`, seed);
  run(`git clone -q ${bare} ${repo}`);
  run(`git config remote.origin.url https://github.com/acme/demo.git && git config url.${bare}.insteadOf https://github.com/acme/demo.git
    printf 'SECRET=1\\n' > .env && printf 'X=2\\n' > .env.local`, repo);
  process.on("exit", () => rmSync(d, { recursive: true, force: true }));
  return (template = d);
}

export function setup({ gh = true, linear = true, extraEnv = {} } = {}) {
  const d = tmp();
  const env = isolatedEnv(d, { FAKE_DIR: d, ...extraEnv, ...(linear ? { LINEAR_API_KEY: "test-key" } : {}) });
  mkdirSync(env.HOME, { recursive: true });
  if (gh) fake(d, "gh", `exec "${process.execPath}" "${FAKES}/gh.mjs" "$@"`);
  fake(d, "curl", `exec "${process.execPath}" "${FAKES}/curl.mjs" "$@"`);
  fake(d, "security", "exit 44");
  fake(d, "node", `exec "${process.execPath}" "$@"`);
  const bare = join(d, "origin.git"), seed = join(d, "seed"), repo = join(d, "demo");
  const run = (cmd, cwd = d) => sh(cmd, cwd, env);
  const from = repos();
  for (const name of ["origin.git", "seed", "demo"]) cpSync(join(from, name), join(d, name), { recursive: true });
  for (const config of [join(seed, ".git", "config"), join(repo, ".git", "config")]) {
    writeFileSync(config, readFileSync(config, "utf8").replaceAll(from, d));
  }
  writeFileSync(join(d, "prs.json"), JSON.stringify([{ number: 7, title: "PR seven", headRefName: "feature/pr-7", baseRefName: "master", isDraft: false, isCrossRepository: false, author: { login: "a" } }]));
  return { d, env, repo, bare, run };
}
