use super::super::{Fixture, Names, with_fixture};

const GROUP: &str = "azure-double-acceptance-00000000000000ab";

/// Answers a command as a subscription in which everything works.
fn working(command: &str) -> &'static str {
    let answers = [
        ("provider show ", "Registered"),
        ("group exists ", "false"),
        ("account show ", "subscription-id tenant-id"),
        (
            "rest --method post --url https://graph.microsoft.com/v1.0/applications ",
            "00000000-0000-0000-0000-000000000002 client-id the-secret",
        ),
        (
            "rest --method post --url https://graph.microsoft.com/v1.0/servicePrincipals ",
            "00000000-0000-0000-0000-000000000001",
        ),
    ];
    answers
        .iter()
        .find(|(start, _)| command.starts_with(start))
        .map_or("", |(_, answer)| answer)
}

/// The application must not reach anything outside the run's resource group, and the run must leave
/// neither behind, also when the program fails.
#[test]
fn a_program_gets_an_application_with_one_role_on_the_group() {
    let event_hubs = (Fixture::EventHubs, "Azure Event Hubs Data Owner");
    let service_bus = (Fixture::ServiceBus, "Azure Service Bus Data Owner");
    for (fixture, role, failure) in
        [event_hubs, service_bus]
            .into_iter()
            .flat_map(|(fixture, role)| {
                [None, Some("the program failed")].map(|failure| (fixture, role, failure))
            })
    {
        let mut commands = Vec::new();
        let mut az = |args: &[&str]| {
            let command = args.join(" ");
            let answer = working(&command).to_owned();
            commands.push(command);
            Ok(answer)
        };
        let names = Names::new(0xab, 0xcd, 0xef);
        let result = with_fixture(&mut az, &names, "Test", fixture, |settings| {
            failure.map_or_else(|| Ok(settings.to_vec()), |error| Err(error.into()))
        });
        let expected = [
            ("ACCEPTANCE_AZURE_SUBSCRIPTION", "subscription-id"),
            ("ACCEPTANCE_AZURE_GROUP", GROUP),
            ("ACCEPTANCE_AZURE_REGION", "westus3"),
            ("ACCEPTANCE_AZURE_NAMESPACE", "double00000000000000ab"),
            ("ACCEPTANCE_AZURE_TENANT", "tenant-id"),
            ("ACCEPTANCE_AZURE_CLIENT", "client-id"),
            ("ACCEPTANCE_AZURE_SECRET", "the-secret"),
        ];
        assert_eq!(
            result.map_err(|error| error.to_string()),
            failure.map_or_else(
                || Ok(expected
                    .map(|(name, value)| (name, value.to_owned()))
                    .to_vec()),
                |error| Err(error.to_owned())
            )
        );
        let roles: Vec<_> = commands
            .iter()
            .filter(|command| command.starts_with("role assignment"))
            .collect();
        assert_eq!(
            roles,
            [&format!(
                "role assignment create --role {role} --assignee-object-id \
                 00000000-0000-0000-0000-000000000001 --assignee-principal-type ServicePrincipal \
                 --scope /subscriptions/subscription-id/resourceGroups/{GROUP} --output none \
                 --subscription Test"
            )]
        );
        let deleted: Vec<_> = commands
            .iter()
            .filter(|command| {
                command.starts_with("group delete") || command.starts_with("rest --method delete")
            })
            .collect();
        assert_eq!(deleted.len(), 5, "{deleted:?}");
        assert!(deleted[0].starts_with(&format!("group delete --name {GROUP} ")));
        assert!(
            commands
                .iter()
                .all(|command| !command.contains("the-secret")),
            "{commands:?}"
        );
    }
}

/// A role that Azure refuses must not leave the application or the group behind.
#[test]
fn a_failed_role_assignment_deletes_the_group_and_the_application() {
    let mut deleted = Vec::new();
    let mut az = |args: &[&str]| {
        let command = args.join(" ");
        if command.starts_with("role assignment") {
            return Err("the role failed".to_owned());
        }
        let answer = working(&command).to_owned();
        if command.starts_with("group delete") || command.starts_with("rest --method delete") {
            deleted.push(command);
        }
        Ok(answer)
    };
    let names = Names::new(0xab, 0xcd, 0xef);
    let result = with_fixture(
        &mut az,
        &names,
        "Test",
        Fixture::EventHubs,
        |_| -> Result<(), _> { panic!("The program ran without its role.") },
    );
    let error = result.unwrap_err().to_string();
    assert!(error.contains("the role failed"), "{error}");
    // The group, and then the service principal and the application, each deleted for good.
    assert_eq!(deleted.len(), 5, "{deleted:?}");
    assert!(deleted[0].starts_with(&format!("group delete --name {GROUP} ")));
}
