//! The objects a run creates in the subscription's Microsoft Entra tenant.
//!
//! They aren't in the run's resource group, and Microsoft Entra ID keeps a deleted object for 30
//! days, so this deletes each one, and then the deleted object.

use std::error::Error;
use std::thread;
use std::time::Duration;

use azure_double_guid::Guid;

use super::{Names, TAG};

pub(super) const GRAPH: &str = "https://graph.microsoft.com/v1.0";
/// How often a request is sent when Microsoft Entra doesn't know a new or deleted object yet.
pub(super) const ATTEMPTS: usize = 12;
/// How often a search that doesn't find everything is sent, because Azure can take a while to list
/// an object.
pub(super) const SEARCHES: usize = 3;
pub(super) const NOT_TAGGED: &str =
    "Something with this name doesn't have this run's tag, so the run left it alone.";
const PAUSE: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 5 });

/// A kind of object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Group,
    User,
    ServicePrincipal,
    Application,
}

impl Kind {
    /// Its collection in Microsoft Graph.
    fn path(self) -> &'static str {
        match self {
            Self::Group => "groups",
            Self::User => "users",
            Self::ServicePrincipal => "servicePrincipals",
            Self::Application => "applications",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Group => "group",
            Self::User => "user",
            Self::ServicePrincipal => "service principal",
            Self::Application => "application",
        }
    }

    /// The query for a list of the texts that can be the run's tag. Groups and users have no tags,
    /// so theirs holds the one property that the run writes its tag to.
    fn tag(self) -> &'static str {
        match self {
            Self::Group => "[description]",
            Self::User => "[jobTitle]",
            Self::ServicePrincipal | Self::Application => "tags",
        }
    }
}

/// What a run created, or may have created.
#[derive(Default)]
pub(super) struct Made {
    /// How many objects of a kind the run creates, and the IDs of those it knows, in the order in
    /// which it deletes the kinds.
    objects: Vec<(Kind, usize, Vec<Guid>)>,
    /// What an error must not show, and what it shows instead.
    private: Vec<(String, &'static str)>,
}

impl Made {
    /// Says that the run creates `count` objects of a kind. Say this before the first creation, so
    /// [`remove`](Self::remove) looks for an object whose creation failed on this side.
    pub(super) fn plan(&mut self, kind: Kind, count: usize) {
        self.objects.push((kind, count, Vec::new()));
    }

    /// Has errors show `shown` instead of `text`.
    pub(super) fn keep_private(&mut self, text: &str, shown: &'static str) {
        self.private.push((text.to_owned(), shown));
    }

    /// Returns `text` without what is private.
    pub(super) fn hide(&self, text: &str) -> String {
        self.private
            .iter()
            .fold(text.to_owned(), |text, (id, shown)| text.replace(id, shown))
    }

    /// Keeps the ID of a created object. Fails if `id` isn't a GUID, as every object's ID is, and
    /// then [`remove`](Self::remove) looks for the object.
    fn add(&mut self, kind: Kind, id: &str) -> Result<(), String> {
        let id = id.parse().map_err(|error| {
            format!(
                "The Azure CLI didn't return the {}'s ID: {error}.",
                kind.name()
            )
        })?;
        let planned = self
            .objects
            .iter_mut()
            .find(|(planned, ..)| *planned == kind);
        let (_, _, ids) = planned.ok_or("The run didn't plan this kind of object.")?;
        ids.push(id);
        Ok(())
    }

    /// Deletes every object for good. The error names the kinds that may still exist.
    pub(super) fn remove(
        &self,
        az: &mut impl FnMut(&[&str]) -> Result<String, String>,
        names: &Names,
    ) -> Result<(), String> {
        let mut left = Vec::new();
        for (kind, count, ids) in &self.objects {
            if let Err(error) = delete(az, *kind, names, *count, ids) {
                let (name, group) = (kind.name(), &names.group);
                let object = if *count == 1 {
                    format!("The {name} {group}")
                } else {
                    format!("At least one {name} whose name starts with {group}")
                };
                left.push(format!(
                    "{object} may still exist in Microsoft Entra ID. If this run created it, \
                     delete it yourself, and then delete it permanently. {error}"
                ));
            }
        }
        if left.is_empty() {
            Ok(())
        } else {
            Err(left.join("\n"))
        }
    }
}

/// An application with a service principal in its tenant.
pub(super) struct Application {
    pub(super) client: String,
    pub(super) secret: String,
    /// The service principal's ID.
    pub(super) principal: String,
}

/// Reads the subscription's and its tenant's ID, and keeps both out of errors.
pub(super) fn subscription_and_tenant(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    made: &mut Made,
) -> Result<(String, String), Box<dyn Error>> {
    let ids = az(&[
        "account",
        "show",
        "--query",
        "join(' ', [id, tenantId])",
        "--output",
        "tsv",
    ])?;
    let (subscription, tenant) = ids
        .split_once(' ')
        .ok_or("The Azure CLI didn't return the subscription's and the tenant's ID.")?;
    made.keep_private(subscription, "<subscription>");
    made.keep_private(tenant, "<tenant>");
    Ok((subscription.to_owned(), tenant.to_owned()))
}

/// What the run puts on everything it creates. Its value is random on its own, so an object that
/// only has the run's name doesn't have it.
pub(super) fn tag(names: &Names) -> String {
    format!("{TAG}={}", names.run)
}

/// Creates an object, and returns its ID. The run must have planned it.
pub(super) fn create(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    made: &mut Made,
    kind: Kind,
    body: &str,
) -> Result<String, String> {
    let url = format!("{GRAPH}/{}", kind.path());
    let id = az(&post(&url, body, "id"))?;
    made.add(kind, &id)?;
    Ok(id)
}

/// The arguments that send `body` to `url`.
pub(super) fn post<'a>(url: &'a str, body: &'a str, query: &'a str) -> [&'a str; 11] {
    [
        "rest", "--method", "post", "--url", url, "--body", body, "--query", query, "--output",
        "tsv",
    ]
}

