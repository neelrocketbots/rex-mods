import { test } from "node:test";
import assert from "node:assert/strict";
import { join } from "node:path";
import { readFileSync, existsSync, mkdirSync, writeFileSync } from "node:fs";
import { repo, put, fake, rxo, lines } from "./helpers.mjs";

// A fake program that logs its argv (one line, args joined by |) to <d>/<name>.log.
const logger = (d, name, code = 0) => fake(d, name, `printf '%s|' "$@" >> "${d}/${name}.log"; echo >> "${d}/${name}.log"; exit ${code}`);
const log = (d, name) => (existsSync(join(d, `${name}.log`)) ? readFileSync(join(d, `${name}.log`), "utf8").trim().split("\n") : []);

function world(settings) {
  const r = repo();
  put(join(r.dir, "src", "a.js"), lines(30));
  put(join(r.dir, "README.md"), "r\n");
  r.run("git add . && git commit -qm init");
  if (settings) { mkdirSync(r.env.REX_MODS_HOME, { recursive: true }); writeFileSync(join(r.env.REX_MODS_HOME, "config.json"), JSON.stringify(settings)); }
  // rex: client ls answers with a local and a remote client; open logs.
  fake(r.d, "rex", `if [ "$1" = client ]; then echo '{"clients":[{"client_id":"client:mac","principal":{"transport":"unix"}},{"client_id":"client:phone","principal":{"transport":"tcp"}}]}'; exit 0; fi
printf '%s|' "$@" >> "${r.d}/rex.log"; echo >> "${r.d}/rex.log"`);
  r.env.REX_BIN = join(r.d, "bin", "rex");
  return r;
}

// editorOf/editorArgv: Rust unit tests (open/src/editor.rs).

test("list outside a repo: no changed or markdown; the screen file feeds On screen", () => {
  const r = world();
  put(join(r.d, "plain", "f.py"), "x\n");
  put(join(r.d, "screen.txt"), "Traceback\n  File \"f.py\", line 7, in x\n");
  const o = rxo(["list", "--cwd", join(r.d, "plain"), "--screen-file", join(r.d, "screen.txt"), "--json"], { cwd: r.d, env: r.env });
  assert.equal(o.code, 0, o.stderr);
  assert.equal(o.out.root, null);
  assert.deepEqual(o.out.counts, { changed: 0, markdown: 0, screen: 1 });
  assert.equal(o.out.items[0].line, 7);
});

test("list captures the terminal through rex; a failed capture is an empty screen", () => {
  const r = world();
  fake(r.d, "rex", `[ "$1" = capture ] && echo "${r.dir}/src/a.js:9"`);
  const o = rxo(["list", r.dir, "--session", "s1", "--block", "b1", "--json"], { cwd: r.d, env: r.env });
  assert.equal(o.code, 0, o.stderr);
  assert.equal(o.out.root, r.dir);
  assert.equal(o.out.counts.screen, 1);
  fake(r.d, "rex", "exit 3");
  const f = rxo(["list", r.dir, "--session", "s1", "--block", "b1", "--json"], { cwd: r.d, env: r.env });
  assert.equal(f.code, 0, f.stderr);
  assert.equal(f.out.counts.screen, 0);
});

test("open: code in the configured editor at the line", () => {
  const r = world({ editor: "zed" });
  logger(r.d, "zed");
  const a = join(r.dir, "src", "a.js");
  const o = rxo(["open", a, "--line", "12", "--kind", "changed", "--json"], { cwd: r.d, env: r.env });
  assert.equal(o.code, 0, o.stderr);
  assert.deepEqual(o.out, { path: a, how: "editor", editor: "Zed" });
  assert.deepEqual(log(r.d, "zed"), [`${a}:12|`]);
});

test("open: markdown in the default app through macOS open, not rex open", () => {
  const r = world({ editor: "zed" });
  logger(r.d, "zed");
  logger(r.d, "open");
  const md = join(r.dir, "README.md");
  const o = rxo(["open", md, "--kind", "markdown", "--client", "client:mac", "--json"], { cwd: r.d, env: r.env });
  assert.equal(o.code, 0, o.stderr);
  assert.equal(o.out.how, "default");
  assert.deepEqual(log(r.d, "open"), [`${md}|`]);
  assert.deepEqual(log(r.d, "rex").filter((l) => l.includes("open")), []);
  assert.deepEqual(log(r.d, "zed"), []);
});

