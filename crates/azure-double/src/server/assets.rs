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

static ASSETS: [(&str, Asset); 6] = [
    asset!("index.html", "text/html; charset=utf-8"),
    asset!("about.html", "text/html; charset=utf-8"),
    asset!("shell.css", "text/css; charset=utf-8"),
    asset!("navigation.js", "text/javascript; charset=utf-8"),
    asset!("portal.js", "text/javascript; charset=utf-8"),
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

    /// `portal/build.mjs` copies these sources into `portal/dist` unchanged, so each embedded
    /// copy must equal its source. A Windows checkout may convert the source to CRLF, so only
    /// the source side has its line endings normalized; the tracked build must use LF, as the
    /// build writes it on Linux.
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
            assert!(
                embedded == source.as_bytes(),
                "portal/dist{path} differs from its source; run `cargo xtask portal-assets` and \
                 commit portal/dist"
            );
        }
    }
}
