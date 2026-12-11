// work act: one row's action. A row that changes something carries the tab
// it was made for (session, window, block, folder, branch; for a re-run
// the PR's head and failed runs); each is checked again before acting, and
// a mismatch answers { ok: false, stale: true } instead. Nothing here ever
// falls back to the session's active tab.
use serde_json::{json, Value};

use rexmods::rexcli::{block_cwd, rex_bin, rex_text};
use rexmods::sys::{git, run, Opts};
use rexmods::util::{as_arr, js_string, s};

use crate::menu::{checks, run_ids, V};
use crate::{client_env, sibling};

pub(crate) type Answer = (Value, i32);

pub(crate) fn stale(e: impl Into<String>) -> Answer {
    (json!({ "ok": false, "stale": true, "error": e.into() }), 0)
}

pub(crate) fn failed(e: impl Into<String>) -> Answer {
    (json!({ "ok": false, "error": e.into() }), 1)
}

/// A sibling CLI's answer or its error (it prints { error } with --json).
fn call(name: &str, args: &[String], env: &[(String, String)], timeout: u64) -> Result<Value, String> {
    let mut argv = args.to_vec();
    argv.push("--json".into());
    let mut o = Opts::timeout(timeout);
    for (k, v) in env {
        o = o.env(k, v);
    }
    let r = run(&sibling(name), &argv, o);
    let out: Option<Value> = serde_json::from_str(&r.stdout).ok();
    if r.code != 0 {
        let e = out.as_ref().and_then(|o| s(o, "error")).map(String::from).unwrap_or_else(|| {
            let l = r.first_line();
            if l.is_empty() {
                format!("{name} {} failed", args.first().map(String::as_str).unwrap_or(""))
            } else {
                l
            }
        });
        return Err(e);
    }
    Ok(out.unwrap_or(json!({})))
}

/// Where a folder is in git: its worktree's top folder and git dir
/// (canonical), and its branch (None: detached). None: not readable.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub top: String,
    pub git_dir: String,
    pub branch: Option<String>,
}

fn place_of(dir: &str) -> Option<Place> {
    let r = git(&["rev-parse", "--path-format=absolute", "--show-toplevel", "--git-dir"], dir, 5000);
    if r.code != 0 {
        return None;
    }
    let mut l = r.stdout.lines();
    let canon = |p: &str| std::fs::canonicalize(p).map(|c| c.to_string_lossy().into_owned()).unwrap_or_else(|_| p.to_string());
    let (top, git_dir) = (canon(l.next()?.trim()), canon(l.next()?.trim()));
    let b = git(&["symbolic-ref", "--quiet", "--short", "HEAD"], dir, 5000);
    Some(Place { top, git_dir, branch: (b.code == 0).then(|| b.stdout.trim().to_string()).filter(|b| !b.is_empty()) })
}

/// Facts read now about the captured terminal.
pub struct Now {
    /// The terminal's folder; None: Rex couldn't say.
    pub cwd: Option<String>,
    /// place_of the terminal's folder and of the captured path.
    pub here: Option<Place>,
    pub want: Option<Place>,
}

/// Whether the terminal is still where the row was made: in the same
/// worktree (same top folder and git dir, not merely below or above it), on
/// the captured branch (not detached); outside a repo, in the same folder.
/// Anything that can't be read now refuses.
pub fn verdict(label: &str, path: &str, branch: &str, n: &Now) -> Result<(), String> {
    let Some(cwd) = &n.cwd else { return Err(format!("Rex can't say which folder {label}'s terminal is in now")) };
    if branch.is_empty() {
        let canon = |p: &str| std::fs::canonicalize(p).map(|c| c.to_string_lossy().into_owned()).unwrap_or_else(|_| p.to_string());
        return if canon(cwd) == canon(path) { Ok(()) } else { Err(format!("{label} is in {cwd} now, not {path}")) };
    }
    let (Some(here), Some(want)) = (&n.here, &n.want) else { return Err(format!("git can't read {label}'s folder now")) };
    if here.top != want.top || here.git_dir != want.git_dir {
        return Err(format!("{label} is in {} now, not {path}", here.top));
    }
    match &here.branch {
        None => Err(format!("{label} is on a detached HEAD now, not {branch}")),
        Some(b) if b != branch => Err(format!("{label} is on {b} now, not {branch}")),
        _ => Ok(()),
    }
}

