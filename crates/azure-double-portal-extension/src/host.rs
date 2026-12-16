use crate::declaration::File;

/// The extension host's own files, built into `portal/extensions/dist`.
pub(crate) static HOST_FILES: [File; 2] = [
    File::new(
        "host.js",
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../portal/extensions/dist/host.js"
        )),
    ),
    File::new(
        "host.css",
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../portal/extensions/dist/host.css"
        )),
    ),
];
