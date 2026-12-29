//! The example's stream listener, which speaks a protocol that isn't HTTP.

use azure_double_provider::Host;
use azure_double_provider::stream::{Connection, Serving, StreamHandler};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

/// Greets each connection with one line, `<host> <server name> <portal origin>`, with `-` for a
/// value the connection doesn't have, and then writes back what it reads.
#[derive(Debug)]
pub struct Echo;

impl StreamHandler for Echo {
    fn serve(&self, connection: Connection) -> Serving {
        let greeting = format!(
            "{} {} {}\n",
            connection.host.name(),
            connection.server_name.as_deref().unwrap_or("-"),
            connection.origins.get(Host::Portal).unwrap_or("-")
        );
        let mut stream = connection.stream;
        Box::pin(async move {
            let mut bytes = greeting.into_bytes();
            // A failed read or write means that the client is gone, which ends the connection.
            while stream.write_all(&bytes).await.is_ok() && stream.flush().await.is_ok() {
                bytes.resize(4096, 0);
                match stream.read(&mut bytes).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => bytes.truncate(read),
                }
            }
            // Over TLS this sends the closing alert, so the client sees a complete stream. A failure
            // means that the client already closed the connection.
            let _ = stream.shutdown().await;
        })
    }
}
