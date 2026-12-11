// Settings, per-repo choices and the cache.
//
//   ~/.config/rex-mods/config.json      settings; else ~/.config/herdr-app/herdr-mods.json (read only)
//   ~/.config/rex-mods/worktree.json    { [repo root]: { env, setup, agent, cmd, seen } }
//   $XDG_CACHE_HOME/rex-mods or ~/Library/Caches/rex-mods   lookups (issues, PRs, CI)
//   $XDG_STATE_HOME/rex-mods or ~/.local/state/rex-mods      tabs.json (quick-links' tab labels)
//
// REX_MODS_HOME, REX_MODS_CACHE, REX_MODS_STATE and HERDR_APP_HOME move them (tests do).
//
// Settings (config.json, as herdr-mods.json):
//   "linear": { "workspace": "acme", "githubOrgs": ["acme"], "projectBranchPrefixes": ["flight/"],
//               "issueStates": ["started", "unstarted", "triage", "backlog"] }   (Linear state types; every open one unless set)
//   "editor": "zed" | "cursor" | "vscode" | … | { "name", "app" } | { "name", "command": [..., "{path}"] }
//   "links": { "owner/repo": [{ "label": "Staging", "url": "https://…/{branch}", "pin": true }] }
use std::path::Path;

use serde_json::{json, Map, Value};

use crate::sys::{env, env_set, now_ms};
use crate::util::encode_uri_component;

pub struct Paths {
    pub config: String,
    pub herdr_config: String,
    pub choices: String,
    pub cache: String,
    pub state: String,
}

fn home() -> String {
    env("HOME").unwrap_or_default()
}

pub fn join(a: &str, b: &str) -> String {
    if a.is_empty() {
        return b.to_string();
    }
    if a.ends_with('/') {
        format!("{a}{b}")
    } else {
        format!("{a}/{b}")
    }
}

pub fn paths() -> Paths {
    let mods = env_set("REX_MODS_HOME").unwrap_or_else(|| join(&join(&home(), ".config"), "rex-mods"));
    let herdr = env_set("HERDR_APP_HOME").unwrap_or_else(|| join(&join(&home(), ".config"), "herdr-app"));
    let cache = env_set("REX_MODS_CACHE").unwrap_or_else(|| match env_set("XDG_CACHE_HOME") {
        Some(x) => join(&x, "rex-mods"),
        None => join(&join(&join(&home(), "Library"), "Caches"), "rex-mods"),
    });
    let state = env_set("REX_MODS_STATE").unwrap_or_else(|| match env_set("XDG_STATE_HOME") {
        Some(x) => join(&x, "rex-mods"),
        None => join(&join(&join(&home(), ".local"), "state"), "rex-mods"),
    });
    Paths { config: join(&mods, "config.json"), herdr_config: join(&herdr, "herdr-mods.json"), choices: join(&mods, "worktree.json"), cache, state }
}

pub fn read_json(file: &str) -> Option<Value> {
    let text = std::fs::read_to_string(file).ok()?;
    serde_json::from_str(&text).ok()
}

/// Written whole to a temp file in the same folder, then renamed: a reader
/// never sees half a file. The temp name is this write's own (pid and a
/// count): threads of one process writing the same file each rename a whole
/// one. compact: no indenting (caches that are read often and never by hand).
pub fn write_json(file: &str, data: &Value, compact: bool) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    if let Some(dir) = Path::new(file).parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = format!("{file}.{}.{}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
    let mut text = if compact { serde_json::to_string(data) } else { serde_json::to_string_pretty(data) }.map_err(std::io::Error::other)?;
    text.push('\n');
    let done = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, file));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// f with <file>.flock held (flock, so threads and processes alike take
/// turns): for a read-merge-write, which two writers at once would otherwise
/// lose one of. Without the lock file (a read-only folder), f runs anyway.
pub fn locked<T>(file: &str, f: impl FnOnce() -> T) -> T {
    use std::os::fd::AsRawFd;
    extern "C" {
        fn flock(fd: i32, op: i32) -> i32;
    }
    const LOCK_EX: i32 = 2;
    if let Some(dir) = Path::new(file).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(format!("{file}.flock"));
    // Released when the file closes (also if f panics).
    let _held = lock.ok().filter(|l| unsafe { flock(l.as_raw_fd(), LOCK_EX) } == 0);
    f()
}

