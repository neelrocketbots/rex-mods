// PRs and CI, pure: the CI summary of a statusCheckRollup, a PR's state word
// and where a click goes, the owner/repo of a GitHub remote. Shared by every unit.
use serde_json::{json, Value};

use crate::util::{as_arr, parse_iso_ms, s};

pub const BAD: [&str; 5] = ["FAILURE", "TIMED_OUT", "ACTION_REQUIRED", "ERROR", "STARTUP_FAILURE"];

pub fn is_bad(state: Option<&str>) -> bool {
    state.is_some_and(|s| BAD.contains(&s))
}

/// c.conclusion ?? c.state (null counts as missing).
pub fn conclusion_or_state(c: &Value) -> Option<&str> {
    match c.get("conclusion") {
        Some(Value::Null) | None => s(c, "state"),
        Some(v) => v.as_str(),
    }
}

/// c.name ?? c.context.
pub fn name_or_context(c: &Value) -> Value {
    match c.get("name") {
        Some(Value::Null) | None => c.get("context").cloned().unwrap_or(Value::Null),
        Some(v) => v.clone(),
    }
}

// When a run last changed: finished, else started. GitHub gives a running
// CheckRun completedAt "0001-01-01T00:00:00Z", which is no time at all.
fn when(t: Option<&str>) -> Option<i64> {
    let t = t.filter(|t| !t.is_empty() && !t.starts_with("0001-"))?;
    parse_iso_ms(t)
}

pub fn check_time(c: &Value) -> i64 {
    when(s(c, "completedAt")).or_else(|| when(s(c, "startedAt"))).or_else(|| when(s(c, "createdAt"))).unwrap_or(0)
}

