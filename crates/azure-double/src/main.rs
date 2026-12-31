//! The `azure-double` command-line entry point.

use azure_double::Faults;
use azure_double_provider::registry::Declaration;

mod graph;

include!(concat!(env!("OUT_DIR"), "/declarations.rs"));

/// The declarations of providers that still live inside this crate. This list is frozen: a new
/// provider is its own crate, with `provider = true` in its manifest, and never an entry here.
/// An entry leaves when its module becomes a crate.
fn in_executable() -> Vec<Declaration> {
    vec![graph::declaration(graph_settings())]
}

/// Microsoft Graph's settings, which the executable reads once, when it starts, because Graph
/// still lives in the executable, outside the library's declared `Environment`:
/// `AZURE_DOUBLE_GRAPH_AUTHORITY` and `AZURE_DOUBLE_GRAPH_SEED`.
#[expect(
    clippy::disallowed_methods,
    reason = "the executable reads Graph's declared settings from the process environment once, \
              when it starts"
)]
fn graph_settings() -> graph::Settings {
    graph::Settings {
        authority: std::env::var("AZURE_DOUBLE_GRAPH_AUTHORITY").ok(),
        seed: std::env::var_os("AZURE_DOUBLE_GRAPH_SEED"),
    }
}

/// The services the `azure-double` executable runs. The test executable that adds a test provider
/// starts from this same list.
pub(crate) fn services() -> Vec<Declaration> {
    let mut all = declarations();
    all.extend(in_executable());
    all.push(Faults::declaration());
    all
}

fn main() -> std::process::ExitCode {
    azure_double::run(services())
}

#[cfg(test)]
mod tests {
    /// Fails when someone adds to the frozen list. Extract the provider into its own crate
    /// instead, so adding a provider never edits this file.
    #[test]
    fn the_list_of_providers_inside_the_executable_stays_frozen() {
        let names: Vec<&str> = super::in_executable()
            .iter()
            .map(azure_double_provider::registry::Declaration::name)
            .collect();
        assert_eq!(names, ["graph"]);
    }
}
