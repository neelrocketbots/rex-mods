// work text: the free-text pick. Typed text that matched no category: the
// rows of the answer ⌘E already holds that match it (every panel, none cut
// off), then actions ordered by the text's shape. Pure: nothing is fetched
// and no model is asked here.
use serde_json::{json, Map, Value};

use rexmods::util::{as_arr, js_string, s};

use crate::menu::{file_action, V};
use crate::rows::{self, cut_end, cut_middle, cut_start, len};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Id,
    Path,
    Command,
    Imperative,
    Question,
    Word,
    Phrase,
}

const IMPERATIVE: [&str; 9] = ["open", "run", "show", "go", "start", "split", "switch", "zoom", "focus"];
const QUESTION: [&str; 10] = ["why", "how", "what", "where", "when", "which", "does", "is", "can", "should"];

pub fn is_id(t: &str) -> bool {
    let n = t.strip_prefix('#').unwrap_or(t);
    if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    match t.rsplit_once('-') {
        Some((k, d)) => {
            !d.is_empty()
                && d.chars().all(|c| c.is_ascii_digit())
                && k.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && k.chars().all(|c| c.is_ascii_alphanumeric())
        }
        None => false,
    }
}

/// "src/a.ts:42:7" → ("src/a.ts", Some(42), Some(7)).
pub fn split_line(t: &str) -> (String, Option<i64>, Option<i64>) {
    let parts: Vec<&str> = t.rsplitn(3, ':').collect(); // last first
    let num = |x: &str| x.parse::<i64>().ok().filter(|_| !x.is_empty());
    if parts.len() == 3 {
        if let (Some(c), Some(l)) = (num(parts[0]), num(parts[1])) {
            return (parts[2].to_string(), Some(l), Some(c));
        }
    }
    if parts.len() >= 2 {
        if let Some(l) = num(parts[0]) {
            let rest = t[..t.len() - parts[0].len() - 1].to_string();
            return (rest, Some(l), None);
        }
    }
    (t.to_string(), None, None)
}

fn is_path(t: &str) -> bool {
    if t.chars().any(char::is_whitespace) {
        return false;
    }
    let (p, line, _) = split_line(t);
    if line.is_some() || p.contains('/') {
        return true;
    }
    p.rsplit_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && !ext.is_empty() && ext.len() <= 8 && ext.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// The shapes are checked in this order: ID, path, command, imperative,
/// question, word or slug, phrase. A first word that is both a program and
/// an imperative ("open a pane…") is a command only when what follows reads
/// as arguments (a flag, a path or a file name).
pub fn shape(t: &str, on_path: &dyn Fn(&str) -> bool) -> Shape {
    let t = t.trim();
    if is_id(t) {
        return Shape::Id;
    }
    if is_path(t) {
        return Shape::Path;
    }
    let words: Vec<&str> = t.split_whitespace().collect();
    let first = words.first().map(|w| w.to_lowercase()).unwrap_or_default();
    let ops = t.contains('|') || t.contains("&&") || t.contains('>') || t.contains("$(");
    let verb = IMPERATIVE.contains(&first.as_str());
    let args = words.iter().skip(1).any(|w| w.starts_with('-') || w.contains('/') || w.contains('.'));
    if ops || (on_path(words.first().copied().unwrap_or("")) && (!verb || args)) {
        return Shape::Command;
    }
    if verb {
        return Shape::Imperative;
    }
    if t.ends_with('?') || QUESTION.contains(&first.as_str()) {
        return Shape::Question;
    }
    if words.len() == 1 && t.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '/' | '-')) {
        return Shape::Word;
    }
    Shape::Phrase
}

/// "apple pay button" → "apple-pay-button".
pub fn slug(t: &str) -> String {
    let mut out = String::new();
    for c in t.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').chars().take(40).collect::<String>().trim_end_matches('-').to_string()
}

/// The panels in the order matches come in, and what each is called.
const PANELS: [(&str, &str); 10] = [
    ("pr", "PRs"),
    ("prs", "PRs"),
    ("worktrees", "Worktrees"),
    ("done", "Done"),
    ("issues", "Issues"),
    ("files", "Files"),
    ("docs", "Older docs"),
    ("links", "Links"),
    ("copy", "Copy"),
    ("menu", "the menu"),
];

