// The shared throwaway repo (bare origin, fake gh and Linear), with wt. Its
// origin's owner (acme) is in linear.githubOrgs, so it gets Linear.
import { writeFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { setup as base } from "../../shared/test/fixture.mjs";
import { wt } from "./helpers.mjs";

export function setup(opts) {
  const t = base(opts);
  mkdirSync(t.env.REX_MODS_HOME, { recursive: true });
  writeFileSync(join(t.env.REX_MODS_HOME, "config.json"), JSON.stringify({ linear: { workspace: "acme", githubOrgs: ["acme"], projectBranchPrefixes: ["flight/"] } }));
  return { ...t, wt: (args, cwd = t.repo) => wt(args, { cwd, env: t.env }) };
}
