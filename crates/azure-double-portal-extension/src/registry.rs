use std::collections::HashSet;
use std::error::Error;
use std::fmt;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::declaration::{AppliesTo, File, PortalExtension};
use crate::host::HOST_FILES;

/// The extensions of the providers that are installed, validated, ready to list and serve, and the
/// providers whose declarations were refused.
#[derive(Debug)]
pub struct PortalExtensions {
    installed: Vec<(String, PortalExtension)>,
    refused: Vec<(String, ExtensionError)>,
}

/// Why a provider's extension is refused. [`PortalExtensions::gather`] records it and lists it in
/// the descriptor's `refused` list; [`PortalExtensions::new`] returns it.
#[derive(Debug, PartialEq, Eq)]
pub enum ExtensionError {
    /// A provider's name is not a lowercase word, so it cannot name a folder or a route.
    InvalidProvider(String),
    /// Two providers have the same name.
    DuplicateProvider(String),
    /// A tab, page, action, or search provider has an id that is not a lowercase word.
    InvalidId {
        /// The provider that declares it.
        provider: String,
        /// The id.
        id: String,
    },
    /// Two tabs, two pages, or two search providers of one provider have the same id.
    DuplicateId {
        /// The provider that declares them.
        provider: String,
        /// The id.
        id: String,
    },
    /// A title, summary, label, or scope is empty, so a person would see nothing explaining it.
    MissingText {
        /// The provider that declares it.
        provider: String,
        /// The id of the part that has no text, or the provider's name for its own text.
        id: String,
        /// The empty field.
        field: &'static str,
    },
    /// A file's path is not plain segments of letters, digits, `.`, `_` and `-`, each starting with
    /// a letter or digit, separated by `/`.
    InvalidFilePath {
        /// The provider that declares it.
        provider: String,
        /// The path.
        path: String,
    },
    /// A provider lists the same file path twice.
    DuplicateFile {
        /// The provider that lists them.
        provider: String,
        /// The path.
        path: String,
    },
    /// A declaration names a module that is not one of the provider's files.
    MissingFile {
        /// The provider that declares it.
        provider: String,
        /// The module path.
        module: String,
    },
    /// A declaration names a module that is not JavaScript: its path does not end in `.js` or
    /// `.mjs`, so the server would not answer with a type the portal's browser runs as a module.
    /// A provider's other files, such as styles, data, and images, are not modules and stay valid.
    NotAScript {
        /// The provider that declares it.
        provider: String,
        /// The module path.
        module: String,
    },
    /// A view applies to no resource type, or to a type with no name, so its tabs never appear.
    NoResourceTypes {
        /// The provider that declares it.
        provider: String,
    },
}

impl fmt::Display for ExtensionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidProvider(name) => {
                write!(
                    f,
                    "the portal extension's provider name {name:?} must be a lowercase word"
                )
            }
            Self::DuplicateProvider(name) => write!(f, "two providers are named {name:?}"),
            Self::InvalidId { provider, id } => {
                write!(f, "{provider}: the id {id:?} must be a lowercase word")
            }
            Self::DuplicateId { provider, id } => {
                write!(f, "{provider}: the id {id:?} is declared twice")
            }
            Self::MissingText {
                provider,
                id,
                field,
            } => {
                write!(
                    f,
                    "{provider}: {id} has an empty {field}, and every part of the portal explains itself"
                )
            }
            Self::InvalidFilePath { provider, path } => {
                write!(
                    f,
                    "{provider}: the file path {path:?} must be plain segments separated by `/`"
                )
            }
            Self::DuplicateFile { provider, path } => {
                write!(f, "{provider}: the file {path:?} is listed twice")
            }
            Self::MissingFile { provider, module } => {
                write!(
                    f,
                    "{provider}: the module {module:?} is not one of its files"
                )
            }
            Self::NotAScript { provider, module } => {
                write!(
                    f,
                    "{provider}: the module {module:?} must be a script that ends in `.js` or `.mjs`"
                )
            }
            Self::NoResourceTypes { provider } => {
                write!(
                    f,
                    "{provider}: a view must apply to at least one named resource type"
                )
            }
        }
    }
}

impl Error for ExtensionError {}

