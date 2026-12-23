//! The registry's management operations. `azure-double service show` and the
//! `/api/management/service` route report which services run, why each started, and whether each
//! optional integration is present. `azure-double service list` and `/api/management/services`
//! list every declared service by category, as the portal's All services page shows them, with
//! the resource types each running service serves and how many of each the instance holds.
//! `azure-double resource list` and `/api/management/resources` list those resources.
//! `azure-double resource search` and `/api/management/search` find the services, resource types and
//! resources whose name or ID holds a query, as the portal's search box shows them.
//!
//! Every instance reports its registry, so these operations are built in like the service clock's.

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
        summary: "Each Resource Manager type the running service serves in resource groups, with the number of resources of that type the instance holds.",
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
    summary: "The text to find, 1 to 100 characters, compared without regard to case with each service's, resource type's and resource's name and ID.",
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
        summary: "What matched: service, resourceType or resource.",
    },
    Field {
        name: "name",
        kind: Kind::Text,
        required: true,
        summary: "The name a person knows it by: the service's title, the type, or the resource's name.",
    },
    Field {
        name: "id",
        kind: Kind::Text,
        required: true,
        summary: "The service's name, the type, or the resource's Resource Manager ID.",
    },
    Field {
        name: "detail",
        kind: Kind::Text,
        required: true,
        summary: "The service's category, the title of the service that serves the type, or the resource's type.",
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

/// Reports the registry's roster and lists the resources the instance holds.
pub(crate) struct Services {
    roster: Roster,
    resource_types: ResourceTypes,
    resources: Resources,
}

impl std::fmt::Debug for Services {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Services")
            .field("roster", &self.roster)
            .finish_non_exhaustive()
    }
}

impl Services {
    pub(crate) fn new(roster: Roster, resource_types: ResourceTypes, resources: Resources) -> Self {
        Self {
            roster,
            resource_types,
            resources,
        }
    }

    fn list(&self) -> Vec<Record> {
        self.roster
            .listings()
            .iter()
            .map(|listing| {
                let types: Vec<Value> = if listing.running {
                    self.resource_types
                        .in_groups(listing.name)
                        .into_iter()
                        .map(|kind| json!({"type": kind, "count": self.resources.list(Some(kind)).len()}))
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

    /// The services, resource types and resources whose name or ID holds `query`, without regard
    /// to case, in that order, at most `limit` of each kind. Each kind comes best match first, as
    /// [`rank`] orders them, and matches that rank the same keep the order `service list` and
    /// `resource list` give them. Only what those listings show can match.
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
        let services: Vec<[&str; 3]> = listings
            .iter()
            .map(|listing| {
                let field = |name| listing.fields[name].as_str().unwrap_or_default();
                [field("title"), field("name"), field("category")]
            })
            .collect();
        let types: Vec<[&str; 3]> = listings
            .iter()
            .flat_map(|listing| {
                let title = listing.fields["title"].as_str().unwrap_or_default();
                listing.fields["resourceTypes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(move |kind| {
                        let kind = kind["type"].as_str().unwrap_or_default();
                        [kind, kind, title]
                    })
            })
            .collect();
        let resources = self.resources(None)?;
        let resources: Vec<[&str; 3]> = resources
            .iter()
            .map(|resource| {
                let field = |name| resource.fields[name].as_str().unwrap_or_default();
                [field("name"), field("id"), field("type")]
            })
            .collect();
        let mut found = Vec::new();
        for (kind, candidates) in [
            ("service", services),
            ("resourceType", types),
            ("resource", resources),
        ] {
            let mut matches: Vec<(u8, [&str; 3])> = candidates
                .into_iter()
                .filter_map(|candidate| {
                    Some((rank(&query, candidate[0], candidate[1])?, candidate))
                })
                .collect();
            matches.sort_by_key(|(rank, _)| *rank);
            let total = matches.len();
            found.extend(matches.into_iter().take(limit).map(|(_, [name, id, detail])| {
                record(
                    json!({"kind": kind, "name": name, "id": id, "detail": detail, "total": total}),
                )
            }));
        }
        Ok(found)
    }

    /// The resources of type `kind`, or of every type, or the not-started error when `kind` is a
    /// type that only a service that isn't running serves.
    fn resources(&self, kind: Option<&str>) -> Result<Vec<Record>, ManagementError> {
        if let Some(service) = kind.and_then(|kind| self.roster.not_started_serving(kind)) {
            return Err(ManagementError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "ServiceNotStarted",
                service.message(),
            ));
        }
        Ok(self
            .resources
            .list(kind)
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
                summary: "List every service by category, whether it runs, and how many resources of each type it serves the instance holds.",
                noun: "service",
                verb: "list",
                method: Method::GET,
                path: "/services",
                input: &[],
                output: Output::List(LISTING),
            },
            Operation {
                id: RESOURCES,
                summary: "List the resources the instance holds in its resource groups, across subscriptions, of one type or all.",
                noun: "resource",
                verb: "list",
                method: Method::GET,
                path: "/resources",
                input: &[TYPE],
                output: Output::List(RESOURCE),
            },
            Operation {
                id: SEARCH,
                summary: "Find the services, resource types and resources whose name or ID holds the query, grouped by kind, best match first, at most limit of each.",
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
    use super::{field_rank, rank};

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