fn panel_rank(v: &str) -> usize {
    PANELS.iter().position(|p| p.0 == v).unwrap_or(PANELS.len())
}

fn panel_name(v: &str) -> String {
    PANELS.iter().find(|p| p.0 == v).map(|p| p.1.to_string()).unwrap_or_else(|| v.to_string())
}

/// What a row answers to when typed exactly: its title, the number or key
/// that starts it, a file's name with and without its line, a worktree's
/// folder, branch and issue.
fn handles(id: &str, row: &Value) -> Vec<String> {
    let title = js_string(&row["title"]);
    let mut h = vec![title.clone()];
    let first = title.split_whitespace().next().unwrap_or("");
    if is_id(first) {
        h.push(first.to_string());
    }
    if let Some((name, _)) = title.rsplit_once(':').filter(|(_, l)| l.chars().all(|c| c.is_ascii_digit())) {
        h.push(name.to_string());
    }
    if let Some(p) = row["action"].get("path").and_then(Value::as_str) {
        let base = p.rsplit('/').next().unwrap_or(p);
        h.push(base.to_string());
        if let Some((stem, _)) = base.rsplit_once('.') {
            h.push(stem.to_string());
        }
    }
    for n in as_arr(row["action"].get("names").unwrap_or(&Value::Null)) {
        h.push(js_string(n));
    }
    if let Some(c) = row["action"].get("choice").and_then(Value::as_str) {
        h.push(c.to_string());
    }
    if id.starts_with("run:") || id.starts_with("copy:run:") {
        h.push(title);
    }
    h.into_iter().map(|x| x.to_lowercase()).collect()
}

struct Hit {
    class: u8, // 0 a worktree's own name, 1 exact, 2 prefix, 3 the words
    rank: usize,
    order: usize,
    id: String,
    panel: String,
}

fn row_budget(b: rows::Budget, row: &mut Value, id: &str, panel: &str) {
    let _ = id;
    let suffix = format!("in {panel}…");
    let sub = row.get("subtitle").and_then(Value::as_str).unwrap_or("").to_string();
    let joined = if sub.is_empty() {
        suffix
    } else {
        let room = b.subtitle.saturating_sub(len(&suffix) + 3);
        format!("{} · {suffix}", cut_end(&sub, room))
    };
    row["subtitle"] = json!(cut_end(&joined, b.subtitle));
    // A category's detail (✕ 2/14) within this device's budget too.
    if let Some(d) = row.get("detail").and_then(Value::as_str).map(String::from) {
        row["detail"] = json!(rows::token(&d, b));
    }
}

const PER_PANEL: usize = 5;

/// Every row of the answer that the text finds, up to 5 from each panel.
/// Exact ones come first; of the rest only the first `more`, in panel order.
pub fn matches(answer: &Value, text: &str, more: usize) -> Vec<(String, String)> {
    let q = text.trim().to_lowercase();
    let (q_nl, _, _) = split_line(&q);
    let words: Vec<&str> = q.split_whitespace().collect();
    let mut hits: Vec<Hit> = Vec::new();
    let mut seen: std::collections::HashSet<String> = Default::default();
    let Some(views) = answer["views"].as_object() else { return vec![] };
    let mut keys: Vec<&String> = views.keys().collect();
    keys.sort_by_key(|k| panel_rank(k));
    for v in keys {
        for (order, id) in as_arr(&views[v]["rows"]).iter().map(js_string).enumerate() {
            let row = &answer["rows"][&id];
            if row.is_null() || row["action"]["type"] == "back" || !seen.insert(id.clone()) {
                continue;
            }
            let h = handles(&id, row);
            let title = js_string(&row["title"]).to_lowercase();
            let sub = js_string(&row.get("subtitle").cloned().unwrap_or(Value::Null)).to_lowercase();
            let wt = row["action"]["type"] == "wt_open" || id.starts_with("start:") || id.starts_with("project:");
            let exact = h.iter().any(|x| *x == q || *x == q_nl);
            let class = if exact && wt {
                0
            } else if exact {
                1
            } else if !q.is_empty() && h.iter().any(|x| x.starts_with(&q)) {
                2
            } else if !words.is_empty() && words.iter().all(|w| title.contains(w) || sub.contains(w)) {
                3
            } else {
                continue;
            };
            hits.push(Hit { class, rank: panel_rank(v), order, id, panel: panel_name(v) });
        }
    }
    hits.sort_by_key(|h| (h.class, h.rank, h.order));
    let mut out = Vec::new();
    let mut extra = 0;
    let mut per_panel: std::collections::HashMap<String, usize> = Default::default();
    for h in hits {
        let n = per_panel.entry(h.panel.clone()).or_default();
        if *n >= PER_PANEL {
            continue;
        }
        if h.class > 1 {
            if extra >= more {
                continue;
            }
            extra += 1;
        }
        *per_panel.get_mut(&h.panel).unwrap() += 1;
        out.push((h.id, h.panel));
    }
    out
}

