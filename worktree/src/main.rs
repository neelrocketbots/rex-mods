// wt: one git worktree per Linear issue, PR or branch. Run wt help.
use serde_json::{json, Map, Value};

use rexmods::config::{after_for, known_repos, remember_repo, save_after};
use rexmods::open::{at_of, client_of, copied_words, open_for, Client};
use rexmods::sys::{now_ms, set_deadline, Error, Res};
use rexmods::util::{js_string, pretty, s, truthy};

mod create;
mod git;
mod parse;
mod projects;
mod repos;
mod rex;
mod suggest;
mod upkeep;

use crate::git::{basename, cwd, guess_setup, repo_of, resolve_worktree, Repo};
use crate::parse::{folder_label, list_lines, wrap_for_tab};

const HELP: &str = "wt: one git worktree per Linear issue, PR or branch (<repo>/.worktrees/<name>)

  wt suggest [text] [--client C]         worktrees, your Linear issues, open PRs, the text as a new branch;
                                         remote: C is on another device (the phone): compact rows
  wt create <ISSUE|#PR|name> [--base B] [--env|--no-env] [--setup CMD|--no-setup] [--agent|--no-agent] [--open]
                [--expect-head SHA]     a PR: only from this head (else nothing is created)
                [--expect-tracking yes|no]  a branch: only while origin has it (yes) or hasn't (no)
  wt open <worktree> [--select]          its tab in the repo's Rex session (made when missing)
  wt list                                every worktree: changes, ahead/behind, PR + CI, Linear, merged
  wt sync <worktree> --rebase|--merge [--yes] [--keep-conflicts] [--base B]
                [--expect-head SHA --expect-base SHA]   only while HEAD is SHA; merges that commit of B, no fetch
  wt push <worktree> [--expect-head SHA]   only while the branch is at SHA, and pushes exactly that
  wt rename <worktree> <new-name> [--move]
  wt remove <worktree> [--yes [--plan T]] [--clean-only]
                                         without --yes: what would go, a plan token T, exit 2;
                                         --yes needs --plan T when it would lose changes, commits or stop programs;
                                         --clean-only: never, whatever the token (exit 2). Only from <repo&gt;/.worktrees/
  wt cleanup-merged [--yes [--plan T]]   without --yes: what would go and what's skipped, exit 2
  wt after [--env on|off] [--setup CMD|off] [--agent on|off]
  wt repos                               repos wt has seen
  wt url <url> [--client C] [--session S --block B]
                                         open a link for that Rex app (this Mac: macOS open;
                                         an app that refuses gets it on its clipboard)

  --repo PATH   the repo (default: the one the current folder is in)
  --budget S    finish within S seconds (each git/gh/Linear call is cut short)
  --json        JSON output (errors too: {\"error\": ...})
Exit: 0 done, 1 error, 2 needs --yes.";

const FLAGS: [&str; 15] =
    ["json", "yes", "open", "select", "rebase", "merge", "move", "keep-conflicts", "env", "no-env", "no-setup", "agent", "no-agent", "help", "clean-only"];
const VALUED: [&str; 14] =
    ["repo", "cwd", "base", "setup", "lock", "wait", "plan", "budget", "client", "session", "block", "expect-head", "expect-base", "expect-tracking"];
const AFTER_VALUED: [&str; 3] = ["env", "setup", "agent"];

/// A flag: true (a bare flag) or its value.
#[derive(Debug, Clone)]
enum F {
    On,
    Val(String),
}

struct Args {
    cmd: Option<String>,
    pos: Vec<String>,
    f: std::collections::HashMap<String, F>,
}

impl Args {
    fn has(&self, k: &str) -> bool {
        self.f.contains_key(k)
    }
    fn get(&self, k: &str) -> Option<&str> {
        match self.f.get(k) {
            Some(F::Val(v)) => Some(v),
            _ => None,
        }
    }
    /// JS truthiness of f[k]: a flag, or a non-empty value.
    fn on(&self, k: &str) -> bool {
        match self.f.get(k) {
            Some(F::On) => true,
            Some(F::Val(v)) => !v.is_empty(),
            None => false,
        }
    }
}

fn parse_args(argv: &[String]) -> Res<Args> {
    let cmd = argv.first().cloned();
    let rest = argv.get(1..).unwrap_or(&[]);
    let mut pos = Vec::new();
    let mut f = std::collections::HashMap::new();
    let mut i = 0;
    while i < rest.len() {
        let a = &rest[i];
        if !a.starts_with("--") || a == "--" {
            pos.push(a.clone());
            i += 1;
            continue;
        }
        let body = &a[2..];
        let (name, inline) = match body.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (body, None),
        };
        if cmd.as_deref() == Some("after") && name == "header" {
            return Err(Error::wt("--header was removed along with the header line"));
        }
        if VALUED.contains(&name) || (cmd.as_deref() == Some("after") && AFTER_VALUED.contains(&name)) {
            let v = match inline {
                Some(v) => Some(v),
                None => {
                    i += 1;
                    rest.get(i).cloned()
                }
            };
            let Some(v) = v else { return Err(Error::wt(format!("--{name} needs a value"))) };
            f.insert(name.to_string(), F::Val(v));
        } else if FLAGS.contains(&name) {
            f.insert(name.to_string(), F::On);
        } else {
            return Err(Error::wt(format!("Unknown option --{name} (wt help)")));
        }
        i += 1;
    }
    Ok(Args { cmd, pos, f })
}

fn on_off(v: &str, name: &str) -> Res<bool> {
    match v {
        "on" | "true" => Ok(true),
        "off" | "false" => Ok(false),
        _ => Err(Error::wt(format!("--{name} takes on or off"))),
    }
}

fn repo_from(a: &Args) -> Res<Repo> {
    let dir = a.get("repo").or(a.get("cwd")).map(String::from).unwrap_or_else(cwd);
    let repo = repo_of(&dir)?;
    remember_repo(&repo.root, None);
    Ok(repo)
}

fn st<'a>(v: &'a Value, k: &str) -> &'a str {
    s(v, k).unwrap_or("")
}

