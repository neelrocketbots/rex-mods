// Create (or find) the worktree for an issue, a PR or a name, by the same
// rules as issue-worktree:
//   issue MOSS-438    branch and folder MOSS-438, base its Linear project's
//                     origin/flight/<slug> when origin has one, else origin/master
//   PR #7             its own head branch, tracking origin's
//   hotfix/REEF-140   that branch, in .worktrees/REEF-140
// An existing worktree (same folder, or the branch already checked out) is
// returned as it is.
use serde_json::{json, Value};

use rexmods::config::{after_for, join, read_cache, read_settings, remember_repo};
use rexmods::github::pr_view;
use rexmods::linear::issue_status;
use rexmods::repo::{default_base, recorded_base, REMOTE};
use rexmods::sys::{exists, git, Error, Res};
use rexmods::util::{arr, s, truthy};

use crate::git::{
    add_pr_worktree, copy_env, ensure_excluded, env_files, fetch_base, forget_base, guess_setup, record_base, remote_branches, worktrees, Repo, GIT_TIMEOUT,
};
use crate::parse::{classify, folder_label, parse_name, project_branch, start_command, Kind};
use crate::suggest::{prs_name, ISSUES};

enum Input {
    Path(String),
    Pr(i64),
    Issue(String),
    Branch(String),
}

/// Palette ids (wt:<path>, issue:<ID>, pr:<n>, new:<text>) or plain text.
fn parse_input(input: &str) -> Input {
    let t = rexmods::util::js_trim(input);
    let from = |k: Kind| match k {
        Kind::Pr(n) => Input::Pr(n),
        Kind::Issue(id) => Input::Issue(id),
        Kind::Branch(b) => Input::Branch(b),
    };
    let Some((tag, rest)) = t.split_once(':') else { return from(classify(t)) };
    match tag {
        "wt" => Input::Path(rest.into()),
        "issue" => Input::Issue(rest.into()),
        "pr" => Input::Pr(parse_js_number(rest)),
        "new" => from(classify(rest)),
        _ => from(classify(t)),
    }
}

/// Number(s) as an integer (NaN, which matches no PR, as i64::MIN).
fn parse_js_number(s: &str) -> i64 {
    let t = rexmods::util::js_trim(s);
    if t.is_empty() {
        return 0;
    }
    t.parse::<f64>().ok().filter(|x| x.fract() == 0.0).map(|x| x as i64).unwrap_or(i64::MIN)
}

/// The issue's flight branch on origin: local refs first, then ls-remote.
fn flight_base(root: &str, project: &str) -> Option<String> {
    let prefixes = read_settings().prefixes;
    if let Some(b) = project_branch(project, &remote_branches(root), &prefixes, REMOTE) {
        return Some(b);
    }
    let mut args: Vec<String> = vec!["ls-remote".into(), "--heads".into(), REMOTE.into()];
    args.extend(prefixes.iter().map(|p| format!("refs/heads/{p}*")));
    let ls = git(&args, root, 20_000);
    let names: Vec<String> = ls
        .stdout
        .split('\n')
        .filter_map(|l| l.split('\t').nth(1))
        .map(|r| r.strip_prefix("refs/heads/").unwrap_or(r))
        .filter(|b| !b.is_empty())
        .map(|b| format!("{REMOTE}/{b}"))
        .collect();
    project_branch(project, &names, &prefixes, REMOTE)
}

fn issue_project(id: &str) -> Option<String> {
    let cache = read_cache(ISSUES);
    if let Some(hit) = cache.as_ref().and_then(|c| arr(c, "list").iter().find(|i| s(i, "id") == Some(id))) {
        return s(hit, "project").filter(|p| !p.is_empty()).map(String::from);
    }
    let found = issue_status(&[id.to_string()]).ok()?;
    found.get(id).and_then(|v| s(v, "project")).filter(|p| !p.is_empty()).map(String::from)
}

fn local_branch(root: &str, branch: &str) -> bool {
    git(&["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")], root, 5000).code == 0
}

/// Whether origin has the branch: its remote-tracking ref here, else
/// origin's own answer (a push from elsewhere isn't fetched yet).
fn origin_has(root: &str, branch: &str) -> bool {
    if git(&["rev-parse", "--verify", "--quiet", &format!("refs/remotes/{REMOTE}/{branch}")], root, 5000).code == 0 {
        return true;
    }
    let ls = git(&["ls-remote", "--heads", REMOTE, &format!("refs/heads/{branch}")], root, 20_000);
    ls.code == 0 && !ls.stdout.trim().is_empty()
}

