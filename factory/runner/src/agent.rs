//! Factory agent definitions: the front matter of a plugin's `*.agent.md` files.
//!
//! The `agent-routing` check reads them to report every problem it finds, and the runner reads
//! them the same way to render a step's draft check only for an agent that can run commands.

use std::path::{Path, PathBuf};

/// Built-in Copilot tool groups an agent definition can grant.
pub const TOOLS: [&str; 5] = ["read", "search", "edit", "shell", "web"];

/// Front matter fields an agent definition can set.
pub const FIELDS: [&str; 2] = ["description", "tools"];

/// A problem in an agent definition: its kind, `field` or `tools`, and a message that names
/// the definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// `field` for a field the definition sets or lacks, `tools` for its tools.
    pub kind: &'static str,
    /// What is wrong, naming the definition.
    pub message: String,
}

/// An agent definition's front matter as read, with each problem found in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Definition {
    /// The `description`, or empty when it sets none.
    pub description: String,
    /// The tools `tools: [a, b]` grants, or `None` when the definition doesn't list them in
    /// that form.
    pub tools: Option<Vec<String>>,
    /// Each problem, in the order the reader finds them.
    pub problems: Vec<Problem>,
}

impl Definition {
    /// Whether the definition grants `shell`, the tool that runs commands. A definition without
    /// problems lists its tools.
    #[must_use]
    pub fn runs_commands(&self) -> bool {
        self.tools
            .as_ref()
            .is_some_and(|tools| tools.iter().any(|tool| tool == "shell"))
    }
}

/// Where agent `agent`'s definition is in the plugin directory `plugin`.
#[must_use]
pub fn file(plugin: &Path, agent: &str) -> PathBuf {
    plugin
        .join("com.github.copilot")
        .join("agents")
        .join(format!("{}.agent.md", agent.to_lowercase()))
}

/// The instructions in a definition's `text`: what follows its front matter.
#[must_use]
pub fn instructions(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    parts(&text).1.trim().to_owned()
}

/// The front matter of a definition's `text` and what follows it. A text without front matter
/// is all instructions.
fn parts(text: &str) -> (&str, &str) {
    text.strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .unwrap_or(("", text))
}

fn unquote(value: &str) -> &str {
    let value = value.trim();
    value
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(value)
}

/// Reads the front matter of definition `name`'s `text`.
///
/// It sets `description` and a one-line `tools: [a, b]` of grants from [`TOOLS`], the only
/// fields it may set. A field of another name, `tools` in another form or absent, a grant
/// outside [`TOOLS`], and an absent or empty `description` are problems. Without a `tools`
/// list the description goes unchecked.
#[must_use]
pub fn read(name: &str, text: &str) -> Definition {
    let text = text.replace("\r\n", "\n");
    let (front, _) = parts(&text);
    let mut definition = Definition::default();
    let mut problem = |kind, message| definition.problems.push(Problem { kind, message });
    let mut description = String::new();
    let mut tools = None;
    for line in front.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if line.starts_with(char::is_whitespace) {
            continue;
        }
        match key {
            "description" => unquote(value).clone_into(&mut description),
            "tools" => tools = Some(value.trim()),
            _ => problem(
                "field",
                format!(
                    "{name} sets {key}; agent definitions set only {}",
                    FIELDS.join(" and ")
                ),
            ),
        }
    }
    let list = tools.and_then(|list| list.strip_prefix('[')?.strip_suffix(']'));
    let Some(list) = list else {
        problem(
            "tools",
            format!("{name} must list its tools, such as tools: [read, search]"),
        );
        definition.description = description;
        return definition;
    };
    let granted: Vec<String> = list
        .split(',')
        .map(unquote)
        .filter(|tool| !tool.is_empty())
        .map(str::to_owned)
        .collect();
    for tool in &granted {
        if !TOOLS.contains(&tool.as_str()) {
            problem(
                "tools",
                format!(
                    "{name} grants {tool}; grants are limited to {}",
                    TOOLS.join(", ")
                ),
            );
        }
    }
    if description.is_empty() {
        problem("field", format!("{name} has no description"));
    }
    definition.description = description;
    definition.tools = Some(granted);
    definition
}
