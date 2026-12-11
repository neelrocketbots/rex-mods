// Repos with worktrees that Rex terminals are in, for the palette's picker
// when the focused terminal isn't in a repo: every local terminal's folder,
// its repo, kept when it has a .worktrees/ folder. Bounded to ~3 s.
use std::sync::Mutex;

use serde_json::Value;

use rexmods::config::join;
use rexmods::rexcli::{block_cwd, rex_bin};
use rexmods::sys::{exists, now_ms, pool, run, Opts};
use rexmods::util::{arr, s};

use crate::git::repo_of;

pub fn scan_rex_repos(budget_ms: i64) -> Vec<String> {
    let until = now_ms() + budget_ms;
    let ls = run(&rex_bin(), &["block", "ls", "-A", "--json"], Opts::timeout(5000));
    if ls.code != 0 {
        return vec![];
    }
    let Ok(v) = serde_json::from_str::<Value>(&ls.stdout) else { return vec![] };
    let blocks: Vec<&Value> = arr(&v, "blocks")
        .iter()
        .filter(|b| s(b, "creator_name") == Some("com.superlogical.terminal") && rexmods::util::truthy(b.get("session_id")))
        .take(40)
        .collect();
    let roots: Mutex<Vec<String>> = Mutex::new(Vec::new());
    pool(&blocks, 8, |b, _| {
        if now_ms() > until {
            return;
        }
        let str_of = |k: &str| b.get(k).map(rexmods::util::js_string).unwrap_or_default();
        let Some(cwd) = block_cwd(&str_of("session_id"), &str_of("block_id")).filter(|c| !c.is_empty()) else { return };
        if let Ok(repo) = repo_of(&cwd) {
            if exists(&join(&repo.root, ".worktrees")) {
                let mut r = roots.lock().unwrap();
                if !r.contains(&repo.root) {
                    r.push(repo.root);
                }
            }
        }
    });
    roots.into_inner().unwrap()
}
