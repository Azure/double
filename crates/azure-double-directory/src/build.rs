//! Checks a tenant document and builds the tenant it describes.
//!
//! A tenant document holds each resource in the shape Microsoft Graph v1.0 publishes for it, plus
//! what Graph accepts on create but never returns: a user's `passwordProfile.password`, an
//! application's `passwordCredentials[].secretText`, and a group's `members@odata.bind`. An
//! application may also hold its `federatedIdentityCredentials`, which Graph v1.0 reads from the
//! application's relationship of that name rather than from the application. It may
//! also hold one Azure Double annotation, `@azureDouble.homeTenantId`, on a guest user, because no
//! Graph v1.0 user property holds a guest's home tenant. The `OData` JSON format lets a service define its own
//! instance annotations, and tells clients to ignore ones they don't know.
//!
//! Its subscriptions and role assignments are in the shape of ARM's models instead:
//! [`crate::subscription`] and [`crate::role_assignment`] check them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};

use azure_double_guid::Guid;
use serde_json::{Map, Value};

use crate::certificate;
use crate::federated;
use crate::role_assignment::{self, RoleLookup};
use crate::subscription;
use crate::tenant::{ClientSecret, Resource, Tenant};
use crate::{Collection, Problem};

type Object = Map<String, Value>;

const HOME_TENANT: &str = "@azureDouble.homeTenantId";
const OWN_ANNOTATIONS: &str = "@azureDouble.";
const MEMBERS: &str = "members@odata.bind";
/// How a tenant holds each member: a relative reference, which resolves against the address of
/// the request that carries it (the `OData` JSON Format 4.01, sections 4.3 and 8.5), so it never
/// points at the real cloud.
const MEMBER_REFERENCE: &str = "directoryObjects/";
const DEFAULT_ROLE: &str = "00000000-0000-0000-0000-000000000000";
pub(crate) const GUID_FORM: &str =
    "Write it as 32 hexadecimal digits in the form 00000000-0000-0000-0000-000000000000.";
const OWN_ID: &str =
    "Azure Double never chooses one, so the same document always makes the same directory.";
const PRINCIPALS: &[Collection] = &[
    Collection::Users,
    Collection::Groups,
    Collection::ServicePrincipals,
];

/// Checks the document's top-level keys and returns the tenant's id: its organization's id.
pub(crate) fn tenant_id(document: &Object) -> Result<String, Problem> {
    if let Some(key) = document
        .keys()
        .find(|key| Collection::from_name(key).is_none())
    {
        return Err(Problem::new(
            key.as_str(),
            format!(
                "The document has '{key}', which isn't a collection Azure Double imports. A tenant document has organization, users, groups, applications, servicePrincipals, appRoleAssignments, oauth2PermissionGrants, subscriptions, and roleAssignments."
            ),
        ));
    }
    let Some(Value::Object(organization)) = document.get(Collection::Organization.name()) else {
        return Err(Problem::new(
            Collection::Organization.name(),
            "The document needs an 'organization' object: the Graph organization resource, whose id is the tenant's id and whose verifiedDomains list the domains users sign in with."
                .to_owned(),
        ));
    };
    guid(organization, "organization")
}

/// Builds the tenant a document describes, or says what is wrong with the document. A resource
/// whose import form is the same as in `previous` keeps its version; every other resource gets
/// the next version from `versions`. `roles` says which roles a role assignment can name.
pub(crate) fn build(
    document: &Object,
    previous: Option<&Tenant>,
    versions: &AtomicU64,
    roles: Option<RoleLookup>,
) -> Result<Tenant, Problem> {
    let mut parts = Parts {
        tenant: tenant_id(document)?,
        ..Parts::default()
    };
    parts.organization(document)?;
    for collection in [
        Collection::Users,
        Collection::Groups,
        Collection::Applications,
        Collection::ServicePrincipals,
    ] {
        for (index, item) in items(document, collection)?.iter().enumerate() {
            let at = format!("{}[{index}]", collection.name());
            let item = object(item, &at, collection)?;
            annotations(item, &at, collection)?;
            let id = parts.object_id(item, &at, collection)?;
            let (mut document, mut graph) = match collection {
                Collection::Users => parts.user(item, &at, &id)?,
                Collection::Groups => {
                    let mut graph = item.clone();
                    graph.remove(MEMBERS);
                    (item.clone(), graph)
                }
                _ => parts.application(item, &at, collection)?,
            };
            document.insert("id".to_owned(), Value::from(id.clone()));
            graph.insert("id".to_owned(), Value::from(id.clone()));
            parts.insert(collection, id, (document, graph));
        }
    }
    parts.memberships(document)?;
    parts.collect_roles();
    parts.assignments(document)?;
    parts.grants(document)?;
    parts.subscriptions(document)?;
    parts.role_assignments(document, roles)?;
    let mut tenant = parts.finish(previous, versions);
    if let Some(previous) = previous {
        tenant.keep_generated_secrets(previous);
    }
    Ok(tenant)
}