fn strings(v: Option<&Value>) -> Vec<String> {
    let list: Vec<&Value> = match v {
        Some(Value::Array(a)) => a.iter().collect(),
        None | Some(Value::Null) => vec![],
        Some(x) => vec![x],
    };
    list.into_iter().filter_map(|x| x.as_str()).filter(|s| !s.is_empty()).map(String::from).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Editor {
    pub name: String,
    pub cli: Option<String>,
    pub app: Option<String>,
    pub command: Option<Vec<String>>,
}

const EDITORS: [(&str, &str, &str, &str); 9] = [
    ("zed", "Zed", "zed", "Zed"),
    ("cursor", "Cursor", "cursor", "Cursor"),
    ("vscode", "VS Code", "code", "Visual Studio Code"),
    ("code", "VS Code", "code", "Visual Studio Code"),
    ("windsurf", "Windsurf", "windsurf", "Windsurf"),
    ("sublime", "Sublime Text", "subl", "Sublime Text"),
    ("webstorm", "WebStorm", "webstorm", "WebStorm"),
    ("idea", "IntelliJ IDEA", "idea", "IntelliJ IDEA"),
    ("nova", "Nova", "nova", "Nova"),
];

/// A preset editor by its setting name ("vscode"), any case.
pub fn preset(name: &str) -> Option<Editor> {
    let lower = name.to_lowercase();
    EDITORS.iter().find(|e| e.0 == lower).map(|e| Editor { name: e.1.into(), cli: Some(e.2.into()), app: Some(e.3.into()), command: None })
}

/// { name, cli?, app?, command? } for an "editor" setting (default Zed).
pub fn editor_of(e: Option<&Value>) -> Editor {
    match e {
        None => preset("zed").unwrap(),
        Some(Value::String(s)) => preset(s).unwrap_or_else(|| Editor { name: s.clone(), cli: Some(s.clone()), app: Some(s.clone()), command: None }),
        Some(Value::Object(o)) => Editor {
            name: o.get("name").and_then(|v| v.as_str()).unwrap_or("editor").into(),
            cli: o.get("cli").and_then(|v| v.as_str()).map(String::from),
            app: o.get("app").and_then(|v| v.as_str()).map(String::from),
            command: o
                .get("command")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().map(|x| x.as_str().map(String::from).unwrap_or_else(|| crate::util::js_string(x))).collect()),
        },
        Some(Value::Array(_)) => Editor { name: "editor".into(), cli: None, app: None, command: None },
        Some(_) => preset("zed").unwrap(),
    }
}

