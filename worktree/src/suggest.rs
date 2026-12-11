// What to offer when creating or opening a worktree: the repo's worktrees,
// your open Linear issues, the repo's open PRs, and typed text as a new
// branch. Issues, PRs (+CI), Linear statuses and each worktree's uncommitted
// count come from a cache refreshed by a detached `wt refresh` (counts
// after a minute, the rest after two), so the palette never waits on the
// network or on git status: a cold cache answers at once with what's local
// (the worktrees) and says what's still loading.
use std::path::Path;

use serde_json::{json, Map, Value};

use rexmods::ci::pr_info;
use rexmods::config::{cache_file, linear_for, paths, read_cache, read_settings, write_cache, Settings};
use rexmods::github::{open_prs, origin_repo, prs_for, review_requests, viewer_login};
use rexmods::linear::{issue_status, my_issues, no_key_words, refresh_teams};
use rexmods::names::{linear_id, set_teams};
use rexmods::repo::default_base;
use rexmods::store::{pack_pr, read_store, save_answers};
use rexmods::sys::{git, mtime_ms, now_ms, pool, spawn_detached, take_lock};
use rexmods::util::{arr, iso_of_ms, sha1_hex, truthy};

use crate::git::{dirty_files, unpushed_since, worktree_end, worktrees, Repo};
use crate::parse::{age_words, palette_items, prs_to_show, Main, PaletteIn, Wt};
use crate::projects::{project_rows, refresh_projects, Known, RowsIn, PROJECTS};

pub const TTL: i64 = 2 * 60_000;
pub const DIRTY_TTL: i64 = 60_000;
const LOCK_STALE: i64 = 60_000;
pub const STALE: i64 = 5 * 60_000;

fn key(root: &str) -> String {
    sha1_hex(root.as_bytes())[..12].to_string()
}
pub const ISSUES: &str = "issues.json";
pub fn prs_name(root: &str) -> String {
    format!("prs-{}.json", key(root))
}
pub fn state_name(root: &str) -> String {
    format!("wtstate-{}.json", key(root))
}
pub const LINEAR_STATUS: &str = "linear-status.json";

fn pr_brief(pr: &Value) -> Value {
    let info = pr_info(pr);
    json!({ "number": pr.get("number").cloned().unwrap_or(Value::Null), "state": info.word,
        "ci": info.ci.map(|c| json!({ "state": c.state, "failed": c.failed.len(), "total": c.total })),
        // The cached PR is gh's own (reviewDecision); the trimmed store's is decision.
        "decision": pr.get("reviewDecision").or_else(|| pr.get("decision")).filter(|d| d.as_str().is_some_and(|x| !x.is_empty())).cloned().unwrap_or(Value::Null),
        "head": pr.get("headRefOid").filter(|d| d.is_string()).cloned().unwrap_or(Value::Null) })
}

/// Whether the repo gets Linear: its origin's owner is in linear.githubOrgs.
pub fn uses_linear(root: &str, settings: &Settings) -> bool {
    linear_for(settings, origin_repo(root).as_ref().map(|(o, _)| o.as_str()))
}

/// The main checkout's branch, or None (detached).
pub fn main_branch(root: &str) -> Option<String> {
    let r = git(&["symbolic-ref", "--quiet", "--short", "HEAD"], root, 5000);
    (r.code == 0).then(|| r.stdout.trim().to_string())
}

/// The open PRs, each marked mine (by you) and review (asking for yours).
fn marked_prs(root: &str, viewer: Option<String>) -> rexmods::sys::Res<(Vec<Value>, Option<String>)> {
    let (list, (asked, login)) = rexmods::sys::join2(
        || open_prs(root),
        || {
            rexmods::sys::join2(
                || review_requests(root).unwrap_or_default(),
                || match viewer {
                    Some(v) if !v.is_empty() => Some(v),
                    _ => viewer_login(),
                },
            )
        },
    );
    let list = list?;
    let list = list
        .into_iter()
        .map(|mut p| {
            let mine = login.as_deref().is_some_and(|l| !l.is_empty() && p.get("author").and_then(Value::as_str) == Some(l));
            let review = asked.iter().any(|n| Some(n) == p.get("number") || (n.as_f64().is_some() && n.as_f64() == p.get("number").and_then(Value::as_f64)));
            p["mine"] = json!(mine);
            p["review"] = json!(review);
            p
        })
        .collect();
    Ok((list, login))
}

