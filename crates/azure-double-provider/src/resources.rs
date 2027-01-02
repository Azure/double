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
//! provider publishes each resource in a scope through [`Resources::commit`], which ties the
//! resource to the incarnation of the scope that admitted it (an [`Admission`]), asks the scope
//! again after the publish, marks the resource confirmed, and asks once more. A scope whose
//! incarnation is gone by then refuses the write, and the provider takes the resource back. A
//! write that would replace a resource published under a later incarnation writes nothing, since
//! its own incarnation is gone, and the scope refuses it. Only a confirmed resource is readable,
//! and only while the incarnation that admitted it lives; a scope may also hide it until a
//! question tells the scope that a write confirmed it: that write's last question, or the
//! question of a later write under the admission it kept. A scope's delete doesn't wait for
//! writes in it.
//!
//! [`group_of`] and [`is_under`] read a group's identity from a path or a resource ID in one way
//! for every check: each segment percent-decoded, and compared without regard to ASCII case, as
//! Resource Manager treats group names.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use azure_double_state::{Precondition, Store};
use serde_json::Value;

use crate::Response;
use crate::registry::Handle;

/// The instance's one index of resource holders, which the platform supplies.
pub const RESOURCES: Handle<Resources> = Handle::new("platform.resources");

/// Which incarnation of its scope admitted a write, which write it is, and whether the write has
/// confirmed it.
///
/// A provider stores it with the resource it publishes through [`Resources::commit`], and passes it
/// back in [`Holdings::held`] and [`Resources::reachable`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Admission {
    /// The incarnation of the scope that admitted the write, as [`Scopes::enter`] returned it,
    /// or `None` when no registered scope keeps one for the resource. An incarnation is never
    /// reused: a scope deleted and created again with the same name is another incarnation, with
    /// a larger number, so of two incarnations of one scope the smaller is gone.
    pub incarnation: Option<u64>,
    /// The number the index's [`Resources::commit`] gives the write, never reused, so a scope
    /// can tell the writes in it apart. `0` is a resource that no commit wrote. A write that
    /// keeps the admission of the resource it updates, as [`Admission::replacing`] decides, keeps
    /// the number of the write that confirmed the resource.
    pub write: u64,
    /// Whether the write asked its scope again after it published, and the scope kept it, or the
    /// write keeps the admission of a resource whose write did.
    pub confirmed: bool,
}

impl Admission {
    /// This admission for a write that replaces `previous`, the admission of the resource it
    /// overwrites, if any. A write that updates a confirmed resource of the same incarnation
    /// keeps that resource's admission, confirmed and with the number of the write that confirmed
    /// it: a resource that was readable stays readable while the update publishes, and
    /// [`Resources::commit`] asks the scopes under the kept admission, so the update tells them
    /// the resource is confirmed even while the write that confirmed it waits to tell them. The
    /// choice reads only `previous`, which the provider's compare-and-swap on the resource checks,
    /// and nothing a scope keeps. Any other write is unconfirmed, under its own number.
    #[must_use]
    pub fn replacing(self, previous: Option<&Self>) -> Self {
        match previous {
            Some(previous) if previous.confirmed && previous.incarnation == self.incarnation => {
                *previous
            }
            _ => Self {
                confirmed: false,
                ..self
            },
        }
    }

    /// Whether this write was admitted under an earlier incarnation of the scope than `previous`,
    /// the admission of the resource the write would replace. That incarnation is gone, since a
    /// scope's next incarnation has a larger number, so the scope refuses the write when
    /// [`Resources::commit`] asks it after the publish. A provider that finds this writes
    /// nothing, so a stale write can't replace a resource of the later incarnation and then take
    /// it back. A write or resource under no incarnation predates nothing.
    #[must_use]
    pub fn predates(self, previous: &Self) -> bool {
        matches!(
            (self.incarnation, previous.incarnation),
            (Some(mine), Some(theirs)) if mine < theirs
        )
    }
}

