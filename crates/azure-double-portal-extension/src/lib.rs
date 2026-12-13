//! What providers contribute to the Azure Double portal, and the registry that lists and serves it.
//!
//! A provider that adds to the portal describes its contribution with a [`PortalExtension`]: the
//! tabs it adds to a resource's panel, the pages it adds to the navigation, at most one action in
//! the portal header, the places the portal's search box looks, and the built files that make
//! them work. The executable gathers the extensions of the providers it installs into one
//! [`PortalExtensions`]. The server answers `GET /api/portal/extensions` with
//! [`PortalExtensions::descriptor`] and answers `GET /extensions/{path}` with
//! [`PortalExtensions::file`]. A provider that is not installed has no entry, so none of its
//! parts is listed and none of its files is served.
//!
//! The portal's own extension host, the script and the styles that read the descriptor and mount
//! the modules, is served by the same lookup, under `host.js` and `host.css`.
//!
//! One provider's bad declaration does not stop the others. [`PortalExtensions::gather`] leaves a
//! refused provider out, and the descriptor's `refused` list tells the portal which providers
//! were left out and why, so a person sees the problem and the portal keeps working.

mod declaration;
mod host;
mod registry;

pub use declaration::{
    AppliesTo, Blade, File, HeaderAction, Page, PortalExtension, ResourceView, SearchProvider,
};
pub use registry::{ExtensionError, PortalExtensions};