/// Creates an application with a secret, and its service principal. The run must have planned both.
pub(super) fn create_application(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    made: &mut Made,
    name: &str,
) -> Result<Application, Box<dyn Error>> {
    let tag = tag(names);
    let body = format!(
        r#"{{"displayName":"{name}","signInAudience":"AzureADMyOrg","tags":["{tag}"],"passwordCredentials":[{{"displayName":"{name}"}}]}}"#
    );
    let query = "join(' ', [id, appId, passwordCredentials[0].secretText])";
    let kind = Kind::Application;
    let url = format!("{GRAPH}/{}", kind.path());
    let answer = az(&post(&url, &body, query))?;
    let [id, client, secret] = answer.splitn(3, ' ').collect::<Vec<_>>()[..] else {
        return Err("The Azure CLI didn't return the application's IDs and secret.".into());
    };
    made.add(kind, id)?;
    made.keep_private(id, "<application>");
    made.keep_private(client, "<client>");
    let kind = Kind::ServicePrincipal;
    let url = format!("{GRAPH}/{}", kind.path());
    let body = format!(r#"{{"appId":"{client}","tags":["{tag}"]}}"#);
    let principal = retry(az, &post(&url, &body, "id"))?;
    made.add(kind, &principal)?;
    made.keep_private(&principal, "<principal>");
    Ok(Application {
        client: client.to_owned(),
        secret: secret.to_owned(),
        principal,
    })
}

/// Gives a service principal a role at `scope`. Azure can take a while to know a new principal.
pub(super) fn assign_role(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    role: &str,
    principal: &str,
    scope: &str,
) -> Result<(), String> {
    let args = [
        "role",
        "assignment",
        "create",
        "--role",
        role,
        "--assignee-object-id",
        principal,
        "--assignee-principal-type",
        "ServicePrincipal",
        "--scope",
        scope,
        "--output",
        "none",
    ];
    retry(az, &args).map(drop)
}

/// Deletes the objects of a kind. When the run doesn't know the IDs of all `count` objects, it
/// also finds objects by the run's name, because a creation that failed on this side can have
/// succeeded in Azure. This deletes only an object with the run's tag, and leaves any other alone.
fn delete(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    kind: Kind,
    names: &Names,
    count: usize,
    known: &[Guid],
) -> Result<(), String> {
    let mut ids = known.to_vec();
    let mut problems = Vec::new();
    let url = format!(
        "{GRAPH}/{}?$filter=startswith(displayName,'{}')",
        kind.path(),
        names.group
    );
    let query = format!("value[].join(' ', [id, to_string({})])", kind.tag());
    let args = [
        "rest", "--method", "get", "--url", &url, "--query", &query, "--output", "tsv",
    ];
    // Azure can list one new object before another, so an answer can lack some of them.
    for sent in 0..SEARCHES {
        if ids.len() >= count {
            break;
        }
        if sent > 0 {
            thread::sleep(PAUSE);
        }
        let found = match az(&args) {
            Ok(found) => found,
            Err(error) => {
                problems.push(error);
                break;
            }
        };
        for object in found.lines() {
            let (id, texts) = object.split_once(' ').unwrap_or((object, ""));
            let id = id.parse().ok();
            let problem = match id {
                Some(id) if ids.contains(&id) => continue,
                Some(id) if holds(texts, &tag(names)) => {
                    ids.push(id);
                    continue;
                }
                Some(_) => NOT_TAGGED,
                None => "The Azure CLI didn't return the ID of an object that it found.",
            };
            if !problems.iter().any(|known| known == problem) {
                problems.push(problem.to_owned());
            }
        }
    }
    for id in ids {
        for url in [
            format!("{GRAPH}/{}/{id}", kind.path()),
            format!("{GRAPH}/directory/deletedItems/{id}"),
        ] {
            if let Err(error) = retry(az, &["rest", "--method", "delete", "--url", &url]) {
                // The error can quote the address, also of an object that only the search found.
                let shown = format!("<{}>", kind.name());
                problems.push(error.replace(&id.to_string(), &shown));
                break;
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// Whether one of `texts`, a JSON list, is exactly `tag`. Someone else's text can contain the tag.
fn holds(texts: &str, tag: &str) -> bool {
    serde_json::from_str::<Vec<Option<String>>>(texts)
        .is_ok_and(|texts| texts.iter().flatten().any(|text| text == tag))
}

/// Sends a search, and repeats it while it finds nothing.
pub(super) fn search(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    args: &[&str],
) -> Result<String, String> {
    for _ in 1..SEARCHES {
        let found = az(args)?;
        if !found.is_empty() {
            return Ok(found);
        }
        thread::sleep(PAUSE);
    }
    az(args)
}

pub(super) fn retry(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    args: &[&str],
) -> Result<String, String> {
    for _ in 1..ATTEMPTS {
        if let Ok(answer) = az(args) {
            return Ok(answer);
        }
        thread::sleep(PAUSE);
    }
    az(args)
}

#[cfg(test)]
mod tests;