/// A worktree row already stands for this name (its folder, branch or issue),
/// or it is this tab's own: its name, branch, folder or issue, or a PR listed.
fn known_worktree(answer: &Value, text: &str) -> bool {
    let q = text.trim().to_lowercase();
    let bare = q.trim_start_matches('#');
    let t = &answer["target"];
    let own = [s(t, "short"), s(t, "branch"), s(t, "path").and_then(|p| p.rsplit('/').next())];
    if own.iter().flatten().any(|n| !n.is_empty() && n.to_lowercase() == q) {
        return true;
    }
    answer["rows"].as_object().is_some_and(|rows| {
        rows.iter().any(|(id, r)| {
            ((r["action"]["type"] == "wt_open" || id.starts_with("start:") || id.starts_with("project:")) && handles(id, r).contains(&q))
                || (id.strip_prefix("issue:").is_some_and(|k| k.to_lowercase() == q) && r["subtitle"] == "this tab")
                || (id.starts_with("pr:") && !bare.is_empty() && id.rsplit('#').next() == Some(bare))
        })
    })
}

pub struct Env<'a> {
    pub on_path: &'a dyn Fn(&str) -> bool,
    /// A file's absolute path from what was typed (None: no such file).
    pub resolve: &'a dyn Fn(&str) -> Option<String>,
    /// claude and codex are on PATH and not switched off.
    pub claude: bool,
    pub codex: bool,
    /// A Linear issue by its ID, asked when no row in hand is that issue
    /// (None: not found, no key, or Linear didn't answer in time).
    pub issue: &'a dyn Fn(&str) -> Option<Value>,
}

fn target_of(answer: &Value) -> Value {
    let t = &answer["target"];
    json!({ "session_id": t["session_id"], "window_id": t["window_id"], "block_id": t["block_id"], "path": t["path"], "branch": t["branch"], "label": t["short"] })
}

