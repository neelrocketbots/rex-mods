// Opening a URL or file for the app that asked. On this Mac: macOS open
// (rex open would need Rex.app's Remote Control). In an app on another
// machine (the phone): rex open -C <client>, which that app must accept.
// When it refuses a URL, the URL goes on that app's clipboard instead, the
// way a program in a terminal copies: OSC 52 written to the asking
// terminal's tty. Rex reports it (terminal.clipboard_written) to the apps
// showing that terminal, so this Mac's clipboard gets it too.
use serde_json::{json, Value};

use crate::rexcli::rex_bin;
use crate::sys::{env_set, run, Error, Opts, Res};

/// Where a client is: remote Some(true) (another machine), Some(false) (this
/// Mac, or no client: a script), None (rex couldn't say); name: the app's
/// device name.
#[derive(Debug, Clone, PartialEq)]
pub struct Client {
    pub remote: Option<bool>,
    pub name: Option<String>,
}

impl Client {
    pub fn here() -> Client {
        Client { remote: Some(false), name: None }
    }
    /// Unknown counts as another machine: nothing opens on this Mac for an
    /// app that may be elsewhere.
    pub fn is_remote(&self) -> bool {
        self.remote != Some(false)
    }
}

pub fn client_of(client: Option<&str>) -> Client {
    let Some(client) = client.filter(|c| !c.is_empty()) else { return Client::here() };
    // Known already (work now asks once and tells the CLIs it runs): no rex call.
    if env_set("REX_MODS_CLIENT_ID").as_deref() == Some(client) {
        match env_set("REX_MODS_CLIENT_REMOTE").as_deref() {
            Some("1") => return Client { remote: Some(true), name: env_set("REX_MODS_CLIENT_DEVICE") },
            Some("0") => return Client { remote: Some(false), name: env_set("REX_MODS_CLIENT_DEVICE") },
            _ => {}
        }
    }
    let r = run(&rex_bin(), &["client", "ls", "--json"], Opts::timeout(4000));
    let list: Option<Vec<Value>> = if r.code == 0 {
        serde_json::from_str::<Value>(&r.stdout).ok().map(|v| v.get("clients").and_then(Value::as_array).cloned().unwrap_or_default())
    } else {
        None
    };
    let c = list.as_ref().and_then(|l| {
        l.iter().find(|x| {
            let id = x.get("client_id").and_then(Value::as_str);
            id == Some(client) || x.get("info").and_then(|i| i.get("label")).and_then(Value::as_str) == Some(client) || id.is_some_and(|i| i.ends_with(client))
        })
    });
    let transport = c.and_then(|c| c.get("principal")).and_then(|p| p.get("transport")).filter(|t| crate::util::truthy(Some(t)));
    match transport {
        None => Client { remote: None, name: None },
        Some(t) => Client {
            remote: Some(t.as_str() != Some("unix")),
            name: c.and_then(|c| c.get("info")).and_then(|i| i.get("label")).and_then(Value::as_str).map(String::from),
        },
    }
}

fn is_url(target: &str) -> bool {
    let b = target.as_bytes();
    if b.is_empty() || !b[0].is_ascii_alphabetic() {
        return false;
    }
    for &c in &b[1..] {
        if c == b':' {
            return true;
        }
        if !(c.is_ascii_alphanumeric() || c == b'+' || c == b'.' || c == b'-') {
            return false;
        }
    }
    false
}

fn name_of(target: &str) -> String {
    if is_url(target) {
        return target.to_string();
    }
    let t = target.trim_end_matches('/');
    t.rsplit('/').next().unwrap_or(t).to_string()
}

/// The asking terminal: { session, block }.
#[derive(Debug, Clone)]
pub struct At {
    pub session: String,
    pub block: String,
}

/// The asking terminal from --session/--block flags, or None.
pub fn at_of(session: Option<&str>, block: Option<&str>) -> Option<At> {
    match (session.filter(|s| !s.is_empty()), block.filter(|b| !b.is_empty())) {
        (Some(s), Some(b)) => Some(At { session: s.into(), block: b.into() }),
        _ => None,
    }
}

