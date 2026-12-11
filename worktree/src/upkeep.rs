// The overview and upkeep: list, sync, push, rename, remove, cleanup-merged.
// Removing is two-step: without yes it only reports what would go and what
// blocks it (exit 2) with a plan token; with yes (and, when anything would
// be lost, that token) it stops what was named as running, removes the
// worktree and its branch, then closes its Rex tab. A token that no longer
// matches (new changes, a new program) stops it: nothing unnamed is lost.
use serde_json::{json, Map, Value};

use rexmods::ci::pr_info;
use rexmods::config::{join, read_settings};
use rexmods::github::prs_for;
use rexmods::linear::{issue_status, project_status, refresh_teams};
use rexmods::names::{linear_id, project_slug, set_teams};
use rexmods::repo::recorded_base;
use rexmods::sys::{exists, git, plural, pool, run, Error, Opts, Res};
use rexmods::upstream::pushed_to;
use rexmods::util::{s, sha1_hex, truthy};

use crate::git::{
    base_of, canonical, cwd, describe_running, dirty_files, forget_base, in_worktrees_dir, prune_empty_parents, push, record_base, resolve, resolve_worktree,
    row_state, running_in, sha_of, short_sha, sync_with_base, unpushed, unpushed_since, worktrees, Pinned, Repo, Running, GIT_TIMEOUT,
};
use crate::parse::{parse_name, Wt};
use crate::rex::{self as rexs, Tab};
use crate::suggest::uses_linear;

fn inside_of(dir: &str, path: &str) -> bool {
    dir == path || dir.starts_with(&format!("{path}/"))
}

