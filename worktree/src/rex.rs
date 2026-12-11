// Rex sessions and tabs, through the rex CLI. One session per repo (named
// after the repo's folder), one tab (Rex: window) per worktree (named after
// its folder label). The CLI attaches to a session by itself, which a Rex
// config action can't do for a session other than its own.
use serde_json::{json, Value};

use rexmods::rexcli::{block_cwd, inside, local_host, rex, rex_text};
use rexmods::sys::{env_set, pool, Res};
use rexmods::util::{arr, s};

const T: u64 = 15_000;

pub fn sessions_named(name: &str) -> Res<Vec<Value>> {
    let ls = rex(&["ls"], T)?;
    Ok(arr(&ls, "sessions").iter().filter(|x| s(x, "label") == Some(name)).cloned().collect())
}

/// A tab with a local terminal inside a folder.
#[derive(Debug, Clone)]
pub struct Tab {
    pub session_id: String,
    pub window_id: String,
    pub label: String,
    pub block_ids: Vec<String>,
    pub inside_ids: Vec<String>,
    /// Every pane of the tab is in there.
    pub whole: bool,
}

fn str_of(v: &Value, k: &str) -> String {
    v.get(k).map(rexmods::util::js_string).unwrap_or_default()
}

fn blocks_of(w: &Value) -> Vec<Value> {
    arr(w, "layers").iter().flat_map(|l| arr(l, "blocks").iter().cloned()).collect()
}

/// The tabs, in any session, with a local terminal inside path (but not
/// inside exclude). Sessions named `name` are looked at first.
pub fn tabs_under(name: &str, path: &str, exclude: Option<&str>) -> Res<Vec<Tab>> {
    let host = local_host();
    let mut out = Vec::new();
    let ls = rex(&["ls"], T)?;
    let all = arr(&ls, "sessions");
    let ordered: Vec<&Value> = all.iter().filter(|x| s(x, "label") == Some(name)).chain(all.iter().filter(|x| s(x, "label") != Some(name))).collect();
    for sess in ordered {
        let sid = str_of(sess, "session_id");
        let view = rex(&["session", "inspect", &sid], T)?;
        for w in arr(&view, "windows") {
            let blocks = blocks_of(w);
            let terms: Vec<&Value> = blocks
                .iter()
                .filter(|b| {
                    s(b, "creator_name") == Some("com.superlogical.terminal")
                        && (host.is_none() || !rexmods::util::truthy(b.get("host_id")) || s(b, "host_id") == host.as_deref())
                })
                .collect();
            let cwds = pool(&terms, terms.len().max(1), |b, _| block_cwd(&sid, &str_of(b, "block_id")));
            let ids: Vec<String> = terms
                .iter()
                .zip(&cwds)
                .filter(|(_, c)| match c {
                    Some(c) if !c.is_empty() => inside(c, path) && !exclude.is_some_and(|e| inside(c, e)),
                    _ => false,
                })
                .map(|(b, _)| str_of(b, "block_id"))
                .collect();
            if !ids.is_empty() {
                let whole = ids.len() == blocks.len();
                out.push(Tab {
                    session_id: sid.clone(),
                    window_id: str_of(w, "window_id"),
                    label: str_of(w, "label"),
                    block_ids: blocks.iter().map(|b| str_of(b, "block_id")).collect(),
                    inside_ids: ids,
                    whole,
                });
            }
        }
    }
    Ok(out)
}

/// "MOSS-438", or "a pane in MOSS-438" when the tab holds other work too.
pub fn tab_words(t: &Tab) -> String {
    if t.whole {
        t.label.clone()
    } else {
        format!("a pane in {}", t.label)
    }
}

