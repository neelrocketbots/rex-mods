# worktree

One git worktree per Linear issue, PR or branch, at `<repo>/.worktrees/<name>`,
each in its own tab of the repo's Rex session. The same rules as herdr-mods'
issue-worktree, so worktrees made by either look the same.

- **Rex**: ⌘E's Worktrees… ([`work`](../work)), or "Worktree: New or
  Open…" in the command palette (`worktree_open`, no key of its own), in any
  terminal of a repo or one of its worktrees. The list starts with one row
  per source (Worktrees, Linear issues, Pull requests, Projects, with counts
  and what picking does): pick one to see only that source, "← All" to go
  back. Linear issues and Projects only show in repos whose GitHub owner is
  in `linear.githubOrgs`, Pull requests only in repos with a GitHub origin; a source row says why it's empty or old (`no Linear
  API key (see README)`, `GitHub unreachable · 12m old`). Pull requests are
  yours and those asking for your review (no bots), newest first
  (`review · @dana-p · 2d`). Projects groups the worktrees
  (and your issues without one) by Linear project, from the issue in the
  branch or folder name or a `flight/<slug>` branch (`N worktrees · ends Fri`
  when the target date is near; a project not looked up yet is under "No
  project", marked `…`); pick a project for "Open all worktrees" (its
  existing worktrees that have no tab, not the finished ones: `opens
  KITE-44 · 2 done not shown`; nothing is created; from the phone it asks
  once more), "Open project in
  Linear" (opened as Links… opens links, the phone's clipboard fallback
  included) and its rows. A worktree row is its issue ID with the issue's title
  (else its folder and branch), and shows what's known without waiting on
  the network: `here · In Review · #1221 ✓ · ±3` (the current tab, or `tab`
  when it has one in any session, Linear status, PR and CI, uncommitted
  changes). The current tab comes first, then those with a tab; finished
  ones last, in the tab label's words: a merged or closed PR alone
  (`#961 merged`, no Linear state beside it), else a done issue
  (`done in Linear (Accepted)`, `Duplicate`), then `clean up` once nothing
  is uncommitted; `merged into main` for a local merge, and `no commits`
  marks an untouched branch. The main
  checkout is a row too. An issue or PR
  that already has a worktree is that worktree's row, not a row of its own.
  Project views mark and order their rows as All does. The confirm button
  says what a pick does: `Open`, `Create`, `Check out` in a source's own
  view, `Go` where rows mix (All, Projects). A source's view is titled
  view first (`Worktrees · storefront`). From the phone the details are
  shorter (`merged · clean up`, `done`, `review · 5h`), with the PR's number
  first in the subtitle and a PR's author last.
  Typed text that matches nothing is a new branch. Rex's own ⌘W stays
  Close (see the main README for its 14-day reminder). Pick a worktree, one of your
  open Linear issues, an open PR, or type a branch name.
- **Shell**: `wt help`.

## What creating does

| You pick | Branch | Folder | Base |
| --- | --- | --- | --- |
| Issue `MOSS-438` | `MOSS-438` | `.worktrees/MOSS-438` | its Linear project's `origin/flight/<slug>` when origin has one, else `origin/master` |
| PR `#712` | the PR's own branch, tracking origin's | last part of it | the PR's base |
| `hotfix/REEF-140` | `hotfix/REEF-140` | `.worktrees/REEF-140` | `origin/master` |
| `flight/cart-polish`, origin has it | that branch, tracking origin's (`tracks: true`) | `.worktrees/cart-polish` | `origin/master` (where its work lands) |

`origin/master` is `origin/main` in a repo that has no master. The base is
fetched first and recorded in `git config branch.<b>.herdrBase` (the key
issue-worktree uses). `.worktrees/` goes in `.git/info/exclude` unless the
repo ignores it. Untracked `.env*` files at the root are copied. An existing
worktree is opened as it is. A typed branch that origin already has (a
remote-tracking ref here, else origin's own answer) is checked out tracking
it, never started new from the base; with none, it's a new local branch,
never pushed. `--expect-tracking yes|no` creates only while origin still
has it (yes) or hasn't (no), as the list showed.

Then its tab opens: a tab whose terminal is already in that worktree is
reused, in any session (yours may be called `dev`); else a new one, named
after the worktree folder, in the repo's session (named after the repo
folder, created when missing). A new tab is noted in
`~/.local/state/rex-mods/tabs.json`, so quick-links may add state to its
label (a name you type yourself is left alone). "After creating" choices, per repo:

```sh
wt after                       # show
wt after --setup 'pnpm install' --agent on   # run setup, then claude, in the new tab
wt after --setup off --agent off --env off
```

## Upkeep (`wt`, or ask Claude)

```sh
wt list                          # changes, ↑ unpushed ↓ behind, PR + CI, Linear, merged
wt sync MOSS-438 --merge         # or --rebase (a pushed branch needs --yes)
wt push MOSS-438                 # sets upstream; never forced
wt rename MOSS-438 fix/MOSS-438 --move
wt remove MOSS-438               # shows what would go and a plan token
wt remove MOSS-438 --yes --plan <token>
wt cleanup-merged                # merged PR, clean, nothing unpushed
wt cleanup-merged --yes --plan <token>
```

Removing closes the worktree's tab after the worktree is gone (only its pane
when the tab holds other work too). An idle shell doesn't block it; other
programs running in it are named in the dry run and stopped on `--yes`.
`--yes` alone is enough for a clean, pushed worktree; anything that would
lose work needs the dry run's `--plan` token, and a token that no longer
matches (new changes since) stops it.

## Files

```
src/main.rs         the CLI wt (Rust; install.sh builds it into target/release)
src/                its modules: parse (pure rules), projects (the Projects source), git, create, suggest (+ cache), upkeep, rex, repos
                    (Linear, GitHub, settings and the Rex CLI come from ../shared/src)
rex/worktree.lua    the palette action; install.sh writes rex/paths.lua next to it
test/               node --test runs the built wt; e2e on throwaway repos with a local bare origin and fake gh/Linear, and against an isolated Rex server
```

Suggestions come from a cache (`~/Library/Caches/rex-mods`: issues and PRs
2 minutes, uncommitted counts 1 minute) refreshed in the background, so the
palette opens at once and never waits on the network or `git status`. On a
cold cache the Linear and PR rows say "loading…" (pick one to look again)
and a worktree whose counts aren't in yet shows "…"; while a refresh runs
over answers older than 5 minutes the title ends in "· updating".
