//! The registry's management operations. `azure-double service show` and the
//! `/api/management/service` route report which services run, why each started, and whether each
//! optional integration is present. `azure-double service list` and `/api/management/services`
//! list every declared service by category, and the portal's All services page shows that list.
//! Each running service's entry gives the resource types it serves and how many of each the
//! inventory lists.
//! `azure-double resource list` and `/api/management/resources` list those resources.
//! `azure-double resource search` and `/api/management/search` find the services, resource types,
//! resources, resource groups, subscriptions, users, groups and applications whose name or ID holds
//! a query, as the portal's search box shows them.
//!
//! Every instance reports its registry, so these operations are built in like the service clock's.

use std::sync::Arc;

use azure_double_arm::ResourceGroups;
use azure_double_directory::{Collection, Directory, Resource, Tenant};
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::registry::{ResourceTypes, Roster};
use azure_double_provider::resources::{self, Resources};
use azure_double_provider::{
    Bytes, Call, Field, Kind, Manage, ManagementError, Operation, Output, Provider, Record, Reply,
    Response, Route,
};
use serde_json::{Map, Value, json};

const SHOW: &str = "service-show";
const LIST: &str = "service-list";
const RESOURCES: &str = "resource-list";
const SEARCH: &str = "resource-search";

/// The longest query `resource search` takes, in characters.
const QUERY_MAX: usize = 100;
/// The most matches of each kind `resource search` returns, and how many it returns by default:
/// the eight the portal's search box shows in each group.
const LIMIT_MAX: usize = 50;
const LIMIT_DEFAULT: usize = 8;

const LISTING: &[Field] = &[
    Field {
        name: "name",
        kind: Kind::Text,
        required: true,
        summary: "The service's name, the word `--service` takes.",
    },
    Field {
        name: "title",
        kind: Kind::Text,
        required: true,
        summary: "The name a person knows the service by, such as Azure Key Vault.",
    },
    Field {
        name: "category",
        kind: Kind::Text,
        required: true,
        summary: "The group the service is listed under, following the Azure product categories, such as Security.",
    },
    Field {
        name: "summary",
        kind: Kind::Text,
        required: true,
        summary: "What the service does, in one sentence.",
    },
    Field {
        name: "running",
        kind: Kind::Boolean,
        required: true,
        summary: "Whether the service runs in this instance.",
    },
    Field {
        name: "start",
        kind: Kind::Text,
        required: false,
        summary: "The option that starts the service, or null when it runs.",
    },
    Field {
        name: "resourceTypes",
        kind: Kind::List,
        required: true,
        summary: "Each top-level Resource Manager type the running service serves in resource groups, such as a namespace and not its queues, with the number of resources of that type the inventory lists.",
    },
];

const TYPE: Field = Field {
    name: "type",
    kind: Kind::Text,
    required: false,
    summary: "Only resources of this Resource Manager type, such as Microsoft.KeyVault/vaults, compared without regard to case.",
};

const RESOURCE: &[Field] = &[
    Field {
        name: "id",
        kind: Kind::Text,
        required: true,
        summary: "The resource's Resource Manager ID.",
    },
    Field {
        name: "name",
        kind: Kind::Text,
        required: true,
        summary: "The resource's name.",
    },
    Field {
        name: "type",
        kind: Kind::Text,
        required: true,
        summary: "The resource's type, such as Microsoft.KeyVault/vaults.",
    },
    Field {
        name: "location",
        kind: Kind::Text,
        required: true,
        summary: "The region the resource was created in.",
    },
    Field {
        name: "subscriptionId",
        kind: Kind::Text,
        required: true,
        summary: "The subscription that holds the resource.",
    },
    Field {
        name: "resourceGroup",
        kind: Kind::Text,
        required: true,
        summary: "The resource group that holds the resource.",
    },
];

const QUERY: Field = Field {
    name: "query",
    kind: Kind::Text,
    required: true,
    summary: "The text to find, 1 to 100 characters, compared without regard to case with the name and ID of each service, resource type, resource, resource group, subscription, user, group and application.",
};

