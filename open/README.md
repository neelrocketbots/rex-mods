# open

⌘E's Files… ([`work`](../work)) in any Rex terminal, or "Open…" in the
command palette (`open_file`, no key of its own): a list of files to open, in three sources like the worktree palette (a row per source with its
count; pick one to see only that source, "← All" to go back).

- **Changed**: the terminal's worktree. Uncommitted files first, newest
  first (`uncommitted · M +12 −3`, `· A +40`, `· D −8`, `· R`, `· new`),
  then the files committed on the branch since its base
  (`committed · +5 −1`). The source row says what that base is
  (`vs slice-2-address-form`). The base is the one recorded in
  `git config branch.<b>.herdrBase`, else the base of the branch's PR (open,
  else merged: `vs foundation-cart-store · its PR merged`; a person's before
  a bot's, never a fork's), else origin's default branch. The PR comes from
  what the tab labels already looked up (`ql.json`) or open's own cache
  (`open-bases.json`); never asked while you wait: when it isn't known or is
  over 5 minutes old, a background `rxo base-refresh` asks `gh`, and until
  it answers the row says `vs master · looking up its PR`. A base branch
  (`master`, `main`, `dev`…, or origin's default) has no base: only its
  uncommitted files, even when a "sync master to flight/…" PR has it as
  head. Deleted files are
  listed; picking one says so.
- **Markdown**: the repo's `.md` files, tracked or not, plus the ignored
  `docs/superpowers/**` plans and specs, `CLAUDE.md` and `AGENTS.md`; never
  `node_modules/` or `.worktrees/`. Uncommitted ones first, then this
  work's own: docs naming its Linear issue (`…-reef-1137-…`) or its project
  (the `flight/` branch's, else the issue's as the labels' cache knows it),
  then the ones its branch changed; then `docs/superpowers/**`,
  `docs/flight/**`, `CLAUDE.md` and `AGENTS.md`, then the rest; each newest
  first. A committed file's age is its last commit (a fresh worktree's files
  all have the checkout's mtime), the others' their mtime ("being edited"
  under 2 minutes). Commit times are kept per worktree and HEAD
  (`open-md.json`), so only a new commit reads the log again.
- **On screen**: file paths printed in the terminal (screen and the last ~500
  lines of scrollback): `path`, `path:line`, `path:line:col`,
  `path(line,col)`, `at fn (path:l:c)`, `File "path", line N`, dot folders
  too (`.claude/rules/x.md`, `.worktrees/a/package.json`). Resolved against
  the terminal's folder, then the repo root; only files that exist; lowest
  on screen first; the detail is `:42`, or `on screen`. URLs and version
  numbers aren't paths.

Opening: markdown opens in its default app (macOS `open`). Changed and
on-screen files open in the editor from the settings at their line
(`zed path:12`), else its app (`open -a`), else the default app. From a Rex
app on another machine (an iPhone), or one Rex can't place, everything goes
through `rex open` on it, run in the terminal you asked from (the app
downloads the file through it); if that app refuses, the file opens
read-only in `less` in a pane beside the terminal, zoomed to fill the tab
for another device, and a one-row palette says so (`q` closes it). The
source rows say where a pick opens (`opens on Alex’s iPhone` from the phone),
and from the phone the title is the tab's label.

Editor setting, in `~/.config/rex-mods/config.json` (else herdr-mods.json):

```json
{ "editor": "zed" }
```

`zed`, `cursor`, `vscode`, `windsurf`, `sublime`, `webstorm`, `idea`, `nova`,
or `{ "name": "Helix", "command": ["wezterm", "start", "--", "hx", "{path}:{line}"] }`,
or `{ "name": "BBEdit", "app": "BBEdit" }`. None set: the default app for all.

It binds no key: ⌘E is the one key, and Rex's own ⌘R (Refresh Sessions)
is untouched.

Shell: `rxo help` (`rxo list --json`, `rxo open <path> --line N`). The CLI
is Rust (`src/`; install.sh builds it into `target/release`); `test/` runs it
with node --test.