/// A lowercase word: a letter, then lowercase letters, digits, and hyphens.
fn is_word(text: &str) -> bool {
    let mut characters = text.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && characters.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Plain segments of letters, digits, `.`, `_` and `-`, none empty, none `.` or `..`, and each
/// starting with a letter or digit, as the portal's own check of a module path requires.
fn is_plain_path(path: &str) -> bool {
    !path.is_empty()
        && path.split('/').all(|segment| {
            segment
                .chars()
                .next()
                .is_some_and(|first| first.is_ascii_alphanumeric())
                && segment
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        })
}

fn need_text(
    provider: &str,
    id: &str,
    field: &'static str,
    text: &str,
) -> Result<(), ExtensionError> {
    if text.trim().is_empty() {
        return Err(ExtensionError::MissingText {
            provider: provider.to_owned(),
            id: id.to_owned(),
            field,
        });
    }
    Ok(())
}

fn need_id(
    provider: &str,
    seen: &mut HashSet<&'static str>,
    id: &'static str,
) -> Result<(), ExtensionError> {
    if !is_word(id) {
        return Err(ExtensionError::InvalidId {
            provider: provider.to_owned(),
            id: id.to_owned(),
        });
    }
    if !seen.insert(id) {
        return Err(ExtensionError::DuplicateId {
            provider: provider.to_owned(),
            id: id.to_owned(),
        });
    }
    Ok(())
}

fn validate(provider: &str, extension: &PortalExtension) -> Result<(), ExtensionError> {
    if !is_word(provider) {
        return Err(ExtensionError::InvalidProvider(provider.to_owned()));
    }
    need_text(provider, provider, "title", extension.title)?;
    need_text(provider, provider, "summary", extension.summary)?;

    let mut paths = HashSet::new();
    for file in extension.files {
        if !is_plain_path(file.path) {
            return Err(ExtensionError::InvalidFilePath {
                provider: provider.to_owned(),
                path: file.path.to_owned(),
            });
        }
        if !paths.insert(file.path) {
            return Err(ExtensionError::DuplicateFile {
                provider: provider.to_owned(),
                path: file.path.to_owned(),
            });
        }
    }
    let own = |module: &str| -> Result<(), ExtensionError> {
        // The extension is compared exactly, as the browser asks for the path exactly: only
        // `.js` and `.mjs` are scripts, so `Tags.JS` and `tags.js.map` are not.
        let script = Path::new(module)
            .extension()
            .is_some_and(|extension| extension == "js" || extension == "mjs");
        if !script {
            return Err(ExtensionError::NotAScript {
                provider: provider.to_owned(),
                module: module.to_owned(),
            });
        }
        if paths.contains(module) {
            Ok(())
        } else {
            Err(ExtensionError::MissingFile {
                provider: provider.to_owned(),
                module: module.to_owned(),
            })
        }
    };

    let mut blades = HashSet::new();
    for view in extension.resource_views {
        if let AppliesTo::Types(types) = view.applies_to
            && (types.is_empty() || types.iter().any(|name| name.trim().is_empty()))
        {
            return Err(ExtensionError::NoResourceTypes {
                provider: provider.to_owned(),
            });
        }
        for blade in view.blades {
            need_id(provider, &mut blades, blade.id)?;
            need_text(provider, blade.id, "title", blade.title)?;
            need_text(provider, blade.id, "summary", blade.summary)?;
            own(blade.module)?;
        }
    }
    if let Some(action) = &extension.header {
        need_id(provider, &mut HashSet::new(), action.id)?;
        need_text(provider, action.id, "label", action.label)?;
        own(action.module)?;
    }
    let mut pages = HashSet::new();
    for page in extension.pages {
        need_id(provider, &mut pages, page.id)?;
        need_text(provider, page.id, "title", page.title)?;
        need_text(provider, page.id, "summary", page.summary)?;
        own(page.module)?;
    }
    let mut searches = HashSet::new();
    for search in extension.search {
        need_id(provider, &mut searches, search.id)?;
        need_text(provider, search.id, "scope", search.scope)?;
        need_text(provider, search.id, "label", search.label)?;
        own(search.module)?;
    }
    Ok(())
}

fn module_url(provider: &str, module: &str) -> String {
    format!("./extensions/{provider}/{module}")
}

fn entry(provider: &str, extension: &PortalExtension) -> Value {
    let mut entry = Map::new();
    entry.insert("provider".into(), json!(provider));
    entry.insert("title".into(), json!(extension.title));
    entry.insert("summary".into(), json!(extension.summary));
    if let Some(action) = &extension.header {
        entry.insert(
            "headerAction".into(),
            json!({ "id": action.id, "label": action.label, "module": module_url(provider, action.module) }),
        );
    }
    let blades: Vec<Value> = extension
        .resource_views
        .iter()
        .flat_map(|view| {
            let applies_to = match view.applies_to {
                AppliesTo::AllResourceTypes => json!("all"),
                AppliesTo::Types(types) => json!(types),
            };
            view.blades.iter().map(move |blade| {
                json!({
                    "id": blade.id,
                    "title": blade.title,
                    "summary": blade.summary,
                    "appliesTo": applies_to,
                    "module": module_url(provider, blade.module),
                })
            })
        })
        .collect();
    entry.insert("blades".into(), Value::Array(blades));
    let pages: Vec<Value> = extension
        .pages
        .iter()
        .map(|page| {
            json!({
                "id": page.id,
                "title": page.title,
                "summary": page.summary,
                "module": module_url(provider, page.module),
            })
        })
        .collect();
    entry.insert("pages".into(), Value::Array(pages));
    let search: Vec<Value> = extension
        .search
        .iter()
        .map(|search| {
            json!({
                "id": search.id,
                "scope": search.scope,
                "label": search.label,
                "module": module_url(provider, search.module),
            })
        })
        .collect();
    entry.insert("search".into(), Value::Array(search));
    Value::Object(entry)
}

impl PortalExtensions {
    /// Gathers the extensions of the installed providers, each with the provider's name, in the
    /// order the portal lists them. A provider whose declaration is refused is not listed and
    /// serves nothing; the others are unaffected, so one bad declaration does not stop the rest.
    /// [`PortalExtensions::refused`] and the `refused` list of the descriptor say which
    /// providers were refused and why.
    #[must_use]
    pub fn gather<'a>(installed: impl IntoIterator<Item = (&'a str, PortalExtension)>) -> Self {
        let mut names = HashSet::new();
        let mut gathered = Vec::new();
        let mut refused = Vec::new();
        for (provider, extension) in installed {
            if let Err(error) = validate(provider, &extension) {
                refused.push((provider.to_owned(), error));
            } else if names.insert(provider) {
                gathered.push((provider.to_owned(), extension));
            } else {
                refused.push((
                    provider.to_owned(),
                    ExtensionError::DuplicateProvider(provider.to_owned()),
                ));
            }
        }
        Self {
            installed: gathered,
            refused,
        }
    }

    /// Gathers the extensions of the installed providers like [`PortalExtensions::gather`], and
    /// stops at the first refusal. A provider's own tests use it to check that a declaration is
    /// valid.
    ///
    /// # Errors
    ///
    /// Returns the first problem found when a name or id is not a lowercase word, a name or id
    /// repeats, a title, summary, label, or scope is empty, a file path is not plain, a file path
    /// is listed twice, a declaration names a module that is not a script, a module is not among
    /// its provider's files, or a view applies to no resource types.
    pub fn new<'a>(
        installed: impl IntoIterator<Item = (&'a str, PortalExtension)>,
    ) -> Result<Self, ExtensionError> {
        let mut gathered = Self::gather(installed);
        if gathered.refused.is_empty() {
            Ok(gathered)
        } else {
            Err(gathered.refused.remove(0).1)
        }
    }

    /// The names of the installed providers, in listing order.
    pub fn providers(&self) -> impl Iterator<Item = &str> {
        self.installed.iter().map(|(name, _)| name.as_str())
    }

    /// The providers whose declarations were refused, in the order they were offered, each with
    /// the reason.
    pub fn refused(&self) -> impl Iterator<Item = (&str, &ExtensionError)> {
        self.refused
            .iter()
            .map(|(provider, error)| (provider.as_str(), error))
    }

    /// The JSON the portal reads at `GET /api/portal/extensions`: one entry for each installed
    /// provider, listing the parts it adds and the module that draws each, and a `refused` list
    /// with the provider and the problem of each declaration that was left out.
    #[must_use]
    pub fn descriptor(&self) -> Value {
        let extensions: Vec<Value> = self
            .installed
            .iter()
            .map(|(provider, extension)| entry(provider, extension))
            .collect();
        let refused: Vec<Value> = self
            .refused
            .iter()
            .map(|(provider, error)| json!({ "provider": provider, "problem": error.to_string() }))
            .collect();
        json!({ "extensions": extensions, "refused": refused })
    }

    /// The file the server answers `GET /extensions/{path}` with, if the path names one: the host
    /// script or styles, or a file of an installed provider. The match is exact on the decoded
    /// path, so a path that climbs out of a folder, repeats a separator, or names a provider that
    /// is not installed finds nothing.
    #[must_use]
    pub fn file(&self, path: &str) -> Option<File> {
        if let Some(host) = HOST_FILES.iter().find(|file| file.path == path) {
            return Some(*host);
        }
        let (provider, rest) = path.split_once('/')?;
        let (_, extension) = self.installed.iter().find(|(name, _)| name == provider)?;
        extension
            .files
            .iter()
            .find(|file| file.path == rest)
            .copied()
    }
}
