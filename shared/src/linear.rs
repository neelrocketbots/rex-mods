// Linear: your open issues, an issue's status and project, a project's
// status. Ported from herdr-mods' linear.js.
//
// Needs a Linear personal API key in $LINEAR_API_KEY or the macOS Keychain
// (service `rex-mods-linear`, else herdr-mods' `herdr-mods-linear`):
//   security add-generic-password -a "$USER" -s rex-mods-linear -w
// A shell reads it on each request and hands it to curl on stdin, so the key
// never passes through the CLIs, a file, or a command line. No key: no
// Linear, nothing else changes.
use std::collections::HashSet;

use serde_json::{json, Map, Value};

use crate::config::{read_cache, write_cache};
use crate::sys::{now_ms, run, Error, Opts};
use crate::util::{quote, s};

pub const KEYCHAIN: &str = "rex-mods-linear";
const OLD_KEYCHAIN: &str = "herdr-mods-linear";

// sh -c REQUEST sh <GraphQL body>. Exit 3: no key.
fn request() -> String {
    format!(
        "k=\"${{LINEAR_API_KEY:-$(security find-generic-password -s {KEYCHAIN} -w 2>/dev/null || security find-generic-password -s {OLD_KEYCHAIN} -w 2>/dev/null)}}\"
[ -n \"$k\" ] || exit 3
printf 'Authorization: %s\\n' \"$k\" | curl -sS --max-time 15 -H @- -H 'Content-Type: application/json' --data-binary \"$1\" https://api.linear.app/graphql"
    )
}

/// Why Linear couldn't be asked.
#[derive(Debug, Clone)]
pub enum LinearError {
    /// No key, or Linear refused it (the message says which).
    NoKey(String),
    Failed(String),
}

impl LinearError {
    pub fn message(&self) -> &str {
        match self {
            LinearError::NoKey(m) | LinearError::Failed(m) => m,
        }
    }
    pub fn is_no_key(&self) -> bool {
        matches!(self, LinearError::NoKey(_))
    }
}

impl From<LinearError> for Error {
    fn from(e: LinearError) -> Self {
        Error::plain(e.message())
    }
}

/// What a palette says when Linear can't be asked (why: the NoKey's
/// message): the same words in Cmd-W and Cmd-L.
pub fn no_key_words(why: &Value) -> String {
    let w = match why {
        Value::String(s) => s.clone(),
        other => crate::util::js_string(other),
    };
    let refused = w.to_lowercase().contains("refused");
    format!("{} (see README)", if refused { "Linear refused the API key" } else { "no Linear API key" })
}

pub struct Answer {
    pub data: Option<Value>,
    pub errors: Vec<Value>,
}

fn graphql(query: &str) -> Result<Answer, LinearError> {
    let body = json!({ "query": query }).to_string();
    let r = run("sh", &["-c", &request(), "sh", &body], Opts::timeout(20_000));
    if r.code == 3 {
        return Err(LinearError::NoKey("No Linear API key".into()));
    }
    if r.code != 0 {
        let e = r.stderr.trim();
        return Err(LinearError::Failed(if e.is_empty() { "Linear request failed".into() } else { e.into() }));
    }
    let body: Value = serde_json::from_str(&r.stdout).map_err(|e| LinearError::Failed(json_error(&r.stdout, &e)))?;
    let errors: Vec<Value> = body.get("errors").and_then(Value::as_array).cloned().unwrap_or_default();
    if errors.iter().any(|e| e.get("extensions").and_then(|x| s(x, "code")) == Some("AUTHENTICATION_ERROR")) {
        return Err(LinearError::NoKey("Linear refused the API key".into()));
    }
    Ok(Answer { data: body.get("data").cloned().filter(|d| !d.is_null()), errors })
}

fn json_error(text: &str, e: &serde_json::Error) -> String {
    if text.trim().is_empty() {
        "Unexpected end of JSON input".into()
    } else {
        e.to_string()
    }
}

fn first_error(errors: &[Value]) -> LinearError {
    LinearError::Failed(errors.first().and_then(|e| s(e, "message")).unwrap_or("Linear request failed").to_string())
}

const FIELDS: &str = "identifier title url priority priorityLabel dueDate state { name type color } assignee { displayName } cycle { number endsAt } project { name url targetDate progress status { name } }";

fn hex(c: Option<&Value>) -> Value {
    match c.and_then(Value::as_str) {
        Some(c) if c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()) => json!(c),
        _ => Value::Null,
    }
}

fn get(v: &Value, path: &[&str]) -> Value {
    let mut cur = v;
    for k in path {
        match cur.get(*k) {
            Some(x) if !x.is_null() => cur = x,
            _ => return Value::Null,
        }
    }
    cur.clone()
}

