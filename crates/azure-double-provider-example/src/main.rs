//! An `azure-double` executable that serves only the example provider, built the same way as the
//! real one.

use std::process::ExitCode;

use azure_double_provider_example::Example;

fn main() -> ExitCode {
    azure_double::run(vec![Box::new(Example::default())])
}
