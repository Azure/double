//! Writes the pages of a service folder, `docs/services/<short>/`, from the templates in
//! `xtask/templates/service-docs`, as `cargo xtask service-docs <short>`.
//!
//! Each template holds the sections and table header rows that the service documentation design
//! gives its page, with `{service}` for the service's name in the registry and `{short}` for its
//! short name. The task fills in those two and leaves every other placeholder, such as
//! `{language}`, for the author. A folder it writes passes the service page rule of
//! `cargo xtask lint-content`.

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::content::service_pages::{FOLDER, REQUIRED, registered};
use crate::operations::page_path;
use crate::workspace_root;

const USAGE: &str = "Usage: cargo xtask service-docs <short> [--force] [<workspace root>]";

/// The service registry, relative to the workspace root.
const REGISTRY: &str = "docs/services/services.yaml";

/// Each page's template, in the order of [`REQUIRED`].
const TEMPLATES: [&str; 6] = [
    include_str!("../templates/service-docs/README.md.tmpl"),
    include_str!("../templates/service-docs/connect.md.tmpl"),
    include_str!("../templates/service-docs/operations.md.tmpl"),
    include_str!("../templates/service-docs/coverage.md.tmpl"),
    include_str!("../templates/service-docs/differences.md.tmpl"),
    include_str!("../templates/service-docs/clients.md.tmpl"),
];

/// Writes each page of the service that `<short>` names, and prints what it did with each page.
/// It keeps a page that exists, unless `--force` is given.
///
/// # Errors
///
/// Returns an error when the arguments don't match [`USAGE`], the registry can't be read or
/// doesn't list the service, the short name isn't one folder name, the service's folder or a page
/// is or goes through a link, or a page can't be written. It checks each page before it writes
/// any.
pub(crate) fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let mut short = None;
    let mut force = false;
    let mut root = None;
    for arg in args {
        let arg = arg
            .into_string()
            .map_err(|arg| format!("argument is not UTF-8: {}", arg.display()))?;
        if arg == "--force" {
            force = true;
        } else if arg.starts_with('-') {
            return Err(USAGE.into());
        } else if short.is_none() {
            short = Some(arg);
        } else if root.is_none() {
            root = Some(PathBuf::from(arg));
        } else {
            return Err(USAGE.into());
        }
    }
    let short = short.ok_or(USAGE)?;
    let root = root.unwrap_or_else(|| workspace_root().to_path_buf());
    write(&root, &short, force, &mut io::stdout())
}

/// Writes each page of the service whose short name is `short` into its folder under `root`, and
/// writes to `out` what it did with each page.
fn write(
    root: &Path,
    short: &str,
    force: bool,
    out: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let registry = fs::read_to_string(root.join(REGISTRY))
        .map_err(|error| format!("could not read {REGISTRY}: {error}"))?;
    let services = registered(&registry).map_err(|error| format!("{REGISTRY} {error}"))?;
    let Some((_, service)) = services.iter().find(|(name, _)| name == short) else {
        return Err(format!(
            "{REGISTRY} lists no service with the short name `{short}`. Register the service first."
        )
        .into());
    };
    let pages = render(service, short)
        .into_iter()
        .map(|(name, text)| Ok((page_path(root, short, name)?, text)))
        .collect::<Result<Vec<_>, String>>()?;
    fs::create_dir_all(root.join(FOLDER).join(short))?;
    for (path, text) in pages {
        let file = root.join(&path);
        if !force && fs::symlink_metadata(&file).is_ok() {
            writeln!(
                out,
                "Kept {path}, which exists. Run with --force to replace it."
            )?;
            continue;
        }
        fs::write(&file, text).map_err(|error| format!("could not write {path}: {error}"))?;
        writeln!(out, "Wrote {path}.")?;
    }
    Ok(())
}

