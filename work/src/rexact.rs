// The five generic Rex actions Do may choose: split, tab, session, focus,
// zoom. Each arrives checked once by the Lua (names resolved by Rex itself
// with target.complete) and is checked again here: the captured tab first
// (as every mutating row), then the folder (an existing worktree or repo
// folder), then the command (one clean line, no credential).
use serde_json::{json, Value};

use rexmods::rexcli::rex_bin;
use rexmods::sys::{git, run, Opts};
use rexmods::util::{as_arr, s};

use crate::act::{command_ok, failed, stale, Answer};
use crate::agents::{redact_line, DIRECTIONS};

fn canon(p: &str) -> String {
    std::fs::canonicalize(p).map(|c| c.to_string_lossy().into_owned()).unwrap_or_else(|_| p.to_string())
}

/// A folder that is a worktree's or a repo's top.
pub fn folder_ok(p: &str) -> bool {
    if !std::path::Path::new(p).is_dir() {
        return false;
    }
    let r = git(&["rev-parse", "--show-toplevel"], p, 5000);
    r.code == 0 && canon(r.stdout.trim()) == canon(p)
}

fn rex(args: &[&str]) -> Result<Value, String> {
    let r = run(&rex_bin(), args, Opts::timeout(8000));
    if r.code != 0 {
        return Err(r.first_line());
    }
    Ok(serde_json::from_str(&r.stdout).unwrap_or(Value::Null))
}

fn block_of(v: &Value) -> Option<String> {
    v.get("block_ids").and_then(|b| b.get(0)).and_then(Value::as_str).or_else(|| v.get("initial_block_id").and_then(Value::as_str)).map(String::from)
}

/// The focused (else first) block of a window in a session.
fn window_block(sid: &str, wid: &str) -> Option<String> {
    let v = rex(&["api", "call", "-s", sid, "session.view"]).ok()?;
    let w = as_arr(v.get("windows").unwrap_or(&Value::Null)).iter().find(|w| s(w, "window_id") == Some(wid))?;
    s(w, "focused_block_id").map(String::from).or_else(|| {
        as_arr(w.get("layers").unwrap_or(&Value::Null))
            .iter()
            .flat_map(|l| as_arr(l.get("blocks").unwrap_or(&Value::Null)))
            .find_map(|b| s(b, "block_id").map(String::from))
    })
}

/// Typed into the new terminal, as if the person had typed it.
fn type_into(sid: &str, bid: &str, command: &str) -> Result<(), String> {
    rex(&["send", "-s", sid, "-b", bid, "--", command]).map_err(|e| format!("Couldn't type the command: {e}"))?;
    rex(&["send-key", "-s", sid, "-b", bid, "enter"]).map_err(|e| format!("Typed it, but Enter failed: {e}"))?;
    Ok(())
}

pub fn act(ty: &str, a: &Value, client: &Value) -> Option<Answer> {
    if !matches!(ty, "rex_split" | "rex_tab" | "rex_session" | "rex_focus" | "rex_zoom") {
        return None;
    }
    let t = a.get("target").cloned().unwrap_or(json!({}));
    let (Some(sid), Some(bid)) = (s(&t, "session_id"), s(&t, "block_id")) else {
        return Some(stale("This row doesn't say which tab it was made for; refresh"));
    };
    let remote = client.get("remote").and_then(Value::as_bool).unwrap_or(false);
    let cwd = s(a, "cwd").unwrap_or("");
    if matches!(ty, "rex_split" | "rex_tab" | "rex_session") && !folder_ok(cwd) {
        return Some(failed(format!("{cwd} isn't a worktree or repo folder (any more)")));
    }
    let command = s(a, "command").filter(|c| !c.is_empty());
    if let Some(c) = command {
        if let Err(e) = command_ok(c) {
            return Some(failed(e));
        }
        if redact_line(c) != c {
            return Some(failed("The command looks like it holds a secret; not run"));
        }
    }
    let name = |k: &str| s(a, k).filter(|x| !x.is_empty());
    // A resolved tab or session (IDs Rex gave the Lua) must still exist.
    let in_session = name("in_session_id").unwrap_or(sid);
    let out: Result<Answer, String> = (|| match ty {
        "rex_split" => {
            let d = s(a, "direction").unwrap_or("right");
            if !DIRECTIONS.contains(&d) {
                return Err("Not a direction".into());
            }
            let anchor = match name("in_window_id") {
                Some(w) => window_block(in_session, w).ok_or("That tab isn't there any more")?,
                None => bid.to_string(),
            };
            let split = format!("--split={d}");
            let v = rex(&["split", "-s", in_session, "-b", &anchor, &split, "-c", cwd, "--json"])?;
            let nb = block_of(&v).ok_or("Rex didn't say which pane it made")?;
            if let Some(c) = command {
                type_into(in_session, &nb, c)?;
            }
            if remote {
                let _ = rex(&["zoom", "-s", in_session, "-b", &nb, "--on"]);
            }
            Ok((json!({ "ok": true, "block_id": nb, "notice": "Opened a pane" }), 0))
        }
        "rex_tab" => {
            let sess = name("session_id").unwrap_or(sid);
            let label = name("label").unwrap_or("");
            let mut args = vec!["window", "new", "-s", sess];
            if !label.is_empty() {
                args.push(label);
            }
            args.extend(["-c", cwd, "--json"]);
            let v = rex(&args)?;
            if let (Some(c), Some(nb)) = (command, block_of(&v)) {
                type_into(sess, &nb, c)?;
            }
            Ok((json!({ "ok": true, "select": { "session_id": sess, "window_id": v.get("window_id") }, "notice": "Opened a tab" }), 0))
        }
        "rex_session" => {
            let n = s(a, "name").unwrap_or("");
            if n.is_empty() || n.chars().count() > 40 || !n.chars().all(|c| c.is_ascii_alphanumeric() || " ._-".contains(c)) {
                return Err("A session name is letters, digits, spaces and . _ -, 40 at most".into());
            }
            let v = rex(&["new", n, "-c", cwd, "--json"])?;
            Ok((
                json!({ "ok": true, "select": { "session_id": v.get("session_id"), "window_id": v.get("initial_windows").and_then(|w| w.get(0)).and_then(|w| w.get("window_id")) }, "notice": format!("Opened session {n}") }),
                0,
            ))
        }
        "rex_focus" => {
            let (Some(ws), Some(w)) = (name("session_id"), name("window_id")) else {
                return Err("Which tab? The name wasn't resolved".into());
            };
            rex(&["focus", "-s", ws, w])?;
            Ok((json!({ "ok": true, "select": { "session_id": ws, "window_id": w }, "notice": "Switched" }), 0))
        }
        _ => {
            rex(&["zoom", "-s", sid, "-b", bid])?;
            Ok((json!({ "ok": true, "notice": "Zoomed" }), 0))
        }
    })();
    Some(out.unwrap_or_else(failed))
}