fn human(cmd: &str, out: &Value) -> String {
    let list = |v: &Value, k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    match cmd {
        "suggest" => {
            if out.get("repo").is_none_or(Value::is_null) {
                let repos = list(out, "repos");
                if repos.is_empty() {
                    return "No repos yet: run wt in one first".into();
                }
                return repos.iter().map(|r| format!("{}\t{}", st(r, "name"), st(r, "root"))).collect::<Vec<_>>().join("\n");
            }
            list(out, "items")
                .iter()
                .map(|i| {
                    let kind = st(i, "kind");
                    let pad = " ".repeat(8usize.saturating_sub(rexmods::util::js_len(kind)));
                    let sub = st(i, "subtitle");
                    let det = st(i, "detail");
                    format!(
                        "{kind}{pad} {}{}{}",
                        st(i, "title"),
                        if sub.is_empty() { String::new() } else { format!("  {sub}") },
                        if det.is_empty() { String::new() } else { format!("  [{det}]") }
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        "create" => {
            let mut t = format!(
                "{} {} ({}{})\n{}",
                if truthy(out.get("created")) { "Created" } else { "Exists" },
                st(out, "label"),
                s(out, "branch").unwrap_or("detached"),
                match s(out, "base").filter(|b| !b.is_empty()) {
                    Some(b) => format!(" from {b}"),
                    None => String::new(),
                },
                st(out, "path")
            );
            if let Some(c) = out.get("startCommand").and_then(Value::as_array) {
                t += &format!("\nThen runs: {}", c.iter().map(js_string).collect::<Vec<_>>().join(" "));
            }
            if let Some(r) = out.get("rex").filter(|r| truthy(Some(r))) {
                t += &format!(
                    "\nRex: {} tab {} in {}",
                    if truthy(r.get("created_tab")) { "opened" } else { "found" },
                    st(out, "label"),
                    out.get("repo").map(|r| st(r, "name")).unwrap_or("")
                );
            }
            t
        }
        "open" => {
            let sel = match out.get("select").filter(|x| truthy(Some(x))) {
                Some(x) if truthy(x.get("ok")) => " and showed it".to_string(),
                Some(x) => format!(" (couldn't show it: {})", x.get("error").map(js_string).unwrap_or_else(|| "undefined".into())),
                None => String::new(),
            };
            format!("{} tab {} in session {}{sel}", if truthy(out.get("created_tab")) { "Opened" } else { "Found" }, st(out, "label"), st(out, "session"))
        }
        "list" => {
            let wts = list(out, "worktrees");
            if wts.is_empty() {
                return format!("No worktrees in {}", out.get("repo").map(|r| st(r, "name")).unwrap_or(""));
            }
            let notes: Vec<String> = list(out, "notes").iter().map(js_string).collect();
            let mut t = list_lines(&wts, now_ms()).join("\n");
            if !notes.is_empty() {
                t += &format!("\n({})", notes.join("; "));
            }
            t
        }
        "sync" => {
            let note = st(out, "note");
            format!(
                "{} {} onto {}{}",
                if st(out, "how") == "rebase" { "Rebased" } else { "Merged" },
                st(out, "label"),
                st(out, "base"),
                if note.is_empty() { String::new() } else { format!(": {note}") }
            )
        }
        "push" => format!("Pushed {} to {}", st(out, "branch"), st(out, "upstream")),
        "rename" => {
            let mut lines = vec![format!("{}: {} at {}", st(out, "label"), st(out, "branch"), st(out, "path"))];
            lines.extend(list(out, "warnings").iter().map(|w| format!("warning: {}", js_string(w))));
            lines.join("\n")
        }
        "remove" => {
            let tabs: Vec<String> = list(out, "closedTabs").iter().map(js_string).collect();
            let mut lines = vec![format!(
                "Removed {}{}{}",
                st(out, "removed"),
                if truthy(out.get("branchDeleted")) { format!(" and branch {}", st(out, "branch")) } else { String::new() },
                if tabs.is_empty() { String::new() } else { format!("; closed tab {}", tabs.join(", ")) }
            )];
            lines.extend(list(out, "notes").iter().map(js_string));
            lines.join("\n")
        }
        "cleanup-merged" => {
            if let Some(m) = s(out, "message") {
                return m.into();
            }
            let removed: Vec<String> = list(out, "removed").iter().map(js_string).collect();
            let mut lines = vec![format!("Removed {}", if removed.is_empty() { "nothing".to_string() } else { removed.join(", ") })];
            lines.extend(list(out, "skip").iter().map(|x| format!("skipped {}: {}", st(x, "label"), st(x, "why"))));
            lines.extend(list(out, "failed").iter().map(|x| format!("failed {}: {}", st(x, "label"), st(x, "error"))));
            lines.join("\n")
        }
        "after" => {
            let a = &out["after"];
            let guessed = st(out, "guessedSetup");
            let setup = if truthy(a.get("setup")) {
                let cmd = a.get("cmd").filter(|c| truthy(Some(c))).map(js_string).unwrap_or_else(|| {
                    if guessed.is_empty() {
                        "no command".into()
                    } else {
                        guessed.into()
                    }
                });
                format!("on ({cmd})")
            } else {
                format!("off{}", if guessed.is_empty() { String::new() } else { format!(" (guess: {guessed})") })
            };
            let oo = |k: &str| if truthy(a.get(k)) { "on" } else { "off" };
            format!("After creating in {}: copy .env {}, setup {setup}, agent {}", basename(st(out, "root")), oo("env"), oo("agent"))
        }
        "repos" => list(out, "repos").iter().map(|r| format!("{}\t{}", st(r, "name"), st(r, "root"))).collect::<Vec<_>>().join("\n"),
        "url" => match s(out, "notice") {
            Some(n) => n.into(),
            None => format!("Opened {}", st(out, "opened")),
        },
        _ => pretty(out),
    }
}

fn open_tab(repo: &Repo, path: &str, command: Option<&[String]>, select: bool) -> Res<Value> {
    let label = folder_label(path, &repo.root);
    let wrapped = wrap_for_tab(command);
    let mut r = rex::open_in_rex(&repo.name, path, &label, wrapped.as_deref())?;
    if truthy(r.get("created_tab")) && truthy(r.get("window_id")) {
        rexmods::tabs::register_tab(&js_string(&r["window_id"]), &label, "worktree");
    }
    r["label"] = json!(label);
    r["session"] = json!(repo.name);
    if select {
        r["select"] = rex::select_in_client(&r);
    }
    Ok(r)
}

enum Out {
    Text(String),
    Json(Value),
}

fn main_(argv: &[String]) -> Res<Out> {
    let a = parse_args(argv)?;
    let cmd = a.cmd.clone().unwrap_or_default();
    if cmd.is_empty() || cmd == "help" || a.has("help") {
        return Ok(Out::Text(HELP.into()));
    }
    if let Some(b) = a.get("budget").filter(|b| !b.is_empty()) {
        if let Ok(secs) = rexmods::util::js_trim(b).parse::<f64>() {
            set_deadline(now_ms() + (secs * 1000.0) as i64);
        }
    }
    let out = match cmd.as_str() {
        "suggest" => {
            let dir = a.get("repo").or(a.get("cwd")).map(String::from).unwrap_or_else(cwd);
            let (found, early) = rexmods::sys::join2(|| repo_from(&a), || suggest::early(&dir));
            let repo = match found {
                Ok(r) => r,
                Err(e) => {
                    if a.get("repo").is_some() {
                        return Err(e);
                    }
                    let mut roots: Vec<String> = Vec::new();
                    for r in known_repos().into_iter().chain(repos::scan_rex_repos(3000)) {
                        if !roots.contains(&r) {
                            roots.push(r);
                        }
                    }
                    let repos: Vec<Value> = roots.iter().map(|r| json!({ "root": r, "name": basename(r) })).collect();
                    return Ok(Out::Json(json!({ "repo": null, "repos": repos, "items": [] })));
                }
            };
            // Asked from another device (the phone): rows for its narrow palette.
            let client = a.get("client").filter(|c| !c.is_empty());
            let here = a.get("cwd").map(String::from).unwrap_or_else(cwd);
            let text = a.pos.join(" ");
            let c = if client.is_some() { client_of(client) } else { Client::here() };
            let mut out = suggest::suggest(&repo, &text, Some(&here), c.remote != Some(false), Some(early));
            out["remote"] = json!(c.remote != Some(false));
            out["device"] = json!(c.name);
            out
        }
        "repos" => json!({ "repos": known_repos().iter().map(|r| json!({ "root": r, "name": basename(r) })).collect::<Vec<_>>() }),
        "refresh" => {
            let dir = a.get("repo").map(String::from).unwrap_or_else(cwd);
            let r = repo_of(&dir).map(|repo| suggest::refresh(&repo.root));
            if let Some(lock) = a.get("lock").filter(|l| !l.is_empty()) {
                if rexmods::sys::exists(lock) {
                    let _ = std::fs::remove_file(lock);
                }
            }
            r?;
            json!({ "ok": true })
        }
        "create" => {
            if a.pos.is_empty() {
                return Err(Error::wt("Say what to create: an issue (MOSS-438), a PR (#123) or a branch name"));
            }
            let repo = repo_from(&a)?;
            let opts = create::CreateOpts {
                base: a.get("base").map(String::from),
                expect_head: a.get("expect-head").map(String::from),
                expect_tracking: match a.get("expect-tracking") {
                    None => None,
                    Some("yes") => Some(true),
                    Some("no") => Some(false),
                    Some(_) => return Err(Error::wt("--expect-tracking takes yes or no")),
                },
                env: if a.on("no-env") {
                    Some(false)
                } else if a.on("env") {
                    Some(true)
                } else {
                    None
                },
                setup: if a.on("no-setup") { Some(None) } else { a.get("setup").map(|s| Some(s.to_string())) },
                agent: if a.on("no-agent") {
                    Some(false)
                } else if a.on("agent") {
                    Some(true)
                } else {
                    None
                },
            };
            let mut out = create::create(&repo, &a.pos.join(" "), &opts)?;
            if a.on("open") {
                let cmd: Option<Vec<String>> = if truthy(out.get("created")) {
                    out.get("startCommand").and_then(Value::as_array).map(|v| v.iter().map(js_string).collect())
                } else {
                    None
                };
                let path = st(&out, "path").to_string();
                out["rex"] = open_tab(&repo, &path, cmd.as_deref(), a.on("select"))?;
            }
            out
        }
        "open" => {
            let repo = repo_from(&a)?;
            let path = match a.pos.first().filter(|p| !p.is_empty()) {
                Some(p) => resolve_worktree(&repo.root, Some(p))?.path,
                None => repo.root.clone(),
            };
            if !rexmods::rexcli::available() {
                return Err(Error::wt("rex isn't reachable (is Rex running?)"));
            }
            let mut out = open_tab(&repo, &path, None, a.on("select"))?;
            out["path"] = json!(path);
            out
        }
        "url" => {
            let Some(target) = a.pos.first().filter(|p| !p.is_empty()) else { return Err(Error::wt("wt url needs a URL")) };
            let at = at_of(a.get("session"), a.get("block"));
            let r = open_for(target, a.get("client"), None, at.as_ref())?;
            let mut out = r.to_json();
            out["opened"] = json!(target);
            if r.how == "copied" {
                out["notice"] = json!(copied_words(r.device.as_deref()));
            }
            out
        }
        "list" => upkeep::list(&repo_from(&a)?),
        "sync" => {
            let how = if a.on("rebase") {
                Some("rebase")
            } else if a.on("merge") {
                Some("merge")
            } else {
                None
            };
            let pin = git::Pinned { head: a.get("expect-head").map(String::from), base: a.get("expect-base").map(String::from) };
            upkeep::sync(&repo_from(&a)?, a.pos.first().map(String::as_str), how, a.on("yes"), a.on("keep-conflicts"), a.get("base"), &pin)?
        }
        "push" => upkeep::push_wt(&repo_from(&a)?, a.pos.first().map(String::as_str), a.get("expect-head"))?,
        "rename" => {
            if a.pos.len() < 2 {
                return Err(Error::wt("wt rename <worktree> <new-name> [--move]"));
            }
            upkeep::rename(&repo_from(&a)?, &a.pos[0], &a.pos[1], a.on("move"))?
        }
        "remove" => upkeep::remove(&repo_from(&a)?, a.pos.first().map(String::as_str), a.on("yes"), a.get("plan"), a.on("clean-only"))?,
        "cleanup-merged" => upkeep::cleanup(&repo_from(&a)?, a.on("yes"), a.get("plan"))?,
        "after" => {
            let repo = repo_from(&a)?;
            let mut patch = Map::new();
            if let Some(v) = a.get("env") {
                patch.insert("env".into(), json!(on_off(v, "env")?));
            }
            if let Some(v) = a.get("agent") {
                patch.insert("agent".into(), json!(on_off(v, "agent")?));
            }
            if let Some(v) = a.get("setup") {
                if v == "off" {
                    patch.insert("setup".into(), json!(false));
                } else {
                    patch.insert("setup".into(), json!(true));
                    patch.insert("cmd".into(), json!(v));
                }
            }
            if !patch.is_empty() {
                save_after(&repo.root, &Value::Object(patch)).map_err(|e| Error::plain(e.to_string()))?;
            }
            json!({ "root": repo.root, "after": after_for(&repo.root), "guessedSetup": guess_setup(&repo.root) })
        }
        _ => return Err(Error::wt(format!("Unknown command \"{cmd}\" (wt help)"))),
    };
    Ok(Out::Json(out))
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let json = argv.iter().any(|a| a == "--json");
    rexmods::sys::raise_nofile();
    rexmods::sys::guard("wt", json, None);
    // Which branch words are Linear issue IDs: the workspace's teams, when cached.
    rexmods::names::set_teams(rexmods::linear::cached_teams().as_deref());
    match main_(&argv) {
        Ok(Out::Text(t)) => println!("{t}"),
        Ok(Out::Json(out)) => println!("{}", if json { pretty(&out) } else { human(argv.first().map(String::as_str).unwrap_or(""), &out) }),
        Err(e) => {
            if json {
                let mut o = Map::new();
                o.insert("error".into(), json!(e.message));
                if let Some(Value::Object(d)) = &e.detail {
                    for (k, v) in d {
                        o.insert(k.clone(), v.clone());
                    }
                }
                println!("{}", pretty(&Value::Object(o)));
            } else {
                let conflicts = e.detail.as_ref().and_then(|d| d.get("conflicts")).and_then(Value::as_array).filter(|c| !c.is_empty());
                let extra = conflicts.map(|c| format!("\n  {}", c.iter().map(js_string).collect::<Vec<_>>().join("\n  "))).unwrap_or_default();
                eprintln!("wt: {}{extra}", e.message);
            }
            std::process::exit(if e.wt { e.code } else { 1 });
        }
    }
}

#[cfg(test)]
static TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Tests that set the team keys take this lock.
#[cfg(test)]
pub fn tests_lock() -> std::sync::MutexGuard<'static, ()> {
    TESTS.lock().unwrap_or_else(|e| e.into_inner())
}
