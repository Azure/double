//! Imports the tenant documents that `--seed` or `AZURE_DOUBLE_SEED` names into the tenant store
//! before any listener starts, and describes the tenants it imported for the startup banner.

use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use azure_double_directory::{Directory, Tenant};
use serde_json::{Map, Value, json};

use crate::cli::directory;
use crate::cli::management::{document_text, printable};

/// The environment variable that names the seeds when `--seed` doesn't: a list of paths, separated
/// as `PATH` separates them.
pub(super) const VARIABLE: &str = "AZURE_DOUBLE_SEED";

/// The tenant documents `start` imports, and the option or variable that names them.
#[derive(Debug, PartialEq)]
pub(super) struct Seeds {
    paths: Vec<PathBuf>,
    source: &'static str,
}

impl Seeds {
    /// The documents that `--seed` names in `options`, or, when it names none, those that
    /// `variable`, the value of `AZURE_DOUBLE_SEED`, lists. The command line replaces the
    /// variable instead of adding to it, so a run can name other seeds without unsetting it. An
    /// empty entry in the list names no document.
    pub(super) fn choose(options: &[PathBuf], variable: Option<&OsStr>) -> Self {
        match variable {
            Some(list) if options.is_empty() => Self {
                paths: env::split_paths(list)
                    .filter(|path| !path.as_os_str().is_empty())
                    .collect(),
                source: VARIABLE,
            },
            _ => Self {
                paths: options.to_vec(),
                source: "--seed",
            },
        }
    }
}

/// A tenant that a seed imported, as the startup banner and `--output json` describe it.
#[derive(Debug, PartialEq)]
pub(super) struct Seeded {
    id: String,
    display_name: String,
    /// The principal names of the users who sign in to the tenant with them.
    users: Vec<String>,
    /// The fields the tenant holds in another form than the seed sent them, as `tenant import`
    /// reports them: each field's path, with `changed` or `added`.
    changes: Map<String, Value>,
}

impl Seeded {
    fn of(tenant: &Tenant, changes: Map<String, Value>) -> Self {
        Self {
            id: tenant.id().to_owned(),
            display_name: tenant.display_name().to_owned(),
            users: azure_double_entra::sign_in_names(tenant)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            changes,
        }
    }
}

/// The tenants the seeds imported, and whether a user can sign in to them, which needs the
/// authority service to run.
#[derive(Debug, PartialEq)]
pub(super) struct Seeding {
    pub(super) tenants: Vec<Seeded>,
    pub(super) sign_in: SignIn,
}

/// Whether the authority service, which signs users in to a tenant, runs. `--service` can start
/// the directory without it, and a build can leave it out while another provider serves the
/// authority's listener, so the listener alone doesn't mean anyone can sign in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SignIn {
    Running,
    /// The build has the authority service, but `--service` didn't start it.
    NotStarted,
    /// The build has no authority service.
    Absent,
}

/// Imports each document in `seeds` into `store`, in order, as `tenant import` does: a later
/// document with the same organization id replaces an earlier one. Returns each tenant the seeds
/// imported, once, in the order they first name it, with the changes its last import made.
///
/// # Errors
///
/// The message to print, naming the first seed that can't be read or imported and what is wrong
/// with it. A problem with a field may quote the field's value, unless the field holds a password
/// or a client secret. Without a tenant store, because no service that starts keeps tenants, it
/// refuses every seed.
pub(super) fn import(store: Option<&Directory>, seeds: &Seeds) -> Result<Vec<Seeded>, String> {
    let Some(store) = store else {
        return match seeds.paths.first() {
            None => Ok(Vec::new()),
            Some(path) => Err(format!(
                "Azure Double can't import the seed {}: none of the services that start keeps \
                 tenants. To start, {}.",
                printable(&path.display().to_string()),
                if seeds.source == VARIABLE {
                    "unset AZURE_DOUBLE_SEED"
                } else {
                    "leave out --seed"
                }
            )),
        };
    };
    let mut tenants: Vec<(Arc<Tenant>, Map<String, Value>)> = Vec::new();
    for path in &seeds.paths {
        let imported = import_one(store, path).map_err(|problem| {
            format!(
                "Azure Double can't import the seed {}. {} To start without it, take it \
                 out of {}.",
                printable(&path.display().to_string()),
                printable(&problem),
                seeds.source
            )
        })?;
        match tenants
            .iter_mut()
            .find(|(known, _)| known.id() == imported.0.id())
        {
            Some(known) => *known = imported,
            None => tenants.push(imported),
        }
    }
    Ok(tenants
        .into_iter()
        .map(|(tenant, changes)| Seeded::of(&tenant, changes))
        .collect())
}

