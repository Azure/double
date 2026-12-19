//! The `azure-double` command-line entry point.

use azure_double::Faults;
use azure_double_provider::registry::Declaration;

mod bearer;
mod graph;

include!(concat!(env!("OUT_DIR"), "/declarations.rs"));

/// The declarations of providers that still live inside this crate. This list is frozen: a new
/// provider is its own crate, with `provider = true` in its manifest, and never an entry here.
/// An entry leaves when its module becomes a crate.
fn in_executable() -> Vec<Declaration> {
    vec![graph::declaration(graph_authority())]
}

/// The origin of the authority whose tokens Microsoft Graph accepts in place of the instance's
/// authority listener, from `AZURE_DOUBLE_GRAPH_AUTHORITY`.
#[expect(
    clippy::disallowed_methods,
    reason = "the executable reads Graph's declared authority override from the process environment \
              once, when it starts"
)]
fn graph_authority() -> Option<String> {
    std::env::var("AZURE_DOUBLE_GRAPH_AUTHORITY").ok()
}

fn main() -> std::process::ExitCode {
    let mut all = declarations();
    all.extend(in_executable());
    all.push(Faults::declaration());
    azure_double::run(all)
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
