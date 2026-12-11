// The network side of quick-links: one store file (ql.json in the cache
// folder) of lookups with their times, and `ql refresh`, which does the due
// lookups. Only one refresh runs at a time (a lock file), so however many
// tabs or sweeps ask, lookups never pile up; jobs asked for while one runs
// wait in a queue it takes up before it ends.
use std::path::Path;
use std::sync::Mutex;

use serde_json::{json, Map, Value};

use rexmods::config::{cache_file, locked, paths, read_json, write_cache};
use rexmods::github::prs_by_repo;
use rexmods::linear::{issue_status, project_status, refresh_teams, LinearError};
use rexmods::store::{pack_pr, save_answers};
use rexmods::sys::{now_ms, pool, run, spawn_detached, take_lock, Opts};
use rexmods::util::{as_arr, encode_uri_component, parse_iso_ms, s, truthy};

const LOCK: &str = "ql-refresh.lock";
const LOCK_STALE: i64 = 120_000;
const QUEUE: &str = "ql-queue.json";

type Ask = fn(&[String]) -> Result<Map<String, Value>, LinearError>;

fn json_of(r: &rexmods::sys::Out) -> Option<Value> {
    if r.code != 0 {
        return None;
    }
    serde_json::from_str(&r.stdout).ok()
}

/// "MOSS-438" in a PR's title or body, as (^|[^A-Za-z0-9])MOSS[-_ ]438(?![0-9]), any case.
fn names_issue(text: &str, issue: &str) -> bool {
    let (team, num) = issue.split_once('-').unwrap_or((issue, ""));
    let t = text.as_bytes();
    let (team, num) = (team.as_bytes(), num.as_bytes());
    for i in 0..t.len() {
        if i > 0 && t[i - 1].is_ascii_alphanumeric() {
            continue;
        }
        let rest = &t[i..];
        if rest.len() < team.len() + 1 + num.len() || !rest[..team.len()].eq_ignore_ascii_case(team) {
            continue;
        }
        if !matches!(rest[team.len()], b'-' | b'_' | b' ') {
            continue;
        }
        let n = &rest[team.len() + 1..];
        if !n[..num.len()].eq_ignore_ascii_case(num) {
            continue;
        }
        if n.get(num.len()).is_some_and(u8::is_ascii_digit) {
            continue;
        }
        return true;
    }
    false
}

/// Open PRs in the owner's repos naming the issue (GitHub search is fuzzy, so
/// the ID is checked again), newest first, two at most, each with its checks.
/// None when gh failed.
pub fn lookup_issue_prs(owner: &str, issue: &str) -> Option<Vec<Value>> {
    let found = json_of(&run(
        "gh",
        &["search", "prs", issue, "--owner", owner, "--state", "open", "--limit", "10", "--json", "repository,number,url,isDraft,title,body,updatedAt"],
        Opts::timeout(20_000),
    ))?;
    let mut prs: Vec<&Value> = as_arr(&found)
        .iter()
        .filter(|p| {
            let body = match p.get("body") {
                None | Some(Value::Null) => String::new(),
                Some(b) => rexmods::util::js_string(b),
            };
            names_issue(&format!("{}\n{body}", crate::format::tpl(p.get("title"))), issue)
        })
        .collect();
    let at = |p: &Value| s(p, "updatedAt").and_then(parse_iso_ms).unwrap_or(0);
    prs.sort_by_key(|p| std::cmp::Reverse(at(p)));
    prs.truncate(2);
    Some(pool(&prs, prs.len().max(1), |p, _| {
        let repo = p.get("repository").and_then(|r| r.get("nameWithOwner")).cloned().unwrap_or(Value::Null);
        let number = p.get("number").map(|n| crate::format::tpl(Some(n))).unwrap_or_default();
        let checks = json_of(&run("gh", &["pr", "view", &number, "--repo", repo.as_str().unwrap_or(""), "--json", "statusCheckRollup"], Opts::timeout(20_000)));
        let rollup = checks.and_then(|c| c.get("statusCheckRollup").filter(|v| !v.is_null()).cloned()).unwrap_or(json!([]));
        pack_pr(
            &json!({ "number": p.get("number"), "url": p.get("url"), "state": "OPEN", "isDraft": p.get("isDraft"), "title": p.get("title"), "repo": repo, "statusCheckRollup": rollup }),
        )
    }))
}

