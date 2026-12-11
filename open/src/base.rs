// What "Changed" compares a branch with: { ref, from, label }. The same
// answer whatever other units have cached, and never waiting on GitHub:
//   - a base branch (master, main, dev…, or origin's default): no base, only
//     uncommitted files. An open "sync master to flight/x" PR has master as
//     its head; that doesn't make flight/x master's base.
//   - the recorded base (git config branch.<b>.herdrBase, set by wt create);
//   - else the branch's PR's base (open, else merged: a merged stacked
//     branch still compares with what it merged into), the newer of what
//     the labels' store (ql.json) and open's own cache (open-bases.json)
//     know. Older than 5 minutes, or not known: a detached `rxo
//     base-refresh` asks gh, and the next list has it;
//   - else origin's default branch ("· looking up its PR" while asking).
use serde_json::{json, Map, Value};

use rexmods::config::{cache_file, paths, read_cache, write_cache};
use rexmods::github::origin_repo;
use rexmods::repo::{default_base, REMOTE};
use rexmods::store::read_store;
use rexmods::sys::{git, join3, now_ms, run, spawn_detached, take_lock, Opts};
use rexmods::util::{s, sha1_hex};

pub const BASE_BRANCHES: [&str; 6] = ["main", "master", "dev", "develop", "staging", "production"];
pub const TTL: i64 = 5 * 60_000;
pub const T: u64 = 6000;
const LOCK_STALE: i64 = 60_000;
pub const BASES: &str = "open-bases.json"; // { [worktree top]: { [branch]: { base, merged?, failed?, at } } }

fn login(a: &Value) -> String {
    match a {
        Value::String(s) => s.clone(),
        _ => a.get("login").and_then(Value::as_str).unwrap_or("").to_string(),
    }
}

fn is_bot(a: &Value) -> bool {
    if a.get("is_bot").is_some_and(|b| rexmods::util::truthy(Some(b))) {
        return true;
    }
    let l = login(a);
    l.starts_with("app/") || l.ends_with("[bot]") || ["dependabot", "github-actions", "renovate"].iter().any(|p| l.starts_with(p))
}

/// The PR whose base is this branch's base, of a gh pr list answer: same
/// repo, head is this branch, base isn't the branch itself; an open one
/// before a merged one (closed ones don't count), a person's before a
/// bot's, then the newest. None when the branch is a base branch.
pub fn pick_pr<'a>(prs: &'a [Value], branch: Option<&str>) -> Option<&'a Value> {
    let branch = branch.filter(|b| !b.is_empty() && !BASE_BRANCHES.contains(b))?;
    let state = |p: &Value| s(p, "state").unwrap_or("OPEN").to_uppercase();
    let mut ok: Vec<&Value> = prs
        .iter()
        .filter(|p| {
            s(p, "headRefName") == Some(branch)
                && !rexmods::util::truthy(p.get("isCrossRepository"))
                && s(p, "baseRefName").is_some_and(|b| !b.is_empty() && b != branch)
                && (state(p) == "OPEN" || state(p) == "MERGED")
        })
        .collect();
    let num = |p: &Value| p.get("number").and_then(Value::as_f64).unwrap_or(0.0);
    let null = Value::Null;
    ok.sort_by(|a, b| {
        (state(a) != "OPEN")
            .cmp(&(state(b) != "OPEN"))
            .then(is_bot(a.get("author").unwrap_or(&null)).cmp(&is_bot(b.get("author").unwrap_or(&null))))
            .then(num(b).partial_cmp(&num(a)).unwrap_or(std::cmp::Ordering::Equal))
    });
    ok.first().copied()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Base {
    pub r#ref: Option<String>,
    pub from: &'static str,
    pub branch: Option<String>,
    pub missing: bool,
    pub merged: bool,
    pub unsure: bool,
    pub looking: bool,
    pub label: String,
}

impl Base {
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("ref".into(), json!(self.r#ref));
        m.insert("from".into(), json!(self.from));
        m.insert("branch".into(), json!(self.branch));
        for (k, on) in [("missing", self.missing), ("merged", self.merged), ("unsure", self.unsure), ("looking", self.looking)] {
            if on {
                m.insert(k.into(), json!(true));
            }
        }
        m.insert("label".into(), json!(self.label));
        Value::Object(m)
    }
}

/// "vs slice-2-address-form": the base's last path part, without origin/.
pub fn base_label(b: &Base) -> String {
    let Some(r) = &b.r#ref else {
        return if b.from == "base-branch" {
            format!("uncommitted only: {} is a base branch", b.branch.as_deref().unwrap_or("undefined"))
        } else {
            "uncommitted only".into()
        };
    };
    let r = r.strip_prefix(&format!("{REMOTE}/")).unwrap_or(r);
    let short = r.rsplit('/').next().unwrap_or(r);
    let note = if b.missing {
        " (not fetched)"
    } else if b.merged {
        " · its PR merged"
    } else if b.unsure {
        " · GitHub unreachable"
    } else if b.looking {
        " · looking up its PR"
    } else {
        ""
    };
    format!("vs {short}{note}")
}

