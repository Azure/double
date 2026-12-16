//! Reads the `[workspace.lints]` table of a manifest.

use std::collections::BTreeSet;
use std::error::Error;

use toml::{Table, Value};

const LEVELS: [&str; 4] = ["forbid", "deny", "warn", "allow"];

/// One entry of `[workspace.lints]`, with the lint named as the compiler names it.
struct Setting {
    lint: String,
    level: String,
    priority: i64,
}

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
    let mut settings = settings(manifest)?;
    settings.sort_by_key(|setting| setting.priority);
    Ok(settings
        .into_iter()
        .map(|setting| format!("--{}={}", setting.level, setting.lint))
        .collect())
}

/// Returns the names of the lints in the `[workspace.lints]` table in `manifest`.
///
/// Compiler lints keep their plain names, and other tools' lints carry the tool
/// prefix, as in `clippy::unwrap_used`. Cargo's own lints are skipped, as in
/// [`compiler_flags`].
///
/// # Errors
///
/// Returns an error when `manifest` isn't valid TOML or a lint has no valid level.
pub fn names(manifest: &str) -> Result<BTreeSet<String>, Box<dyn Error>> {
    Ok(settings(manifest)?
        .into_iter()
        .map(|setting| setting.lint)
        .collect())
}

fn settings(manifest: &str) -> Result<Vec<Setting>, Box<dyn Error>> {
    let manifest: Table = manifest.parse()?;
    let Some(tools) = manifest
        .get("workspace")
        .and_then(|workspace| workspace.get("lints"))
        .and_then(Value::as_table)
    else {
        return Ok(Vec::new());
    };
    let mut settings = Vec::new();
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
            settings.push(Setting {
                lint,
                level: level.to_owned(),
                priority,
            });
        }
    }
    Ok(settings)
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
    use std::collections::BTreeSet;

    use super::{compiler_flags, names};

    #[test]
    fn names_carry_the_tool_prefix_except_compiler_lints() {
        let manifest = r#"
            [workspace.lints.rust]
            unsafe_code = "forbid"

            [workspace.lints.clippy]
            pedantic = { level = "warn", priority = -1 }

            [workspace.lints.cargo]
            implicit_features = "warn"
        "#;

        assert_eq!(
            names(manifest).unwrap(),
            BTreeSet::from(["clippy::pedantic".to_owned(), "unsafe_code".to_owned()])
        );
    }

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
