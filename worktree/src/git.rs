// Git for worktrees: finding the repo and its worktrees, each one's state,
// creating, syncing, pushing, and what blocks a removal. Ported from
// herdr-mods issue-worktree (wtgit.js, main.js). Nothing here force-pushes.
use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use rexmods::config::join;
use rexmods::repo::{base_key, default_base, recorded_base, REMOTE};
use rexmods::sys::{exists, git, join3, plural, run, Error, Opts, Res};
use rexmods::upstream::{counts, push_state};
use rexmods::util::s;

use crate::parse::{folder_label, parse_status, parse_worktree_list, Wt};

pub const GIT_TIMEOUT: u64 = 60_000;

/// The repo: its git dir, root (main checkout) and name.
#[derive(Debug, Clone)]
pub struct Repo {
    pub git_dir: String,
    pub root: String,
    pub name: String,
}

pub fn basename(p: &str) -> String {
    let t = p.trim_end_matches('/');
    t.rsplit('/').next().unwrap_or(t).to_string()
}

pub fn dirname(p: &str) -> String {
    let t = if p.len() > 1 { p.trim_end_matches('/') } else { p };
    match t.rfind('/') {
        Some(0) => "/".into(),
        Some(i) => t[..i].to_string(),
        None => ".".into(),
    }
}

/// path.resolve(p) against the current folder, normalised.
pub fn resolve(p: &str) -> String {
    let base = cwd();
    let full = if p.starts_with('/') { p.to_string() } else { format!("{base}/{p}") };
    let mut parts: Vec<&str> = Vec::new();
    for seg in full.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            x => parts.push(x),
        }
    }
    format!("/{}", parts.join("/"))
}

/// process.cwd(): the real current folder.
pub fn cwd() -> String {
    std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_else(|_| "/".into())
}

/// The repo a folder belongs to, from any of its worktrees.
pub fn repo_of(cwd: &str) -> Res<Repo> {
    if cwd.is_empty() || !exists(cwd) {
        return Err(Error::wt(format!("No such folder: {cwd}")));
    }
    let common = git(&["rev-parse", "--path-format=absolute", "--git-common-dir"], cwd, 10_000);
    if common.code != 0 {
        return Err(Error::wt(format!("Not inside a git repository: {cwd}")));
    }
    let git_dir = common.stdout.trim().to_string();
    let root = match git_dir.strip_suffix("/.git") {
        Some(r) => r.to_string(),
        None => git(&["rev-parse", "--show-toplevel"], cwd, GIT_TIMEOUT).stdout.trim().to_string(),
    };
    let name = basename(&root);
    Ok(Repo { git_dir, root, name })
}

/// The repo's worktrees other than the main checkout, newest commit first.
pub fn worktrees(root: &str) -> Vec<Wt> {
    let (list, refs) = rexmods::sys::join2(
        || git(&["worktree", "list", "--porcelain"], root, GIT_TIMEOUT),
        || git(&["for-each-ref", "--format=%(refname:short)%09%(committerdate:unix)", "refs/heads"], root, GIT_TIMEOUT),
    );
    worktrees_from(&list, &refs, root)
}

/// The same from `git worktree list --porcelain` and the for-each-ref
/// answer, asked already.
pub fn worktrees_from(list: &rexmods::sys::Out, refs: &rexmods::sys::Out, root: &str) -> Vec<Wt> {
    if list.code != 0 {
        return vec![];
    }
    parse_worktree_list(&list.stdout, &refs.stdout)
        .into_iter()
        .map(|mut w| {
            w.label = folder_label(&w.path, root);
            w
        })
        .collect()
}

/// A path with its symlinks resolved (/tmp -> /private/tmp); as it is when
/// it doesn't exist.
pub fn canonical(p: &str) -> String {
    std::fs::canonicalize(p).map(|c| c.to_string_lossy().into_owned()).unwrap_or_else(|_| p.to_string())
}

/// Whether path is a folder inside <root>/.worktrees/ (both canonical):
/// the only place wt removes a worktree from.
pub fn in_worktrees_dir(root: &str, path: &str) -> bool {
    let top = format!("{}/.worktrees/", canonical(root).trim_end_matches('/'));
    let p = canonical(path);
    p.starts_with(&top) && p.len() > top.len() && !p[top.len()..].split('/').any(|s| s == "..")
}

