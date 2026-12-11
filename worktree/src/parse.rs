// Pure parsers and rules for wt (no I/O). Ported from herdr-mods
// issue-worktree so worktrees made by either tool follow the same rules.
use std::collections::{HashMap, HashSet};

use serde_json::{json, Map, Value};

use rexmods::done::{issue_done_words, pr_done};
use rexmods::names::{linear_id, FILLER};
use rexmods::util::{js_string, parse_iso_ms, s, truthy};

/// A file in `git status`: its path and one letter, A M D R C U (conflict)
/// or ? (untracked); the staged change wins over the unstaged one.
#[derive(Debug, Clone, PartialEq)]
pub struct FileState {
    pub path: String,
    pub kind: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub head: Option<String>,
    pub upstream: Option<String>,
    pub ahead: Option<i64>,
    pub behind: Option<i64>,
    pub files: Vec<FileState>,
}

/// `git status --porcelain=v2 --branch`.
pub fn parse_status(text: &str) -> Status {
    let mut out = Status::default();
    for line in text.split('\n') {
        if line.is_empty() {
            continue;
        }
        if let Some(h) = line.strip_prefix("# branch.oid ") {
            out.head = Some(h.to_string());
        } else if let Some(u) = line.strip_prefix("# branch.upstream ") {
            out.upstream = Some(u.to_string());
        } else if let Some(ab) = line.strip_prefix("# branch.ab ") {
            // /\+(\d+) -(\d+)/
            if let Some((a, b)) = plus_minus(ab) {
                out.ahead = Some(a);
                out.behind = Some(b);
            }
        } else if line.starts_with('?') {
            out.files.push(FileState { path: line.get(2..).unwrap_or("").to_string(), kind: "?".into() });
        } else if matches!(line.as_bytes()[0], b'1' | b'2' | b'u') {
            let t = line.as_bytes()[0];
            let xy: Vec<char> = line.chars().skip(2).take(2).collect();
            let parts: Vec<&str> = line.split(' ').collect();
            // 1: 8 fields before the path; 2: 9 (score), then "path\torig"; u: 10.
            let skip = match t {
                b'1' => 8,
                b'2' => 9,
                _ => 10,
            };
            let joined = parts.get(skip..).map(|p| p.join(" ")).unwrap_or_default();
            let path = joined.split('\t').next().unwrap_or("").to_string();
            let kind = if t == b'u' {
                "U".to_string()
            } else {
                let x = xy.first().copied().unwrap_or('.');
                let y = xy.get(1).copied().unwrap_or('.');
                (if x != '.' { x } else { y }).to_string()
            };
            out.files.push(FileState { path, kind: if kind == "T" { "M".into() } else { kind } });
        }
    }
    out
}

fn plus_minus(s: &str) -> Option<(i64, i64)> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'+' {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && b.get(j) == Some(&b' ') && b.get(j + 1) == Some(&b'-') {
                let mut k = j + 2;
                while k < b.len() && b[k].is_ascii_digit() {
                    k += 1;
                }
                if k > j + 2 {
                    return Some((s[i + 1..j].parse().ok()?, s[j + 2..k].parse().ok()?));
                }
            }
        }
        i += 1;
    }
    None
}

/// `git diff --numstat` -> path -> (added, removed); binary files 0/0. A
/// rename's "a => b" (or "dir/{a => b}") is keyed by the new path.
#[cfg_attr(not(test), allow(dead_code))] // only its tests use it now, as in JS
pub fn parse_numstat(text: &str) -> HashMap<String, (i64, i64)> {
    let mut out = HashMap::new();
    for line in text.split('\n') {
        let mut it = line.splitn(3, '\t');
        let (Some(a), Some(r), Some(path)) = (it.next(), it.next(), it.next()) else { continue };
        let numish = |x: &str| x == "-" || (!x.is_empty() && x.bytes().all(|c| c.is_ascii_digit()));
        if !numish(a) || !numish(r) || path.is_empty() {
            continue;
        }
        let mut path = path.to_string();
        if path.contains(" => ") {
            // {old => new}: the first brace pair without braces inside.
            if let Some(open) = brace_rename(&path) {
                path = open;
            }
            if let Some(i) = path.rfind(" => ") {
                path = path[i + 4..].to_string();
            }
            while path.contains("//") {
                path = path.replace("//", "/");
            }
        }
        let n = |x: &str| if x == "-" { 0 } else { x.parse().unwrap_or(0) };
        out.insert(path, (n(a), n(r)));
    }
    out
}

#[cfg_attr(not(test), allow(dead_code))]
fn brace_rename(p: &str) -> Option<String> {
    let mut from = 0;
    while let Some(o) = p[from..].find('{') {
        let o = from + o;
        let rest = &p[o + 1..];
        let close = rest.find(['{', '}'])?;
        if rest.as_bytes()[close] == b'{' {
            from = o + 1;
            continue;
        }
        let inner = &rest[..close];
        if let Some(i) = inner.find(" => ") {
            let new = &inner[i + 4..];
            return Some(format!("{}{}{}", &p[..o], new, &rest[close + 1..]));
        }
        from = o + 1;
    }
    None
}

/// Every word of the query is in one of the fields, any case.
pub fn matches(query: &str, fields: &[Option<&str>]) -> bool {
    let q = query.to_lowercase();
    let words: Vec<&str> = q.split(rexmods::util::is_js_space).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return true;
    }
    let text = fields.iter().flatten().filter(|f| !f.is_empty()).copied().collect::<Vec<_>>().join("\n").to_lowercase();
    words.iter().all(|w| text.contains(w))
}

/// A Linear project name as its slug words: "Checkout redesign: cart & payment"
/// -> "checkout-redesign-cart-payment" (filler words dropped).
pub fn slug_words(s: &str) -> String {
    s.to_lowercase()
        .replace('&', " and ")
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .filter(|w| !w.is_empty() && !FILLER.contains(w))
        .collect::<Vec<_>>()
        .join("-")
}

