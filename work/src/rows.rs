// The row grammar, pure: every row's title is the thing itself (a file
// name, "#912 PR title", "MOSS-450 issue title", a worktree), its subtitle
// one piece of context and its detail one state token, each within a
// budget for the Mac and the phone. work cuts, so Rex never has to: names
// and paths in the middle, folders at their start, prose at its end.

/// Characters at most: (title, subtitle, detail).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Budget {
    pub title: usize,
    pub subtitle: usize,
    pub detail: usize,
}

pub const MAC: Budget = Budget { title: 38, subtitle: 44, detail: 7 };
pub const PHONE: Budget = Budget { title: 24, subtitle: 30, detail: 5 };
/// A category's detail at the top: "48 · 2 edited", "✕ 2/14".
pub const TOP_DETAIL: usize = 14;

pub fn budget(phone: bool) -> Budget {
    if phone {
        PHONE
    } else {
        MAC
    }
}

pub fn len(s: &str) -> usize {
    s.chars().count()
}

pub fn now_s() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// How long ago, the way tab labels say it: now, 5m, 3h, 2d.
pub fn age(secs: u64) -> String {
    match secs {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m", secs / 60),
        3600..=86399 => format!("{}h", secs / 3600),
        _ => format!("{}d", secs / 86400),
    }
}

