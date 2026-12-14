//! An `azure-double` executable that serves only the example provider, built the same way as the
//! real one: the provider registers itself with a declaration.

use std::process::ExitCode;

use azure_double_provider::Host;
use azure_double_provider::registry::{Built, CLOCK, Declaration};
use azure_double_provider_example::Example;

fn main() -> ExitCode {
    let example = Declaration::new(
        "example",
        "The provider that tests the provider contract.",
        |handles| {
            let clock = handles.require(&CLOCK)?;
            Ok(Built::new().provider(Box::new(Example::with_clock(clock))))
        },
    )
    .needs(&CLOCK)
    .hosts(&[
        Host::Portal,
        Host::ResourceManager,
        Host::ManagedIdentity,
        Host::KeyVault,
        Host::Authority,
        Host::Graph,
    ]);
    azure_double::run(vec![example, azure_double_monitor::declaration()])
}
