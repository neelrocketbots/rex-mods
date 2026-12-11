// Clean up from ⌘E: remove merged worktrees through wt's own plan token.
// Two steps, both through `work act`: phase "plan" runs wt's dry run and
// answers what would go and what is skipped (nothing changes); phase "run"
// runs `--yes --plan <token>` after the person confirmed (Mac and phone).
// wt refuses when the plan changed since, and never removes a worktree with
// uncommitted files, unpushed commits, a running program or a lock: the
// cleanup skips those, and a single removal is refused here with the reason.
use serde_json::{json, Value};

use rexmods::sys::{run, Opts};
use rexmods::util::{as_arr, js_string, s};

use crate::act::{failed, Answer};
use crate::rows::cut_end;
use crate::{client_env, sibling};

pub(crate) fn wt(args: &[&str], cwd: &str, client: &Value) -> (i32, Value) {
    let mut argv: Vec<String> = args.iter().map(|x| x.to_string()).collect();
    argv.push("--json".into());
    let mut o = Opts::timeout(40_000).cwd(cwd);
    for (k, v) in client_env(client) {
        o = o.env(&k, &v);
    }
    let r = run(&sibling("wt"), &argv, o);
    (r.code, serde_json::from_str(&r.stdout).unwrap_or(json!({ "error": r.first_line() })))
}

pub(crate) fn notice(text: impl Into<String>) -> Answer {
    (json!({ "ok": true, "refused": true, "notice": text.into() }), 0)
}

/// The confirm for a cleanup plan: names, what closes, what is skipped.
pub fn cleanup_confirm(plan: &Value, phone: bool) -> Value {
    let names: Vec<String> = as_arr(plan.get("remove").unwrap_or(&Value::Null)).iter().filter_map(|w| s(w, "label").map(String::from)).collect();
    let skips: Vec<String> =
        as_arr(plan.get("skip").unwrap_or(&Value::Null)).iter().map(|x| format!("{} ({})", s(x, "label").unwrap_or(""), s(x, "why").unwrap_or(""))).collect();
    let n = names.len();
    let title = if n == 1 { format!("Remove {}?", names[0]) } else { format!("Remove {n} merged worktrees?") };
    let item = names.join(", ");
    let mut sub = String::from("worktrees, branches and tabs");
    if !skips.is_empty() {
        sub = format!("skips {}", skips.join(", "));
    }
    let (b_title, b_sub) = if phone { (24, 30) } else { (38, 44) };
    json!({ "title": cut_end(&title, 60), "item": cut_end(&item, b_title), "subtitle": cut_end(&sub, b_sub), "names": names, "skips": skips })
}

/// "Nothing to clean up", and why each merged one stays.
pub fn nothing_words(v: &Value) -> String {
    let skips: Vec<String> =
        as_arr(v.get("skip").unwrap_or(&Value::Null)).iter().map(|x| format!("{} ({})", s(x, "label").unwrap_or(""), s(x, "why").unwrap_or(""))).collect();
    if skips.is_empty() {
        "Nothing to clean up".into()
    } else {
        cut_end(&format!("Nothing to clean up · kept {}", skips.join(", ")), 120)
    }
}

/// Why one worktree must not be removed from ⌘E (None: it may be).
pub fn refusal(plan: &Value) -> Option<String> {
    let label = s(plan, "label").unwrap_or("it");
    let dirty = as_arr(plan.get("dirty").unwrap_or(&Value::Null)).len();
    if dirty > 0 {
        return Some(format!(
            "{label} has {dirty} uncommitted file{} · commit or stash {} first",
            if dirty == 1 { "" } else { "s" },
            if dirty == 1 { "it" } else { "them" }
        ));
    }
    match plan.get("unpushed").and_then(Value::as_i64) {
        Some(0) => {}
        Some(n) => return Some(format!("{label} has {n} unpushed commit{} · push them first", if n == 1 { "" } else { "s" })),
        None => return Some(format!("{label}: couldn't tell what's unpushed · nothing removed")),
    }
    if !as_arr(plan.get("running").unwrap_or(&Value::Null)).is_empty() {
        return Some(format!("{label} has a program running · stop it first"));
    }
    if plan.get("locked").is_some_and(|l| !l.is_null() && *l != json!(false)) {
        return Some(format!("{label} is locked · nothing removed"));
    }
    None
}