/// A worktree named by its label (MOSS-438), branch, folder name or path.
/// An absolute path names that folder only (canonical), never a label or a
/// branch that happens to read the same.
pub fn resolve_worktree(root: &str, r: Option<&str>) -> Res<Wt> {
    let Some(r) = r.filter(|x| !x.is_empty()) else { return Err(Error::wt("Name a worktree (its folder, branch or path)")) };
    let list = worktrees(root);
    if r.starts_with('/') {
        let want = canonical(r);
        return list
            .iter()
            .find(|w| canonical(&w.path) == want)
            .cloned()
            .ok_or_else(|| Error::wt(format!("No worktree at {r} in {} (wt list shows them)", basename(root))));
    }
    let abs = resolve(r);
    let hit = list
        .iter()
        .find(|w| w.label == r)
        .or_else(|| list.iter().find(|w| w.branch.as_deref() == Some(r)))
        .or_else(|| list.iter().find(|w| w.path == abs || w.path == r))
        .or_else(|| list.iter().find(|w| basename(&w.path) == r));
    hit.cloned().ok_or_else(|| Error::wt(format!("No worktree \"{r}\" in {} (wt list shows them)", basename(root))))
}

pub fn record_base(root: &str, branch: &str, base: &str) {
    git(&["config", &base_key(branch), base], root, 5000);
}
pub fn forget_base(root: &str, branch: &str) {
    git(&["config", "--unset", &base_key(branch)], root, 5000);
}
pub fn base_of(root: &str, branch: Option<&str>, pr: Option<&Value>) -> String {
    if let Some(b) = recorded_base(root, branch) {
        return b;
    }
    match pr.and_then(|p| s(p, "baseRefName")).filter(|b| !b.is_empty()) {
        Some(b) => format!("{REMOTE}/{b}"),
        None => default_base(root),
    }
}

/// A worktree's state: { dirty, files, ahead, behind, upstream, head, subject,
/// committed (unix s), base, commits }.
pub fn row_state(root: &str, w: &Wt, pr: Option<&Value>) -> Option<Value> {
    let ((st, log), base, push) = join3(
        || {
            rexmods::sys::join2(
                || git(&["status", "--porcelain=v2", "--branch"], &w.path, 20_000),
                || git(&["log", "-1", "--format=%s%x09%ct"], &w.path, 10_000),
            )
        },
        || base_of(root, w.branch.as_deref(), pr),
        || push_state(&w.path, w.branch.as_deref()),
    );
    if st.code != 0 {
        return None;
    }
    let s = parse_status(&st.stdout);
    let l = log.stdout.strip_suffix('\n').unwrap_or(&log.stdout);
    let mut parts = l.split('\t');
    let subject = parts.next().unwrap_or("").to_string();
    let at = parts.next().unwrap_or("0");
    let committed = at.trim().parse::<f64>().ok().filter(|x| x.is_finite()).unwrap_or(0.0);
    let since = git(&["rev-list", "--left-right", "--count", &format!("{base}...HEAD")], &w.path, 15_000);
    let commits = if since.code == 0 { counts(&since.stdout).1 } else { None };
    Some(json!({ "dirty": s.files.len(), "files": s.files.iter().map(|f| f.path.clone()).collect::<Vec<_>>(), "ahead": push.ahead, "behind": push.behind,
        "upstream": push.upstream, "head": s.head, "subject": subject, "committed": committed as i64, "base": base, "commits": commits }))
}

fn ref_of(cwd: &str, name: &str) -> Option<String> {
    let r = git(&["rev-parse", "--verify", "--quiet", &format!("{name}^{{commit}}")], cwd, 5000);
    (r.code == 0).then(|| r.stdout.trim().to_string())
}

