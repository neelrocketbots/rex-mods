// Opening a pick: markdown in the default app (macOS open; rex open for a
// client on another machine or when open fails), code in the editor from
// the settings at its line. The "editor" setting is read from
// ~/.config/rex-mods/config.json, else herdr-mods.json, with herdr-mods'
// presets:
//   "editor": "zed" | "cursor" | "vscode" | "windsurf" | "sublime" | "webstorm" | "idea" | "nova"
//   "editor": { "name": "Helix", "command": ["wezterm", "start", "--", "hx", "{path}:{line}"] }
//   "editor": { "name": "BBEdit", "app": "BBEdit" }        (macOS app name, via `open -a`)
// No editor set: the default app for everything.
use serde_json::{json, Value};

use rexmods::config::{paths, preset};
use rexmods::open::{client_of, open_for, At, Client};
use rexmods::rexcli::rex_bin;
use rexmods::sys::{run, Error, Opts, Res};

use crate::paths::basename;

#[derive(Debug, Clone, PartialEq)]
pub struct Editor {
    pub name: String,
    pub cli: Option<String>,
    pub app: Option<String>,
    pub command: Option<Vec<String>>,
}

/// The settings' editor, or None.
pub fn editor_of(settings: &Value) -> Option<Editor> {
    let e = settings.get("editor")?;
    if !rexmods::util::truthy(Some(e)) {
        return None;
    }
    match e {
        Value::String(s) => Some(match preset(s) {
            Some(p) => Editor { name: p.name, cli: p.cli, app: p.app, command: None },
            None => Editor { name: s.clone(), cli: Some(s.clone()), app: Some(s.clone()), command: None },
        }),
        Value::Object(o) => {
            let truthy_str = |k: &str| o.get(k).filter(|v| rexmods::util::truthy(Some(v))).map(rexmods::util::js_string);
            Some(Editor {
                name: o.get("name").filter(|v| !v.is_null()).map(rexmods::util::js_string).unwrap_or_else(|| "editor".into()),
                cli: truthy_str("cli"),
                app: truthy_str("app"),
                command: o.get("command").and_then(Value::as_array).filter(|a| !a.is_empty()).map(|a| a.iter().map(rexmods::util::js_string).collect()),
            })
        }
        _ => None,
    }
}

pub fn read_editor() -> Option<Editor> {
    let p = paths();
    for file in [&p.config, &p.herdr_config] {
        let Ok(text) = std::fs::read_to_string(file) else { continue };
        let Ok(s) = serde_json::from_str::<Value>(&text) else { continue };
        if s.get("editor").is_some_and(|e| rexmods::util::truthy(Some(e))) {
            return editor_of(&s);
        }
    }
    None
}

// How a CLI takes a line: path:line:col, -g path:line:col, or --line N
// path. Others get the path only.
fn at_form(cli: &str) -> Option<&'static str> {
    match basename(cli) {
        "zed" | "subl" => Some("colon"),
        "code" | "cursor" | "windsurf" => Some("goto"),
        "webstorm" | "idea" => Some("flag"),
        _ => None,
    }
}

/// What to try, in order: (cmd, args). A command's {path}, {line} and {col}
/// are filled in; a CLI gets the line its way; the app can't take one.
pub fn editor_argv(ed: &Editor, path: &str, line: Option<u64>, col: Option<u64>) -> Vec<(String, Vec<String>)> {
    if let Some(cmd) = &ed.command {
        let (l, c) = (line.unwrap_or(1).to_string(), col.unwrap_or(1).to_string());
        let fill = |a: &String| a.replace("{path}", path).replace("{line}", &l).replace("{col}", &c);
        return vec![(cmd[0].clone(), cmd[1..].iter().map(fill).collect())];
    }
    let mut tries = Vec::new();
    if let Some(cli) = &ed.cli {
        let at = at_form(cli);
        let pos = match line {
            Some(l) => format!("{path}:{l}{}", col.map(|c| format!(":{c}")).unwrap_or_default()),
            None => path.to_string(),
        };
        match (line, at) {
            (None, _) | (_, None) => tries.push((cli.clone(), vec![path.to_string()])),
            (Some(_), Some("colon")) => tries.push((cli.clone(), vec![pos])),
            (Some(_), Some("goto")) => tries.push((cli.clone(), vec!["-g".into(), pos])),
            (Some(l), _) => tries.push((cli.clone(), vec!["--line".into(), l.to_string(), path.to_string()])),
        }
    }
    if let Some(app) = &ed.app {
        tries.push(("open".into(), vec!["-a".into(), app.clone(), path.to_string()]));
    }
    tries
}

