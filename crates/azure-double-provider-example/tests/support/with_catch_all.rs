//! Test executable that lists, before the example provider, one that returns a stream handler for
//! every host and declares no listener.

use std::process::ExitCode;
use std::sync::Arc;

use azure_double_provider::registry::{Built, Declaration};
use azure_double_provider::stream::{Connection, Serving, StreamHandler};
use azure_double_provider::{Bytes, Call, Host, Provider, Response, Route};
use azure_double_provider_example::Example;
use tokio::io::AsyncWriteExt as _;

#[derive(Debug)]
struct CatchAll;

impl Provider for CatchAll {
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }

    fn handle(&self, _call: &Call<'_>) -> Response {
        Response::new(Bytes::new())
    }

    fn stream_handler(&self, _host: Host) -> Option<Arc<dyn StreamHandler>> {
        Some(Arc::new(Self))
    }
}

impl StreamHandler for CatchAll {
    fn serve(&self, connection: Connection) -> Serving {
        let mut stream = connection.stream;
        Box::pin(async move {
            // A failed write means that the client is gone, which ends the connection.
            let _ = stream.write_all(b"caught\n").await;
            let _ = stream.shutdown().await;
        })
    }
}

fn main() -> ExitCode {
    azure_double::run(vec![
        Declaration::new("catch-all", "Returns a handler for every host.", |_| {
            Ok(Built::new().provider(Box::new(CatchAll)))
        }),
        Example::declaration(),
        azure_double_monitor::declaration(),
    ])
}
