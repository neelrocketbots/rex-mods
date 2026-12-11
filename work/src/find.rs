// work find: the free-text pick's Find rows. Files: names and text in this
// worktree (rg when it's a program on PATH, else git), bounded to 200 rows
// and 2 s a search. Issues and PRs: gh search prs and your Linear issues,
// 20 each. The rows follow the grammar (rows.rs) like Files… and PRs….
use serde_json::{json, Map, Value};

use rexmods::sys::{run, Opts};
use rexmods::util::{as_arr, js_string, s};

use crate::menu::{file_action, V};
use crate::rows::{self, cut_end, cut_middle, cut_start, display_names};

pub const MAX_FILES: usize = 200;
pub const MAX_ISSUES: usize = 20;
const SEARCH_MS: u64 = 2000;

fn on_path_file(name: &str) -> Option<String> {
    let path = std::env::var("PATH").unwrap_or_default();
    path.split(':').filter(|d| !d.is_empty()).map(|d| format!("{d}/{name}")).find(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file()))
}

/// (names matching, files whose text matches), relative paths, each bounded.
pub fn search_files(dir: &str, text: &str) -> (Vec<String>, Vec<String>) {
    let q = text.trim().to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    let (list, grep) = match on_path_file("rg") {
        Some(rg) => (run(&rg, &["--files", "--hidden", "-g", "!.git"], Opts::timeout(SEARCH_MS).cwd(dir)), Some(rg)),
        None => (run("git", &["ls-files", "-co", "--exclude-standard"], Opts::timeout(SEARCH_MS).cwd(dir)), None),
    };
    let mut names: Vec<String> =
        list.stdout.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty() && words.iter().all(|w| l.to_lowercase().contains(w))).collect();
    names.sort_by_key(|n| (!n.rsplit('/').next().unwrap_or(n).to_lowercase().contains(&q), n.len()));
    names.truncate(MAX_FILES / 2);
    let content = if text.trim().len() < 2 {
        String::new()
    } else if let Some(rg) = grep {
        run(&rg, &["-l", "-F", "-i", "--hidden", "-g", "!.git", "--", text.trim()], Opts::timeout(SEARCH_MS).cwd(dir)).stdout
    } else {
        run("git", &["grep", "-l", "-i", "-F", "-e", text.trim()], Opts::timeout(SEARCH_MS).cwd(dir)).stdout
    };
    let mut texts: Vec<String> = content.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty() && !names.contains(l)).collect();
    texts.sort();
    texts.truncate(MAX_FILES - names.len());
    (names, texts)
}

pub fn files_view(req: &Value, names: &[String], texts: &[String]) -> Value {
    let phone = req["client"]["remote"] == true;
    let b = rows::budget(phone);
    let short = js_string(&req["target"]["short"]);
    let dir = js_string(&req["target"]["path"]);
    let target = json!({ "session_id": req["target"]["session_id"], "window_id": req["target"]["window_id"], "block_id": req["target"]["block_id"],
        "path": req["target"]["path"], "branch": req["target"]["branch"], "label": short });
    let all: Vec<String> = names.iter().chain(texts).cloned().collect();
    let shown = display_names(&all);
    let mut rows_out = Map::new();
    let mut ids = Vec::new();
    for (i, rel) in all.iter().enumerate() {
        let abs = format!("{dir}/{rel}");
        let (name, folder) = shown[i].clone();
        let id = format!("f:{abs}");
        let sub = if folder.is_empty() { rel.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default() } else { folder };
        let mut r = json!({ "title": cut_middle(&name, b.title), "icon": if abs.ends_with(".md") { "document" } else { "code" },
            "action": file_action(&abs, "changed", None, None, &short, phone, &target) });
        if !sub.is_empty() {
            r["subtitle"] = json!(cut_start(&sub, b.subtitle));
        }
        if i >= names.len() {
            r["detail"] = json!("text");
        }
        rows_out.insert(id.clone(), r);
        ids.push(id);
    }
    finish(req, "Files", ids, rows_out)
}

