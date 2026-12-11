// The next step: one row whose content follows the worktree tab's state.
// The first state that holds wins; with none there is no row.
//   1 merged and clean   -> remove this worktree      (wt remove's plan token)
//   2 CI failing         -> the failing-run row       (round 3's; ↩ opens its log)
//   3 behind the base    -> merge the base into it    (wt sync --merge)
//   4 approved and green -> "ready": no row; ↩ on the PR opens it (⌘E never merges)
//   5 no PR, ahead >= 1  -> a draft PR                (wt push, then gh pr create --draft)
use serde_json::{json, Value};

use rexmods::sys::git;
use rexmods::util::s;

#[derive(Debug, PartialEq)]
pub enum Next {
    Remove,
    Sync { behind: u64, base: String },
    Create { ahead: u64, base: String },
    Ready,
    None,
}

/// The git facts the state needs that ql's status doesn't carry: how far
/// behind the base this branch is, and which base. One cheap git call.
pub fn extra(status: Option<&Value>, cwd: &str) -> Option<Value> {
    let st = status?;
    let branch = s(st, "branch")?;
    let pr = st.get("pr").filter(|p| !p.is_null());
    // The PR's base; without a PR the base wt recorded for the branch (a
    // flight branch, say), else origin's default branch.
    let base = pr
        .and_then(|p| s(p, "base"))
        .map(String::from)
        .or_else(|| rexmods::repo::recorded_base(cwd, Some(branch)).map(|b| b.strip_prefix("origin/").unwrap_or(&b).to_string()))
        .or_else(|| {
            let h = git(&["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"], cwd, 3000);
            (h.code == 0).then(|| h.stdout.trim().trim_start_matches("origin/").to_string()).filter(|b| !b.is_empty())
        })?;
    if base == branch {
        return None;
    }
    let r = git(&["rev-list", "--count", &format!("HEAD..origin/{base}")], cwd, 3000);
    let behind = (r.code == 0).then(|| r.stdout.trim().parse::<u64>().ok()).flatten();
    Some(json!({ "base": base, "behind": behind }))
}

pub fn of(status: Option<&Value>, extra: Option<&Value>) -> Next {
    let Some(st) = status else { return Next::None };
    let git = &st["git"];
    let (ahead, dirty) = (git["ahead"].as_u64().unwrap_or(0), git["dirty"].as_u64().unwrap_or(0));
    let pr = st.get("pr").filter(|p| !p.is_null());
    let state = pr.and_then(|p| s(p, "state"));
    if state == Some("MERGED") && dirty == 0 && ahead == 0 {
        return Next::Remove;
    }
    let base = extra.and_then(|e| s(e, "base")).unwrap_or("main").to_string();
    if state == Some("OPEN") {
        let rollup = pr.map(crate::menu::checks).unwrap_or(crate::menu::Checks { failed: vec![], pending: 0, total: 0 });
        if !rollup.failed.is_empty() {
            return Next::None; // state 2: the failing-run row is the step
        }
        if let Some(behind) = extra.and_then(|e| e["behind"].as_u64()).filter(|b| *b > 0) {
            return Next::Sync { behind, base };
        }
        let approved = pr.is_some_and(|p| s(p, "decision") == Some("APPROVED") || crate::menu::approved(p));
        if approved && rollup.pending == 0 && rollup.total > 0 && pr.is_some_and(|p| p["isDraft"] != json!(true)) {
            return Next::Ready;
        }
        return Next::None;
    }
    if pr.is_none() && ahead >= 1 && st.get("branch").is_some() && state != Some("CLOSED") {
        return Next::Create { ahead, base };
    }
    Next::None
}

/// The category's detail for a step (≤14).
pub fn detail(n: &Next) -> Option<String> {
    match n {
        Next::Remove => Some("merged".into()),
        Next::Sync { behind, .. } => Some(format!("↓{behind} · sync")),
        Next::Create { ahead, .. } => Some(format!("↑{ahead} · no PR")),
        Next::Ready => Some("ready".into()),
        Next::None => None,
    }
}

#[cfg(test)]
mod tests;