const LIMIT: Field = Field {
    name: "limit",
    kind: Kind::Integer,
    required: false,
    summary: "The most matches of each kind to return, 1 to 50. Leave it out for 8.",
};

const MATCH: &[Field] = &[
    Field {
        name: "kind",
        kind: Kind::Text,
        required: true,
        summary: "What matched: service, resourceType, resource, resourceGroup, subscription, user, group or application.",
    },
    Field {
        name: "name",
        kind: Kind::Text,
        required: true,
        summary: "The name a person knows it by: the service's title, the type, the resource's or resource group's name, or the display name of the subscription or directory object, or its ID when it has none.",
    },
    Field {
        name: "id",
        kind: Kind::Text,
        required: true,
        summary: "The service's name, the type, the Resource Manager ID of the resource, resource group or subscription, or the directory object's ID.",
    },
    Field {
        name: "detail",
        kind: Kind::Text,
        required: true,
        summary: "The service's category, the title of the service that serves the type, the resource's type, the resource group's subscription, the user's principal name, the application's app ID, or the tenant of a subscription or group.",
    },
    Field {
        name: "tenant",
        kind: Kind::Text,
        required: false,
        summary: "The tenant that holds the resource group's subscription, the subscription or the directory object, whose entry the portal's Directory page opens. Absent for the other kinds.",
    },
    Field {
        name: "total",
        kind: Kind::Integer,
        required: true,
        summary: "How many matches of this kind there are, including those past the limit.",
    },
];

const RUNNING: Field = Field {
    name: "running",
    kind: Kind::List,
    required: true,
    summary: "The services that run, in the order they were built, each with why it started (core, asked for, or needed by a service that was asked for) and the listeners it serves in hosts.",
};

const INTEGRATIONS: Field = Field {
    name: "integrations",
    kind: Kind::List,
    required: true,
    summary: "Each optional integration of a running service, and whether the service that offers it is present.",
};

const NOT_STARTED: Field = Field {
    name: "notStarted",
    kind: Kind::List,
    required: true,
    summary: "The services that are declared and don't run, each with the option that starts it.",
};

const REPORT: &[Field] = &[RUNNING, INTEGRATIONS, NOT_STARTED];

/// Reports the registry's roster and the resources the inventory lists. It also searches the
/// resource groups Resource Manager holds and the tenants in the directory, when those run.
pub(crate) struct Services {
    roster: Roster,
    resource_types: ResourceTypes,
    resources: Resources,
    directory: Option<Arc<Directory>>,
    resource_groups: Option<Arc<ResourceGroups>>,
}

/// One thing a search can find: its name, its ID, the detail shown beside it, and the tenant that
/// holds it, for the kinds a tenant holds.
struct Candidate {
    name: String,
    id: String,
    detail: String,
    tenant: Option<String>,
}

impl Candidate {
    fn new(name: &str, id: &str, detail: &str) -> Self {
        Self {
            name: name.to_owned(),
            id: id.to_owned(),
            detail: detail.to_owned(),
            tenant: None,
        }
    }

    fn in_tenant(self, tenant: &Tenant) -> Self {
        Self {
            tenant: Some(tenant.id().to_owned()),
            ..self
        }
    }
}

/// A directory object's display name, or its ID when it has none.
fn named(resource: &Resource) -> &str {
    match resource.display_name() {
        "" => resource.id(),
        name => name,
    }
}

impl std::fmt::Debug for Services {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Services")
            .field("roster", &self.roster)
            .finish_non_exhaustive()
    }
}

impl Services {
    pub(crate) fn new(
        roster: Roster,
        resource_types: ResourceTypes,
        resources: Resources,
        directory: Option<Arc<Directory>>,
        resource_groups: Option<Arc<ResourceGroups>>,
    ) -> Self {
        Self {
            roster,
            resource_types,
            resources,
            directory,
            resource_groups,
        }
    }