/// A PR's latest successful deployment: { url, env } or null (by head
/// commit, else branch; the newest whose latest status is success with a URL).
pub fn lookup_preview(repo: &str, branch: &str, sha: Option<&str>) -> Value {
    let api = |path: &str| json_of(&run("gh", &["api", path], Opts::timeout(15_000))).unwrap_or(Value::Null);
    let base = format!("repos/{repo}/deployments?per_page=5");
    let mut deps = match sha.filter(|x| !x.is_empty()) {
        Some(sha) => api(&format!("{base}&sha={sha}")),
        None => Value::Null,
    };
    if as_arr(&deps).is_empty() {
        deps = api(&format!("{base}&ref={}", encode_uri_component(branch)));
    }
    for d in as_arr(&deps).iter().take(3) {
        let id = d.get("id").map(|i| crate::format::tpl(Some(i))).unwrap_or_default();
        let st = api(&format!("repos/{repo}/deployments/{id}/statuses?per_page=1"));
        let Some(st) = st.get(0) else { continue };
        if s(st, "state") == Some("success") && truthy(st.get("environment_url")) {
            return json!({ "url": st["environment_url"], "env": d.get("environment").filter(|e| !e.is_null()) });
        }
    }
    Value::Null
}

fn str_of<'a>(j: &'a Value, k: &str) -> &'a str {
    s(j, k).unwrap_or("")
}

/// The jobs of a kind, once per key (the last asked, in the first's place).
fn by<'a>(jobs: &'a [Value], kind: &str) -> Vec<&'a Value> {
    let mut out: Vec<&Value> = Vec::new();
    for j in jobs.iter().filter(|j| s(j, "kind") == Some(kind)) {
        let key = j.get("key");
        match out.iter_mut().find(|x| x.get("key") == key) {
            Some(slot) => *slot = j,
            None => out.push(j),
        }
    }
    out
}

/// Do the jobs (see status) and store the answers. A failed lookup keeps the
/// last answer; no Linear key is remembered for a while.
pub fn refresh(jobs: &[Value]) {
    // Keep the team keys current (a day), so the next status reads IDs right.
    if jobs.iter().any(|j| matches!(s(j, "kind"), Some("status" | "project"))) {
        refresh_teams();
    }
    let mut a = Map::new();
    for k in ["prs", "statuses", "projects", "issuePrs", "previews"] {
        a.insert(k.into(), json!({}));
    }
    let answers = Mutex::new(a);
    let extra = Mutex::new(Map::new());
    let put = |map: &str, key: &str, v: Value| {
        answers.lock().unwrap()[map][key] = v;
    };
    let linear = |ask: Ask, kind: &str, map: &str| {
        let keys: Vec<String> = by(jobs, kind).iter().map(|j| str_of(j, "key").to_string()).collect();
        if keys.is_empty() {
            return;
        }
        match ask(&keys) {
            Ok(found) => {
                for k in &keys {
                    put(map, k, found.get(k).cloned().unwrap_or(Value::Null));
                }
            }
            Err(LinearError::NoKey(why)) => {
                let mut e = extra.lock().unwrap();
                e.insert("noKeyAt".into(), json!(now_ms()));
                e.insert("noKeyWhy".into(), json!(why));
            }
            Err(_) => {}
        }
    };
    std::thread::scope(|sc| {
        // Each repo's branches in one GraphQL request (open, merged or closed:
        // the same answer wt's refresh gets).
        sc.spawn(|| {
            let mut repos: Vec<(String, Vec<&Value>)> = Vec::new();
            for j in by(jobs, "pr") {
                let r = str_of(j, "repo").to_string();
                match repos.iter_mut().find(|(x, _)| *x == r) {
                    Some(e) => e.1.push(j),
                    None => repos.push((r, vec![j])),
                }
            }
            pool(&repos, 2, |(repo, list), _| {
                let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
                let name = name.split('/').next().unwrap_or("");
                let branches: Vec<String> = list.iter().map(|j| str_of(j, "branch").to_string()).collect();
                if let Ok(found) = prs_by_repo(Some((owner, name)), &branches, None) {
                    for j in list {
                        // Only what was answered: a branch left out keeps its last answer.
                        let Some(got) = found.get(str_of(j, "branch")) else { continue };
                        let v = if truthy(Some(got)) {
                            let mut pr = got.clone();
                            pr["repo"] = json!(repo);
                            pack_pr(&pr)
                        } else {
                            Value::Null
                        };
                        put("prs", str_of(j, "key"), v);
                    }
                }
            });
        });
        sc.spawn(|| linear(issue_status, "status", "statuses"));
        sc.spawn(|| linear(project_status, "project", "projects"));
        sc.spawn(|| {
            pool(&by(jobs, "issuePrs"), 2, |j, _| {
                if let Some(v) = lookup_issue_prs(str_of(j, "owner"), str_of(j, "issue")) {
                    put("issuePrs", str_of(j, "key"), Value::Array(v));
                }
            });
        });
        pool(&by(jobs, "preview"), 2, |j, _| {
            put("previews", str_of(j, "key"), lookup_preview(str_of(j, "repo"), str_of(j, "branch"), s(j, "sha")));
        });
    });
    save_answers(&answers.into_inner().unwrap(), &extra.into_inner().unwrap(), None);
}

