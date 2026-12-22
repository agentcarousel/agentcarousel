use super::{Candidate, Value};
use crate::cli::framework::discover::{CODE_BRANCH, CODE_FORMAT};
use regex::Regex;
use std::{collections::BTreeSet, sync::LazyLock};

// A line can contain multiple branches. Show the reviewer all unlinked reply
// requirements at that location without assigning any of them to the check.
pub(super) fn link_suggestions(
    candidate: &Candidate,
    register: &Value,
    lines: &[String],
    reply: &str,
) -> Vec<String> {
    static IGNORE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)^ignore everything starting with "([^"]+)""#).unwrap());
    let Some(requirements) = register["requirements"].as_array() else {
        return vec![];
    };
    let linked = |r: &Value| {
        candidate
            .links
            .iter()
            .any(|l| l.method == "equals" && l.index == 0 && r["id"] == l.requirement)
    };
    let cites = |r: &Value, loc: &str| {
        r["observation"] == "reply"
            && r["sources"]
                .as_array()
                .is_some_and(|sources| sources.iter().any(|s| s == loc))
    };
    let sentences = lines
        .iter()
        .filter_map(|line| line.split_once(' '))
        .flat_map(|(loc, text)| text.split(". ").map(move |s| (loc, s.trim())));
    if !sentences.clone().any(|(loc, s)| {
        CODE_FORMAT.is_match(s) && requirements.iter().any(|r| linked(r) && cites(r, loc))
    }) {
        return vec![];
    }

    let mut suggestions = BTreeSet::new();
    for (loc, sentence) in sentences {
        let reason = if let Some(branch) = CODE_BRANCH.captures(sentence) {
            let code = &branch[1];
            if branch.get(2).is_some() && reply.split_whitespace().next() == Some(code) {
                format!("Check the condition and calculated or variable text after {code}")
            } else if branch.get(2).is_none() && reply == code {
                format!("Check which condition selects {code} and whether it takes priority")
            } else {
                continue;
            }
        } else if let Some(marker) = IGNORE.captures(sentence) {
            if !candidate.messages.iter().any(|m| {
                m.role == "user"
                    && m.content
                        .split_once(&marker[1])
                        .is_some_and(|(_, tail)| !tail.trim().is_empty())
            }) {
                continue;
            }
            "Check whether this case tests ignoring the marked input".to_owned()
        } else {
            continue;
        };
        let ids = requirements
            .iter()
            .filter(|r| cites(r, loc) && !linked(r))
            .filter_map(|r| r["id"].as_str())
            .collect::<Vec<_>>();
        if !ids.is_empty() {
            suggestions.insert(format!("{reason} at {loc}. Compare the current equals link with {} on this line. Keep it if testing format alone.", ids.join(", ")));
        }
    }
    suggestions.into_iter().collect()
}