/// What creating input would do.
struct Plan {
    kind: &'static str,
    branch: Option<String>,
    folder: String,
    dir: String,
    base: Option<String>,
    pr: Option<Value>,
    /// A branch origin has and this repo hasn't: the worktree tracks it.
    tracks: bool,
    /// (path, label, branch) of the worktree already there.
    existing: Option<(String, String, Option<String>)>,
}

pub struct CreateOpts {
    pub base: Option<String>,
    pub env: Option<bool>,
    /// Some(None): --no-setup; Some(Some(cmd)): --setup cmd.
    pub setup: Option<Option<String>>,
    pub agent: Option<bool>,
    /// A PR's head as the asker saw it: refuse to create from any other.
    pub expect_head: Option<String>,
    /// A branch as the asker saw origin: Some(true) it had it (the worktree
    /// tracks it), Some(false) it didn't. Created only while that still holds.
    pub expect_tracking: Option<bool>,
}

const BAD_NAME: &str = "Use letters, numbers, dot, dash or underscore; / separates a prefix (hotfix/REEF-140)";

fn plan_create(repo: &Repo, input: &str, opts: &CreateOpts) -> Res<Plan> {
    let root = repo.root.as_str();
    let list = worktrees(root);
    let p = parse_input(input);
    let (kind, branch, folder, issue) = match p {
        Input::Path(path) => {
            // The main checkout (a palette row too): its own tab.
            if path == root {
                let b = git(&["symbolic-ref", "--quiet", "--short", "HEAD"], root, 5000).stdout.trim().to_string();
                let b = (!b.is_empty()).then_some(b);
                return Ok(Plan {
                    kind: "worktree",
                    branch: b.clone(),
                    folder: repo.name.clone(),
                    dir: root.into(),
                    base: None,
                    pr: None,
                    tracks: false,
                    existing: Some((root.into(), repo.name.clone(), b)),
                });
            }
            let Some(w) = list.iter().find(|x| x.path == path) else { return Err(Error::wt(format!("No worktree at {path}"))) };
            return Ok(Plan {
                kind: "worktree",
                branch: w.branch.clone(),
                folder: w.label.clone(),
                dir: w.path.clone(),
                base: None,
                pr: None,
                tracks: false,
                existing: Some((w.path.clone(), w.label.clone(), w.branch.clone())),
            });
        }
        Input::Pr(n) => {
            let cached =
                read_cache(&prs_name(root)).and_then(|c| arr(&c, "list").iter().find(|x| x.get("number").and_then(Value::as_f64) == Some(n as f64)).cloned());
            let pr = match cached {
                Some(p) => p,
                None => pr_view(root, n)?,
            };
            let branch = s(&pr, "headRefName").unwrap_or("").to_string();
            let folder = branch.rsplit('/').next().unwrap_or("").to_string();
            let dir = join(&join(root, ".worktrees"), &folder);
            let on = list.iter().find(|w| w.branch.as_deref() == Some(branch.as_str()));
            if on.is_none() {
                if let Some(clash) = list.iter().find(|w| w.path == dir) {
                    return Err(Error::wt(format!(".worktrees/{folder} already holds {}", clash.branch.as_deref().unwrap_or("a detached checkout"))));
                }
            }
            let base = opts
                .base
                .clone()
                .unwrap_or_else(|| format!("{REMOTE}/{}", pr.get("baseRefName").map(rexmods::util::js_string).unwrap_or_else(|| "undefined".into())));
            return Ok(Plan {
                kind: "pr",
                branch: Some(branch),
                folder,
                dir,
                base: Some(base),
                tracks: false,
                existing: on.map(|w| (w.path.clone(), w.label.clone(), w.branch.clone())),
                pr: Some(pr),
            });
        }
        Input::Issue(id) => ("issue", id.clone(), id.clone(), Some(id)),
        Input::Branch(name) => {
            let Some((b, f)) = parse_name(&name) else { return Err(Error::wt(BAD_NAME)) };
            ("branch", b, f, None)
        }
    };
    let dir = join(&join(root, ".worktrees"), &folder);
    let in_folder = list.iter().find(|w| w.path == dir);
    if let Some(w) = in_folder {
        if w.branch.as_deref() != Some(branch.as_str()) {
            return Err(Error::wt(format!(".worktrees/{folder} already holds {}, not {branch}", w.branch.as_deref().unwrap_or("a detached checkout"))));
        }
    }
    let existing = in_folder.or_else(|| list.iter().find(|w| w.branch.as_deref() == Some(branch.as_str())));
    let mut base = opts.base.clone();
    if base.is_none() && existing.is_none() {
        if let Some(id) = &issue {
            if let Some(project) = issue_project(id) {
                base = flight_base(root, &project);
            }
        }
    }
    let base = match base {
        Some(b) => Some(b),
        None if existing.is_some() => None,
        None => Some(default_base(root)),
    };
    // A typed branch origin already has (and nothing here has): its work is
    // the branch's, so the worktree tracks it instead of starting a new one.
    let tracks = kind == "branch" && existing.is_none() && !local_branch(root, &branch) && origin_has(root, &branch);
    if let Some(want) = opts.expect_tracking.filter(|w| *w != tracks && existing.is_none()) {
        return Err(Error::wt(if want {
            format!("origin has no {branch} any more; refresh and look again")
        } else {
            format!("origin has {branch} now (this list was made before); refresh and look again")
        }));
    }
    Ok(Plan {
        kind,
        branch: Some(branch),
        folder,
        dir,
        base,
        pr: None,
        tracks,
        existing: existing.map(|w| (w.path.clone(), w.label.clone(), w.branch.clone())),
    })
}