pub fn act(ty: &str, a: &Value, client: &Value) -> Option<Answer> {
    match ty {
        "wt_cleanup" => Some(cleanup(a, client)),
        "wt_remove" => Some(remove(a, client)),
        _ => None,
    }
}

fn root_of(a: &Value) -> Option<&str> {
    s(a, "repo_root").filter(|r| std::path::Path::new(r).is_dir())
}

fn cleanup(a: &Value, client: &Value) -> Answer {
    let Some(root) = root_of(a) else { return failed("Which repo? The row doesn't say") };
    let phone = client.get("remote").and_then(Value::as_bool).unwrap_or(false);
    match s(a, "phase").unwrap_or("plan") {
        "plan" => {
            let (code, v) = wt(&["cleanup-merged", "--repo", root], root, client);
            if code == 0 {
                return (json!({ "ok": true, "nothing": true, "notice": nothing_words(&v), "skip": v.get("skip") }), 0);
            }
            if code != 2 || s(&v, "token").is_none() {
                return failed(s(&v, "error").unwrap_or("wt cleanup-merged failed").to_string());
            }
            (json!({ "ok": true, "plan": v, "confirm": cleanup_confirm(&v, phone), "token": v["token"] }), 0)
        }
        "run" => {
            let Some(token) = s(a, "token").filter(|t| !t.is_empty()) else { return failed("No plan to run; ⌘E again") };
            let (code, v) = wt(&["cleanup-merged", "--repo", root, "--yes", "--plan", token], root, client);
            if code == 2 {
                return notice("The list changed since you looked · nothing was removed · ⌘E again");
            }
            if code != 0 {
                return failed(s(&v, "error").unwrap_or("wt cleanup-merged failed").to_string());
            }
            let removed: Vec<String> = as_arr(v.get("removed").unwrap_or(&Value::Null)).iter().map(js_string).collect();
            let bad = as_arr(v.get("failed").unwrap_or(&Value::Null));
            // Found at the last moment (a change, a commit, a program): kept.
            let kept: Vec<String> = as_arr(v.get("skip").unwrap_or(&Value::Null))
                .iter()
                .filter(|x| x.get("now").and_then(Value::as_bool) == Some(true))
                .map(|x| format!("{} ({})", s(x, "label").unwrap_or(""), s(x, "why").unwrap_or("")))
                .collect();
            let text = if !kept.is_empty() {
                let done = if removed.is_empty() { "Removed nothing".to_string() } else { format!("Removed {}", removed.join(", ")) };
                format!("{done} · kept {}", kept.join(", "))
            } else if bad.is_empty() {
                format!("Removed {}", removed.join(", "))
            } else {
                format!(
                    "Removed {} of {} · {}: {}",
                    removed.len(),
                    removed.len() + bad.len(),
                    s(&bad[0], "label").unwrap_or(""),
                    s(&bad[0], "error").unwrap_or("")
                )
            };
            (json!({ "ok": true, "removed": removed, "failed": bad, "notice": text }), 0)
        }
        _ => failed("Unknown step"),
    }
}

/// A path with its symlinks resolved; as it is when it doesn't exist.
pub(crate) fn canonical(p: &str) -> String {
    std::fs::canonicalize(p).map(|c| c.to_string_lossy().into_owned()).unwrap_or_else(|_| p.to_string())
}

/// Whether path is a folder inside <root>/.worktrees/ (both canonical).
pub(crate) fn in_worktrees_dir(root: &str, path: &str) -> bool {
    let top = format!("{}/.worktrees/", canonical(root).trim_end_matches('/'));
    let p = canonical(path);
    p.starts_with(&top) && p.len() > top.len()
}