struct Known {
    base: Option<String>,
    merged: bool,
    failed: bool,
    at: f64,
}

fn known_of(v: &Value) -> Known {
    Known {
        base: s(v, "base").map(String::from),
        merged: rexmods::util::truthy(v.get("merged")),
        failed: rexmods::util::truthy(v.get("failed")),
        at: v.get("at").and_then(Value::as_f64).unwrap_or(0.0),
    }
}

// What's known of the branch's PR base without asking: the newer of the
// labels' store and open's cache. None: nothing yet.
fn known_base(top: &str, branch: &str, slug: &str) -> Option<Known> {
    let mine = read_cache(BASES).and_then(|c| c.get(top)?.get(branch).cloned()).filter(|v| !v.is_null()).map(|v| known_of(&v));
    let store = read_store();
    let hit = store.get("prs").and_then(|p| p.get(format!("{slug}#{branch}"))).filter(|h| rexmods::util::truthy(Some(h)));
    let stored = hit.and_then(|h| {
        let at = h.get("at").and_then(Value::as_f64).unwrap_or(0.0);
        match h.get("value") {
            Some(Value::Null) => Some(Known { base: None, merged: false, failed: false, at }),
            Some(pr) if pr.is_object() => {
                let st = s(pr, "state");
                let base = s(pr, "base").filter(|b| !b.is_empty() && *b != branch);
                match (st, base) {
                    (Some("OPEN") | Some("MERGED"), Some(b)) => Some(Known { base: Some(b.into()), merged: st == Some("MERGED"), failed: false, at }),
                    _ => None,
                }
            }
            _ => None,
        }
    });
    match (mine, stored) {
        (None, s) => s,
        (Some(m), None) => Some(m),
        // An answer gh couldn't give doesn't beat one the store has.
        (Some(m), Some(s)) => Some(if s.at >= m.at || m.failed { s } else { m }),
    }
}

fn lock_of(top: &str, branch: &str) -> String {
    cache_file(&format!("open-base-{}.lock", &sha1_hex(format!("{top}\n{branch}").as_bytes())[..12]))
}

// Ask gh in a detached `rxo base-refresh`, one at a time per branch.
fn start_refresh(top: &str, branch: &str) {
    let _ = std::fs::create_dir_all(paths().cache);
    let lock = lock_of(top, branch);
    if !take_lock(std::path::Path::new(&lock), LOCK_STALE) {
        return;
    }
    // The refresh has its own time.
    spawn_detached(&["base-refresh".into(), "--cwd".into(), top.into(), "--branch".into(), branch.into(), "--lock".into(), lock], &["WT_DEADLINE"]);
}