test("open: macOS open failing falls back to rex open", () => {
  const r = world();
  logger(r.d, "open", 1);
  const md = join(r.dir, "README.md");
  const o = rxo(["open", md, "--kind", "markdown", "--json"], { cwd: r.d, env: r.env });
  assert.equal(o.out.how, "rex", o.stderr);
  assert.deepEqual(log(r.d, "rex"), [`open|${md}|`]);
});

test("open: no editor set means the default app; herdr-mods' editor setting counts", () => {
  const r = world();
  logger(r.d, "zed");
  logger(r.d, "open");
  const a = join(r.dir, "src", "a.js");
  const o = rxo(["open", a, "--line", "3", "--json"], { cwd: r.d, env: r.env });
  assert.equal(o.out.how, "default");
  assert.deepEqual(log(r.d, "open"), [`${a}|`]);
  mkdirSync(r.env.HERDR_APP_HOME, { recursive: true });
  writeFileSync(join(r.env.HERDR_APP_HOME, "herdr-mods.json"), JSON.stringify({ editor: "zed" }));
  assert.equal(rxo(["open", a, "--line", "3", "--json"], { cwd: r.d, env: r.env }).out.how, "editor");
});

test("open: editor CLI failing or missing falls back to open -a, then rex open", () => {
  const r = world({ editor: "zed" });
  logger(r.d, "zed", 1);
  logger(r.d, "open");
  const a = join(r.dir, "src", "a.js");
  const o = rxo(["open", a, "--line", "3", "--json"], { cwd: r.d, env: r.env });
  assert.deepEqual(o.out, { path: a, how: "app", editor: "Zed" });
  assert.deepEqual(log(r.d, "open"), [`-a|Zed|${a}|`]);

  const m = world({ editor: { name: "Nope", cli: "no-such-editor-cli", app: "Nope" } });
  logger(m.d, "open", 1);
  const b = join(m.dir, "src", "a.js");
  const o2 = rxo(["open", b, "--json"], { cwd: m.d, env: m.env });
  assert.equal(o2.out.how, "rex", o2.stderr);
  assert.deepEqual(log(m.d, "rex"), [`open|${b}|`]);
});

test("open: a client on another machine always gets rex open -C", () => {
  const r = world({ editor: "zed" });
  logger(r.d, "zed");
  const a = join(r.dir, "src", "a.js");
  const o = rxo(["open", a, "--line", "3", "--client", "client:phone", "--json"], { cwd: r.d, env: r.env });
  assert.equal(o.code, 0, o.stderr);
  assert.equal(o.out.how, "rex");
  assert.deepEqual(log(r.d, "rex"), [`-C|client:phone|open|${a}|`]);
  assert.deepEqual(log(r.d, "zed"), []);
  // A local client: the editor as usual.
  assert.equal(rxo(["open", a, "--client", "client:mac", "--json"], { cwd: r.d, env: r.env }).out.how, "editor");
});

// L5: a failed client lookup used to count as this Mac.
test("open: a client rex can't place isn't this Mac: rex open -C, never the editor here", () => {
  const r = world({ editor: "zed" });
  logger(r.d, "zed");
  const a = join(r.dir, "src", "a.js");
  const o = rxo(["open", a, "--client", "client:unlisted", "--json"], { cwd: r.d, env: r.env });
  assert.equal(o.out.how, "rex", o.stderr);
  assert.deepEqual(log(r.d, "rex"), [`-C|client:unlisted|open|${a}|`]);
  assert.deepEqual(log(r.d, "zed"), []);
});

test("open: a deleted file is an error naming it", () => {
  const r = world({ editor: "zed" });
  const o = rxo(["open", join(r.dir, "gone.js"), "--json"], { cwd: r.d, env: r.env });
  assert.equal(o.code, 1);
  assert.equal(o.out.error, "gone.js was deleted");
});