/// Jobs asked for while a refresh runs wait in a queue the running one takes
/// up before it ends (not dropped until the next sweep).
pub fn queue_jobs(jobs: &[Value]) {
    locked(&cache_file(QUEUE), || queue_jobs_locked(jobs))
}

fn queue_jobs_locked(jobs: &[Value]) {
    let file = cache_file(QUEUE);
    let mut all: Vec<(String, Value)> = Vec::new();
    let old = read_json(&file).unwrap_or(json!([]));
    for j in as_arr(&old).iter().chain(jobs.iter()) {
        let id = format!("{}:{}", crate::format::tpl(j.get("kind")), crate::format::tpl(j.get("key")));
        match all.iter_mut().find(|(x, _)| *x == id) {
            Some(slot) => slot.1 = j.clone(),
            None => all.push((id, j.clone())),
        }
    }
    let skip = all.len().saturating_sub(200);
    // A failed write: the next sweep asks again.
    let _ = write_cache(QUEUE, &Value::Array(all.into_iter().skip(skip).map(|x| x.1).collect()), false);
}

pub fn take_queue() -> Vec<Value> {
    locked(&cache_file(QUEUE), take_queue_locked)
}

fn take_queue_locked() -> Vec<Value> {
    let jobs = read_json(&cache_file(QUEUE)).map(|v| as_arr(&v).to_vec()).unwrap_or_default();
    if !jobs.is_empty() {
        let _ = write_cache(QUEUE, &json!([]), false);
    }
    jobs
}

/// Hand the jobs to a detached `ql refresh`, unless one is running; then
/// they're queued for it. -> whether one was started.
pub fn start_refresh(jobs: &[Value]) -> bool {
    if jobs.is_empty() {
        return false;
    }
    let _ = std::fs::create_dir_all(paths().cache);
    let lock = cache_file(LOCK);
    if !take_lock(Path::new(&lock), LOCK_STALE) {
        queue_jobs(jobs);
        return false;
    }
    let first: Vec<Value> = jobs.iter().take(60).cloned().collect();
    let args = vec!["refresh".to_string(), "--lock".into(), lock.clone(), "--jobs".into(), Value::Array(first).to_string()];
    if !spawn_detached(&args, &[]) {
        let _ = std::fs::remove_file(&lock);
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_issue_named_in_a_pr_any_case_any_separator_not_part_of_a_longer_id() {
        assert!(names_issue("Fix MOSS-438 crash", "MOSS-438"));
        assert!(names_issue("moss_438: crash", "MOSS-438"));
        assert!(names_issue("title\nsee moss 438", "MOSS-438"));
        assert!(!names_issue("MOSS-4381", "MOSS-438"));
        assert!(!names_issue("XMOSS-438", "MOSS-438"));
        assert!(!names_issue("MOSS.438", "MOSS-438"));
    }
}
