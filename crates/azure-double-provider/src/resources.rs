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
//! scope before the publish and again after it, and takes the resource back when the scope is
//! gone by then. A scope's delete doesn't wait for writes in it.
//!
//! [`group_of`] and [`is_under`] read a group's identity from a path or a resource ID in one way
//! for every check: each segment percent-decoded, and compared without regard to ASCII case, as
//! Resource Manager treats group names.

use std::fmt;
use std::sync::Arc;

use azure_double_state::{Precondition, Store};

use crate::Response;
use crate::registry::Handle;

/// The instance's one index of resource holders, which the platform supplies.
pub const RESOURCES: Handle<Resources> = Handle::new("platform.resources");

/// What one provider holds: whether any of its resources has a resource ID under a scope.
pub trait Holdings: Send + Sync {
    /// Whether a resource this provider holds, published or not yet confirmed, has a resource ID
    /// under `scope`, as [`is_under`] compares them.
    fn any_under(&self, scope: &str) -> bool;
}

/// What one provider that keeps scopes says about a write to a resource in one of them.
pub trait Scopes: Send + Sync {
    /// The answer to a request that writes the resource at the request path `path`, when the
    /// scope that holds it refuses the write now, or `None` when the write may go on. `resources`
    /// is the instance's index, for a scope whose state depends on what it holds.
    fn refuse_write(&self, path: &str, resources: &Resources) -> Option<Response>;

    /// The answer to a write that is about to publish the resource at the request path `path`,
    /// when the scope that holds it refuses the write now, such as a scope that is being deleted
    /// or is gone. Nothing is published then.
    ///
    /// # Errors
    ///
    /// Returns the answer to the write when the scope refuses it.
    ///
    /// The default refuses nothing, for a provider whose scopes don't depend on the writes in
    /// them.
    fn enter(&self, path: &str, resources: &Resources) -> Result<(), Response> {
        let _ = (path, resources);
        Ok(())
    }

    /// The answer to a write that has just published the resource at the request path `path`,
    /// when the scope that holds it is gone by now, so the write must take the resource back.
    ///
    /// # Errors
    ///
    /// Returns the answer to the write when the scope is gone.
    ///
    /// The default refuses nothing.
    fn confirm(&self, path: &str, resources: &Resources) -> Result<(), Response> {
        let _ = (path, resources);
        Ok(())
    }

    /// Whether the scope that holds the resource with ID `id` still exists, so the resource may
    /// be read. A resource that a write published into a scope that was gone by then isn't
    /// readable while the write takes it back. The default is `true`.
    fn reachable(&self, id: &str) -> bool {
        let _ = id;
        true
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

    /// Runs `publish`, the one store write that makes the resource at the request path `path`
    /// reachable, between two questions to every registered [`Scopes`], and returns what
    /// `publish` returns.
    ///
    /// A provider calls this around the write that publishes a resource in a scope, so the scope
    /// and the write agree without a lock. Before the publish, a scope that is being deleted or is
    /// gone refuses the write, and nothing is published. After it, a scope that is gone by then,
    /// because its delete finished while the write ran, refuses it too: `commit` calls `retract`
    /// with what `publish` returned, to take the resource back, and returns the refusal. Until
    /// then [`Resources::reachable`] hides the resource. A delete that finishes after the
    /// publish sees the resource through the provider's [`Holdings`], so it keeps its group.
    ///
    /// # Errors
    ///
    /// Returns the answer of the first scope that refuses the write, before or after the publish.
    pub fn commit<T>(
        &self,
        path: &str,
        publish: impl FnOnce() -> T,
        retract: impl FnOnce(&T),
    ) -> Result<T, Response> {
        let scopes = self.scopes.snapshot();
        for (_, scope) in scopes.iter() {
            scope.value.enter(path, self)?;
        }
        let published = publish();
        for (_, scope) in scopes.iter() {
            if let Err(refused) = scope.value.confirm(path, self) {
                retract(&published);
                return Err(refused);
            }
        }
        Ok(published)
    }

    /// Whether every registered [`Scopes`] still holds the scope of the resource with ID `id`, so
    /// a provider may answer a read of it.
    #[must_use]
    pub fn reachable(&self, id: &str) -> bool {
        self.scopes
            .snapshot()
            .iter()
            .all(|(_, scope)| scope.value.reachable(id))
    }
}

/// The subscription and the resource group of a resource under a resource group.
///
/// `path` is a request path or a resource ID. Each part is percent-decoded; compare them without
/// regard to ASCII case, as Resource Manager does. Any other path is `None`.
#[must_use]
pub fn group_of(path: &str) -> Option<(String, String)> {
    let segments: Vec<&str> = path.split('/').collect();
    let [
        "",
        subscriptions,
        subscription,
        groups,
        name,
        providers,
        _,
        _,
        _,
        ..,
    ] = segments.as_slice()
    else {
        return None;
    };
    let under_group = decode(subscriptions).eq_ignore_ascii_case("subscriptions")
        && decode(groups).eq_ignore_ascii_case("resourceGroups")
        && decode(providers).eq_ignore_ascii_case("providers");
    under_group.then(|| (decode(subscription), decode(name)))
}

/// `text` with its percent-encoded bytes decoded. A `%` that doesn't start an escape stays.
#[must_use]
pub fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = bytes
            .get(index + 1..index + 3)
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (bytes[index], escaped) {
            (b'%', Some(byte)) => {
                decoded.push(byte);
                index += 3;
            }
            (byte, _) => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// Whether resource ID `id` is under `scope`.
///
/// `scope`'s segments are the first of `id`'s, and `id` has more. Each pair of segments is compared percent-decoded and without regard to ASCII
/// case, as [`group_of`] reads them, so `/resourceGroups/demo%2Dgroup` is under
/// `/resourcegroups/Demo-Group`.
#[must_use]
pub fn is_under(id: &str, scope: &str) -> bool {
    let mut ids = id.split('/');
    let covered = scope.split('/').all(|part| {
        ids.next()
            .is_some_and(|segment| decode(segment).eq_ignore_ascii_case(&decode(part)))
    });
    covered && ids.next().is_some_and(|segment| !segment.is_empty())
}

#[cfg(test)]
mod tests {
    use super::{group_of, is_under};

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

    /// An escaped group segment names the same group as the decoded one, in any letter case, in
    /// both the holdings check and the group a write is admitted against.
    #[test]
    fn an_escaped_group_name_is_the_same_group() {
        let id =
            "/subscriptions/s/resourceGroups/demo%2Dgroup/providers/Microsoft.KeyVault/vaults/v";
        assert!(is_under(id, "/subscriptions/s/resourceGroups/demo-group"));
        assert!(is_under(id, "/subscriptions/S/resourcegroups/DEMO-GROUP"));
        assert!(!is_under(id, "/subscriptions/s/resourceGroups/demo"));
        assert_eq!(
            group_of(id),
            Some(("s".to_owned(), "demo-group".to_owned()))
        );
        // A decoded `/` stays inside its segment, so it can't make a resource look as if it were
        // under another group.
        let slashed = "/subscriptions/s/resourceGroups/a%2Fb/providers/P/t/n";
        assert!(!is_under(slashed, "/subscriptions/s/resourceGroups/a"));
    }
}