/// How a worktree's branch ended, from git alone: { merged: "main" },
/// { untouched: true }, or None.
pub fn worktree_end(root: &str, w: &Wt, main_branch: Option<&str>, base: Option<&str>) -> Option<Value> {
    let branch = w.branch.as_deref()?;
    let head = ref_of(&w.path, "HEAD")?;
    let mut candidates: Vec<String> = Vec::new();
    for c in [recorded_base(root, Some(branch)), base.map(String::from), main_branch.map(String::from)].into_iter().flatten() {
        if !c.is_empty() && !candidates.contains(&c) {
            candidates.push(c);
        }
    }
    for t in candidates {
        let Some(tip) = ref_of(root, &t) else { continue };
        if git(&["merge-base", "--is-ancestor", &head, &tip], root, 10_000).code != 0 {
            continue;
        }
        let log = git(&["reflog", "show", "--format=%H", &format!("refs/heads/{branch}")], root, 10_000);
        let first = (log.code == 0).then(|| log.stdout.trim().rsplit('\n').next().unwrap_or("").to_string());
        let untouched = match &first {
            Some(f) if !f.is_empty() => head == *f,
            _ => head == tip,
        };
        if untouched {
            return Some(json!({ "untouched": true }));
        }
        let name = t.strip_prefix(&format!("{REMOTE}/")).unwrap_or(&t).to_string();
        return Some(json!({ "merged": name }));
    }
    None
}

/// The first 7 characters of a commit, or "unknown".
pub fn short_sha(s: Option<&str>) -> String {
    match s {
        Some(x) if !x.is_empty() => x.chars().take(7).collect(),
        _ => "unknown".into(),
    }
}

fn number(s: &str) -> Option<i64> {
    rexmods::upstream::js_number(s)
}

/// Commits on HEAD that a merged PR (head commit oid) doesn't have; without
/// that commit here, commits on no remote branch. None when git can't say.
pub fn unpushed_since(path: &str, oid: Option<&str>) -> Option<i64> {
    if let Some(oid) = oid.filter(|o| !o.is_empty()) {
        let anc = git(&["merge-base", "--is-ancestor", "HEAD", oid], path, 10_000);
        if anc.code == 0 {
            return Some(0);
        }
        if anc.code == 1 {
            let n = git(&["rev-list", "--count", &format!("{oid}..HEAD")], path, 10_000);
            if n.code == 0 {
                return number(&n.stdout);
            }
        }
    }
    let n = git(&["rev-list", "--count", "HEAD", "--not", "--remotes"], path, 10_000);
    if n.code == 0 {
        number(&n.stdout)
    } else {
        None
    }
}

pub fn unpushed(path: &str, branch: Option<&str>) -> Option<i64> {
    push_state(path, branch).ahead
}

pub fn dirty_files(path: &str) -> Res<Vec<String>> {
    let st = git(&["status", "--porcelain=v2", "--untracked-files=all"], path, 15_000);
    if st.code != 0 {
        let e = st.stderr.trim();
        return Err(Error::wt(if e.is_empty() { format!("git status failed in {path}") } else { e.to_string() }));
    }
    Ok(parse_status(&st.stdout).files.into_iter().map(|f| f.path).collect())
}

fn branch_of_base(base: &str) -> Option<&str> {
    base.strip_prefix(REMOTE).and_then(|r| r.strip_prefix('/'))
}

fn err_or(stderr: &str, fallback: impl FnOnce() -> String) -> Error {
    let e = stderr.trim();
    Error::wt(if e.is_empty() { fallback() } else { e.to_string() })
}

/// Fetch the base's branch when it's a remote one; a local base needs nothing.
pub fn fetch_base(root: &str, base: &str) -> Res<()> {
    let Some(b) = branch_of_base(base) else { return Ok(()) };
    let f = git(&["fetch", REMOTE, b], root, 120_000);
    if f.code != 0 {
        return Err(err_or(&f.stderr, || format!("git fetch {REMOTE} {b} failed")));
    }
    Ok(())
}

fn last_line(s: &str) -> String {
    s.trim().rsplit('\n').next().unwrap_or("").to_string()
}

/// What a sync was confirmed for: HEAD and the base's commit then. The
/// base's commit is merged as it was (no fetch), and only while HEAD is
/// still the one confirmed.
#[derive(Debug, Default, Clone)]
pub struct Pinned {
    pub head: Option<String>,
    pub base: Option<String>,
}

