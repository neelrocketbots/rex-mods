// GitHub through gh (already signed in): open PRs for suggestions, one PR by
// number, and each branch's latest PR with its checks for the list.
use serde_json::{json, Map, Value};

use crate::ci::parse_github;
use crate::sys::{git, run, Error, Opts, Res};
use crate::util::{quote, truthy};

const PR_LIST_FIELDS: &str = "number,title,headRefName,baseRefName,isDraft,isCrossRepository,author,createdAt,url,headRefOid";

fn gh_error(r: &crate::sys::Out, fallback: &str) -> Error {
    let last = r.last_err_line();
    Error::plain(if last.is_empty() { fallback.to_string() } else { last })
}

/// The repo's open PRs ({ …, author: login, bot }); fails when gh fails.
pub fn open_prs(root: &str) -> Res<Vec<Value>> {
    let r = run("gh", &["pr", "list", "--state", "open", "--limit", "200", "--json", PR_LIST_FIELDS], Opts::timeout(30_000).cwd(root));
    if r.code != 0 {
        return Err(gh_error(&r, "gh pr list failed"));
    }
    let list: Value = serde_json::from_str(&r.stdout).map_err(|e| Error::plain(e.to_string()))?;
    Ok(crate::util::as_arr(&list)
        .iter()
        .map(|p| {
            let mut p = p.clone();
            let author = p.get("author").cloned().unwrap_or(Value::Null);
            p["author"] = author.get("login").cloned().filter(|v| !v.is_null()).unwrap_or(Value::Null);
            p["bot"] = json!(truthy(author.get("is_bot")));
            p
        })
        .collect())
}

/// The numbers of the repo's open PRs asking for your review (you or one of
/// your teams); fails when gh fails.
pub fn review_requests(root: &str) -> Res<Vec<Value>> {
    let r = run(
        "gh",
        &["pr", "list", "--state", "open", "--limit", "100", "--search", "review-requested:@me", "--json", "number"],
        Opts::timeout(30_000).cwd(root),
    );
    if r.code != 0 {
        return Err(gh_error(&r, "gh pr list failed"));
    }
    let list: Value = serde_json::from_str(&r.stdout).map_err(|e| Error::plain(e.to_string()))?;
    Ok(crate::util::as_arr(&list).iter().map(|p| p.get("number").cloned().unwrap_or(Value::Null)).collect())
}

/// Your GitHub login (gh's account); None when gh can't say.
pub fn viewer_login() -> Option<String> {
    let r = run("gh", &["api", "user", "--jq", ".login"], Opts::timeout(15_000));
    let t = r.stdout.trim();
    (r.code == 0 && !t.is_empty()).then(|| t.to_string())
}

pub fn pr_view(root: &str, number: i64) -> Res<Value> {
    let r = run("gh", &["pr", "view", &number.to_string(), "--json", &format!("{PR_LIST_FIELDS},state")], Opts::timeout(30_000).cwd(root));
    if r.code != 0 {
        let last = r.last_err_line();
        return Err(Error::plain(if last.is_empty() { format!("No PR #{number}") } else { last }));
    }
    serde_json::from_str(&r.stdout).map_err(|e| Error::plain(e.to_string()))
}

/// The origin's (owner, repo). The raw config value, not `remote get-url`,
/// which applies url.*.insteadOf rewrites.
pub fn origin_repo(root: &str) -> Option<(String, String)> {
    let r = git(&["config", "--get", "remote.origin.url"], root, 5000);
    parse_github(&r.stdout)
}

// One GraphQL request for every branch's latest PR (open, merged or closed)
// with its checks.
const PR_FIELDS: &str = "nodes { number state isDraft url title mergedAt headRefOid baseRefName reviewDecision
  reviewRequests(first: 1) { totalCount } latestReviews(first: 10) { nodes { state author { login } } }
  commits(last: 1) { nodes { commit { statusCheckRollup { contexts(first: 100) { nodes {
    __typename
    ... on CheckRun { name status conclusion detailsUrl startedAt completedAt }
    ... on StatusContext { context state targetUrl createdAt } } } } } } } }";

/// { [branch]: pr | null }; {} when origin isn't on GitHub.
pub fn prs_for(root: &str, branches: &[String]) -> Res<Map<String, Value>> {
    let gh = origin_repo(root);
    prs_by_repo(gh.as_ref().map(|(o, r)| (o.as_str(), r.as_str())), branches, Some(root))
}

