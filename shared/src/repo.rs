// A repo's bases, shared by wt and rxo: origin's default branch and the base
// wt create recorded for a branch (git config branch.<b>.herdrBase, the same
// key as herdr-mods' issue-worktree).
use crate::sys::git;

pub const REMOTE: &str = "origin";

pub fn base_key(branch: &str) -> String {
    format!("branch.{branch}.herdrBase")
}

/// The default base: origin's default branch (origin/HEAD), else
/// origin/master, else origin/main.
pub fn default_base(root: &str) -> String {
    let head = git(&["symbolic-ref", "--quiet", "--short", &format!("refs/remotes/{REMOTE}/HEAD")], root, 5000);
    let h = head.stdout.trim();
    if head.code == 0 && h.starts_with(&format!("{REMOTE}/")) {
        return h.to_string();
    }
    for b in ["master", "main"] {
        if git(&["rev-parse", "--verify", "--quiet", &format!("refs/remotes/{REMOTE}/{b}")], root, 5000).code == 0 {
            return format!("{REMOTE}/{b}");
        }
    }
    format!("{REMOTE}/master")
}

/// The base wt create recorded for the branch, or None.
pub fn recorded_base(root: &str, branch: Option<&str>) -> Option<String> {
    let branch = branch.filter(|b| !b.is_empty())?;
    let r = git(&["config", "--get", &base_key(branch)], root, 5000);
    let v = r.stdout.trim();
    (r.code == 0 && !v.is_empty()).then(|| v.to_string())
}