/// Sync with the base by "rebase" or "merge", after a fetch (pinned: the
/// confirmed commits, without one).
pub fn sync_with_base(root: &str, path: &str, base: &str, how: &str, keep_conflicts: bool, pin: &Pinned) -> Res<String> {
    let n = dirty_files(path)?.len();
    if n > 0 {
        return Err(Error::wt(format!("Commit or stash the {} first", plural(n as i64, "uncommitted change"))));
    }
    if let Some(want) = pin.head.as_deref().filter(|h| !h.is_empty()) {
        let now = ref_of(path, "HEAD");
        if now.as_deref() != Some(want) {
            return Err(Error::wt(format!("HEAD is at {} now, not {}; nothing was merged", short_sha(now.as_deref()), short_sha(Some(want)))).code(2));
        }
    }
    let target = match pin.base.as_deref().filter(|b| !b.is_empty()) {
        Some(sha) => {
            // The confirmed commit must be one of the base's (as fetched then).
            let ok = ref_of(path, sha).is_some_and(|c| c == sha)
                && ref_of(path, base).is_some_and(|tip| git(&["merge-base", "--is-ancestor", sha, &tip], path, 10_000).code == 0);
            if !ok {
                return Err(Error::wt(format!("{} isn't a commit of {base} here; nothing was merged", short_sha(Some(sha)))).code(2));
            }
            sha.to_string()
        }
        None => {
            fetch_base(root, base)?;
            base.to_string()
        }
    };
    let message = match (how, target != base) {
        ("merge", true) => {
            let branch = git(&["symbolic-ref", "--quiet", "--short", "HEAD"], path, 5000).stdout.trim().to_string();
            let what = if branch_of_base(base).is_some() { "remote-tracking branch" } else { "branch" };
            Some(format!("Merge {what} '{base}' into {branch}"))
        }
        _ => None,
    };
    let r = if how == "rebase" {
        git(&["rebase", &target], path, 120_000)
    } else if let Some(m) = &message {
        git(&["merge", "--no-edit", "-m", m, &target], path, 120_000)
    } else {
        git(&["merge", "--no-edit", &target], path, 120_000)
    };
    if r.code == 0 {
        return Ok(last_line(&r.stdout));
    }
    let conflict = format!("{}\n{}", r.stdout, r.stderr).contains("CONFLICT");
    if conflict && keep_conflicts {
        let u = git(&["diff", "--name-only", "--diff-filter=U"], path, 10_000);
        let files: Vec<&str> = u.stdout.split('\n').filter(|l| !l.is_empty()).collect();
        return Err(Error::wt(format!("The {how} stopped at conflicts; resolve them in {path}, then `git {how} --continue` (or --abort)"))
            .detail(json!({ "conflicts": files })));
    }
    // The files that conflicted, before the abort clears them: ⌘E names how many.
    let files: Vec<String> = if conflict {
        git(&["diff", "--name-only", "--diff-filter=U"], path, 10_000).stdout.lines().filter(|l| !l.is_empty()).map(String::from).collect()
    } else {
        Vec::new()
    };
    git(&[how, "--abort"], path, 30_000);
    if conflict {
        return Err(Error::wt(format!(
            "The {how} was stopped and undone: {} file{} conflict with {base}. Run again with --keep-conflicts to resolve them.",
            files.len().max(1),
            if files.len() == 1 { "" } else { "s" }
        ))
        .detail(json!({ "conflicts": files, "undone": true })));
    }
    let why = if conflict {
        "it hit conflicts".to_string()
    } else {
        let l = last_line(&r.stderr);
        if l.is_empty() {
            "it failed".into()
        } else {
            l
        }
    };
    Err(Error::wt(format!("The {how} was stopped and undone: {why}. Run again with --keep-conflicts to resolve them.")))
}

/// The commit a ref names now, or None.
pub fn sha_of(cwd: &str, name: &str) -> Option<String> {
    ref_of(cwd, name)
}

