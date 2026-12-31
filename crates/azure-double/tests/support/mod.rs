//! The helpers the integration tests share.

pub mod amqp_client;
pub mod authority;
pub mod canned_server;
pub mod child;
pub mod graph;
pub mod instance;
pub mod markdown_tables;
#[cfg(unix)]
#[path = "../../../../xtask/tests/support/pipe.rs"]
pub mod pipe;
pub mod ports;
#[cfg(target_os = "linux")]
pub mod root_certificate;
pub mod shell;
pub mod support_tickets;
pub mod tenancy;
pub mod tls_client;
pub mod unseeded;
pub mod version;