    fn list(&self) -> Vec<Record> {
        let inventory = self.inventory(None);
        self.roster
            .listings()
            .iter()
            .map(|listing| {
                let types: Vec<Value> = if listing.running {
                    self.resource_types
                        .in_groups(listing.name)
                        .into_iter()
                        .map(|kind| {
                            let count = inventory
                                .iter()
                                .filter(|resource| {
                                    resource["type"]
                                        .as_str()
                                        .is_some_and(|held| held.eq_ignore_ascii_case(kind))
                                })
                                .count();
                            json!({"type": kind, "count": count})
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                record(json!({
                    "name": listing.name,
                    "title": listing.title,
                    "category": listing.category.name(),
                    "summary": listing.summary,
                    "running": listing.running,
                    "start": listing.start(),
                    "resourceTypes": types,
                }))
            })
            .collect()
    }

    /// The services, resource types, resources, resource groups, subscriptions, users, groups
    /// and applications whose name or ID holds `query`, without regard to case, in that order, at
    /// most `limit` of each kind. Each kind comes best match first, as [`rank`] orders them, and
    /// matches that rank the same keep the order their listing gives them: `service list`,
    /// `resource list`, Resource Manager's groups in subscription and name order, and the
    /// directory's objects in tenant and ID order. Only what those listings show can match, so a
    /// group whose subscription no tenant holds or is in a state that refuses a read, such as
    /// `Deleted`, or whose delete has finished, never does. It
    /// reads only the names, IDs and details a result shows, never a password or a client secret.
    fn search(
        &self,
        query: Option<&str>,
        limit: Option<i64>,
    ) -> Result<Vec<Record>, ManagementError> {
        let query = query.unwrap_or_default().trim();
        if query.is_empty() {
            return Err(ManagementError::invalid_input(format!(
                "The query is empty. Send 1 to {QUERY_MAX} characters to search for."
            )));
        }
        let length = query.chars().count();
        if length > QUERY_MAX {
            return Err(ManagementError::invalid_input(format!(
                "The query is {length} characters long. Send 1 to {QUERY_MAX} characters to search for."
            )));
        }
        let limit = limit.map_or(Ok(LIMIT_DEFAULT), |sent| {
            usize::try_from(sent)
                .ok()
                .filter(|limit| (1..=LIMIT_MAX).contains(limit))
                .ok_or_else(|| {
                    ManagementError::invalid_input(format!(
                        "The limit {sent} is out of range. Send 1 to {LIMIT_MAX}, or leave out limit for {LIMIT_DEFAULT} matches of each kind."
                    ))
                })
        })?;
        let query = query.to_lowercase();
        let listings = self.list();
        let services = listings
            .iter()
            .map(|listing| {
                let field = |name| listing.fields[name].as_str().unwrap_or_default();
                Candidate::new(field("title"), field("name"), field("category"))
            })
            .collect();
        let types = listings
            .iter()
            .flat_map(|listing| {
                let title = listing.fields["title"].as_str().unwrap_or_default();
                listing.fields["resourceTypes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(move |kind| {
                        let kind = kind["type"].as_str().unwrap_or_default();
                        Candidate::new(kind, kind, title)
                    })
            })
            .collect();
        let resources = self
            .resources(None)?
            .iter()
            .map(|resource| {
                let field = |name| resource.fields[name].as_str().unwrap_or_default();
                Candidate::new(field("name"), field("id"), field("type"))
            })
            .collect();
        let tenants = self
            .directory
            .as_ref()
            .map(|directory| directory.tenants())
            .unwrap_or_default();
        let mut found = Vec::new();
        for (kind, candidates) in [
            ("service", services),
            ("resourceType", types),
            ("resource", resources),
            ("resourceGroup", self.resource_groups(&tenants)),
            (
                "subscription",
                held(&tenants, Collection::Subscriptions, |tenant, _| {
                    tenant.display_name().to_owned()
                }),
            ),
            (
                "user",
                held(&tenants, Collection::Users, |_, user| {
                    graph_text(user, "userPrincipalName")
                }),
            ),
            (
                "group",
                held(&tenants, Collection::Groups, |tenant, _| {
                    tenant.display_name().to_owned()
                }),
            ),
            (
                "application",
                held(&tenants, Collection::Applications, |_, application| {
                    graph_text(application, "appId")
                }),
            ),
        ] {
            found.extend(best(kind, candidates, &query, limit));
        }
        Ok(found)
    }

    /// The resource groups Resource Manager holds, in subscription and name order, each with the
    /// display name of its subscription as its detail, or none when Resource Manager doesn't run.
    fn resource_groups(&self, tenants: &[Arc<Tenant>]) -> Vec<Candidate> {
        let Some(groups) = &self.resource_groups else {
            return Vec::new();
        };
        groups
            .list()
            .into_iter()
            .filter_map(|(tenant, subscription, group)| {
                let tenant = tenants.iter().find(|candidate| candidate.id() == tenant)?;
                let id = group["id"].as_str().unwrap_or_default();
                let subscription = tenant.resource(Collection::Subscriptions, &subscription)?;
                Some(
                    Candidate::new(
                        group["name"].as_str().unwrap_or_default(),
                        id,
                        named(subscription),
                    )
                    .in_tenant(tenant),
                )
            })
            .collect()
    }

    /// The resources of type `kind`, or of every type, or the not-started error when `kind` is a
    /// type that no running service serves and a service that isn't running does.
    fn resources(&self, kind: Option<&str>) -> Result<Vec<Record>, ManagementError> {
        let stopped = kind
            .filter(|kind| {
                !self
                    .resource_types
                    .served()
                    .any(|entry| entry.resource_type.eq_ignore_ascii_case(kind))
            })
            .and_then(|kind| self.roster.not_started_serving(kind));
        if let Some(service) = stopped {
            return Err(ManagementError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "ServiceNotStarted",
                service.message(),
            ));
        }
        Ok(self
            .inventory(kind)
            .into_iter()
            .map(|resource| {
                let id = resource["id"].as_str().unwrap_or_default();
                let (subscription, group) = resources::group_of(id).unwrap_or_default();
                record(json!({
                    "id": id,
                    "name": resource["name"],
                    "type": resource["type"],
                    "location": resource["location"],
                    "subscriptionId": subscription,
                    "resourceGroup": group,
                }))
            })
            .collect())
    }

    /// The listed resources of type `kind`, or of every type, that the inventory counts and lists:
    /// those of a type a running service serves as a top-level type in resource groups, as
    /// [`ResourceTypes::in_groups`] answers, whose ID names the resource directly in a resource
    /// group. A child resource, such as a queue, or a resource at subscription scope stays out,
    /// though a provider may still hold it for group deletion.
    fn inventory(&self, kind: Option<&str>) -> Vec<Value> {
        let served: Vec<&str> = self
            .roster
            .listings()
            .iter()
            .filter(|listing| listing.running)
            .flat_map(|listing| self.resource_types.in_groups(listing.name))
            .collect();
        self.resources
            .list(kind)
            .into_iter()
            .filter(|resource| {
                resource["type"].as_str().is_some_and(|held| {
                    served.iter().any(|kind| kind.eq_ignore_ascii_case(held))
                        && resource["id"]
                            .as_str()
                            .is_some_and(|id| names_in_group(id, held))
                })
            })
            .collect()
    }
}

/// Whether resource ID `id` names a resource of type `kind` directly in a resource group:
/// `/subscriptions/{s}/resourceGroups/{g}/providers/{namespace}/{type}/{name}`, with the
/// namespace and type matching `kind` in any ASCII case.
fn names_in_group(id: &str, kind: &str) -> bool {
    let segments: Vec<&str> = id.split('/').collect();
    let [.., namespace, type_name, name] = segments.as_slice() else {
        return false;
    };
    segments.len() == 9
        && !name.is_empty()
        && resources::group_of(id).is_some()
        && format!(
            "{}/{}",
            resources::decode(namespace),
            resources::decode(type_name)
        )
        .eq_ignore_ascii_case(kind)
}

/// The `candidates` of `kind` that match `query`, best match first as [`rank`] orders them, at
/// most `limit` of them, each with the `total` that match.
fn best(kind: &str, candidates: Vec<Candidate>, query: &str, limit: usize) -> Vec<Record> {
    let mut matches: Vec<(u8, Candidate)> = candidates
        .into_iter()
        .filter_map(|candidate| Some((rank(query, &candidate.name, &candidate.id)?, candidate)))
        .collect();
    matches.sort_by_key(|(rank, _)| *rank);
    let total = matches.len();
    matches
        .into_iter()
        .take(limit)
        .map(|(_, candidate)| {
            let mut fields = Map::new();
            fields.insert("kind".into(), json!(kind));
            fields.insert("name".into(), json!(candidate.name));
            fields.insert("id".into(), json!(candidate.id));
            fields.insert("detail".into(), json!(candidate.detail));
            if let Some(tenant) = candidate.tenant {
                fields.insert("tenant".into(), json!(tenant));
            }
            fields.insert("total".into(), json!(total));
            record(Value::Object(fields))
        })
        .collect()
}

/// Every object in `collection` of each of `tenants`, in tenant and ID order, with the detail
/// `detail` gives it. A subscription's ID is its Resource Manager ID.
fn held(
    tenants: &[Arc<Tenant>],
    collection: Collection,
    detail: impl Fn(&Tenant, &Resource) -> String,
) -> Vec<Candidate> {
    tenants
        .iter()
        .flat_map(|tenant| {
            tenant
                .resources(collection)
                .map(move |object| (tenant.as_ref(), object))
        })
        .map(|(tenant, object)| {
            let id = if matches!(collection, Collection::Subscriptions) {
                format!("/subscriptions/{}", object.id())
            } else {
                object.id().to_owned()
            };
            Candidate::new(named(object), &id, &detail(tenant, object)).in_tenant(tenant)
        })
        .collect()
}

/// The text of the Microsoft Graph field `field` of `object`, which never holds a password or a
/// client secret, or an empty string.
fn graph_text(object: &Resource, field: &str) -> String {
    object
        .graph()
        .get(field)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn record(fields: Value) -> Record {
    Record {
        fields: match fields {
            Value::Object(fields) => fields,
            _ => Map::new(),
        },
        version: None,
    }
}

/// How well a search match with this `name` and `id` answers `query`, which is already lower case:
/// lower is better, and `None` is no match. It is the rule the portal's `rankMatch` applies to a
/// search provider's results, with the name as the title and the ID as the other field: the name
/// ranks 0 to 3, as [`field_rank`] gives them, and a match only in the ID ranks 10 more.
fn rank(query: &str, name: &str, id: &str) -> Option<u8> {
    field_rank(query, name).or_else(|| field_rank(query, id).map(|rank| 10 + rank))
}

/// 0 when `field` is `query` without regard to case, 1 when it starts with it, 2 when a word in it
/// does (the query follows a character that is neither a letter nor a digit), 3 when it holds it
/// anywhere else, and `None` when it doesn't hold it.
fn field_rank(query: &str, field: &str) -> Option<u8> {
    let field = field.to_lowercase();
    if field.is_empty() || !field.contains(query) {
        return None;
    }
    if field == query {
        return Some(0);
    }
    if field.starts_with(query) {
        return Some(1);
    }
    let word = field.char_indices().any(|(at, _)| {
        field[at..].starts_with(query)
            && field[..at]
                .chars()
                .next_back()
                .is_none_or(|before| !before.is_alphanumeric())
    });
    Some(if word { 2 } else { 3 })
}

impl Provider for Services {
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }

    /// The report declares no routes, so the server never calls this.
    fn handle(&self, _call: &Call<'_>) -> Response {
        let mut response = Response::new(Bytes::new());
        *response.status_mut() = StatusCode::NOT_FOUND;
        response
    }

    fn management(&self) -> Vec<Operation> {
        vec![
            Operation {
                id: SHOW,
                summary: "Show the services that run and why, whether each optional integration is present, and the services that don't run.",
                noun: "service",
                verb: "show",
                method: Method::GET,
                path: "/service",
                input: &[],
                output: Output::Item(REPORT),
            },
            Operation {
                id: LIST,
                summary: "List each service by category. Show resource counts for running services and the startup option for stopped services.",
                noun: "service",
                verb: "list",
                method: Method::GET,
                path: "/services",
                input: &[],
                output: Output::List(LISTING),
            },
            Operation {
                id: RESOURCES,
                summary: "List the top-level resources in resource groups whose subscription allows reads, across subscriptions, of one type or all.",
                noun: "resource",
                verb: "list",
                method: Method::GET,
                path: "/resources",
                input: &[TYPE],
                output: Output::List(RESOURCE),
            },
            Operation {
                id: SEARCH,
                summary: "Find the services, resource types, resources, resource groups, subscriptions, users, groups and applications whose name or ID holds the query, grouped by kind, best match first, at most limit of each.",
                noun: "resource",
                verb: "search",
                method: Method::GET,
                path: "/search",
                input: &[QUERY, LIMIT],
                output: Output::List(MATCH),
            },
        ]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        match call.operation {
            LIST => return Ok(Reply::List(self.list())),
            RESOURCES => return self.resources(call.text(TYPE.name)).map(Reply::List),
            SEARCH => {
                return self
                    .search(call.text(QUERY.name), call.integer(LIMIT.name))
                    .map(Reply::List);
            }
            _ => {}
        }
        let report = self.roster.report();
        let mut fields = Map::new();
        for field in REPORT {
            fields.insert(field.name.to_owned(), report[field.name].clone());
        }
        Ok(Reply::Item(Record {
            fields,
            version: None,
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use azure_double_provider::http::Method;
    use azure_double_provider::registry::{Built, Declaration, Handles, Registry};
    use azure_double_provider::resources::{Admission, Holding, Holdings, Resources};
    use azure_double_provider::{Bytes, Call, Host, Provider, Response, Route};
    use serde_json::json;

    use super::{Services, field_rank, rank};

    const WIDGET: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets/{widgetName}";
    const ID: &str = "/subscriptions/s/resourceGroups/g/providers/Contoso.Widgets/widgets/w";

    /// A provider that serves one widget route.
    #[derive(Debug)]
    struct Widgets;

    impl Provider for Widgets {
        #[expect(
            clippy::disallowed_methods,
            reason = "the test declares its one route as a value"
        )]
        fn routes(&self) -> Vec<Route> {
            vec![Route::new(
                "widget-get",
                Host::ResourceManager,
                Method::GET,
                WIDGET,
                None,
            )]
        }

        fn handle(&self, _call: &Call<'_>) -> Response {
            Response::new(Bytes::new())
        }
    }

    /// One confirmed widget.
    struct Widget;

    impl Holdings for Widget {
        fn held(&self) -> Vec<Holding> {
            vec![Holding {
                resource: json!({"id": ID, "name": "w", "type": "Contoso.Widgets/widgets", "location": "westus"}),
                admission: Admission {
                    confirmed: true,
                    ..Admission::default()
                },
            }]
        }
    }

    /// A service named `name` that serves widgets and lists their type.
    fn widgets(name: &'static str) -> Declaration {
        Declaration::new(name, "Widgets.", |_| {
            Ok(Built::new().provider(Box::new(Widgets)))
        })
        .hosts(&[Host::ResourceManager])
        .resource_types(&["Contoso.Widgets/widgets"])
    }

    /// In a build with two services for one type, the running one answers `resource list` of the
    /// type with its resources, and the stopped one that also lists it doesn't turn the answer into
    /// the not-started error.
    #[test]
    fn a_running_service_answers_for_a_type_a_stopped_service_also_lists() {
        let running = Registry::new(vec![widgets("built-in"), widgets("replacement")])
            .start(&["replacement"], Handles::new())
            .expect("the replacement starts alone");
        let resources = Resources::default();
        resources.register("replacement", Arc::new(Widget));
        let services = Services::new(
            running.roster().clone(),
            running.resource_types().clone(),
            resources,
            None,
            None,
        );
        let listed = services
            .resources(Some("contoso.widgets/WIDGETS"))
            .expect("the running service's type is listed");
        let ids: Vec<_> = listed
            .iter()
            .map(|record| record.fields["id"].clone())
            .collect();
        assert_eq!(ids, [json!(ID)]);
    }

    /// A widget, one of its parts, and a widget at subscription scope, all confirmed.
    struct Mixed;

    impl Holdings for Mixed {
        fn held(&self) -> Vec<Holding> {
            [
                (ID, "Contoso.Widgets/widgets"),
                (PART, "Contoso.Widgets/widgets/parts"),
                (UNGROUPED, "Contoso.Widgets/widgets"),
            ]
            .into_iter()
            .map(|(id, kind)| Holding {
                resource: json!({"id": id, "name": "w", "type": kind, "location": "westus"}),
                admission: Admission {
                    confirmed: true,
                    ..Admission::default()
                },
            })
            .collect()
        }
    }

    const PART: &str =
        "/subscriptions/s/resourceGroups/g/providers/Contoso.Widgets/widgets/w/parts/p";
    const UNGROUPED: &str = "/subscriptions/s/providers/Contoso.Widgets/widgets/x";

    /// The inventory counts and lists only a resource of a top-level type directly in a resource
    /// group. A provider's child resource and its resource at subscription scope stay out of the
    /// count and both lists, and group deletion still sees the child.
    #[test]
    fn the_inventory_leaves_out_children_and_resources_outside_groups() {
        let running = Registry::new(vec![widgets("widgets")])
            .start(&["widgets"], Handles::new())
            .expect("the widgets service starts");
        let resources = Resources::default();
        resources.register("widgets", Arc::new(Mixed));
        let services = Services::new(
            running.roster().clone(),
            running.resource_types().clone(),
            resources.clone(),
            None,
            None,
        );
        let ids = |kind| -> Vec<_> {
            services
                .resources(kind)
                .expect("the type is served")
                .iter()
                .map(|record| record.fields["id"].clone())
                .collect()
        };
        assert_eq!(ids(None), [json!(ID)]);
        assert_eq!(ids(Some("Contoso.Widgets/widgets")), [json!(ID)]);
        assert_eq!(
            ids(Some("Contoso.Widgets/widgets/parts")),
            Vec::<serde_json::Value>::new()
        );
        let listing = services
            .list()
            .into_iter()
            .find(|record| record.fields["name"] == "widgets")
            .expect("the service is listed");
        assert_eq!(
            listing.fields["resourceTypes"],
            json!([{"type": "Contoso.Widgets/widgets", "count": 1}])
        );
        assert_eq!(
            resources.under("/subscriptions/s/resourceGroups/g").len(),
            2
        );
    }

    #[test]
    fn a_name_equal_to_the_query_ranks_first() {
        assert_eq!(rank("vault", "Vault", "/vaults/vault"), Some(0));
    }

    #[test]
    fn a_name_that_starts_with_the_query_ranks_second() {
        assert_eq!(rank("vault", "vault-z", "/x"), Some(1));
    }

    #[test]
    fn a_word_in_the_name_that_starts_with_the_query_ranks_third() {
        assert_eq!(rank("vault", "a-vault", "/x"), Some(2));
        assert_eq!(rank("key", "Azure Key Vault", "key-vault"), Some(2));
        assert_eq!(rank("vault", "Microsoft.KeyVault/vaults", "/x"), Some(2));
    }

    #[test]
    fn a_name_that_holds_the_query_elsewhere_ranks_fourth() {
        assert_eq!(rank("vault", "b-myvault", "/x"), Some(3));
    }

    #[test]
    fn a_match_only_in_the_id_ranks_after_every_name_match() {
        assert_eq!(rank("vault", "other", "/vaults/other"), Some(12));
        assert_eq!(rank("other", "Other", "/x"), Some(0));
        assert_eq!(
            rank("sample-group", "other", "/resourceGroups/Sample-Group/x"),
            Some(12)
        );
    }

    #[test]
    fn no_match_in_the_name_or_the_id_is_no_rank() {
        assert_eq!(rank("vault", "other", "/storage/other"), None);
        assert_eq!(field_rank("vault", ""), None);
    }

    #[test]
    fn a_letter_or_digit_before_the_query_is_inside_a_word() {
        assert_eq!(field_rank("vault", "2vault"), Some(3));
        assert_eq!(field_rank("vault", "évault"), Some(3));
        assert_eq!(field_rank("vault", "my vault"), Some(2));
    }
}
