// What quick-links knows about a folder: its repo and branch, ↑↓± counts
// (git, read each time: local and cheap), and the PR, Linear issue or
// project, cross-repo PRs and preview, read only from the cache. What's
// stale is handed to one detached `ql refresh` (lookup.rs); the next call
// sees its answers. live: the tab is in a session that's being used, so its
// lookups follow the short TTLs; others wait at least 5 minutes.
use serde_json::{json, Map, Value};

use rexmods::ci::parse_github;
use rexmods::config::{linear_for, links_for, read_settings, Settings};
use rexmods::names::{drop_filler, linear_id, project_slug};
use rexmods::store::read_store;
use rexmods::sys::{git, join3, pool};
use rexmods::upstream::push_state;
use rexmods::util::{js_len, truthy};

use crate::format::pr_ttl;

// No PR lookup on these: merge targets, not PR heads.
pub const BASE_BRANCHES: [&str; 6] = ["main", "master", "dev", "develop", "staging", "production"];

pub mod ttl {
    pub const STATUS: i64 = 2 * 60_000;
    pub const PROJECT: i64 = 2 * 60_000;
    pub const PROJECT_MISS: i64 = 30 * 60_000;
    pub const NO_KEY: i64 = 5 * 60_000;
    pub const ISSUE_PRS: i64 = 10 * 60_000;
    pub const PREVIEW: i64 = 4 * 60_000;
    pub const BACKGROUND: i64 = 5 * 60_000;
}

/// git facts for a folder (None outside a repo).
#[derive(Debug, Clone)]
pub struct GitFacts {
    pub root: String,
    pub common: String,
    pub linked: bool,
    pub branch: Option<String>,
    pub ahead: i64,
    pub behind: i64,
    pub dirty: Option<usize>,
    pub upstream: bool,
    pub origin: Option<String>,
    pub default_branch: Option<String>,
}

/// What git says about a folder: its facts, not a repo, or no answer.
pub enum Facts {
    Repo(GitFacts),
    NotRepo,
    /// A git call didn't run (couldn't start, timed out, killed): nothing is
    /// known, and nothing may be inferred (a failed `git status` isn't "no
    /// branch", a failed origin lookup isn't "no origin"). A tab keeps its label.
    Unread,
}

/// git facts for a folder. A call that didn't run is asked again once only
/// when this is the one folder asked about; inside a sweep it isn't (the
/// sweep backs off instead, see next_backoff).
pub fn git_facts(path: &str, retry: bool) -> Facts {
    match read_facts(path) {
        Facts::Unread if retry => read_facts(path),
        f => f,
    }
}

/// How many folders are read at once in a sweep.
pub const SWEEP_POOL: usize = 4;
const BACKOFF_BASE: u64 = 10;
const BACKOFF_CAP: u64 = 120;

/// The extra seconds to wait before the next sweep: none after a clean one;
/// else 10, doubling each unclean sweep, at most 2 minutes.
pub fn next_backoff(prev: u64, clean: bool) -> u64 {
    if clean {
        0
    } else if prev == 0 {
        BACKOFF_BASE
    } else {
        (prev * 2).min(BACKOFF_CAP)
    }
}

