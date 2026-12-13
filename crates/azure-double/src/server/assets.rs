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

static ASSETS: [(&str, Asset); 14] = [
    asset!("index.html", "text/html; charset=utf-8"),
    asset!("about.html", "text/html; charset=utf-8"),
    asset!("management.html", "text/html; charset=utf-8"),
    asset!("directory.html", "text/html; charset=utf-8"),
    asset!("faults.html", "text/html; charset=utf-8"),
    asset!("devops.html", "text/html; charset=utf-8"),
    asset!("shell.css", "text/css; charset=utf-8"),
    asset!("navigation.js", "text/javascript; charset=utf-8"),
    asset!("portal.js", "text/javascript; charset=utf-8"),
    asset!("management.js", "text/javascript; charset=utf-8"),
    asset!("directory.js", "text/javascript; charset=utf-8"),
    asset!("faults.js", "text/javascript; charset=utf-8"),
    asset!("devops.js", "text/javascript; charset=utf-8"),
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
