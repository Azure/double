//! Reads the text files in a directory tree as numbered lines.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// One line that contains a letter or digit. Other lines, such as blank lines and lone braces,
/// carry no code worth matching and are left out.
#[derive(Debug)]
pub struct Line {
    /// The 1-based line number in the file.
    pub number: usize,
    /// The line without its line ending.
    pub raw: String,
    /// The line with each run of whitespace replaced by one space and none at either end.
    pub normal: String,
}

/// A text file and its significant lines.
#[derive(Debug)]
pub struct File {
    /// The path relative to the tree's root, with `/` between components.
    pub name: String,
    /// The file's significant lines, in order.
    pub lines: Vec<Line>,
}

/// The files read from a tree and the files skipped because they aren't UTF-8 text.
#[derive(Debug)]
pub struct Tree {
    /// The text files, in path order.
    pub files: Vec<File>,
    /// The skipped files' relative paths, in path order.
    pub skipped: Vec<String>,
}

/// Reads every regular file under `root`, in path order. Directories named `.git` are skipped,
/// and symbolic links aren't followed.
pub fn read(root: &Path) -> Result<Tree, String> {
    let mut paths = Vec::new();
    walk(root, &mut paths).map_err(|error| format!("cannot read `{}`: {error}", root.display()))?;
    paths.sort();
    let mut tree = Tree {
        files: Vec::new(),
        skipped: Vec::new(),
    };
    for path in paths {
        let name = relative(root, &path);
        let bytes = fs::read(&path)
            .map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
        match String::from_utf8(bytes) {
            Ok(text) => tree.files.push(File {
                name,
                lines: lines(&text),
            }),
            Err(_) => tree.skipped.push(name),
        }
    }
    Ok(tree)
}

fn walk(directory: &Path, paths: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() && entry.file_name() != ".git" {
            walk(&entry.path(), paths)?;
        } else if kind.is_file() {
            paths.push(entry.path());
        }
    }
    Ok(())
}

fn relative(root: &Path, path: &Path) -> String {
    let inner = path.strip_prefix(root).unwrap_or(path);
    let parts: Vec<_> = inner
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    parts.join("/")
}

fn lines(text: &str) -> Vec<Line> {
    (1..)
        .zip(text.lines())
        .filter(|(_, line)| line.chars().any(char::is_alphanumeric))
        .map(|(number, line)| Line {
            number,
            raw: line.to_owned(),
            normal: line.split_whitespace().collect::<Vec<_>>().join(" "),
        })
        .collect()
}
