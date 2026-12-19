//! The final newline rule: a text file ends with a newline when
//! `.editorconfig` sets `insert_final_newline = true` for it.
//!
//! The rule reads the repository's root `.editorconfig` and supports the glob
//! forms it uses: `*`, `?`, and one level of `{a,b}` in a section name without
//! a `/`, which matches a file name in any directory. It rejects any other form
//! rather than guess what it matches.

use std::error::Error;

use super::Finding;

pub(super) const EDITORCONFIG: &str = ".editorconfig";

/// One `[section]` of `.editorconfig` and its `insert_final_newline` value.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Section {
    /// The alternatives a `{a,b}` group expands to, each a glob with `*` and
    /// `?` only.
    globs: Vec<String>,
    insert_final_newline: Option<bool>,
}

/// Reads the sections of an `.editorconfig` file.
pub(super) fn sections(text: &str) -> Result<Vec<Section>, Box<dyn Error>> {
    let mut sections: Vec<Section> = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            sections.push(Section {
                globs: expand(name)?,
                insert_final_newline: None,
            });
        } else if let Some((key, value)) = line.split_once('=') {
            let (key, value) = (key.trim(), value.trim().to_ascii_lowercase());
            if let Some(section) = sections
                .last_mut()
                .filter(|_| key.eq_ignore_ascii_case("insert_final_newline"))
            {
                // `unset` takes back what an earlier section set.
                section.insert_final_newline = match value.as_str() {
                    "true" => Some(true),
                    "false" | "unset" => Some(false),
                    _ => None,
                };
            }
        }
    }
    Ok(sections)
}

/// Expands one level of `{a,b}` in a section name into its alternatives.
fn expand(name: &str) -> Result<Vec<String>, Box<dyn Error>> {
    let unsupported = || -> Box<dyn Error> {
        format!("{EDITORCONFIG} section [{name}] uses a glob form that cargo xtask lint-content doesn't support; use `*`, `?`, and one `{{a,b}}` group without `/`").into()
    };
    if name.contains(['/', '[', ']', '\\']) || name.contains("**") || name.contains("..") {
        return Err(unsupported());
    }
    let Some((before, rest)) = name.split_once('{') else {
        return if name.contains('}') {
            Err(unsupported())
        } else {
            Ok(vec![name.to_owned()])
        };
    };
    let (choices, after) = rest.split_once('}').ok_or_else(unsupported)?;
    if before.contains('}')
        || !choices.contains(',')
        || choices.contains('{')
        || after.contains(['{', '}'])
    {
        return Err(unsupported());
    }
    Ok(choices
        .split(',')
        .map(|choice| format!("{before}{choice}{after}"))
        .collect())
}

/// Whether a glob with `*` and `?` matches a whole file name, one character at
/// a time.
fn matches(glob: &[char], name: &[char]) -> bool {
    match (glob.split_first(), name.split_first()) {
        (None, None) => true,
        (Some(('*', glob_rest)), _) => {
            matches(glob_rest, name)
                || name
                    .split_first()
                    .is_some_and(|(_, rest)| matches(glob, rest))
        }
        (Some(('?', glob_rest)), Some((_, rest))) => matches(glob_rest, rest),
        (Some((expected, glob_rest)), Some((actual, rest))) => {
            expected == actual && matches(glob_rest, rest)
        }
        _ => false,
    }
}

/// Whether `.editorconfig` asks for a final newline in the file at `path`. The
/// last matching section that sets the property decides.
pub(super) fn required(sections: &[Section], path: &str) -> bool {
    let name: Vec<char> = path.rsplit('/').next().unwrap_or(path).chars().collect();
    sections
        .iter()
        .rev()
        .filter(|section| {
            section
                .globs
                .iter()
                .any(|glob| matches(&glob.chars().collect::<Vec<_>>(), &name))
        })
        .find_map(|section| section.insert_final_newline)
        .unwrap_or(false)
}

/// Checks that a non-empty text file ends with a newline. A file with a NUL
/// byte is binary and is skipped.
pub(super) fn check(path: &str, bytes: &[u8]) -> Option<Finding> {
    if bytes.is_empty() || bytes.contains(&0) || bytes.ends_with(b"\n") {
        return None;
    }
    let line = bytes.split(|&byte| byte == b'\n').count();
    Some(Finding::error(
        path,
        line,
        format!(
            "The file doesn't end with a newline, which {EDITORCONFIG} requires. Add one after the last line."
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = "root = true\n\n[*]\ninsert_final_newline = true\n\n\
                          [*.{bat,cmd}]\nend_of_line = crlf\n\n[*.snap]\ninsert_final_newline = false\n";

    #[test]
    fn the_last_matching_section_that_sets_the_property_decides() {
        let config = sections(CONFIG).unwrap();

        assert!(required(&config, "README.md"));
        assert!(required(&config, "docs/deep/page.md"));
        assert!(required(&config, "build.cmd"));
        assert!(!required(&config, "tests/output.snap"));
        assert!(!required(
            &sections(";[*]\n[*.md]\nindent_size = 2\n").unwrap(),
            "a.md"
        ));
    }

    #[test]
    fn globs_match_whole_file_names() {
        let sections = sections(
            "[*.{rs,toml}]\ninsert_final_newline = true\n[Make?ile]\ninsert_final_newline = true\n",
        )
        .unwrap();

        assert!(required(&sections, "src/main.rs"));
        assert!(required(&sections, "Cargo.toml"));
        assert!(required(&sections, "Makefile"));
        assert!(!required(&sections, "main.rs.orig"));
        assert!(!required(&sections, "Cargo.toml.bak"));
        assert!(!required(&sections, "rs"));
        assert!(!required(&sections, "Makeefile"));
        assert!(required(
            &super::sections("[?.md]\ninsert_final_newline = true\n").unwrap(),
            "\u{e9}.md"
        ));
    }

    #[test]
    fn property_names_ignore_case_and_unset_takes_back_an_earlier_value() {
        let config =
            sections("[*]\nINSERT_FINAL_NEWLINE = TRUE\n[*.snap]\ninsert_final_newline = unset\n")
                .unwrap();

        assert!(required(&config, "notes.md"));
        assert!(!required(&config, "output.snap"));
    }

    #[test]
    fn unsupported_globs_are_rejected() {
        for name in [
            "src/*.rs",
            "**.rs",
            "[ab].rs",
            "*.{a,{b,c}}",
            "*.{rs,{toml}",
            "*.{rs",
            "*.rs}",
            "*.}{rs,toml}",
            "*.{rs}",
            "*.{}",
            "{1..3}.txt",
        ] {
            let error = sections(&format!("[{name}]\ninsert_final_newline = true\n")).unwrap_err();

            assert!(
                error.to_string().contains("doesn't support"),
                "{name}: {error}"
            );
        }
    }

    #[test]
    fn a_text_file_without_a_final_newline_is_reported() {
        let finding = check("notes.txt", b"one\ntwo").unwrap();

        assert_eq!(
            finding.to_string(),
            "error: notes.txt:2: The file doesn't end with a newline, which .editorconfig requires. Add one after the last line."
        );
        assert_eq!(check("notes.txt", b"one\ntwo\n"), None);
        assert_eq!(check("empty.txt", b""), None);
        assert_eq!(check("image.png", b"\x89PNG\0\x01"), None);
    }
}