/// Push to origin/<branch> (same name) and track it. Never forced. With
/// expect: only when the branch is at that commit, and exactly that commit
/// is pushed (a commit made since the check isn't).
pub fn push(path: &str, branch: &str, expect: Option<&str>) -> Res<String> {
    let src = match expect.filter(|e| !e.is_empty()) {
        Some(want) => {
            let now = ref_of(path, &format!("refs/heads/{branch}"));
            if now.as_deref() != Some(want) {
                return Err(Error::wt(format!("{branch} is at {} now, not {}; nothing was pushed", short_sha(now.as_deref()), short_sha(Some(want)))).code(2));
            }
            want.to_string()
        }
        None => format!("refs/heads/{branch}"),
    };
    let pinned = src != format!("refs/heads/{branch}");
    let mut args = vec!["push"];
    if !pinned {
        args.push("-u");
    }
    let dst = format!("{src}:refs/heads/{branch}");
    args.extend([REMOTE, dst.as_str()]);
    let r = git(&args, path, 120_000);
    if r.code == 0 && pinned {
        git(&["branch", &format!("--set-upstream-to={REMOTE}/{branch}"), branch], path, 10_000);
    }
    if r.code != 0 {
        let msg = r.stderr.trim();
        if ["non-fast-forward", "fetch first", "rejected"].iter().any(|w| msg.contains(w)) {
            return Err(Error::wt(
                "The push was rejected: the remote has commits this branch doesn't (or history was rewritten). Merge first; wt never force-pushes.",
            ));
        }
        let l = last_line(msg);
        return Err(Error::wt(if l.is_empty() { "git push failed".into() } else { l }));
    }
    Ok(last_line(&r.stderr))
}

/// origin's branches (origin/...), newest first, from local refs.
pub fn remote_branches(root: &str) -> Vec<String> {
    let r = git(&["for-each-ref", "--sort=-committerdate", "--format=%(refname:short)", &format!("refs/remotes/{REMOTE}")], root, 10_000);
    r.stdout.split('\n').filter(|b| !b.is_empty() && *b != REMOTE && !b.ends_with("/HEAD")).map(String::from).collect()
}

/// .env files at the repo's root that git doesn't track.
pub fn env_files(root: &str) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(root) else { return vec![] };
    let mut names: Vec<String> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            (n.starts_with(".env") && std::fs::metadata(e.path()).map(|m| m.is_file()).unwrap_or(false)).then_some(n)
        })
        .collect();
    names.sort();
    if names.is_empty() {
        return names;
    }
    let mut args = vec!["ls-files".to_string(), "--".to_string()];
    args.extend(names.iter().cloned());
    let out = git(&args, root, 5000);
    let tracked: HashSet<&str> = out.stdout.split('\n').filter(|l| !l.is_empty()).collect();
    names.into_iter().filter(|n| !tracked.contains(n.as_str())).collect()
}

/// Copy them into a new worktree, never over a file that's there.
pub fn copy_env(root: &str, dir: &str, names: &[String]) {
    for n in names {
        let _ = copy_new(&join(root, n), &join(dir, n));
    }
}

/// Copy from to a file that must not exist yet (COPYFILE_EXCL): create_new
/// fails on anything there, a dangling symlink too, without a race.
fn copy_new(from: &str, to: &str) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut src = std::fs::File::open(from)?;
    let mode = src.metadata()?.permissions().mode() & 0o7777;
    let mut dst = std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(to)?;
    if let Err(e) = std::io::copy(&mut src, &mut dst) {
        drop(dst);
        let _ = std::fs::remove_file(to);
        return Err(e);
    }
    Ok(())
}

/// The setup command a repo probably wants, from its lockfile.
pub fn guess_setup(root: &str) -> String {
    for (file, cmd) in [
        ("pnpm-lock.yaml", "pnpm install"),
        ("yarn.lock", "yarn install"),
        ("bun.lockb", "bun install"),
        ("bun.lock", "bun install"),
        ("package-lock.json", "npm install"),
        ("Gemfile.lock", "bundle install"),
        ("uv.lock", "uv sync"),
    ] {
        if exists(&join(root, file)) {
            return cmd.into();
        }
    }
    String::new()
}