/// The fields that `tenant` holds in another form than `document`, the document it was built from.
///
/// Each is a path, such as `users[0].id`, with `changed`, or with `added` for a field the document
/// left out. A tenant import through the management API reports them as `changes`.
#[must_use]
pub fn changes(document: &Map<String, Value>, tenant: &Tenant) -> Map<String, Value> {
    let mut changes = Object::new();
    for collection in Collection::ALL {
        let sent: Vec<(String, &Value)> = match document.get(collection.name()) {
            Some(Value::Array(items)) => items
                .iter()
                .enumerate()
                .map(|(index, item)| (format!("{}[{index}]", collection.name()), item))
                .collect(),
            Some(item) if collection == Collection::Organization => {
                vec![(collection.name().to_owned(), item)]
            }
            _ => Vec::new(),
        };
        for (at, item) in sent {
            let stored = item
                .get(collection.key())
                .and_then(Value::as_str)
                .and_then(|id| tenant.resource(collection, id));
            if let Some(stored) = stored {
                compare(
                    &at,
                    item,
                    &Value::Object(stored.document().clone()),
                    &mut changes,
                );
            }
        }
    }
    changes
}

/// Adds to `changes` each field at or under `at` whose `stored` value differs from the `sent` one.
fn compare(at: &str, sent: &Value, stored: &Value, changes: &mut Object) {
    match (sent, stored) {
        (Value::Object(sent), Value::Object(stored)) => {
            for (key, value) in stored {
                let at = format!("{at}.{key}");
                match sent.get(key) {
                    Some(given) => compare(&at, given, value, changes),
                    None => {
                        changes.insert(at, Value::from("added"));
                    }
                }
            }
        }
        (Value::Array(sent), Value::Array(stored)) if sent.len() == stored.len() => {
            for (index, (given, value)) in sent.iter().zip(stored).enumerate() {
                compare(&format!("{at}[{index}]"), given, value, changes);
            }
        }
        _ if sent != stored => {
            changes.insert(at.to_owned(), Value::from("changed"));
        }
        _ => {}
    }
}

/// What the document holds so far, as it is checked.
#[derive(Default)]
struct Parts {
    tenant: String,
    domains: Vec<String>,
    /// Each resource's import form and Graph form, by collection and id.
    forms: [BTreeMap<String, (Object, Object)>; Collection::ALL.len()],
    /// Each directory object's collection, and where the document has it.
    objects: BTreeMap<String, (Collection, String)>,
    /// Where the document has each user principal name, in lowercase.
    principal_names: BTreeMap<String, String>,
    /// Where the document has each application's and each service principal's appId.
    app_ids: BTreeMap<(Collection, String), String>,
    passwords: BTreeMap<String, String>,
    home_tenants: BTreeMap<String, String>,
    members: BTreeMap<String, Vec<String>>,
    member_of: BTreeMap<String, Vec<String>>,
    client_secrets: BTreeMap<String, Vec<ClientSecret>>,
    /// The app role ids each service principal offers, by service principal id.
    roles: BTreeMap<String, BTreeSet<String>>,
}

impl Parts {
    fn insert(&mut self, collection: Collection, id: String, forms: (Object, Object)) {
        self.forms[collection.index()].insert(id, forms);
    }

    fn graph(&self, collection: Collection, id: &str) -> Option<&Object> {
        self.forms[collection.index()]
            .get(id)
            .map(|(_, graph)| graph)
    }

