// How rows read: ages and change counts. Pure.

const MIN: f64 = 60_000.0;
const HOUR: f64 = 60.0 * MIN;
const DAY: f64 = 24.0 * HOUR;

/// A file's age: "being edited" under 2 minutes, then 5m / 3h / 2d ago.
pub fn age(ms: f64, now: f64) -> String {
    let d = (now - ms).max(0.0);
    if d < 2.0 * MIN {
        "being edited".into()
    } else if d < HOUR {
        format!("{}m ago", (d / MIN).floor())
    } else if d < DAY {
        format!("{}h ago", (d / HOUR).floor())
    } else {
        format!("{}d ago", (d / DAY).floor())
    }
}

/// The same age as one token for a row's detail: "now", "5m", "3h", "2d".
pub fn age_token(ms: f64, now: f64) -> String {
    let a = age(ms, now);
    if a == "being edited" {
        "now".into()
    } else {
        a.trim_end_matches(" ago").to_string()
    }
}

fn counts(added: u64, removed: u64) -> String {
    let mut parts = Vec::new();
    if added > 0 {
        parts.push(format!("+{added}"));
    }
    if removed > 0 {
        parts.push(format!("−{removed}"));
    }
    parts.join(" ")
}

/// "uncommitted · M +12 −3", "uncommitted · A +40", "uncommitted · new"; a
/// file committed on the branch: "committed · +5 −1". Zero counts are left out.
pub fn change_detail(kind: &str, added: u64, removed: u64, branch: bool) -> String {
    let c = counts(added, removed);
    if branch {
        return if c.is_empty() { "committed".into() } else { format!("committed · {c}") };
    }
    if kind == "?" {
        return "uncommitted · new".into();
    }
    let rest = [kind.to_string(), c].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    format!("uncommitted · {rest}")
}

/// A row's icon: prose "document", else "code".
pub fn icon_for(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    let text = ["md", "markdown", "mdx", "txt", "rst", "adoc"].iter().any(|e| lower.ends_with(&format!(".{e}")));
    if text {
        "document"
    } else {
        "code"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn age_being_edited_minutes_hours_days() {
        let now = 1_796_860_800_000.0;
        assert_eq!(age(now - 30_000.0, now), "being edited");
        assert_eq!(age(now - 5.0 * MIN, now), "5m ago");
        assert_eq!(age(now - 3.0 * HOUR, now), "3h ago");
        assert_eq!(age(now - 50.0 * HOUR, now), "2d ago");
    }

    #[test]
    fn change_detail_uncommitted_with_kinds_and_counts_committed_with_counts() {
        assert_eq!(change_detail("M", 12, 3, false), "uncommitted · M +12 −3");
        assert_eq!(change_detail("A", 40, 0, false), "uncommitted · A +40");
        assert_eq!(change_detail("D", 0, 8, false), "uncommitted · D −8");
        assert_eq!(change_detail("R", 0, 0, false), "uncommitted · R");
        assert_eq!(change_detail("?", 0, 0, false), "uncommitted · new");
        assert_eq!(change_detail("", 705, 0, true), "committed · +705");
        assert_eq!(change_detail("", 5, 1, true), "committed · +5 −1");
        assert_eq!(change_detail("", 0, 0, true), "committed");
    }

    #[test]
    fn icon_for_code_text_and_deleted_files_look_different() {
        assert_eq!(icon_for("/r/src/a.ts"), "code");
        assert_eq!(icon_for("/r/docs/plan.md"), "document");
        assert_eq!(icon_for("/r/notes.txt"), "document");
        assert_eq!(icon_for("/r/gone.js"), "code");
    }
}