fn take(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn take_last(s: &str, n: usize) -> String {
    let l = len(s);
    s.chars().skip(l.saturating_sub(n)).collect()
}

/// A name or a path, cut in the middle: "SavedCardsPrefer…Panel.test.ts".
/// The end keeps a little more (the extension, the line).
pub fn cut_middle(s: &str, n: usize) -> String {
    if len(s) <= n {
        return s.to_string();
    }
    if n <= 1 {
        return take("…", n);
    }
    let keep = n - 1;
    let tail = keep.div_ceil(2);
    format!("{}…{}", take(s, keep - tail).trim_end(), take_last(s, tail).trim_start())
}

/// A folder, cut at its start: "…/checkout/lib". It prefers to cut at a
/// slash, so what's left is whole folders.
pub fn cut_start(s: &str, n: usize) -> String {
    if len(s) <= n {
        return s.to_string();
    }
    if n <= 1 {
        return take("…", n);
    }
    let rest = take_last(s, n - 1);
    // Whole folders where there is one to cut at (and something left after it).
    if let Some(at) = rest.find('/').filter(|&at| at + 1 < rest.len()) {
        if at > 0 {
            return format!("…{}", &rest[at..]);
        }
    }
    format!("…{rest}")
}

/// Prose (a PR or issue title), cut at its end: the number or key stays.
pub fn cut_end(s: &str, n: usize) -> String {
    if len(s) <= n {
        return s.to_string();
    }
    if n <= 1 {
        return take("…", n);
    }
    format!("{}…", take(s, n - 1).trim_end())
}

/// A state token for a detail: the phone's shorter word where there is one
/// ("review" → "rev"), CI words without their space ("✕ 2/14" → "✕2/14"),
/// cut at the end as a last resort.
pub fn token(t: &str, b: Budget) -> String {
    if len(t) <= b.detail {
        return t.to_string();
    }
    let short = match t {
        "review" => "rev",
        "Review" => "Rev",
        "edited" => "edit",
        "deleted" => "del",
        "merged" => "done",
        "closed" => "shut",
        "screen" => "scr",
        _ => "",
    };
    if !short.is_empty() && len(short) <= b.detail {
        return short.to_string();
    }
    let tight = t.replacen(' ', "", 1);
    if len(&tight) <= b.detail {
        return tight;
    }
    cut_end(t, b.detail)
}

/// "In Progress" → "Doing": a Linear state as one short word.
pub fn state_word(state: &str) -> String {
    match state {
        "In Progress" => "Doing".into(),
        "In Review" => "Review".into(),
        "Backlog" => "Later".into(),
        "Canceled" | "Cancelled" => "Cancel".into(),
        "Duplicate" => "Dup".into(),
        s => s.split_whitespace().last().unwrap_or("").to_string(),
    }
}

/// A file's name as shown: without a leading date (2026-12-11-) and
/// without .md, so "2026-12-11-card-form-validation.md" is
/// "card-form-validation". Code keeps its extension.
pub fn bare_name(file: &str) -> String {
    let mut n = file.to_string();
    for ext in [".md", ".markdown"] {
        if n.len() > ext.len() && n.to_ascii_lowercase().ends_with(ext) {
            n.truncate(n.len() - ext.len());
        }
    }
    let b = n.as_bytes();
    let dated = b.len() > 11
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[7] == b'-'
        && b[8..10].iter().all(u8::is_ascii_digit)
        && b[10] == b'-';
    if dated {
        n = n[11..].to_string();
    }
    n
}

/// A path's folders and file name, relative ("src/state/cards/index.ts" →
/// ["src", "state", "cards"], "index.ts").
fn split(rel: &str) -> (Vec<&str>, &str) {
    let mut parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
    let file = parts.pop().unwrap_or("");
    (parts, file)
}

/// A shown name with `k` parent folders: "cards/index.ts".
fn with_parents(rel: &str, k: usize) -> String {
    let (dirs, file) = split(rel);
    let k = k.min(dirs.len());
    let mut out: Vec<String> = dirs[dirs.len() - k..].iter().map(|d| d.to_string()).collect();
    out.push(bare_name(file));
    out.join("/")
}

/// Each path's title and the folder left for its subtitle: the bare name,
/// with parent folders added while it shares its title with another path
/// of the set ("state/cards/index.ts" and "api/cards/index.ts", "src").
/// Paths are relative to one root.
pub fn display_names(rels: &[String]) -> Vec<(String, String)> {
    let mut k: Vec<usize> = vec![0; rels.len()];
    loop {
        let names: Vec<String> = rels.iter().zip(&k).map(|(r, &k)| with_parents(r, k)).collect();
        let mut grew = false;
        for i in 0..rels.len() {
            let clash = names.iter().enumerate().any(|(j, n)| j != i && *n == names[i]);
            if clash && k[i] < split(&rels[i]).0.len() {
                k[i] += 1;
                grew = true;
            }
        }
        if !grew {
            return rels
                .iter()
                .zip(names)
                .zip(&k)
                .map(|((r, n), &k)| {
                    let dirs = split(r).0;
                    (n, dirs[..dirs.len() - k.min(dirs.len())].join("/"))
                })
                .collect();
        }
    }
}

/// One path's shown name among its siblings (all relative to one root).
#[allow(dead_code)] // the menu names a whole set at once (display_names)
pub fn display_name(rel: &str, siblings: &[String]) -> (String, String) {
    let mut all: Vec<String> = vec![rel.to_string()];
    all.extend(siblings.iter().filter(|s| s.as_str() != rel).cloned());
    display_names(&all).swap_remove(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_keep_the_part_that_tells() {
        let name = "SavedCardsPreferencesSettingsPanel.test.ts";
        let m = cut_middle(name, 30);
        assert_eq!(len(&m), 30);
        assert!(m.starts_with("SavedCardsPre") && m.ends_with("Panel.test.ts") && m.contains('…'), "{m}");
        assert_eq!(cut_middle("short.ts", 30), "short.ts");
        let f = cut_start("src/checkout/components/__tests__", 24);
        assert!(len(&f) <= 24 && f.starts_with("…/") && f.ends_with("__tests__"), "{f}");
        assert_eq!(cut_start("src/checkout/lib", 44), "src/checkout/lib");
        let t = cut_end("#912 Card form validation for saved cards", 33);
        assert_eq!(t, "#912 Card form validation for sa…");
        assert_eq!(len(&t), 33);
        assert_eq!(cut_end("abc", 1), "…");
    }

    #[test]
    fn tokens_fit_the_phone() {
        assert_eq!(token("review", MAC), "review");
        assert_eq!(token("review", PHONE), "rev");
        assert_eq!(token("✕ 2/14", PHONE), "✕2/14");
        assert_eq!(token("✕ 2/14", MAC), "✕ 2/14");
        assert_eq!(token("edited", PHONE), "edit");
        assert!(len(&token("something long", PHONE)) <= 5);
        assert_eq!(state_word("In Progress"), "Doing");
        assert_eq!(state_word("Todo"), "Todo");
    }

    #[test]
    fn ages_read_the_way_labels_do() {
        assert_eq!([age(5), age(90), age(3 * 3600), age(2 * 86400)], ["now", "1m", "3h", "2d"]);
    }

    #[test]
    fn names_drop_dates_and_md_and_lookalikes_get_parents() {
        assert_eq!(bare_name("2026-12-11-card-form-validation.md"), "card-form-validation");
        assert_eq!(bare_name("README.md"), "README");
        assert_eq!(bare_name("index.ts"), "index.ts");
        let rels: Vec<String> =
            ["src/state/cards/index.ts", "src/api/cards/index.ts", "docs/plans/wallets/plan.md", "docs/plans/refunds/plan.md", "src/checkout/lib/expiry.ts"]
                .iter()
                .map(|s| s.to_string())
                .collect();
        let got = display_names(&rels);
        assert_eq!(got[0], ("state/cards/index.ts".into(), "src".into()));
        assert_eq!(got[1], ("api/cards/index.ts".into(), "src".into()));
        assert_eq!(got[2], ("wallets/plan".into(), "docs/plans".into()));
        assert_eq!(got[3], ("refunds/plan".into(), "docs/plans".into()));
        assert_eq!(got[4], ("expiry.ts".into(), "src/checkout/lib".into()));
        assert_eq!(display_name("README.md", &["payments/README.md".into()]).0, "README");
        assert_eq!(display_name("payments/README.md", &["README.md".into()]).0, "payments/README");
    }
}