/// One resource a provider holds, as the resource inventory projects it.
///
/// It holds the resource's Resource Manager document, or only the fields that identify it, its
/// `id`, `name`, `type` and `location`, and the admission it was published under.
#[derive(Clone, Debug, PartialEq)]
pub struct Holding {
    /// The resource with at least its `id`, `name`, `type` and `location`, spelled as a Resource
    /// Manager read answers them.
    pub resource: Value,
    /// The admission the provider stored with the resource.
    pub admission: Admission,
}

/// What one provider holds.
pub trait Holdings: Send + Sync {
    /// Each resource this provider holds, published or confirmed.
    fn held(&self) -> Vec<Holding>;
}

/// What one provider that keeps scopes says about a write to a resource in one of them.
pub trait Scopes: Send + Sync {
    /// The answer to a request that writes the resource at the request path `path`, when the
    /// scope that holds it refuses the write now, or `None` when the write may go on. `resources`
    /// is the instance's index, for a scope whose state depends on what it holds.
    fn refuse_write(&self, path: &str, resources: &Resources) -> Option<Response>;

    /// The incarnation of the scope that holds the resource at the request path `path`, for a
    /// write that is about to publish it, or the answer to the write when the scope refuses it
    /// now, such as a scope that is being deleted or is gone. Nothing is published then. `None`
    /// is a scope this provider keeps no incarnation for. A scope's later incarnation has a
    /// larger number, as [`Admission::predates`] relies on.
    ///
    /// # Errors
    ///
    /// Returns the answer to the write when the scope refuses it.
    ///
    /// The default refuses nothing and keeps no incarnation, for a provider whose scopes don't
    /// depend on the writes in them.
    fn enter(&self, path: &str, resources: &Resources) -> Result<Option<u64>, Response> {
        let _ = (path, resources);
        Ok(None)
    }

    /// The answer to a write that has published the resource at the request path `path` under
    /// `admission`, when the incarnation that admitted it is gone by now, so the write must take
    /// the resource back. [`Resources::commit`] asks this before and after it marks the resource
    /// confirmed, with the admission the write stored the resource under both times, so a scope
    /// can note the write at the first question and learn at the second that it confirmed the
    /// resource. A write that keeps a confirmed admission, as [`Admission::replacing`] decides,
    /// asks with it confirmed both times.
    ///
    /// # Errors
    ///
    /// Returns the answer to the write when the incarnation is gone.
    ///
    /// The default refuses nothing.
    fn confirm(
        &self,
        path: &str,
        admission: &Admission,
        resources: &Resources,
    ) -> Result<(), Response> {
        let _ = (path, admission, resources);
        Ok(())
    }

    /// Whether the resource with ID `id`, published under `admission`, may be read: the
    /// incarnation that admitted it still lives. The default is `true`.
    fn reachable(&self, id: &str, admission: &Admission, resources: &Resources) -> bool {
        let _ = (id, admission, resources);
        true
    }

    /// Whether the inventory, [`Resources::list`], lists the resource with ID `id`. It changes
    /// nothing that reads the resource, which [`Scopes::reachable`] decides. The default is `true`.
    fn listed(&self, id: &str, resources: &Resources) -> bool {
        let _ = (id, resources);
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
/// use azure_double_provider::resources::{Admission, Holding, Holdings, Resources};
/// use serde_json::json;
///
/// struct One(&'static str);
///
/// impl Holdings for One {
///     fn held(&self) -> Vec<Holding> {
///         vec![Holding {
///             resource: json!({"id": self.0, "type": "P/t", "name": "n", "location": "l"}),
///             admission: Admission::default(),
///         }]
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
    /// The number of the last write [`Resources::commit`] started.
    writes: Arc<AtomicU64>,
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
            .field("writes", &self.writes)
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
        !self.under(scope).is_empty()
    }