/// The worktree at path, asked afresh: merged (wt list reads GitHub and
/// git now), wt's dry run for exactly that folder, and nothing it would
/// lose. Err: the answer that refuses.
fn removable(root: &str, path: &str, name: &str, client: &Value) -> Result<Value, Answer> {
    if !path.starts_with('/') || !in_worktrees_dir(root, path) {
        return Err(notice(format!("{name} isn't in {}/.worktrees/ · nothing removed", root.trim_end_matches('/'))));
    }
    let want = canonical(path);
    let (code, list) = wt(&["list", "--repo", root], root, client);
    let row = as_arr(list.get("worktrees").unwrap_or(&Value::Null)).iter().find(|w| s(w, "path").map(canonical).as_deref() == Some(want.as_str())).cloned();
    let Some(row) = row.filter(|_| code == 0) else {
        return Err(failed(format!("Couldn't read {name}'s state: {}", s(&list, "error").unwrap_or("it isn't a worktree any more"))));
    };
    if row["merged"] != json!(true) {
        return Err(notice(format!("{name} isn't merged any more · nothing removed")));
    }
    let (code, v) = wt(&["remove", path, "--repo", root], root, client);
    let plan = v.get("plan").cloned().unwrap_or(Value::Null);
    if code != 2 || plan.is_null() {
        return Err(failed(s(&v, "error").unwrap_or("wt remove failed").to_string()));
    }
    if s(&plan, "path").map(canonical).as_deref() != Some(want.as_str()) {
        return Err(failed(format!("wt planned {} for {name}; nothing removed", s(&plan, "path").unwrap_or("another folder"))));
    }
    if let Some(why) = refusal(&plan) {
        return Err(notice(why));
    }
    Ok(plan)
}

/// One worktree, named by its folder (an absolute path), never by the name
/// a row shows (an issue ID can be another worktree's folder name). Both
/// steps check everything again; the run also tells wt to refuse anything
/// that would lose work, whatever the token.
fn remove(a: &Value, client: &Value) -> Answer {
    let Some(root) = root_of(a) else { return failed("Which repo? The row doesn't say") };
    let Some(path) = s(a, "path").filter(|p| !p.is_empty()) else { return failed("Which worktree? The row doesn't say") };
    let name = s(a, "label").filter(|l| !l.is_empty()).unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path));
    match s(a, "phase").unwrap_or("plan") {
        "plan" => {
            let plan = match removable(root, path, name, client) {
                Ok(p) => p,
                Err(answer) => return answer,
            };
            let label = s(&plan, "label").unwrap_or(name);
            let phone = client.get("remote").and_then(Value::as_bool).unwrap_or(false);
            let (b_title, b_sub) = if phone { (24, 30) } else { (38, 44) };
            let item = match s(&plan, "branch").filter(|b| *b != label) {
                Some(b) => format!("{label} · {b}"),
                None => label.to_string(),
            };
            let confirm = json!({ "title": format!("Remove {label}?"), "item": cut_end(&item, b_title), "subtitle": cut_end("its worktree, branch and tab · nothing lost", b_sub) });
            (json!({ "ok": true, "plan": plan, "confirm": confirm, "token": plan["token"] }), 0)
        }
        "run" => {
            let Some(token) = s(a, "token").filter(|t| !t.is_empty()) else { return failed("No plan to run; ⌘E again") };
            let plan = match removable(root, path, name, client) {
                Ok(p) => p,
                Err(answer) => return answer,
            };
            if s(&plan, "token") != Some(token) {
                return notice(format!("{name} changed since you looked · nothing was removed · ⌘E again"));
            }
            let label = s(&plan, "label").unwrap_or(name).to_string();
            let (code, v) = wt(&["remove", path, "--repo", root, "--yes", "--plan", token, "--clean-only"], root, client);
            if code == 2 {
                return notice(format!("{label} changed since you looked · nothing was removed · ⌘E again"));
            }
            if code != 0 {
                return failed(s(&v, "error").unwrap_or("wt remove failed").to_string());
            }
            (json!({ "ok": true, "removed": [label], "notice": format!("Removed {label}") }), 0)
        }
        _ => failed("Unknown step"),
    }
}

#[cfg(test)]
mod tests;
