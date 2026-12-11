// tabs.json (in the state folder): what rex-mods knows about Rex tabs, by
// window ID: { lastLabel (the label rex-mods last gave it), owner ("worktree"
// | "quick-links"), at }; older files' other fields (header) are ignored.
// quick-links' label updater only relabels a tab whose label is Rex's
// default, empty, or one rex-mods gave it; a name you typed is left alone.
use serde_json::{json, Map, Value};

use crate::config::{join, locked, paths, read_json, write_json};
use crate::sys::now_ms;

const MAX: usize = 500; // entries kept, newest first

pub fn tabs_file() -> String {
    join(&paths().state, "tabs.json")
}

pub fn read_tabs() -> Value {
    read_json(&tabs_file()).filter(Value::is_object).unwrap_or(json!({}))
}

fn at_of(v: &Value) -> f64 {
    v.get("at").and_then(Value::as_f64).unwrap_or(0.0)
}

/// Merge each { [window_id]: patch } in; the oldest entries past MAX dropped.
pub fn update_tabs(patches: &Map<String, Value>) {
    locked(&tabs_file(), || update_tabs_locked(patches))
}

fn update_tabs_locked(patches: &Map<String, Value>) {
    let mut all: Vec<(String, Value)> = read_tabs().as_object().cloned().unwrap_or_default().into_iter().collect();
    let now = now_ms();
    for (id, patch) in patches {
        let mut entry = all.iter().find(|(k, _)| k == id).map(|(_, v)| v.clone()).filter(Value::is_object).unwrap_or(json!({}));
        if let Some(p) = patch.as_object() {
            for (k, v) in p {
                entry[k] = v.clone();
            }
        }
        entry["at"] = json!(now);
        match all.iter_mut().find(|(k, _)| k == id) {
            Some(slot) => slot.1 = entry,
            None => all.push((id.clone(), entry)),
        }
    }
    all.sort_by(|a, b| at_of(&b.1).partial_cmp(&at_of(&a.1)).unwrap_or(std::cmp::Ordering::Equal));
    all.truncate(MAX);
    // A read-only state folder only loses ownership notes.
    let _ = write_json(&tabs_file(), &Value::Object(all.into_iter().collect()), false);
}

/// Forget the windows that are gone (alive: every window ID the server has).
pub fn prune_tabs(alive: &[String]) -> usize {
    locked(&tabs_file(), || prune_tabs_locked(alive))
}

fn prune_tabs_locked(alive: &[String]) -> usize {
    let all = read_tabs();
    let all = all.as_object().cloned().unwrap_or_default();
    let kept: Map<String, Value> = all.iter().filter(|(id, _)| alive.contains(id)).map(|(k, v)| (k.clone(), v.clone())).collect();
    if kept.len() == all.len() {
        return 0;
    }
    if write_json(&tabs_file(), &Value::Object(kept.clone()), false).is_err() {
        return 0;
    }
    all.len() - kept.len()
}

/// The tab label a worktree tab gets from wt: registered so the updater may
/// add state to it.
pub fn register_tab(window_id: &str, label: &str, owner: &str) {
    let mut m = Map::new();
    m.insert(window_id.into(), json!({ "lastLabel": label, "owner": owner }));
    update_tabs(&m);
}

/// Rex's default label for a window: "Window " and the last 8 hex digits of its ID.
pub fn default_label(window_id: &str) -> String {
    let hex: Vec<char> = window_id.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    let tail: String = hex[hex.len().saturating_sub(8)..].iter().collect();
    format!("Window {tail}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tests::TmpEnv;

    #[test]
    fn tabs_json_register_merge_patches_kept_in_the_state_folder() {
        let t = TmpEnv::new();
        assert_eq!(read_tabs(), json!({}));
        register_tab("window:01-0000000a", "MOSS-438", "worktree");
        let mut m = Map::new();
        m.insert("window:01-0000000a".into(), json!({ "owner": "quick-links" }));
        update_tabs(&m);
        let all = read_json(&t.path("state/tabs.json")).unwrap();
        assert_eq!(all["window:01-0000000a"]["lastLabel"], "MOSS-438");
        assert_eq!(all["window:01-0000000a"]["owner"], "quick-links");
    }

    #[test]
    fn default_label_rexs_window_and_the_ids_last_8_hex_digits() {
        assert_eq!(default_label("window:01a25ea3-6651-70a7-99c3-f8dde42f1f85"), "Window e42f1f85");
    }
}