/// Keep .worktrees/ out of `git status` in repos that don't ignore it.
pub fn ensure_excluded(root: &str, git_dir: &str, folder: &str) {
    if git(&["check-ignore", "-q", &format!(".worktrees/{folder}")], root, 5000).code == 0 {
        return;
    }
    let file = join(&join(git_dir, "info"), "exclude");
    let _ = std::fs::create_dir_all(dirname(&file));
    let has = std::fs::read_to_string(&file).map(|t| t.split('\n').any(|l| l == ".worktrees" || l == ".worktrees/")).unwrap_or(false);
    if !has {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(&file) {
            let _ = f.write_all(b"\n.worktrees/\n");
        }
    }
}

/// Check out a PR's own head branch into dir, tracking origin's.
/// expect: the head the asker saw; the fetched one must be it (else nothing is created).
pub fn add_pr_worktree(root: &str, dir: &str, pr: &Value, expect: Option<&str>) -> Res<()> {
    let head = s(pr, "headRefName").unwrap_or("");
    let local = git(&["rev-parse", "--verify", "--quiet", &format!("refs/heads/{head}")], root, 5000).code == 0;
    let cross = rexmods::util::truthy(pr.get("isCrossRepository"));
    let number = pr.get("number").map(rexmods::util::js_string).unwrap_or_default();
    let src = if cross { format!("pull/{number}/head") } else { format!("+refs/heads/{head}:refs/remotes/{REMOTE}/{head}") };
    let f = git(&["fetch", REMOTE, &src], root, 120_000);
    if f.code != 0 {
        return Err(err_or(&f.stderr, || format!("git fetch {REMOTE} {src} failed")));
    }
    if let Some(want) = expect.filter(|w| !w.is_empty()) {
        let at = if local {
            format!("refs/heads/{head}")
        } else if cross {
            "FETCH_HEAD".into()
        } else {
            format!("refs/remotes/{REMOTE}/{head}")
        };
        let got = git(&["rev-parse", "--verify", "--quiet", &format!("{at}^{{commit}}")], root, 5000).stdout.trim().to_string();
        if got.is_empty() || !(got == want || (want.len() >= 7 && got.starts_with(want))) {
            return Err(rexmods::sys::Error::wt(format!(
                "PR #{number}'s head is {} now, not {}; refresh and look again",
                if got.is_empty() { "unknown" } else { &got[..got.len().min(7)] },
                &want[..want.len().min(7)]
            )));
        }
    }
    let add = if local {
        git(&["worktree", "add", dir, head], root, GIT_TIMEOUT)
    } else if cross {
        git(&["worktree", "add", "-b", head, dir, "FETCH_HEAD"], root, GIT_TIMEOUT)
    } else {
        git(&["worktree", "add", "--track", "-b", head, dir, &format!("{REMOTE}/{head}")], root, GIT_TIMEOUT)
    };
    if add.code != 0 {
        return Err(err_or(&add.stderr, || "git worktree add failed".into()));
    }
    Ok(())
}

/// After a worktree at path is removed or moved: delete the parent folders it
/// left empty, deepest first, never .worktrees/ itself or anything outside it.
pub fn prune_empty_parents(path: &str, root: &str) {
    let top = format!("{root}/.worktrees/");
    let mut dir = dirname(path);
    while dir.starts_with(&top) {
        if run("rmdir", &[&dir], Opts::timeout(30_000)).code != 0 {
            return;
        }
        dir = dirname(&dir);
    }
}

// Shells, and git itself: an idle shell in a worktree doesn't block removing it.
const IDLE: [&str; 14] = ["zsh", "-zsh", "bash", "-bash", "sh", "-sh", "fish", "-fish", "dash", "ksh", "tcsh", "nu", "login", "git"];

/// wt's own process and the ones that started it (its shell, Claude), which
/// mustn't be listed or stopped.
fn own_ancestors() -> HashSet<String> {
    let mut out = HashSet::new();
    out.insert(std::process::id().to_string());
    let mut pid = rexmods::sys::ppid().to_string();
    for _ in 0..20 {
        if pid.is_empty() || pid == "0" || pid == "1" {
            break;
        }
        out.insert(pid.clone());
        pid = run("ps", &["-o", "ppid=", "-p", &pid], Opts::timeout(5000)).stdout.trim().to_string();
    }
    out
}

