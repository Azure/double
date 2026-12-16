use std::fmt;

/// A file a provider serves to the portal, such as a built module. `path` is relative to the
/// provider's folder, `{provider}/`, under `/extensions/`.
#[derive(Clone, Copy)]
pub struct File {
    /// The file's path in the provider's folder: plain segments separated by `/`.
    pub path: &'static str,
    /// The file's bytes.
    pub bytes: &'static [u8],
}

impl File {
    /// A file at `path` with `bytes`.
    #[must_use]
    pub const fn new(path: &'static str, bytes: &'static [u8]) -> Self {
        Self { path, bytes }
    }

    /// The `Content-Type` the server answers with, from the file's extension.
    #[must_use]
    pub fn content_type(&self) -> &'static str {
        match self.path.rsplit_once('.').map(|(_, extension)| extension) {
            Some("js" | "mjs") => "text/javascript; charset=utf-8",
            Some("css") => "text/css; charset=utf-8",
            Some("json") => "application/json; charset=utf-8",
            Some("svg") => "image/svg+xml",
            Some("txt") => "text/plain; charset=utf-8",
            _ => "application/octet-stream",
        }
    }
}

impl fmt::Debug for File {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("File")
            .field("path", &self.path)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// The resource types a view's tabs apply to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppliesTo {
    /// Every resource, whatever its type. The portal lists these tabs first.
    AllResourceTypes,
    /// Only resources of these types, such as `Microsoft.KeyVault/vaults`.
    Types(&'static [&'static str]),
}

/// One tab in a resource's panel. The module is one of the provider's files that exports
/// `mount(root, context)`.
#[derive(Clone, Copy, Debug)]
pub struct Blade {
    /// The tab's id: a lowercase word, unique among the provider's tabs.
    pub id: &'static str,
    /// The tab's title.
    pub title: &'static str,
    /// One sentence under the tabs that says what the tab shows and why.
    pub summary: &'static str,
    /// The path of the provider's module that draws the tab.
    pub module: &'static str,
}

/// Tabs that apply to the same resources.
#[derive(Clone, Copy, Debug)]
pub struct ResourceView {
    /// The resources the tabs apply to.
    pub applies_to: AppliesTo,
    /// The tabs, in order.
    pub blades: &'static [Blade],
}

/// The one action a provider adds to the portal header.
#[derive(Clone, Copy, Debug)]
pub struct HeaderAction {
    /// The action's id: a lowercase word.
    pub id: &'static str,
    /// The action's name, which assistive technology reads and a tooltip shows.
    pub label: &'static str,
    /// The path of the provider's module that draws the action.
    pub module: &'static str,
}

/// A page: one entry in the portal's navigation and the view it opens.
///
/// A provider uses a page for a view that needs room, such as a list with filters. The module is
/// one of the provider's files that exports `mount(root, context)`.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    /// The page's id: a lowercase word, unique among the provider's pages. It appears in the
    /// page's address.
    pub id: &'static str,
    /// The page's title, which is the navigation entry's text and the page's heading.
    pub title: &'static str,
    /// One sentence under the heading that says what the page shows and why.
    pub summary: &'static str,
    /// The path of the provider's module that draws the page.
    pub module: &'static str,
}

/// A place the portal's search box looks. The module exports `search(query, options)`.
#[derive(Clone, Copy, Debug)]
pub struct SearchProvider {
    /// The provider's id: a lowercase word, unique among the provider's search providers.
    pub id: &'static str,
    /// The group heading the results appear under, such as `Users`.
    pub scope: &'static str,
    /// What the search covers, in words a person recognizes, such as `Key vault secret names`.
    pub label: &'static str,
    /// The path of the provider's module that answers searches.
    pub module: &'static str,
}

/// Everything one provider adds to the portal.
#[derive(Clone, Copy, Debug)]
pub struct PortalExtension {
    /// The provider's name for people, such as `Mail`.
    pub title: &'static str,
    /// What the provider adds to the portal, in one sentence.
    pub summary: &'static str,
    /// The tabs the provider adds to a resource's panel.
    pub resource_views: &'static [ResourceView],
    /// The provider's header action, if it has one.
    pub header: Option<HeaderAction>,
    /// The pages the provider adds to the portal's navigation.
    pub pages: &'static [Page],
    /// The places the provider adds to the portal's search box.
    pub search: &'static [SearchProvider],
    /// The provider's built files, including every module the declarations name.
    pub files: &'static [File],
}
