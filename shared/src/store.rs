// The one store of PR, CI, Linear and preview lookups every unit reads
// (ql.json in the cache folder): { prs: { "<owner/repo>#<branch>": { value,
// at } }, statuses: { ID: … }, projects, issuePrs, previews, noKeyAt }.
// quick-links' refresh and wt's refresh both write it, so a tab's label,
// Cmd-L and Cmd-W show the same PR state.
use serde_json::{json, Map, Value};

use crate::ci::{conclusion_or_state, is_bad, latest_checks};
use crate::config::{cache_file, locked, read_cache, write_cache};
use crate::sys::now_ms;
use crate::util::{as_arr, s, truthy};

pub const STORE: &str = "ql.json";
const MAX_PER_MAP: usize = 300;

// PRs, the big entries, fewer: the open tabs' branches and wt's worktrees
// are a few dozen at most.
fn max_of(map: &str) -> usize {
    match map {
        "prs" | "issuePrs" => 60,
        _ => MAX_PER_MAP,
    }
}

pub fn read_store() -> Value {
    read_cache(STORE).filter(Value::is_object).unwrap_or(json!({}))
}

/// Merge answers in: { prs: { key: value }, ... } (each stamped now); maps
/// trimmed to the newest MAX_PER_MAP (fewer for PRs). Written compact: it's
/// read on every label sweep.
pub fn save_answers(answers: &Map<String, Value>, extra: &Map<String, Value>, now: Option<i64>) {
    // ql's and wt's refreshes both merge into it: one at a time.
    locked(&cache_file(STORE), || save_answers_locked(answers, extra, now))
}

fn save_answers_locked(answers: &Map<String, Value>, extra: &Map<String, Value>, now: Option<i64>) {
    let now = now.unwrap_or_else(now_ms);
    let mut store = read_store();
    for (map, entries) in answers {
        let mut m: Vec<(String, Value)> =
            store.get(map).and_then(Value::as_object).map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
        if let Some(e) = entries.as_object() {
            for (k, value) in e {
                let entry = json!({ "value": value, "at": now });
                match m.iter_mut().find(|(x, _)| x == k) {
                    Some(slot) => slot.1 = entry,
                    None => m.push((k.clone(), entry)),
                }
            }
        }
        m.sort_by(|a, b| at_of(&b.1).partial_cmp(&at_of(&a.1)).unwrap_or(std::cmp::Ordering::Equal));
        m.truncate(max_of(map));
        store[map] = Value::Object(m.into_iter().collect());
    }
    for (k, v) in extra {
        store[k] = v.clone();
    }
    let _ = write_cache(STORE, &store, true);
}

fn at_of(v: &Value) -> f64 {
    v.get("at").and_then(Value::as_f64).unwrap_or(0.0)
}

/// Forget a lookup, so the next status asks again (after a re-run, say).
/// Forget a lookup, so the next status asks again (after a re-run, say).
pub fn forget(map: &str, key: &str) {
    locked(&cache_file(STORE), || forget_locked(map, key))
}

fn forget_locked(map: &str, key: &str) {
    let mut store = read_store();
    let had = store.get(map).and_then(|m| m.get(key)).is_some_and(|v| truthy(Some(v)));
    if had {
        if let Some(m) = store.get_mut(map).and_then(Value::as_object_mut) {
            m.remove(key);
        }
        let _ = write_cache(STORE, &store, true);
    }
}

// Reviews that say something (a dismissed or pending one doesn't).
const REVIEW_STATES: [&str; 3] = ["APPROVED", "CHANGES_REQUESTED", "COMMENTED"];

fn nodes(v: Option<&Value>) -> &[Value] {
    match v {
        Some(Value::Array(a)) => a,
        Some(o) => as_arr(o.get("nodes").unwrap_or(&Value::Null)),
        None => &[],
    }
}