/// A program running in a folder: { pid, name }.
#[derive(Debug, Clone)]
pub struct Running {
    pub pid: i64,
    pub name: String,
}

impl Running {
    pub fn to_json(&self) -> Value {
        json!({ "pid": self.pid, "name": self.name })
    }
}

/// Programs whose working folder is inside path, other than idle shells.
pub fn running_in(path: &str) -> Vec<Running> {
    // lsof reports real paths (/private/tmp/…, not /tmp/…).
    let path = std::fs::canonicalize(path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| path.to_string());
    let r = run("lsof", &["-a", "-d", "cwd", "-F", "pcn"], Opts::timeout(10_000));
    let mut found: Vec<(String, String)> = Vec::new();
    let (mut pid, mut cmd) = (String::new(), String::new());
    let under = format!("{path}/");
    for line in r.stdout.split('\n') {
        match line.as_bytes().first() {
            Some(b'p') => pid = line[1..].to_string(),
            Some(b'c') => cmd = line[1..].to_string(),
            Some(b'n') if line[1..] == path || line[1..].starts_with(&under) => found.push((pid.clone(), cmd.clone())),
            _ => {}
        }
    }
    if found.is_empty() {
        return vec![];
    }
    let mut pids: Vec<String> = Vec::new();
    for (p, _) in &found {
        if !pids.contains(p) {
            pids.push(p.clone());
        }
    }
    // lsof gives the process title, which some tools rewrite; ps gives the program's own name.
    let ps = run("ps", &["-o", "pid=,comm=", "-p", &pids.join(",")], Opts::timeout(5000));
    let mut names: HashMap<String, String> = HashMap::new();
    for l in ps.stdout.trim().split('\n') {
        let l = l.trim();
        let digits = l.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            continue;
        }
        let rest = &l[digits..];
        let comm = rest.trim_start();
        if comm.len() == rest.len() || comm.is_empty() {
            continue;
        }
        names.insert(l[..digits].to_string(), comm.rsplit('/').next().unwrap_or(comm).to_string());
    }
    let mine = own_ancestors();
    pids.iter()
        .map(|p| {
            let name =
                names.get(p).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| found.iter().find(|(q, _)| q == p).map(|x| x.1.clone()).unwrap_or_default());
            (p, Running { pid: p.parse().unwrap_or(0), name })
        })
        .filter(|(p, x)| !IDLE.contains(&x.name.as_str()) && !mine.contains(*p))
        .map(|(_, x)| x)
        .collect()
}

pub fn describe_running(list: &[Running]) -> String {
    list.iter().map(|x| format!("{} ({})", x.name, x.pid)).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert_eq!(dirname("/a/b/c"), "/a/b");
        assert_eq!(dirname("/a"), "/");
        assert_eq!(basename("/a/b/"), "b");
        assert_eq!(resolve("/a/./b/../c"), "/a/c");
    }

    #[test]
    fn copy_env_never_over_a_file_or_a_symlink_thats_there() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("wt-copy-env-{}", std::process::id()));
        let (root, dir) = (d.join("root"), d.join("wt"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        for n in [".env", ".env.local", ".env.test"] {
            std::fs::write(root.join(n), format!("from root {n}")).unwrap();
        }
        std::fs::set_permissions(root.join(".env"), std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::write(dir.join(".env.local"), "mine").unwrap();
        std::os::unix::fs::symlink(d.join("nowhere"), dir.join(".env.test")).unwrap();
        let names: Vec<String> = [".env", ".env.local", ".env.test", ".env.gone"].map(String::from).to_vec();
        copy_env(root.to_str().unwrap(), dir.to_str().unwrap(), &names);
        assert_eq!(std::fs::read_to_string(dir.join(".env")).unwrap(), "from root .env");
        assert_eq!(std::fs::metadata(dir.join(".env")).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read_to_string(dir.join(".env.local")).unwrap(), "mine");
        assert!(std::fs::symlink_metadata(dir.join(".env.test")).unwrap().file_type().is_symlink());
        assert!(!d.join("nowhere").exists(), "not written through the dangling link");
        assert!(!dir.join(".env.gone").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