    /// The admission of every resource any registered provider holds under `scope`, as
    /// [`is_under`] compares their IDs.
    #[must_use]
    pub fn under(&self, scope: &str) -> Vec<Admission> {
        self.held()
            .into_iter()
            .filter(|holding| {
                holding.resource["id"]
                    .as_str()
                    .is_some_and(|id| is_under(id, scope))
            })
            .map(|holding| holding.admission)
            .collect()
    }

    /// Every readable resource any registered provider holds, of `resource_type` in any ASCII
    /// case when it's given, ordered by ID without regard to case. A resource is readable once
    /// its write confirmed it and while its scopes let it be read, as [`Resources::reachable`]
    /// answers. A resource that a registered [`Scopes`] doesn't list, as [`Scopes::listed`]
    /// answers, is left out.
    #[must_use]
    pub fn list(&self, resource_type: Option<&str>) -> Vec<Value> {
        let mut listed: Vec<Value> = self
            .held()
            .into_iter()
            .filter(|holding| {
                resource_type.is_none_or(|wanted| {
                    holding.resource["type"]
                        .as_str()
                        .is_some_and(|kind| kind.eq_ignore_ascii_case(wanted))
                })
            })
            .filter(|holding| {
                holding.admission.confirmed
                    && holding.resource["id"]
                        .as_str()
                        .is_some_and(|id| self.reachable(id, &holding.admission) && self.listed(id))
            })
            .map(|holding| holding.resource)
            .collect();
        listed.sort_by_cached_key(|resource| {
            resource["id"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase()
        });
        listed
    }

    fn held(&self) -> Vec<Holding> {
        self.holders
            .snapshot()
            .iter()
            .flat_map(|(_, holdings)| holdings.value.held())
            .collect()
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

    /// Publishes the resource at the request path `path` through the provider's three store
    /// writes, so the scopes and the write agree without a lock, and returns what the last one
    /// returned:
    ///
    /// 1. Every registered [`Scopes`] is asked with [`Scopes::enter`]. A scope that is being
    ///    deleted or is gone refuses the write, and nothing is published. The incarnation it
    ///    returns, with a new [`Admission::write`] number, is the write's [`Admission`].
    /// 2. `publish` writes the resource and returns what it wrote with the admission it stored
    ///    the resource under: the write's own, unconfirmed, or the confirmed admission of the
    ///    resource it updates, which [`Admission::replacing`] keeps. Nobody reads an unconfirmed
    ///    resource, and a scope's delete doesn't count it when it finishes. A write that
    ///    [`Admission::predates`] the resource it would replace writes nothing, and returns its
    ///    own admission, which the scope refuses in the next step.
    /// 3. Every scope is asked with [`Scopes::confirm`] about the stored admission. A scope whose
    ///    admitting incarnation is gone by now refuses the write: `retract` takes back what
    ///    `publish` wrote, and the refusal is returned. A delete that reached its end before this
    ///    ask counted nothing this write did, and this ask settles it if no request has. A scope
    ///    that keeps the write notes an unconfirmed admission's write as unconfirmed, and hears a
    ///    kept confirmed admission as confirmed, so the resource counts from here even while the
    ///    write that confirmed it waits to tell the scope.
    /// 4. `seal` marks the resource confirmed, on exactly the version `publish` wrote, and
    ///    returns what it wrote.
    /// 5. Every scope is asked again, with the stored admission confirmed. A scope that noted the
    ///    write counts the resource from here. A delete that reached its end while the scope
    ///    still noted the write finished without the resource, even if `seal` marked it before
    ///    the end; the scope refuses the write here, and `retract` takes back what `seal` wrote.
    ///
    /// # Errors
    ///
    /// Returns the answer of the first scope that refuses the write.
    pub fn commit<T>(
        &self,
        path: &str,
        publish: impl FnOnce(Admission) -> (T, Admission),
        seal: impl FnOnce(&T) -> T,
        retract: impl Fn(&T),
    ) -> Result<T, Response> {
        let scopes = self.scopes.snapshot();
        let mut admission = Admission {
            write: self.writes.fetch_add(1, Ordering::Relaxed) + 1,
            ..Admission::default()
        };
        for (_, scope) in scopes.iter() {
            if let Some(incarnation) = scope.value.enter(path, self)? {
                admission.incarnation = Some(incarnation);
            }
        }
        let ask = |admission: &Admission| {
            scopes
                .iter()
                .try_for_each(|(_, scope)| scope.value.confirm(path, admission, self))
        };
        let (published, stored) = publish(admission);
        if let Err(refused) = ask(&stored) {
            retract(&published);
            return Err(refused);
        }
        let sealed = seal(&published);
        let confirmed = Admission {
            confirmed: true,
            ..stored
        };
        if let Err(refused) = ask(&confirmed) {
            retract(&sealed);
            return Err(refused);
        }
        Ok(sealed)
    }

    /// Whether every registered [`Scopes`] lets the resource with ID `id`, published under
    /// `admission`, be read. Call it after reading the resource, so the scopes answer as of a
    /// moment no earlier than the read.
    #[must_use]
    pub fn reachable(&self, id: &str, admission: &Admission) -> bool {
        self.scopes
            .snapshot()
            .iter()
            .all(|(_, scope)| scope.value.reachable(id, admission, self))
    }

    /// Whether every registered [`Scopes`] lists the resource with ID `id` in the inventory.
    fn listed(&self, id: &str) -> bool {
        self.scopes
            .snapshot()
            .iter()
            .all(|(_, scope)| scope.value.listed(id, self))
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
    use std::sync::Arc;

    use serde_json::json;

    use super::{Admission, Holding, Holdings, Resources, Scopes, group_of, is_under};
    use crate::Response;

    struct Held(Vec<(&'static str, &'static str, bool)>);

    impl Holdings for Held {
        fn held(&self) -> Vec<Holding> {
            self.0
                .iter()
                .map(|&(id, kind, confirmed)| Holding {
                    resource: json!({"id": id, "type": kind}),
                    admission: Admission {
                        confirmed,
                        ..Admission::default()
                    },
                })
                .collect()
        }
    }

    /// A scope that hides every resource in the group named `gone`.
    struct Gone;

    impl Scopes for Gone {
        fn refuse_write(&self, _: &str, _: &Resources) -> Option<Response> {
            None
        }

        fn reachable(&self, id: &str, _: &Admission, _: &Resources) -> bool {
            !is_under(id, "/subscriptions/s/resourceGroups/gone")
        }
    }

    /// A listing holds only resources a read would answer, of the type in any letter case, in
    /// the order of their IDs without regard to case.
    #[test]
    fn a_listing_holds_only_readable_resources_in_id_order() {
        let resources = Resources::default();
        resources.register(
            "held",
            Arc::new(Held(vec![
                (
                    "/subscriptions/s/resourceGroups/g/providers/P/t/b",
                    "P/t",
                    true,
                ),
                (
                    "/subscriptions/s/resourceGroups/g/providers/P/t/A",
                    "p/T",
                    true,
                ),
                (
                    "/subscriptions/s/resourceGroups/g/providers/P/t/c",
                    "P/t",
                    false,
                ),
                (
                    "/subscriptions/s/resourceGroups/gone/providers/P/t/d",
                    "P/t",
                    true,
                ),
                (
                    "/subscriptions/s/resourceGroups/g/providers/P/u/e",
                    "P/u",
                    true,
                ),
            ])),
        );
        resources.govern("gone", Arc::new(Gone));
        let ids = |kind| -> Vec<String> {
            resources
                .list(kind)
                .iter()
                .map(|resource| resource["id"].as_str().unwrap_or_default().to_owned())
                .collect()
        };
        assert_eq!(
            ids(Some("P/T")),
            [
                "/subscriptions/s/resourceGroups/g/providers/P/t/A",
                "/subscriptions/s/resourceGroups/g/providers/P/t/b",
            ]
        );
        assert_eq!(ids(None).len(), 3);
        assert_eq!(ids(Some("P/v")), Vec::<String>::new());
    }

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