fn read_facts(path: &str) -> Facts {
    let ((top, st), origin, head0) = join3(
        || {
            rexmods::sys::join2(
                || git(&["rev-parse", "--path-format=absolute", "--show-toplevel", "--git-common-dir"], path, 5000),
                || git(&["status", "--porcelain=v2", "--branch"], path, 8000),
            )
        },
        || git(&["config", "--get", "remote.origin.url"], path, 5000),
        || git(&["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"], path, 5000),
    );
    if [&top, &st, &origin, &head0].iter().any(|o| o.failed()) {
        return Facts::Unread;
    }
    if top.code != 0 {
        return Facts::NotRepo;
    }
    let mut lines = top.stdout.trim().split('\n');
    let root = lines.next().unwrap_or("").to_string();
    let common = lines.next().unwrap_or("").to_string();
    let out = if st.code == 0 { st.stdout.as_str() } else { "" };
    let head = out.lines().find_map(|l| l.strip_prefix("# branch.head ")).filter(|h| !h.is_empty());
    let branch = head.filter(|h| *h != "(detached)").map(String::from);
    // Against origin/<branch>, not the tracking branch (often the base).
    let push = push_state(&root, branch.as_deref());
    if push.unread {
        return Facts::Unread;
    }
    let dirty = (st.code == 0)
        .then(|| out.split('\n').filter(|l| l.len() >= 2 && matches!(l.as_bytes()[0], b'1' | b'2' | b'u' | b'?') && l.as_bytes()[1] == b' ').count());
    Facts::Repo(GitFacts {
        linked: !common.starts_with(&format!("{root}/")) && common != format!("{root}/.git"),
        root,
        common,
        branch,
        ahead: push.ahead.unwrap_or(0),
        behind: push.behind.unwrap_or(0),
        upstream: push.upstream.is_some(),
        dirty,
        origin: (origin.code == 0).then(|| origin.stdout.trim().to_string()),
        default_branch: (head0.code == 0).then(|| {
            let h = head0.stdout.trim();
            h.strip_prefix("origin/").unwrap_or(h).to_string()
        }),
    })
}

fn basename(p: &str) -> String {
    p.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()
}

/// The tab's folder name: a worktree's folder under .worktrees/ (as wt names
/// tabs), another linked worktree's folder, a main checkout's repo.
pub fn name_of(g: &GitFacts) -> String {
    let c = g.common.strip_suffix('/').unwrap_or(&g.common);
    let main = c.strip_suffix("/.git").unwrap_or(&g.common);
    let under = format!("{main}/.worktrees/");
    if g.linked {
        if let Some(rest) = g.root.strip_prefix(&under) {
            return rest.to_string();
        }
    }
    basename(&g.root)
}

const NAME_MAX: usize = 16; // as format clips a tab's name
const PROJECT_WORDS_MAX: usize = 20;

