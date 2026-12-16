//! A tenant-scoped item store. Every security case passes against it.

#[path = "support/tenant_store.rs"]
mod tenant_store;

fn main() -> std::io::Result<()> {
    tenant_store::serve()
}
