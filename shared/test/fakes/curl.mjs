#!/usr/bin/env node
// A fake curl answering Linear GraphQL for the e2e tests.
import { readFileSync, appendFileSync } from "node:fs";
const dir = process.env.FAKE_DIR;
const args = process.argv.slice(2);
const body = JSON.parse(args[args.indexOf("--data-binary") + 1]).query;
readFileSync(0); // the Authorization header
appendFileSync(`${dir}/curl.log`, (body.includes("assignedIssues") ? "myIssues" : body.includes("teams(") ? "teams" : "other") + "\n");
const KITE = { name: "Checkout redesign", url: "https://linear.app/x/project/checkout-redesign-abc123def456", slugId: "abc123def456", progress: 0.5,
  targetDate: "2027-01-29", lead: null, status: { name: "In Progress", type: "started", color: "#f2c94c" } };
const issue = (id, title, project) => ({ identifier: id, title, url: "https://linear.app/x/issue/" + id, priority: 2, priorityLabel: "High", dueDate: null,
  state: { name: "In Progress", type: "started", color: "#f2c94c" }, assignee: { displayName: "N" }, cycle: null, project: project ? { name: project, url: KITE.url, targetDate: KITE.targetDate } : null,
  updatedAt: "2026-12-01T00:00:00Z", team: { key: id.split("-")[0] } });
const KNOWN = { "MOSS-438": issue("MOSS-438", "Summary card", "Checkout redesign"), "MOSS-9": issue("MOSS-9", "Plain one", null) };
if (body.includes("teams(")) {
  process.stdout.write(JSON.stringify({ data: { teams: { nodes: [{ key: "MOSS" }, { key: "REEF" }] } } }));
} else if (body.includes("assignedIssues")) {
  process.stdout.write(JSON.stringify({ data: { viewer: { assignedIssues: { nodes: [KNOWN["MOSS-438"], KNOWN["MOSS-9"]] } } } }));
} else if (body.includes("searchProjects")) {
  // Only "checkout redesign" (flight/checkout-redesign) names a project.
  const data = {};
  for (const m of body.matchAll(/(p\d+): searchProjects\(term: ("[^"]*")/g)) data[m[1]] = { nodes: JSON.parse(m[2]) === "checkout redesign" ? [KITE] : [] };
  process.stdout.write(JSON.stringify({ data }));
} else {
  const data = {}, errors = [];
  for (const m of body.matchAll(/(i\d+): issue\(id: ("[^"]*")\)/g)) {
    const id = JSON.parse(m[2]);
    if (KNOWN[id]) data[m[1]] = KNOWN[id]; else errors.push({ message: "Entity not found", path: [m[1]] });
  }
  process.stdout.write(JSON.stringify(errors.length ? { data: null, errors } : { data }));
}