/// A short name for a long worktree folder: its flight branch's prefix and
/// the project's first words ("flight · checkout redesign"), else the folder
/// without filler words (format clips what's still too long).
pub fn short_name(folder: &str, branch: Option<&str>, prefixes: &[String]) -> String {
    if js_len(folder) <= NAME_MAX {
        return folder.to_string();
    }
    if let Some(branch) = branch.filter(|b| !b.is_empty()) {
        if let Some(slug) = project_slug(branch, prefixes) {
            let prefix = prefixes.iter().find(|p| !p.is_empty() && branch.starts_with(p.as_str())).map(|p| p.trim_end_matches('/')).unwrap_or("");
            let mut words: Vec<String> = Vec::new();
            for w in drop_filler(&slug.split('-').collect::<Vec<_>>()) {
                let next = if words.is_empty() { w.clone() } else { format!("{} {w}", words.join(" ")) };
                if js_len(&next) > PROJECT_WORDS_MAX {
                    break;
                }
                words.push(w);
            }
            if !words.is_empty() {
                return format!("{prefix} · {}", words.join(" "));
            }
        }
    }
    folder
        .split('/')
        .map(|part| {
            let kept = drop_filler(&part.split('-').collect::<Vec<_>>()).join("-");
            if kept.is_empty() {
                part.to_string()
            } else {
                kept
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn fresh(hit: Option<&Value>, ttl: i64, now: i64) -> bool {
    match hit {
        Some(h) if truthy(Some(h)) => (now as f64) - h.get("at").and_then(Value::as_f64).unwrap_or(0.0) < ttl as f64,
        _ => false,
    }
}

fn hit<'a>(store: &'a Value, map: &str, key: &str) -> Option<&'a Value> {
    store.get(map).and_then(|m| m.get(key)).filter(|h| truthy(Some(h)))
}

fn value_of(h: Option<&Value>) -> Value {
    h.and_then(|h| h.get("value")).cloned().unwrap_or(Value::Null)
}

/// The status of one folder from git and the store, and the lookups due
/// (jobs: { kind, key, ... }).
pub fn assemble(path: &str, g: &GitFacts, store: &Value, settings: &Settings, live: bool, now: i64) -> (Value, Vec<Value>) {
    let repo = g.origin.as_deref().and_then(parse_github);
    let slug = repo.as_ref().map(|(o, r)| format!("{o}/{r}"));
    let branch = g.branch.as_deref();
    let folder = name_of(g);
    // A main checkout off its default branch says which branch.
    let off_default = !g.linked
        && branch.is_some_and(|b| match &g.default_branch {
            Some(d) => b != d,
            None => !BASE_BRANCHES.contains(&b),
        });
    let mut s = json!({
        "path": path, "root": g.root, "linked": g.linked, "name": folder, "folder": folder,
        "branchNote": if off_default { json!(branch) } else { Value::Null }, "branch": branch,
        "repo": repo.as_ref().map(|(o, r)| json!({ "owner": o, "repo": r })),
        "git": { "ahead": g.ahead, "behind": g.behind, "dirty": g.dirty, "upstream": g.upstream },
        "pr": null, "issuePrs": [], "linear": null, "project": null, "preview": null, "links": [], "loading": false,
    });
    let mut jobs: Vec<Value> = Vec::new();
    let (Some((owner, _)), Some(slug)) = (&repo, &slug) else { return (s, jobs) };
    s["links"] = Value::Array(links_for(&settings.links, slug, branch));
    let Some(branch) = branch.filter(|b| !BASE_BRANCHES.contains(b)) else { return (s, jobs) };
    let slow = |t: i64| if live { t } else { t.max(ttl::BACKGROUND) };
    let pr_key = format!("{slug}#{branch}");
    let pr_hit = hit(store, "prs", &pr_key);
    s["pr"] = value_of(pr_hit);
    if !fresh(pr_hit, slow(pr_ttl(Some(&s["pr"]))), now) {
        jobs.push(json!({ "kind": "pr", "key": pr_key, "repo": slug, "branch": branch }));
    }
    // Never looked up: what's missing may only be on its way.
    if pr_hit.is_none() {
        s["loading"] = json!(true);
    }
    let lin = linear_for(settings, Some(owner));
    let no_key = (now as f64) - store.get("noKeyAt").and_then(Value::as_f64).unwrap_or(0.0) < ttl::NO_KEY as f64;
    // Why (no key, or Linear refused it), for the palette's words.
    if lin && no_key {
        s["noKey"] = store.get("noKeyWhy").filter(|v| !v.is_null()).cloned().unwrap_or(json!(true));
    }
    // The ID in the branch, else in the folder name (wt names folders after
    // issues); one written in capitals wins over a lowercase one.
    let in_branch = linear_id(branch);
    let in_name = if g.linked { linear_id(&folder) } else { None };
    let caps = |id: &Option<String>, text: &str| id.as_ref().is_some_and(|i| text.contains(i.as_str()));
    let issue = if !lin {
        None
    } else if caps(&in_branch, branch) {
        in_branch.clone()
    } else if caps(&in_name, &folder) {
        in_name.clone()
    } else {
        in_branch.clone().or(in_name.clone())
    };
    // A worktree with an issue goes by it (short, and what Linear calls it);
    // a long folder by a shorter name.
    if let (Some(i), true) = (&issue, g.linked) {
        s["name"] = json!(i);
    } else if g.linked {
        s["name"] = json!(short_name(&folder, Some(branch), &settings.prefixes));
    }
    if let Some(issue) = &issue {
        let h = hit(store, "statuses", issue);
        s["linear"] = match h.and_then(|h| h.get("value")).filter(|v| !v.is_null()) {
            Some(v) => v.clone(),
            None => {
                json!({ "id": issue, "url": settings.workspace.as_ref().filter(|w| !w.is_empty()).map(|w| format!("https://linear.app/{w}/issue/{issue}")) })
            }
        };
        if !no_key && !fresh(h, slow(ttl::STATUS), now) {
            jobs.push(json!({ "kind": "status", "key": issue }));
        }
        if h.is_none() && !no_key {
            s["loading"] = json!(true);
        }
        // No PR on this branch: open PRs in the owner's repos that name the
        // issue (on screen only; GitHub search is slow and rate-limited).
        if !truthy(Some(&s["pr"])) {
            let ip_key = format!("{owner}#{issue}");
            let hp = hit(store, "issuePrs", &ip_key);
            let list: Vec<Value> = value_of(hp)
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|mut p| {
                    let r = p.get("repo").and_then(Value::as_str).unwrap_or("").to_string();
                    let short = if r == *slug { String::new() } else { r.split('/').nth(1).unwrap_or("").to_string() };
                    if let Some(o) = p.as_object_mut() {
                        o.insert("short".into(), json!(short));
                    }
                    p
                })
                .collect();
            s["issuePrs"] = Value::Array(list);
            if live && !fresh(hp, ttl::ISSUE_PRS, now) {
                jobs.push(json!({ "kind": "issuePrs", "key": ip_key, "owner": owner, "issue": issue }));
            }
        }
    }
    let project = if lin && issue.is_none() { project_slug(branch, &settings.prefixes) } else { None };
    if let Some(project) = project {
        let h = hit(store, "projects", &project);
        s["project"] = value_of(h);
        let miss = h.is_some_and(|h| !truthy(h.get("value")));
        if !no_key && !fresh(h, slow(if miss { ttl::PROJECT_MISS } else { ttl::PROJECT }), now) {
            jobs.push(json!({ "kind": "project", "key": project }));
        }
    }
    if s["pr"].get("state").and_then(Value::as_str) == Some("OPEN") {
        let h = hit(store, "previews", &pr_key);
        s["preview"] = value_of(h);
        if live && !fresh(h, ttl::PREVIEW, now) {
            let sha = s["pr"].get("head").cloned().unwrap_or(Value::Null);
            let mut j = Map::new();
            for (k, v) in [("kind", json!("preview")), ("key", json!(pr_key)), ("repo", json!(slug)), ("branch", json!(branch)), ("sha", sha)] {
                if !v.is_null() {
                    j.insert(k.into(), v);
                }
            }
            jobs.push(Value::Object(j));
        }
    }
    (s, jobs)
}

/// A folder to read: its path and whether its session is in use.
pub struct Entry {
    pub path: Option<String>,
    pub live: bool,
}

/// One folder's status: None outside a repo, or when git didn't answer
/// (unread: then a tab keeps what it shows).
pub struct Status {
    pub st: Option<Value>,
    pub jobs: Vec<Value>,
    pub unread: bool,
}

/// Statuses of many folders at once (one store read).
pub fn statuses(entries: &[Entry], now: i64) -> Vec<Status> {
    let store = read_store();
    let settings = read_settings();
    let retry = entries.len() == 1;
    pool(entries, SWEEP_POOL, |e, _| {
        let none = |unread| Status { st: None, jobs: vec![], unread };
        let Some(path) = e.path.as_deref() else { return none(false) };
        let Ok(real) = std::fs::canonicalize(path) else { return none(false) };
        // Not a folder: no repo (git can't even start there, which isn't "no answer").
        if !real.is_dir() {
            return none(false);
        }
        match git_facts(&real.to_string_lossy(), retry) {
            Facts::Repo(g) => {
                let (s, jobs) = assemble(path, &g, &store, &settings, e.live, now);
                Status { st: Some(s), jobs, unread: false }
            }
            Facts::NotRepo => none(false),
            Facts::Unread => none(true),
        }
    })
}

#[cfg(test)]
mod backoff_tests {
    use super::next_backoff;

    #[test]
    fn a_clean_sweep_resets_and_each_unclean_one_doubles_to_two_minutes() {
        assert_eq!(next_backoff(0, true), 0);
        assert_eq!(next_backoff(80, true), 0, "a clean sweep resets");
        let mut waits = vec![];
        let mut w = 0;
        for _ in 0..7 {
            w = next_backoff(w, false);
            waits.push(w);
        }
        assert_eq!(waits, [10, 20, 40, 80, 120, 120, 120]);
        assert_eq!(next_backoff(w, true), 0);
    }
}
