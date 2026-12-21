//! Which resources exist under a Resource Manager scope, across every provider.
//!
//! A provider that keeps resources under resource groups registers what it holds with the
//! instance's one [`Resources`], which the platform supplies as [`RESOURCES`]. The Resource
//! Manager asks it before it deletes a group, and again when the delete would finish, so a group
//! that still holds a resource of any provider isn't deleted while the resource stays reachable.
//!
//! A provider that keeps scopes, as Resource Manager keeps resource groups, registers
//! [`Scopes`] with the same index. The instance's [`Gate`](crate::Gate) asks it about every
//! Resource Manager `PUT` that its authorizer lets through, before the provider that serves the
//! resource changes anything, so a scope that refuses writes, such as a group whose delete is in
//! progress, refuses them for every provider in one place.
//!
//! A write that the gate admitted can publish later, after a delete has started or finished. So a
//! provider publishes each resource in a scope through [`Resources::commit`], which asks the
//! scope again at the publish and holds it open to the write until the write has published.

use std::fmt;
use std::sync::Arc;

use azure_double_state::{Precondition, Store};

use crate::Response;
use crate::registry::Handle;

/// The instance's one index of resource holders, which the platform supplies.
pub const RESOURCES: Handle<Resources> = Handle::new("platform.resources");

/// What one provider holds: whether any of its resources has a resource ID under a scope.
pub trait Holdings: Send + Sync {
    /// Whether a resource this provider holds has a resource ID that starts with `scope`
    /// followed by `/`, compared without regard to case, as Resource Manager compares IDs.
    fn any_under(&self, scope: &str) -> bool;
}

/// What one provider that keeps scopes says about a write to a resource in one of them.
pub trait Scopes: Send + Sync {
    /// The answer to a request that writes the resource at the request path `path`, when the
    /// scope that holds it refuses the write now, or `None` when the write may go on. `resources`
    /// is the instance's index, for a scope whose state depends on what it holds.
    fn refuse_write(&self, path: &str, resources: &Resources) -> Option<Response>;

    /// Opens the scope that holds the resource at the request path `path` to one write that is
    /// about to publish the resource, and returns the scope's key to pass to [`Scopes::leave`]
    /// once the write has published or failed. While the scope is open to a write, it doesn't
    /// finish anything that depends on what it holds, such as its delete.
    ///
    /// It returns `Ok(None)` when the path isn't in a scope this provider keeps, and the answer
    /// to the write when the scope refuses it now, in which case nothing is open.
    ///
    /// # Errors
    ///
    /// Returns the answer to the write when the scope refuses it, such as a scope that is being
    /// deleted or is gone.
    ///
    /// The default opens nothing and refuses nothing, for a provider whose scopes don't depend on
    /// the writes in them.
    fn enter(&self, path: &str, resources: &Resources) -> Result<Option<String>, Response> {
        let _ = (path, resources);
        Ok(None)
    }

    /// Closes the scope under `key` to one write that [`Scopes::enter`] opened it to. The
    /// default does nothing, as the default [`Scopes::enter`] opens nothing.
    fn leave(&self, key: &str) {
        let _ = key;
    }
}

/// The scopes one write holds open while it publishes, closed when it drops, so a write that
/// fails or panics while it publishes doesn't hold a scope open.
struct Open(Vec<(Arc<dyn Scopes>, String)>);

impl Drop for Open {
    fn drop(&mut self) {
        for (scopes, key) in self.0.drain(..) {
            scopes.leave(&key);
        }
    }
}

/// Every provider's [`Holdings`], by the name each registered under. Every clone reads and
/// changes the same index.
///
/// # Examples
///
/// ```
/// use std::sync::Arc;
///
/// use azure_double_provider::resources::{Holdings, Resources};
///
/// struct One(&'static str);
///
/// impl Holdings for One {
///     fn any_under(&self, scope: &str) -> bool {
///         azure_double_provider::resources::is_under(self.0, scope)
///     }
/// }
///
/// let resources = Resources::default();
/// resources.register("one", Arc::new(One("/subscriptions/s/resourceGroups/g/providers/P/t/n")));
/// assert!(resources.any_under("/subscriptions/s/resourceGroups/G"));
/// assert!(!resources.any_under("/subscriptions/s/resourceGroups/g2"));
/// ```
#[derive(Clone, Default)]
pub struct Resources {
    holders: Arc<Store<Arc<dyn Holdings>>>,
    scopes: Arc<Store<Arc<dyn Scopes>>>,
}