/// The same for a repo named (owner, repo) (quick-links' lookups, which
/// have no folder to read the origin from).
pub fn prs_by_repo(gh: Option<(&str, &str)>, branches: &[String], cwd: Option<&str>) -> Res<Map<String, Value>> {
    let Some((owner, repo)) = gh else { return Ok(Map::new()) };
    if branches.is_empty() {
        return Ok(Map::new());
    }
    let fields: Vec<String> = branches
        .iter()
        .enumerate()
        .map(|(i, b)| format!("b{i}: pullRequests(headRefName: {}, first: 1, states: [OPEN, MERGED, CLOSED], orderBy: {{field: UPDATED_AT, direction: DESC}}) {{ {PR_FIELDS} }}", quote(b)))
        .collect();
    let query = format!("query {{ repository(owner: {}, name: {}) {{ {} }} }}", quote(owner), quote(repo), fields.join("\n"));
    let r = run("gh", &["api", "graphql", "-f", &format!("query={query}")], Opts::timeout(30_000).maybe_cwd(cwd));
    if r.code != 0 {
        return Err(gh_error(&r, "gh api failed"));
    }
    let body: Value = serde_json::from_str(&r.stdout).map_err(|e| Error::plain(e.to_string()))?;
    // gh exits 0 on an answer with GraphQL errors (a rate limit, a field
    // that failed): no repository is no answer, not "no PRs".
    let Some(repo) = body.get("data").and_then(|d| d.get("repository")).filter(|r| r.is_object()) else {
        let why = body.get("errors").and_then(|e| e.get(0)).and_then(|e| e.get("message")).and_then(Value::as_str);
        return Err(Error::plain(why.unwrap_or("gh api: no repository in the answer")));
    };
    let mut out = Map::new();
    for (i, b) in branches.iter().enumerate() {
        // A field that failed (null) says nothing: the branch is left out.
        let Some(field) = repo.get(format!("b{i}")).filter(|f| f.is_object()) else { continue };
        let n = field.get("nodes").and_then(|x| x.get(0)).filter(|n| truthy(Some(n)));
        let v = match n {
            Some(n) => {
                let g = |k: &str| n.get(k).cloned().unwrap_or(Value::Null);
                let rollup = n
                    .get("commits")
                    .and_then(|c| c.get("nodes"))
                    .and_then(|c| c.get(0))
                    .and_then(|c| c.get("commit"))
                    .and_then(|c| c.get("statusCheckRollup"))
                    .and_then(|c| c.get("contexts"))
                    .and_then(|c| c.get("nodes"))
                    .cloned()
                    .filter(|v| !v.is_null())
                    .unwrap_or(json!([]));
                json!({ "number": g("number"), "state": g("state"), "isDraft": g("isDraft"), "url": g("url"), "title": g("title"), "mergedAt": g("mergedAt"),
                    "headRefOid": g("headRefOid"), "baseRefName": g("baseRefName"), "reviewDecision": g("reviewDecision"),
                    "reviewRequests": g("reviewRequests"), "latestReviews": g("latestReviews"), "statusCheckRollup": rollup })
            }
            None => Value::Null,
        };
        out.insert(b.clone(), v);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tests::TmpEnv;

    fn branches() -> Vec<String> {
        vec!["MOSS-438".into(), "MOSS-9".into()]
    }

    // gh can exit 0 with GraphQL errors (a rate limit, a field that failed):
    // that's no answer, not "these branches have no PR".
    #[test]
    fn prs_by_repo_an_answer_with_errors_isnt_no_pr() {
        let mut t = TmpEnv::new();
        let bin = t.path("bin");
        t.set("PATH", Some(&format!("{bin}:/usr/bin:/bin")));
        let gh = |body: &str| {
            t.fake("gh", &format!("cat <<'JSON'\n{body}\nJSON"));
        };
        gh(r#"{"data":null,"errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded"}]}"#);
        assert!(prs_by_repo(Some(("acme", "storefront")), &branches(), None).is_err(), "no data: an error");
        gh(r#"{"data":{"repository":null},"errors":[{"type":"NOT_FOUND","path":["repository"],"message":"Could not resolve"}]}"#);
        assert!(prs_by_repo(Some(("acme", "storefront")), &branches(), None).is_err(), "no repository: an error");
        // One field failed: its branch is unknown (left out), the other answered (no PR).
        gh(r#"{"data":{"repository":{"b0":null,"b1":{"nodes":[]}}},"errors":[{"path":["repository","b0"],"message":"timeout"}]}"#);
        let got = prs_by_repo(Some(("acme", "storefront")), &branches(), None).unwrap();
        assert_eq!(got.get("MOSS-438"), None);
        assert_eq!(got.get("MOSS-9"), Some(&Value::Null));
        // A whole answer: a PR, and a branch with none.
        gh(r#"{"data":{"repository":{"b0":{"nodes":[{"number":12,"state":"OPEN"}]},"b1":{"nodes":[]}}}}"#);
        let got = prs_by_repo(Some(("acme", "storefront")), &branches(), None).unwrap();
        assert_eq!(got["MOSS-438"]["number"], 12);
        assert_eq!(got.get("MOSS-9"), Some(&Value::Null));
    }
}
