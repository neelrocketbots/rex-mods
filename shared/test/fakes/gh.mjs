#!/usr/bin/env node
// A fake gh for the e2e tests. State in $FAKE_DIR: prs.json (open PRs; may
// carry statusCheckRollup, reviewDecision, state, url), merged.json ({ branch:
// headRefOid } of merged PRs), search.json (gh search prs answers),
// deployments.json ({ sha|ref: [{ id, environment, url }] }); every call is
// logged to gh.log (gh run rerun with its run ID).
import { readFileSync, appendFileSync } from "node:fs";
const dir = process.env.FAKE_DIR;
const args = process.argv.slice(2);
appendFileSync(`${dir}/gh.log`, (args[0] === "run" || args[0] === "api" ? args.slice(0, 3) : args.slice(0, 2)).join(" ") + "\n");
const read = (f, d) => { try { return JSON.parse(readFileSync(`${dir}/${f}`, "utf8")); } catch { return d; } };
const prs = read("prs.json", []), merged = read("merged.json", {});
// review.json: the numbers asking for your review; user.txt: your login.
if (args[0] === "pr" && args[1] === "list" && args.includes("--search")) { process.stdout.write(JSON.stringify(read("review.json", []).map((number) => ({ number })))); process.exit(0); }
if (args[0] === "pr" && args[1] === "list") { process.stdout.write(JSON.stringify(prs.map((p) => ({ createdAt: "2026-12-09T00:00:00Z", ...p })))); process.exit(0); }
if (args[0] === "api" && args[1] === "user") { process.stdout.write(`${(() => { try { return readFileSync(`${dir}/user.txt`, "utf8").trim(); } catch { return "a"; } })()}\n`); process.exit(0); }
if (args[0] === "pr" && args[1] === "view") {
  const pr = prs.find((p) => String(p.number) === args[2] || p.headRefName === args[2]);
  if (!pr) { process.stderr.write(`no pull requests found for branch "${args[2]}"\n`); process.exit(1); }
  process.stdout.write(JSON.stringify({ url: `https://github.com/acme/demo/pull/${pr.number}`, statusCheckRollup: [], ...pr, state: pr.state ?? "OPEN" })); process.exit(0);
}
if (args[0] === "search" && args[1] === "prs") { process.stdout.write(JSON.stringify(read("search.json", []))); process.exit(0); }
if (args[0] === "run" && args[1] === "rerun") process.exit(0);
if (args[0] === "api" && /^repos\/[^/]+\/[^/]+\/deployments/.test(args[1] ?? "")) {
  const deps = read("deployments.json", {});
  const statuses = args[1].match(/deployments\/(\d+)\/statuses/);
  if (statuses) {
    const d = Object.values(deps).flat().find((x) => String(x.id) === statuses[1]);
    process.stdout.write(JSON.stringify(d ? [{ state: "success", environment_url: d.url }] : [])); process.exit(0);
  }
  const q = new URLSearchParams(args[1].split("?")[1] ?? "");
  process.stdout.write(JSON.stringify((deps[q.get("sha")] ?? deps[q.get("ref")] ?? []).map(({ id, environment }) => ({ id, environment })))); process.exit(0);
}
if (args[0] === "api" && args[1] === "graphql") {
  const q = args.find((a) => a.startsWith("query=")) ?? "";
  const repository = {};
  for (const m of q.matchAll(/(b\d+): pullRequests\(headRefName: ("[^"]*")/g)) {
    const branch = JSON.parse(m[2]);
    const open = prs.find((p) => p.headRefName === branch);
    const node = merged[branch] ? { number: 900, state: "MERGED", isDraft: false, url: "https://x/900", title: "merged " + branch, mergedAt: "2026-12-01T00:00:00Z", headRefOid: merged[branch], baseRefName: "master", commits: { nodes: [] } }
      : open ? { number: open.number, state: open.state ?? "OPEN", isDraft: Boolean(open.isDraft), url: open.url ?? `https://github.com/acme/demo/pull/${open.number}`, title: open.title, mergedAt: null,
        headRefOid: open.headRefOid ?? "0", baseRefName: open.baseRefName, reviewDecision: open.reviewDecision ?? null,
        commits: { nodes: [{ commit: { statusCheckRollup: { contexts: { nodes: open.statusCheckRollup
          ?? [{ __typename: "CheckRun", name: "ci", status: "COMPLETED", conclusion: "FAILURE", detailsUrl: "https://x/actions/runs/1" }] } } } }] } }
      : null;
    repository[m[1]] = { nodes: node ? [node] : [] };
  }
  process.stdout.write(JSON.stringify({ data: { repository } })); process.exit(0);
}
process.stderr.write("fake gh: unsupported " + args.join(" ") + "\n"); process.exit(2);