/// The remote branch named after a Linear project (`origin/flight/<slug>`),
/// from branches (origin/... names) and the branch prefixes; None if none.
pub fn project_branch<S: AsRef<str>>(project: &str, branches: &[String], prefixes: &[S], remote: &str) -> Option<String> {
    let want = slug_words(project);
    if want.is_empty() {
        return None;
    }
    for p in prefixes {
        let start = format!("{remote}/{}", p.as_ref());
        if let Some(hit) = branches.iter().find(|b| b.starts_with(&start) && slug_words(&b[start.len()..]) == want) {
            return Some(hit.clone());
        }
    }
    None
}

// One part of a name, safe as both a folder and a branch name part.
fn segment(p: &str) -> bool {
    let b = p.as_bytes();
    !b.is_empty() && b[0].is_ascii_alphanumeric() && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

/// "hotfix/REEF-140" -> (branch "hotfix/REEF-140", folder "REEF-140"); None when invalid.
pub fn parse_name(id: &str) -> Option<(String, String)> {
    if id.is_empty() || id.contains("..") || !id.split('/').all(|p| segment(p) && !p.ends_with(".lock")) {
        return None;
    }
    Some((id.to_string(), id.rsplit('/').next().unwrap_or(id).to_string()))
}

/// A worktree's label: its folder under .worktrees/ (MOSS-504/web), else the folder's name.
pub fn folder_label(path: &str, root: &str) -> String {
    let under = format!("{root}/.worktrees/");
    match path.strip_prefix(&under) {
        Some(rest) => rest.to_string(),
        None => path.rsplit('/').next().unwrap_or(path).to_string(),
    }
}

/// A worktree other than the main checkout.
#[derive(Debug, Clone, PartialEq)]
pub struct Wt {
    pub path: String,
    pub branch: Option<String>,
    pub locked: Option<String>,
    pub at: i64,
    pub label: String,
}

impl Wt {
    pub fn new(path: &str, branch: Option<&str>, label: &str) -> Wt {
        Wt { path: path.into(), branch: branch.map(String::from), locked: None, at: 0, label: label.into() }
    }
}

/// `git worktree list --porcelain` (+ "branch\tunix-time" lines from
/// for-each-ref) -> the worktrees other than the main checkout, most recently
/// committed first (label left empty).
pub fn parse_worktree_list(text: &str, ref_times: &str) -> Vec<Wt> {
    let mut when: HashMap<&str, i64> = HashMap::new();
    for l in rexmods::util::js_trim(ref_times).split('\n').filter(|l| !l.is_empty()) {
        let mut p = l.split('\t');
        let b = p.next().unwrap_or("");
        let at = p.next().and_then(|x| x.trim().parse::<f64>().ok()).filter(|x| !x.is_nan()).unwrap_or(0.0) as i64;
        when.insert(b, at);
    }
    let mut out = Vec::new();
    let text = rexmods::util::js_trim(text);
    let blocks = split_blank_lines(text);
    for (i, block) in blocks.iter().enumerate() {
        let lines: Vec<&str> = block.split('\n').collect();
        let path = lines.iter().find_map(|l| l.strip_prefix("worktree "));
        let Some(path) = path else { continue };
        if i == 0 || lines.iter().any(|l| *l == "bare" || l.starts_with("prunable")) {
            continue;
        }
        let branch = lines.iter().find_map(|l| l.strip_prefix("branch ")).map(|b| b.strip_prefix("refs/heads/").unwrap_or(b).to_string());
        let locked = lines.iter().find(|l| **l == "locked" || l.starts_with("locked ")).map(|l| l.get(7..).unwrap_or("").to_string());
        let at = branch.as_deref().and_then(|b| when.get(b).copied()).unwrap_or(0);
        out.push(Wt { path: path.to_string(), branch, locked, at, label: String::new() });
    }
    out.sort_by_key(|w| std::cmp::Reverse(w.at));
    out
}

fn split_blank_lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let mut blank = false;
    for line in text.split('\n') {
        if line.is_empty() {
            blank = true;
            continue;
        }
        if blank && !cur.is_empty() {
            out.push(cur.join("\n"));
            cur.clear();
        }
        blank = false;
        cur.push(line);
    }
    out.push(cur.join("\n"));
    out
}

/// What typed text means: "#12" or "12" a PR, "MOSS-438" (uppercase) an
/// issue, anything else a branch name.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Pr(i64),
    Issue(String),
    Branch(String),
}

pub fn classify(text: &str) -> Kind {
    let t = rexmods::util::js_trim(text);
    let digits = t.strip_prefix('#').unwrap_or(t);
    if !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit()) {
        return Kind::Pr(digits.parse().unwrap_or(i64::MAX));
    }
    if is_issue_id(t) {
        return Kind::Issue(t.to_string());
    }
    Kind::Branch(t.to_string())
}

/// /^[A-Z][A-Z0-9]{0,9}-\d{1,6}$/
pub fn is_issue_id(t: &str) -> bool {
    let Some((team, n)) = t.split_once('-') else { return false };
    let tb = team.as_bytes();
    !tb.is_empty()
        && tb.len() <= 10
        && tb[0].is_ascii_uppercase()
        && tb.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && !n.is_empty()
        && n.len() <= 6
        && n.bytes().all(|c| c.is_ascii_digit())
}

pub const AGENT: &str = "claude";

/// The argv a new worktree's terminal runs: setup, the agent, both, or nothing.
pub fn start_command(setup: Option<&str>, agent: bool) -> Option<Vec<String>> {
    let setup = setup.filter(|s| !s.is_empty());
    match (setup, agent) {
        (Some(s), true) => Some(vec!["sh".into(), "-c".into(), format!("{s} && exec {AGENT}")]),
        (Some(s), false) => Some(vec!["sh".into(), "-c".into(), s.into()]),
        (None, true) => Some(vec![AGENT.into()]),
        (None, false) => None,
    }
}

pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// A start command wrapped so the tab keeps a login shell once it ends (or
/// fails): sh -c '<cmd>; exec "${SHELL:-/bin/zsh}" -l'. None stays None.
pub fn wrap_for_tab(argv: Option<&[String]>) -> Option<Vec<String>> {
    let argv = argv.filter(|a| !a.is_empty())?;
    let cmd = if argv.len() == 3 && argv[0] == "sh" && argv[1] == "-c" {
        drop_last_exec(&argv[2])
    } else {
        argv.iter().map(|a| sh_quote(a)).collect::<Vec<_>>().join(" ")
    };
    Some(vec!["sh".into(), "-c".into(), format!("{cmd}; exec \"${{SHELL:-/bin/zsh}}\" -l")])
}

// cmd.replace(/(^|&& |; )exec (\S+)$/, "$1$2")
fn drop_last_exec(cmd: &str) -> String {
    let word_start = cmd.rfind(rexmods::util::is_js_space).map(|i| i + cmd[i..].chars().next().unwrap().len_utf8()).unwrap_or(0);
    if word_start == cmd.len() {
        return cmd.to_string();
    }
    let before = &cmd[..word_start];
    let Some(lead) = before.strip_suffix("exec ") else { return cmd.to_string() };
    if lead.is_empty() || lead.ends_with("&& ") || lead.ends_with("; ") {
        format!("{lead}{}", &cmd[word_start..])
    } else {
        cmd.to_string()
    }
}

// ---- Palette rows --------------------------------------------------------------

/// A PR as a short badge: "#1221 ✓", "#1221 ✕ 2/5", "#1221 ◌", "#9 merged",
/// "#8 draft" (number: false: "✓", "merged", "draft"). pr: { number, state:
/// open|draft|merged|closed, ci: { state, failed, total } | null }.
pub fn pr_badge(pr: Option<&Value>, number: bool) -> String {
    let Some(pr) = pr.filter(|p| truthy(Some(p))) else { return String::new() };
    let no = if number { format!("#{}", js_string(pr.get("number").unwrap_or(&Value::Null))) } else { String::new() };
    let state = s(pr, "state").unwrap_or("");
    if state == "merged" || state == "closed" {
        return [no.as_str(), state].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" ");
    }
    let ci = match pr.get("ci").filter(|c| truthy(Some(c))) {
        None => String::new(),
        Some(c) => match s(c, "state") {
            Some("failing") => format!("✕ {}/{}", js_string(c.get("failed").unwrap_or(&Value::Null)), js_string(c.get("total").unwrap_or(&Value::Null))),
            Some("passing") => "✓".into(),
            Some("pending") => "◌".into(),
            _ => String::new(),
        },
    };
    [no, if state == "draft" { "draft".into() } else { String::new() }, ci].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ")
}

#[derive(Default)]
pub struct DetailOpts<'a> {
    pub here: bool,
    pub tab: bool,
    pub status: Option<String>,
    pub pr: Option<&'a Value>,
    pub dirty: Option<i64>,
    pub pending: bool,
    pub end: Option<String>,
    pub compact: bool,
}

/// A worktree row's detail: "here · In Review · #1221 ✓ · ±3", each part only
/// when known; pending: "…" at the end. end: "done", "merged into main",
/// "no commits"; "clean up" once nothing is left uncommitted.
pub fn worktree_detail(o: DetailOpts) -> String {
    let clean = if o.dirty == Some(0) { "clean up" } else { "" };
    let ended = match o.end.as_deref() {
        Some("done") => clean.to_string(),
        Some(e) if !e.is_empty() && e != "no commits" => [e, clean].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" · "),
        Some(e) => e.to_string(),
        None => String::new(),
    };
    let parts = [
        if o.here {
            "here".to_string()
        } else if o.tab {
            "tab".into()
        } else {
            String::new()
        },
        o.status.unwrap_or_default(),
        pr_badge(o.pr, !o.compact),
        ended,
        match o.dirty {
            Some(n) if n != 0 => format!("±{n}"),
            _ => String::new(),
        },
        if o.pending { "…".into() } else { String::new() },
    ];
    parts.into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn is_inside(dir: Option<&str>, path: &str) -> bool {
    dir.is_some_and(|d| !d.is_empty() && (d == path || d.starts_with(&format!("{path}/"))))
}

/// JS Math.round.
pub fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// "5m", "3h", "2d": how long ago an ISO time was.
pub fn age_words(iso: Option<&str>, now: i64) -> String {
    let Some(t) = iso.and_then(parse_iso_ms) else { return String::new() };
    let m = js_round((now - t) as f64 / 60_000.0).max(0.0);
    if m < 60.0 {
        format!("{m}m")
    } else if m < 1440.0 {
        format!("{}h", js_round(m / 60.0))
    } else {
        format!("{}d", js_round(m / 1440.0))
    }
}

// Branches PRs merge into, not PR heads.
const BASE_HEADS: [&str; 6] = ["main", "master", "dev", "develop", "staging", "production"];

// /^app\/|\[bot\]$|^dependabot|^github-actions|^socket-/i
fn is_bot_name(a: &str) -> bool {
    let l = a.to_lowercase();
    l.starts_with("app/") || l.ends_with("[bot]") || l.starts_with("dependabot") || l.starts_with("github-actions") || l.starts_with("socket-")
}

/// The Pull requests source: yours and the ones asking for your review, no
/// bots, no PRs from a base branch; newest first.
pub fn prs_to_show(list: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = list
        .iter()
        .filter(|p| {
            (truthy(p.get("mine")) || truthy(p.get("review")))
                && !truthy(p.get("bot"))
                && !is_bot_name(s(p, "author").unwrap_or(""))
                && !s(p, "headRefName").is_some_and(|h| BASE_HEADS.contains(&h))
        })
        .cloned()
        .collect();
    let at = |p: &Value| s(p, "createdAt").and_then(parse_iso_ms).unwrap_or(0);
    out.sort_by_key(|p| std::cmp::Reverse(at(p)));
    out
}