/// The captured tab still holds the captured terminal, in the same worktree, on the same branch.
fn check_target(t: &Value) -> Result<(), String> {
    let label = s(t, "label").unwrap_or("the tab");
    let (Some(sid), Some(wid), Some(bid)) = (s(t, "session_id"), s(t, "window_id"), s(t, "block_id")) else {
        return Err(format!("This row doesn't say which tab it was made for ({label}); refresh"));
    };
    let view = rex_text(&["api", "call", "-s", sid, "session.view"], 8000).map_err(|e| format!("{label} is gone ({e})"))?;
    let view: Value = serde_json::from_str(&view).map_err(|_| format!("{label}: rex gave no session view"))?;
    let in_window = as_arr(view.get("windows").unwrap_or(&Value::Null)).iter().any(|w| {
        s(w, "window_id") == Some(wid)
            && as_arr(w.get("layers").unwrap_or(&Value::Null))
                .iter()
                .any(|l| as_arr(l.get("blocks").unwrap_or(&Value::Null)).iter().any(|b| s(b, "block_id") == Some(bid)))
    });
    if !in_window {
        return Err(format!("{label}'s terminal isn't in that tab any more"));
    }
    let path = s(t, "path").unwrap_or("");
    if path.is_empty() {
        return Err(format!("This row doesn't say which folder it was made for ({label}); refresh"));
    }
    let branch = s(t, "branch").unwrap_or("");
    let cwd = block_cwd(sid, bid);
    let (here, want) = if branch.is_empty() { (None, None) } else { (cwd.as_deref().and_then(place_of), place_of(path)) };
    verdict(label, path, branch, &Now { cwd, here, want })
}

/// A PR as GitHub has it now (not a cache): { headRefOid, state, statusCheckRollup }.
fn pr_now(dir: &str, n: &str, repo: Option<&str>) -> Result<Value, String> {
    let mut args = vec!["pr", "view", n, "--json", "headRefOid,state,statusCheckRollup,headRefName"];
    if let Some(r) = repo.filter(|r| !r.is_empty()) {
        args.extend(["-R", r]);
    }
    let r = run("gh", &args, Opts::timeout(30_000).cwd(dir));
    if r.code != 0 {
        let e = r.last_err_line();
        return Err(format!("GitHub didn't answer for #{n}: {}", if e.is_empty() { "gh pr view failed".into() } else { e }));
    }
    serde_json::from_str(&r.stdout).map_err(|_| format!("GitHub gave no answer for #{n}"))
}

/// The asking app and the captured terminal, for ql open and rxo open.
fn asker(client: &Value, t: &Value, args: &mut Vec<String>) {
    if let Some(c) = s(client, "id") {
        args.extend(["--client".into(), c.into()]);
    }
    if let (Some(sid), Some(bid)) = (s(t, "session_id"), s(t, "block_id")) {
        args.extend(["--session".into(), sid.into(), "--block".into(), bid.into()]);
    }
}

const VIEW_LABEL: &str = "rex-mods-view";

pub(crate) fn on_path(name: &str) -> Option<String> {
    let path = std::env::var("PATH").unwrap_or_default();
    path.split(':').filter(|d| !d.is_empty()).map(|d| format!("{d}/{name}")).find(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file()))
}

