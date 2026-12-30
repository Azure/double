//! An application that a test program calls Resource Manager as, with one role on the run's resource
//! group and none anywhere else.

use std::error::Error;

use super::entra::{self, Kind, create_application};
use super::{Names, REGION, Setting};

/// Creates the application and gives it `role`, and returns the settings with which a program uses
/// it. `objects` holds what the run must delete, also when this fails.
pub(super) fn create(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    objects: &mut entra::Made,
    role: &str,
) -> Result<Vec<Setting>, Box<dyn Error>> {
    let group = &names.group;
    let (subscription, tenant) = entra::subscription_and_tenant(az, objects)?;
    objects.plan(Kind::ServicePrincipal, 1);
    objects.plan(Kind::Application, 1);
    let application = create_application(az, names, objects, group)?;
    let scope = format!("/subscriptions/{subscription}/resourceGroups/{group}");
    entra::assign_role(az, role, &application.principal, &scope)?;
    Ok(vec![
        ("ACCEPTANCE_AZURE_SUBSCRIPTION", subscription),
        ("ACCEPTANCE_AZURE_GROUP", group.clone()),
        ("ACCEPTANCE_AZURE_REGION", REGION.to_owned()),
        ("ACCEPTANCE_AZURE_NAMESPACE", names.account.clone()),
        ("ACCEPTANCE_AZURE_TENANT", tenant),
        ("ACCEPTANCE_AZURE_CLIENT", application.client),
        ("ACCEPTANCE_AZURE_SECRET", application.secret),
    ])
}

#[cfg(test)]
mod tests;
