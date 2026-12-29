//! What providers contribute to the Azure Double portal, and the registry that lists and serves it.
//!
//! A provider that adds to the portal describes its contribution with a [`PortalExtension`]: the
//! tabs it adds to a resource's panel, the pages it adds to the navigation, at most one action in
//! the portal header, the places the portal's search box looks, and the built files that make
//! them work. A caller gathers the extensions of the providers it installs into one
//! [`PortalExtensions`]. [`PortalExtensions::descriptor`] builds the JSON for
//! `GET /api/portal/extensions`, and [`PortalExtensions::file`] finds the file for
//! `GET /extensions/{path}`. A provider that is not installed has no entry, so none of its parts
//! is listed and none of its files is found.
//!
//! The portal's own extension host, the script and the styles that read the descriptor and mount
//! the modules, is served by the same lookup, under `host.js` and `host.css`.
//!
//! One provider's bad declaration does not stop the others. [`PortalExtensions::gather`] leaves a
//! refused provider out and never fails, and [`PortalExtensions::refused`] and the descriptor's
//! `refused` list say which providers were left out and why.
//!
//! The crate embeds the extension host that
//! [portal/extensions](https://github.com/Azure/double/tree/main/portal/extensions) builds. The
//! [portal extensions design](https://github.com/Azure/double/blob/main/docs/design/portal-extensions.md) describes the declarations, and
//! the [portal extension host design](https://github.com/Azure/double/blob/main/docs/design/portal-extension-host.md) describes the host.

mod declaration;
mod host;
mod registry;

pub use declaration::{
    AppliesTo, Blade, File, HeaderAction, Page, PortalExtension, ResourceView, SearchProvider,
};
pub use registry::{ExtensionError, PortalExtensions};