/// The latest run of each check name (a re-run or a new push replaces the
/// one before), each with at (ms), in the order each name first appeared.
pub fn latest_checks(rollup: &Value) -> Vec<Value> {
    let mut out: Vec<(String, i64, Value)> = Vec::new();
    for c in as_arr(rollup) {
        let name = match name_or_context(c) {
            Value::String(s) => s,
            Value::Null => String::new(),
            other => other.to_string(),
        };
        let at = check_time(c);
        let mut with = c.clone();
        if let Some(o) = with.as_object_mut() {
            o.insert("at".into(), json!(at));
        }
        match out.iter_mut().find(|(n, _, _)| *n == name) {
            Some(prev) => {
                if at >= prev.1 {
                    prev.1 = at;
                    prev.2 = with;
                }
            }
            None => out.push((name, at, with)),
        }
    }
    out.into_iter().map(|(_, _, c)| c).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ci {
    pub state: &'static str,
    pub url: Option<String>,
    pub failed: Vec<Value>,
    pub total: usize,
}

impl Ci {
    pub fn to_json(&self) -> Value {
        if self.state == "failing" {
            json!({ "state": self.state, "url": self.url, "failed": self.failed, "total": self.total })
        } else {
            json!({ "state": self.state, "total": self.total })
        }
    }
}

/// CI summary from statusCheckRollup: the latest run of each check, then
/// failing > running > passing. None: no checks.
pub fn ci_summary(rollup: &Value) -> Option<Ci> {
    if as_arr(rollup).is_empty() {
        return None;
    }
    let checks = latest_checks(rollup);
    let failed: Vec<&Value> = checks.iter().filter(|c| is_bad(conclusion_or_state(c))).collect();
    if !failed.is_empty() {
        // Prefer a GitHub Actions run over third-party links (scanner dashboards, ...).
        let pick = failed.iter().find(|c| s(c, "detailsUrl").unwrap_or("").contains("/actions/runs/")).unwrap_or(&failed[0]);
        let url = s(pick, "detailsUrl").or_else(|| s(pick, "targetUrl")).map(String::from);
        return Some(Ci { state: "failing", url, failed: failed.iter().map(|c| name_or_context(c)).collect(), total: checks.len() });
    }
    let pending = checks.iter().any(|c| {
        if s(c, "__typename") == Some("CheckRun") {
            s(c, "status") != Some("COMPLETED")
        } else {
            matches!(s(c, "state"), Some("PENDING") | Some("EXPECTED"))
        }
    });
    Some(Ci { state: if pending { "pending" } else { "passing" }, url: None, failed: vec![], total: checks.len() })
}

pub struct PrInfo {
    pub word: String,
    pub ci: Option<Ci>,
    pub url: Value,
}

/// A PR ({ state, isDraft, url, statusCheckRollup }): its state word ("draft",
/// "open", "merged", "closed"), its CI summary (open PRs only), and where a
/// click goes (the failing run while CI fails, else the PR).
pub fn pr_info(pr: &Value) -> PrInfo {
    let state = s(pr, "state").unwrap_or("");
    let ci = if state == "OPEN" { ci_summary(pr.get("statusCheckRollup").unwrap_or(&Value::Null)) } else { None };
    let draft = crate::util::truthy(pr.get("isDraft"));
    let word = if draft && state == "OPEN" { "draft".to_string() } else { state.to_lowercase() };
    let url = match &ci {
        Some(c) if c.state == "failing" && c.url.is_some() => json!(c.url),
        _ => pr.get("url").cloned().unwrap_or(Value::Null),
    };
    PrInfo { word, ci, url }
}

/// (owner, repo) from a GitHub remote URL (https or ssh), else None.
pub fn parse_github(url: &str) -> Option<(String, String)> {
    let u = crate::util::js_trim(url);
    let bad = |c: char| c == '/' || crate::util::is_js_space(c);
    let mut from = 0;
    while let Some(i) = u[from..].find("github.com") {
        let at = from + i;
        from = at + 1;
        let rest = &u[at + 10..];
        if !(rest.starts_with(':') || rest.starts_with('/')) {
            continue;
        }
        let rest = &rest[1..];
        let Some(slash) = rest.find('/') else { continue };
        let owner = &rest[..slash];
        if owner.is_empty() || owner.chars().any(bad) {
            continue;
        }
        let mut repo = &rest[slash + 1..];
        repo = repo.strip_suffix('/').unwrap_or(repo);
        if repo.len() > 4 {
            repo = repo.strip_suffix(".git").unwrap_or(repo);
        }
        if repo.is_empty() || repo.chars().any(bad) {
            continue;
        }
        return Some((owner.to_string(), repo.to_string()));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running() -> Value {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/shared/test/data/rollup-running.json")).unwrap();
        serde_json::from_str::<Value>(&text).unwrap()["statusCheckRollup"].clone()
    }

    // shared/test/ci.test.mjs (the checkFacts/prWords/prTtl half is in quick-links' tests)
    #[test]
    fn a_check_rerunning_is_the_latest_run_not_its_finished_one_from_before() {
        let r = running();
        let unit: Vec<Value> = latest_checks(&r).into_iter().filter(|c| c["name"] == "Unit tests").collect();
        assert_eq!(unit.len(), 1);
        assert_eq!(unit[0]["status"], "IN_PROGRESS");
        assert_eq!(ci_summary(&r).unwrap().state, "pending");
    }

    #[test]
    fn a_finished_rerun_still_beats_the_older_failure() {
        let mut rollup = json!([
            { "__typename": "CheckRun", "name": "t", "status": "COMPLETED", "conclusion": "FAILURE", "startedAt": "2026-12-10T01:00:00Z", "completedAt": "2026-12-10T01:05:00Z" },
            { "__typename": "CheckRun", "name": "t", "status": "COMPLETED", "conclusion": "SUCCESS", "startedAt": "2026-12-10T02:00:00Z", "completedAt": "2026-12-10T02:05:00Z" },
        ]);
        assert_eq!(ci_summary(&rollup).unwrap().state, "passing");
        rollup.as_array_mut().unwrap().reverse();
        assert_eq!(ci_summary(&rollup).unwrap().state, "passing");
    }

    #[test]
    fn parse_github_urls() {
        let p = |u: &str| parse_github(u);
        assert_eq!(p("https://github.com/acme/demo.git"), Some(("acme".into(), "demo".into())));
        assert_eq!(p("git@github.com:acme/demo.git\n"), Some(("acme".into(), "demo".into())));
        assert_eq!(p("https://github.com/acme/demo/"), Some(("acme".into(), "demo".into())));
        assert_eq!(p("https://github.com/acme/my.repo"), Some(("acme".into(), "my.repo".into())));
        assert_eq!(p("https://gitlab.com/acme/demo"), None);
        assert_eq!(p("https://github.com/acme/demo/x"), None);
    }

    #[test]
    fn pr_info_words_and_url() {
        let pr = json!({ "state": "OPEN", "isDraft": true, "url": "u", "statusCheckRollup": [{ "__typename": "CheckRun", "name": "t", "status": "COMPLETED", "conclusion": "FAILURE", "detailsUrl": "https://x/actions/runs/1" }] });
        let i = pr_info(&pr);
        assert_eq!(i.word, "draft");
        assert_eq!(i.url, json!("https://x/actions/runs/1"));
        let i = pr_info(&json!({ "state": "MERGED", "url": "u" }));
        assert_eq!((i.word.as_str(), i.ci.is_none(), i.url), ("merged", true, json!("u")));
    }
}