/// rex open sends a file to the app through the terminal it runs in
/// (REX_BLOCK); run from a palette action it's in none, and the iPhone
/// can't tell where to download from.
pub fn rex_open(target: &str, client: Option<&str>, at: Option<&At>) -> Res<()> {
    let mut args: Vec<&str> = Vec::new();
    if let Some(c) = client.filter(|c| !c.is_empty()) {
        args.extend(["-C", c]);
    }
    args.extend(["open", target]);
    let mut o = Opts::timeout(12_000);
    if let Some(at) = at {
        o = o.env("REX_BLOCK", &at.block);
        if !at.session.is_empty() {
            o = o.env("REX_SESSION", &at.session);
        }
    }
    let r = run(&rex_bin(), &args, o);
    if r.code != 0 {
        let line = r.first_line();
        let why = if line.is_empty() { "rex open failed".to_string() } else { line };
        return Err(Error::wt(format!("Couldn't open {}: {why}", name_of(target))).detail(json!(why)));
    }
    Ok(())
}

/// Put text on the clipboard of the apps showing a terminal: OSC 52 to the
/// tty of the program in front.
pub fn copy_to_terminal(at: &At, text: &str) -> Res<()> {
    let p = run(&rex_bin(), &["block", "call", "-s", &at.session, "-b", &at.block, "process"], Opts::timeout(5000));
    let pid = serde_json::from_str::<Value>(&p.stdout).ok().and_then(|j| {
        let f = j.get("foreground").and_then(|f| f.get("pid")).filter(|v| !v.is_null()).cloned();
        f.or_else(|| j.get("child").and_then(|c| c.get("pid")).filter(|v| !v.is_null()).cloned())
    });
    let pid = pid.filter(|p| crate::util::truthy(Some(p))).map(|p| crate::util::js_string(&p));
    let tty = match &pid {
        Some(pid) => run("ps", &["-o", "tty=", "-p", pid], Opts::timeout(3000)).stdout.trim().to_string(),
        None => String::new(),
    };
    let ok = tty.len() > 3 && tty.as_bytes()[..3].eq_ignore_ascii_case(b"tty") && tty.bytes().skip(3).all(|b| b.is_ascii_alphanumeric());
    if !ok {
        return Err(Error::wt("Couldn't copy it: no terminal to copy through"));
    }
    let dev = env_set("REX_MODS_DEV").unwrap_or_else(|| "/dev".into());
    let seq = format!("\x1b]52;c;{}\x07", crate::util::base64(text.as_bytes()));
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(crate::config::join(&dev, &tty))
        .and_then(|mut f| f.write_all(seq.as_bytes()))
        .map_err(|e| Error::plain(e.to_string()))
}

/// What a pick says when the link went on the clipboard instead:
/// "Copied link · couldn't open it on Alex’s iPhone".
pub fn copied_words(device: Option<&str>) -> String {
    format!("Copied link · couldn't open it on {}", device.unwrap_or("that device"))
}

/// How a target was opened: "default" (macOS open here), "rex" (rex open)
/// or "copied" (device, why: the refusal).
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    pub how: &'static str,
    pub device: Option<String>,
    pub why: Option<Value>,
}

impl Opened {
    pub fn to_json(&self) -> Value {
        if self.how == "copied" {
            json!({ "how": self.how, "device": self.device, "why": self.why })
        } else {
            json!({ "how": self.how })
        }
    }
}

/// remote: already known (skips the client lookup). at: the asking terminal,
/// where a refused URL is copied.
pub fn open_for(target: &str, client: Option<&str>, remote: Option<Option<bool>>, at: Option<&At>) -> Res<Opened> {
    let c = match remote {
        None => client_of(client),
        Some(r) => Client { remote: r, name: None },
    };
    if c.remote == Some(false) && run("open", &[target], Opts::timeout(8000)).code == 0 {
        return Ok(Opened { how: "default", device: None, why: None });
    }
    match rex_open(target, if c.remote == Some(false) { None } else { client }, at) {
        Ok(()) => Ok(Opened { how: "rex", device: None, why: None }),
        Err(e) => {
            let Some(at) = at else { return Err(e) };
            if c.remote == Some(false) || !is_url(target) {
                return Err(e);
            }
            copy_to_terminal(at, target)?;
            Ok(Opened { how: "copied", device: c.name.clone(), why: e.detail.clone() })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_and_names() {
        assert!(is_url("https://x"));
        assert!(is_url("mailto:a"));
        assert!(!is_url("/tmp/a.md"));
        assert_eq!(name_of("/tmp/a.md"), "a.md");
        assert_eq!(name_of("https://x/y"), "https://x/y");
        assert_eq!(copied_words(Some("Alex’s iPhone")), "Copied link · couldn't open it on Alex’s iPhone");
        assert_eq!(copied_words(None), "Copied link · couldn't open it on that device");
    }
}