fn pack(n: &Value) -> Value {
    let or = |k: &str, d: Value| match n.get(k) {
        None | Some(Value::Null) => d,
        Some(v) => v.clone(),
    };
    let cycle = match n.get("cycle") {
        Some(c) if crate::util::truthy(Some(c)) => {
            json!({ "number": c.get("number").cloned().unwrap_or(Value::Null), "ends": c.get("endsAt").cloned().unwrap_or(Value::Null) })
        }
        _ => Value::Null,
    };
    json!({
        "id": or("identifier", Value::Null), "title": or("title", Value::Null), "url": or("url", Value::Null),
        "state": get(n, &["state", "name"]), "type": get(n, &["state", "type"]), "color": hex(n.get("state").and_then(|x| x.get("color"))),
        "priority": or("priority", json!(0)), "priorityLabel": or("priorityLabel", Value::Null), "due": or("dueDate", Value::Null),
        "assignee": get(n, &["assignee", "displayName"]), "cycle": cycle,
        "project": get(n, &["project", "name"]), "projectUrl": get(n, &["project", "url"]), "projectTarget": get(n, &["project", "targetDate"]),
        "projectState": get(n, &["project", "status", "name"]), "projectProgress": get(n, &["project", "progress"]),
    })
}

/// IDs -> { [asked ID]: { id (current; differs once moved to another team),
/// title, url, state, type, color, … } | null (not found) }. One request, one
/// aliased issue(id:) per ID (an issue moved to another team answers to its
/// old ID too). One missing ID makes Linear drop the whole answer, so those
/// named in the errors are marked not found and the rest asked again.
pub fn issue_status(ids: &[String]) -> Result<Map<String, Value>, LinearError> {
    let mut want: Vec<String> = Vec::new();
    for id in ids {
        if !want.contains(id) {
            want.push(id.clone());
        }
    }
    let mut out = Map::new();
    let mut round = 0;
    while !want.is_empty() && round < 3 {
        round += 1;
        let fields: Vec<String> = want.iter().enumerate().map(|(i, id)| format!("i{i}: issue(id: {}) {{ {FIELDS} }}", quote(id))).collect();
        let a = graphql(&format!("query {{ {} }}", fields.join("\n")))?;
        if let Some(data) = a.data {
            for (i, id) in want.iter().enumerate() {
                let v = data.get(format!("i{i}")).filter(|v| crate::util::truthy(Some(v))).map(pack).unwrap_or(Value::Null);
                out.insert(id.clone(), v);
            }
            return Ok(out);
        }
        let missing: HashSet<String> = a
            .errors
            .iter()
            .filter_map(|e| e.get("path").and_then(|p| p.get(0)).and_then(Value::as_str))
            .filter(|p| p.len() > 1 && p.starts_with('i') && p[1..].bytes().all(|b| b.is_ascii_digit()))
            .filter_map(|p| p[1..].parse::<usize>().ok())
            .filter_map(|i| want.get(i).cloned())
            .collect();
        if missing.is_empty() {
            return Err(first_error(&a.errors));
        }
        for id in &missing {
            out.insert(id.clone(), Value::Null);
        }
        want.retain(|id| !missing.contains(id));
    }
    Ok(out)
}

const PROJECT_FIELDS: &str = "name url slugId progress targetDate lead { displayName } status { name type color }";

fn pack_project(n: &Value) -> Value {
    let or = |v: Value, d: Value| if v.is_null() { d } else { v };
    json!({
        "id": "Project", "title": get(n, &["name"]), "url": get(n, &["url"]), "slugId": get(n, &["slugId"]),
        "state": or(get(n, &["status", "name"]), json!("")), "type": or(get(n, &["status", "type"]), json!("")),
        "color": hex(n.get("status").and_then(|x| x.get("color"))), "progress": get(n, &["progress"]), "target": get(n, &["targetDate"]),
        "lead": get(n, &["lead", "displayName"]),
    })
}

// Whether a project URL (`…/project/<slug>-<hash>`) has the branch's slug,
// ignoring filler words: Linear spells "&" as "and" in slugs, so
// `loyalty-points-rewards` matches the project
// `loyalty-points-and-rewards-a17378e24490`. Every other word
// must match in order, so `xyz-project-loyaltypoints-…` doesn't.
fn words(slug: &str) -> String {
    slug.split('-').filter(|w| !w.is_empty() && !crate::names::FILLER.contains(w)).collect::<Vec<_>>().join("-")
}

fn url_slug(url: &str) -> Option<&str> {
    let u = url.strip_suffix('/').unwrap_or(url);
    let at = u.rfind("/project/")?;
    let rest = &u[at + 9..];
    let dash = rest.rfind('-')?;
    let (slug, hash) = (&rest[..dash], &rest[dash + 1..]);
    let ok_slug = !slug.is_empty() && slug.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    let ok_hash = hash.len() >= 8 && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    (ok_slug && ok_hash).then_some(slug)
}