/// Read-only view in a new pane beside the block: less at the line, q
/// closes it. For a client that won't take rex open (iOS without Remote
/// Control). zoom: fill the tab with it, for an app on another device, which
/// keeps showing the pane it had.
fn pane_open(path: &str, line: Option<u64>, session: Option<&str>, block: Option<&str>, zoom: bool) -> Res<()> {
    let mut args: Vec<String> = vec!["split".into()];
    if let Some(s) = session {
        args.extend(["-s".into(), s.into()]);
    }
    if let Some(b) = block {
        args.extend(["-b".into(), b.into()]);
    }
    args.extend(["--split=right", "--json", "--", "less", "-R"].map(String::from));
    if let Some(l) = line {
        args.push(format!("+{l}g"));
    }
    args.push(path.into());
    let r = run(&rex_bin(), &args, Opts::timeout(6000));
    if r.code != 0 {
        let first = r.first_line();
        return Err(Error::wt(format!("Couldn't open {} in a pane: {}", basename(path), if first.is_empty() { "rex split failed" } else { &first })));
    }
    let id = serde_json::from_str::<Value>(&r.stdout).ok().and_then(|v| v.get("block_ids")?.get(0)?.as_str().map(String::from));
    if let (true, Some(id)) = (zoom, id) {
        let mut z: Vec<&str> = vec!["zoom"];
        if let Some(s) = session {
            z.extend(["-s", s]);
        }
        z.extend([id.as_str(), "--on"]);
        run(&rex_bin(), &z, Opts::timeout(5000));
    }
    Ok(())
}

pub struct OpenFile<'a> {
    pub path: &'a str,
    pub line: Option<u64>,
    pub col: Option<u64>,
    pub kind: Option<&'a str>,
    pub client: Option<&'a str>,
    pub session: Option<&'a str>,
    pub block: Option<&'a str>,
}

/// -> { path, how: "editor" | "app" | "default" | "rex" | "pane", editor?, notice?, opened? }
/// A local client gets macOS open: rex open needs Rex.app's Remote Control.
pub fn open_file(o: OpenFile) -> Res<Value> {
    let path = o.path;
    if path.is_empty() {
        return Err(Error::wt("Name a file to open"));
    }
    if !std::path::Path::new(path).exists() {
        return Err(Error::wt(format!("{} was deleted", basename(path))));
    }
    let c = match o.client.filter(|c| !c.is_empty()) {
        Some(cl) => client_of(Some(cl)),
        None => Client::here(),
    };
    let remote = c.is_remote();
    let ed = if o.kind == Some("markdown") || remote { None } else { read_editor() };
    if let Some(ed) = &ed {
        for (cmd, args) in editor_argv(ed, path, o.line, o.col) {
            if run(&cmd, &args, Opts::timeout(8000)).code == 0 {
                let how = if cmd == "open" && ed.command.is_none() { "app" } else { "editor" };
                return Ok(json!({ "path": path, "how": how, "editor": ed.name }));
            }
        }
    }
    let at = match (o.session.filter(|s| !s.is_empty()), o.block.filter(|b| !b.is_empty())) {
        (Some(s), Some(b)) => Some(At { session: s.into(), block: b.into() }),
        _ => None,
    };
    match open_for(path, o.client, Some(Some(remote)), at.as_ref()) {
        Ok(r) => Ok(json!({ "path": path, "how": r.how })),
        Err(e) => {
            let (s, b) = (o.session.filter(|s| !s.is_empty()), o.block.filter(|b| !b.is_empty()));
            if s.is_none() && b.is_none() {
                return Err(e);
            }
            pane_open(path, o.line, s, b, remote)?;
            let device = c.name.clone().unwrap_or_else(|| if remote { "that device".into() } else { "this Mac".into() });
            Ok(json!({ "path": path, "how": "pane", "notice": format!("Opened {} read-only in a pane · q closes it", basename(path)),
                "opened": format!("Couldn't open it on {device}") }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tries(ed: &Editor, path: &str, line: Option<u64>, col: Option<u64>) -> Vec<(String, Vec<String>)> {
        editor_argv(ed, path, line, col)
    }
    fn t(cmd: &str, args: &[&str]) -> (String, Vec<String>) {
        (cmd.into(), args.iter().map(|a| a.to_string()).collect())
    }

    #[test]
    fn editor_of_and_editor_argv_presets_line_forms_commands() {
        assert_eq!(editor_of(&json!({})), None);
        let zed = editor_of(&json!({ "editor": "zed" })).unwrap();
        assert_eq!(zed, Editor { name: "Zed".into(), cli: Some("zed".into()), app: Some("Zed".into()), command: None });
        assert_eq!(tries(&zed, "/p/a.js", Some(12), Some(3)), vec![t("zed", &["/p/a.js:12:3"]), t("open", &["-a", "Zed", "/p/a.js"])]);
        assert_eq!(tries(&editor_of(&json!({ "editor": "vscode" })).unwrap(), "/p/a.js", Some(12), None)[0], t("code", &["-g", "/p/a.js:12"]));
        assert_eq!(tries(&editor_of(&json!({ "editor": "idea" })).unwrap(), "/p/a.js", Some(12), None)[0], t("idea", &["--line", "12", "/p/a.js"]));
        assert_eq!(tries(&zed, "/p/a.js", None, None)[0], t("zed", &["/p/a.js"]));
        let hx = editor_of(&json!({ "editor": { "name": "Hx", "command": ["hx", "{path}:{line}"] } })).unwrap();
        assert_eq!(tries(&hx, "/p/a.js", Some(4), None), vec![t("hx", &["/p/a.js:4"])]);
    }
}
