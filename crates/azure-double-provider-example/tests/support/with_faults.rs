//! Test executable that explicitly composes the example routes with the fault provider.

use std::process::ExitCode;

use azure_double::Faults;
use azure_double_provider_example::Example;

fn main() -> ExitCode {
    azure_double::run(
        azure_double_ambient::ServiceClock::new(),
        vec![Box::new(Example::default()), Box::<Faults>::default()],
    )
}
