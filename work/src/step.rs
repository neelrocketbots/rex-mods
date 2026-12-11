// The next step's changes: a draft PR (push, then gh pr create --draft) and
// the base merged into the branch (wt sync --merge). Two steps each, like the
// cleanup: phase "plan" asks the sources again and answers the confirm (nothing
// changes), phase "run" does it after the person confirmed (Mac and phone).
// Never --force, --rebase, --keep-conflicts, --admin or --auto; never merges a PR.
use serde_json::{json, Value};

use rexmods::sys::{git, run, Opts};
use rexmods::util::{as_arr, s};

use crate::act::{failed, Answer};
use crate::clean::{notice, wt};
use crate::rows::cut_end;

fn name_ok(x: &str) -> bool {
    !x.is_empty() && x.len() <= 120 && !x.starts_with('-') && x.chars().all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c))
}

fn count(args: &[&str], cwd: &str) -> Option<u64> {
    let r = git(args, cwd, 8000);
    (r.code == 0).then(|| r.stdout.trim().parse().ok()).flatten()
}

fn widths(client: &Value) -> (usize, usize) {
    if client.get("remote").and_then(Value::as_bool).unwrap_or(false) {
        (24, 30)
    } else {
        (38, 44)
    }
}

pub fn act(ty: &str, a: &Value, client: &Value) -> Option<Answer> {
    match ty {
        "pr_create" => Some(create(a, client)),
        "wt_sync" => Some(sync(a, client)),
        _ => None,
    }
}