/// Markdown in leaf, in a pane right of the captured terminal (labelled
/// rex-mods-view, replaced by the next file; zoomed for another device).
/// Without leaf: as Open… opens it (the default app, or the phone's viewer).
fn view_md(a: &Value, client: &Value, env: &[(String, String)]) -> Answer {
    let t = a.get("target").cloned().unwrap_or(json!({}));
    let path = s(a, "path").unwrap_or("");
    let remote = client.get("remote").and_then(Value::as_bool).unwrap_or(false);
    // Both ways may add a pane to the captured tab: the row mutates, so act
    // checked the tab already.
    let Some(leaf) = on_path("leaf") else {
        let mut args = vec!["open".into(), path.into(), "--kind".into(), "markdown".into()];
        asker(client, &t, &mut args);
        return match call("rxo", &args, env, 12_000) {
            Ok(r) => (json!({ "ok": true, "how": r.get("how"), "notice": r.get("notice") }), 0),
            Err(e) => failed(e),
        };
    };
    let (sid, bid) = (s(&t, "session_id").unwrap_or(""), s(&t, "block_id").unwrap_or(""));
    let cwd = s(&t, "path").unwrap_or("");
    // The view panes there now: the new one replaces them, after it exists
    // (never the terminal it's split from, even when that is one).
    let mut old: Vec<String> = Vec::new();
    if let Ok(v) = rex_text(&["api", "call", "-s", sid, "session.view"], 8000) {
        let v: Value = serde_json::from_str(&v).unwrap_or(Value::Null);
        for w in as_arr(v.get("windows").unwrap_or(&Value::Null)).iter().filter(|w| s(w, "window_id") == s(&t, "window_id")) {
            for l in as_arr(w.get("layers").unwrap_or(&Value::Null)) {
                for b in as_arr(l.get("blocks").unwrap_or(&Value::Null)) {
                    if s(b, "label") == Some(VIEW_LABEL) && s(b, "block_id") != Some(bid) {
                        old.extend(s(b, "block_id").map(String::from));
                    }
                }
            }
        }
    }
    let mut argv = vec!["split", "-s", sid, "-b", bid, "--split=right", "--label", VIEW_LABEL, "--json"];
    if !cwd.is_empty() {
        argv.extend(["-c", cwd]);
    }
    argv.extend(["--", &leaf, "open", path]);
    let r = run(&rex_bin(), &argv, Opts::timeout(6000));
    if r.code != 0 {
        return failed(format!("Couldn't open a pane for {path}: {}", r.first_line()));
    }
    let id = serde_json::from_str::<Value>(&r.stdout).ok().and_then(|v| v.get("block_ids")?.get(0)?.as_str().map(String::from));
    for o in &old {
        run(&rex_bin(), &["block", "close", "-s", sid, o], Opts::timeout(5000));
    }
    if let (true, Some(id)) = (remote, &id) {
        run(&rex_bin(), &["zoom", "-s", sid, id, "--on"], Opts::timeout(5000));
    }
    (json!({ "ok": true, "how": "leaf", "block_id": id }), 0)
}

/// Copy… : the link on the asking app's clipboard. This Mac: pbcopy;
/// another device: OSC 52 through the captured terminal, which Rex passes
/// to the apps showing it. Then a one-row notice says what was copied.
fn copy_url(a: &Value, client: &Value) -> Answer {
    let url = s(a, "url").unwrap_or("");
    if !(url.starts_with("https://") || url.starts_with("http://")) || url.chars().any(char::is_control) {
        return failed(format!("Not a link to copy: {url}"));
    }
    let what = s(a, "what").unwrap_or("link");
    let remote = client.get("remote").and_then(Value::as_bool).unwrap_or(false);
    let t = a.get("target").cloned().unwrap_or(json!({}));
    if remote {
        // It writes into the captured terminal: only while that is still the tab the row was made for.
        if let Err(e) = check_target(&t) {
            return stale(e);
        }
        let Some(at) = rexmods::open::at_of(s(&t, "session_id"), s(&t, "block_id")) else {
            return failed("This row doesn't say which terminal to copy through; refresh");
        };
        if let Err(e) = rexmods::open::copy_to_terminal(&at, url) {
            return failed(e.message);
        }
    } else {
        let r = run("pbcopy", &[] as &[&str], Opts::timeout(5000).input(url.as_bytes()));
        if r.code != 0 {
            return failed(format!("Couldn't copy it: {}", r.first_line()));
        }
    }
    let on = if remote { format!(" · on {}", s(client, "device").unwrap_or("that device")) } else { String::new() };
    (json!({ "ok": true, "copied": url, "notice": format!("Copied {what}{on}"), "opened": url }), 0)
}

/// The one line a typed command may be: up to 200 characters, no control characters.
pub fn command_ok(t: &str) -> Result<(), String> {
    if t.trim().is_empty() {
        return Err("Nothing to run".into());
    }
    if t.chars().count() > 200 {
        return Err("A command to run is at most 200 characters".into());
    }
    if t.chars().any(char::is_control) {
        return Err("A command to run is one line, with no control characters".into());
    }
    Ok(())
}

/// The shells Run starts its pane with.
const SHELLS: [&str; 7] = ["sh", "bash", "zsh", "fish", "dash", "ksh", "nu"];

