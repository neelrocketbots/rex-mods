// When a worktree's work is over, in the same words for the tab label and
// Cmd-W: a merged or closed PR says so itself (the Linear state next to it
// adds nothing), else a done Linear issue says which done it is. Linear's
// "completed" states have team names ("Accepted" in DUNE), so those read
// "done in Linear (Accepted)"; Canceled and Duplicate say it themselves.
// "clean up" follows once nothing is left uncommitted (or unpushed).
use serde_json::Value;

use crate::util::s;

pub const DONE_TYPES: [&str; 3] = ["completed", "canceled", "duplicate"]; // Linear state types

pub fn issue_done(issue: Option<&Value>) -> bool {
    issue.and_then(|i| s(i, "type")).is_some_and(|t| DONE_TYPES.contains(&t))
}

/// "done in Linear (Accepted)", "Done", "Duplicate", "Canceled"; "" for an
/// issue that isn't done. short (tab labels): any completed state is "done".
pub fn issue_done_words(issue: Option<&Value>, short: bool) -> String {
    let Some(i) = issue.filter(|i| issue_done(Some(i))) else { return String::new() };
    let ty = s(i, "type").unwrap_or("");
    let name = s(i, "state").filter(|x| !x.is_empty()).unwrap_or(ty);
    if ty != "completed" {
        return name.to_string();
    }
    if short {
        return "done".into();
    }
    if name.eq_ignore_ascii_case("done") {
        name.to_string()
    } else {
        format!("done in Linear ({name})")
    }
}

/// A PR state ("MERGED", "merged", "CLOSED", …) that ends the work.
pub fn pr_done(state: Option<&str>) -> bool {
    state.is_some_and(|s| s.eq_ignore_ascii_case("merged") || s.eq_ignore_ascii_case("closed"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn issue_done_words_states() {
        let dune_360 = json!({ "id": "DUNE-360", "state": "Accepted", "type": "completed" });
        let moss_444 = json!({ "id": "MOSS-444", "state": "Duplicate", "type": "duplicate" });
        let kite_47 = json!({ "id": "KITE-47", "state": "In Review", "type": "started" });
        assert_eq!(issue_done_words(Some(&dune_360), false), "done in Linear (Accepted)");
        assert_eq!(issue_done_words(Some(&json!({ "state": "Done", "type": "completed" })), false), "Done");
        assert_eq!(issue_done_words(Some(&moss_444), false), "Duplicate");
        assert_eq!(issue_done_words(Some(&json!({ "state": "Canceled", "type": "canceled" })), false), "Canceled");
        assert_eq!(issue_done_words(Some(&kite_47), false), "");
        assert_eq!(issue_done_words(None, false), "");
        assert_eq!([issue_done(Some(&dune_360)), issue_done(Some(&kite_47))], [true, false]);
        assert_eq!(
            [pr_done(Some("MERGED")), pr_done(Some("closed")), pr_done(Some("OPEN")), pr_done(Some("draft")), pr_done(None)],
            [true, true, false, false, false]
        );
    }
}
