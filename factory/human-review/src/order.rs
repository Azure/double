//! The order in which a person decides pull requests: customer requests first, then the ones that
//! block the most others, then the oldest.
use crate::github::Open;
use std::collections::BTreeSet;

/// How many people outside the project opened the issues that `pull` closes.
pub(crate) fn customers(pull: &Open) -> usize {
    let authors: BTreeSet<&str> = pull
        .closing_issues_references
        .nodes
        .iter()
        .filter(|issue| !maintains(&issue.author_association))
        .filter_map(|issue| issue.author.as_ref())
        .filter(|author| author.kind != "Bot")
        .map(|author| author.login.as_str())
        .collect();
    authors.len()
}

/// How many of the open `pulls` are stacked on `pull`, directly or through others.
pub(crate) fn blocks(pull: &Open, pulls: &[Open]) -> usize {
    let mut above = BTreeSet::new();
    let mut next = vec![pull];
    while let Some(lower) = next.pop() {
        // A fork's branch can't be a base here, but it can have the name of one.
        if lower.is_cross_repository {
            continue;
        }
        for upper in pulls {
            if upper.base_ref_name == lower.head_ref_name
                && upper.number != pull.number
                && above.insert(upper.number)
            {
                next.push(upper);
            }
        }
    }
    above.len()
}

/// Whether someone with `association` to the repository can decide for the project.
pub(crate) fn maintains(association: &str) -> bool {
    matches!(association, "OWNER" | "MEMBER" | "COLLABORATOR")
}
