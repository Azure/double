//! The built portal files, embedded in the executable.

pub(super) struct Asset {
    pub(super) body: &'static [u8],
    pub(super) content_type: &'static str,
}

macro_rules! asset {
    ($name:literal, $content_type:literal) => {
        (
            $name,
            Asset {
                body: include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../portal/dist/",
                    $name
                )),
                content_type: $content_type,
            },
        )
    };
}

static ASSETS: [(&str, Asset); 21] = [
    asset!("index.html", "text/html; charset=utf-8"),
    asset!("all-services.html", "text/html; charset=utf-8"),
    asset!("services.html", "text/html; charset=utf-8"),
    asset!("about.html", "text/html; charset=utf-8"),
    asset!("management.html", "text/html; charset=utf-8"),
    asset!("directory.html", "text/html; charset=utf-8"),
    asset!("faults.html", "text/html; charset=utf-8"),
    asset!("flags.html", "text/html; charset=utf-8"),
    asset!("devops.html", "text/html; charset=utf-8"),
    asset!("shell.css", "text/css; charset=utf-8"),
    asset!("navigation.js", "text/javascript; charset=utf-8"),
    asset!("portal.js", "text/javascript; charset=utf-8"),
    asset!("management.js", "text/javascript; charset=utf-8"),
    asset!("directory.js", "text/javascript; charset=utf-8"),
    asset!("faults.js", "text/javascript; charset=utf-8"),
    asset!("flags.js", "text/javascript; charset=utf-8"),
    asset!("devops.js", "text/javascript; charset=utf-8"),
    asset!("services.js", "text/javascript; charset=utf-8"),
    asset!("all-services.js", "text/javascript; charset=utf-8"),
    asset!("search.js", "text/javascript; charset=utf-8"),
    asset!("notices.txt", "text/plain; charset=utf-8"),
];

pub(super) fn find(path: &str) -> Option<&'static Asset> {
    let name = match path {
        "/" | "/index.html" | "/overview" => "index.html",
        "/about" => "about.html",
        _ => path.strip_prefix('/')?,
    };
    ASSETS
        .iter()
        .find(|(file, _)| *file == name)
        .map(|(_, asset)| asset)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::find;

    /// The build copies scripts and notices unchanged, and prepends theme tokens to the CSS.
    /// Normalize a Windows checkout's source line endings; the tracked build must use LF.
    #[test]
    fn embedded_copies_match_their_sources() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for (path, source) in [
            ("/portal.js", "portal/portal.js"),
            ("/shell.css", "portal/shell.css"),
            ("/notices.txt", "THIRD-PARTY-NOTICES.txt"),
        ] {
            let source = fs::read_to_string(root.join(source))
                .expect("the source is readable")
                .replace("\r\n", "\n");
            let embedded = find(path).expect("the asset is embedded").body;
            let matches = if path == "/shell.css" {
                embedded.ends_with(source.as_bytes())
            } else {
                embedded == source.as_bytes()
            };
            assert!(
                matches,
                "portal/dist{path} differs from its source; run `cargo xtask portal-assets` and \
                 commit portal/dist"
            );
        }
    }
}
