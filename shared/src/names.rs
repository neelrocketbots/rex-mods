// Names in branches: the Linear issue ID a branch carries, and the Linear
// project a `flight/<slug>` branch names. Pure, shared by every unit.
use std::collections::HashSet;
use std::sync::RwLock;

// Version-like words (`node-18`, `vue-3`) are not team keys.
const NOT_TEAMS: &[&str] = &[
    "v",
    "ver",
    "version",
    "node",
    "react",
    "vue",
    "angular",
    "next",
    "nuxt",
    "vite",
    "webpack",
    "es",
    "ts",
    "js",
    "py",
    "python",
    "java",
    "php",
    "ruby",
    "go",
    "ios",
    "android",
    "macos",
    "win",
    "utf",
    "iso",
    "rfc",
    "sha",
    "md5",
    "http",
    "tls",
    "ssl",
    "pnpm",
    "npm",
    "yarn",
    "step",
    "phase",
    "part",
    "slice",
    "stage",
    "milestone",
    "day",
    "week",
    "sprint",
    "round",
    "try",
    "attempt",
];

// The workspace's team keys (uppercase), when known: then only those count
// (`http-client-4` and `ws-8.23.1` are no issues). The CLIs set it from
// Linear's team list (cached); unknown (None), any word may be a team.
static TEAMS: RwLock<Option<HashSet<String>>> = RwLock::new(None);

pub type Teams = HashSet<String>;

pub fn set_teams(keys: Option<&[String]>) {
    let list: Vec<String> = keys.unwrap_or(&[]).iter().filter(|k| !k.is_empty()).map(|k| k.to_uppercase()).collect();
    *TEAMS.write().unwrap() = if list.is_empty() { None } else { Some(list.into_iter().collect()) };
}

pub fn known_teams() -> Option<Teams> {
    TEAMS.read().unwrap().clone()
}

fn is_sep(b: u8) -> bool {
    matches!(b, b'/' | b'_' | b'.' | b'-')
}

/// A Linear issue ID anywhere in the branch: <TEAM>-<number> between
/// separators. One written in UPPERCASE wins, else the first one, with the
/// default teams (set_teams).
pub fn linear_id(branch: &str) -> Option<String> {
    let teams = TEAMS.read().unwrap();
    linear_id_with(branch, teams.as_ref())
}

pub fn linear_id_with(branch: &str, teams: Option<&Teams>) -> Option<String> {
    let b = branch.as_bytes();
    let mut found: Vec<(&str, &str)> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !(i == 0 || is_sep(b[i - 1])) || !b[i].is_ascii_alphabetic() {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < b.len() && b[j].is_ascii_alphanumeric() {
            j += 1;
        }
        if j - i > 10 || b.get(j) != Some(&b'-') {
            i += 1;
            continue;
        }
        let mut k = j + 1;
        while k < b.len() && b[k].is_ascii_digit() {
            k += 1;
        }
        let n = k - j - 1;
        if n == 0 || n > 6 || !(k == b.len() || is_sep(b[k])) {
            i += 1;
            continue;
        }
        let team = &branch[i..j];
        let lower = team.to_ascii_lowercase();
        // v1-6-0, V2-1: a version.
        let version = lower.len() > 1 && lower.starts_with('v') && lower[1..].bytes().all(|c| c.is_ascii_digit());
        if !(NOT_TEAMS.contains(&lower.as_str()) || version || teams.is_some_and(|t| !t.contains(&team.to_ascii_uppercase()))) {
            found.push((team, &branch[j + 1..k]));
        }
        i = k;
    }
    let pick = found.iter().find(|(t, _)| *t == t.to_ascii_uppercase() && t.bytes().any(|c| c.is_ascii_uppercase())).or(found.first())?;
    Some(format!("{}-{}", pick.0.to_ascii_uppercase(), pick.1))
}

/// Words that say little in a name ("and", "the"), left out to shorten one.
pub const FILLER: [&str; 10] = ["and", "the", "a", "an", "of", "for", "to", "in", "on", "with"];

pub fn is_filler(w: &str) -> bool {
    FILLER.contains(&w.to_lowercase().as_str())
}

pub fn drop_filler<S: AsRef<str>>(words: &[S]) -> Vec<String> {
    words.iter().map(|w| w.as_ref()).filter(|w| !w.is_empty() && !is_filler(w)).map(String::from).collect()
}