/// The terminal's foreground program as Rex reports it (`block call
/// process`), when it is positively a shell: (its name, its path). Err: why
/// not; a failed call, an answer that isn't one, or no name all refuse.
pub fn shell_of(code: i32, stdout: &str) -> Result<(String, Option<String>), String> {
    if code != 0 {
        return Err("Rex couldn't say what its terminal is running".into());
    }
    let v: Value = serde_json::from_str(stdout).map_err(|_| "Rex gave no answer about its terminal".to_string())?;
    let fg = v.get("foreground").filter(|f| f.is_object()).ok_or("Rex couldn't say what its terminal is running")?;
    let path = s(fg, "path").filter(|p| p.starts_with('/')).map(String::from);
    let name = s(fg, "name")
        .or(path.as_deref())
        .map(|n| n.rsplit('/').next().unwrap_or(n).trim_start_matches('-').to_string())
        .filter(|n| !n.is_empty())
        .ok_or("Rex couldn't say what its terminal is running")?;
    if !SHELLS.contains(&name.as_str()) {
        return Err(format!("is running {name}, not a shell"));
    }
    Ok((name, path))
}

/// Run: only while the captured terminal (checked already: the same tab,
/// folder and branch) is positively at a shell. Rex can't say whether that
/// shell's line already holds text, so nothing is typed into it: a fresh
/// pane below it, in its folder, runs exactly the confirmed command in the
/// same shell and then stays at a prompt (the confirm says so).
fn run_text(a: &Value, client: &Value) -> Answer {
    let text = s(a, "text").unwrap_or("");
    if let Err(e) = command_ok(text) {
        return failed(e);
    }
    let t = a.get("target").cloned().unwrap_or(json!({}));
    let (Some(sid), Some(bid)) = (s(&t, "session_id"), s(&t, "block_id")) else {
        return stale("This row doesn't say which terminal to run in; refresh");
    };
    let label = s(&t, "label").unwrap_or("the tab");
    let p = run(&rex_bin(), &["block", "call", "-s", sid, "-b", bid, "process"], Opts::timeout(5000));
    let (name, path) = match shell_of(p.code, &p.stdout) {
        Ok(x) => x,
        Err(why) => return stale(format!("{label}'s terminal {why}; nothing was run")),
    };
    let shell = path.filter(|p| std::path::Path::new(p).is_file()).or_else(|| on_path(&name)).unwrap_or_else(|| "/bin/sh".into());
    let cwd = block_cwd(sid, bid).or_else(|| s(&t, "path").map(String::from)).unwrap_or_default();
    let script = format!("{text}\nexec {} -i", shell_quote(&shell));
    let mut argv = vec!["split", "-s", sid, "-b", bid, "--split=below", "--label", RUN_LABEL, "--json", "--shell=none"];
    if !cwd.is_empty() {
        argv.extend(["-c", cwd.as_str()]);
    }
    argv.extend(["--", shell.as_str(), "-i", "-c", script.as_str()]);
    let r = run(&rex_bin(), &argv, Opts::timeout(8000));
    if r.code != 0 {
        return failed(format!("Couldn't open a pane to run it in: {}", r.first_line()));
    }
    let id = serde_json::from_str::<Value>(&r.stdout).ok().and_then(|v| v.get("block_ids")?.get(0)?.as_str().map(String::from));
    if let (true, Some(id)) = (client.get("remote").and_then(Value::as_bool).unwrap_or(false), &id) {
        run(&rex_bin(), &["zoom", "-s", sid, id, "--on"], Opts::timeout(5000));
    }
    (json!({ "ok": true, "ran": text, "block_id": id, "notice": format!("Ran in a new pane below {label}"), "opened": text }), 0)
}

const RUN_LABEL: &str = "rex-mods-run";

/// A word for sh: as it is when it's plain, else in single quotes.
fn shell_quote(w: &str) -> String {
    if !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c)) {
        w.to_string()
    } else {
        format!("'{}'", w.replace('\'', "'\\''"))
    }
}

/// The action types that change something (a pane, a tab, a worktree,
/// GitHub, or a model call that sends the tab): each is checked against the
/// tab it was made for first, whatever the row's own mutates says.
pub const MUTATING: [&str; 22] = [
    "open_file",
    "view_md",
    "run_text",
    "pr_create",
    "wt_sync",
    "log_failed",
    "wt_cleanup",
    "wt_remove",
    "rex_split",
    "rex_tab",
    "rex_session",
    "rex_focus",
    "rex_zoom",
    "claude_do",
    "claude_ask",
    "claude_start",
    "codex_ask",
    "codex_start",
    "rerun",
    "wt_open",
    "open_all",
    "wt_create",
];