/// `gh pr view --json` or prsFor's PR -> what the store keeps: the rollup
/// trimmed to what counting needs, the review decision, how many reviews are
/// asked for and the latest review of each reviewer ({ state, by }).
pub fn pack_pr(raw: &Value) -> Value {
    if !truthy(Some(raw)) {
        return Value::Null;
    }
    let rr = raw.get("reviewRequests");
    let requested = match rr.and_then(|r| r.get("totalCount")) {
        Some(Value::Number(n)) => Value::Number(n.clone()),
        _ => json!(nodes(rr).len()),
    };
    let reviews: Vec<Value> = nodes(raw.get("latestReviews"))
        .iter()
        .filter(|r| s(r, "state").is_some_and(|st| REVIEW_STATES.contains(&st)))
        .map(|r| json!({ "state": r["state"], "by": r.get("author").and_then(|a| a.get("login")).cloned().unwrap_or(Value::Null) }))
        .collect();
    // The latest run of each check, its state, and its link only when it's
    // failing (the only links anything follows): a PR's facts in a few
    // hundred bytes, not tens of KB of every re-run.
    let rollup: Vec<Value> = latest_checks(raw.get("statusCheckRollup").unwrap_or(&json!([])))
        .iter()
        .map(|c| {
            let failed = is_bad(conclusion_or_state(c));
            let mut o = Map::new();
            let mut keys = vec!["__typename", "name", "context", "status", "conclusion", "state"];
            if failed {
                keys.extend(["detailsUrl", "targetUrl"]);
            }
            for k in keys {
                if let Some(v) = c.get(k).filter(|v| !v.is_null()) {
                    o.insert(k.into(), v.clone());
                }
            }
            Value::Object(o)
        })
        .collect();
    let or_null = |k: &str| match raw.get(k) {
        None | Some(Value::Null) => Value::Null,
        Some(v) => v.clone(),
    };
    let decision = if truthy(raw.get("reviewDecision")) { raw["reviewDecision"].clone() } else { Value::Null };
    json!({
        "number": or_null("number"), "url": or_null("url"), "state": or_null("state"), "isDraft": truthy(raw.get("isDraft")),
        "title": match raw.get("title") { None | Some(Value::Null) => json!(""), Some(v) => v.clone() },
        "base": or_null("baseRefName"), "head": or_null("headRefOid"), "decision": decision,
        "repo": or_null("repo"), "requested": requested, "reviews": reviews, "statusCheckRollup": rollup,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ci::ci_summary;
    use crate::config::tests::TmpEnv;

    fn raw() -> Value {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/shared/test/data/rollup-running.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    fn with(base: Value, number: i64) -> Value {
        let mut v = raw();
        v["number"] = json!(number);
        v["state"] = json!("OPEN");
        crate::util::merge(&v, &base)
    }

    #[test]
    fn pack_pr_keeps_one_check_per_name_and_links_only_where_followed() {
        let raw = with(json!({}), 962);
        let p = pack_pr(&raw);
        assert_eq!(ci_summary(&p["statusCheckRollup"]), ci_summary(&raw["statusCheckRollup"]));
        let names: Vec<Value> = as_arr(&p["statusCheckRollup"]).iter().map(crate::ci::name_or_context).collect();
        let set: std::collections::HashSet<String> = names.iter().map(|n| n.to_string()).collect();
        assert_eq!(set.len(), names.len());
        assert!(as_arr(&p["statusCheckRollup"]).iter().all(|c| c.get("detailsUrl").is_none() || c["conclusion"] == "FAILURE" || c["state"] == "FAILURE"));
        let small = p["statusCheckRollup"].to_string().len();
        let big = raw["statusCheckRollup"].to_string().len();
        assert!(small < big / 2, "{small} vs {big}");
        let failing = pack_pr(
            &json!({ "number": 1, "state": "OPEN", "statusCheckRollup": [{ "__typename": "CheckRun", "name": "t", "status": "COMPLETED", "conclusion": "FAILURE",
            "detailsUrl": "https://github.com/a/b/actions/runs/1/job/2", "completedAt": "2026-12-10T00:00:00Z" }] }),
        );
        assert_eq!(failing["statusCheckRollup"][0]["detailsUrl"], "https://github.com/a/b/actions/runs/1/job/2");
    }

    #[test]
    fn save_answers_keeps_the_newest_prs_only_written_compact() {
        let t = TmpEnv::new();
        let mut prs = Map::new();
        for i in 0..80 {
            prs.insert(format!("a/b#br-{i}"), pack_pr(&with(json!({}), i)));
        }
        let mut answers = Map::new();
        answers.insert("prs".into(), Value::Object(prs));
        save_answers(&answers, &Map::new(), Some(1000));
        let mut answers = Map::new();
        answers.insert("prs".into(), json!({ "a/b#new": null }));
        save_answers(&answers, &Map::new(), Some(2000));
        let store = read_store();
        assert_eq!(store["prs"].as_object().unwrap().len(), 60);
        assert!(store["prs"].get("a/b#new").is_some());
        let file = t.path("cache/ql.json");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("\n  "), "compact");
        assert!(text.len() < 120_000, "{} bytes for 60 PRs", text.len());
    }

    // ql's refresh and wt's refresh write the store while label sweeps read
    // it: a reader never sees a half-written or empty store, and no writer's
    // answers are lost to another's (each read-merge-write is whole).
    #[test]
    fn concurrent_writers_and_readers_never_lose_or_tear_the_store() {
        let _t = TmpEnv::new();
        let sentinel = || Map::from_iter([("prs".to_string(), json!({ "acme/storefront#MOSS-438": { "number": 12 } }))]);
        save_answers(&sentinel(), &Map::new(), Some(1));
        let stop = std::sync::atomic::AtomicBool::new(false);
        let torn = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|sc| {
            for r in 0..2 {
                let (stop, torn) = (&stop, &torn);
                sc.spawn(move || {
                    while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                        let st = read_store();
                        if st.get("prs").and_then(|m| m.get("acme/storefront#MOSS-438")).is_none() {
                            torn.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                    let _ = r;
                });
            }
            let writers: Vec<_> = (0..4)
                .map(|w| {
                    sc.spawn(move || {
                        for i in 0..25 {
                            let a = Map::from_iter([("statuses".to_string(), json!({ format!("KITE-{w}{i:02}"): { "state": "Todo" } }))]);
                            save_answers(&a, &Map::new(), Some(2 + i));
                        }
                    })
                })
                .collect();
            for h in writers {
                h.join().unwrap();
            }
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        assert_eq!(torn.load(std::sync::atomic::Ordering::Relaxed), 0, "a reader saw a store without the PR");
        let st = read_store();
        assert!(st["prs"].get("acme/storefront#MOSS-438").is_some());
        let have = st["statuses"].as_object().map_or(0, |m| m.len());
        assert_eq!(have, 100, "every writer's answers are kept");
    }
}
