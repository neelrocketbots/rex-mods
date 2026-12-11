// Which tab labels to set: pure, so the ownership rule is tested on its own.
use serde_json::{json, Map, Value};

use rexmods::tabs::default_label;
use rexmods::util::{s, truthy};

use crate::format::{check_facts, label_text, owned_label, tpl, Owner};

/// The dot a tab's label starts with while something happened there that you haven't seen.
pub const DOT: &str = "● ";

/// What config.json's "notify" asks for: None when it's off ("notify": false),
/// else which events set a dot. The label dot is the only carrier built.
#[derive(Debug, PartialEq)]
pub struct Notify {
    pub failing: bool,
    pub review: bool,
    pub ready: bool,
    pub merged: bool,
}

pub fn notify_of(cfg: &Value) -> Option<Notify> {
    let n = cfg.get("notify");
    if n == Some(&json!(false)) {
        return None;
    }
    let Some(n) = n.filter(|n| n.is_object()) else { return Some(Notify { failing: true, review: true, ready: true, merged: true }) };
    if n.get("label") == Some(&json!(false)) {
        return None;
    }
    let ev = |k: &str| n.get("events").and_then(|e| e.get(k)) != Some(&json!(false));
    Some(Notify { failing: ev("failing"), review: ev("review"), ready: ev("ready"), merged: ev("merged") })
}

/// The state of a tab that wants you, as a key that changes when it is a new
/// event: failing (per head commit), changes requested (per head), ready
/// (approved and green, per head), merged. Empty when nothing is waiting.
pub fn state_key(st: &Value) -> (&'static str, String) {
    let Some(pr) = st.get("pr").filter(|p| !p.is_null()) else { return ("", String::new()) };
    let head = s(pr, "head").unwrap_or("");
    match s(pr, "state") {
        Some("MERGED") => return ("merged", "merged".into()),
        Some("OPEN") => {}
        _ => return ("", String::new()),
    }
    let facts = check_facts(pr.get("statusCheckRollup").unwrap_or(&Value::Null));
    if !facts.failed.is_empty() {
        return ("failing", format!("failing:{head}"));
    }
    match s(pr, "decision") {
        Some("CHANGES_REQUESTED") => ("review", format!("review:{head}")),
        Some("APPROVED") if facts.pending == 0 && facts.total > 0 => ("ready", format!("ready:{head}")),
        _ => ("", String::new()),
    }
}

/// Each tab's patch for tabs.json: what was last seen ("notified") and whether
/// its label carries the dot. A dot is set when the state changes to one that
/// wants you, never on a tab's first sight, and never on a tab you're on
/// (active: its window IDs); being on a tab clears its dot.
pub fn dot_patches(tabs: &[Value], results: &[Option<Value>], known: &Value, active: &[String], notify: &Option<Notify>) -> Map<String, Value> {
    let mut out = Map::new();
    for (i, t) in tabs.iter().enumerate() {
        let Some(st) = results.get(i).and_then(|x| x.as_ref()) else { continue };
        let wid = tpl(t.get("window_id"));
        let k = known.get(&wid);
        let had_dot = k.is_some_and(|k| truthy(k.get("dot")));
        let prev = k.and_then(|k| s(k, "notified"));
        let (kind, key) = state_key(st);
        let enabled = match (notify, kind) {
            (None, _) | (_, "") => false,
            (Some(n), "failing") => n.failing,
            (Some(n), "review") => n.review,
            (Some(n), "ready") => n.ready,
            (Some(n), _) => n.merged,
        };
        let here = active.contains(&wid);
        let dot = if notify.is_none() || here {
            false
        } else if enabled && prev.is_some_and(|p| p != key) {
            true
        } else {
            had_dot
        };
        if prev != Some(key.as_str()) || dot != had_dot {
            out.insert(wid, json!({ "notified": key, "dot": dot }));
        }
    }
    out
}

/// Which tab labels to set: tabs [{ session_id, window_id, label (current),
/// cwd }]; results: the status of each tab's folder (None: not a repo, leave
/// it); known: tabs.json. -> [{ session_id, window_id, label }] to set (only
/// changes, only owned tabs).
pub fn plan_labels(tabs: &[Value], results: &[Option<Value>], known: &Value, dots: &[String]) -> Vec<Value> {
    let mut out = Vec::new();
    for (i, t) in tabs.iter().enumerate() {
        let Some(st) = results.get(i).and_then(|x| x.as_ref()) else { continue };
        let Some(base) = label_text(st).filter(|w| !w.is_empty()) else { continue };
        let wid = tpl(t.get("window_id"));
        let want = if dots.contains(&wid) { format!("{DOT}{base}") } else { base };
        if Some(want.as_str()) == s(t, "label") {
            continue;
        }
        // Ownership is the label without the dot we put there.
        let current = s(t, "label").map(|l| l.strip_prefix(DOT).unwrap_or(l));
        let last = known.get(&wid).and_then(|k| s(k, "lastLabel"));
        let linked = truthy(st.get("linked"));
        let owner = Owner {
            default_label: &default_label(&wid),
            last_label: last,
            name: s(st, "name"),
            names: vec![s(st, "folder"), if !linked { s(st, "branch") } else { None }],
        };
        if owned_label(current, &owner) {
            out.push(json!({ "session_id": t.get("session_id"), "window_id": t.get("window_id"), "label": want }));
        }
    }
    out
}
