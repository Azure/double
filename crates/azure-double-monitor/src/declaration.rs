//! How the monitor registers itself: it reads the request recorder, which the platform supplies.

use std::sync::Arc;

use azure_double_provider::registry::{Built, Category, Declaration, Handle};

use crate::{Capture, Monitor};

/// The request recorder, which the platform supplies because the server writes it. The monitor
/// reads it and never writes to it.
pub const CAPTURE: Handle<Arc<dyn Capture>> = Handle::new("platform.capture");

/// The monitor's declaration: the service `monitor`, which needs [`CAPTURE`] and serves the
/// `/monitor` management operations.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "monitor",
        "The request view and the Activity Log.",
        |handles| {
            let capture = handles.require(&CAPTURE)?;
            Ok(Built::new().provider(Box::new(Monitor::new(capture))))
        },
    )
    .listed("Azure Monitor", Category::ManagementAndGovernance)
    .needs(&CAPTURE)
    .management(&["monitor"])
}