test("open: rex open failing is an error", () => {
  const r = world();
  fake(r.d, "rex", "echo 'no client connected' >&2; exit 1");
  logger(r.d, "open", 1);
  const o = rxo(["open", join(r.dir, "README.md"), "--kind", "markdown", "--json"], { cwd: r.d, env: r.env });
  assert.equal(o.code, 1);
  assert.match(o.out.error, /no client connected/);
});

test("open: a device that refuses rex open gets the file in less in a pane, zoomed, and is told", () => {
  const r = world();
  fake(r.d, "rex", `if [ "$1" = client ]; then echo '{"clients":[{"client_id":"client:phone","info":{"label":"Alex’s iPhone"},"principal":{"transport":"tcp"}}]}'; exit 0; fi
printf '%s|' "$@" >> "${r.d}/rex.log"; echo >> "${r.d}/rex.log"
case " $* " in *" open "*) echo 'Error: Rex for iOS is not accepting actions.' >&2; exit 1;; *" split "*) echo '{"block_ids":["block:less"]}';; esac`);
  const a = join(r.dir, "src", "a.js");
  const o = rxo(["open", a, "--line", "7", "--client", "client:phone", "--session", "s1", "--block", "b1", "--json"], { cwd: r.d, env: r.env });
  assert.equal(o.code, 0, o.stderr);
  assert.equal(o.out.how, "pane");
  // The phone keeps showing the pane it had: the less pane fills the tab,
  // and a one-row notice says where the file went.
  assert.deepEqual(log(r.d, "rex"), [`-C|client:phone|open|${a}|`, `split|-s|s1|-b|b1|--split=right|--json|--|less|-R|+7g|${a}|`, "zoom|-s|s1|block:less|--on|"]);
  assert.equal(o.out.notice, "Opened a.js read-only in a pane · q closes it");
  assert.equal(o.out.opened, "Couldn't open it on Alex’s iPhone");

  // Without a block to split beside, the refusal is the error.
  const o2 = rxo(["open", a, "--client", "client:phone", "--json"], { cwd: r.d, env: r.env });
  assert.equal(o2.code, 1);
  assert.match(o2.out.error, /not accepting actions/);
});

// The iPhone downloads a file through a terminal (REX_BLOCK); from a palette
// action rex open runs in none, so it's given the asking one.
test("open: rex open on the phone runs in the asking terminal", () => {
  const r = world();
  fake(r.d, "rex", `if [ "$1" = client ]; then echo '{"clients":[{"client_id":"client:phone","principal":{"transport":"tcp"}}]}'; exit 0; fi
echo "$REX_BLOCK|$*" >> "${r.d}/rex.log"`);
  const md = join(r.dir, "README.md");
  const o = rxo(["open", md, "--kind", "markdown", "--client", "client:phone", "--session", "s1", "--block", "block:b1", "--json"], { cwd: r.d, env: r.env });
  assert.equal(o.code, 0, o.stderr);
  assert.deepEqual(log(r.d, "rex"), [`block:b1|-C client:phone open ${md}`]);
});


test("list --client: whether the app that asked is on another device, and its name", () => {
  const r = world();
  fake(r.d, "rex", `if [ "$1" = client ]; then echo '{"clients":[{"client_id":"client:mac","principal":{"transport":"unix"}},{"client_id":"client:phone","info":{"label":"Alex’s iPhone"},"principal":{"transport":"tailscale"}}]}'; exit 0; fi`);
  const phone = rxo(["list", "--cwd", r.dir, "--client", "client:phone", "--json"], { cwd: r.d, env: r.env });
  assert.deepEqual([phone.out.remote, phone.out.device], [true, "Alex’s iPhone"], phone.stderr);
  const mac = rxo(["list", "--cwd", r.dir, "--client", "client:mac", "--json"], { cwd: r.d, env: r.env });
  assert.deepEqual([mac.out.remote, mac.out.device], [false, null]);
  assert.equal(rxo(["list", "--cwd", r.dir, "--json"], { cwd: r.d, env: r.env }).out.remote, false, "a script: this Mac");
});