/// The commit subjects (newest first, at most 20) of base..HEAD, for the body.
fn subjects(cwd: &str, base: &str) -> Vec<String> {
    let r = git(&["log", "--format=%s", "-n", "20", &format!("origin/{base}..HEAD")], cwd, 8000);
    if r.code != 0 {
        return vec![];
    }
    r.stdout.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

pub fn body(subjects: &[String], issue_url: Option<&str>) -> String {
    let mut b = subjects.iter().map(|x| format!("- {x}")).collect::<Vec<_>>().join("\n");
    if let Some(u) = issue_url.filter(|u| u.starts_with("https://")) {
        b.push_str(&format!("\n\nIssue: {u}"));
    }
    b
}

/// A commit a ref names now (full SHA), or None.
fn sha(cwd: &str, name: &str) -> Option<String> {
    let r = git(&["rev-parse", "--verify", "--quiet", &format!("{name}^{{commit}}")], cwd, 8000);
    (r.code == 0).then(|| r.stdout.trim().to_string()).filter(|x| x.len() >= 40)
}

/// The branch checked out in path now (None: detached or unreadable).
fn branch_now(path: &str) -> Option<String> {
    let r = git(&["symbolic-ref", "--quiet", "--short", "HEAD"], path, 5000);
    (r.code == 0).then(|| r.stdout.trim().to_string()).filter(|b| !b.is_empty())
}

/// A base as a branch name: "origin/main" and "main" are both "main".
pub fn base_name(b: &str) -> &str {
    b.strip_prefix("origin/").unwrap_or(b)
}

/// The confirm's item: the label and the title, the label once when the
/// title starts with it ("MOSS-445 Address autocomplete", not twice).
pub fn pr_item(label: &str, title: &str) -> String {
    let t = title.trim();
    if t.is_empty() || t == label {
        label.to_string()
    } else if t.starts_with(&format!("{label} ")) || t.starts_with(&format!("{label}:")) {
        t.to_string()
    } else {
        format!("{label} {t}")
    }
}

/// The confirm's subtitle: the base first, so a narrow screen still shows
/// where the PR goes (the base's middle is cut, never its end).
pub fn pr_subtitle(base: &str, to_push: u64, width: usize) -> String {
    let tail = match (to_push, width < 40) {
        (0, _) => String::new(),
        (n, true) => format!(" · ↑{n}"),
        (n, false) => format!(" · ↑{n} to origin"),
    };
    let room = width.saturating_sub("into ".chars().count() + tail.chars().count()).max(8);
    cut_end(&format!("into {}{tail}", crate::rows::cut_middle(base, room)), width)
}

fn create(a: &Value, client: &Value) -> Answer {
    let (Some(root), Some(path), Some(label), Some(branch), Some(base), Some(slug)) =
        (s(a, "repo_root"), s(a, "path"), s(a, "label"), s(a, "branch"), s(a, "base"), s(a, "slug"))
    else {
        return failed("This row is missing what it needs; ⌘E again");
    };
    let base = base_name(base);
    if ![label, branch, base, slug].iter().all(|x| name_ok(x)) || !path.starts_with('/') || !std::path::Path::new(path).is_dir() {
        return failed("This row has a name I won't pass on; ⌘E again");
    }
    // The folder's branch now: the row's, or nothing is pushed.
    if branch_now(path).as_deref() != Some(branch) {
        return notice(format!("{label} isn't on {branch} now · nothing was pushed · ⌘E again"));
    }
    let title: String = s(a, "title").unwrap_or(branch).chars().filter(|c| !c.is_control()).take(120).collect();
    let Some(head) = sha(path, "HEAD") else { return failed(format!("git can't read {label}'s commit")) };
    match s(a, "phase").unwrap_or("plan") {
        "plan" => {
            // Asked again: is there a PR now, and what would be pushed?
            let r = run(
                "gh",
                &["pr", "list", "--head", branch, "-R", slug, "--state", "all", "--json", "number,state", "--limit", "1"],
                Opts::timeout(30_000).cwd(path),
            );
            if r.code != 0 {
                return failed(format!("GitHub didn't answer: {}", r.last_err_line()));
            }
            let existing: Value = serde_json::from_str(&r.stdout).unwrap_or(json!([]));
            if let Some(n) = as_arr(&existing).first().and_then(|p| p["number"].as_i64()) {
                return notice(format!("#{n} already exists for {branch} · ⌘E again"));
            }
            let ahead = count(&["rev-list", "--count", &format!("origin/{base}..{head}")], path).unwrap_or(0);
            if ahead == 0 {
                return notice(format!("{branch} has nothing {base} lacks · no PR to open"));
            }
            let to_push = count(&["rev-list", "--count", &format!("@{{u}}..{head}")], path).unwrap_or(ahead);
            let (wt_, ws_) = widths(client);
            let confirm = json!({ "title": "Push and open a draft PR?", "item": cut_end(&pr_item(label, &title), wt_), "subtitle": pr_subtitle(base, to_push, ws_), "base": base });
            // The token is the commit confirmed: exactly it is pushed, and only while the branch is still there.
            (
                json!({ "ok": true, "plan": { "ahead": ahead, "to_push": to_push, "base": base, "head": head, "subjects": subjects(path, base) }, "confirm": confirm, "token": head }),
                0,
            )
        }
        "run" => {
            if s(a, "token") != Some(head.as_str()) {
                return notice(format!("{branch} changed since you looked · nothing was pushed · ⌘E again"));
            }
            let to_push = count(&["rev-list", "--count", &format!("@{{u}}..{head}")], path).unwrap_or(0);
            let (code, v) = wt(&["push", path, "--repo", root, "--expect-head", &head], path, client);
            if code == 2 {
                return notice(format!("{branch} changed since you looked · nothing was pushed · ⌘E again"));
            }
            if code != 0 {
                return failed(s(&v, "error").unwrap_or("wt push failed").to_string());
            }
            let text = body(&subjects(path, base), s(a, "issue_url"));
            let r = run(
                "gh",
                &["pr", "create", "--draft", "--base", base, "--head", branch, "-R", slug, "--title", &title, "--body", &text],
                Opts::timeout(60_000).cwd(path),
            );
            if r.code != 0 {
                return (
                    json!({ "ok": true, "refused": true, "notice": format!("GitHub didn't answer · {to_push} commit{} are on origin · ⌘E to retry", if to_push == 1 { "" } else { "s" }) }),
                    0,
                );
            }
            let url = r.stdout.lines().rev().find(|l| l.starts_with("https://")).unwrap_or("").to_string();
            (json!({ "ok": true, "created": url, "notice": format!("Opened a draft PR into {base}") }), 0)
        }
        _ => failed("Unknown step"),
    }
}

/// Merge the confirmed base into the worktree: the plan fetches the base
/// and pins HEAD and the base's commit (the token); the run merges exactly
/// that commit (wt sync --expect-base, no fetch), only while HEAD is the one
/// confirmed, on the base that was confirmed (--base).
fn sync(a: &Value, client: &Value) -> Answer {
    let (Some(root), Some(path), Some(label), Some(base)) = (s(a, "repo_root"), s(a, "path"), s(a, "label"), s(a, "base")) else {
        return failed("This row is missing what it needs; ⌘E again");
    };
    let base = base_name(base);
    if ![label, base].iter().all(|x| name_ok(x)) || !path.starts_with('/') || !std::path::Path::new(path).is_dir() {
        return failed("This row has a name I won't pass on; ⌘E again");
    }
    if let Some(want) = s(a, "branch").filter(|b| !b.is_empty()) {
        if branch_now(path).as_deref() != Some(want) {
            return notice(format!("{label} isn't on {want} now · nothing was merged · ⌘E again"));
        }
    }
    let dirty = git(&["status", "--porcelain"], path, 8000).stdout.lines().filter(|l| !l.trim().is_empty()).count();
    if dirty > 0 {
        return notice(format!(
            "{label} has {dirty} uncommitted file{} · commit or stash {} first",
            if dirty == 1 { "" } else { "s" },
            if dirty == 1 { "it" } else { "them" }
        ));
    }
    let Some(head) = sha(path, "HEAD") else { return failed(format!("git can't read {label}'s commit")) };
    match s(a, "phase").unwrap_or("plan") {
        "plan" => {
            let f = git(&["fetch", "origin", base], path, 60_000);
            if f.code != 0 {
                return failed(format!("Couldn't fetch {base}: {}", f.stderr.trim().lines().last().unwrap_or("git fetch failed")));
            }
            let Some(tip) = sha(path, &format!("origin/{base}")) else { return failed(format!("git can't read origin/{base}")) };
            let behind = count(&["rev-list", "--count", &format!("{head}..{tip}")], path).unwrap_or(0);
            if behind == 0 {
                return notice(format!("{label} is up to date with {base}"));
            }
            let (wt_, ws_) = widths(client);
            let confirm = json!({ "title": format!("Merge {base} into {label}?"), "item": cut_end(&format!("{base} → {label}"), wt_),
                "subtitle": cut_end(&format!("{behind} commit{} · stops on a conflict", if behind == 1 { "" } else { "s" }), ws_) });
            (
                json!({ "ok": true, "plan": { "behind": behind, "head": head, "base": base, "base_sha": tip }, "confirm": confirm, "token": format!("{head}:{tip}") }),
                0,
            )
        }
        "run" => {
            let (want_head, want_base) = s(a, "token").and_then(|t| t.split_once(':')).unwrap_or(("", ""));
            if want_head != head || want_base.len() < 40 || !want_base.chars().all(|c| c.is_ascii_hexdigit()) {
                return notice(format!("{label} or {base} changed since you looked · nothing was merged · ⌘E again"));
            }
            let origin_base = format!("origin/{base}");
            let (code, v) =
                wt(&["sync", path, "--merge", "--repo", root, "--base", &origin_base, "--expect-head", &head, "--expect-base", want_base], path, client);
            if code == 2 {
                return notice(format!("{label} or {base} changed since you looked · nothing was merged · ⌘E again"));
            }
            if code != 0 {
                let n = as_arr(v.get("conflicts").unwrap_or(&Value::Null)).len();
                if n > 0 {
                    return notice(format!(
                        "{n} {} with {base} · nothing changed · resolve in {label}",
                        if n == 1 { "file conflicts" } else { "files conflict" }
                    ));
                }
                return failed(s(&v, "error").unwrap_or("wt sync failed").to_string());
            }
            (json!({ "ok": true, "notice": format!("Merged {base} into {label}") }), 0)
        }
        _ => failed("Unknown step"),
    }
}

#[cfg(test)]
mod tests;
