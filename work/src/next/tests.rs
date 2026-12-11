use super::*;

fn st(pr: Value, ahead: u64, dirty: u64) -> Value {
    json!({ "branch": "MOSS-438", "git": { "ahead": ahead, "behind": 0, "dirty": dirty }, "pr": pr })
}
fn open(decision: Value, checks: Value) -> Value {
    json!({ "state": "OPEN", "number": 912, "base": "main", "decision": decision, "isDraft": false, "reviews": [], "statusCheckRollup": checks })
}
fn green() -> Value {
    json!([{ "__typename": "CheckRun", "conclusion": "SUCCESS", "name": "unit", "status": "COMPLETED" }])
}
fn red() -> Value {
    json!([{ "__typename": "CheckRun", "conclusion": "FAILURE", "name": "lint", "status": "COMPLETED", "detailsUrl": "https://github.com/a/b/actions/runs/1/job/2" }])
}

#[test]
fn the_first_state_that_holds_wins() {
    let behind = json!({ "base": "main", "behind": 12 });
    // 1 merged and clean (even behind)
    assert_eq!(of(Some(&st(json!({ "state": "MERGED" }), 0, 0)), Some(&behind)), Next::Remove);
    // merged but dirty or ahead: nothing is offered
    assert_eq!(of(Some(&st(json!({ "state": "MERGED" }), 0, 2)), None), Next::None);
    assert_eq!(of(Some(&st(json!({ "state": "MERGED" }), 1, 0)), None), Next::None);
    // 2 failing CI beats behind
    assert_eq!(of(Some(&st(open(json!(null), red()), 1, 0)), Some(&behind)), Next::None);
    // 3 behind the base
    assert_eq!(of(Some(&st(open(json!(null), green()), 1, 0)), Some(&behind)), Next::Sync { behind: 12, base: "main".into() });
    // 4 approved and green
    assert_eq!(of(Some(&st(open(json!("APPROVED"), green()), 1, 0)), Some(&json!({ "base": "main", "behind": 0 }))), Next::Ready);
    // approved but still running: no step
    let pending = json!([{ "__typename": "CheckRun", "name": "unit", "status": "IN_PROGRESS" }]);
    assert_eq!(of(Some(&st(open(json!("APPROVED"), pending), 1, 0)), None), Next::None);
    // 5 no PR, ahead
    assert_eq!(of(Some(&st(json!(null), 3, 0)), Some(&json!({ "base": "main", "behind": 0 }))), Next::Create { ahead: 3, base: "main".into() });
    assert_eq!(of(Some(&st(json!(null), 0, 0)), None), Next::None, "nothing committed");
    assert_eq!(of(None, None), Next::None);
}

#[test]
fn the_category_detail_announces_the_step() {
    assert_eq!(detail(&Next::Create { ahead: 3, base: "main".into() }).as_deref(), Some("↑3 · no PR"));
    assert_eq!(detail(&Next::Sync { behind: 12, base: "main".into() }).as_deref(), Some("↓12 · sync"));
    assert_eq!(detail(&Next::Ready).as_deref(), Some("ready"));
    assert_eq!(detail(&Next::Remove).as_deref(), Some("merged"));
    assert_eq!(detail(&Next::None), None);
    for n in [Next::Create { ahead: 99_999, base: "x".into() }, Next::Sync { behind: 99_999, base: "x".into() }] {
        assert!(detail(&n).unwrap().chars().count() <= crate::rows::TOP_DETAIL);
    }
}