/// Reads the tenant document at `path` and imports it into `store`, or says what is wrong. Returns
/// the tenant and the changes the import made, as `tenant import` reports them.
fn import_one(store: &Directory, path: &Path) -> Result<(Arc<Tenant>, Map<String, Value>), String> {
    let document = directory::read(path.as_os_str()).map_err(|problem| {
        if problem.path == "document" {
            format!("The document {}", problem.message)
        } else {
            problem.message
        }
    })?;
    let id = document
        .get("organization")
        .and_then(|organization| organization.get("id"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let tenant = store
        .import(&document, store.version(id))
        .map_err(|error| error.message)?;
    let changes = azure_double_directory::changes(&document, &tenant);
    Ok((tenant, changes))
}

/// The banner's section on the seeded tenants, ending with a blank line: each tenant's name, id,
/// authority address, and the users who sign in to it, then any changes its import made, printed
/// as `tenant import` prints them, with control characters shown escaped. Without seeded tenants
/// it's empty. `authority` is the authority listener's origin. Without the authority service, no
/// one can sign in, so the section says so and gives no address.
pub(super) fn banner_section(seeding: &Seeding, authority: &str) -> String {
    if seeding.tenants.is_empty() {
        return String::new();
    }
    let mut text = String::from(if seeding.sign_in == SignIn::Running {
        "Seeded tenants and the users who can sign in to them:\n\n"
    } else {
        "Seeded tenants. The authority service isn't running, so no one can sign in to them:\n\n"
    });
    for tenant in &seeding.tenants {
        let heading = if tenant.display_name.is_empty() {
            tenant.id.as_str()
        } else {
            tenant.display_name.as_str()
        };
        // A seed chooses these names, so a control character in one is shown escaped instead of
        // breaking a row or acting on the terminal.
        let heading = printable(heading);
        let id = printable(&tenant.id);
        let address = match seeding.sign_in {
            SignIn::Running => printable(&address(authority, &tenant.id)),
            SignIn::NotStarted => "not running; add --service authority to sign in".to_owned(),
            SignIn::Absent => "not running; this build has no authority service".to_owned(),
        };
        text.extend([
            "  ",
            heading.as_str(),
            "\n    Tenant     ",
            id.as_str(),
            "\n",
        ]);
        text.extend(["    Authority  ", address.as_str(), "\n"]);
        let mut label = "    Users      ";
        if tenant.users.is_empty() {
            text.extend([label, "none\n"]);
        }
        for user in &tenant.users {
            text.extend([label, printable(user).as_str(), "\n"]);
            label = "               ";
        }
        if !tenant.changes.is_empty() {
            let changes = document_text("changes", &Value::Object(tenant.changes.clone()));
            for line in changes.lines() {
                text.extend(["    ", line, "\n"]);
            }
        }
        text.push('\n');
    }
    text
}

/// The `tenants` list of `--output json`: one
/// `{"tenant":"<id>","displayName":"<name>","authority":"<origin><id>","users":["<name>",...],
/// "changes":{"<path>":"changed",...}}` for each seeded tenant. `changes` is the object that
/// `tenant import --output json` reports, empty when the import changed nothing. Without the
/// authority service, `authority` is `null`, because no one can sign in.
pub(super) fn json_tenants(seeding: &Seeding, authority: &str) -> Value {
    seeding
        .tenants
        .iter()
        .map(|tenant| {
            json!({
                "tenant": tenant.id,
                "displayName": tenant.display_name,
                "authority": (seeding.sign_in == SignIn::Running)
                    .then(|| address(authority, &tenant.id)),
                "users": tenant.users,
                "changes": tenant.changes,
            })
        })
        .collect()
}

/// A tenant's authority address: the authority listener's origin followed by the tenant's id, the
/// prefix of each of the tenant's routes.
fn address(authority: &str, id: &str) -> String {
    format!("{}/{id}", authority.trim_end_matches('/'))
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::ffi::OsString;
    use std::path::PathBuf;

    use serde_json::{Map, Value, json};

    use super::{Seeded, Seeding, Seeds, SignIn, VARIABLE, banner_section, import, json_tenants};

    const AUTHORITY: &str = "http://localhost:7402/";
    const TENANT: &str = "11111111-1111-4111-8111-111111111111";

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    fn list(names: &[&str]) -> OsString {
        env::join_paths(names).expect("the names have no separator")
    }

    fn seeded(display_name: &str, users: &[&str]) -> Seeded {
        Seeded {
            id: TENANT.to_owned(),
            display_name: display_name.to_owned(),
            users: users.iter().map(ToString::to_string).collect(),
            changes: Map::new(),
        }
    }

    /// `tenants`, seeded with the authority service running.
    fn running(tenants: Vec<Seeded>) -> Seeding {
        Seeding {
            tenants,
            sign_in: SignIn::Running,
        }
    }

    fn changed(mut tenant: Seeded, paths: &[(&str, &str)]) -> Seeded {
        tenant.changes = paths
            .iter()
            .map(|(path, change)| ((*path).to_owned(), Value::from(*change)))
            .collect();
        tenant
    }

    #[test]
    fn without_seed_options_the_variable_lists_the_seeds_and_empty_entries_name_none() {
        let variable = list(&["a.json", "", "b.json"]);
        assert_eq!(
            Seeds::choose(&[], Some(variable.as_os_str())),
            Seeds {
                paths: paths(&["a.json", "b.json"]),
                source: VARIABLE,
            }
        );
        assert_eq!(
            Seeds::choose(&[], Some(list(&[]).as_os_str())).paths,
            paths(&[])
        );
        assert_eq!(Seeds::choose(&[], None).paths, paths(&[]));
    }

    #[test]
    fn seed_options_replace_the_variable() {
        let variable = list(&["a.json", "b.json"]);
        assert_eq!(
            Seeds::choose(&paths(&["c.json"]), Some(variable.as_os_str())),
            Seeds {
                paths: paths(&["c.json"]),
                source: "--seed",
            }
        );
    }

    #[test]
    fn a_start_without_a_tenant_store_says_to_unset_the_variable_that_names_a_seed() {
        let variable = list(&["a.json"]);
        let seeds = Seeds::choose(&[], Some(variable.as_os_str()));
        assert_eq!(
            import(None, &seeds),
            Err(
                "Azure Double can't import the seed a.json: none of the services that start \
                 keeps tenants. To start, unset AZURE_DOUBLE_SEED."
                    .to_owned()
            )
        );
        assert_eq!(import(None, &Seeds::choose(&[], None)), Ok(Vec::new()));
    }

    #[test]
    fn the_banner_names_each_tenant_its_authority_address_and_its_users() {
        let tenants = running(vec![
            seeded(
                "Fabrikam",
                &["dev@fabrikam.example", "ops@fabrikam.example"],
            ),
            seeded("", &[]),
        ]);
        assert_eq!(
            banner_section(&tenants, AUTHORITY),
            format!(
                "Seeded tenants and the users who can sign in to them:\n\n\
                 \x20 Fabrikam\n\
                 \x20   Tenant     {TENANT}\n\
                 \x20   Authority  http://localhost:7402/{TENANT}\n\
                 \x20   Users      dev@fabrikam.example\n\
                 \x20              ops@fabrikam.example\n\n\
                 \x20 {TENANT}\n\
                 \x20   Tenant     {TENANT}\n\
                 \x20   Authority  http://localhost:7402/{TENANT}\n\
                 \x20   Users      none\n\n"
            )
        );
        assert_eq!(banner_section(&running(Vec::new()), AUTHORITY), "");
    }

    #[test]
    fn json_lists_each_tenant_its_authority_address_and_its_users() {
        assert_eq!(
            json_tenants(
                &running(vec![seeded("Fabrikam", &["dev@fabrikam.example"])]),
                AUTHORITY
            ),
            json!([{
                "tenant": TENANT,
                "displayName": "Fabrikam",
                "authority": format!("http://localhost:7402/{TENANT}"),
                "users": ["dev@fabrikam.example"],
                "changes": {},
            }])
        );
        assert_eq!(json_tenants(&running(Vec::new()), AUTHORITY), json!([]));
    }

    #[test]
    fn the_banner_prints_the_changes_an_import_made_as_tenant_import_prints_them() {
        let tenant = changed(
            seeded("Fabrikam", &["dev@fabrikam.example"]),
            &[
                (
                    "applications[0].keyCredentials[0].customKeyIdentifier",
                    "added",
                ),
                ("groups[0].members@odata.bind[0]", "changed"),
            ],
        );
        assert_eq!(
            banner_section(&running(vec![tenant]), AUTHORITY),
            format!(
                "Seeded tenants and the users who can sign in to them:\n\n\
                 \x20 Fabrikam\n\
                 \x20   Tenant     {TENANT}\n\
                 \x20   Authority  http://localhost:7402/{TENANT}\n\
                 \x20   Users      dev@fabrikam.example\n\
                 \x20   changes:\n\
                 \x20     {{\n\
                 \x20       \"applications[0].keyCredentials[0].customKeyIdentifier\": \"added\",\n\
                 \x20       \"groups[0].members@odata.bind[0]\": \"changed\"\n\
                 \x20     }}\n\n"
            )
        );
    }

    #[test]
    fn json_lists_the_changes_an_import_made_as_tenant_import_reports_them() {
        let tenant = changed(
            seeded("Fabrikam", &[]),
            &[("groups[0].members@odata.bind[0]", "changed")],
        );
        assert_eq!(
            json_tenants(&running(vec![tenant]), AUTHORITY)[0]["changes"],
            json!({ "groups[0].members@odata.bind[0]": "changed" })
        );
    }

    #[test]
    fn without_the_authority_the_banner_and_json_say_no_one_can_sign_in() {
        let seeding = Seeding {
            tenants: vec![seeded("Fabrikam", &["dev@fabrikam.example"])],
            sign_in: SignIn::NotStarted,
        };
        assert_eq!(
            banner_section(&seeding, AUTHORITY),
            format!(
                "Seeded tenants. The authority service isn't running, so no one can sign in to \
                 them:\n\n\
                 \x20 Fabrikam\n\
                 \x20   Tenant     {TENANT}\n\
                 \x20   Authority  not running; add --service authority to sign in\n\
                 \x20   Users      dev@fabrikam.example\n\n"
            )
        );
        assert_eq!(
            json_tenants(&seeding, AUTHORITY)[0]["authority"],
            Value::Null
        );
    }
}
