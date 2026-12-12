//! An `azure-double` executable that serves only the example provider, built the same way as the
//! real one.

use std::process::ExitCode;

use azure_double_ambient::ServiceClock;
use azure_double_provider_example::Example;

fn main() -> ExitCode {
    let clock = ServiceClock::new();
    let example = Example::with_clock(clock.clone());
    azure_double::run(clock, vec![Box::new(example)])
}