/// "links" for one owner/repo, {branch} filled in (URL-encoded); bad entries skipped.
pub fn links_for(all: &Value, repo: &str, branch: Option<&str>) -> Vec<Value> {
    let Some(list) = all.get(repo).and_then(Value::as_array) else { return vec![] };
    list.iter()
        .filter_map(|l| {
            let label = l.get("label")?.as_str().filter(|s| !s.is_empty())?;
            let url = l.get("url")?.as_str().filter(|s| !s.is_empty())?;
            if branch.is_none_or(str::is_empty) && url.contains("{branch}") {
                return None;
            }
            let url = url.replace("{branch}", &encode_uri_component(branch.unwrap_or("")));
            Some(json!({ "label": label, "url": url, "pin": l.get("pin") == Some(&Value::Bool(true)) }))
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub workspace: Option<String>,
    pub orgs: Vec<String>,
    pub prefixes: Vec<String>,
    pub issue_states: Vec<String>,
    pub editor: Editor,
    pub links: Value,
    pub source: Option<String>,
}

/// { workspace, orgs (GitHub owners whose repos get Linear lookups; "*" any),
/// prefixes (branch prefixes naming a Linear project), editor, links, source }.
/// Older herdr-mods files: "linear": { "<org>": "<workspace>" }.
pub fn read_settings() -> Settings {
    let p = paths();
    for file in [&p.config, &p.herdr_config] {
        if !Path::new(file).exists() {
            continue;
        }
        let s = read_json(file).unwrap_or(json!({}));
        let empty = Map::new();
        let l = match s.get("linear") {
            Some(Value::Object(o)) => o,
            _ => &empty,
        };
        let mut prefixes = strings(l.get("projectBranchPrefixes"));
        if prefixes.is_empty() {
            prefixes = strings(s.get("linearProjectPrefixes"));
        }
        let mut workspace = l.get("workspace").and_then(Value::as_str).map(String::from);
        let mut orgs = strings(l.get("githubOrgs"));
        if workspace.as_deref().is_none_or(str::is_empty) {
            let old: Vec<(&String, &str)> = l.iter().filter_map(|(k, v)| v.as_str().filter(|s| !s.is_empty()).map(|v| (k, v))).collect();
            if !old.is_empty() {
                // JS objects keep insertion order; this map is sorted, so the
                // first workspace may differ when several are listed.
                workspace = Some(old[0].1.to_string());
                orgs = old.iter().map(|(k, _)| k.to_string()).collect();
            }
        }
        let links = match s.get("links") {
            Some(Value::Object(o)) => Value::Object(o.clone()),
            _ => json!({}),
        };
        let mut issue_states = strings(l.get("issueStates"));
        if issue_states.is_empty() {
            issue_states = vec!["started".into(), "unstarted".into(), "triage".into(), "backlog".into()];
        }
        return Settings {
            workspace,
            orgs,
            prefixes: if prefixes.is_empty() { vec!["flight/".into()] } else { prefixes },
            issue_states,
            editor: editor_of(s.get("editor")),
            links,
            source: Some(file.clone()),
        };
    }
    Settings {
        workspace: None,
        orgs: vec![],
        prefixes: vec!["flight/".into()],
        issue_states: vec!["started".into(), "unstarted".into(), "triage".into(), "backlog".into()],
        editor: editor_of(None),
        links: json!({}),
        source: None,
    }
}

/// Whether a GitHub owner's repos get Linear lookups: listed in githubOrgs (or
/// "*"); with a workspace and no list, every owner.
pub fn linear_for(settings: &Settings, owner: Option<&str>) -> bool {
    settings.workspace.as_deref().is_some_and(|w| !w.is_empty())
        && (settings.orgs.is_empty() || settings.orgs.iter().any(|o| o == "*") || owner.is_some_and(|o| settings.orgs.iter().any(|x| x == o)))
}

/// { env, setup, agent, cmd } and anything else saved for the repo (not seen).
pub fn after_for(root: &str) -> Value {
    let all = read_json(&paths().choices).unwrap_or(json!({}));
    let mut out = json!({ "env": true, "setup": false, "agent": false, "cmd": null });
    if let Some(saved) = all.get(root).and_then(Value::as_object) {
        for (k, v) in saved {
            if k != "seen" && k != "header" {
                out[k] = v.clone();
            }
        }
    }
    out
}

pub fn save_after(root: &str, patch: &Value) -> std::io::Result<()> {
    locked(&paths().choices, || save_after_locked(root, patch))
}

fn save_after_locked(root: &str, patch: &Value) -> std::io::Result<()> {
    let p = paths();
    let mut all = read_json(&p.choices).filter(Value::is_object).unwrap_or(json!({}));
    let mut entry = all.get(root).cloned().filter(Value::is_object).unwrap_or(json!({}));
    // A saved `header` (the removed header line) goes on the next save.
    if let Some(o) = entry.as_object_mut() {
        o.remove("header");
    }
    for src in [after_for(root), patch.clone()] {
        if let Some(o) = src.as_object() {
            for (k, v) in o {
                entry[k] = v.clone();
            }
        }
    }
    all[root] = entry;
    write_json(&p.choices, &all, false)
}

/// Repos wt has worked in, for the palette's picker outside a repo.
pub fn remember_repo(root: &str, at: Option<i64>) {
    locked(&paths().choices, || remember_repo_locked(root, at))
}

fn remember_repo_locked(root: &str, at: Option<i64>) {
    let at = at.unwrap_or_else(now_ms);
    let p = paths();
    let mut all = read_json(&p.choices).filter(Value::is_object).unwrap_or(json!({}));
    if let Some(seen) = all.get(root).and_then(|e| e.get("seen")).and_then(Value::as_f64) {
        if seen != 0.0 && (at as f64) - seen < 60_000.0 {
            return;
        }
    }
    let mut entry = all.get(root).cloned().filter(Value::is_object).unwrap_or(json!({}));
    entry["seen"] = json!(at);
    all[root] = entry;
    let _ = write_json(&p.choices, &all, false); // a read-only home doesn't stop wt
}

pub fn known_repos() -> Vec<String> {
    let all = read_json(&paths().choices).unwrap_or(json!({}));
    let Some(o) = all.as_object() else { return vec![] };
    let mut list: Vec<(&String, f64)> = o
        .iter()
        .filter(|(root, _)| Path::new(&join(root, ".git")).exists())
        .map(|(root, v)| (root, v.get("seen").and_then(Value::as_f64).unwrap_or(0.0)))
        .collect();
    list.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    list.into_iter().map(|(r, _)| r.clone()).collect()
}

pub fn cache_file(name: &str) -> String {
    join(&paths().cache, name)
}

pub fn read_cache(name: &str) -> Option<Value> {
    read_json(&cache_file(name)).filter(|v| !v.is_null())
}

pub fn write_cache(name: &str, data: &Value, compact: bool) -> std::io::Result<()> {
    write_json(&cache_file(name), data, compact)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Tests that change the environment take this lock.
    pub static ENV: Mutex<()> = Mutex::new(());

    pub struct TmpEnv {
        pub dir: String,
        saved: Vec<(String, Option<String>)>,
        _guard: std::sync::MutexGuard<'static, ()>,
    }

    impl TmpEnv {
        /// An isolated env (as the JS tests' isolatedEnv) in a new folder.
        pub fn new() -> TmpEnv {
            let guard = ENV.lock().unwrap_or_else(|e| e.into_inner());
            let base = std::env::temp_dir().canonicalize().unwrap();
            let dir = base.join(format!("rexmods-test-{}-{}", std::process::id(), crate::sys::now_ms() as u64 ^ rand_bits()));
            std::fs::create_dir_all(&dir).unwrap();
            let dir = dir.to_string_lossy().into_owned();
            let mut t = TmpEnv { dir: dir.clone(), saved: vec![], _guard: guard };
            for (k, v) in [
                ("HOME", join(&dir, "home")),
                ("REX_MODS_HOME", join(&dir, "rex-mods")),
                ("REX_MODS_CACHE", join(&dir, "cache")),
                ("REX_MODS_STATE", join(&dir, "state")),
                ("HERDR_APP_HOME", join(&dir, "herdr-app")),
                ("REX_BIN", join(&dir, "bin/rex-absent")),
            ] {
                t.set(k, Some(&v));
            }
            t.set("XDG_CACHE_HOME", None);
            t.set("XDG_STATE_HOME", None);
            t.set("WT_DEADLINE", None);
            t
        }
        pub fn set(&mut self, k: &str, v: Option<&str>) {
            if !self.saved.iter().any(|(s, _)| s == k) {
                self.saved.push((k.to_string(), std::env::var(k).ok()));
            }
            match v {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
        pub fn path(&self, rel: &str) -> String {
            join(&self.dir, rel)
        }
        /// A fake program: a sh script in <dir>/bin/<name>.
        pub fn fake(&self, name: &str, script: &str) -> String {
            use std::os::unix::fs::PermissionsExt;
            let bin = self.path("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let p = join(&bin, name);
            std::fs::write(&p, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        }
        pub fn write(&self, rel: &str, text: &str) {
            let p = self.path(rel);
            std::fs::create_dir_all(Path::new(&p).parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
    }

    fn rand_bits() -> u64 {
        use std::hash::{BuildHasher, Hasher};
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(7);
        h.finish() & 0xffff_ffff
    }

    impl Drop for TmpEnv {
        fn drop(&mut self) {
            for (k, v) in self.saved.drain(..).rev() {
                match v {
                    Some(v) => std::env::set_var(&k, v),
                    None => std::env::remove_var(&k),
                }
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn settings_fall_back_to_herdr_mods_and_rex_mods_wins() {
        let t = TmpEnv::new();
        t.write("herdr-app/herdr-mods.json", r#"{"linear":{"workspace":"w1","githubOrgs":["o"],"projectBranchPrefixes":["flight/","f2/"]}}"#);
        assert_eq!(read_settings().prefixes, vec!["flight/", "f2/"]);
        assert_eq!(read_settings().workspace.as_deref(), Some("w1"));
        t.write("rex-mods/config.json", r#"{"linear":{"workspace":"w2"}}"#);
        assert_eq!(read_settings().workspace.as_deref(), Some("w2"));
        assert_eq!(read_settings().prefixes, vec!["flight/"]);
    }

    #[test]
    fn no_settings_at_all_defaults() {
        let _t = TmpEnv::new();
        let s = read_settings();
        assert_eq!(s.workspace, None);
        assert!(s.orgs.is_empty());
        assert_eq!(s.prefixes, vec!["flight/"]);
        assert_eq!(s.issue_states, vec!["started", "unstarted", "triage", "backlog"]);
        assert_eq!(s.editor, editor_of(Some(&json!("zed"))));
        assert_eq!(s.links, json!({}));
        assert_eq!(s.source, None);
    }

    #[test]
    fn after_creating_choices_default_and_persist_per_repo_root() {
        let t = TmpEnv::new();
        assert_eq!(after_for("/r1"), json!({ "env": true, "setup": false, "agent": false, "cmd": null }));
        save_after("/r1", &json!({ "agent": true, "cmd": "pnpm install" })).unwrap();
        assert_eq!(after_for("/r1"), json!({ "env": true, "setup": false, "agent": true, "cmd": "pnpm install" }));
        assert_eq!(after_for("/r2"), json!({ "env": true, "setup": false, "agent": false, "cmd": null }));
        let raw = read_json(&t.path("rex-mods/worktree.json")).unwrap();
        assert_eq!(raw["/r1"]["agent"], json!(true));
    }

    #[test]
    fn after_creating_choices_a_saved_header_is_ignored_and_dropped_on_the_next_save() {
        let t = TmpEnv::new();
        t.write("rex-mods/worktree.json", r#"{"/r1":{"env":false,"header":true,"seen":1}}"#);
        assert_eq!(after_for("/r1"), json!({ "env": false, "setup": false, "agent": false, "cmd": null }));
        save_after("/r1", &json!({ "agent": true })).unwrap();
        let raw = read_json(&t.path("rex-mods/worktree.json")).unwrap();
        assert!(raw["/r1"].get("header").is_none());
        assert_eq!(raw["/r1"]["seen"], json!(1));
    }

    #[test]
    fn known_repos_remembered_ones_that_still_exist_newest_first() {
        let t = TmpEnv::new();
        let (a, b) = (t.path("a"), t.path("b"));
        std::fs::create_dir_all(join(&a, ".git")).unwrap();
        std::fs::create_dir_all(join(&b, ".git")).unwrap();
        remember_repo(&a, Some(1000));
        remember_repo(&b, Some(2000));
        remember_repo(&t.path("gone"), Some(3000));
        assert_eq!(known_repos(), vec![b, a]);
    }

    #[test]
    fn cache_round_trip() {
        let _t = TmpEnv::new();
        assert_eq!(read_cache("x.json"), None);
        write_cache("x.json", &json!({ "at": 5, "list": [1] }), false).unwrap();
        assert_eq!(read_cache("x.json"), Some(json!({ "at": 5, "list": [1] })));
    }

    #[test]
    fn editor_a_known_name_an_unknown_cli_a_command_zed_by_default() {
        assert_eq!(editor_of(None).name, "Zed");
        assert_eq!(
            editor_of(Some(&json!("vscode"))),
            Editor { name: "VS Code".into(), cli: Some("code".into()), app: Some("Visual Studio Code".into()), command: None }
        );
        assert_eq!(editor_of(Some(&json!("hx"))), Editor { name: "hx".into(), cli: Some("hx".into()), app: Some("hx".into()), command: None });
        assert_eq!(editor_of(Some(&json!({ "name": "Mine", "command": ["ed", "{path}"] }))).command, Some(vec!["ed".to_string(), "{path}".to_string()]));
    }

    #[test]
    fn links_per_owner_repo_branch_filled_in_bad_entries_dropped() {
        let all = json!({ "acme/web": [{ "label": "Stage", "url": "https://s/{branch}", "pin": true }, { "label": "Docs", "url": "https://d" }, { "label": "", "url": "x" }, null] });
        assert_eq!(
            links_for(&all, "acme/web", Some("feat/a b")),
            vec![json!({ "label": "Stage", "url": "https://s/feat%2Fa%20b", "pin": true }), json!({ "label": "Docs", "url": "https://d", "pin": false })]
        );
        assert_eq!(links_for(&all, "acme/web", None).iter().map(|l| l["label"].clone()).collect::<Vec<_>>(), vec![json!("Docs")]);
        assert!(links_for(&all, "acme/api", Some("x")).is_empty());
    }

    #[test]
    fn github_orgs_which_owners_get_linear_old_form() {
        let t = TmpEnv::new();
        t.write("rex-mods/config.json", r#"{"linear":{"workspace":"w","githubOrgs":["acme"]}}"#);
        let s = read_settings();
        assert!(linear_for(&s, Some("acme")));
        assert!(!linear_for(&s, Some("other")));
        t.write("rex-mods/config.json", r#"{"linear":{"acme":"w9"}}"#);
        let s = read_settings();
        assert_eq!((s.workspace.as_deref(), s.orgs.clone()), (Some("w9"), vec!["acme".to_string()]));
        t.write("rex-mods/config.json", r#"{"linear":{"workspace":"w"}}"#);
        assert!(linear_for(&read_settings(), Some("anyone")));
        t.write("rex-mods/config.json", "{}");
        assert!(!linear_for(&read_settings(), Some("acme")));
    }

    #[test]
    fn state_folder_rex_mods_state_else_xdg_else_local_state() {
        let mut t = TmpEnv::new();
        assert_eq!(paths().state, t.path("state"));
        t.set("REX_MODS_STATE", Some(""));
        assert_eq!(paths().state, t.path("home/.local/state/rex-mods"));
    }
}
