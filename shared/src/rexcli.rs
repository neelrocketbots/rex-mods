// Rex through its CLI (the CLI attaches to any session by itself, which a Rex
// config action can't do for a session other than its own).
use std::sync::OnceLock;

use serde_json::Value;

use crate::sys::{env_set, run, Error, Opts, Res};

pub fn rex_bin() -> String {
    if let Some(b) = env_set("REX_BIN") {
        return b;
    }
    if let Some(d) = env_set("REX_BIN_DIR") {
        return crate::config::join(&d, "rex");
    }
    "rex".into()
}

/// rex args (--json added before any "--": what follows that is the tab's
/// command), parsed; fails with "rex <cmd>: <first line>".
pub fn rex(args: &[&str], timeout: u64) -> Res<Value> {
    let out = rex_call(args, timeout, true)?;
    serde_json::from_str(if out.is_empty() { "null" } else { &out }).map_err(|e| Error::plain(e.to_string()))
}

/// rex args without --json: its stdout.
pub fn rex_text(args: &[&str], timeout: u64) -> Res<String> {
    rex_call(args, timeout, false)
}

fn rex_call(args: &[&str], timeout: u64, json: bool) -> Res<String> {
    let mut argv: Vec<&str> = args.to_vec();
    if json {
        match args.iter().position(|a| *a == "--") {
            None => argv.push("--json"),
            Some(d) => argv.insert(d, "--json"),
        }
    }
    let r = run(&rex_bin(), &argv, Opts::timeout(timeout));
    if r.code != 0 {
        let line = r.first_line();
        return Err(Error::wt(format!("rex {}: {}", args.first().unwrap_or(&""), if line.is_empty() { "failed" } else { &line })));
    }
    Ok(r.stdout)
}

pub fn available() -> bool {
    run(&rex_bin(), &["version"], Opts::timeout(5000)).code == 0
}

pub fn inside(dir: &str, path: &str) -> bool {
    dir == path || dir.starts_with(&format!("{path}/"))
}

// file:///x%20y -> /x y
fn from_url(p: &str) -> String {
    match p.strip_prefix("file://") {
        Some(rest) => {
            let path = match rest.find('/') {
                Some(i) => &rest[i..],
                None => "",
            };
            crate::util::decode_uri_component(path).unwrap_or_else(|| path.to_string())
        }
        None => p.to_string(),
    }
}

fn block_call(session: &str, block: &str, method: &str) -> Value {
    let r = run(&rex_bin(), &["block", "call", "-s", session, "-b", block, method], Opts::timeout(5000));
    if r.code != 0 {
        return Value::Object(Default::default());
    }
    serde_json::from_str(if r.stdout.is_empty() { "{}" } else { &r.stdout }).unwrap_or(Value::Object(Default::default()))
}

/// Where a terminal is: the folder its program reported (OSC 7), else its
/// foreground process's, else its shell's.
pub fn block_cwd(session: &str, block: &str) -> Option<String> {
    let pwd = block_call(session, block, "pwd");
    if let Some(p) = pwd.get("pwd").and_then(Value::as_str) {
        let p = from_url(p);
        if !p.is_empty() {
            return Some(p);
        }
    }
    let p = block_call(session, block, "process");
    if let Some(c) = p.get("foreground").and_then(|f| f.get("cwd")).filter(|c| !c.is_null()) {
        return c.as_str().map(String::from);
    }
    p.get("ancestors")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().find_map(|x| x.get("cwd").and_then(Value::as_str).filter(|c| !c.is_empty())))
        .map(String::from)
}

static HOST: OnceLock<Option<String>> = OnceLock::new();

/// This server's host ID (cached for the run), or None.
pub fn local_host() -> Option<String> {
    HOST.get_or_init(|| {
        let s = rex_text(&["api", "call", "server.status"], 15_000).ok()?;
        let v: Value = serde_json::from_str(&s).ok()?;
        v.get("host_id").and_then(Value::as_str).map(String::from)
    })
    .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inside_the_folder_or_below_it_not_a_sibling_with_the_same_prefix() {
        assert!(inside("/r/.worktrees/a", "/r"));
        assert!(inside("/r", "/r"));
        assert!(!inside("/rx", "/r"));
    }

    #[test]
    fn file_urls_become_paths() {
        assert_eq!(from_url("file:///x%20y"), "/x y");
        assert_eq!(from_url("file://host/a/b"), "/a/b");
        assert_eq!(from_url("/plain"), "/plain");
    }
}
