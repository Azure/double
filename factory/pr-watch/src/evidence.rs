//! Writes the text files that the review agent reads about a pull request.
//!
//! The agent only reads and searches files, so the watcher runs Git for it and writes what Git
//! says as plain text: the diff, the changed files as the head has them, the commits, and, for a
//! re-review, what the fix changed. docs/factory/workflows/pr-review.md describes each file.
//!
//! Each part says at its start whether it is complete, with the files whose changes it doesn't
//! show, and each changed file whose content isn't there has a note that says why, so the review
//! can name what it didn't check. Long lines continue on the next line, and characters that a
//! screen doesn't show are written as escapes.
use crate::process;
use std::{
    collections::BTreeSet,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

/// The workflow's inputs that hold these files, in the order [`write()`] returns them.
pub(crate) const INPUTS: [&str; 4] = ["diff", "files", "commits", "fix"];

/// The most bytes of one Git answer, or of the files' content together, that a file holds.
const LONGEST: usize = 4 * 1024 * 1024;

/// The most bytes of one changed file's content.
const LONGEST_FILE: usize = 512 * 1024;

/// The most characters of a line. Agent programs cut longer lines when they read a file.
const WIDEST: usize = 1000;

/// The mode of a submodule, which has a commit in place of content.
const SUBMODULE: &str = "160000";

/// What Git reads with: no settings or attributes of the machine or the user, which can change
/// its output or start other programs, and paths taken as they are.
const PLAIN: [(&str, &str); 7] = [
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_CONFIG_COUNT", "1"),
    ("GIT_CONFIG_KEY_0", "core.attributesFile"),
    ("GIT_CONFIG_VALUE_0", "/dev/null"),
    ("GIT_ATTR_NOSYSTEM", "1"),
    ("GIT_LITERAL_PATHSPECS", "1"),
];

/// The options of every diff.
const DIFF: [&str; 6] = [
    "diff",
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--no-relative",
    "--find-renames",
];

/// The commits that a pull request's review compares.
pub(crate) struct Revisions<'a> {
    /// The repository that holds the commits.
    pub(crate) repository: &'a Path,
    pub(crate) head: &'a str,
    /// The merge base of the head and the branch the pull request merges into.
    pub(crate) base: &'a str,
    /// The merge base of the head and the trusted branch. It differs from `base` when the pull
    /// request is stacked on another branch.
    pub(crate) trusted: &'a str,
}

/// Writes the files into `dir`, with `fix` from [`fix`] for a re-review, and returns their paths
/// in the order of [`INPUTS`].
pub(crate) fn write(
    dir: &Path,
    revisions: &Revisions<'_>,
    fix: Option<&str>,
) -> Result<[PathBuf; 4], String> {
    let Revisions {
        repository,
        head,
        base,
        ..
    } = revisions;
    let diff = answer(
        repository,
        &format!("the diff from {base} to {head}"),
        &[&DIFF[..], &[base, head]].concat(),
    )?;
    let commits = answer(
        repository,
        &format!("the commits from {base} to {head}, oldest first"),
        &[
            "log",
            "--reverse",
            "--parents",
            "--no-color",
            "--no-decorate",
            "--no-notes",
            "--no-show-signature",
            "--format=medium",
            &format!("{base}..{head}"),
        ],
    )?;
    let fix =
        fix.unwrap_or("This is a first review, so there is no earlier head to compare with.\n");
    let texts = [diff, files(revisions)?, commits, fix.to_owned()];
    let paths = INPUTS.map(|name| dir.join(format!("{name}.txt")));
    for (path, text) in paths.iter().zip(texts) {
        fs::write(path, text)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    }
    Ok(paths)
}