/// Each page's file name and its text for the service named `service`, whose short name is
/// `short`.
pub(crate) fn render(service: &str, short: &str) -> Vec<(&'static str, String)> {
    REQUIRED
        .into_iter()
        .zip(TEMPLATES)
        .map(|(name, template)| {
            let text = template
                .replace("\r\n", "\n")
                .replace("{service}", service)
                .replace("{short}", short);
            (name, text)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    /// A workspace whose registry lists Vault, whose short name is `vault`.
    fn workspace() -> Scratch {
        let scratch = Scratch::new("xtask", "service-docs");
        let registry = scratch.path(REGISTRY);
        fs::create_dir_all(registry.parent().expect("the registry has a folder"))
            .expect("the folder is made");
        fs::write(registry, "services:\n  - short: vault\n    name: Vault\n")
            .expect("the registry is written");
        scratch
    }

    /// What `write` prints, one line each.
    fn written(root: &Path, short: &str, force: bool) -> Vec<String> {
        let mut out = Vec::new();
        write(root, short, force, &mut out).expect("the pages are written");
        String::from_utf8(out)
            .expect("the output is UTF-8")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn it_writes_each_page_and_keeps_an_edited_one_unless_forced() {
        let scratch = workspace();
        let readme = scratch.path("docs/services/vault/README.md");

        let first = written(&scratch.0, "vault", false);
        fs::write(&readme, "# Edited\n").expect("the page is edited");
        let kept = written(&scratch.0, "vault", false);
        let edited = fs::read_to_string(&readme).expect("the page is read");
        let forced = written(&scratch.0, "vault", true);

        assert_eq!(
            first,
            REQUIRED.map(|name| format!("Wrote docs/services/vault/{name}."))
        );
        assert_eq!(
            kept[0],
            "Kept docs/services/vault/README.md, which exists. Run with --force to replace it."
        );
        assert_eq!(edited, "# Edited\n");
        assert_eq!(forced, first);
        assert!(
            fs::read_to_string(&readme)
                .expect("the page is read")
                .starts_with("# Vault\n")
        );
    }

    #[test]
    fn a_service_missing_from_the_registry_is_refused() {
        let scratch = workspace();
        let mut out = Vec::new();

        let error = write(&scratch.0, "vaults", false, &mut out)
            .expect_err("an unregistered service is refused")
            .to_string();

        assert_eq!(
            error,
            "docs/services/services.yaml lists no service with the short name `vaults`. Register the service first."
        );
        assert!(!scratch.path("docs/services/vaults").exists());
    }

    /// Makes `link` a link to the folder `target`: a symbolic link, or on Windows a junction,
    /// which needs no privilege.
    fn link_folder(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).expect("a link");
        #[cfg(windows)]
        {
            // `cmd` reads a forward slash as the start of a switch.
            let native = |path: &Path| path.components().collect::<PathBuf>();
            let linked = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .args([native(link), native(target)])
                .output()
                .expect("cmd starts");
            assert!(linked.status.success(), "a junction");
        }
    }

    #[test]
    fn a_short_name_that_isnt_one_folder_is_refused_and_writes_nothing() {
        for short in ["../outside", "a/b"] {
            let scratch = workspace();
            fs::write(
                scratch.path(REGISTRY),
                format!("services:\n  - short: {short}\n    name: Outside\n"),
            )
            .expect("the registry is written");
            let mut out = Vec::new();

            let error = write(&scratch.0, short, true, &mut out)
                .expect_err("the name is refused")
                .to_string();

            assert_eq!(
                error,
                format!(
                    "`{short}` isn't the name of a folder in docs/services. Write one name without a `/`."
                )
            );
            assert!(!scratch.path("docs/outside").exists(), "{short}");
            assert!(!scratch.path("docs/services/a").exists(), "{short}");
        }
    }

    #[test]
    fn a_linked_service_folder_is_refused_and_left_unchanged() {
        let scratch = workspace();
        let outside = scratch.path("outside");
        fs::create_dir_all(&outside).expect("the folder is made");
        fs::write(outside.join("README.md"), "# Outside\n").expect("the page is written");
        link_folder(&outside, &scratch.path("docs/services/vault"));
        let mut out = Vec::new();

        let error = write(&scratch.0, "vault", true, &mut out)
            .expect_err("the link is refused")
            .to_string();

        assert_eq!(
            error,
            "docs/services/vault: This is a link or isn't a regular file. Replace it with one in the workspace."
        );
        assert_eq!(
            fs::read_to_string(outside.join("README.md")).expect("the page is read"),
            "# Outside\n"
        );
        assert_eq!(
            fs::read_dir(&outside).expect("the folder is read").count(),
            1
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_forced_write_through_a_linked_page_is_refused() {
        let scratch = workspace();
        let outside = scratch.path("outside.md");
        fs::write(&outside, "# Outside\n").expect("the page is written");
        fs::create_dir_all(scratch.path("docs/services/vault")).expect("the folder is made");
        std::os::unix::fs::symlink(&outside, scratch.path("docs/services/vault/README.md"))
            .expect("a link");
        let mut out = Vec::new();

        let error = write(&scratch.0, "vault", true, &mut out)
            .expect_err("the link is refused")
            .to_string();

        assert!(
            error.starts_with("docs/services/vault/README.md: This is a link"),
            "{error}"
        );
        assert_eq!(
            fs::read_to_string(&outside).expect("the page is read"),
            "# Outside\n"
        );
    }
}
