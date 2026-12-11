//! Turns the `[workspace.lints]` table of a manifest into compiler lint flags.

use std::error::Error;

use toml::{Table, Value};

const LEVELS: [&str; 4] = ["forbid", "deny", "warn", "allow"];

/// Returns the compiler flags for the `[workspace.lints]` table in `manifest`.
///
/// Flags are ordered by ascending priority, so a group comes before the lints
/// that override it. Cargo's own lints are skipped because the compiler doesn't
/// check them. A manifest without the table yields no flags.
///
/// # Errors
///
/// Returns an error when `manifest` isn't valid TOML or a lint has no valid level.
pub fn compiler_flags(manifest: &str) -> Result<Vec<String>, Box<dyn Error>> {
    let manifest: Table = manifest.parse()?;
    let Some(tools) = manifest
        .get("workspace")
        .and_then(|workspace| workspace.get("lints"))
        .and_then(Value::as_table)
    else {
        return Ok(Vec::new());
    };
    let mut flags = Vec::new();
    for (tool, lints) in tools.iter().filter(|(tool, _)| tool.as_str() != "cargo") {
        let lints = lints
            .as_table()
            .ok_or_else(|| format!("[workspace.lints.{tool}] isn't a table"))?;
        for (name, setting) in lints {
            let (level, priority) = level_and_priority(setting)
                .ok_or_else(|| format!("lint {tool}.{name} has no valid level"))?;
            let lint = if tool == "rust" {
                name.clone()
            } else {
                format!("{tool}::{name}")
            };
            flags.push((priority, format!("--{level}={lint}")));
        }
    }
    flags.sort_by_key(|(priority, _)| *priority);
    Ok(flags.into_iter().map(|(_, flag)| flag).collect())
}

fn level_and_priority(setting: &Value) -> Option<(&str, i64)> {
    let (level, priority) = match setting {
        Value::String(level) => (level.as_str(), 0),
        Value::Table(table) => (
            table.get("level")?.as_str()?,
            table.get("priority").map_or(Some(0), Value::as_integer)?,
        ),
        _ => return None,
    };
    LEVELS.contains(&level).then_some((level, priority))
}

#[cfg(test)]
mod tests {
    use super::compiler_flags;

    #[test]
    fn groups_with_lower_priority_come_first() {
        let manifest = r#"
            [workspace.lints.rust]
            unsafe_code = "forbid"

            [workspace.lints.clippy]
            unwrap_used = "deny"
            pedantic = { level = "warn", priority = -1 }
            module_name_repetitions = { level = "allow" }
        "#;

        assert_eq!(
            compiler_flags(manifest).unwrap(),
            [
                "--warn=clippy::pedantic",
                "--allow=clippy::module_name_repetitions",
                "--deny=clippy::unwrap_used",
                "--forbid=unsafe_code",
            ]
        );
    }

    #[test]
    fn lint_without_valid_level_is_rejected() {
        let manifest = r#"
            [workspace.lints.clippy]
            unwrap_used = "sometimes"
        "#;

        let error = compiler_flags(manifest).unwrap_err();
        assert_eq!(
            error.to_string(),
            "lint clippy.unwrap_used has no valid level"
        );
    }
}