    fn organization(&mut self, document: &Object) -> Result<(), Problem> {
        let at = "organization";
        let Some(Value::Object(organization)) = document.get(at) else {
            unreachable!("tenant_id checked the organization");
        };
        annotations(organization, at, Collection::Organization)?;
        match organization.get("verifiedDomains") {
            None | Some(Value::Null) => {}
            Some(Value::Array(domains)) => {
                for (index, domain) in domains.iter().enumerate() {
                    let name = domain
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|name| !name.is_empty())
                        .ok_or_else(|| {
                            Problem::at(
                                format!("organization.verifiedDomains[{index}]"),
                                "needs a name: a domain users sign in with, such as \"contoso.example\".",
                            )
                        })?;
                    if let Some(other) = self
                        .domains
                        .iter()
                        .position(|known| known.eq_ignore_ascii_case(name))
                    {
                        return Err(Problem::at(
                            format!("organization.verifiedDomains[{index}].name"),
                            format!(
                                "is {name:?}, which organization.verifiedDomains[{other}] already has."
                            ),
                        ));
                    }
                    self.domains.push(name.to_owned());
                }
            }
            Some(_) => {
                return Err(Problem::at(
                    "organization.verifiedDomains",
                    "needs to be an array of Graph verifiedDomain objects, such as [{\"name\": \"contoso.example\", \"isDefault\": true}].",
                ));
            }
        }
        let mut organization = organization.clone();
        organization.insert("id".to_owned(), Value::String(self.tenant.clone()));
        let id = self.tenant.clone();
        self.insert(
            Collection::Organization,
            id,
            (organization.clone(), organization),
        );
        Ok(())
    }

    /// Checks a directory object's id, which must be a GUID that no other directory object has.
    fn object_id(
        &mut self,
        item: &Object,
        at: &str,
        collection: Collection,
    ) -> Result<String, Problem> {
        let id = guid(item, at)?;
        if let Some((_, other)) = self.objects.get(&id) {
            return Err(Problem::at(
                format!("{at}.id"),
                format!(
                    "is {id}, which {other} already has. Every user, group, application, and service principal needs its own id."
                ),
            ));
        }
        self.objects.insert(id.clone(), (collection, at.to_owned()));
        Ok(id)
    }

    fn user(&mut self, item: &Object, at: &str, id: &str) -> Result<(Object, Object), Problem> {
        let example = self
            .domains
            .first()
            .map_or("contoso.example", String::as_str);
        let upn = match item.get("userPrincipalName") {
            Some(Value::String(upn)) if upn.contains('@') => upn,
            _ => {
                return Err(Problem::at(
                    at,
                    format!(
                        "needs a userPrincipalName: the name the user signs in with, such as \"alex@{example}\"."
                    ),
                ));
            }
        };
        if let Some(other) = self.principal_names.get(&upn.to_lowercase()) {
            return Err(Problem::at(
                format!("{at}.userPrincipalName"),
                format!("is {upn:?}, which {other} already has (sign-in names ignore case)."),
            ));
        }
        let domain = upn.rsplit_once('@').map_or("", |(_, domain)| domain);
        if !self
            .domains
            .iter()
            .any(|known| known.eq_ignore_ascii_case(domain))
        {
            return Err(Problem::at(
                format!("{at}.userPrincipalName"),
                format!(
                    "is {upn:?}, whose domain isn't in organization.verifiedDomains ({}). Use one of those domains, or add {domain:?} to verifiedDomains.",
                    if self.domains.is_empty() {
                        "none".to_owned()
                    } else {
                        self.domains.join(", ")
                    }
                ),
            ));
        }
        self.principal_names
            .insert(upn.to_lowercase(), at.to_owned());
        let mut graph = item.clone();
        match item.get("passwordProfile") {
            None | Some(Value::Null) => {}
            Some(Value::Object(profile)) => {
                match profile.get("password") {
                    None | Some(Value::Null) => {}
                    Some(Value::String(password)) => {
                        self.passwords.insert(id.to_owned(), password.clone());
                    }
                    Some(_) => {
                        return Err(Problem::at(
                            format!("{at}.passwordProfile.password"),
                            "needs to be text.",
                        ));
                    }
                }
                let mut shown = profile.clone();
                shown.remove("password");
                if shown.is_empty() {
                    graph.remove("passwordProfile");
                } else {
                    graph.insert("passwordProfile".to_owned(), Value::Object(shown));
                }
            }
            Some(_) => {
                return Err(Problem::at(
                    format!("{at}.passwordProfile"),
                    "needs to be an object, such as {\"password\": \"...\", \"forceChangePasswordNextSignIn\": false}.",
                ));
            }
        }
        if let Some(home) = item.get(HOME_TENANT) {
            self.home_tenant(item, home, at, id)?;
            graph.remove(HOME_TENANT);
        }
        Ok((item.clone(), graph))
    }

    /// Checks a user's `@azureDouble.homeTenantId`, which only a guest has, and records it.
    fn home_tenant(
        &mut self,
        item: &Object,
        home: &Value,
        at: &str,
        id: &str,
    ) -> Result<(), Problem> {
        match item.get("userType") {
            Some(Value::String(kind)) if kind == "Guest" => {}
            other => {
                let shown = other.map_or_else(|| "missing".to_owned(), ToString::to_string);
                return Err(Problem::at(
                    at,
                    format!(
                        "has {HOME_TENANT}, but its userType is {shown}. Only a guest has a home tenant: set \"userType\": \"Guest\", or remove the annotation."
                    ),
                ));
            }
        }
        match home {
            Value::String(home) if home.parse::<Guid>().is_ok() => {
                self.home_tenants
                    .insert(id.to_owned(), home.to_ascii_lowercase());
            }
            _ => {
                return Err(Problem::at(
                    format!("{at}.{HOME_TENANT}"),
                    format!(
                        "is {home}, which isn't a GUID. Give the id of the guest's home tenant. {GUID_FORM}"
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Checks an application or a service principal: its appId and its credentials.
    fn application(
        &mut self,
        item: &Object,
        at: &str,
        collection: Collection,
    ) -> Result<(Object, Object), Problem> {
        let app_id = match item.get("appId") {
            Some(Value::String(app_id)) if app_id.parse::<Guid>().is_ok() => {
                app_id.to_ascii_lowercase()
            }
            Some(other) => {
                return Err(Problem::at(
                    format!("{at}.appId"),
                    format!("is {other}, which isn't a GUID. {GUID_FORM}"),
                ));
            }
            None => {
                return Err(Problem::at(
                    at,
                    format!("needs appId: the GUID a client sends as client_id. {OWN_ID}"),
                ));
            }
        };
        if let Some(other) = self.app_ids.get(&(collection, app_id.clone())) {
            return Err(Problem::at(
                format!("{at}.appId"),
                format!(
                    "is {app_id}, which {other} already has. Give each {} its own appId.",
                    collection.singular()
                ),
            ));
        }
        self.app_ids
            .insert((collection, app_id.clone()), at.to_owned());
        let mut document = item.clone();
        document.insert("appId".to_owned(), Value::from(app_id.clone()));
        key_credentials(&mut document, at)?;
        if collection == Collection::Applications {
            federated::check(&mut document, at)?;
        }
        let secrets = password_credentials(&mut document, at)?;
        if collection == Collection::Applications {
            self.client_secrets.insert(app_id, secrets);
        }
        let mut graph = document.clone();
        // Graph v1.0 reads an application's federated identity credentials from their own
        // relationship, /applications/{id}/federatedIdentityCredentials, not from the application.
        if collection == Collection::Applications {
            graph.remove(federated::PROPERTY);
        }
        if let Some(Value::Array(credentials)) = graph.get_mut("passwordCredentials") {
            for credential in credentials.iter_mut().filter_map(Value::as_object_mut) {
                credential.remove("secretText");
            }
        }
        Ok((document, graph))
    }

    /// Checks each group's `members@odata.bind` and records the memberships. Every directory
    /// object is known by now, so a group may list one the document has after it.
    fn memberships(&mut self, document: &Object) -> Result<(), Problem> {
        for (index, item) in items(document, Collection::Groups)?.iter().enumerate() {
            let at = format!("groups[{index}].{MEMBERS}");
            let group = guid(object(item, &at, Collection::Groups)?, &at)?;
            let urls = match item.get(MEMBERS) {
                None | Some(Value::Null) => continue,
                Some(Value::Array(urls)) => urls,
                Some(_) => {
                    return Err(Problem::at(
                        at,
                        format!(
                            "needs to be an array of member URLs, such as [\"{MEMBER_REFERENCE}<id>\"]."
                        ),
                    ));
                }
            };
            let mut members: Vec<String> = Vec::new();
            for (position, url) in urls.iter().enumerate() {
                let at = format!("{at}[{position}]");
                let (wanted, what, id) = member(url).ok_or_else(|| {
                    Problem::at(
                        at.clone(),
                        format!("is {url}, which isn't a member URL. Write each member as {MEMBER_REFERENCE}{{id}}."),
                    )
                })?;
                let found = self.objects.get(&id).map(|(collection, _)| *collection);
                if !found.is_some_and(|collection| wanted.contains(&collection)) {
                    return Err(Problem::at(
                        at,
                        format!("names {id}, which isn't {what} in the document."),
                    ));
                }
                if id == group {
                    return Err(Problem::at(
                        at,
                        "names the group itself. A group can't be a member of itself.",
                    ));
                }
                if members.contains(&id) {
                    return Err(Problem::at(
                        at,
                        format!("names {id} again. List each member once."),
                    ));
                }
                members.push(id);
            }
            let urls = members
                .iter()
                .map(|id| Value::String(format!("{MEMBER_REFERENCE}{id}")))
                .collect();
            if let Some((document, _)) = self.forms[Collection::Groups.index()].get_mut(&group) {
                document.insert(MEMBERS.to_owned(), Value::Array(urls));
            }
            for member in &members {
                self.member_of
                    .entry(member.clone())
                    .or_default()
                    .push(group.clone());
            }
            self.members.insert(group, members);
        }
        Ok(())
    }

    /// Records the app role ids each service principal offers: its own `appRoles`, and those of
    /// the application with the same `appId`.
    fn collect_roles(&mut self) {
        let ids = |object: &Object| -> Vec<String> {
            object
                .get("appRoles")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|role| role.get("id")?.as_str())
                .map(str::to_ascii_lowercase)
                .collect()
        };
        let mut roles = BTreeMap::new();
        for (id, (_, principal)) in &self.forms[Collection::ServicePrincipals.index()] {
            let mut offered: BTreeSet<String> = ids(principal).into_iter().collect();
            let app_id = principal.get("appId").and_then(Value::as_str);
            for (_, application) in self.forms[Collection::Applications.index()].values() {
                if application.get("appId").and_then(Value::as_str) == app_id {
                    offered.extend(ids(application));
                }
            }
            roles.insert(id.clone(), offered);
        }
        self.roles = roles;
    }

    fn assignments(&mut self, document: &Object) -> Result<(), Problem> {
        let collection = Collection::AppRoleAssignments;
        let mut seen = BTreeMap::new();
        for (index, item) in items(document, collection)?.iter().enumerate() {
            let at = format!("{}[{index}]", collection.name());
            let item = object(item, &at, collection)?;
            annotations(item, &at, collection)?;
            let id = relation_id(item, &at, collection, &mut seen)?;
            let principal = self.reference(
                item,
                &at,
                "principalId",
                PRINCIPALS,
                "the id of the user, group, or service principal that gets the role",
            )?;
            let resource = self.reference(
                item,
                &at,
                "resourceId",
                &[Collection::ServicePrincipals],
                "the id of the service principal whose app role it gives",
            )?;
            let role = match item.get("appRoleId") {
                Some(Value::String(role)) if role.parse::<Guid>().is_ok() => {
                    role.to_ascii_lowercase()
                }
                Some(other) => {
                    return Err(Problem::at(
                        format!("{at}.appRoleId"),
                        format!("is {other}, which isn't a GUID. {GUID_FORM}"),
                    ));
                }
                None => {
                    return Err(Problem::at(
                        at,
                        format!(
                            "needs appRoleId: the id of one of the resource's appRoles, or {DEFAULT_ROLE} for the default role."
                        ),
                    ));
                }
            };
            let offered = self
                .roles
                .get(&resource)
                .is_some_and(|roles| roles.contains(&role));
            if role != DEFAULT_ROLE && !offered {
                let name = self.display_name(&resource);
                return Err(Problem::at(
                    format!("{at}.appRoleId"),
                    format!(
                        "is {role}, which isn't in the appRoles of service principal {resource} ({}). Use the id of one of its appRoles, or {DEFAULT_ROLE} for the default role.",
                        name.as_str().unwrap_or_default()
                    ),
                ));
            }
            let mut document = item.clone();
            document.insert("id".to_owned(), Value::from(id.clone()));
            document.insert("principalId".to_owned(), Value::from(principal.clone()));
            document.insert("resourceId".to_owned(), Value::from(resource.clone()));
            document.insert("appRoleId".to_owned(), Value::from(role));
            let mut graph = document.clone();
            let principal_type = match self.objects.get(&principal).map(|(found, _)| *found) {
                Some(Collection::Users) => "User",
                Some(Collection::Groups) => "Group",
                _ => "ServicePrincipal",
            };
            graph.insert("principalType".to_owned(), Value::from(principal_type));
            graph.insert(
                "principalDisplayName".to_owned(),
                self.display_name(&principal),
            );
            graph.insert(
                "resourceDisplayName".to_owned(),
                self.display_name(&resource),
            );
            self.insert(collection, id, (document, graph));
        }
        Ok(())
    }

    fn grants(&mut self, document: &Object) -> Result<(), Problem> {
        let collection = Collection::PermissionGrants;
        let mut seen = BTreeMap::new();
        for (index, item) in items(document, collection)?.iter().enumerate() {
            let at = format!("{}[{index}]", collection.name());
            let item = object(item, &at, collection)?;
            annotations(item, &at, collection)?;
            let id = relation_id(item, &at, collection, &mut seen)?;
            let client = self.reference(
                item,
                &at,
                "clientId",
                &[Collection::ServicePrincipals],
                "the id of the client's service principal",
            )?;
            let resource = self.reference(
                item,
                &at,
                "resourceId",
                &[Collection::ServicePrincipals],
                "the id of the service principal of the API the client calls",
            )?;
            let principal = match (
                item.get("consentType").and_then(Value::as_str),
                item.get("principalId"),
            ) {
                (Some("Principal"), None | Some(Value::Null)) => {
                    return Err(Problem::at(
                        at,
                        "has consentType \"Principal\", so it needs principalId: the id of the user who consented.",
                    ));
                }
                (Some("Principal"), Some(_)) => Value::from(self.reference(
                    item,
                    &at,
                    "principalId",
                    &[Collection::Users],
                    "the id of the user who consented",
                )?),
                (Some("AllPrincipals"), None | Some(Value::Null)) => Value::Null,
                (Some("AllPrincipals"), Some(_)) => {
                    return Err(Problem::at(
                        at,
                        "has consentType \"AllPrincipals\", so its principalId must be null: the grant covers every user.",
                    ));
                }
                _ => {
                    let shown = item
                        .get("consentType")
                        .map_or_else(|| "missing".to_owned(), ToString::to_string);
                    return Err(Problem::at(
                        format!("{at}.consentType"),
                        format!(
                            "is {shown}. Use \"AllPrincipals\", for every user, or \"Principal\", for one user."
                        ),
                    ));
                }
            };
            if !item.get("scope").is_some_and(Value::is_string) {
                return Err(Problem::at(
                    at,
                    "needs scope: the delegated permissions it grants, separated by spaces, such as \"openid profile User.Read\".",
                ));
            }
            let mut document = item.clone();
            document.insert("id".to_owned(), Value::from(id.clone()));
            document.insert("clientId".to_owned(), Value::from(client));
            document.insert("resourceId".to_owned(), Value::from(resource));
            document.insert("principalId".to_owned(), principal);
            self.insert(collection, id, (document.clone(), document));
        }
        Ok(())
    }

    /// Checks a property that names a directory object in one of `allowed`.
    fn reference(
        &self,
        item: &Object,
        at: &str,
        property: &str,
        allowed: &[Collection],
        purpose: &str,
    ) -> Result<String, Problem> {
        let what = match allowed {
            [Collection::Users] => "a user",
            [Collection::ServicePrincipals] => "a service principal",
            _ => "a user, group, or service principal",
        };
        match item.get(property) {
            Some(Value::String(id)) => {
                let id = id.to_ascii_lowercase();
                let found = self.objects.get(&id).map(|(collection, _)| *collection);
                if found.is_some_and(|collection| allowed.contains(&collection)) {
                    Ok(id)
                } else {
                    Err(Problem::at(
                        format!("{at}.{property}"),
                        format!("is {id}, which isn't {what} in the document."),
                    ))
                }
            }
            _ => Err(Problem::at(at, format!("needs {property}: {purpose}."))),
        }
    }

    /// The `displayName` of a directory object, or null.
    fn display_name(&self, id: &str) -> Value {
        self.objects
            .get(id)
            .and_then(|(collection, _)| self.graph(*collection, id))
            .and_then(|graph| graph.get("displayName"))
            .cloned()
            .unwrap_or(Value::Null)
    }

    /// Checks the document's subscriptions, which ARM, not Graph, describes.
    fn subscriptions(&mut self, document: &Object) -> Result<(), Problem> {
        for (id, document) in subscription::check(document, &self.tenant)? {
            let mut resource = document.clone();
            resource.remove(subscription::REGISTERED_PROVIDERS);
            self.insert(Collection::Subscriptions, id, (document, resource));
        }
        Ok(())
    }

    /// Checks the document's role assignments, which ARM, not Graph, describes.
    fn role_assignments(
        &mut self,
        document: &Object,
        roles: Option<RoleLookup>,
    ) -> Result<(), Problem> {
        let collection = Collection::RoleAssignments;
        let items = match document.get(collection.name()) {
            None | Some(Value::Null) => return Ok(()),
            Some(Value::Array(items)) => items,
            Some(_) => {
                return Err(Problem::new(
                    collection.name(),
                    format!(
                        "{} needs to be an array of ARM role assignments.",
                        collection.name()
                    ),
                ));
            }
        };
        let known = role_assignment::Known {
            object: &|id| self.objects.get(id).map(|(collection, _)| *collection),
            subscription: &|id| self.graph(Collection::Subscriptions, id).is_some(),
            roles,
        };
        for (name, assignment) in role_assignment::check(items, &known)? {
            self.insert(collection, name, (assignment.clone(), assignment));
        }
        Ok(())
    }

    fn finish(self, previous: Option<&Tenant>, versions: &AtomicU64) -> Tenant {
        let mut resources: [BTreeMap<String, Resource>; Collection::ALL.len()] = Default::default();
        for (collection, forms) in Collection::ALL.into_iter().zip(self.forms) {
            for (id, (document, graph)) in forms {
                let version = previous
                    .and_then(|tenant| tenant.resource(collection, &id))
                    .filter(|resource| resource.document == document)
                    .map_or_else(
                        || versions.fetch_add(1, Ordering::Relaxed) + 1,
                        Resource::version,
                    );
                resources[collection.index()].insert(
                    id.clone(),
                    Resource {
                        id,
                        graph,
                        document,
                        version,
                    },
                );
            }
        }
        Tenant {
            id: self.tenant,
            domains: self.domains,
            resources,
            passwords: self.passwords,
            home_tenants: self.home_tenants,
            members: self.members,
            member_of: self.member_of,
            client_secrets: self.client_secrets,
        }
    }
}

/// The items of one collection, or none when the document leaves it out.
fn items(document: &Object, collection: Collection) -> Result<&[Value], Problem> {
    match document.get(collection.name()) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(Problem::new(
            collection.name(),
            format!(
                "'{}' needs to be an array of Graph {} resources.",
                collection.name(),
                collection.singular()
            ),
        )),
    }
}

fn object<'a>(item: &'a Value, at: &str, collection: Collection) -> Result<&'a Object, Problem> {
    item.as_object().ok_or_else(|| {
        Problem::at(
            at,
            format!(
                "needs to be a JSON object: one Graph {} resource.",
                collection.singular()
            ),
        )
    })
}

/// Refuses Azure Double annotations other than a user's home tenant.
fn annotations(item: &Object, at: &str, collection: Collection) -> Result<(), Problem> {
    let unknown = item.keys().find(|key| {
        key.starts_with(OWN_ANNOTATIONS)
            && !(collection == Collection::Users && key.as_str() == HOME_TENANT)
    });
    match unknown {
        Some(key) => Err(Problem::at(
            at,
            format!(
                "has {key}, which Azure Double doesn't know. Azure Double's only annotation is {HOME_TENANT}, on a guest user."
            ),
        )),
        None => Ok(()),
    }
}

/// Checks that `item.id` is a GUID, and returns it in lowercase.
fn guid(item: &Object, at: &str) -> Result<String, Problem> {
    match item.get("id") {
        Some(Value::String(id)) if id.parse::<Guid>().is_ok() => Ok(id.to_ascii_lowercase()),
        Some(Value::String(id)) => Err(Problem::at(
            format!("{at}.id"),
            format!("is {id:?}, which isn't a GUID. {GUID_FORM}"),
        )),
        Some(other) => Err(Problem::at(
            format!("{at}.id"),
            format!("is {other}, which isn't a GUID. {GUID_FORM}"),
        )),
        None => Err(Problem::at(
            at,
            format!("needs an id: the GUID that names it. {OWN_ID}"),
        )),
    }
}

/// Checks the id of an app role assignment or a grant: text without `/`, unique in its
/// collection.
fn relation_id(
    item: &Object,
    at: &str,
    collection: Collection,
    seen: &mut BTreeMap<String, String>,
) -> Result<String, Problem> {
    match item.get("id") {
        Some(Value::String(id)) if !id.is_empty() && !id.contains('/') => {
            if let Some(other) = seen.get(id) {
                return Err(Problem::at(
                    format!("{at}.id"),
                    format!("is {id:?}, which {other} already has."),
                ));
            }
            seen.insert(id.clone(), at.to_owned());
            Ok(id.clone())
        }
        Some(other) => Err(Problem::at(
            format!("{at}.id"),
            format!(
                "is {other}, which isn't a valid id. An id is text without '/', such as a GUID."
            ),
        )),
        None => Err(Problem::at(
            at,
            format!(
                "needs an id: text without '/' that no other {} has, such as a GUID. {OWN_ID}",
                collection.singular()
            ),
        )),
    }
}

/// Reads a `members@odata.bind` URL, whose last two segments are a collection and an id, and
/// returns the collections the id may be in, their name, and the id in lowercase.
fn member(url: &Value) -> Option<(&'static [Collection], &'static str, String)> {
    let mut segments = url.as_str()?.trim_end_matches('/').rsplit('/');
    let id = segments.next().filter(|id| id.parse::<Guid>().is_ok())?;
    let (wanted, what): (&'static [Collection], _) = match segments.next()? {
        "users" => (&[Collection::Users], "a user"),
        "groups" => (&[Collection::Groups], "a group"),
        "servicePrincipals" => (&[Collection::ServicePrincipals], "a service principal"),
        "directoryObjects" => (PRINCIPALS, "a user, group, or service principal"),
        _ => return None,
    };
    Some((wanted, what, id.to_ascii_lowercase()))
}

/// Checks each `keyCredentials` entry, and stores its key as base64 DER.
fn key_credentials(document: &mut Object, at: &str) -> Result<(), Problem> {
    let credentials = match document.get("keyCredentials") {
        None | Some(Value::Null) => return Ok(()),
        Some(Value::Array(credentials)) => credentials,
        Some(_) => {
            return Err(Problem::at(
                format!("{at}.keyCredentials"),
                "needs to be an array of Graph keyCredential objects.",
            ));
        }
    };
    let mut seen = BTreeMap::new();
    let mut checked = Vec::new();
    for (index, credential) in credentials.iter().enumerate() {
        let at = format!("{at}.keyCredentials[{index}]");
        let mut credential = certificate::normalize(credential, &at)?;
        key_id(&mut credential, &at, &mut seen)?;
        checked.push(Value::Object(credential));
    }
    document.insert("keyCredentials".to_owned(), Value::Array(checked));
    Ok(())
}

/// Checks each `passwordCredentials` entry, fills in `hint` from `secretText`, and returns the
/// secrets.
fn password_credentials(document: &mut Object, at: &str) -> Result<Vec<ClientSecret>, Problem> {
    let credentials = match document.get_mut("passwordCredentials") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(credentials)) => credentials,
        Some(_) => {
            return Err(Problem::at(
                format!("{at}.passwordCredentials"),
                "needs to be an array of Graph passwordCredential objects.",
            ));
        }
    };
    let mut seen = BTreeMap::new();
    let mut secrets = Vec::new();
    for (index, credential) in credentials.iter_mut().enumerate() {
        let at = format!("{at}.passwordCredentials[{index}]");
        let Value::Object(credential) = credential else {
            return Err(Problem::at(
                at,
                "needs to be a Graph passwordCredential object, such as {\"keyId\": \"...\", \"displayName\": \"harness\", \"secretText\": \"...\"}.",
            ));
        };
        key_id(credential, &at, &mut seen)?;
        let text = |name: &str| {
            credential
                .get(name)
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        match credential.get("secretText") {
            None | Some(Value::Null) => continue,
            Some(Value::String(secret)) => secrets.push(ClientSecret {
                secret: secret.clone(),
                start: text("startDateTime"),
                end: text("endDateTime"),
                generated: None,
            }),
            Some(_) => {
                return Err(Problem::at(format!("{at}.secretText"), "needs to be text."));
            }
        }
        if credential.get("hint").is_none_or(Value::is_null) {
            let hint: String = secrets
                .last()
                .map(|secret| secret.secret.chars().take(3).collect())
                .unwrap_or_default();
            credential.insert("hint".to_owned(), Value::String(hint));
        }
    }
    Ok(secrets)
}