pub fn same_slug(url: Option<&str>, slug: &str) -> bool {
    match url.and_then(url_slug) {
        Some(m) => m == slug || words(m) == words(slug),
        None => false,
    }
}

/// Slugs -> { [slug]: { id: "Project", title, url, state, type, color } | null }
/// (the same shape as an issue's status). One request, one aliased
/// searchProjects per slug, searching the slug's words.
pub fn project_status(slugs: &[String]) -> Result<Map<String, Value>, LinearError> {
    let mut want: Vec<String> = Vec::new();
    for s in slugs {
        if !want.contains(s) {
            want.push(s.clone());
        }
    }
    if want.is_empty() {
        return Ok(Map::new());
    }
    let fields: Vec<String> = want
        .iter()
        .enumerate()
        .map(|(i, slug)| format!("p{i}: searchProjects(term: {}, first: 10) {{ nodes {{ {PROJECT_FIELDS} }} }}", quote(&slug.replace('-', " "))))
        .collect();
    let a = graphql(&format!("query {{ {} }}", fields.join("\n")))?;
    let Some(data) = a.data else { return Err(first_error(&a.errors)) };
    let mut out = Map::new();
    for (i, slug) in want.iter().enumerate() {
        let nodes = data.get(format!("p{i}")).map(|p| crate::util::arr(p, "nodes")).unwrap_or(&[]);
        let n = nodes.iter().find(|n| same_slug(s(n, "url"), slug));
        out.insert(slug.clone(), n.map(pack_project).unwrap_or(Value::Null));
    }
    Ok(out)
}

/// Your issues in the given Linear state types (settings linear.issueStates);
/// default every open one (started, unstarted, triage, backlog), never done or cancelled.
pub fn my_issues(types: &[String]) -> Result<Vec<Value>, LinearError> {
    let q = format!(
        "query {{ viewer {{ assignedIssues(first: 100, orderBy: updatedAt,
    filter: {{ state: {{ type: {{ in: {} }} }} }}) {{ nodes {{ {FIELDS} updatedAt team {{ key }} }} }} }} }}",
        serde_json::to_string(types).unwrap_or_default()
    );
    let a = graphql(&q)?;
    let Some(data) = a.data else { return Err(first_error(&a.errors)) };
    let nodes = data.get("viewer").and_then(|v| v.get("assignedIssues")).map(|x| crate::util::arr(x, "nodes")).unwrap_or(&[]);
    Ok(nodes
        .iter()
        .map(|n| {
            let mut p = pack(n);
            p["updated"] = n.get("updatedAt").cloned().unwrap_or(Value::Null);
            p["team"] = get(n, &["team", "key"]);
            p
        })
        .collect())
}

/// The workspace's team keys, kept a day (names only takes an ID whose team
/// is one of them). -> the keys, or None when Linear can't say.
pub const TEAMS: &str = "linear-teams.json";
const TEAMS_TTL: i64 = 24 * 60 * 60_000;

fn keys_of(c: &Value) -> Option<Vec<String>> {
    c.get("keys").and_then(Value::as_array).map(|a| a.iter().filter_map(|k| k.as_str().map(String::from)).collect())
}

pub fn cached_teams() -> Option<Vec<String>> {
    read_cache(TEAMS).as_ref().and_then(keys_of)
}

