// Where a branch is pushed and what isn't there yet, the one rule for every
// unit (tab labels, wt list): ahead/behind count against origin/<branch>,
// not the branch's tracking branch, which for a worktree made with
// `-b x origin/<base>` is its base.
use crate::sys::{git, join2, join3};

const REMOTE: &str = "origin";

/// The upstream a branch was pushed to: its tracking branch when that has the
/// same name, else origin/<branch> when it exists; None when never pushed.
pub fn pushed_to(path: &str, branch: Option<&str>) -> Option<String> {
    let branch = branch.filter(|b| !b.is_empty())?;
    // Both at once (each ~30 ms; labels and Cmd-L wait on this).
    let at_u = format!("{branch}@{{u}}");
    let remote = format!("refs/remotes/{REMOTE}/{branch}");
    let (up, r) = join2(
        || git(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", &at_u], path, 5000),
        || git(&["rev-parse", "--verify", "--quiet", &remote], path, 5000),
    );
    let u = up.stdout.trim();
    if up.code == 0 && u.ends_with(&format!("/{branch}")) {
        return Some(u.to_string());
    }
    (r.code == 0).then(|| format!("{REMOTE}/{branch}"))
}

#[derive(Debug, Clone, PartialEq)]
pub struct PushState {
    pub upstream: Option<String>,
    /// None: git couldn't say.
    pub ahead: Option<i64>,
    pub behind: Option<i64>,
    /// A git call it needed didn't run (see Out::failed): the rest is a guess.
    pub unread: bool,
}

/// ahead: the commits not pushed (never pushed: the commits on no remote
/// branch; 0 without an origin); behind: the upstream's commits not here (0
/// when never pushed). None counts when git can't say.
///
/// Every git call it may need runs at once (one round of ~30 ms, not three:
/// labels and Cmd-L wait on this); the answer is what asking them one after
/// another gives.
pub fn push_state(path: &str, branch: Option<&str>) -> PushState {
    let Some(branch) = branch.filter(|b| !b.is_empty()) else { return PushState { upstream: None, ahead: Some(0), behind: Some(0), unread: false } };
    let at_u = format!("{branch}@{{u}}");
    let remote = format!("refs/remotes/{REMOTE}/{branch}");
    let guess = format!("{REMOTE}/{branch}");
    let range = format!("{guess}...HEAD");
    let url = format!("remote.{REMOTE}.url");
    let (up, r, (counted, (origin, unpushed))) = join3(
        || git(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", &at_u], path, 5000),
        || git(&["rev-parse", "--verify", "--quiet", &remote], path, 5000),
        || {
            join2(
                || git(&["rev-list", "--left-right", "--count", &range], path, 10_000),
                || join2(|| git(&["config", "--get", &url], path, 5000), || git(&["rev-list", "--count", "HEAD", "--not", "--remotes"], path, 10_000)),
            )
        },
    );
    let unread = [&up, &r, &counted, &origin, &unpushed].iter().any(|o| o.failed());
    let u = up.stdout.trim();
    let upstream = if up.code == 0 && u.ends_with(&format!("/{branch}")) { Some(u.to_string()) } else { (r.code == 0).then(|| guess.clone()) };
    if let Some(upstream) = upstream {
        let r = if upstream == guess { counted } else { git(&["rev-list", "--left-right", "--count", &format!("{upstream}...HEAD")], path, 10_000) };
        let (behind, ahead) = if r.code == 0 { counts(&r.stdout) } else { (None, None) };
        return PushState { upstream: Some(upstream), ahead, behind, unread: unread || r.failed() };
    }
    // No origin at all (a local-only repo): there's nowhere to push.
    if origin.code != 0 {
        return PushState { upstream: None, ahead: Some(0), behind: Some(0), unread };
    }
    PushState { upstream: None, ahead: if unpushed.code == 0 { js_number(unpushed.stdout.trim()) } else { None }, behind: Some(0), unread }
}

/// "3\t1" -> (3, 1), as JS split(/\s+/).map(Number).
pub fn counts(text: &str) -> (Option<i64>, Option<i64>) {
    let mut it = text.split_whitespace();
    (it.next().and_then(js_number), it.next().and_then(js_number))
}

/// Number(s) for a count git printed.
pub fn js_number(s: &str) -> Option<i64> {
    let t = s.trim();
    if t.is_empty() {
        return Some(0);
    }
    t.parse().ok()
}
