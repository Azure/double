//! `azure-double` with one more service: the test provider that declares `Microsoft.Support`. Only
//! integration tests run it.

#[expect(
    dead_code,
    reason = "this executable has its own main, which adds a service to the product's list"
)]
#[path = "../../src/main.rs"]
mod product;
mod support_tickets;

fn main() -> std::process::ExitCode {
    let mut all = product::services();
    all.push(support_tickets::declaration());
    azure_double::run(all)
}