pub fn refresh_teams() -> Option<Vec<String>> {
    let now = now_ms();
    let c = read_cache(TEAMS);
    if let Some(c) = &c {
        if let Some(keys) = keys_of(c).filter(|_| c.get("keys").is_some_and(|k| !k.is_null())) {
            if (now as f64) - c.get("at").and_then(Value::as_f64).unwrap_or(0.0) < TEAMS_TTL as f64 {
                return Some(keys);
            }
        }
    }
    let old = c.as_ref().and_then(keys_of);
    let Ok(a) = graphql("query { teams(first: 250) { nodes { key } } }") else { return old };
    let Some(data) = a.data else { return old };
    let keys: Vec<String> = data
        .get("teams")
        .map(|t| crate::util::arr(t, "nodes"))
        .unwrap_or(&[])
        .iter()
        .filter_map(|n| s(n, "key"))
        .filter(|k| !k.is_empty())
        .map(String::from)
        .collect();
    if !keys.is_empty() {
        let _ = write_cache(TEAMS, &json!({ "at": now, "keys": keys }), false);
        return Some(keys);
    }
    old
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tests::TmpEnv;

    fn issues() -> Value {
        json!({ "data": { "viewer": { "assignedIssues": { "nodes": [
            { "identifier": "MOSS-438", "title": "Summary card", "url": "u", "priority": 2, "priorityLabel": "High", "dueDate": null,
              "state": { "name": "In Progress", "type": "started", "color": "#f2c94c" }, "assignee": { "displayName": "N" }, "cycle": null,
              "project": { "name": "Checkout redesign" }, "description": "d", "updatedAt": "2026-12-01T00:00:00Z", "team": { "key": "MOSS" } },
        ] } } } })
    }

    fn isolate(t: &mut TmpEnv) {
        let path = format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", t.path("bin"));
        t.set("PATH", Some(&path));
        t.set("LINEAR_API_KEY", None);
    }

    #[test]
    fn my_issues_the_key_goes_to_curl_on_stdin_never_on_its_command_line() {
        let mut t = TmpEnv::new();
        isolate(&mut t);
        let d = t.dir.clone();
        t.fake("curl", &format!("echo \"$@\" > \"{d}/argv\"; cat > \"{d}/stdin\"; cat <<'EOF'\n{}\nEOF", issues()));
        t.set("LINEAR_API_KEY", Some("lin_secret_123"));
        let list = my_issues(&["unstarted".into(), "started".into()]).unwrap();
        let got: Vec<(Value, Value, Value)> = list.iter().map(|i| (i["id"].clone(), i["state"].clone(), i["project"].clone())).collect();
        assert_eq!(got, vec![(json!("MOSS-438"), json!("In Progress"), json!("Checkout redesign"))]);
        my_issues(&["triage".into()]).unwrap();
        let argv = std::fs::read_to_string(t.path("argv")).unwrap();
        assert!(!argv.contains("lin_secret_123"));
        assert!(argv.contains(r#"in: [\"triage\"]"#), "{argv}");
        assert!(std::fs::read_to_string(t.path("stdin")).unwrap().contains("Authorization: lin_secret_123"));
    }

    #[test]
    fn no_key_no_env_nothing_in_the_keychain() {
        let mut t = TmpEnv::new();
        isolate(&mut t);
        t.fake("security", "exit 44");
        t.fake("curl", "echo should-not-run; exit 9");
        assert!(matches!(my_issues(&[]), Err(LinearError::NoKey(_))));
    }

    #[test]
    fn issue_status_marks_missing_ids_not_found_and_keeps_the_rest() {
        let mut t = TmpEnv::new();
        isolate(&mut t);
        let d = t.dir.clone();
        t.fake("curl", &format!(r##"cat >/dev/null; n=$(cat "{d}/n" 2>/dev/null || echo 0); echo $((n+1)) > "{d}/n"
if [ "$n" = 0 ]; then echo '{{"data":null,"errors":[{{"message":"not found","path":["i1"]}}]}}'
else echo '{{"data":{{"i0":{{"identifier":"A-1","title":"t","url":"u","priority":0,"state":{{"name":"Todo","type":"unstarted","color":"#aaaaaa"}},"project":null}}}}}}'; fi"##));
        t.set("LINEAR_API_KEY", Some("k"));
        let s = issue_status(&["A-1".into(), "B-2".into()]).unwrap();
        assert_eq!(s["A-1"]["state"], "Todo");
        assert_eq!(s["B-2"], Value::Null);
    }

    #[test]
    fn an_issues_project_comes_with_its_url_and_target_date() {
        let mut t = TmpEnv::new();
        isolate(&mut t);
        let mut with = issues();
        with["data"]["viewer"]["assignedIssues"]["nodes"][0]["project"] =
            json!({ "name": "Checkout redesign", "url": "https://linear.app/x/project/checkout-redesign-abc123def456", "targetDate": "2026-12-12" });
        t.fake("curl", &format!("cat >/dev/null; cat <<'EOF'\n{with}\nEOF"));
        t.set("LINEAR_API_KEY", Some("k"));
        let i = &my_issues(&[]).unwrap()[0];
        assert_eq!(
            (i["project"].clone(), i["projectUrl"].clone(), i["projectTarget"].clone()),
            (json!("Checkout redesign"), json!("https://linear.app/x/project/checkout-redesign-abc123def456"), json!("2026-12-12"))
        );
    }

    #[test]
    fn no_key_words_no_key_or_a_key_linear_refused() {
        assert_eq!(no_key_words(&json!("No Linear API key")), "no Linear API key (see README)");
        assert_eq!(no_key_words(&json!("Linear refused the API key")), "Linear refused the API key (see README)");
        assert_eq!(no_key_words(&json!(true)), "no Linear API key (see README)");
    }

    #[test]
    fn project_urls_match_their_slug_without_filler_words() {
        assert!(same_slug(Some("https://linear.app/x/project/loyalty-points-and-rewards-a17378e24490"), "loyalty-points-rewards"));
        assert!(same_slug(Some("https://linear.app/x/project/checkout-redesign-abc123def456"), "checkout-redesign"));
        assert!(!same_slug(Some("https://linear.app/x/project/xyz-project-loyaltypoints-a17378e24490"), "loyalty-points-rewards"));
        assert!(!same_slug(None, "x"));
    }
}