fn finish(req: &Value, what: &str, mut ids: Vec<String>, mut rows_out: Map<String, Value>) -> Value {
    let b = rows::budget(req["client"]["remote"] == true);
    let short = js_string(&req["target"]["short"]);
    if ids.is_empty() {
        let id = "f:none".to_string();
        rows_out.insert(id.clone(), json!({ "title": cut_end(&format!("No {} match", what.to_lowercase()), b.title), "subtitle": cut_end(&format!("for “{}”", s(req, "text").unwrap_or("")), b.subtitle), "icon": "clock",
            "action": { "type": "back", "view": req["from"] } }));
        ids.push(id);
    }
    let back = "f:back".to_string();
    rows_out.insert(
        back.clone(),
        json!({ "title": cut_middle(&short, b.title), "subtitle": "back · ..", "icon": "terminal", "action": { "type": "back", "view": req["from"] } }),
    );
    ids.push(back);
    json!({ "v": V, "view": { "title": format!("{what} · “{}”", cut_end(s(req, "text").unwrap_or(""), 24)), "placeholder": "Filter", "confirm": "Open", "rows": ids }, "rows": rows_out })
}

/// Open and merged PRs matching the text (gh search), then your Linear issues
/// that match it.
pub fn issues_view(req: &Value) -> Value {
    let phone = req["client"]["remote"] == true;
    let b = rows::budget(phone);
    let text = s(req, "text").unwrap_or("").trim().to_string();
    let slug = s(&req["repo"], "slug").unwrap_or("").to_string();
    let dir = js_string(&req["target"]["path"]);
    let target = json!({ "session_id": req["target"]["session_id"], "window_id": req["target"]["window_id"], "block_id": req["target"]["block_id"],
        "path": req["target"]["path"], "branch": req["target"]["branch"], "label": req["target"]["short"] });
    let mut rows_out = Map::new();
    let mut ids = Vec::new();
    let mut args = vec!["search".to_string(), "prs".into(), "--limit".into(), MAX_ISSUES.to_string(), "--json".into(), "number,title,author,url,state".into()];
    if !slug.is_empty() {
        args.extend(["--repo".into(), slug.clone()]);
    }
    args.extend(["--".into(), text.clone()]);
    let r = run("gh", &args, Opts::timeout(8000).cwd(&dir));
    if r.code == 0 {
        if let Ok(list) = serde_json::from_str::<Value>(&r.stdout) {
            for p in as_arr(&list).iter().take(MAX_ISSUES) {
                let n = js_string(&p["number"]);
                let Some(url) = s(p, "url") else { continue };
                let id = format!("f:pr:{n}");
                let who = p.get("author").and_then(|a| s(a, "login")).or_else(|| s(p, "author")).unwrap_or("");
                rows_out.insert(id.clone(), json!({ "title": cut_end(&format!("#{n} {}", s(p, "title").unwrap_or("")), b.title), "subtitle": cut_end(who, b.subtitle),
                    "detail": rows::token(s(p, "state").unwrap_or("").to_lowercase().as_str(), b), "icon": "link", "action": { "type": "open_url", "url": url, "target": target } }));
                ids.push(id);
            }
        }
    }
    let words: Vec<String> = text.to_lowercase().split_whitespace().map(String::from).collect();
    if let Ok(mine) = rexmods::linear::my_issues(&["unstarted".to_string(), "started".to_string()]) {
        for it in mine
            .iter()
            .filter(|it| {
                let hay = format!("{} {}", js_string(&it["id"]), js_string(&it["title"])).to_lowercase();
                words.iter().all(|w| hay.contains(w))
            })
            .take(MAX_ISSUES)
        {
            let key = js_string(&it["id"]);
            let Some(url) = s(it, "url") else { continue };
            let id = format!("f:issue:{key}");
            rows_out.insert(id.clone(), json!({ "title": cut_end(&format!("{key} {}", s(it, "title").unwrap_or("")), b.title), "subtitle": "Linear",
                "detail": rows::token(&rows::state_word(s(it, "state").unwrap_or("")), b), "icon": "tag", "action": { "type": "open_url", "url": url, "target": target } }));
            ids.push(id);
        }
    }
    finish(req, "Issues and PRs", ids, rows_out)
}

pub fn find(req: &Value) -> Value {
    match s(req, "kind") {
        Some("files") => {
            let dir = js_string(&req["target"]["path"]);
            let (n, t) = search_files(&dir, s(req, "text").unwrap_or(""));
            files_view(req, &n, &t)
        }
        _ => issues_view(req),
    }
}