fn ok_at(c: Option<&Value>) -> Value {
    let Some(c) = c else { return Value::Null };
    match c.get("okAt") {
        Some(v) if !v.is_null() => v.clone(),
        _ if !truthy(c.get("error")) => c.get("at").cloned().unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

fn with_at(mut v: Value, extra: &[(&str, Value)]) -> Value {
    let mut m = Map::new();
    m.insert("at".into(), json!(now_ms()));
    for (k, x) in extra {
        m.insert(k.to_string(), x.clone());
    }
    if let Some(o) = v.as_object_mut() {
        for (k, x) in std::mem::take(o) {
            m.insert(k, x);
        }
    }
    Value::Object(m)
}

/// Fetch now and cache: your open issues (repos with Linear only), the
/// repo's open PRs, and for each worktree its PR (+CI), its Linear issue's
/// status, its uncommitted count and how its branch ended.
pub fn refresh(root: &str) {
    let settings = read_settings();
    let gh = origin_repo(root);
    let lin = linear_for(&settings, gh.as_ref().map(|(o, _)| o.as_str()));
    // Team keys first: they decide which branch words are issue IDs.
    if lin {
        if let Some(t) = refresh_teams() {
            set_teams(Some(&t));
        }
    }
    let wts = worktrees(root);
    let branches: Vec<String> = wts.iter().filter_map(|w| w.branch.clone()).collect();
    let old_issues = read_cache(ISSUES);
    let old_prs = read_cache(&prs_name(root));
    let (main, base) = rexmods::sys::join2(|| main_branch(root), || default_base(root));
    let mut all = wts.clone();
    all.push(Wt::new(root, None, ""));
    let (issues, prs, pr_state, dirty, ends) = std::thread::scope(|s| {
        let issues = s.spawn(|| {
            if !lin {
                return None;
            }
            Some(match my_issues(&settings.issue_states) {
                Ok(list) => json!({ "list": list, "okAt": now_ms() }),
                Err(e) if e.is_no_key() => json!({ "list": [], "noKey": e.message() }),
                Err(e) => json!({ "list": old_issues.as_ref().map(|c| arr(c, "list").to_vec()).unwrap_or_default(), "okAt": ok_at(old_issues.as_ref()), "error": e.message() }),
            })
        });
        let prs = s.spawn(|| {
            let viewer = old_prs.as_ref().and_then(|c| c.get("viewer")).cloned().unwrap_or(Value::Null);
            if gh.is_none() {
                return json!({ "list": [], "viewer": viewer, "okAt": now_ms(), "noGitHub": true });
            }
            match marked_prs(root, viewer.as_str().map(String::from)) {
                Ok((list, login)) => json!({ "list": list, "viewer": login, "okAt": now_ms() }),
                Err(e) => json!({ "list": old_prs.as_ref().map(|c| arr(c, "list").to_vec()).unwrap_or_default(), "viewer": viewer, "okAt": ok_at(old_prs.as_ref()), "error": e.message }),
            }
        });
        let pr_state = s.spawn(|| match prs_for(root, &branches) {
            Ok(m) => {
                // Into the store the tab labels and Cmd-L read too, so they agree.
                if let Some((o, r)) = &gh {
                    let repo = format!("{o}/{r}");
                    let mut prs = Map::new();
                    for (b, v) in &m {
                        let packed = if truthy(Some(v)) {
                            let mut x = v.clone();
                            x["repo"] = json!(repo);
                            pack_pr(&x)
                        } else {
                            Value::Null
                        };
                        prs.insert(format!("{repo}#{b}"), packed);
                    }
                    let mut answers = Map::new();
                    answers.insert("prs".into(), Value::Object(prs));
                    save_answers(&answers, &Map::new(), None);
                }
                Value::Object(m.iter().filter(|(_, v)| truthy(Some(v))).map(|(b, v)| (b.clone(), pr_brief(v))).collect())
            }
            Err(_) => read_cache(&state_name(root)).and_then(|c| c.get("prState").cloned()).filter(|v| !v.is_null()).unwrap_or(json!({})),
        });
        let dirty = s.spawn(|| dirty_counts(&all));
        let ends = s.spawn(|| {
            let list = pool(&wts, 4, |w, _| worktree_end(root, w, main.as_deref(), Some(&base)));
            Value::Object(wts.iter().zip(list).filter_map(|(w, v)| v.map(|v| (w.path.clone(), v))).collect())
        });
        if lin {
            refresh_projects(&branches, &settings.prefixes);
        }
        (issues.join().unwrap(), prs.join().unwrap(), pr_state.join().unwrap(), dirty.join().unwrap(), ends.join().unwrap())
    });
    // A merged worktree's commits its PR doesn't have (None: git can't say):
    // Needs you… → Merged… counts only the ones with nothing left in them.
    let mut ends = ends;
    let merged: Vec<(&Wt, String)> = wts
        .iter()
        .filter_map(|w| {
            let p = pr_state.get(w.branch.as_deref()?)?;
            (p.get("state").and_then(Value::as_str) == Some("merged")).then(|| (w, p.get("head").and_then(Value::as_str).unwrap_or("").to_string()))
        })
        .collect();
    let lost = pool(&merged, 4, |(w, head), _| unpushed_since(&w.path, Some(head.as_str())));
    if let Some(m) = ends.as_object_mut() {
        for ((w, _), n) in merged.iter().zip(lost) {
            let e = m.entry(w.path.clone()).or_insert_with(|| json!({}));
            e["lost"] = json!(n);
        }
    }
    if let Some(i) = &issues {
        let _ = write_cache(ISSUES, &with_at(i.clone(), &[]), false);
    }
    let _ = write_cache(&prs_name(root), &with_at(prs, &[("root", json!(root))]), false);
    let _ = write_cache(&state_name(root), &json!({ "at": now_ms(), "root": root, "prState": pr_state, "dirty": dirty, "ends": ends }), false);
    if !lin {
        return;
    }
    // Linear status for worktree issues that aren't among your open ones.
    let issues = issues.unwrap_or(json!({ "list": [] }));
    let mine: Vec<&str> = arr(&issues, "list").iter().filter_map(|i| i.get("id").and_then(Value::as_str)).collect();
    let mut ids: Vec<String> = Vec::new();
    for w in &wts {
        let id = w.branch.as_deref().and_then(linear_id).or_else(|| linear_id(&w.label));
        if let Some(id) = id {
            if !mine.contains(&id.as_str()) && !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    if ids.is_empty() {
        return;
    }
    if let Ok(found) = issue_status(&ids) {
        let mut map = read_cache(LINEAR_STATUS).and_then(|c| c.get("map").and_then(Value::as_object).cloned()).unwrap_or_default();
        for (id, v) in found {
            // null: Linear has no such issue (so its project isn't "looking up" forever).
            let packed = if truthy(Some(&v)) {
                let mut o = Map::new();
                for k in ["state", "type", "title", "project", "projectUrl", "projectTarget", "projectState", "projectProgress"] {
                    if let Some(x) = v.get(k) {
                        o.insert(k.into(), x.clone());
                    }
                }
                Value::Object(o)
            } else {
                Value::Null
            };
            map.insert(id, packed);
        }
        let _ = write_cache(LINEAR_STATUS, &json!({ "at": now_ms(), "map": map }), false);
    }
}

/// Uncommitted counts: { [path]: n } for the ones git answers.
fn dirty_counts(list: &[Wt]) -> Value {
    let counts = pool(list, 6, |w, _| dirty_files(&w.path).ok().map(|f| f.len()));
    Value::Object(list.iter().zip(counts).filter_map(|(w, n)| n.map(|n| (w.path.clone(), json!(n)))).collect())
}

fn lock_of(root: &str) -> String {
    cache_file(&format!("refresh-{}.lock", key(root)))
}

/// Whether a refresh is running for the repo (its lock, younger than a minute).
pub fn refreshing(root: &str) -> bool {
    mtime_ms(Path::new(&lock_of(root))).is_some_and(|m| now_ms() - m < LOCK_STALE)
}

/// Start a detached `wt refresh` unless one is running.
fn start_refresh(root: &str) {
    let lock = lock_of(root);
    let _ = std::fs::create_dir_all(paths().cache);
    if !take_lock(Path::new(&lock), LOCK_STALE) {
        return;
    }
    // The refresh has its own time.
    spawn_detached(&["refresh".into(), "--repo".into(), root.into(), "--lock".into(), lock], &["WT_DEADLINE"]);
}

// /dial tcp|timed out|timeout|could not resolve|network|connection refused|no such host|offline/i
fn unreachable(e: &str) -> bool {
    let l = e.to_lowercase();
    ["dial tcp", "timed out", "timeout", "could not resolve", "network", "connection refused", "no such host", "offline"].iter().any(|w| l.contains(w))
}

/// What a source row says when its answer is missing or old.
pub fn source_notes(issues: Option<&Value>, prs: Option<&Value>, now: i64) -> Value {
    let old = |c: &Value| match c.get("okAt").and_then(Value::as_f64).filter(|x| *x != 0.0) {
        Some(t) => format!(" · {} old", age_words(Some(&iso_of_ms(t as i64)), now)),
        None => String::new(),
    };
    let mut out = Map::new();
    if let Some(i) = issues {
        if truthy(i.get("noKey")) {
            let w = no_key_words(&i["noKey"]);
            out.insert("issue".into(), json!(w));
            out.insert("project".into(), json!(w));
        } else if truthy(i.get("error")) {
            let w = format!("Linear unreachable{}", old(i));
            out.insert("issue".into(), json!(w));
            out.insert("project".into(), json!(w));
        }
    }
    if let Some(p) = prs {
        if let Some(e) = p.get("error").filter(|e| truthy(Some(e))) {
            let e = rexmods::util::js_string(e);
            let head = if unreachable(&e) { "GitHub unreachable".to_string() } else { format!("gh failed: {}", rexmods::util::js_slice_to(&e, 60)) };
            out.insert("pr".into(), json!(format!("{head}{}", old(p))));
        }
    }
    Value::Object(out)
}

pub struct Cached {
    pub issues: Vec<Value>,
    pub prs: Vec<Value>,
    pub pr_state: Map<String, Value>,
    pub dirty: Map<String, Value>,
    pub ends: Map<String, Value>,
    pub state_known: bool,
    pub linear_status: Map<String, Value>,
    pub projects: Map<String, Value>,
    pub no_key: bool,
    pub errors: Vec<Value>,
    pub notes: Value,
    pub loading: Value,
    pub updating: bool,
    pub stale: bool,
}

fn obj_of(v: Option<&Value>, k: &str) -> Map<String, Value> {
    v.and_then(|c| c.get(k)).and_then(Value::as_object).cloned().unwrap_or_default()
}

fn num_at(c: &Value, k: &str) -> f64 {
    c.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}

/// What's cached, as it is; a refresh started when anything is stale.
pub fn cached(root: &str, linear: bool, repo: Option<&str>, github: bool) -> Cached {
    let issues = read_cache(ISSUES);
    let prs = read_cache(&prs_name(root));
    let state = read_cache(&state_name(root));
    let mut pr_state = obj_of(state.as_ref(), "prState");
    if let Some(repo) = repo {
        let prefix = format!("{repo}#");
        let state_at = state.as_ref().map(|c| num_at(c, "at")).unwrap_or(0.0);
        let store = read_store();
        if let Some(m) = store.get("prs").and_then(Value::as_object) {
            for (k, hit) in m {
                let Some(branch) = k.strip_prefix(&prefix) else { continue };
                if num_at(hit, "at") <= state_at {
                    continue;
                }
                match hit.get("value").filter(|v| truthy(Some(v))) {
                    Some(v) => {
                        pr_state.insert(branch.into(), pr_brief(v));
                    }
                    None => {
                        pr_state.remove(branch);
                    }
                }
            }
        }
    }
    let now = now_ms();
    let old = |c: &Option<Value>, ttl: i64| c.as_ref().is_none_or(|c| (now as f64) - num_at(c, "at") > ttl as f64);
    if (linear && old(&issues, TTL)) || (github && old(&prs, TTL)) || old(&state, DIRTY_TTL) {
        start_refresh(root);
    }
    let when = |c: &Value| match c.get("okAt").filter(|v| !v.is_null()) {
        Some(v) => v.as_f64().unwrap_or(0.0),
        None => num_at(c, "at"),
    };
    let mut errors = Vec::new();
    if linear {
        if let Some(e) = issues.as_ref().and_then(|c| c.get("error")).filter(|e| truthy(Some(e))) {
            errors.push(e.clone());
        }
    }
    if let Some(e) = prs.as_ref().and_then(|c| c.get("error")).filter(|e| truthy(Some(e))) {
        errors.push(e.clone());
    }
    let mut considered: Vec<&Option<Value>> = Vec::new();
    if linear {
        considered.push(&issues);
    }
    if github {
        considered.push(&prs);
    }
    considered.push(&state);
    let stale = considered.iter().any(|c| c.as_ref().is_none_or(|c| (now as f64) - when(c) > STALE as f64));
    Cached {
        issues: if linear { issues.as_ref().map(|c| arr(c, "list").to_vec()).unwrap_or_default() } else { vec![] },
        prs: prs.as_ref().map(|c| arr(c, "list").to_vec()).unwrap_or_default(),
        pr_state,
        dirty: obj_of(state.as_ref(), "dirty"),
        ends: obj_of(state.as_ref(), "ends"),
        state_known: state.is_some(),
        linear_status: if linear { obj_of(read_cache(LINEAR_STATUS).as_ref(), "map") } else { Map::new() },
        projects: if linear { obj_of(read_cache(PROJECTS).as_ref(), "map") } else { Map::new() },
        no_key: issues.as_ref().is_some_and(|c| truthy(c.get("noKey"))),
        errors,
        notes: source_notes(if linear { issues.as_ref() } else { None }, if github { prs.as_ref() } else { None }, now),
        loading: json!({ "issue": linear && issues.is_none(), "pr": github && prs.is_none(), "project": linear && issues.is_none() }),
        updating: refreshing(root),
        stale,
    }
}

/// What suggest asks git, asked from the folder wt runs in while the repo
/// is still being found (any worktree of a repo answers them the same: its
/// worktrees, its branches and its origin are the repo's), so the palette
/// waits on one round of git after that, not two.
pub struct Early {
    list: rexmods::sys::Out,
    refs: rexmods::sys::Out,
    origin: rexmods::sys::Out,
}

pub fn early(dir: &str) -> Early {
    let (list, (refs, origin)) = rexmods::sys::join2(
        || git(&["worktree", "list", "--porcelain"], dir, 60_000),
        || {
            rexmods::sys::join2(
                || git(&["for-each-ref", "--format=%(refname:short)%09%(committerdate:unix)", "refs/heads"], dir, 60_000),
                || git(&["config", "--get", "remote.origin.url"], dir, 5000),
            )
        },
    );
    Early { list, refs, origin }
}

/// The main checkout's branch from `git worktree list --porcelain` (its
/// first entry), or None (detached).
fn main_branch_of(list: &str) -> Option<String> {
    let first = list.split("\n\n").next()?;
    first.lines().find_map(|l| l.strip_prefix("branch ")).map(|b| b.strip_prefix("refs/heads/").unwrap_or(b).to_string())
}

/// Palette rows (see palette_items), and the Projects source. early: git's
/// answers asked already (early()), else asked here.
pub fn suggest(repo: &Repo, text: &str, cwd: Option<&str>, compact: bool, early: Option<Early>) -> Value {
    let root = repo.root.as_str();
    let settings = read_settings();
    let (list, (branch, gh)) = match early.filter(|e| e.list.code == 0) {
        Some(e) => (crate::git::worktrees_from(&e.list, &e.refs, root), (main_branch_of(&e.list.stdout), rexmods::ci::parse_github(&e.origin.stdout))),
        None => rexmods::sys::join2(|| worktrees(root), || rexmods::sys::join2(|| main_branch(root), || origin_repo(root))),
    };
    let linear = linear_for(&settings, gh.as_ref().map(|(o, _)| o.as_str()));
    let full = gh.as_ref().map(|(o, r)| format!("{o}/{r}"));
    let c = cached(root, linear, full.as_deref(), gh.is_some());
    let main = Main { path: root.into(), name: repo.name.clone(), branch };
    let prs = if gh.is_some() { prs_to_show(&c.prs) } else { vec![] };
    let now = now_ms();
    let out = palette_items(PaletteIn {
        worktrees: &list,
        main: Some(&main),
        issues: &c.issues,
        prs: &prs,
        text,
        cwd,
        pr_state: &c.pr_state,
        linear_status: &c.linear_status,
        dirty: &c.dirty,
        ends: &c.ends,
        state_known: c.state_known,
        linear,
        now,
        compact,
    });
    let projects = if linear {
        project_rows(RowsIn {
            worktrees: &list,
            items: &out.items,
            known: Known { issues: &c.issues, linear_status: &c.linear_status, projects: &c.projects, prefixes: &settings.prefixes, no_key: c.no_key },
            remote: &|| crate::git::remote_branches(root),
            base: &|| default_base(root),
            now,
        })
    } else {
        json!({ "items": [], "views": {}, "count": 0 })
    };
    let mut counts = out.counts.clone();
    counts["project"] = projects["count"].clone();
    // Every open PR shown (yours, review requests), with or without a
    // worktree: ⌘E's PRs… lists them all.
    let open: Vec<Value> = prs
        .iter()
        .map(|p| {
            json!({ "number": p["number"], "title": p["title"], "head": p["headRefName"], "url": p.get("url").cloned().unwrap_or(Value::Null),
                "headSha": p.get("headRefOid").cloned().unwrap_or(Value::Null), "draft": truthy(p.get("isDraft")),
                "review": truthy(p.get("review")) && !truthy(p.get("mine")), "mine": truthy(p.get("mine")), "author": p.get("author").cloned().unwrap_or(Value::Null) })
        })
        .collect();
    json!({ "repo": { "root": root, "name": repo.name, "slug": full }, "linear": linear, "github": gh.is_some(), "items": out.items, "counts": counts, "prs": open,
        "projects": projects, "errors": c.errors, "notes": c.notes, "loading": c.loading, "updating": c.updating, "stale": c.stale })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_main_checkouts_branch_from_the_worktree_list() {
        let list = "worktree /r\nHEAD abc\nbranch refs/heads/feat/x\n\nworktree /r/.worktrees/MOSS-438\nHEAD def\nbranch refs/heads/MOSS-438\n";
        assert_eq!(main_branch_of(list).as_deref(), Some("feat/x"));
        assert_eq!(main_branch_of("worktree /r\nHEAD abc\ndetached\n"), None);
    }
}