/// What changed between the `earlier` head, which an earlier review read against `earlier_base`,
/// and the current one. Its diff leaves out what the target branch changed between the two bases:
/// it starts at the tree the head would have if the fix had changed nothing, the earlier change
/// applied to the current base.
pub(crate) fn fix(
    revisions: &Revisions<'_>,
    earlier: &str,
    earlier_base: &str,
) -> Result<String, String> {
    let Revisions {
        repository,
        head,
        base,
        ..
    } = revisions;
    let (code, merged) = process::output(
        "git",
        &[
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--no-messages",
            "-z",
            &format!("--merge-base={earlier_base}"),
            base,
            earlier,
        ],
        Some(repository),
        &PLAIN,
    )?;
    let merged = String::from_utf8(merged)
        .map_err(|error| format!("git merge-tree returned a path that isn't UTF-8: {error}"))?;
    let mut merged = merged.split('\0').filter(|part| !part.is_empty());
    // Exit code 1 means that some paths conflict, and the tree holds the rest.
    let (Some(0 | 1), Some(tree)) = (code, merged.next()) else {
        return Err(format!("git merge-tree failed with exit code {code:?}"));
    };
    let conflicts: BTreeSet<&str> = merged.collect();
    let mut text = answer(
        repository,
        &format!("the fix diff, from the earlier change on the current base to {head}"),
        &[&DIFF[..], &[tree, head]].concat(),
    )?;
    if !conflicts.is_empty() {
        text.push_str("\n## Conflicting paths\n\nBoth sides changed these paths, so the fix diff can hold conflict markers for them:\n\n");
        for path in &conflicts {
            push(&mut text, "- ", path);
        }
        text.push('\n');
        let mut args = [&DIFF[..], &[earlier, head, "--"]].concat();
        args.extend(&conflicts);
        text.push_str(&answer(
            repository,
            &format!("the diff of the conflicting paths from the earlier head {earlier} to {head}"),
            &args,
        )?);
    }
    text.push('\n');
    text.push_str(&comparison(
        repository,
        &format!("{earlier_base}..{earlier}"),
        &format!("{base}..{head}"),
    )?);
    Ok(text)
}

/// How the commits in the range `before` became those in `after`. `git range-diff` passes over
/// merge commits, which the heading says, and binary files, which the note names.
fn comparison(repository: &Path, before: &str, after: &str) -> Result<String, String> {
    let args = ["range-diff", "--no-color", before, after];
    let out = process::run("git", &args, Some(repository), &PLAIN)?;
    let mut hidden = unshown(&out);
    for path in binaries(repository, &[before, after])? {
        hidden.push(format!("{path}: a binary file"));
    }
    let what = "how the commits changed, each against its own base, without merge commits";
    Ok(titled(what, &out, &hidden, LONGEST))
}

/// The files that a commit in one of the `ranges` changes as binary files. A later commit can undo
/// such a change, so a diff between two commits doesn't always name them.
fn binaries(repository: &Path, ranges: &[&str]) -> Result<BTreeSet<String>, String> {
    let mut paths = BTreeSet::new();
    for range in ranges {
        let args = [
            "log",
            "--format=",
            "--numstat",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--no-show-signature",
            range,
        ];
        let out = process::run("git", &args, Some(repository), &PLAIN)?;
        // Git counts no lines of a binary file, so it writes `-` for both counts.
        paths.extend(
            String::from_utf8_lossy(&out)
                .split('\0')
                .filter_map(|entry| entry.trim_start_matches('\n').strip_prefix("-\t-\t"))
                .map(str::to_owned),
        );
    }
    Ok(paths)
}

/// What Git answers to `args` as text, under a heading that says `what` it is and whether it is
/// complete.
fn answer(repository: &Path, what: &str, args: &[&str]) -> Result<String, String> {
    let out = process::run("git", args, Some(repository), &PLAIN)?;
    Ok(titled(what, &out, &unshown(&out), LONGEST))
}

/// `out` as text under a heading, cut after the last line that ends within `longest` bytes. A note
/// names the files in `hidden`, whose changes `out` doesn't show whole.
fn titled(what: &str, out: &[u8], hidden: &[String], longest: usize) -> String {
    let (kept, mut note) = if out.len() <= longest {
        (out, String::new())
    } else {
        let end = out[..longest]
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |at| at + 1);
        (
            &out[..end],
            "Not complete: it is too long, and the end is missing.\n".to_owned(),
        )
    };
    if !hidden.is_empty() {
        note.push_str("Not complete: it doesn't show all of what changed in these files:\n\n");
        for line in hidden {
            push(&mut note, "- ", line);
        }
    }
    if note.is_empty() {
        note.push_str("Complete.\n");
    }
    let mut text = format!("## This is {what}\n\n{note}\n");
    for line in String::from_utf8_lossy(kept).split_terminator('\n') {
        push(&mut text, "", line);
    }
    text
}