/// -> { path, branch, base, created, startCommand, label, repo, guessedSetup }.
pub fn create(repo: &Repo, input: &str, opts: &CreateOpts) -> Res<Value> {
    let root = repo.root.as_str();
    remember_repo(root, None);
    let mut p = plan_create(repo, input, opts)?;
    let out = |p: &Plan, created: bool| {
        json!({ "path": p.dir, "branch": p.branch, "base": p.base, "created": created, "tracks": p.tracks && created, "startCommand": null,
            "label": folder_label(&p.dir, root), "repo": { "root": root, "name": repo.name } })
    };
    if let Some((path, label, branch)) = &p.existing {
        let mut o = out(&p, false);
        o["path"] = json!(path);
        o["label"] = json!(label);
        o["base"] = json!(recorded_base(root, branch.as_deref()));
        return Ok(o);
    }
    if exists(&p.dir) {
        return Err(Error::wt(format!(".worktrees/{} exists but isn't a worktree of {}; move it away first", p.folder, repo.name)));
    }
    let branch = p.branch.clone().unwrap_or_default();
    if git(&["check-ref-format", "--branch", &branch], root, 5000).code != 0 {
        return Err(Error::wt(format!("\"{branch}\" isn't a valid branch name")));
    }
    ensure_excluded(root, &repo.git_dir, &p.folder);
    let fail = |stderr: &str| {
        let e = stderr.trim();
        Error::wt(if e.is_empty() { "git worktree add failed".to_string() } else { e.to_string() })
    };
    if p.kind == "pr" {
        add_pr_worktree(root, &p.dir, p.pr.as_ref().unwrap(), opts.expect_head.as_deref())?;
        record_base(root, &branch, p.base.as_deref().unwrap_or(""));
    } else if p.tracks {
        // origin's branch, as it is now; its work lands where the repo's does.
        let base = p.base.clone().unwrap_or_default();
        fetch_base(root, &format!("{REMOTE}/{branch}"))?;
        record_base(root, &branch, &base);
        let add = git(&["worktree", "add", "--track", "-b", &branch, &p.dir, &format!("{REMOTE}/{branch}")], root, GIT_TIMEOUT);
        if add.code != 0 {
            forget_base(root, &branch);
            return Err(fail(&add.stderr));
        }
    } else if local_branch(root, &branch) {
        // The branch is already here (not in a worktree): check it out as it is.
        let add = git(&["worktree", "add", &p.dir, &branch], root, GIT_TIMEOUT);
        if add.code != 0 {
            return Err(fail(&add.stderr));
        }
        p.base = recorded_base(root, Some(&branch));
    } else {
        let base = p.base.clone().unwrap_or_default();
        fetch_base(root, &base)?;
        // The base first: a run cut short right after the add still has it.
        record_base(root, &branch, &base);
        // --no-track: the base isn't where this branch gets pushed.
        let add = git(&["worktree", "add", "--no-track", "-b", &branch, &p.dir, &base], root, GIT_TIMEOUT);
        if add.code != 0 {
            forget_base(root, &branch);
            return Err(fail(&add.stderr));
        }
    }
    let after = after_for(root);
    let guessed = guess_setup(root);
    if opts.env.unwrap_or_else(|| truthy(after.get("env"))) {
        copy_env(root, &p.dir, &env_files(root));
    }
    let setup: Option<String> = match &opts.setup {
        Some(None) => None,
        Some(Some(cmd)) => Some(cmd.clone()),
        None if truthy(after.get("setup")) => {
            let cmd = after.get("cmd").filter(|c| truthy(Some(c))).map(rexmods::util::js_string);
            cmd.or_else(|| (!guessed.is_empty()).then(|| guessed.clone()))
        }
        None => None,
    };
    let agent = opts.agent.unwrap_or_else(|| truthy(after.get("agent")));
    let mut o = out(&p, true);
    o["startCommand"] = json!(start_command(setup.as_deref(), agent));
    o["guessedSetup"] = json!(guessed);
    Ok(o)
}