/// A PR row's detail: "review · @dana-p · 2d · draft" (asking for your
/// review), "3h · draft" (yours). compact: no author.
pub fn pr_detail(p: &Value, now: i64, compact: bool) -> String {
    let asked = truthy(p.get("review")) && !truthy(p.get("mine"));
    let author = s(p, "author").filter(|a| !a.is_empty());
    [
        if asked { "review".to_string() } else { String::new() },
        match author {
            Some(a) if asked && !compact => format!("@{a}"),
            _ => String::new(),
        },
        age_words(s(p, "createdAt"), now),
        if truthy(p.get("isDraft")) { "draft".into() } else { String::new() },
    ]
    .into_iter()
    .filter(|x| !x.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

pub struct Main {
    pub path: String,
    pub name: String,
    pub branch: Option<String>,
}

pub struct PaletteIn<'a> {
    pub worktrees: &'a [Wt],
    pub main: Option<&'a Main>,
    pub issues: &'a [Value],
    pub prs: &'a [Value],
    pub text: &'a str,
    pub cwd: Option<&'a str>,
    pub pr_state: &'a Map<String, Value>,
    pub linear_status: &'a Map<String, Value>,
    pub dirty: &'a Map<String, Value>,
    pub ends: &'a Map<String, Value>,
    pub state_known: bool,
    pub linear: bool,
    pub now: i64,
    pub compact: bool,
}

pub struct Palette {
    pub items: Vec<Value>,
    pub counts: Value,
}

fn join_dot(parts: &[String]) -> String {
    parts.iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(" · ")
}

fn dirty_of(dirty: &Map<String, Value>, path: &str) -> Option<i64> {
    dirty.get(path).and_then(|v| v.as_f64()).map(|f| f as i64)
}

/// The palette's rows, in order: worktrees (with their Linear issue and PR
/// merged in; finished ones last), the main checkout, then the Linear issues
/// and PRs that have no worktree, then the typed text as a new branch.
/// compact: for another device (the phone), whose narrow palette cuts a
/// detail at its start.
pub fn palette_items(a: PaletteIn) -> Palette {
    let q = rexmods::util::js_trim(a.text);
    let mut issue_by: HashMap<&str, &Value> = HashMap::new();
    for i in a.issues {
        if let Some(id) = s(i, "id") {
            issue_by.insert(id, i);
        }
    }
    let mut pr_by: HashMap<&str, &Value> = HashMap::new();
    for x in a.prs {
        if let Some(h) = s(x, "headRefName") {
            pr_by.insert(h, x);
        }
    }
    let mut taken_issues: HashSet<String> = HashSet::new();
    let mut taken_prs: HashSet<String> = HashSet::new();
    // The deepest worktree (or the main checkout) holding cwd is "here".
    let mut cands: Vec<&str> = a.worktrees.iter().map(|w| w.path.as_str()).chain(a.main.map(|m| m.path.as_str())).filter(|p| is_inside(a.cwd, p)).collect();
    cands.sort_by_key(|p| std::cmp::Reverse(p.len()));
    let here = cands.first().copied();
    let mut rows: Vec<Value> = Vec::new();
    let mut finished: Vec<Value> = Vec::new();
    for w in a.worktrees {
        let id = if !a.linear { None } else { w.branch.as_deref().and_then(linear_id).or_else(|| linear_id(&w.label)) };
        if let Some(id) = &id {
            taken_issues.insert(id.clone());
        }
        if let Some(b) = &w.branch {
            taken_prs.insert(b.clone());
        }
        let issue: Option<&Value> = id.as_deref().and_then(|id| issue_by.get(id).copied().or_else(|| a.linear_status.get(id))).filter(|v| !v.is_null());
        if !matches(q, &[Some(&w.label), w.branch.as_deref(), id.as_deref(), issue.and_then(|i| s(i, "title"))]) {
            continue;
        }
        let open_pr = w.branch.as_deref().and_then(|b| pr_by.get(b).copied());
        let state_pr = w.branch.as_deref().and_then(|b| a.pr_state.get(b)).filter(|v| truthy(Some(v))).cloned();
        let pr: Option<Value> = state_pr
            .or_else(|| open_pr.map(|o| json!({ "number": o["number"], "state": if truthy(o.get("isDraft")) { "draft" } else { "open" }, "ci": null })));
        // Named by its issue (the folder when that says more), with the
        // issue's title; else by its folder, with its branch.
        let title = match &id {
            Some(id) if !w.label.contains(id.as_str()) => id.clone(),
            _ => w.label.clone(),
        };
        let named: Value = match &id {
            Some(id) => match issue.and_then(|i| i.get("title")).filter(|t| !t.is_null()) {
                Some(t) => t.clone(),
                None => {
                    if w.branch.as_deref() != Some(id.as_str()) {
                        w.branch.as_deref().map(Value::from).unwrap_or(Value::Null)
                    } else {
                        json!("")
                    }
                }
            },
            None => match &w.branch {
                Some(b) if !b.is_empty() && *b != w.label => json!(b),
                _ => json!(""),
            },
        };
        let subtitle = match (&pr, a.compact) {
            (Some(p), true) => json!(join_dot(&[format!("#{}", js_string(&p["number"])), if named.is_string() { js_string(&named) } else { String::new() }])),
            _ => named.clone(),
        };
        let e = a.ends.get(&w.path).cloned().unwrap_or(json!({}));
        // One done rule with the tab label: a merged or closed PR says it
        // alone; else a done issue, unless its PR is still open.
        let over = pr_done(pr.as_ref().and_then(|p| s(p, "state")));
        let issue_words = issue_done_words(issue, a.compact);
        let done = over || (!issue_words.is_empty() && pr.is_none());
        let status = if over {
            None
        } else if !issue_words.is_empty() {
            Some(issue_words.clone())
        } else {
            issue.and_then(|i| s(i, "state")).map(String::from)
        };
        let merged = e.get("merged").filter(|m| truthy(Some(m)));
        let end = if done {
            Some("done".to_string())
        } else if let Some(m) = merged {
            Some(format!("merged into {}", js_string(m)))
        } else if truthy(e.get("untouched")) {
            Some("no commits".to_string())
        } else {
            None
        };
        let is_here = Some(w.path.as_str()) == here;
        let detail = worktree_detail(DetailOpts {
            here: is_here,
            status,
            pr: pr.as_ref(),
            dirty: dirty_of(a.dirty, &w.path),
            end,
            pending: !a.state_known || !a.dirty.contains_key(&w.path),
            compact: a.compact,
            ..Default::default()
        });
        // The facts behind the words, for ⌘E (work now): its branch, issue,
        // PR ({ number, state, ci }) and uncommitted count.
        let mut row = json!({ "id": format!("wt:{}", w.path), "kind": "worktree", "title": title, "subtitle": subtitle, "detail": detail,
            "icon": "branch", "exists": true, "path": w.path, "here": is_here, "branch": w.branch, "issue": id,
            "pr": pr.clone().unwrap_or(Value::Null), "dirty": dirty_of(a.dirty, &w.path) });
        // A merged one: its commits the PR doesn't have (null: git couldn't say).
        if let Some(n) = e.get("lost") {
            row["unpushed"] = n.clone();
        }
        if done || merged.is_some() {
            row["done"] = json!(true);
            finished.push(row);
        } else {
            rows.push(row);
        }
    }
    if let Some(m) = a.main {
        if matches(q, &[Some(&m.name), m.branch.as_deref(), Some("main checkout")]) {
            let is_here = Some(m.path.as_str()) == here;
            rows.push(json!({ "id": format!("wt:{}", m.path), "kind": "worktree", "title": m.name,
                "subtitle": join_dot(&["main checkout".to_string(), m.branch.clone().unwrap_or_default()]),
                "detail": worktree_detail(DetailOpts { here: is_here, dirty: dirty_of(a.dirty, &m.path), pending: !a.state_known || !a.dirty.contains_key(&m.path), compact: a.compact, ..Default::default() }),
                "icon": "folder", "exists": true, "path": m.path, "here": is_here, "main": true, "branch": m.branch, "dirty": dirty_of(a.dirty, &m.path) }));
        }
    }
    rows.extend(finished);
    let n_wt = rows.len();
    let mut n_issue = 0;
    for i in a.issues {
        let id = s(i, "id").unwrap_or("");
        if taken_issues.contains(id) || !matches(q, &[Some(id), s(i, "title")]) {
            continue;
        }
        rows.push(json!({ "id": format!("issue:{id}"), "kind": "issue", "title": i.get("id").cloned().unwrap_or(Value::Null),
            "subtitle": i.get("title").filter(|t| !t.is_null()).cloned().unwrap_or(json!("")),
            "detail": i.get("state").filter(|t| !t.is_null()).cloned().unwrap_or(json!("")), "icon": "tag", "exists": false,
            "url": i.get("url").cloned().unwrap_or(Value::Null), "project": i.get("project").filter(|p| !p.is_null()).cloned().unwrap_or(Value::Null) }));
        n_issue += 1;
    }
    let num = q.strip_prefix('#').unwrap_or(q);
    let num_ok = !num.is_empty() && num.bytes().all(|c| c.is_ascii_digit());
    let mut n_pr = 0;
    for x in a.prs {
        let head = s(x, "headRefName").unwrap_or("");
        if taken_prs.contains(head) {
            continue;
        }
        let number = js_string(x.get("number").unwrap_or(&Value::Null));
        if !((num_ok && number.starts_with(num)) || matches(q, &[s(x, "title"), s(x, "headRefName"), s(x, "author")])) {
            continue;
        }
        let author = s(x, "author").filter(|a| !a.is_empty());
        let asked = a.compact && truthy(x.get("review")) && !truthy(x.get("mine")) && author.is_some();
        let subtitle = if asked {
            json!(join_dot(&[s(x, "title").unwrap_or("").to_string(), format!("@{}", author.unwrap())]))
        } else {
            x.get("title").filter(|t| !t.is_null()).cloned().unwrap_or(json!(""))
        };
        rows.push(json!({ "id": format!("pr:{number}"), "kind": "pr", "title": format!("#{number}"), "subtitle": subtitle,
            "detail": pr_detail(x, a.now, a.compact), "icon": "link", "exists": false, "number": x.get("number").cloned().unwrap_or(Value::Null),
            "review": truthy(x.get("review")) && !truthy(x.get("mine")), "url": x.get("url").cloned().unwrap_or(Value::Null),
            "headSha": x.get("headRefOid").cloned().unwrap_or(Value::Null), "author": x.get("author").cloned().unwrap_or(Value::Null) }));
        n_pr += 1;
    }
    if !q.is_empty() && !rows.iter().any(|r| r["title"] == q) {
        let subtitle = match classify(q) {
            Kind::Pr(n) => format!("PR #{n}"),
            Kind::Issue(_) => "Linear issue".into(),
            Kind::Branch(_) => "New branch".into(),
        };
        rows.push(json!({ "id": format!("new:{q}"), "kind": "new", "title": q, "subtitle": subtitle, "detail": "create", "icon": "plus", "exists": false }));
    }
    Palette { items: rows, counts: json!({ "worktree": n_wt, "issue": n_issue, "pr": n_pr }) }
}

// ---- wt list ------------------------------------------------------------------

fn ago_words(s: f64, now: i64) -> String {
    let m = js_round((now as f64 / 1000.0 - s) / 60.0);
    if m < 60.0 {
        format!("{m}m")
    } else if m < 1440.0 {
        format!("{}h", js_round(m / 60.0))
    } else {
        format!("{}d", js_round(m / 1440.0))
    }
}

fn num_word(v: Option<&Value>) -> String {
    js_string(v.unwrap_or(&Value::Null))
}

/// `wt list` rows as text columns, each as wide as its longest cell. Push
/// state only when there's something to say: ↑ unpushed, ↓ behind, "not pushed".
pub fn list_lines(rows: &[Value], now: i64) -> Vec<String> {
    let cells: Vec<[String; 4]> = rows
        .iter()
        .map(|w| {
            let t = |k: &str| truthy(w.get(k));
            let c1 = if t("error") {
                "?".to_string()
            } else if t("dirty") {
                format!("{} changed", num_word(w.get("dirty")))
            } else {
                "clean".into()
            };
            let c2 = if t("upstream") {
                [
                    if t("ahead") { format!("↑{}", num_word(w.get("ahead"))) } else { String::new() },
                    if t("behind") { format!("↓{}", num_word(w.get("behind"))) } else { String::new() },
                ]
                .into_iter()
                .filter(|x| !x.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
            } else if t("ahead") {
                format!("not pushed ↑{}", num_word(w.get("ahead")))
            } else {
                String::new()
            };
            let pr = w.get("pr").filter(|p| truthy(Some(p)));
            let lin = w.get("linear").filter(|p| truthy(Some(p)));
            let c3 = join_dot(&[
                match pr {
                    Some(p) => format!(
                        "#{} {}{}",
                        num_word(p.get("number")),
                        num_word(p.get("state")),
                        if truthy(p.get("ci")) { format!(" CI {}", num_word(p.get("ci"))) } else { String::new() }
                    ),
                    None => "no PR".into(),
                },
                match lin {
                    Some(l) => {
                        format!("{}{}", num_word(l.get("id")), if truthy(l.get("status")) { format!(" {}", num_word(l.get("status"))) } else { String::new() })
                    }
                    None => String::new(),
                },
                // The PR already says merged: what's left to do.
                if t("merged") {
                    (if t("cleanToRemove") {
                        "clean up"
                    } else if t("dirty") {
                        "has uncommitted work"
                    } else if t("unpushed") {
                        "has unpushed commits"
                    } else {
                        "has work"
                    })
                    .to_string()
                } else {
                    String::new()
                },
                if t("committed") {
                    format!("{} {}", ago_words(w["committed"].as_f64().unwrap_or(0.0), now), s(w, "subject").unwrap_or(""))
                } else {
                    String::new()
                },
            ]);
            [num_word(w.get("label")), c1, c2, c3]
        })
        .collect();
    let width: Vec<usize> = (0..3).map(|i| cells.iter().map(|c| c[i].chars().count()).max().unwrap_or(0)).collect();
    let pad = |s: &str, n: usize| format!("{s}{}", " ".repeat(n.saturating_sub(s.chars().count())));
    cells
        .iter()
        .map(|c| {
            let mut parts = vec![pad(&c[0], width[0]), pad(&c[1], width[1])];
            if width[2] > 0 {
                parts.push(pad(&c[2], width[2]));
            }
            parts.push(c[3].clone());
            rexmods::util::js_trim_end(&parts.join("  ")).to_string()
        })
        .collect()
}

/// The rows' ids (tests).
#[cfg(test)]
pub fn ids(items: &[Value]) -> Vec<String> {
    items.iter().map(|i| s(i, "id").unwrap_or("").to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_status_reads_branch_upstream_ahead_behind_and_files() {
        let s = parse_status(
            "# branch.oid abc\n# branch.head x\n# branch.upstream origin/x\n# branch.ab +2 -5\n\
             1 .M N... 100644 100644 100644 aa bb src/a b.js\n2 R. N... 100644 100644 100644 aa bb R100 new.js\told.js\n\
             u UU N... 100644 100644 100644 100644 aa bb cc c.js\n? un.txt\n",
        );
        assert_eq!(s.head.as_deref(), Some("abc"));
        assert_eq!(s.upstream.as_deref(), Some("origin/x"));
        assert_eq!((s.ahead, s.behind), (Some(2), Some(5)));
        let f: Vec<(&str, &str)> = s.files.iter().map(|f| (f.path.as_str(), f.kind.as_str())).collect();
        assert_eq!(f, vec![("src/a b.js", "M"), ("new.js", "R"), ("c.js", "U"), ("un.txt", "?")]);
    }

    #[test]
    fn parse_status_without_an_upstream() {
        let s = parse_status("# branch.oid abc\n# branch.head x\n");
        assert_eq!(s.upstream, None);
        assert_eq!(s.ahead, None);
    }

    #[test]
    fn parse_numstat_keys_renames_by_the_new_path_and_zeroes_binaries() {
        let m = parse_numstat("3\t1\tsrc/a.js\n-\t-\timg.png\n1\t1\tdir/{old.js => new.js}\n2\t0\ta.js => b.js\n");
        assert_eq!(m["src/a.js"], (3, 1));
        assert_eq!(m["img.png"], (0, 0));
        assert_eq!(m["dir/new.js"], (1, 1));
        assert_eq!(m["b.js"], (2, 0));
    }

    #[test]
    fn project_branch_finds_the_projects_flight_branch_ignoring_filler_words() {
        let branches: Vec<String> =
            ["origin/master", "origin/flight/checkout-redesign-cart-payment", "origin/flight/other"].iter().map(|s| s.to_string()).collect();
        assert_eq!(
            project_branch("Checkout redesign: cart & payment", &branches, &["flight/"], "origin").as_deref(),
            Some("origin/flight/checkout-redesign-cart-payment")
        );
        assert_eq!(project_branch("Mobile checkout redesign", &branches, &["flight/"], "origin"), None);
        assert_eq!(slug_words("Loyalty points & rewards"), "loyalty-points-rewards");
    }

    // The JS suggestions() helper had no caller but its test; its rules are
    // the palette's (matches, PR number prefix, typed branch), tested here.
    #[test]
    fn suggestions_rules_issues_prs_and_the_typed_branch() {
        let issues = [json!({ "id": "REEF-207", "title": "Summary card" }), json!({ "id": "REEF-1", "title": "Other" })];
        let prs = [
            json!({ "number": 712, "title": "feat: x", "headRefName": "feature/summary", "mine": true }),
            json!({ "number": 5, "title": "y", "headRefName": "z", "mine": true }),
        ];
        let e = Map::new();
        let run = |text: &str| {
            palette_items(PaletteIn {
                worktrees: &[],
                main: None,
                issues: &issues,
                prs: &prs,
                text,
                cwd: None,
                pr_state: &e,
                linear_status: &e,
                dirty: &e,
                ends: &e,
                state_known: true,
                linear: true,
                now: 0,
                compact: false,
            })
            .items
        };
        assert_eq!(ids(&run("summary")), vec!["issue:REEF-207", "pr:712", "new:summary"]);
        assert_eq!(ids(&run("#71")), vec!["pr:712", "new:#71"]);
    }

    #[test]
    fn linear_id_finds_issue_ids_in_branch_names_not_version_words() {
        let _g = rexmods_lock();
        rexmods::names::set_teams(None);
        assert_eq!(linear_id("hotfix/reef-1138-title").as_deref(), Some("REEF-1138"));
        assert_eq!(linear_id("feature/checkout-redesign-slice-1-cart-summary-card"), None, "slice-1 is a part, not an issue");
        assert_eq!(linear_id("merge/main-into-REEF-204-x").as_deref(), Some("REEF-204"));
        assert_eq!(linear_id("node-18"), None);
        assert_eq!(linear_id("MOSS-438").as_deref(), Some("MOSS-438"));
    }

    #[test]
    fn project_slug_reads_flight_branches_that_name_no_issue() {
        let _g = rexmods_lock();
        rexmods::names::set_teams(None);
        use rexmods::names::project_slug;
        assert_eq!(project_slug("flight/checkout-redesign", &["flight/"]).as_deref(), Some("checkout-redesign"));
        assert_eq!(project_slug("flight/REEF-1-x", &["flight/"]), None);
        assert_eq!(project_slug("feature/x", &["flight/"]), None);
    }

    #[test]
    fn ci_summary_failing_beats_pending_beats_passing_latest_run_per_name() {
        use rexmods::ci::{ci_summary, pr_info};
        assert_eq!(ci_summary(&json!([])), None);
        assert_eq!(ci_summary(&json!([{ "__typename": "CheckRun", "name": "a", "status": "COMPLETED", "conclusion": "SUCCESS" }])).unwrap().state, "passing");
        assert_eq!(
            ci_summary(&json!([{ "__typename": "CheckRun", "name": "a", "status": "IN_PROGRESS" }, { "__typename": "CheckRun", "name": "b", "status": "COMPLETED", "conclusion": "SUCCESS" }])).unwrap().state,
            "pending"
        );
        let f = ci_summary(&json!([{ "__typename": "CheckRun", "name": "a", "status": "COMPLETED", "conclusion": "FAILURE", "detailsUrl": "u" }, { "__typename": "CheckRun", "name": "b", "status": "IN_PROGRESS" }])).unwrap();
        assert_eq!((f.state, f.failed), ("failing", vec![json!("a")]));
        assert_eq!(
            ci_summary(
                &json!([{ "__typename": "CheckRun", "name": "a", "status": "COMPLETED", "conclusion": "FAILURE", "completedAt": "2026-01-01T00:00:00Z" },
                { "__typename": "CheckRun", "name": "a", "status": "COMPLETED", "conclusion": "SUCCESS", "completedAt": "2026-01-02T00:00:00Z" }])
            )
            .unwrap()
            .state,
            "passing"
        );
        assert_eq!(pr_info(&json!({ "state": "OPEN", "isDraft": true, "url": "x", "statusCheckRollup": [] })).word, "draft");
    }

    #[test]
    fn parse_github_reads_https_and_ssh_remotes() {
        use rexmods::ci::parse_github;
        assert_eq!(parse_github("git@github.com:acme/demo.git\n"), Some(("acme".into(), "demo".into())));
        assert_eq!(parse_github("https://github.com/acme/demo"), Some(("acme".into(), "demo".into())));
        assert_eq!(parse_github("/tmp/bare.git"), None);
    }

    #[test]
    fn parse_name_the_last_part_is_the_folder_bad_names_are_none() {
        assert_eq!(parse_name("hotfix/REEF-140"), Some(("hotfix/REEF-140".into(), "REEF-140".into())));
        assert_eq!(parse_name("MOSS-438"), Some(("MOSS-438".into(), "MOSS-438".into())));
        for bad in ["", "a/../b", "x.lock", "a b", "/x", "x/", "-x"] {
            assert_eq!(parse_name(bad), None, "{bad}");
        }
    }

    #[test]
    fn folder_label_is_the_path_under_worktrees_else_the_folder_name() {
        assert_eq!(folder_label("/r/.worktrees/MOSS-504/web", "/r"), "MOSS-504/web");
        assert_eq!(folder_label("/elsewhere/thing", "/r"), "thing");
    }

    #[test]
    fn parse_worktree_list_skips_the_main_checkout_and_prunable_ones_reads_locks() {
        let text = "worktree /r\nHEAD a\nbranch refs/heads/master\n\nworktree /r/.worktrees/A\nHEAD b\nbranch refs/heads/A\nlocked busy\n\n\
                    worktree /r/.worktrees/B\nHEAD c\ndetached\n\nworktree /gone\nHEAD d\nbranch refs/heads/G\nprunable gitdir file points to non-existent location\n";
        let list = parse_worktree_list(text, "A\t200\nG\t50\n");
        assert_eq!(
            list,
            vec![
                Wt { path: "/r/.worktrees/A".into(), branch: Some("A".into()), locked: Some("busy".into()), at: 200, label: String::new() },
                Wt { path: "/r/.worktrees/B".into(), branch: None, locked: None, at: 0, label: String::new() },
            ]
        );
    }

    #[test]
    fn classify_tells_prs_issue_ids_and_branch_names_apart() {
        assert_eq!(classify("#12"), Kind::Pr(12));
        assert_eq!(classify("12"), Kind::Pr(12));
        assert_eq!(classify(" MOSS-438 "), Kind::Issue("MOSS-438".into()));
        assert_eq!(classify("moss-438"), Kind::Branch("moss-438".into()));
        assert_eq!(classify("feature/x"), Kind::Branch("feature/x".into()));
    }

    #[test]
    fn start_command_and_wrap_for_tab() {
        let v = |a: &[&str]| Some(a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(start_command(None, false), None);
        assert_eq!(start_command(None, true), v(&["claude"]));
        assert_eq!(start_command(Some("pnpm install"), false), v(&["sh", "-c", "pnpm install"]));
        assert_eq!(start_command(Some("pnpm install"), true), v(&["sh", "-c", "pnpm install && exec claude"]));
        assert_eq!(wrap_for_tab(None), None);
        let w = wrap_for_tab(v(&["sh", "-c", "pnpm install && exec claude"]).as_deref()).unwrap();
        assert_eq!((w[0].as_str(), w[1].as_str()), ("sh", "-c"));
        assert!(w[2].ends_with("pnpm install && claude; exec \"${SHELL:-/bin/zsh}\" -l"), "{}", w[2]);
        assert!(wrap_for_tab(v(&["claude"]).as_deref()).unwrap()[2].starts_with("'claude'; exec"));
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
        assert_eq!(drop_last_exec("exec claude"), "claude");
        assert_eq!(drop_last_exec("a; exec b"), "a; b");
        assert_eq!(drop_last_exec("a exec b"), "a exec b");
    }

    #[test]
    fn list_lines_columns_as_wide_as_the_longest_label_push_words_only_when_theres_something_to_say() {
        let now = 1_765_400_000_000i64;
        let at = now as f64 / 1000.0 - 4.0 * 3600.0;
        let lines = list_lines(
            &[
                json!({ "label": "KITE-44", "dirty": 0, "ahead": 0, "behind": 0, "upstream": "origin/feature/x", "pr": { "number": 962, "state": "open", "ci": "pending" }, "committed": at, "subject": "fix: x" }),
                json!({ "label": "checkout-redesign-cart-and-payment", "dirty": 0, "ahead": 0, "behind": 0, "upstream": "origin/flight/v", "pr": { "number": 849, "state": "draft", "ci": "failing" }, "committed": at, "subject": "Merge" }),
                json!({ "label": "loyalty-points-and-rewards-improvements", "dirty": 2, "ahead": 0, "behind": 30, "upstream": "origin/flight/i", "pr": null, "committed": at, "subject": "y" }),
                json!({ "label": "search-spike", "dirty": 0, "ahead": 0, "behind": 0, "upstream": null, "pr": null, "committed": at, "subject": "z" }),
                json!({ "label": "MOSS-1", "dirty": 0, "ahead": 2, "behind": 0, "upstream": null, "pr": null, "linear": { "id": "MOSS-1", "status": "Todo" }, "committed": at, "subject": "w" }),
            ],
            now,
        );
        assert_eq!(lines[1], "checkout-redesign-cart-and-payment       clean                     #849 draft CI failing · 4h Merge");
        assert_eq!(lines[2], "loyalty-points-and-rewards-improvements  2 changed  ↓30            no PR · 4h y");
        assert_eq!(lines[4], "MOSS-1                                   clean      not pushed ↑2  no PR · MOSS-1 Todo · 4h w");
        assert!(lines.iter().all(|l| !l.contains("↑0") && !l.contains("↓0")));
    }

    #[test]
    fn list_lines_a_merged_pr_says_merged_once_then_whats_left() {
        let now = 1_765_400_000_000i64;
        let at = now as f64 / 1000.0 - 6.0 * 3600.0;
        let l = list_lines(
            &[
                json!({ "label": "KITE-47", "dirty": 2, "ahead": 0, "behind": 0, "upstream": "origin/f", "pr": { "number": 961, "state": "merged" }, "merged": true, "unpushed": 0, "cleanToRemove": false, "committed": at, "subject": "Merge" }),
                json!({ "label": "KITE-45", "dirty": 0, "ahead": 0, "behind": 0, "upstream": "origin/f", "pr": { "number": 957, "state": "merged" }, "merged": true, "unpushed": 0, "cleanToRemove": true, "committed": at, "subject": "Merge" }),
                json!({ "label": "x", "dirty": 0, "ahead": 0, "behind": 0, "upstream": "origin/f", "pr": { "number": 1, "state": "merged" }, "merged": true, "unpushed": 3, "cleanToRemove": false, "committed": at, "subject": "Merge" }),
            ],
            now,
        );
        assert_eq!(l[0], "KITE-47  2 changed  #961 merged · has uncommitted work · 6h Merge");
        assert_eq!(l[1], "KITE-45  clean      #957 merged · clean up · 6h Merge");
        assert_eq!(l[2], "x        clean      #1 merged · has unpushed commits · 6h Merge");
    }

    pub(crate) fn rexmods_lock() -> std::sync::MutexGuard<'static, ()> {
        crate::tests_lock()
    }
}