pub fn mutating(ty: &str) -> bool {
    MUTATING.contains(&ty)
}

pub fn act(r: &Value) -> Answer {
    if r.get("v").and_then(Value::as_i64) != Some(V) {
        return failed(format!("work act speaks v{V}; this row is from another version, refresh"));
    }
    let a = r.get("action").cloned().unwrap_or(Value::Null);
    let client = r.get("client").cloned().unwrap_or(json!({}));
    let env = client_env(&client);
    let t = a.get("target").cloned().unwrap_or(json!({}));
    let ty = s(&a, "type").unwrap_or("");
    let str_of = |k: &str| s(&a, k).unwrap_or("").to_string();
    // Everything that changes something is checked first: by its type (never
    // only the row's word for it), or when the row says so.
    if mutating(ty) || a.get("mutates").and_then(Value::as_bool) == Some(true) {
        if let Err(e) = check_target(&t) {
            return stale(e);
        }
    }
    let select = |out: &Value| -> Value {
        let w = if out.get("rex").is_some_and(|x| !x.is_null()) { &out["rex"] } else { out };
        match (s(w, "session_id"), s(w, "window_id")) {
            (Some(sid), Some(wid)) => json!({ "session_id": sid, "window_id": wid }),
            _ => Value::Null,
        }
    };
    match ty {
        "open_url" => {
            let mut args = vec!["open".into(), str_of("url")];
            asker(&client, &t, &mut args);
            match call("ql", &args, &env, 15_000) {
                Ok(o) => (json!({ "ok": true, "how": o.get("how"), "notice": o.get("notice"), "opened": o.get("opened") }), 0),
                Err(e) => failed(e),
            }
        }
        "open_file" => {
            let mut args = vec!["open".into(), str_of("path")];
            if let Some(k) = s(&a, "kind") {
                args.extend(["--kind".into(), k.into()]);
            }
            for k in ["line", "col"] {
                if let Some(n) = a.get(k).and_then(Value::as_i64) {
                    args.extend([format!("--{k}"), n.to_string()]);
                }
            }
            asker(&client, &t, &mut args);
            match call("rxo", &args, &env, 12_000) {
                Ok(o) => (json!({ "ok": true, "how": o.get("how"), "notice": o.get("notice"), "opened": o.get("path") }), 0),
                Err(e) => failed(e),
            }
        }
        "edit_folder" => match call("ql", &["edit".into(), str_of("path")], &env, 15_000) {
            Ok(o) => (json!({ "ok": true, "opened": o.get("opened"), "editor": o.get("editor") }), 0),
            Err(e) => failed(e),
        },
        "view_md" => view_md(&a, &client, &env),
        "copy_url" => copy_url(&a, &client),
        "run_text" => run_text(&a, &client),
        "pr_create" | "wt_sync" => crate::step::act(ty, &a, &client).unwrap_or_else(|| failed("unknown action")),
        "log_failed" => crate::faillog::act(&a, &client),
        "wt_cleanup" | "wt_remove" => crate::clean::act(ty, &a, &client).unwrap_or_else(|| failed("unknown action")),
        "rex_split" | "rex_tab" | "rex_session" | "rex_focus" | "rex_zoom" => crate::rexact::act(ty, &a, &client).unwrap_or_else(|| failed("unknown action")),
        "claude_do" | "claude_ask" | "claude_start" | "codex_ask" | "codex_start" => {
            crate::agents::act(ty, &a, &client).unwrap_or_else(|| failed("unknown action"))
        }
        "rerun" => {
            // GitHub's state now, not the cache the list was made from: the
            // same head and the same failed runs, and only those are re-run.
            let path = s(&t, "path").unwrap_or("");
            let n = js_string(a.get("pr").unwrap_or(&Value::Null));
            let repo = s(&a, "repo").unwrap_or("");
            let Some(want) = s(&a, "head_sha").filter(|h| !h.is_empty()) else {
                return stale(format!("This row doesn't say which push of #{n} it was made for; refresh"));
            };
            let pr = match pr_now(path, &n, Some(repo)) {
                Ok(p) => p,
                Err(e) => return failed(e),
            };
            if s(&pr, "state").is_some_and(|x| x != "OPEN") {
                return stale(format!("#{n} isn't open any more"));
            }
            if s(&pr, "headRefOid") != Some(want) {
                return stale(format!("#{n} has a new push since this list was made"));
            }
            let now: Vec<i64> = run_ids(&checks(&pr));
            let then: Vec<i64> = as_arr(a.get("run_ids").unwrap_or(&Value::Null)).iter().filter_map(Value::as_i64).collect();
            if then.is_empty() || now != then {
                return stale(format!("#{n}'s failed checks changed since this list was made"));
            }
            let mut errors = Vec::new();
            for id in &then {
                let id = id.to_string();
                let mut args = vec!["run", "rerun", id.as_str(), "--failed"];
                if !repo.is_empty() {
                    args.extend(["-R", repo]);
                }
                let r = run("gh", &args, Opts::timeout(30_000).cwd(path));
                if r.code != 0 {
                    let e = r.last_err_line();
                    errors.push(if e.is_empty() { format!("gh run rerun {id} failed") } else { e });
                }
            }
            if let Some(b) = s(&pr, "headRefName") {
                rexmods::store::forget("prs", &format!("{repo}#{b}"));
            }
            if errors.is_empty() {
                (json!({ "ok": true, "rerun": then }), 0)
            } else {
                failed(errors.join("; "))
            }
        }
        "wt_open" => match call("wt", &["open".into(), str_of("path"), "--repo".into(), str_of("repo_root")], &env, 12_000) {
            Ok(o) => (json!({ "ok": true, "select": select(&o), "label": o.get("label") }), 0),
            Err(e) => failed(e),
        },
        "open_all" => {
            let (mut done, mut bad, mut first) = (Vec::new(), Vec::new(), Value::Null);
            let labels = as_arr(a.get("labels").unwrap_or(&Value::Null)).to_vec();
            for (i, p) in as_arr(a.get("paths").unwrap_or(&Value::Null)).iter().enumerate() {
                let label = labels.get(i).map(js_string).unwrap_or_else(|| js_string(p));
                match call("wt", &["open".into(), js_string(p), "--repo".into(), str_of("repo_root")], &env, 12_000) {
                    Ok(o) => {
                        if first.is_null() {
                            first = select(&o);
                        }
                        done.push(label);
                    }
                    Err(e) => bad.push(json!({ "label": label, "error": e })),
                }
            }
            if bad.is_empty() {
                return (json!({ "ok": true, "done": done, "select": first }), 0);
            }
            let first_bad = &bad[0];
            let notice = format!(
                "Opened {} of {} · {}: {}",
                done.len(),
                done.len() + bad.len(),
                s(first_bad, "label").unwrap_or(""),
                s(first_bad, "error").unwrap_or("")
            );
            (json!({ "ok": true, "partial": true, "done": done, "failed": bad, "notice": notice, "select": first }), 0)
        }
        "wt_create" => {
            let root = str_of("repo_root");
            let mut args = vec!["create".into(), str_of("choice"), "--repo".into(), root.clone(), "--open".into(), "--budget".into(), "18".into()];
            // A PR: GitHub must say now that it's open at the head this list
            // showed, and wt creates from that head only.
            if a.get("pr").is_some_and(|p| !p.is_null()) {
                let n = js_string(&a["pr"]);
                let Some(want) = s(&a, "head_sha").filter(|h| !h.is_empty()) else {
                    return stale(format!("This row doesn't say which push of #{n} to check out; refresh"));
                };
                let pr = match pr_now(&root, &n, None) {
                    Ok(p) => p,
                    Err(e) => return failed(e),
                };
                if s(&pr, "state") != Some("OPEN") {
                    return stale(format!("#{n} isn't open any more"));
                }
                if s(&pr, "headRefOid") != Some(want) {
                    return stale(format!("#{n} has a new push since this list was made"));
                }
                args.extend(["--expect-head".into(), want.to_string()]);
            }
            // A project's branch: only while origin still has it, or still hasn't,
            // as the confirm said ("from origin's branch" / "new branch").
            let project = a.get("project").is_some_and(|p| !p.is_null());
            if let Some(t) = a.get("tracks").and_then(Value::as_bool).filter(|_| project) {
                args.extend(["--expect-tracking".into(), if t { "yes" } else { "no" }.into()]);
            }
            match call("wt", &args, &env, 21_000) {
                Ok(o) => (json!({ "ok": true, "select": select(&o), "created": o.get("created"), "label": o.get("label") }), 0),
                Err(e) if project && e.contains("look again") => stale(e),
                Err(e) => failed(e),
            }
        }
        other => (json!({ "ok": false, "error": "unknown action", "type": other }), 2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(top: &str, branch: Option<&str>) -> Option<Place> {
        Some(Place { top: top.into(), git_dir: format!("{top}/.git"), branch: branch.map(String::from) })
    }

    #[test]
    fn the_same_worktree_and_branch_passes() {
        let n = Now { cwd: Some("/r/.worktrees/a/src".into()), here: place("/r/.worktrees/a", Some("a")), want: place("/r/.worktrees/a", Some("a")) };
        assert_eq!(verdict("A", "/r/.worktrees/a", "a", &n), Ok(()));
    }

    #[test]
    fn a_terminal_moved_to_the_main_checkout_above_it_is_refused() {
        let n = Now { cwd: Some("/r".into()), here: place("/r", Some("main")), want: place("/r/.worktrees/a", Some("a")) };
        assert!(verdict("A", "/r/.worktrees/a", "a", &n).unwrap_err().contains("is in /r now"));
    }

    #[test]
    fn an_unreadable_folder_or_git_and_a_detached_head_are_refused() {
        let none = Now { cwd: None, here: None, want: place("/r/w", Some("a")) };
        assert!(verdict("A", "/r/w", "a", &none).is_err());
        let git_failed = Now { cwd: Some("/r/w".into()), here: None, want: place("/r/w", Some("a")) };
        assert!(verdict("A", "/r/w", "a", &git_failed).is_err());
        let detached = Now { cwd: Some("/r/w".into()), here: place("/r/w", None), want: place("/r/w", None) };
        assert!(verdict("A", "/r/w", "a", &detached).unwrap_err().contains("detached"));
        let other = Now { cwd: Some("/r/w".into()), here: place("/r/w", Some("b")), want: place("/r/w", Some("b")) };
        assert!(verdict("A", "/r/w", "a", &other).unwrap_err().contains("on b now"));
    }

    #[test]
    fn run_needs_rex_to_name_a_shell_and_refuses_anything_else() {
        let zsh = r#"{"foreground":{"pid":1,"name":"zsh","path":"/bin/zsh"}}"#;
        assert_eq!(shell_of(0, zsh), Ok(("zsh".into(), Some("/bin/zsh".into()))));
        assert_eq!(shell_of(0, r#"{"foreground":{"name":"-zsh"}}"#).unwrap().0, "zsh");
        for (code, out) in
            [(1, zsh), (0, ""), (0, "not json"), (0, "{}"), (0, r#"{"foreground":null}"#), (0, r#"{"foreground":{}}"#), (0, r#"{"foreground":{"name":""}}"#)]
        {
            assert!(shell_of(code, out).is_err(), "{code} {out}");
        }
        assert!(shell_of(0, r#"{"foreground":{"name":"vim"}}"#).unwrap_err().contains("running vim"));
        assert!(shell_of(0, r#"{"foreground":{"name":"claude"}}"#).is_err());
        assert!(shell_of(0, r#"{"foreground":{"name":"login"}}"#).is_err(), "login isn't the shell at a prompt");
    }

    #[test]
    fn what_changes_something_is_known_here_not_from_the_row() {
        for t in ["claude_do", "run_text", "wt_remove", "rex_split", "log_failed"] {
            assert!(mutating(t), "{t}");
        }
        for t in ["open_url", "edit_folder", "copy_url", "view", "back"] {
            assert!(!mutating(t), "{t}");
        }
        assert_eq!(shell_quote("/bin/zsh"), "/bin/zsh");
        assert_eq!(shell_quote("/a b/it's"), "'/a b/it'\\''s'");
    }

    #[test]
    fn outside_a_repo_the_same_folder_only() {
        let n = |c: &str| Now { cwd: Some(c.into()), here: None, want: None };
        assert_eq!(verdict("~", "/tmp", "", &n("/tmp")), Ok(()));
        assert!(verdict("~", "/tmp", "", &n("/")).is_err());
    }
}
