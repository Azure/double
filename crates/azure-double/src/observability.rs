//! What the observability view adds to the portal: a header action and a page that draw every
//! service and the requests between them. The request log's provider declares it, because the
//! page is a picture of that log. The design is in `docs/design/portal-observability.md`.

use azure_double_provider::portal_extension::{File, HeaderAction, Page, PortalExtension};

macro_rules! built {
    ($path:literal) => {
        File::new(
            $path,
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../portal/extensions/modules/observability/",
                $path
            )),
        )
    };
}

/// The id the page is registered under: the first segment of every address its files are served
/// at, `/extensions/observability/...`.
pub(crate) const PROVIDER_ID: &str = "observability";

/// The page's declaration: a header action drawn by `action.js` that opens the page drawn by
/// `view.js`. The portal's build writes both into `portal/extensions/modules/observability`.
pub(crate) const EXTENSION: PortalExtension = PortalExtension {
    title: "Monitoring",
    summary: "Every service, the requests between them and the resources they hold.",
    resource_views: &[],
    header: Some(HeaderAction {
        id: "observe",
        label: "Observe services",
        module: "action.js",
    }),
    pages: &[Page {
        id: "view",
        title: "Observability",
        summary: "A live graph of clients, Resource Manager and every service.",
        module: "view.js",
    }],
    search: &[],
    files: &[built!("action.js"), built!("view.js")],
};
