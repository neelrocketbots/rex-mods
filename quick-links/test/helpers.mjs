// ql's test helpers: the shared ones, and running ql.
import { binOf, cli } from "../../shared/test/helpers.mjs";
export * from "../../shared/test/helpers.mjs";

export const QL = binOf("quick-links", "ql");
export const ql = (args, opts) => cli(QL, args, opts);
