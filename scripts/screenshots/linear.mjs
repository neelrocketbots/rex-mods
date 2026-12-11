#!/usr/bin/env node
// A fake curl for the screenshots: answers Linear GraphQL from the demo
// world's $FAKE_DIR/linear.json ({ teams, issues, projects }), the way
// shared/test/fakes/curl.mjs does for the tests.
import { readFileSync } from "node:fs";
const args = process.argv.slice(2);
const body = JSON.parse(args[args.indexOf("--data-binary") + 1]).query;
readFileSync(0); // the Authorization header
const world = JSON.parse(readFileSync(`${process.env.FAKE_DIR}/linear.json`, "utf8"));
const out = (x) => process.stdout.write(JSON.stringify(x));
if (body.includes("teams(")) out({ data: { teams: { nodes: world.teams.map((key) => ({ key })) } } });
else if (body.includes("assignedIssues")) out({ data: { viewer: { assignedIssues: { nodes: world.issues.filter((i) => i.mine) } } } });
else if (body.includes("searchProjects")) {
  const data = {};
  for (const m of body.matchAll(/(p\d+): searchProjects\(term: ("[^"]*")/g)) {
    const term = JSON.parse(m[2]);
    data[m[1]] = { nodes: world.projects.filter((p) => p.name.toLowerCase() === term) };
  }
  out({ data });
} else {
  const data = {}, errors = [];
  for (const m of body.matchAll(/(i\d+): issue\(id: ("[^"]*")\)/g)) {
    const hit = world.issues.find((i) => i.identifier === JSON.parse(m[2]));
    if (hit) data[m[1]] = hit; else errors.push({ message: "Entity not found", path: [m[1]] });
  }
  out(errors.length ? { data: null, errors } : { data });
}
