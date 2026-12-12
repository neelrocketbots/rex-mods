#!/usr/bin/env node
// The README's screenshots, from demo data: builds a throwaway world (repo
// acme/storefront, fake GitHub and Linear, a Rex server of its own; see
// screenshots/world.mjs), runs the real palette actions in it, and draws
// what each asked rex.ui.pick to show the way Rex's Mac palette looks.
// Headless Chrome takes the pictures, into docs/images/.
//   node scripts/screenshots.mjs [--keep] [--html]
//   --keep: leave the demo world in its temp folder; --html: write the pages too.
import { writeFileSync, mkdirSync, readFileSync, rmSync, existsSync } from "node:fs";
import { join, dirname } from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { build, cleanup } from "./screenshots/world.mjs";
import { palette, hero } from "./screenshots/render.mjs";
import { fake } from "../shared/test/helpers.mjs";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const OUT = join(ROOT, "docs", "images");
const CHROME = process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const keep = process.argv.includes("--keep"), html = process.argv.includes("--html");
if (!existsSync(CHROME)) { console.error(`No Chrome at ${CHROME} (set CHROME to its binary)`); process.exit(1); }

const w = await build({ log: (m) => console.error(`… ${m}`) });
const shots = {};
try {
  // Paths in the demo world read as if it lived in ~/Dev.
  const home = (x) => JSON.parse(JSON.stringify(x).replaceAll(w.root, "~/Dev/storefront"));
  // A busy machine misses ⌘E's 200 ms deadline and the title says so: not part of the picture.
  const last = (picks) => { const p = home(picks[picks.length - 1]); return { ...p, title: String(p.title ?? "").replace(" · loading", "") }; };
  console.error("… palettes");
  // ⌘E: this worktree (Mac and phone), a submenu, the main checkout and ~.
  const tab = (name, cwd) => {
    const r = w.rex(["window", "new", "-s", w.sid, name, "-c", cwd, "--focus=false"]).out;
    return r?.block_ids?.[0] ?? r?.initial_block_id ?? r?.block_id;
  };
  // The free-text pick shows Ask and Start when claude and codex are on PATH: fakes that do nothing.
  for (const p of ["claude", "codex"]) fake(w.d, p, "exit 0");
  const mainTab = tab("storefront", w.root), homeTab = tab("~", w.env.HOME);
  const menu = { limit: 11 }, phone = { limit: 8, phone: true };
  const workPick = last(await w.settle("work_open"));
  shots["work"] = palette(workPick, menu);
  shots["work-pr"] = palette(last(await w.settle("work_open", ["menu:pr"])), { selected: 0 });
  shots["work-files"] = palette(last(await w.settle("work_open", ["menu:files"])), { selected: 0 });
  shots["work-text"] = palette(last(await w.settle("work_open", ["text:apple pay button"])), { selected: 0 });  shots["work-main"] = palette(last(await w.settle("work_open", [], [], mainTab)), menu);
  shots["work-home"] = palette(last(await w.settle("work_open", [], [], homeTab)), menu);
  shots["work-phone"] = palette(last(await w.settle("work_open", [], ["remote=yes"])), phone);
  // The hero: the tabs' labels, a terminal behind, and ⌘E over it.
  const label = (k) => w.label(w.wts[k]);
  const term = [["~/Dev/storefront/.worktrees/MOSS-438 ❯ pnpm test card-form", "p"], [""], [" FAIL  src/checkout/CardForm.test.tsx:42", "x"],
    ["   expected \"Card number is too short\" to be in the document"], [" FAIL  src/checkout/validate.ts:18", "x"], [""], [" Tests  2 failed | 31 passed (33)"], [""],
    ["~/Dev/storefront/.worktrees/MOSS-438 ❯ ", "p"]];
  shots["hero"] = hero(["MOSS-438", "MOSS-441", "checkout-redesign", "MOSS-445", "MOSS-433"].map(label), term, workPick, menu);
} finally {
  w.stop();
}

// Each page: measured (its size in the title), then shot at twice the size.
const work = join(w.d, "shots");
mkdirSync(work, { recursive: true });
mkdirSync(OUT, { recursive: true });
const chrome = (args) => spawnSync(CHROME, ["--headless", "--disable-gpu", "--no-first-run", "--no-default-browser-check", "--hide-scrollbars",
  `--user-data-dir=${join(work, "profile")}`, "--force-device-scale-factor=2", "--default-background-color=00000000", ...args], { encoding: "utf8", timeout: 60_000 });
for (const [name, page] of Object.entries(shots)) {
  const file = join(work, `${name}.html`);
  writeFileSync(file, page);
  if (html) writeFileSync(join(OUT, `${name}.html`), page);
  const dom = chrome(["--window-size=1400,1200", "--dump-dom", `file://${file}`]).stdout;
  const [width, height] = JSON.parse((dom.match(/<title>(.*?)<\/title>/)?.[1] ?? "[0,0]").replace(/&quot;/g, '"'));
  if (!width || !height) throw new Error(`couldn't measure ${name}`);
  const png = join(OUT, `${name}.png`);
  rmSync(png, { force: true });
  const r = chrome([`--window-size=${width},${height}`, `--screenshot=${png}`, `file://${file}`]);
  if (!existsSync(png)) throw new Error(`no screenshot of ${name}: ${r.stderr}`);
  console.log(`${png.slice(ROOT.length + 1)}  ${width}x${height} pt, ${Math.round(readFileSync(png).length / 1024)} KB`);
}
if (keep) console.error(`demo world kept in ${w.d}`); else cleanup(w.d);
