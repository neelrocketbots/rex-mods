use super::*;

#[test]
fn the_cleanup_confirm_names_the_worktrees_and_what_is_skipped() {
    let plan = json!({ "remove": [{ "label": "MOSS-433" }, { "label": "KITE-44" }], "skip": [{ "label": "MOSS-445", "why": "2 uncommitted changes" }] });
    let c = cleanup_confirm(&plan, false);
    assert_eq!(c["title"], "Remove 2 merged worktrees?");
    assert_eq!(c["item"], "MOSS-433, KITE-44");
    assert!(c["subtitle"].as_str().unwrap().starts_with("skips MOSS-445 (2 uncommitted"), "{c}");
    let phone = cleanup_confirm(&plan, true);
    assert!(phone["item"].as_str().unwrap().chars().count() <= 24 && phone["subtitle"].as_str().unwrap().chars().count() <= 30);
    let one = cleanup_confirm(&json!({ "remove": [{ "label": "MOSS-433" }], "skip": [] }), false);
    assert_eq!((one["title"].as_str(), one["subtitle"].as_str()), (Some("Remove MOSS-433?"), Some("worktrees, branches and tabs")));
}

// Audit 6: All merged with nothing that can go says why each one stays.
#[test]
fn nothing_to_clean_up_says_why_each_merged_one_stays() {
    assert_eq!(nothing_words(&json!({ "skip": [] })), "Nothing to clean up");
    let v = json!({ "skip": [{ "label": "M-DIRTY", "why": "1 uncommitted change" }, { "label": "M-RUNNING", "why": "running: sleep (42)" }] });
    assert_eq!(nothing_words(&v), "Nothing to clean up · kept M-DIRTY (1 uncommitted change), M-RUNNING (running: sleep (42))");
}

#[test]
fn a_worktree_that_would_lose_anything_is_refused_with_the_reason() {
    let clean = json!({ "label": "MOSS-433", "dirty": [], "unpushed": 0, "running": [], "locked": null });
    assert_eq!(refusal(&clean), None);
    let dirty = json!({ "label": "MOSS-433", "dirty": ["a.ts", "b.ts"], "unpushed": 0, "running": [] });
    assert_eq!(refusal(&dirty).as_deref(), Some("MOSS-433 has 2 uncommitted files · commit or stash them first"));
    let one = json!({ "label": "X", "dirty": ["a"], "unpushed": 0 });
    assert_eq!(refusal(&one).as_deref(), Some("X has 1 uncommitted file · commit or stash it first"));
    assert!(refusal(&json!({ "label": "X", "dirty": [], "unpushed": 3 })).unwrap().contains("3 unpushed commits"));
    assert!(refusal(&json!({ "label": "X", "dirty": [], "unpushed": null })).unwrap().contains("couldn't tell"));
    assert!(refusal(&json!({ "label": "X", "dirty": [], "unpushed": 0, "running": [{ "pid": 1, "name": "vite" }] })).unwrap().contains("running"));
    assert!(refusal(&json!({ "label": "X", "dirty": [], "unpushed": 0, "running": [], "locked": "" })).unwrap().contains("locked"));
}
