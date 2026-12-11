// wt's test helpers: the shared ones, and running wt.
import { binOf, cli } from "../../shared/test/helpers.mjs";
export * from "../../shared/test/helpers.mjs";

export const WT = binOf("worktree", "wt");
export const wt = (args, opts) => cli(WT, args, opts);