/// Open the worktree's tab: the tab already there (any session), or a new
/// one in the repo's session; the session too when missing.
/// -> { session_id, window_id, [block_id], created_session, created_tab }.
pub fn open_in_rex(name: &str, path: &str, label: &str, command: Option<&[String]>) -> Res<Value> {
    let mut tail: Vec<&str> = Vec::new();
    if let Some(c) = command.filter(|c| !c.is_empty()) {
        tail.push("--");
        tail.extend(c.iter().map(String::as_str));
    }
    let exclude = if path.ends_with("/.worktrees") || path.contains("/.worktrees/") { None } else { Some(format!("{path}/.worktrees")) };
    let tabs = tabs_under(name, path, exclude.as_deref())?;
    if let Some(tab) = tabs.first() {
        return Ok(json!({ "session_id": tab.session_id, "window_id": tab.window_id, "created_session": false, "created_tab": false }));
    }
    let sessions = sessions_named(name)?;
    let Some(session) = sessions.first() else {
        let mut args = vec!["new", name, "-c", path, "--window", label];
        args.extend(&tail);
        let r = rex(&args, T)?;
        let w0 = r.get("initial_windows").and_then(|w| w.get(0));
        return Ok(json!({ "session_id": r.get("session_id"), "window_id": w0.and_then(|w| w.get("window_id")),
            "block_id": w0.and_then(|w| w.get("block_ids")).and_then(|b| b.get(0)),
            "created_session": true, "created_tab": true }));
    };
    let sid = str_of(session, "session_id");
    let mut args = vec!["window", "new", "-s", &sid, label, "-c", path];
    args.extend(&tail);
    let w = rex(&args, T)?;
    Ok(json!({ "session_id": sid, "window_id": w.get("window_id"), "block_id": w.get("block_ids").and_then(|b| b.get(0)),
        "created_session": false, "created_tab": true }))
}

/// Close the worktree's tabs: a whole tab when all its panes are in the
/// worktree, else only those panes. Never the pane wt was started from.
pub fn close_tabs(tabs: &[Tab]) -> Res<Vec<String>> {
    let except = env_set("REX_BLOCK");
    let mut closed = Vec::new();
    for t in tabs {
        if t.whole && !except.as_ref().is_some_and(|e| t.block_ids.contains(e)) {
            rex_text(&["window", "close", "-s", &t.session_id, &t.window_id], T)?;
            closed.push(t.label.clone());
            continue;
        }
        let ids: Vec<&str> = t.inside_ids.iter().filter(|id| Some(*id) != except.as_ref()).map(String::as_str).collect();
        if ids.is_empty() {
            continue;
        }
        let mut args = vec!["block", "close", "-s", &t.session_id];
        args.extend(ids);
        rex_text(&args, T)?;
        closed.push(format!("a pane in {}", t.label));
    }
    Ok(closed)
}

/// Show the session and tab in the app that owns $REX_BLOCK, else the only
/// connected app. -> { ok, error? }.
pub fn select_in_client(r: &Value) -> Value {
    match try_select(r) {
        Ok(v) => v,
        Err(e) => json!({ "ok": false, "error": e.message }),
    }
}

fn try_select(r: &Value) -> Res<Value> {
    let mut client = std::env::var("REX_CLIENT").ok();
    if client.is_none() {
        if let Some(block) = env_set("REX_BLOCK") {
            let view = rex(&["session", "inspect"], T)?;
            client = arr(&view, "windows")
                .iter()
                .flat_map(blocks_of)
                .find(|b| s(b, "block_id") == Some(block.as_str()))
                .and_then(|b| s(&b, "owner").map(String::from));
        }
    }
    let client = match client.filter(|c| !c.is_empty()) {
        Some(c) => c,
        None => {
            let ls = rex(&["client", "ls"], T)?;
            let apps: Vec<&Value> = arr(&ls, "clients")
                .iter()
                .filter(|c| c.get("info").and_then(|i| i.get("kind")).and_then(Value::as_str) == Some("app") && s(c, "connection_state") == Some("connected"))
                .collect();
            if apps.len() != 1 {
                return Ok(json!({ "ok": false, "error": if apps.is_empty() { "no Rex app is connected" } else { "several Rex apps are connected" } }));
            }
            str_of(apps[0], "client_id")
        }
    };
    let sid = format!("session_id={}", str_of(r, "session_id"));
    let mut args = vec!["-C".to_string(), client, "do".into(), "session.select".into(), sid];
    if rexmods::util::truthy(r.get("window_id")) {
        args.push(format!("window_id={}", str_of(r, "window_id")));
    }
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    rex_text(&a, T)?;
    Ok(json!({ "ok": true }))
}