/// Checks a credential's `keyId`: a GUID that no other credential in the list has.
fn key_id(
    credential: &mut Object,
    at: &str,
    seen: &mut BTreeMap<String, String>,
) -> Result<(), Problem> {
    let key_id = match credential.get("keyId") {
        Some(Value::String(key_id)) if key_id.parse::<Guid>().is_ok() => {
            key_id.to_ascii_lowercase()
        }
        Some(other) => {
            return Err(Problem::at(
                format!("{at}.keyId"),
                format!("is {other}, which isn't a GUID. {GUID_FORM}"),
            ));
        }
        None => {
            return Err(Problem::at(
                at,
                format!(
                    "needs keyId: a GUID that names the credential. Graph chooses one when it adds a credential; a tenant document gives it, so the same document always makes the same directory. {GUID_FORM}"
                ),
            ));
        }
    };
    if let Some(other) = seen.get(&key_id) {
        return Err(Problem::at(
            format!("{at}.keyId"),
            format!("is {key_id}, which {other} already has. Give each credential its own keyId."),
        ));
    }
    seen.insert(key_id.clone(), at.to_owned());
    credential.insert("keyId".to_owned(), Value::String(key_id));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_urls_name_a_collection_and_an_id() {
        let id = "D812A5CC-E55C-4C24-8182-DE5ED43B6B9B";
        let read = |url: &str| member(&Value::from(url)).map(|(_, what, id)| (what, id));
        let lower = id.to_ascii_lowercase();
        assert_eq!(
            read(&format!("https://graph.microsoft.com/v1.0/users/{id}")),
            Some(("a user", lower.clone()))
        );
        assert_eq!(
            read(&format!("{MEMBER_REFERENCE}{id}/")),
            Some(("a user, group, or service principal", lower))
        );
        assert_eq!(
            read(&format!("https://graph.microsoft.com/v1.0/devices/{id}")),
            None
        );
        assert_eq!(read("https://graph.microsoft.com/v1.0/users/nora"), None);
        assert_eq!(member(&Value::from(5)), None);
    }
}