pub fn build(answer: &Value, text: &str, from: &str, env: &Env) -> Value {
    let text = text.trim();
    let phone = answer["client"]["remote"] == true;
    let b = rows::budget(phone);
    let short = js_string(&answer["target"]["short"]);
    let repo = &answer["repo"];
    let repo_name = js_string(&repo["name"]);
    let repo_root = s(repo, "root").filter(|r| !r.is_empty());
    let target = target_of(answer);
    let sh = shape(text, env.on_path);
    let mut rows_out: Map<String, Value> = Map::new();
    let mut ids: Vec<String> = Vec::new();

    // Matches first, from the answer in hand.
    {
        // A sentence finds only what it names exactly; a handle, path, word or phrase finds the rest too.
        let more = if matches!(sh, Shape::Id | Shape::Path | Shape::Word | Shape::Phrase) { 5 } else { 0 };
        for (id, panel) in matches(answer, text, more) {
            let mut row = answer["rows"][&id].clone();
            row_budget(b, &mut row, &id, &panel);
            let nid = format!("t:{id}");
            rows_out.insert(nid.clone(), row);
            ids.push(nid);
        }
    }
    let known = known_worktree(answer, text);
    // A typed issue ID that no row stands for (not yours, or done): Linear is asked for it, so the row shows the issue.
    let found: Option<Value> = if sh == Shape::Id && !text.starts_with('#') && !known && {
        let key = format!(":{}", text.to_lowercase());
        !ids.iter().any(|i| i.to_lowercase().ends_with(&key))
    } {
        (env.issue)(&text.to_uppercase())
    } else {
        None
    };
    let mut add = |id: &str, title: &str, sub: &str, detail: &str, icon: &str, action: Value| {
        if rows_out.contains_key(id) {
            return;
        }
        let mut r =
            json!({ "title": cut_end(title, b.title), "subtitle": cut_end(sub, b.subtitle), "detail": rows::token(detail, b), "icon": icon, "action": action });
        if sub.is_empty() {
            r.as_object_mut().unwrap().remove("subtitle");
        }
        rows_out.insert(id.to_string(), r);
        ids.push(id.to_string());
    };
    let new_row = |choice: &str, what: &str| -> Option<(String, String, String, String, String, Value)> {
        let root = repo_root?;
        if choice.is_empty() {
            return None;
        }
        Some((
            "w:new".into(),
            choice.to_string(),
            what.to_string(),
            "new".into(),
            "plus".into(),
            json!({ "type": "wt_create", "mutates": true, "repo_root": root, "choice": choice, "target": target,
                "confirm": { "title": format!("Create worktree {choice}?"), "subtitle": format!("in {repo_name} · a new branch"), "always": true } }),
        ))
    };
    let find = |kind: &str| -> (String, String, String, String, String, Value) {
        let (title, sub) = if kind == "files" {
            (format!("Files in {repo_name}"), if sh == Shape::Path { "paths matching it" } else { "names and text matching it" })
        } else {
            ("Issues and PRs".to_string(), "Linear and GitHub, matching it")
        };
        (
            format!("w:find:{kind}"),
            title,
            sub.into(),
            "find".into(),
            if kind == "files" { "code".into() } else { "tag".into() },
            json!({ "type": "find", "kind": kind, "text": text, "from": "text" }),
        )
    };
    let run_row = || -> (String, String, String, String, String, Value) {
        (
            "w:run".into(),
            text.to_string(),
            format!("a new pane in {short} · you confirm"),
            "run".into(),
            "terminal".into(),
            json!({ "type": "run_text", "mutates": true, "text": text, "target": target,
                "confirm": { "title": cut_end(text, b.title), "subtitle": format!("in a new pane below {short}'s terminal"), "always": true, "long": len(text) > b.title } }),
        )
    };
    let open_id = || -> Option<(String, String, String, String, String, Value)> {
        let n = text.strip_prefix('#').unwrap_or(text);
        let (url, sub, icon) = if n.chars().all(|c| c.is_ascii_digit()) {
            (format!("https://github.com/{}/pull/{n}", s(repo, "slug")?), "on GitHub", "link")
        } else {
            (
                match found.as_ref().and_then(|f| s(f, "url")) {
                    Some(u) => u.to_string(),
                    None => format!("{}/issue/{}", s(repo, "linear")?, text.to_uppercase()),
                },
                "in Linear",
                "tag",
            )
        };
        Some((
            "w:open".into(),
            format!("{} {sub}", if icon == "link" { format!("#{n}") } else { text.to_uppercase() }),
            "opens it in the browser".into(),
            "open".into(),
            icon.into(),
            json!({ "type": "open_url", "url": url, "target": target }),
        ))
    };
    let file_row = || -> Option<(String, String, String, String, String, Value)> {
        let (p, line, col) = split_line(text);
        let abs = (env.resolve)(&p)?;
        let md = abs.ends_with(".md");
        let base = abs.rsplit('/').next().unwrap_or(&abs).to_string();
        let title = match line {
            Some(l) if !md => format!("{base}:{l}"),
            _ => base,
        };
        let folder = abs.rsplit_once('/').map(|x| x.0).unwrap_or("");
        let root = js_string(&answer["target"]["path"]);
        let folder = folder.strip_prefix(&format!("{root}/")).unwrap_or(folder);
        let editor = s(repo, "editor").unwrap_or("editor");
        Some((
            "w:file".into(),
            cut_middle(&title, b.title),
            format!(
                "{} · {}",
                cut_start(folder, b.subtitle.saturating_sub(5 + len(editor))),
                if md { "the reader".to_string() } else { format!("in {editor}") }
            ),
            "open".into(),
            if md { "document".into() } else { "code".into() },
            file_action(&abs, "changed", line, col, &short, phone, &target),
        ))
    };
    let agent = |who: &str, how: &str| -> Option<(String, String, String, String, String, Value)> {
        if !(if who == "claude" { env.claude } else { env.codex }) {
            return None;
        }
        let name = if who == "claude" { "Claude" } else { "Codex" };
        let (title, sub, detail, icon) = if how == "ask" {
            (name.to_string(), "a read-only answer in a pane".to_string(), "ask", "star")
        } else {
            (format!("{name} session"), format!("{who} in a pane in {short}"), "start", "plus")
        };
        let confirm = if how == "ask" { format!("Ask {name} in {short}?") } else { format!("Start {name} in {short}?") };
        Some((
            format!("w:{how}:{who}"),
            title,
            sub.clone(),
            detail.into(),
            icon.into(),
            json!({ "type": format!("{who}_{how}"), "mutates": true, "text": text, "target": target,
            "confirm": { "title": confirm, "subtitle": sub } }),
        ))
    };
    let do_row = || -> Option<(String, String, String, String, String, Value)> {
        if !env.claude {
            return None;
        }
        let n = crate::agents::acting_ids(answer).len();
        Some((
            "w:do".into(),
            "A row or Rex action".into(),
            format!("Claude picks one of {n} actions · you confirm"),
            "do".into(),
            "star".into(),
            json!({ "type": "claude_do", "mutates": true, "text": text, "target": target }),
        ))
    };
    let mut push = |r: Option<(String, String, String, String, String, Value)>| {
        if let Some((id, t, sub, d, icon, a)) = r {
            add(&id, &t, &sub, &d, &icon, a);
        }
    };
    let new_text = |t: &str| if is_id(t) { t.strip_prefix('#').map(String::from).unwrap_or_else(|| t.to_uppercase()) } else { t.to_string() };
    let want_new = !known;
    let issue_new = || {
        if want_new && !text.starts_with('#') && is_id(text) {
            let mut r = new_row(&new_text(text), "a new worktree for the issue")?;
            if let Some(f) = &found {
                r.1 = format!("{} {}", r.1, s(f, "title").unwrap_or(""));
                r.3 = rows::state_word(s(f, "state").unwrap_or(""));
            }
            Some(r)
        } else {
            None
        }
    };
    let slug_new = |t: &str| if want_new { new_row(t, &format!("a new worktree and branch in {repo_name}")) } else { None };
    match sh {
        Shape::Id => {
            push(issue_new());
            push(open_id());
            push(agent("claude", "ask"));
        }
        Shape::Path => {
            push(file_row());
            push(Some(find("files")));
            push(agent("claude", "ask"));
            if !text.contains(':') && text.rsplit('/').next().is_some_and(|l| !l.contains('.')) {
                push(slug_new(text));
            }
        }
        Shape::Command => {
            push(Some(run_row()));
            push(agent("claude", "start"));
            push(agent("claude", "ask"));
        }
        Shape::Imperative => {
            push(do_row());
            push(agent("claude", "start"));
            push(agent("claude", "ask"));
            push(Some(run_row()));
        }
        Shape::Question => {
            push(agent("claude", "ask"));
            push(agent("claude", "start"));
            push(agent("codex", "ask"));
            push(agent("codex", "start"));
            push(do_row());
            push(Some(find("issues")));
        }
        Shape::Word => {
            push(slug_new(text));
            push(Some(find("files")));
            push(Some(find("issues")));
            push(agent("claude", "ask"));
            push(agent("claude", "start"));
        }
        Shape::Phrase => {
            push(agent("claude", "start"));
            push(agent("claude", "ask"));
            push(agent("codex", "ask"));
            push(agent("codex", "start"));
            push(do_row());
            push(slug_new(&slug(text)));
        }
    }
    // The way back is last.
    let back = "w:back";
    rows_out.insert(
        back.into(),
        json!({ "title": cut_middle(&short, b.title), "subtitle": "back · ..", "icon": "terminal", "action": { "type": "back", "view": from } }),
    );
    ids.push(back.into());
    json!({
        "v": V,
        "shape": format!("{sh:?}").to_lowercase(),
        "view": { "title": format!("“{}”", cut_end(text, 30)), "placeholder": "What to do with it", "confirm": "Go", "rows": ids },
        "rows": rows_out,
    })
}

#[cfg(test)]
mod tests;