impl fmt::Debug for Resources {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<String> = self
            .holders
            .snapshot()
            .iter()
            .map(|(name, _)| name.to_owned())
            .collect();
        let scopes: Vec<String> = self
            .scopes
            .snapshot()
            .iter()
            .map(|(name, _)| name.to_owned())
            .collect();
        f.debug_struct("Resources")
            .field("holders", &names)
            .field("scopes", &scopes)
            .finish()
    }
}

impl Resources {
    /// Registers `holdings` under `name`, replacing what `name` registered before.
    pub fn register(&self, name: &str, holdings: Arc<dyn Holdings>) {
        // An unconditional write can't fail.
        let _ = self.holders.put(name, holdings, Precondition::None);
    }

    /// Whether any registered provider holds a resource under `scope`.
    #[must_use]
    pub fn any_under(&self, scope: &str) -> bool {
        self.holders
            .snapshot()
            .iter()
            .any(|(_, holdings)| holdings.value.any_under(scope))
    }

    /// Registers `scopes` under `name`, replacing what `name` registered before.
    pub fn govern(&self, name: &str, scopes: Arc<dyn Scopes>) {
        // An unconditional write can't fail.
        let _ = self.scopes.put(name, scopes, Precondition::None);
    }

    /// The answer of the first registered [`Scopes`] that refuses a write to the resource at
    /// `path`, or `None` when none does.
    #[must_use]
    pub fn refuse_write(&self, path: &str) -> Option<Response> {
        self.scopes
            .snapshot()
            .iter()
            .find_map(|(_, scopes)| scopes.value.refuse_write(path, self))
    }

    /// Runs `publish`, the step that makes the resource at the request path `path` reachable,
    /// with every scope that holds it open to the write, and returns what `publish` returns.
    ///
    /// A provider calls this around the one store write that publishes a resource in a scope, so
    /// the scope and the write agree without a lock: a scope that is being deleted or is gone
    /// refuses the write before it publishes, and a scope that is open to the write doesn't
    /// finish its delete until the write has published, when the delete sees the resource. Each
    /// scope closes when `publish` returns or panics.
    ///
    /// # Errors
    ///
    /// Returns the answer of the first scope that refuses the write. Nothing is published then.
    pub fn commit<T>(&self, path: &str, publish: impl FnOnce() -> T) -> Result<T, Response> {
        let mut open = Open(Vec::new());
        for (_, scopes) in self.scopes.snapshot().iter() {
            if let Some(key) = scopes.value.enter(path, self)? {
                open.0.push((Arc::clone(&scopes.value), key));
            }
        }
        let published = publish();
        drop(open);
        Ok(published)
    }
}

/// Whether resource ID `id` is under `scope`: it starts with `scope` and a `/`, without regard
/// to case.
#[must_use]
pub fn is_under(id: &str, scope: &str) -> bool {
    id.len() > scope.len()
        && id.as_bytes()[scope.len()] == b'/'
        && id
            .get(..scope.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scope))
}

#[cfg(test)]
mod tests {
    use super::is_under;

    #[test]
    fn a_scope_covers_only_ids_below_it() {
        let id = "/subscriptions/s/resourceGroups/g/providers/Microsoft.KeyVault/vaults/v";
        assert!(is_under(id, "/subscriptions/s/resourceGroups/g"));
        assert!(is_under(id, "/SUBSCRIPTIONS/S/RESOURCEGROUPS/G"));
        assert!(!is_under(id, "/subscriptions/s/resourceGroups/g2"));
        assert!(!is_under(id, "/subscriptions/s/resourceGroups/"));
        assert!(!is_under(
            "/subscriptions/s/resourceGroups/g",
            "/subscriptions/s/resourceGroups/g"
        ));
        assert!(!is_under(
            "/subscriptions/s/resourceGroups/gx/p",
            "/subscriptions/s/resourceGroups/g"
        ));
    }
}