/// The files whose changes `out`, what Git printed, doesn't show whole, each with why: Git shows
/// no lines of a binary file, and text that isn't UTF-8 loses characters here. Only a diff's own
/// headers start a line with these words, because a mark comes before each line of a file.
fn unshown(out: &[u8]) -> Vec<String> {
    let mut found = Vec::new();
    let mut file = None;
    for line in out.split(|byte| *byte == b'\n') {
        if let Some(paths) = line.strip_prefix(b"diff --git ") {
            file = Some(String::from_utf8_lossy(paths).into_owned());
        }
        let why = if line.starts_with(b"Binary files ") {
            "a binary file"
        } else if !line.starts_with(b"@@ ") && std::str::from_utf8(line).is_err() {
            // Git cuts the text after a hunk's `@@` at a byte, so it can end within a character.
            "its text isn't UTF-8"
        } else {
            continue;
        };
        let entry = format!(
            "{}: {why}",
            file.as_deref().unwrap_or("text outside a file")
        );
        if found.last() != Some(&entry) {
            found.push(entry);
        }
    }
    found
}

/// Adds `prefix` and `line` to `text`. A line longer than [`WIDEST`] continues on the next one
/// after a `~`, which starts no line of a diff, a log, or a numbered file.
fn push(text: &mut String, prefix: &str, line: &str) {
    text.push_str(prefix);
    for (at, character) in line.chars().enumerate() {
        if at > 0 && at % WIDEST == 0 {
            text.push_str("\n~");
        }
        if unseen(character) {
            let _ = write!(text, "\\u{{{:x}}}", u32::from(character));
        } else {
            text.push(character);
        }
    }
    text.push('\n');
}

