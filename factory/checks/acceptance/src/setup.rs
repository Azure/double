//! The setup a service page's demonstrations replay under. Setup runs no command: each entry
//! assigns a literal value to a variable that a demonstration on the page expands, so whatever
//! changes how a demonstration behaves shows on the page. The prompts check reads the same rules
//! for the docs output, and the acceptance check's replay passes only these variables to the
//! container that runs the demonstrations.

use std::collections::BTreeMap;

/// Variables the replay sets itself, so setup can't choose them.
const OWNED: [&str; 3] = ["HOME", "PATH", "PWD"];

/// The variable and value `command` assigns, when it is `NAME=value` or `export NAME=value` with
/// an upper-case name and a value of letters, digits, and `._:/@%+,=-` only, so the shell reads
/// it as it is written, with no expansion, quoting, or second command.
fn assignment(command: &str) -> Option<(&str, &str)> {
    let rest = command.strip_prefix("export ").unwrap_or(command);
    let (name, value) = rest.split_once('=')?;
    let mut letters = name.chars();
    let named = letters.next().is_some_and(|c| c.is_ascii_uppercase())
        && letters.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    let literal = value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "._:/@%+,=-".contains(c));
    (named && literal).then_some((name, value))
}

/// Whether `command` expands the variable `name`, as `$NAME` or `${NAME...}`.
fn expands(command: &str, name: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    ["$", "${"].iter().any(|prefix| {
        let reference = format!("{prefix}{name}");
        command
            .match_indices(&reference)
            .any(|(at, _)| !command[at + reference.len()..].starts_with(word))
    })
}

/// The variables `setup` gives the `demonstrations`, or why each entry that isn't allowed isn't.
/// An entry must assign a literal value to a variable the replay doesn't set itself and that a
/// demonstration expands.
pub fn environment(
    setup: &[String],
    demonstrations: &[String],
) -> Result<BTreeMap<String, String>, Vec<String>> {
    let mut variables = BTreeMap::new();
    let mut refused = Vec::new();
    for command in setup {
        match assignment(command) {
            None => refused.push(format!(
                "`{command}` isn't an assignment of a literal value, NAME=value"
            )),
            Some((name, _)) if OWNED.contains(&name) => {
                refused.push(format!("`{command}` sets {name}, which the replay sets"));
            }
            Some((name, _)) if !demonstrations.iter().any(|shown| expands(shown, name)) => {
                refused.push(format!(
                    "`{command}` sets {name}, which no demonstration on the page expands"
                ));
            }
            Some((name, value)) => {
                variables.insert(name.to_owned(), value.to_owned());
            }
        }
    }
    if refused.is_empty() {
        Ok(variables)
    } else {
        Err(refused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|&item| item.to_owned()).collect()
    }

    #[test]
    fn literal_assignments_a_demonstration_expands_pass() {
        let setup = strings(&[
            "export ENDPOINT=http://127.0.0.1:8080",
            "GROUP=contoso-test-rg",
        ]);
        let shown = strings(&["curl -s \"$ENDPOINT/groups/${GROUP}?api-version=1\""]);
        let variables = environment(&setup, &shown).unwrap();
        assert_eq!(variables["ENDPOINT"], "http://127.0.0.1:8080");
        assert_eq!(variables["GROUP"], "contoso-test-rg");
    }

    #[test]
    fn setup_that_runs_a_command_or_sets_a_hidden_variable_is_refused() {
        let shown = strings(&["curl -s -X GET \"$ENDPOINT/a\""]);
        for command in [
            "printf 'silent\\n' > \"$HOME/.curlrc\"",
            "export ENDPOINT=$(cat /tmp/x)",
            "export ENDPOINT='http://127.0.0.1:8080'",
            "export ENDPOINT=http://127.0.0.1:8080; touch x",
            "export PYTHONPATH=/tmp/site",
            "export ENDPOINTS=http://127.0.0.1:8080",
            "export HOME=/tmp",
            "export endpoint=http://127.0.0.1:8080",
        ] {
            let refused = environment(&strings(&[command]), &shown).unwrap_err();
            assert_eq!(refused.len(), 1, "{command}: {refused:?}");
        }
    }
}
