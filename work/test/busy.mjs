#!/usr/bin/env node
// Writes work/test/fixtures/busy-{mac,phone}.json: the worktree fixtures
// grown to the shape round 3's audit measured on a busy branch (48 changed
// files, 2 of them uncommitted, with lookalike names; 160 docs, most of
// them older and sharing a title; 6 review requests; 5 done worktrees).
// Demo data only, and deterministic. Then `UPDATE_FIXTURES=1 cargo test
// fixtures` fills in each answer.
//   node work/test/busy.mjs
import { readFileSync, writeFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = join(dirname(fileURLToPath(import.meta.url)), "fixtures");
const T0 = Date.parse("2026-12-11T12:00:00Z");
const H = 3_600_000;
const age = (ms) => (ms < 2 * 60_000 ? "now" : ms < H ? `${Math.floor(ms / 60_000)}m` : ms < 24 * H ? `${Math.floor(ms / H)}h` : `${Math.floor(ms / (24 * H))}d`);

const CODE = ["src/checkout/lib/expiry.ts", "src/checkout/lib/luhn.ts", "src/checkout/components/CardForm.tsx", "src/checkout/components/__tests__/CardForm.test.tsx",
  "src/checkout/saved-cards/hooks/useSavedCardPreferences.ts", "src/checkout/__tests__/SavedCardsPreferencesSettingsPanel.test.ts", "src/state/cards/index.ts",
  "src/api/cards/index.ts", "src/state/cart/index.ts", "src/api/cart/index.ts", "package.json", "pnpm-lock.yaml"];
for (let i = 0; CODE.length < 46; i++) CODE.push(`src/checkout/steps/step-${i}/index.ts`);
const TOPICS = ["express-pay", "refunds", "promo-codes", "saved-cards", "address-book", "wallets", "receipts", "tax", "shipping",
  "loyalty", "subscriptions", "billing", "fraud", "payouts", "currency", "returns", "bundles", "coupons", "search"];

function grow(f) {
  const root = f.answer.target.path;
  const main = f.inputs.suggest.repo.root;
  const items = [];
  const at = (n) => T0 - n;
  // Two uncommitted, newest first.
  for (const [rel, detail, ms] of [["src/checkout/lib/expiry.ts", "uncommitted · M +4 −1", 5 * 60_000], ["src/checkout/lib/luhn.ts", "uncommitted · new", 9 * 60_000]]) {
    items.push({ kind: "changed", id: `changed:${root}/${rel}`, path: `${root}/${rel}`, title: rel.split("/").pop(), subtitle: rel.split("/").slice(0, -1).join("/"), detail, icon: "code", at: at(ms), age: age(ms) });
  }
  CODE.slice(2).forEach((rel, i) => {
    const ms = (i + 1) * 1.5 * H;
    items.push({ kind: "changed", id: `changed:${root}/${rel}`, path: `${root}/${rel}`, title: rel.split("/").pop(), subtitle: rel.split("/").slice(0, -1).join("/"), detail: `committed · +${10 + i}`, icon: "code", at: at(ms), age: age(ms) });
  });
  // Docs the branch touched (committed), then the repo's 160 docs.
  items.push({ kind: "changed", id: `changed:${root}/docs/plans/checkout-redesign/card-form-validation.md`, path: `${root}/docs/plans/checkout-redesign/card-form-validation.md`,
    title: "card-form-validation.md", subtitle: "docs/plans/checkout-redesign", detail: "committed · +40", icon: "document", at: at(2 * H), age: "2h" });
  items.push({ kind: "changed", id: `changed:${root}/docs/plans/checkout-redesign/plan.md`, path: `${root}/docs/plans/checkout-redesign/plan.md`,
    title: "plan.md", subtitle: "docs/plans/checkout-redesign", detail: "committed · +12", icon: "document", at: at(4 * H), age: "4h" });
  const docs = ["README.md", "AGENTS.md", "CLAUDE.md", "docs/plans/checkout-redesign/card-form-validation.md", "docs/plans/checkout-redesign/plan.md"];
  for (const t of TOPICS) for (const n of ["design.md", "plan.md", "notes.md", "checklist.md", "brief.md", "README.md"]) docs.push(`docs/plans/${t}/${n}`);
  for (let i = 0; docs.length < 160; i++) docs.push(`docs/specs/2026-11-${String(10 + (i % 19)).padStart(2, "0")}-${TOPICS[i % TOPICS.length]}-${["design", "review", "audit"][i % 3]}.md`);
  docs.forEach((rel, i) => {
    const ms = (i === 0 ? 45 * 60_000 : (8 + i) * 24 * H);
    items.push({ kind: "markdown", id: `md:${root}/${rel}`, path: `${root}/${rel}`, title: rel.split("/").pop(), subtitle: rel.split("/").slice(0, -1).join("/"), detail: `${age(ms)} ago`, icon: "document", at: at(ms), age: age(ms) });
  });
  for (const it of f.inputs.list.items.filter((x) => x.kind === "screen")) items.push(it);
  f.inputs.list.items = items;
  f.inputs.list.counts = { changed: 48, markdown: 160, screen: 2 };
  // 6 review requests, 5 done worktrees.
  const s = f.inputs.suggest;
  const people = ["maya-k", "ravi-p", "lee-c", "ana-m", "tom-b", "kim-j"];
  people.forEach((who, i) => {
    const n = 930 + i;
    s.prs.push({ author: who, draft: false, head: `${who}/change-${n}`, headSha: `${n}`.repeat(10).slice(0, 40), mine: false, number: n, review: true,
      title: `Refund flow for saved cards, part ${i + 1} of the checkout redesign`, url: `https://github.com/acme/storefront/pull/${n}` });
  });
  ["KITE-44 Apple Pay button", "saved-cards-api", "apple-pay-spike", "MOSS-401 Card icons", "MOSS-402 Cart badge"].forEach((t, i) => {
    const [title, ...rest] = t.split(" ");
    s.items.push({ branch: title, detail: "clean up", dirty: 0, done: true, exists: true, here: false, icon: "branch", id: `wt:${main}/.worktrees/${title}`, kind: "worktree",
      path: `${main}/.worktrees/${title}`, pr: i < 2 ? { ci: null, number: 880 + i, state: i ? "closed" : "merged" } : null, subtitle: rest.join(" ") || title, title });
  });
  f.answer = null;
  return f;
}

for (const dev of ["mac", "phone"]) {
  const f = JSON.parse(readFileSync(join(HERE, `worktree-${dev}.json`), "utf8"));
  writeFileSync(join(HERE, `busy-${dev}.json`), JSON.stringify(grow(f), null, 1) + "\n");
  console.log(`busy-${dev}.json`);
}
