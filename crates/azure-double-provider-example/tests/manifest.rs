//! Starts the example provider's declaration, so its manifest passes the checks that every
//! service's manifest passes at startup.

use azure_double_ambient::ServiceClock;
use azure_double_provider::registry::{CLOCK, Handles, Registry};
use azure_double_provider_example::Example;

#[test]
fn the_example_providers_manifest_starts() {
    let running = Registry::new(vec![Example::declaration()])
        .start(&[], Handles::new().with(&CLOCK, ServiceClock::new()))
        .expect("the example's manifest matches its routes");

    assert!(
        running
            .manifests()
            .iter()
            .any(|(service, manifest)| *service == "example" && manifest.default_resource.is_some()),
        "{:?}",
        running.manifests()
    );
}