/// Whether a screen shows `character` as nothing, or moves other text because of it.
fn unseen(character: char) -> bool {
    (character.is_control() && character != '\t')
        || matches!(
            character,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'..='\u{1160}'
                | '\u{17b4}'..='\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

/// A file that differs between two commits.
struct Changed {
    /// Git's letter for the change, such as `M`.
    status: char,
    path: String,
    /// The path before a rename.
    old: Option<String>,
    /// The mode before and after.
    modes: (String, String),
    /// The content before and after.
    blobs: (String, String),
}

/// The files that differ between `from` and `to`.
fn changed(repository: &Path, from: &str, to: &str) -> Result<Vec<Changed>, String> {
    let args = [&DIFF[..], &["--raw", "-z", "--no-abbrev", from, to]].concat();
    let out = process::run("git", &args, Some(repository), &PLAIN)?;
    let out = String::from_utf8_lossy(&out);
    let mut parts = out.split('\0').filter(|part| !part.is_empty());
    let mut files = Vec::new();
    while let Some(entry) = parts.next() {
        let unexpected = || format!("git diff returned an unexpected entry `{entry}`");
        let fields: Vec<&str> = entry.trim_start_matches(':').split(' ').collect();
        let [before, after, old_blob, blob, status] = fields[..] else {
            return Err(unexpected());
        };
        let status = status.chars().next().ok_or_else(unexpected)?;
        let first = parts.next().ok_or_else(unexpected)?.to_owned();
        let (old, path) = if matches!(status, 'R' | 'C') {
            (Some(first), parts.next().ok_or_else(unexpected)?.to_owned())
        } else {
            (None, first)
        };
        files.push(Changed {
            status,
            path,
            old,
            modes: (before.to_owned(), after.to_owned()),
            blobs: (old_blob.to_owned(), blob.to_owned()),
        });
    }
    Ok(files)
}

/// The changed files as the head has them, each with its lines numbered, after an index that
/// gives the line where each starts. The files that only the branches below a stacked pull
/// request changed follow, because the trusted branch doesn't have them that way.
fn files(revisions: &Revisions<'_>) -> Result<String, String> {
    let Revisions {
        repository,
        head,
        base,
        trusted,
    } = revisions;
    let own = changed(repository, base, head)?;
    let below = if trusted == base {
        Vec::new()
    } else {
        let touched: BTreeSet<&str> = own
            .iter()
            .flat_map(|file| [Some(file.path.as_str()), file.old.as_deref()])
            .flatten()
            .collect();
        let mut below = changed(repository, trusted, base)?;
        below.retain(|file| !touched.contains(file.path.as_str()));
        below
    };
    let mut left = LONGEST;
    let mut groups = Vec::new();
    for (title, files) in [
        (
            format!("Files that the pull request changes, at {head}"),
            own,
        ),
        (
            "Files that only the branches below this pull request change, as it has them"
                .to_owned(),
            below,
        ),
    ] {
        let mut entries = Vec::new();
        for file in files {
            let content = content(repository, &file, &mut left)?;
            entries.push((describe(&file), content));
        }
        groups.push((title, entries));
    }
    Ok(indexed(&groups))
}

/// A changed file's line in the index and at the start of its content.
fn describe(file: &Changed) -> String {
    let mut line = format!("{} {}", file.status, file.path);
    if let Some(old) = &file.old {
        let _ = write!(line, " (was {old})");
    }
    let (before, after) = &file.modes;
    if before != after && !matches!(file.status, 'A' | 'D') {
        let _ = write!(line, " (mode {before} became {after})");
    } else {
        let mode = if file.status == 'D' { before } else { after };
        if mode != "100644" {
            let _ = write!(line, " (mode {mode})");
        }
    }
    line
}

/// A changed file's content at the head, or why it isn't there. `left` is how many more bytes
/// the files' content can take.
fn content(
    repository: &Path,
    file: &Changed,
    left: &mut usize,
) -> Result<Result<String, String>, String> {
    let blob =
        |blob: &str| process::run("git", &["cat-file", "blob", blob], Some(repository), &PLAIN);
    let (old, new) = &file.blobs;
    if file.status == 'D' {
        // The diff holds a deleted file's lines, but nothing of a binary file.
        let binary = file.modes.0 != SUBMODULE && blob(old)?.contains(&0);
        return Ok(Err(if binary {
            "deleted, a binary file whose content isn't shown".to_owned()
        } else {
            "deleted".to_owned()
        }));
    }
    if file.modes.1 == SUBMODULE {
        return Ok(Err(format!("not shown: a submodule at commit {new}")));
    }
    let size = process::run("git", &["cat-file", "-s", new], Some(repository), &PLAIN)?;
    let size: usize = String::from_utf8_lossy(&size)
        .trim()
        .parse()
        .map_err(|error| format!("git cat-file returned an unexpected size: {error}"))?;
    if size > LONGEST_FILE {
        return Ok(Err(format!("not shown: too long, with {size} bytes")));
    }
    if size > *left {
        return Ok(Err(
            "not shown: the changed files are too long together".to_owned()
        ));
    }
    let bytes = blob(new)?;
    if bytes.contains(&0) {
        return Ok(Err("not shown: a binary file".to_owned()));
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(Err("not shown: its text isn't UTF-8".to_owned()));
    };
    *left -= size;
    Ok(Ok(text))
}

/// A group's title, and each of its files' description and content, or why it has none.
type Group = (String, Vec<(String, Result<String, String>)>);

/// A line of the index.
enum Row<'a> {
    Title(&'a str),
    /// A file whose content starts this many lines into the content.
    Shown(&'a str, usize),
    /// A file and why its content isn't there.
    Left(&'a str, &'a str),
}

/// The groups' index, then the content of each file.
fn indexed(groups: &[Group]) -> String {
    let mut rows = Vec::new();
    let mut body = String::new();
    let mut lines = 0;
    for (title, files) in groups.iter().filter(|(_, files)| !files.is_empty()) {
        rows.push(Row::Title(title));
        for (description, content) in files {
            let content = match content {
                Ok(content) => content,
                Err(why) => {
                    rows.push(Row::Left(description, why));
                    continue;
                }
            };
            rows.push(Row::Shown(description, lines));
            let start = body.len();
            push(&mut body, "## ", description);
            for (at, line) in content.split_terminator('\n').enumerate() {
                push(&mut body, &format!("{}|", at + 1), line);
            }
            body.push('\n');
            lines += body[start..].lines().count();
        }
    }
    let index = |length: usize| {
        let mut text = String::new();
        for row in &rows {
            match row {
                Row::Title(title) => {
                    let _ = write!(text, "## {title}\n\n");
                }
                Row::Shown(description, start) => {
                    let line = length + start + 1;
                    push(&mut text, &format!("- line {line}: "), description);
                }
                Row::Left(description, why) => {
                    push(&mut text, "- ", &format!("{description}: {why}"));
                }
            }
        }
        text.push('\n');
        text
    };
    if rows.is_empty() {
        return "The pull request changes no files.\n".to_owned();
    }
    // The index takes the same number of lines whatever line numbers it gives.
    let length = index(0).lines().count();
    index(length) + &body
}

#[cfg(test)]
mod tests {
    use super::{WIDEST, indexed, titled, unshown};

    /// The index gives the line where each file's content starts, and why a file has none.
    #[test]
    fn the_index_gives_the_line_where_each_file_starts() {
        let text = indexed(&[
            (
                "Own".to_owned(),
                vec![
                    ("M a".to_owned(), Ok("one\ntwo\n".to_owned())),
                    ("D b".to_owned(), Err("deleted".to_owned())),
                ],
            ),
            (
                "Below".to_owned(),
                vec![("A c".to_owned(), Ok("x".to_owned()))],
            ),
            ("Empty".to_owned(), Vec::new()),
        ]);
        let lines: Vec<&str> = text.lines().collect();
        for (entry, start) in [("M a", "## M a"), ("A c", "## A c")] {
            let row = lines
                .iter()
                .find(|line| line.starts_with("- line ") && line.ends_with(entry))
                .unwrap();
            let line: usize = row["- line ".len()..]
                .split(':')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            assert_eq!(lines[line - 1], start, "{text}");
        }
        assert!(text.contains("\n1|one\n2|two\n"), "{text}");
        assert!(text.contains("- D b: deleted\n"), "{text}");
        assert!(!text.contains("Empty"), "{text}");
    }

    /// A text that is too long ends after a whole line and says so.
    #[test]
    fn a_long_answer_says_that_its_end_is_missing() {
        let text = titled("an answer", b"one\ntwo\nthree\n", &[], 9);
        assert!(text.contains("\n\nNot complete: "), "{text}");
        assert!(text.ends_with("\n\none\ntwo\n"), "{text}");
        let text = titled("an answer", b"one\ntwo\n", &[], 9);
        assert!(text.contains("\n\nComplete.\n\none\ntwo\n"), "{text}");
    }

    /// A text that leaves out a binary file or part of a character says so, even past its end, and
    /// a hunk's heading that Git cut within a character leaves nothing out.
    #[test]
    fn an_answer_names_the_files_it_doesnt_show_whole() {
        let diff = b"diff --git a/cut b/cut\n@@ -1 +1 @@ caf\xc3\n-one\n+two\n\
            diff --git a/latin b/latin\n@@ -1 +1 @@\n-caf\xe9\n+th\xe9\n\
            diff --git a/image b/image\nBinary files a/image and b/image differ\n";
        let named = "it doesn't show all of what changed in these files:\n\n\
                     - a/latin b/latin: its text isn't UTF-8\n\
                     - a/image b/image: a binary file\n\ndiff --git a/cut b/cut\n";
        let text = titled("an answer", diff, &unshown(diff), 999);
        assert!(
            text.contains(&format!("\n\nNot complete: {named}")),
            "{text}"
        );
        let text = titled("an answer", diff, &unshown(diff), 30);
        assert!(
            text.contains(&format!("the end is missing.\nNot complete: {named}")),
            "{text}"
        );
        let latin = b"Author: Ren\xe9\n";
        let text = titled("an answer", latin, &unshown(latin), 99);
        assert!(
            text.contains("- text outside a file: its text isn't UTF-8\n"),
            "{text}"
        );
        let added = b"+Binary files differ\n";
        let text = titled("an answer", added, &unshown(added), 99);
        assert!(text.contains("\n\nComplete.\n\n"), "{text}");
    }

    /// Characters a screen doesn't show are escapes, and a long line continues after a `~`.
    #[test]
    fn a_line_shows_every_character() {
        let text = titled("an answer", "a\r\n\u{202e}b\tc\n".as_bytes(), &[], 99);
        assert!(text.ends_with("a\\u{d}\n\\u{202e}b\tc\n"), "{text}");
        for unseen in [
            '\u{34f}',
            '\u{1160}',
            '\u{2800}',
            '\u{3164}',
            '\u{fe0f}',
            '\u{ffa0}',
            '\u{fffb}',
            '\u{e0100}',
        ] {
            let text = titled("an answer", format!("a{unseen}b\n").as_bytes(), &[], 99);
            let escape = format!("a\\u{{{:x}}}b\n", u32::from(unseen));
            assert!(text.ends_with(&escape), "{text}");
        }
        let long = "x".repeat(WIDEST + 1);
        let text = titled("an answer", long.as_bytes(), &[], WIDEST * 2);
        assert!(text.ends_with(&format!("\n{}\n~x\n", "x".repeat(WIDEST))));
    }
}
