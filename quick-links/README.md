# quick-links

Each repo tab's state in its label, and its links (⌘E's Links… and Copy…,
or "Links…" in the command palette, `links_open`, no key of its own).

## Tab labels

Every Rex tab whose focused terminal is in a git repo gets a label like

```
MOSS-438 · #1221 ✓ approved · ↑2 ±3
```

- Name: the worktree's Linear issue (`KITE-44`), else its folder; a folder
  longer than 16 characters goes by its `flight/` branch's project
  (`flight · checkout redesign`, with the state before the project's words:
  `flight · #904 ◌ 6/14 · checkout redesign`, so the iPhone, which shows
  about 28 characters of a label, keeps the state), else loses its filler words (`and`, `the`) and
  is clipped to 16; in a main checkout, the repo (`rex-mods · ±8`), with the
  branch when it isn't the default one (`helmr · fix/x · ±7`).
- PR: `#n`, then `✓` all green, `✕ 1/14` failing, `◌ 6/14` running, then
  `approved` / `changes`; `draft`; `merged` / `closed` when done. No PR: the
  Linear issue's status (`In Progress`), or an open PR elsewhere in the org
  naming the issue (`api#55 ✓`). A done issue reads short:
  `done` for any completed state (Worktrees… says `done in Linear (Accepted)`),
  `Duplicate`, `Canceled`; next to an open PR too (`#12 ✓ · Duplicate`).
  Done (a merged or closed PR, or a done issue with no open PR) with nothing
  left to commit or push in a worktree: `· clean up`.
- Git: `↑` commits not pushed to `origin/<branch>` (never pushed: commits on no
  remote branch; no origin: none), `↓` commits there not here, `±`
  uncommitted files, each only when non-zero. `wt list` counts the same way.

A tab you named yourself is never relabelled. Only a tab with Rex's default
name (`Window 4c50cb16`), no name, the name `wt` gave it, or a label in this
format is changed; rename a tab and it stays yours until you clear its name.
Tabs outside git and terminals on another host are left alone.

The updater is `rex/labels.lua`, run by a LaunchAgent
(`com.rex-mods.labels`, `rex --autostart=false do labels.lua --all`; logs in
`~/Library/Logs/rex-mods/labels.log`). It never starts a Rex server: while
there's none it exits and launchd tries again every 30 s. It looks again on
tab, folder and program changes (and when an agent finishes a turn), every 20 s
for sessions in use and every minute for all; the log has a timed line per relabel,
lookup and failure (with why: `timed out after 30 s`, `exit 1`). Git counts are read each time;
PR, CI, review, Linear and previews come from a cache (`ql.json`, which
`wt`'s refresh writes PRs to as well, so labels and ⌘E agree) that one
background `ql refresh` at a time keeps (lookups asked for meanwhile are
queued for it): sessions in use follow short TTLs (CI running
30 s, open PR 1 min, merged 10 min), others at most every 5 min. A git call
or lookup that fails (a timeout, GitHub unreachable) changes nothing: the
label keeps its last good value, and the cache its last answer.

## Links…

The focused terminal's links (⌘E's Links… and Copy… are built from them), in order: "CI failing → run" (when red; from
the phone "CI failing → checks", the PR's checks page, which the GitHub app
shows itself where a signed-out browser 404s on a private repo's job), the
PR (its detail: `draft · CI 1/15 failing`, `CI passing · no review yet ·
→ slice-4` when stacked; where the base needs no review, what the reviews
say: `1 review requested`, `approved by @y`, `commented by @x`), PRs
elsewhere naming its issue, the Linear issue
and its project (or the `flight/` branch's project), the preview
(the PR's latest successful deployment), your pinned links, your other links,
the repo, **dev servers** (ports the tab's programs listen on, at the URL
the screen prints for that port, `https://local.storefront.test:8080`, else
`https://localhost:<port>` when the port answers TLS, else
`http://localhost:<port>`; not coding agents' own listeners such as Claude
Code's, nor ephemeral ports 49152 and up), **on screen** (http(s) URLs in
the terminal's screen and recent scrollback, newest first, eight at most,
titled by what they are: `PR #916 review`, `Actions job 802780472342`,
an Actions run's jobs as one row, `Actions run 61358984061 · 4 jobs`; API
endpoints, a dev server's own address and URLs a TUI cut short with `…` left
out; a URL Claude Code wrapped onto the next lines, with a newline and its
indentation, is joined when its line is as long as the longest around it and
the next line starts with the URL's rest); then "Re-run #912's failed
checks" (naming the tab) and "Open folder in <editor>" (not from another
device). The repo row opens the branch once it's pushed. From the phone the PR and issue rows have their
titles as subtitles and short details (`draft ✕ 1/15`), the title is the
tab's label (Rex runs the phone's action in the session's active tab, which
may not be the one it shows), and a re-run asks once more.
The title ends in `· loading` while a first lookup is on its way. A URL
opens with macOS `open` on this Mac, and with `rex open` in an app on
another device (the phone) or one `rex client ls` doesn't place (nothing
opens on this Mac for it). When that app refuses, the URL goes on its
clipboard instead, the way a terminal program copies (OSC 52 through the
terminal you asked from; Rex passes it to the apps showing that terminal, so
this Mac's clipboard gets it too), and a one-row palette says `Copied link ·
couldn't open it on Alex's iPhone`. Whether the iOS app puts it on the
phone's pasteboard is up to the app.

Your links, in `~/.config/rex-mods/config.json` (else herdr-mods.json):

```json
{ "links": { "acme/web": [{ "label": "Staging", "url": "https://staging.acme.dev/{branch}", "pin": true }] },
  "linear": { "workspace": "acme", "githubOrgs": ["acme"] } }
```

## ql

```
ql status [path] --json     everything above, for one folder
ql label [path]             the label text
ql links [path] --json      the palette's items
ql rerun [path]             gh run rerun --failed for the PR's failing runs
ql help
```

## Files

```
src/main.rs            the CLI ql (Rust; install.sh builds it into target/release)
src/                   format (pure rules), status (git + cache), lookup (gh, Linear, refresh), labels (which to set), probe (TLS), url
rex/quick-links.lua    the Links… action; install.sh writes rex/paths.lua next to it
rex/labels.lua         the label updater (rex do … --all, from the LaunchAgent)
test/                  node --test runs the built ql; e2e with fake gh/Linear, and against an isolated Rex server
```
