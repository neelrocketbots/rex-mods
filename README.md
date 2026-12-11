# rex-mods

Add-ons for [Rex](https://www.superlogical.com/rex), the terminal multiplexer,
built around one git worktree per Linear issue. One key, ⌘E, and live tab
labels show where each piece of work stands (PR, CI, review, Linear and
git) and get you to it, its links or its files, from the Mac or the Rex
iPhone app.

![Rex tab bar whose labels read "MOSS-438 · #912 ✕ 2/14 · ↑1 ±3", "MOSS-441 · #915 ✓ approved", "flight · #904 draft ◌ 6/14 · checkout redesign", "MOSS-445 · In Progress · ↑2 ±3" and "MOSS-433 · merged · clean up"](docs/images/tab-labels.png)

<sub>Rendered from demo data by `scripts/screenshots.sh`.</sub>

## Keys

| Key | What it does |
| --- | --- |
| ⌘E | **Work…** ([`work`](work)): one menu for this tab's work. Its rows never move. |
| ⌘W | Rex's Close. For 14 days after installing it asks once first ("Worktrees and links are on ⌘E now"). |
| ⌘R, ⌘L | Rex's own again (Refresh Sessions, and nothing). |

**⌘E's menu** is categories only, in this order everywhere. A category with
nothing in it is hidden, and nothing else ever moves:

| Row | What's inside |
| --- | --- |
| Needs you… | **`~` only**, first, hidden when nothing is waiting: worktrees with failing CI, changes requested or approved and green (↩ goes to the tab), then **Merged…**: **All merged** and one row per worktree, each removed only after a confirm |
| Worktrees… | one row per worktree (name, its issue or PR, CI or `±n`), the main checkout after them, a project's missing tabs, each review request to check out, and **Done…** (merged, closed and empty worktrees). In `~`: every known repo's |
| Files… | uncommitted files, files on screen (`file:line`, opened at the line in your editor), docs the branch touched, the branch's other files by when they changed, the repo guides, and **Older docs…** |
| PR #912… | the PR itself first (↩ opens it), then **the next step** when there is one, each failing run (↩ shows its log in a pane), Re-run failed, Checks, then the other PRs. In the main checkout, a branch without a PR and `~`: **PRs…** |
| Issues… | one row per Linear project first (yours: it holds one of your open issues, or has a worktree on its `flight/` branch; not finished ones): ↩ goes to its tab, opens the tab, or, with no worktree yet, asks once and creates `.worktrees/<project>` on `flight/<project>` (tracking origin's branch when origin has it, else a new local branch from the base; never pushed). Then one row per issue, naming its project: ↩ creates its worktree, goes to it, or opens Linear. Its detail counts both: `3 proj · 4 iss` |
| Open in Zed | opens the folder at once (your editor's name). In `~`: **Open in Zed…** asks which repo or worktree |
| Links… | the preview, issue, project, repo, dev servers and URLs on screen |
| Copy… | the same links, the PR and the failing runs, as a copy |

**The next step** is one row in the PR category, and its detail says what it is: `↑3 · no PR` (a draft PR: it pushes, then opens a draft, after a confirm naming the branch and base), `↓12 · sync` (merges the base into the branch, after a confirm; it stops on a conflict and never forces), `ready` (approved and green: ↩ opens the PR, ⌘E never merges) or `merged` (removes the worktree, branch and tab after a confirm). A failing check comes first: its log is the step.

The cursor starts on the first real row of a panel, and its **back row**
(the tab's name, `back · ..`) is last. Typing at the top narrows the
categories; typing anywhere else (or text that matches no row) opens the
free-text pick below. Esc closes.

![⌘E in worktree MOSS-438: Worktrees…, Files…, PR #912…, Issues…, Open in Zed, Links… and Copy…, each with a count and the state that needs you](docs/images/work.png)

![PR #912…: the PR, each failing run, Re-run failed, Checks, the other PRs, then back](docs/images/work-pr.png)

![Files…: uncommitted files, files on screen, then docs and the rest](docs/images/work-files.png)

![⌘E in the main checkout storefront: the same categories, PRs… with a review request first](docs/images/work-main.png)

![⌘E in a tab outside any repo (~): Needs you… first, then Worktrees… of every repo, PRs…, Issues… and Open in Zed…](docs/images/work-home.png)

### Type to find, create, run or ask

Text that matches no category goes to a second pick whose first rows are
what it matched: every row of every panel is findable by its title or
handle, and an existing name (a worktree's folder, branch or issue ID) goes
to that worktree, never to "new". Then come actions that fit the *shape* of
the text:

| You typed | Rows, in order |
| --- | --- |
| `MOSS-450`, `#912` | new worktree · open it · Ask |
| `src/checkout/CardForm.tsx:42` | open at the line · Find files · Ask |
| `pnpm test card-form` | Run in a new pane · Start Claude · Ask |
| `open a pane running pnpm test` | Do · Start Claude · Ask · Run as typed |
| `why does lint fail on #912?` | Ask Claude · Start Claude · Ask Codex · Start Codex · Do · Find issues |
| `apple pay button` | Start Claude · Ask Claude · Codex · Do · new worktree |

![Typed "apple pay button": Start Claude, Ask Claude, Codex, Do and a new worktree, then back](docs/images/work-text.png)

- **An issue ID** that isn't one of your open issues is looked up in Linear
  (one request, 3 s at most), so its row shows the title and state.
- **Run** runs the command in a new pane below this tab's terminal, after a
  confirm that shows it in full (a long one is shown editable). Nothing is
  typed into your terminal, because Rex can't tell whether its line already
  holds text. It refuses when the tab's foreground program isn't a shell.
- **Ask** (Claude or Codex) answers once, **read-only**, in a pane beside the
  terminal (in [leaf](https://github.com/DeepanshuMishraa/leaf) when installed).
  Claude runs with `--restricted`, `--safe-mode`, no MCP, a tool allowlist
  (`Read`, `Grep`, `Glob` and `gh run view|pr view|pr diff`), `dontAsk`, a
  $0.50 cap and a 120 s limit; Codex with `exec --sandbox read-only
  --ephemeral`. The question goes on stdin with this tab's rows and the last 60
  lines of its screen, with tokens and keys replaced by `[redacted]`.
- **Start** opens the interactive `claude` or `codex` in a pane in this
  worktree with the same context; your own permission settings apply inside
  it.
- **Do** asks Claude (haiku, no tools) to pick **one** row of this list, or
  one of five generic Rex actions (split a pane, open a tab or a session,
  focus a tab, zoom), and then **always** shows it for a confirm, on the Mac
  too. Claude never supplies arguments for a row: the row's own action runs
  through `work act`. A folder must be one of this repo's, a command one clean
  line (200 characters, no secret), a session name plain, and tab names are
  resolved by Rex itself.

Settings (`~/.config/rex-mods/config.json`), all optional:

```json
"claude": { "enabled": true, "send_screen": false,
            "models": { "ask": "sonnet", "do": "haiku" },
            "ask_budget_usd": 0.5 },
"codex":  { "enabled": true }
```

`"enabled": false` removes the rows. `"send_screen"` (off unless set) sends
the tab's last screen with Ask, Start and Do, credentials redacted; off, the
rows made from the screen (its links, its files) stay home too. Each is
also hidden when its program isn't on `PATH`.

The palettes ⌘E replaced stay in the command palette with no key, their
args as before: `worktree_open` (Worktree: New or Open…), `links_open`
(Links…) and `open_file` (Open…).

**Tab labels** ([`quick-links`](quick-links)): a background updater keeps
each repo tab's label current, for example
`KITE-44 · #962 ◌ 6/14 · ↑2 ±3`. It shows `✓` green, `✕` failing and
`◌` running, `↑` unpushed commits, `↓` commits to pull, `±` uncommitted
files, and `· clean up` once the work is merged or done. When git or GitHub
doesn't answer, a label keeps its last good value. A tab you rename yourself
is never touched. A `● ` leads the label of a tab whose PR starts failing,
is asked for changes, becomes ready or is merged, until you open that tab (never on
a tab you're on, and never the first time a tab is seen). `"notify": false` in
`config.json` turns it off; `"notify": { "events": { "merged": false } }` turns one event off.

## From the iPhone

⌘E's menu is in the Rex iPhone app's command palette as **Work…**. A link
opens in the phone's browser or app, and a file in the phone's viewer.
This needs **Remote Control** on in the iPhone app (Settings > General). If
the phone refuses, a link goes to its clipboard instead and a one-row
palette says so, and a file shows read-only in a pane beside the terminal,
zoomed to fill the tab (`q` closes it). Nothing meant for the phone opens
on the Mac.

Rex runs a phone's palette action in the session's **active tab**, which
isn't always the tab the phone shows. So on the phone:
- **Other tab…** is the last row ("rows act on this tab · tap for
  another"). Tapping it lists every tab; picking one makes the rows about
  that tab.
- Rows are shorter, and there's no Open in Zed or localhost row. Ask, Start and Do name the tab first.
- Anything that changes something (re-run, start or check out a worktree,
  open a tab, a leaf pane) asks once more, naming the tab: `Re-run #912's
  failed checks?` · `in MOSS-438 · lint, typecheck`.

Before acting, `work act` checks the row's tab again: the terminal is still
in it, in the same folder, on the same branch, and for a re-run the PR's
head and failed runs are the ones shown. If not, it says why and offers to
make the list again.

![⌘E on the phone in MOSS-438: the same categories with shorter rows, and Other tab… last](docs/images/work-phone.png)

## Install

```sh
git clone https://github.com/neelrocketbots/rex-mods ~/Dev/rex-mods
cd ~/Dev/rex-mods
sh install.sh                 # every unit
sh install.sh worktree open   # or some
sh install.sh --uninstall     # take it all out (or name units)
```

`install.sh` does the following:
- Builds the CLIs (`cargo build --release`) and links each unit's (`wt`, `ql`, `rxo`, `work`) from `target/release`
  into `~/.local/bin`.
- Adds a few tagged lines to `~/.config/rex/init.lua`: a `require` per unit,
  ⌘E, and the ⌘W guard with its last day (install day + 14; a later
  install keeps that day, and drops the guard once it's past). It removes
  the keys older versions bound (⌘W, ⌃⌘W, ⌘L, ⌘R, ⇧⌘R), so Rex's own come
  back. The file is backed up first, and the lines are never added twice
  and are removed again if `rex config check` fails.
- `--uninstall` takes every tagged line out (⌘E and the guard too), so
  nothing of Rex's stays moved.
- Reloads Rex.
- For quick-links, starts the label updater as a LaunchAgent
  (`com.rex-mods.labels`).

Rex runs the Lua straight from this folder and the CLIs from
`target/release`, so `cargo build --release` puts a change to the Rust live.
After changing Lua, run `rex config reload`. After changing `labels.lua`,
run `launchctl kickstart -k gui/$(id -u)/com.rex-mods.labels`.

Needs macOS, Rex 1.0+, Rust (to build; [rustup](https://rustup.rs)), `git`,
and `gh` signed in. The only crates are `serde` and `serde_json`. The CLIs
are Rust: each answers from its cache in about 60–190 ms and ⌘E opens in
about 270 ms on a busy Mac. Node isn't needed to run them.

## Settings

Settings live in `~/.config/rex-mods/config.json`. Every key is optional. If
the file doesn't exist, herdr-mods' `~/.config/herdr-app/herdr-mods.json` is
read instead.

```jsonc
{
  "linear": {
    "workspace": "your-linear-workspace",
    "githubOrgs": ["your-github-org"],          // only these repos get Linear
    "projectBranchPrefixes": ["flight/"],        // a branch naming a Linear project
    "issueStates": ["started", "unstarted"]      // default: every open state (also "triage", "backlog")
  },
  "editor": "zed",                               // or "cursor", "vscode", … or { "name", "command": [..., "{path}"] }
  "links": { "owner/repo": [{ "label": "Staging", "url": "https://…/{branch}", "pin": true }] }
}
```

A word in a branch name counts as a Linear issue ID only when its team key
is one of the workspace's teams, which are looked up once a day. That way
`http-client-4` or `release-v1-6-0` aren't read as issues.

**Linear API key** (optional): put a personal API key in `$LINEAR_API_KEY`
or in the Keychain under `rex-mods-linear`. herdr-mods' `herdr-mods-linear`
entry still works as a fallback.

```sh
security add-generic-password -a "$USER" -s rex-mods-linear -w
```

Without a key, Linear rows say so, and everything else works.

## Where things live

| What | Where |
| --- | --- |
| Settings, per-repo choices | `~/.config/rex-mods/` |
| Lookups (issues, PRs, CI, markdown times) | `~/Library/Caches/rex-mods/` (safe to delete) |
| Tab label state | `~/.local/state/rex-mods/tabs.json` |
| Label updater log | `~/Library/Logs/rex-mods/labels.log` |
| Rex config lines | `~/.config/rex/init.lua` (tagged `rex-mods`), backups next to it |

## Troubleshooting

- **A palette says "couldn't open … Turn on Remote Control"**: the app that
  asked doesn't accept actions. Turn on Settings > General > Remote Control in
  that Rex app. On the Mac, links and files open with macOS `open` and don't
  need it.
- **Labels stopped updating**: check the log above. Then run
  `launchctl kickstart -k gui/$(id -u)/com.rex-mods.labels`.
- **Linear rows are empty**: the row says why, for example no key, a
  refused key, or a repo outside `githubOrgs`.
- **Stale PR or CI state**: lookups refresh in the background, within about
  a minute. Deleting `~/Library/Caches/rex-mods/` forces a fresh start.

## Development

```sh
sh scripts/check.sh           # the full check, what CI runs: fmt, clippy, cargo test, all tests, Lua loads in Rex and lint, shellcheck, JSON
sh scripts/check.sh --quick   # for every commit: the same without the three big test files and the speed test
npm test                      # builds the CLIs, then the black-box tests, one file at a time
cargo test            # the Rust unit tests
sh scripts/screenshots.sh   # the README's images in docs/images/, from demo data
```

The full check takes about 3 minutes on a busy Mac. It runs clippy, `cargo test`
and the black-box test files side by side once the release build is done, then the
wall-clock tests (`*.serial.test.mjs`: ⌘E's speed, the sources' deadlines) one at a time on a
quiet machine, so a limit there is never missed because of load. The quick check
leaves out `work/e2e`, `worktree/e2e`, `work/safety` and the speed test (about
60% of the test time); run the full check before a merge. Each test file
builds its demo repo once and copies it per test, so a test never sees
another's changes.

The Lua is checked with lua-language-server (`brew install lua-language-server`) against `types/rex.lua`, our stub of Rex's Lua API, using `.luarc.json`; any warning fails `check.sh`.

The CLIs are one Cargo package: `shared/src` is the library every unit
uses, and each unit's binary is in its own folder (`worktree/src` is `wt`,
`quick-links/src` is `ql`, `open/src` is `rxo`, `work/src` is `work`).
`work now` asks `wt suggest`, `ql links` and `rxo list` at once (each
answers from its cache, never the network) and builds ⌘E's whole answer,
Mac and phone wording included; `work/rex/work.lua` only gathers the tab,
shows the views and hands each row's action to `work act`. `work text` builds the
free-text pick, `work find` its file and issue results, `work pane` is the program
in Ask's pane; none of them runs a model while ⌘E opens (a model runs only when
you pick Ask, Start or Do). Its fixtures
(`work/test/fixtures`, from the demo world by `work/test/fixtures.mjs`) are
checked by `cargo test` and fed to the Lua tests. The tests under
`*/test/*.test.mjs` run the built binaries as black boxes with fake `gh`, Linear, `rex open` and macOS `open` on `PATH`;
the pure rules have Rust unit tests next to their code. Node is the test
runner: `npm test`, `scripts/check.sh` and `scripts/screenshots.sh` need it,
and nothing else does.

`scripts/screenshots.sh` builds a throwaway repo (`acme/storefront`) with
fake `gh` and Linear answers, runs ⌘E in a Rex server of its own (a
worktree tab, the main checkout, `~` and the phone) and draws what it was
asked to show. It needs `rex` and Google
Chrome (or `CHROME=<binary>`).

`shared/` holds the code more than one unit uses: settings, Linear, GitHub,
CI, opening links and files, the Rex CLI, and tab state (`shared/src`), and
the Lua every unit loads (`shared/rex`).

The Rex tests start their own Rex server on a temporary socket. They never
touch the Rex app's sessions, and they fake `rex open`, macOS `open` and the
clipboard, so nothing opens on your screen.

## See also

Other add-ons for Rex that do something different:

- [leaf](https://github.com/DeepanshuMishraa/leaf): read markdown, PDFs and
  web pages in the terminal, rendered, so they show in a Rex pane on the
  phone too.
- [rex-mods by dawson-design](https://github.com/dawson-design/rex-mods): a
  PR list that hands reviews to Claude, and Claude on a schedule.
- [RexAgentRestore](https://github.com/pattont/RexAgentRestore) and
  [rexume](https://github.com/Entwining/rexume): bring Claude sessions back
  after a restart.

## License

Apache-2.0 (see [LICENSE](LICENSE) and [NOTICE](NOTICE)).