/// For `rxo base-refresh`: ask gh for the branch's PRs (open, merged and
/// closed) and keep the answer; folders that are gone are dropped, and so
/// are the open-bases-<hash>.json files older versions kept per worktree.
pub fn refresh_base(top: &str, branch: &str) -> Value {
    let now = now_ms();
    let r = run(
        "gh",
        &["pr", "list", "--head", branch, "--state", "all", "--limit", "20", "--json", "number,state,headRefName,baseRefName,isCrossRepository,author"],
        Opts::timeout(20_000).cwd(top),
    );
    let list: Option<Value> = if r.code == 0 { serde_json::from_str(&r.stdout).ok() } else { None };
    let entry = match list.as_ref().and_then(Value::as_array) {
        None => json!({ "base": null, "failed": true, "at": now }),
        Some(prs) => {
            let pr = pick_pr(prs, Some(branch));
            let mut e = json!({ "base": pr.and_then(|p| p.get("baseRefName")).cloned().filter(|v| !v.is_null()).unwrap_or(Value::Null), "at": now });
            if pr.and_then(|p| s(p, "state")).is_some_and(|st| st.eq_ignore_ascii_case("MERGED")) {
                e["merged"] = json!(true);
            }
            e
        }
    };
    let mut all = read_cache(BASES).filter(Value::is_object).unwrap_or(json!({}));
    // A failure keeps an earlier answer (marked unsure by its age only).
    let old = all.get(top).and_then(|t| t.get(branch)).cloned().filter(|v| rexmods::util::truthy(Some(v)));
    let keep = rexmods::util::truthy(entry.get("failed")) && old.as_ref().is_some_and(|o| !rexmods::util::truthy(o.get("failed")));
    let mut mine = all.get(top).cloned().filter(Value::is_object).unwrap_or(json!({}));
    mine[branch] = if keep { old.unwrap() } else { entry.clone() };
    all[top] = mine;
    if let Some(o) = all.as_object_mut() {
        o.retain(|t, _| std::path::Path::new(t).exists());
    }
    let _ = write_cache(BASES, &all, true);
    if let Ok(dir) = std::fs::read_dir(paths().cache) {
        for f in dir.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            let hex = name.strip_prefix("open-bases-").and_then(|x| x.strip_suffix(".json"));
            if hex.is_some_and(|h| !h.is_empty() && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
    entry
}

pub fn has_ref(top: &str, r: &str) -> bool {
    git(&["rev-parse", "--verify", "--quiet", &format!("{r}^{{commit}}")], top, T).code == 0
}

/// The base for a branch from what one round of git said: b (symbolic-ref
/// HEAD), def (default_base), gh (the origin), recorded (the recorded base).
/// Its ref isn't checked yet (missing, label): finish does that.
pub fn decide_base(top: &str, b: &rexmods::sys::Out, def: String, gh: Option<(String, String)>, recorded: Option<String>) -> Base {
    let now = now_ms() as f64;
    let branch = (b.code == 0).then(|| b.stdout.trim().to_string());
    let base = |r: Option<String>, from: &'static str| Base { r#ref: r, from, branch: branch.clone(), ..Default::default() };
    if let Some(br) = &branch {
        if BASE_BRANCHES.contains(&br.as_str()) || def == format!("{REMOTE}/{br}") {
            return base(None, "base-branch");
        }
    }
    if let Some(recorded) = recorded {
        return base(Some(recorded), "recorded");
    }
    if let (Some(br), Some((owner, repo))) = (&branch, &gh) {
        let known = known_base(top, br, &format!("{owner}/{repo}"));
        if known.as_ref().is_none_or(|k| now - k.at >= TTL as f64) {
            start_refresh(top, br);
        }
        match known {
            None => return Base { looking: true, ..base(Some(def), "default") },
            Some(k) if k.base.is_some() => return Base { merged: k.merged, ..base(Some(format!("{REMOTE}/{}", k.base.unwrap())), "pr") },
            Some(k) if k.failed => return Base { unsure: true, ..base(Some(def), "default") },
            _ => {}
        }
    }
    base(Some(def), "default")
}

/// Check the base's ref is here (missing when not) and word it.
pub fn finish(mut b: Base, has: bool) -> Base {
    if b.r#ref.is_some() && !has {
        b.missing = true;
    }
    b.label = base_label(&b);
    b
}

/// The branch's recorded base from `git config --get-regexp` of every
/// branch.<b>.herdrbase (the last one set wins, as git config --get).
pub fn recorded_of(list: &rexmods::sys::Out, branch: Option<&str>) -> Option<String> {
    let branch = branch.filter(|b| !b.is_empty())?;
    if list.code != 0 {
        return None;
    }
    let key = format!("branch.{branch}.herdrbase");
    let v = list.stdout.lines().filter_map(|l| l.split_once(' ').filter(|(k, _)| *k == key).map(|(_, v)| v)).next_back()?.trim();
    (!v.is_empty()).then(|| v.to_string())
}

/// Every branch's recorded base, in one git call.
pub fn recorded_bases(top: &str) -> rexmods::sys::Out {
    git(&["config", "--get-regexp", r"^branch\..*\.herdrbase$"], top, T)
}

pub fn default_base_of(top: &str) -> String {
    default_base(top)
}

/// The base on its own (its git calls in as few rounds as they allow).
#[allow(dead_code)]
pub fn branch_base(top: &str) -> Base {
    let (b, def, (gh, rec)) = join3(
        || git(&["symbolic-ref", "--quiet", "--short", "HEAD"], top, T),
        || default_base(top),
        || rexmods::sys::join2(|| origin_repo(top), || recorded_bases(top)),
    );
    let branch = (b.code == 0).then(|| b.stdout.trim().to_string());
    let recorded = recorded_of(&rec, branch.as_deref());
    let base = decide_base(top, &b, def, gh, recorded);
    let has = base.r#ref.as_deref().is_some_and(|r| has_ref(top, r));
    finish(base, has)
}

#[cfg(test)]
mod tests {
    use super::*;

    const S1: &str = "feature/checkout-redesign-cart-and-payment-slice-1-cart-summary-card";
    const S2: &str = "feature/checkout-redesign-cart-and-payment-slice-2-address-form";
    const S4: &str = "feature/checkout-redesign-cart-and-payment-slice-4-payment-step";
    const S3F: &str = "flight/product-reviews-phase-1";

    fn prs() -> Vec<Value> {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/open/test/fixtures/prs-storefront.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }
    fn base_of(p: Option<&Value>) -> Option<&str> {
        p.and_then(|p| s(p, "baseRefName"))
    }

    #[test]
    fn pick_pr_master_is_head_of_sync_prs_but_has_no_base() {
        let prs = prs();
        assert!(prs.iter().filter(|p| s(p, "headRefName") == Some("master")).count() >= 3);
        assert!(pick_pr(&prs, Some("master")).is_none());
        assert!(pick_pr(&prs, Some("dev")).is_none());
    }

    #[test]
    fn pick_pr_a_stacked_branchs_base_is_its_prs_base() {
        let prs = prs();
        assert_eq!(base_of(pick_pr(&prs, Some(S4))), Some(S2));
        assert_eq!(base_of(pick_pr(&prs, Some(S1))), Some(S4));
        assert_eq!(base_of(pick_pr(&prs, Some(S3F))), Some("master"));
        assert!(pick_pr(&prs, Some("no/such-branch")).is_none());
    }

    #[test]
    fn pick_pr_a_persons_pr_before_a_bots_no_fork_prs() {
        let head = "feature/x";
        let prs = vec![
            json!({ "number": 30, "headRefName": head, "baseRefName": "flight/bot", "isCrossRepository": false, "author": { "login": "app/github-actions", "is_bot": true } }),
            json!({ "number": 20, "headRefName": head, "baseRefName": "flight/real", "isCrossRepository": false, "author": { "login": "alex", "is_bot": false } }),
            json!({ "number": 40, "headRefName": head, "baseRefName": "flight/fork", "isCrossRepository": true, "author": { "login": "someone", "is_bot": false } }),
        ];
        assert_eq!(base_of(pick_pr(&prs, Some(head))), Some("flight/real"));
        // the wt cache's shape: author is a login string
        let flat: Vec<Value> = prs
            .iter()
            .map(|p| {
                let mut p = p.clone();
                p["author"] = p["author"]["login"].clone();
                p
            })
            .collect();
        assert_eq!(base_of(pick_pr(&flat, Some(head))), Some("flight/real"));
    }

    #[test]
    fn base_label_words() {
        let b = |r: Option<&str>, from: &'static str| Base { r#ref: r.map(String::from), from, ..Default::default() };
        assert_eq!(base_label(&b(Some(&format!("origin/{S2}")), "pr")), "vs checkout-redesign-cart-and-payment-slice-2-address-form");
        assert_eq!(base_label(&b(Some("origin/master"), "default")), "vs master");
        assert_eq!(base_label(&Base { branch: Some("master".into()), ..b(None, "base-branch") }), "uncommitted only: master is a base branch");
        assert_eq!(base_label(&Base { unsure: true, ..b(Some("origin/master"), "default") }), "vs master · GitHub unreachable");
        assert_eq!(base_label(&Base { missing: true, ..b(Some("origin/x/y"), "pr") }), "vs y (not fetched)");
    }

    #[test]
    fn recorded_of_reads_the_branchs_last_recorded_base() {
        let out = |code: i32, stdout: &str| rexmods::sys::Out { code, stdout: stdout.into(), ..Default::default() };
        let list = out(0, "branch.MOSS-438.herdrbase origin/master\nbranch.flight/checkout-redesign.herdrbase origin/main\nbranch.MOSS-438.herdrbase origin/flight/checkout-redesign\n");
        assert_eq!(recorded_of(&list, Some("MOSS-438")).as_deref(), Some("origin/flight/checkout-redesign"));
        assert_eq!(recorded_of(&list, Some("flight/checkout-redesign")).as_deref(), Some("origin/main"));
        assert_eq!(recorded_of(&list, Some("MOSS-4")), None);
        assert_eq!(recorded_of(&list, None), None);
        assert_eq!(recorded_of(&out(1, ""), Some("MOSS-438")), None);
    }
}
