//! Reads Markdown the way GitHub shows it, for the checks that follow links between pages.
//!
//! [`anchors`] is the one place that finds the fragment GitHub gives each heading of a page, and
//! [`decoded`] reads the `%` escapes of a link's path and fragment, so the checks that compare a
//! link's fragment with a page's headings find the same anchors and read a fragment the same way.
//! [`outside_code`], [`lines`], and [`without_code`] say which text of a page is prose rather
//! than code, and [`definition`] reads the target of a link reference definition.
//!
//! ```
//! let page = "# The _Guide_\n\nTools &amp; tips\n---\n\n```\n# Not a heading\n```\n";
//! let anchors = azure_double_markdown::anchors(page);
//!
//! assert!(anchors.contains("the-guide"));
//! assert!(anchors.contains("tools--tips"));
//! assert!(!anchors.contains("not-a-heading"));
//! ```

mod anchors;
mod lines;
mod percent;

pub use anchors::{anchors, definition};
pub use lines::{lines, outside_code, without_code};
pub use percent::decoded;
