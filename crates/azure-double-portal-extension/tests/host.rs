//! The extension host the server serves beside the providers' files.

use azure_double_portal_extension::PortalExtensions;

#[test]
fn the_host_script_and_styles_are_served_even_when_no_provider_is_installed() {
    let portal = PortalExtensions::new([]).unwrap();
    let script = portal.file("host.js").unwrap();
    assert_eq!(script.content_type(), "text/javascript; charset=utf-8");
    assert!(
        script
            .bytes
            .windows(16)
            .any(|window| window == b"portalExtensions"),
        "host.js is not the extension host"
    );
    assert_eq!(
        portal.file("host.css").unwrap().content_type(),
        "text/css; charset=utf-8"
    );
}

/// The crate embeds the files in `portal/extensions/dist` when it compiles, so this test finds a
/// build that was not recompiled after the files changed. Whether those files are current with
/// the sources in `portal/extensions` is a separate question that
/// `node extensions/build.mjs --check` answers by rebuilding them.
#[test]
fn the_served_host_assets_are_the_files_of_the_committed_portal_build() {
    let dist =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../portal/extensions/dist");
    let portal = PortalExtensions::new([]).unwrap();
    let mut built = 0;
    for entry in std::fs::read_dir(&dist).unwrap() {
        let entry = entry.unwrap();
        // A folder here would be built output that nothing serves. A provider's own files are
        // built under portal/extensions/modules and declared by that provider.
        assert!(
            !entry.file_type().unwrap().is_dir(),
            "portal/extensions/dist/{} is a folder; dist holds only the host files, and a module builds into portal/extensions/modules",
            entry.file_name().to_string_lossy()
        );
        let name = entry.file_name().into_string().unwrap();
        let served = portal.file(&name).unwrap_or_else(|| {
            panic!(
                "portal/extensions/dist/{name} is built but not served; add it to the host files"
            )
        });
        assert_eq!(
            served.bytes,
            std::fs::read(entry.path()).unwrap(),
            "portal/extensions/dist/{name} differs from the embedded copy; recompile the crate"
        );
        built += 1;
    }
    assert!(built >= 2, "the portal build has no host script and styles");
}