fn is_slug(s: &str) -> bool {
    !s.is_empty() && s.split('-').all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
}

/// A Linear project named by a branch: `flight/<slug>` naming no issue -> slug.
pub fn project_slug<S: AsRef<str>>(branch: &str, prefixes: &[S]) -> Option<String> {
    let teams = TEAMS.read().unwrap();
    project_slug_with(branch, prefixes, teams.as_ref())
}

pub fn project_slug_with<S: AsRef<str>>(branch: &str, prefixes: &[S], teams: Option<&Teams>) -> Option<String> {
    let prefix = prefixes.iter().map(|p| p.as_ref()).find(|p| !p.is_empty() && branch.starts_with(p))?;
    if linear_id_with(branch, teams).is_some() {
        return None;
    }
    let slug = branch[prefix.len()..].to_lowercase();
    is_slug(&slug).then_some(slug)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn teams() -> Teams {
        "API APP BE CON DATA DEVOPS DOCS DUNE DUNE2 DUNESHIP DUNEX ENG FERN FLIGHTS HOT INFRA IT KIT KITE KITX LARK MOBILE MOSS OPAL OPS QA REEF SEC SUP UX"
            .split(' ')
            .map(String::from)
            .collect()
    }

    #[test]
    fn with_the_workspaces_teams_known_only_their_keys_are_issue_ids() {
        let t = teams();
        let no = [
            "other/checkout-redesign-http-client-4",
            "flight/kit-release-v1-6-0",
            "chore/ui-flight-kit-release-v1-6-0-g139126d",
            "dependabot/npm_and_yarn/ws-8.23.1",
            "release-2024",
            "improvement/kit-release-1",
            "feature/product-search-validator-task-1-foundation",
            "flight/new-pricing-3-0",
            "other/uppy-6-upgrade",
            "flight/channel-connection-2.0",
            "FLIGHT-23144_23-Refund-Request-Initiating-Customer_Sam",
        ];
        for b in no {
            assert_eq!(linear_id_with(b, Some(&t)), None, "{b}");
        }
        assert_eq!(linear_id_with("bugfix/con-54-custom-coupon-creation-reaches-api-with-rejected-name", Some(&t)).as_deref(), Some("CON-54"));
        assert_eq!(linear_id_with("hotfix/fern-399-harden-bootstrap-handler-superstruct-validate-the-dev", Some(&t)).as_deref(), Some("FERN-399"));
        assert_eq!(linear_id_with("hotfix/DUNEX-373-coupon-http-paywall-empty-plan", Some(&t)).as_deref(), Some("DUNEX-373"));
        assert_eq!(linear_id_with("bugfix/LARK-355", Some(&t)).as_deref(), Some("LARK-355"));
        assert_eq!(linear_id_with("KITE-44", Some(&t)).as_deref(), Some("KITE-44"));
    }

    #[test]
    fn teams_unknown_versions_are_still_not_ids() {
        assert_eq!(linear_id_with("flight/kit-release-v1-6-0", None), None);
        assert_eq!(linear_id_with("chore/ui-flight-kit-release-v1-6-0-g139126d", None), None);
        assert_eq!(linear_id_with("hotfix/reef-1138-title", None).as_deref(), Some("REEF-1138"));
    }

    #[test]
    fn a_flight_branch_whose_words_only_look_like_an_id_still_names_its_project() {
        let t = teams();
        assert_eq!(project_slug_with("flight/kit-release-v1-6-0", &["flight/"], Some(&t)).as_deref(), Some("kit-release-v1-6-0"));
        assert_eq!(project_slug_with("flight/new-pricing-3-0", &["flight/"], Some(&t)).as_deref(), Some("new-pricing-3-0"));
        assert_eq!(project_slug_with("flight/con-54-x", &["flight/"], Some(&t)), None);
    }

    #[test]
    fn set_teams_sets_the_default_the_units_use() {
        let _g = crate::config::tests::ENV.lock().unwrap_or_else(|e| e.into_inner());
        set_teams(Some(&["kite".to_string(), "REEF".to_string()]));
        assert_eq!(linear_id("other/checkout-redesign-http-client-4"), None);
        assert_eq!(linear_id("feature/kite-12-x").as_deref(), Some("KITE-12"));
        set_teams(None);
        assert_eq!(linear_id("other/checkout-redesign-http-client-4").as_deref(), Some("CLIENT-4"), "unknown teams: as before");
    }
}