fn unique(it: impl Iterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in it {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

/// Every worktree with its state, PR (+CI) and Linear issue or project.
pub fn list(repo: &Repo) -> Value {
    let root = repo.root.as_str();
    let settings = read_settings();
    let lin = uses_linear(root, &settings);
    let (wts, teams) = rexmods::sys::join2(|| worktrees(root), || if lin { refresh_teams() } else { None });
    if let Some(t) = teams {
        set_teams(Some(&t));
    }
    let mut notes: Vec<String> = Vec::new();
    let branches: Vec<String> = wts.iter().filter_map(|w| w.branch.clone()).collect();
    let prs = prs_for(root, &branches).unwrap_or_else(|e| {
        notes.push(format!("PRs: {}", e.message));
        Map::new()
    });
    let prefixes = &settings.prefixes;
    let ids = if lin { unique(wts.iter().filter_map(|w| w.branch.as_deref().and_then(linear_id))) } else { vec![] };
    let slugs = if lin { unique(wts.iter().filter_map(|w| w.branch.as_deref().and_then(|b| project_slug(b, prefixes)))) } else { vec![] };
    let (issues, projects) = rexmods::sys::join2(
        || if ids.is_empty() { Ok(Map::new()) } else { issue_status(&ids) },
        || if slugs.is_empty() { Map::new() } else { project_status(&slugs).unwrap_or_default() },
    );
    let issues = issues.unwrap_or_else(|e| {
        notes.push(format!("Linear: {}", e.message()));
        Map::new()
    });
    let rows = pool(&wts, 6, |w, _| {
        let pr = w.branch.as_ref().and_then(|b| prs.get(b)).filter(|p| !p.is_null());
        let st = row_state(root, w, pr);
        let merged = pr.is_some_and(|p| s(p, "state") == Some("MERGED"));
        let lost = if merged && st.is_some() { unpushed_since(&w.path, pr.and_then(|p| s(p, "headRefOid"))) } else { None };
        let id = if lin { w.branch.as_deref().and_then(linear_id) } else { None };
        let slug = if lin && id.is_none() { w.branch.as_deref().and_then(|b| project_slug(b, prefixes)) } else { None };
        let st_of = match (&id, &slug) {
            (Some(id), _) => issues.get(id),
            (None, Some(sl)) => projects.get(sl),
            _ => None,
        }
        .filter(|v| truthy(Some(v)));
        let mut row = Map::new();
        row.insert("label".into(), json!(w.label));
        row.insert("path".into(), json!(w.path));
        row.insert("branch".into(), json!(w.branch));
        row.insert("locked".into(), json!(w.locked));
        match &st {
            Some(Value::Object(o)) => row.extend(o.clone()),
            _ => {
                row.insert("error".into(), json!("git status failed"));
            }
        }
        row.insert(
            "pr".into(),
            match pr {
                Some(p) => {
                    let info = pr_info(p);
                    let g = |k: &str| p.get(k).cloned().unwrap_or(Value::Null);
                    json!({ "number": g("number"), "state": info.word, "url": g("url"), "title": g("title"), "ci": info.ci.as_ref().map(|c| c.state),
                        "ciUrl": info.ci.as_ref().and_then(|c| c.url.clone()), "base": g("baseRefName"), "mergedAt": g("mergedAt") })
                }
                None => Value::Null,
            },
        );
        row.insert(
            "linear".into(),
            match (st_of, &id) {
                (Some(x), _) => {
                    let g = |k: &str| x.get(k).cloned().unwrap_or(Value::Null);
                    let lid = if s(x, "id") == Some("Project") { json!(format!("project {}", slug.as_deref().unwrap_or(""))) } else { g("id") };
                    json!({ "id": lid, "title": g("title"), "status": g("state"), "type": g("type"), "url": g("url") })
                }
                (None, Some(id)) => json!({ "id": id, "title": null, "status": null }),
                _ => Value::Null,
            },
        );
        row.insert("merged".into(), json!(merged));
        if merged {
            row.insert("unpushed".into(), json!(lost));
        }
        let clean = merged && st.as_ref().and_then(|s| s.get("dirty")).and_then(Value::as_i64) == Some(0) && lost == Some(0);
        row.insert("cleanToRemove".into(), json!(clean));
        Value::Object(row)
    });
    json!({ "repo": { "root": root, "name": repo.name }, "worktrees": rows, "notes": notes })
}

/// Sync a worktree with its base. base: the one to use (else the recorded
/// or default one); pin: the commits a confirm named (see Pinned).
pub fn sync(repo: &Repo, r: Option<&str>, how: Option<&str>, yes: bool, keep_conflicts: bool, base: Option<&str>, pin: &Pinned) -> Res<Value> {
    let how = match how {
        Some(h @ ("rebase" | "merge")) => h,
        _ => return Err(Error::wt("Say --rebase or --merge")),
    };
    let w = resolve_worktree(&repo.root, r)?;
    let Some(branch) = w.branch.clone() else { return Err(Error::wt(format!("{} has no branch (detached HEAD)", w.label))) };
    let base = match base.filter(|b| !b.is_empty()) {
        Some(b) if b.starts_with('-') => return Err(Error::wt(format!("\"{b}\" isn't a base"))),
        Some(b) => b.to_string(),
        None => base_of(&repo.root, Some(&branch), None),
    };
    if how == "rebase" && !yes {
        if let Some(up) = pushed_to(&w.path, Some(&branch)) {
            return Err(Error::wt(format!(
                "{branch} is already pushed ({up}): rebasing rewrites it, and pushing it then needs a force push, which wt never does. Merge instead, or run again with --yes."
            ))
            .code(2));
        }
    }
    let note = sync_with_base(&repo.root, &w.path, &base, how, keep_conflicts, pin)?;
    Ok(json!({ "label": w.label, "branch": branch, "base": base, "how": how, "note": note }))
}

/// Push a worktree's branch; expect: only at that commit (see git::push).
pub fn push_wt(repo: &Repo, r: Option<&str>, expect: Option<&str>) -> Res<Value> {
    let w = resolve_worktree(&repo.root, r)?;
    let Some(branch) = w.branch.clone() else { return Err(Error::wt(format!("{} has no branch (detached HEAD)", w.label))) };
    let note = push(&w.path, &branch, expect)?;
    Ok(json!({ "label": w.label, "branch": branch, "upstream": format!("origin/{branch}"), "note": note }))
}

fn tabs_for(repo: &Repo, path: &str) -> Vec<Tab> {
    if !rexmods::rexcli::available() {
        return vec![];
    }
    rexs::tabs_under(&repo.name, path, None).unwrap_or_default()
}

/// What removing w would take with it, and what blocks it.
struct RemovePlan {
    label: String,
    path: String,
    branch: Option<String>,
    /// The commit checked: the branch is deleted only while it's still there.
    head: Option<String>,
    dirty: Vec<String>,
    unpushed: Option<i64>,
    running: Vec<Running>,
    locked: Option<String>,
    tab_words: Vec<String>,
    token: String,
    tabs: Vec<Tab>,
}

/// JSON with the keys in the order given (as JSON.stringify writes an
/// object literal): plan tokens hash this, so they match Node's.
fn ordered(pairs: &[(&str, String)]) -> String {
    let body: Vec<String> = pairs.iter().map(|(k, v)| format!("{}:{v}", Value::from(*k))).collect();
    format!("{{{}}}", body.join(","))
}

fn js(v: Value) -> String {
    v.to_string()
}

impl RemovePlan {
    fn stable_json(&self) -> String {
        let running: Vec<String> = self.running.iter().map(|x| ordered(&[("pid", js(json!(x.pid))), ("name", js(json!(x.name)))])).collect();
        ordered(&[
            ("label", js(json!(self.label))),
            ("path", js(json!(self.path))),
            ("branch", js(json!(self.branch))),
            ("head", js(json!(self.head))),
            ("dirty", js(json!(self.dirty))),
            ("unpushed", js(json!(self.unpushed))),
            ("running", format!("[{}]", running.join(","))),
            ("locked", js(json!(self.locked))),
            ("tabs", js(json!(self.tab_words))),
        ])
    }
    fn to_json(&self) -> Value {
        json!({ "label": self.label, "path": self.path, "branch": self.branch, "head": self.head, "dirty": self.dirty, "unpushed": self.unpushed,
            "running": self.running.iter().map(Running::to_json).collect::<Vec<_>>(), "locked": self.locked, "tabs": self.tab_words, "token": self.token })
    }
    fn blocked(&self) -> bool {
        !self.dirty.is_empty() || self.unpushed.is_some_and(|n| n != 0) || !self.running.is_empty() || self.locked.is_some()
    }
    /// Why removing it would lose something (None: nothing): what a removal
    /// that must lose nothing refuses on, unpushed counted as given.
    fn loss(&self, unpushed: Option<i64>) -> Option<String> {
        if self.dirty.iter().any(|d| d == "(git status failed)") {
            return Some("git status failed".into());
        }
        if !self.dirty.is_empty() {
            return Some(plural(self.dirty.len() as i64, "uncommitted change"));
        }
        match unpushed {
            None => return Some("couldn't tell what's unpushed".into()),
            Some(n) if n != 0 => return Some(plural(n, "unpushed commit")),
            _ => {}
        }
        if !self.running.is_empty() {
            return Some(format!("running: {}", describe_running(&self.running)));
        }
        if self.locked.is_some() {
            return Some("locked".into());
        }
        if self.branch.is_some() && self.head.is_none() {
            return Some("couldn't read its commit".into());
        }
        None
    }
}

/// A short hash of what a plan names.
fn token(json: &str) -> String {
    sha1_hex(json.as_bytes())[..10].to_string()
}

fn remove_plan(repo: &Repo, w: &Wt, with_tabs: bool) -> RemovePlan {
    let head = sha_of(&w.path, "HEAD");
    let dirty = dirty_files(&w.path).unwrap_or_else(|_| vec!["(git status failed)".into()]);
    let ahead = if w.branch.is_some() { unpushed(&w.path, w.branch.as_deref()) } else { None };
    // After the git checks: lsof would otherwise see them running there.
    let running = running_in(&w.path);
    let tabs = if with_tabs { tabs_for(repo, &w.path) } else { vec![] };
    let mut p = RemovePlan {
        label: w.label.clone(),
        path: w.path.clone(),
        branch: w.branch.clone(),
        head,
        dirty,
        unpushed: ahead,
        running,
        locked: w.locked.clone(),
        tab_words: tabs.iter().map(rexs::tab_words).collect(),
        token: String::new(),
        tabs,
    };
    p.token = token(&p.stable_json());
    p
}

fn plan_words(p: &RemovePlan) -> String {
    let mut parts = vec![format!(".worktrees/{}", p.label)];
    if let Some(b) = &p.branch {
        let un = match p.unpushed {
            Some(n) if n != 0 => format!(" with {}", plural(n, "unpushed commit")),
            _ => String::new(),
        };
        parts.push(format!("branch {b}{un}"));
    }
    if !p.dirty.is_empty() {
        let more = if p.dirty.len() > 5 { ", …" } else { "" };
        parts.push(format!(
            "{} ({}{more})",
            plural(p.dirty.len() as i64, "uncommitted change"),
            p.dirty.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    if !p.tab_words.is_empty() {
        let t: Vec<String> = p.tab_words.iter().map(|t| if t.starts_with("a pane in ") { t.clone() } else { format!("tab {t}") }).collect();
        parts.push(format!("closes {}", t.join(", ")));
    }
    if !p.running.is_empty() {
        parts.push(format!("stops {}", describe_running(&p.running)));
    }
    if let Some(l) = &p.locked {
        parts.push(format!("unlocks it (locked{})", if l.is_empty() { String::new() } else { format!(": {l}") }));
    }
    parts.join("; ")
}

fn still_running(pid: i64) -> bool {
    run("kill", &["-0", &pid.to_string()], Opts::timeout(30_000)).code == 0
}

/// Remove: stop what was named, unlock, remove, delete the branch, forget
/// its base, and only then close its tabs.
fn remove_now(repo: &Repo, p: &RemovePlan, force: bool) -> Res<Value> {
    let root = repo.root.as_str();
    if !in_worktrees_dir(root, &p.path) {
        return Err(outside(root, &p.path));
    }
    let mut notes: Vec<String> = Vec::new();
    for x in &p.running {
        run("kill", &["-TERM", &x.pid.to_string()], Opts::timeout(30_000));
    }
    for _ in 0..30 {
        if !p.running.iter().any(|x| still_running(x.pid)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if p.locked.is_some() {
        git(&["worktree", "unlock", &p.path], root, GIT_TIMEOUT);
    }
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push(&p.path);
    let rm = git(&args, root, GIT_TIMEOUT);
    if rm.code != 0 {
        // A removal that stopped partway leaves files git no longer tracks;
        // once git has let go of it, clear them, but only inside <repo>/.worktrees/.
        git(&["worktree", "prune"], root, GIT_TIMEOUT);
        let listed = git(&["worktree", "list", "--porcelain"], root, GIT_TIMEOUT).stdout.split('\n').any(|l| l == format!("worktree {}", p.path));
        if listed || !p.path.starts_with(&format!("{root}/.worktrees/")) {
            let e = rm.stderr.trim();
            return Err(Error::wt(if e.is_empty() { "git worktree remove failed" } else { e }));
        }
        let left = run("rm", &["-rf", &p.path], Opts::timeout(30_000));
        if left.code != 0 {
            return Err(Error::wt(format!("Couldn't delete the leftover folder: {}", left.stderr.trim())));
        }
        notes.push("git had already let go of it; its leftover files were deleted".into());
    }
    prune_empty_parents(&p.path, root);
    // The branch goes only while it's at the commit that was checked: one
    // committed since (from another worktree, say) keeps it.
    let mut branch_deleted = false;
    if let Some(b) = &p.branch {
        let at = p.head.as_deref().unwrap_or("");
        let br = if at.is_empty() { None } else { Some(git(&["update-ref", "-d", &format!("refs/heads/{b}"), at], root, GIT_TIMEOUT)) };
        match br {
            Some(r) if r.code == 0 => {
                branch_deleted = true;
                forget_base(root, b);
                git(&["config", "--remove-section", &format!("branch.{b}")], root, 5000);
            }
            Some(_) => notes.push(format!("branch kept: {b} isn't at {} any more", short_sha(Some(at)))),
            None => notes.push(format!("branch kept: couldn't read {b}'s commit")),
        }
    }
    let mut closed: Vec<String> = Vec::new();
    if !p.tabs.is_empty() {
        match rexs::close_tabs(&p.tabs) {
            Ok(c) => {
                closed = c;
                if closed.len() < p.tabs.len() {
                    notes.push("kept the pane wt runs in".into());
                }
            }
            Err(e) => notes.push(format!("couldn't close its tab: {}", e.message)),
        }
    }
    Ok(json!({ "removed": p.label, "path": p.path, "branch": p.branch, "branchDeleted": branch_deleted, "closedTabs": closed, "notes": notes }))
}

fn outside(root: &str, path: &str) -> Error {
    Error::wt(format!("{path} isn't inside {}/.worktrees/; wt removes worktrees only from there", canonical(root)))
}

fn refuse_from_inside(path: &str) -> Res<()> {
    if inside_of(&resolve(&cwd()), path) {
        return Err(Error::wt(format!("You're inside {path}; run wt from the main checkout (or another folder) to remove it")));
    }
    Ok(())
}

/// clean_only: refuse anything that would lose work, whatever the token
/// (what ⌘E asks for: it never removes uncommitted files, unpushed commits or
/// a running program).
pub fn remove(repo: &Repo, r: Option<&str>, yes: bool, expect: Option<&str>, clean_only: bool) -> Res<Value> {
    let w = resolve_worktree(&repo.root, r)?;
    refuse_from_inside(&w.path)?;
    if !in_worktrees_dir(&repo.root, &w.path) {
        return Err(outside(&repo.root, &w.path));
    }
    let p = remove_plan(repo, &w, true);
    let plan = p.to_json();
    let again = format!("Run again with --yes{} to remove it.", if p.blocked() { format!(" --plan {}", p.token) } else { String::new() });
    let detail = json!({ "plan": plan });
    if !yes {
        return Err(Error::wt(format!("Would remove {}. {again}", plan_words(&p))).code(2).detail(detail));
    }
    let expect = expect.filter(|e| !e.is_empty());
    if let Some(e) = expect {
        if e != p.token {
            return Err(Error::wt(format!("It changed since that dry run: now it would remove {}. {again}", plan_words(&p))).code(2).detail(detail));
        }
    }
    if expect.is_none() && p.blocked() {
        return Err(Error::wt(format!("Would remove {}. That loses work, so --yes needs the dry run's plan: {again}", plan_words(&p))).code(2).detail(detail));
    }
    if clean_only {
        if let Some(why) = p.loss(p.unpushed) {
            return Err(Error::wt(format!("{} has {why}; nothing was removed", p.label)).code(2).detail(detail));
        }
    }
    remove_now(repo, &p, !p.dirty.is_empty())
}

/// A merged worktree checked now: its plan, and why it must stay (None: it
/// may go). Unpushed counts against the merged PR's head (a squash merge
/// leaves the branch's commits on no remote branch).
fn checked(repo: &Repo, w: &Wt, pr_head: Option<&str>, here: &str) -> (RemovePlan, Option<String>) {
    let p = remove_plan(repo, w, false);
    let why = if inside_of(here, &w.path) {
        Some("wt is running inside it".into())
    } else if !in_worktrees_dir(&repo.root, &w.path) {
        Some("outside .worktrees/".into())
    } else {
        p.loss(unpushed_since(&w.path, pr_head))
    };
    (p, why)
}

/// A merged worktree that may go: it, its plan, and its merged PR's head.
type Going = (Wt, RemovePlan, Option<String>);

/// Merged worktrees, checked afresh: clean ones go, the rest are skipped with why.
fn cleanup_plan(repo: &Repo) -> Res<(Vec<Going>, Vec<Value>)> {
    let wts: Vec<Wt> = worktrees(&repo.root).into_iter().filter(|w| w.branch.is_some()).collect();
    let branches: Vec<String> = wts.iter().filter_map(|w| w.branch.clone()).collect();
    let prs = prs_for(&repo.root, &branches).map_err(|e| Error::wt(format!("Couldn't read the PRs: {}", e.message)))?;
    let pr_of = |w: &Wt| w.branch.as_ref().and_then(|b| prs.get(b)).filter(|p| !p.is_null());
    let here = resolve(&cwd());
    let mut go = Vec::new();
    let mut skip = Vec::new();
    for w in wts.iter().filter(|w| pr_of(w).is_some_and(|p| s(p, "state") == Some("MERGED"))) {
        let pr_head = pr_of(w).and_then(|p| s(p, "headRefOid")).map(String::from);
        let (p, why) = checked(repo, w, pr_head.as_deref(), &here);
        match why {
            Some(why) => skip.push(json!({ "label": w.label, "why": why })),
            None => go.push((w.clone(), p, pr_head)),
        }
    }
    Ok((go, skip))
}

pub fn cleanup(repo: &Repo, yes: bool, expect: Option<&str>) -> Res<Value> {
    let (go, skip) = cleanup_plan(repo)?;
    let remove: Vec<Value> = go.iter().map(|(w, _, _)| json!({ "label": w.label, "branch": w.branch, "path": w.path })).collect();
    if go.is_empty() {
        return Ok(json!({ "remove": remove, "skip": skip, "removed": [], "message": "Nothing to clean up" }));
    }
    let stable: Vec<String> = go
        .iter()
        .map(|(w, p, _)| ordered(&[("label", js(json!(w.label))), ("branch", js(json!(w.branch))), ("path", js(json!(w.path))), ("head", js(json!(p.head)))]))
        .collect();
    let plan = token(&format!("[{}]", stable.join(",")));
    let expect = expect.filter(|e| !e.is_empty());
    if !yes || expect.is_some_and(|e| e != plan) {
        let tabs: Vec<String> = pool(&go, go.len(), |(w, _, _), _| tabs_for(repo, &w.path)).into_iter().flatten().map(|t| rexs::tab_words(&t)).collect();
        let lead = if yes { "It changed since that dry run: now it would remove" } else { "Would remove" };
        let names: Vec<&str> = go.iter().map(|(w, _, _)| w.label.as_str()).collect();
        let closes = if tabs.is_empty() { String::new() } else { format!(" (closes {})", tabs.join(", ")) };
        let skips = if skip.is_empty() {
            String::new()
        } else {
            format!(
                "; skips {}",
                skip.iter().map(|x| format!("{} ({})", s(x, "label").unwrap_or(""), s(x, "why").unwrap_or(""))).collect::<Vec<_>>().join(", ")
            )
        };
        return Err(Error::wt(format!("{lead} {}{closes}{skips}. Run again with --yes --plan {plan}.", names.join(", ")))
            .code(2)
            .detail(json!({ "remove": remove, "skip": skip, "tabs": tabs, "token": plan })));
    }
    // Each one is checked again right before it goes (removing the ones
    // before it takes a while): anything found now (a change, a commit, a
    // program) keeps it, and its branch goes only at the commit checked.
    let here = resolve(&cwd());
    let mut removed = Vec::new();
    let mut failed = Vec::new();
    let mut skip = skip;
    for (w, planned, pr_head) in &go {
        let (mut p, why) = checked(repo, w, pr_head.as_deref(), &here);
        let why = why.or_else(|| (p.head != planned.head).then(|| format!("new commits since the check ({})", short_sha(p.head.as_deref()))));
        if let Some(why) = why {
            skip.push(json!({ "label": w.label, "why": why, "now": true }));
            continue;
        }
        p.tabs = tabs_for(repo, &w.path);
        match remove_now(repo, &p, false) {
            Ok(_) => removed.push(w.label.clone()),
            Err(e) => failed.push(json!({ "label": w.label, "error": e.message })),
        }
    }
    Ok(json!({ "remove": remove, "skip": skip, "removed": removed, "failed": failed }))
}

/// Rename the branch (keeping its recorded base); with move, also move the
/// folder to .worktrees/<last part>, reopening its Rex tab there.
pub fn rename(repo: &Repo, r: &str, name: &str, mv: bool) -> Res<Value> {
    let root = repo.root.as_str();
    let w = resolve_worktree(root, Some(r))?;
    let Some((_, folder)) = parse_name(name) else {
        return Err(Error::wt("Use letters, numbers, dot, dash or underscore; / separates a prefix (hotfix/REEF-140)"));
    };
    let mut warnings: Vec<String> = Vec::new();
    let mut path = w.path.clone();
    if let Some(old) = w.branch.as_deref().filter(|b| *b != name) {
        if git(&["check-ref-format", "--branch", name], root, 5000).code != 0 {
            return Err(Error::wt(format!("\"{name}\" isn't a valid branch name")));
        }
        let up = pushed_to(&w.path, Some(old));
        let base = recorded_base(root, Some(old));
        let m = git(&["branch", "-m", old, name], root, GIT_TIMEOUT);
        if m.code != 0 {
            let e = m.stderr.trim();
            return Err(Error::wt(if e.is_empty() { "git branch -m failed" } else { e }));
        }
        if let Some(b) = base {
            record_base(root, name, &b);
            forget_base(root, old);
        }
        if let Some(up) = up {
            warnings.push(format!("{old} was pushed as {up}; that remote branch (and any PR on it) keeps the old name. Push again to publish {name}."));
        }
    }
    let dir = join(&join(root, ".worktrees"), &folder);
    if mv && dir != w.path {
        refuse_from_inside(&w.path)?;
        if exists(&dir) {
            return Err(Error::wt(format!(".worktrees/{folder} already exists")));
        }
        let running = running_in(&w.path);
        if !running.is_empty() {
            return Err(Error::wt(format!("Stop {} first: moving the folder would pull it out from under them", describe_running(&running))));
        }
        let tabs = tabs_for(repo, &w.path);
        let wm = git(&["worktree", "move", &w.path, &dir], root, GIT_TIMEOUT);
        if wm.code != 0 {
            let e = wm.stderr.trim();
            return Err(Error::wt(if e.is_empty() { "git worktree move failed" } else { e }));
        }
        prune_empty_parents(&w.path, root);
        path = dir;
        // Its terminals now sit in a folder that's gone: close them, reopen there.
        if !tabs.is_empty() {
            if let Err(e) = rexs::close_tabs(&tabs) {
                warnings.push(format!("couldn't close its old tab: {}", e.message));
            }
            if let Err(e) = rexs::open_in_rex(&repo.name, &path, &folder, None) {
                warnings.push(format!("couldn't reopen its tab: {}", e.message));
            }
        }
    }
    Ok(json!({ "label": if mv { folder } else { w.label.clone() }, "path": path, "branch": w.branch.as_ref().map(|_| name), "warnings": warnings }))
}
