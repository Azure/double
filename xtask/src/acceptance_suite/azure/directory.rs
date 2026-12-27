//! Made-up users, groups, and applications in the subscription's Microsoft Entra tenant, for the
//! Microsoft Graph suites.
//!
//! The test program can only read the directory, so everything its cases look for is there before it
//! starts. One of the two applications can read the whole directory, also the people and groups that
//! aren't the run's. The other has no permission.

use std::error::Error;

use serde::Serialize;

use super::entra::{self, GRAPH, Kind, create, create_application, post, retry, tag};
use super::{Names, Setting};

/// The permission of the application that reads the directory.
const PERMISSION: &str = "Directory.Read.All";
/// The application ID that Microsoft Graph has in every tenant.
const GRAPH_APPLICATION: &str = "00000003-0000-0000-c000-000000000000";

const USERS: usize = 2;
const GROUPS: usize = 22;

/// The one member of a group, as an index of the run's users or groups.
enum Member {
    User(usize),
    Group(usize),
}

/// The groups' members. User 0 is in a chain of three groups. User 1 is in a chain of two, and in
/// a group that isn't a security group. The other groups are empty.
const MEMBERS: [(usize, Member); 6] = [
    (0, Member::User(0)),
    (1, Member::Group(0)),
    (2, Member::Group(1)),
    (3, Member::User(1)),
    (4, Member::Group(3)),
    (5, Member::User(1)),
];

/// The groups that aren't security groups. Microsoft Graph creates such a group only as a Microsoft
/// 365 group, which can't have a group as a member.
const MICROSOFT_365: [usize; 2] = [5, 6];

/// What the test program gets.
#[derive(Serialize)]
struct Directory {
    tenant: String,
    users: Vec<String>,
    groups: Vec<Group>,
    reader: Application,
    other: Application,
}

#[derive(Serialize)]
struct Group {
    id: String,
    name: String,
    alias: String,
}

#[derive(Serialize)]
struct Application {
    /// The service principal's ID.
    id: String,
    /// The application ID, with which its tokens are requested.
    client: String,
    name: String,
    secret: String,
}

/// The name of a group. Two groups share a name, and one has an apostrophe in it.
fn group_name(run: &str, index: usize) -> String {
    match index {
        3 | 5 => format!("{run} Shared"),
        6 => format!("{run}'s Group"),
        _ => format!("{run} {index}"),
    }
}

/// Creates the objects, and returns the settings with which a program reads them. `made` holds what
/// the run must delete, also when this fails.
pub(super) fn prepare(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    made: &mut entra::Made,
) -> Result<Vec<Setting>, Box<dyn Error>> {
    let (_, tenant) = entra::subscription_and_tenant(az, made)?;
    let domain = az(&[
        "rest",
        "--method",
        "get",
        "--url",
        &format!("{GRAPH}/organization"),
        "--query",
        "value[0].verifiedDomains[?isInitial].name | [0]",
        "--output",
        "tsv",
    ])?;
    if domain.is_empty() {
        return Err("The Azure CLI didn't return the tenant's initial domain.".into());
    }
    made.keep_private(&domain, "<domain>");
    made.keep_private(&names.password, "<password>");
    // The run deletes in this order, so the permission to read the directory ends first.
    made.plan(Kind::ServicePrincipal, 2);
    made.plan(Kind::Application, 2);
    made.plan(Kind::Group, GROUPS);
    made.plan(Kind::User, USERS);

    let (run, tag) = (&names.group, tag(names));
    let mut users = Vec::new();
    for index in 0..USERS {
        // Nobody can sign in as a disabled user, so it doesn't matter that arguments show the
        // password that Microsoft Graph requires.
        let body = format!(
            r#"{{"accountEnabled":false,"displayName":"{run} User {index}","jobTitle":"{tag}","mailNickname":"{run}-user-{index}","userPrincipalName":"{run}-user-{index}@{domain}","passwordProfile":{{"password":"{}"}}}}"#,
            names.password
        );
        users.push(create(az, made, Kind::User, &body)?);
    }
    let mut groups = Vec::new();
    for index in 0..GROUPS {
        let (name, alias) = (group_name(run, index), format!("{run}-{index}"));
        let microsoft_365 = MICROSOFT_365.contains(&index);
        let (security, types) = (
            !microsoft_365,
            if microsoft_365 { r#""Unified""# } else { "" },
        );
        let body = format!(
            r#"{{"displayName":"{name}","description":"{tag}","mailNickname":"{alias}","mailEnabled":{microsoft_365},"securityEnabled":{security},"groupTypes":[{types}]}}"#
        );
        let id = create(az, made, Kind::Group, &body)?;
        groups.push(Group { id, name, alias });
    }
    for (group, member) in MEMBERS {
        let member = match member {
            Member::User(index) => &users[index],
            Member::Group(index) => &groups[index].id,
        };
        let url = format!("{GRAPH}/groups/{}/members/$ref", groups[group].id);
        let body = format!(r#"{{"@odata.id":"{GRAPH}/directoryObjects/{member}"}}"#);
        retry(az, &post(&url, &body, "''"))?;
    }
    let mut application = |az: &mut _, name: String| {
        create_application(az, names, made, &name).map(|made| Application {
            id: made.principal,
            client: made.client,
            name,
            secret: made.secret,
        })
    };
    let reader = application(az, format!("{run} Reader"))?;
    let other = application(az, format!("{run} Other"))?;
    allow_reading(az, made, &reader.id)?;
    let directory = Directory {
        tenant,
        users,
        groups,
        reader,
        other,
    };
    Ok(vec![(
        "GRAPH_AZURE_DIRECTORY",
        serde_json::to_string(&directory)?,
    )])
}

/// Gives a service principal the permission to read the directory, which includes the consent of an
/// administrator.
fn allow_reading(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    made: &mut entra::Made,
    principal: &str,
) -> Result<(), Box<dyn Error>> {
    let graph = az(&[
        "rest",
        "--method",
        "get",
        "--url",
        &format!("{GRAPH}/servicePrincipals(appId='{GRAPH_APPLICATION}')"),
        "--query",
        &format!("join(' ', [id, appRoles[?value=='{PERMISSION}'].id | [0]])"),
        "--output",
        "tsv",
    ])?;
    let (resource, role) = graph
        .split_once(' ')
        .ok_or("The Azure CLI didn't return Microsoft Graph's ID and permission.")?;
    // Each tenant has its own ID for Microsoft Graph's service principal.
    made.keep_private(resource, "<Microsoft Graph>");
    let url = format!("{GRAPH}/servicePrincipals/{principal}/appRoleAssignments");
    let body = format!(
        r#"{{"principalId":"{principal}","resourceId":"{resource}","appRoleId":"{role}"}}"#
    );
    retry(az, &post(&url, &body, "id"))?;
    Ok(())
}

#[cfg(test)]
mod tests;
