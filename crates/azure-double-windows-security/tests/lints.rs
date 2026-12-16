//! Checks that this crate's lints are the workspace lints, without `unsafe_code`, plus the three
//! lints that keep each unsafe operation small and explained. The crate lists them itself
//! because a member that inherits the workspace lints can't change one.
//! This is a lint configuration guard, not access-control evidence. The Windows integration
//! tests in `azure-double-tls/tests/windows_root_access.rs` exercise the shipped Win32 code.

use toml::{Table, Value};

/// The lints this crate adds to the workspace's.
const ADDED: [(&str, &str); 3] = [
    ("rust", "unsafe_op_in_unsafe_fn"),
    ("clippy", "undocumented_unsafe_blocks"),
    ("clippy", "multiple_unsafe_ops_per_block"),
];

fn manifest(path: &str) -> Table {
    let text = std::fs::read_to_string(path).expect("the manifest is readable");
    text.parse().expect("the manifest is TOML")
}

fn table<'a>(value: &'a Table, key: &str) -> &'a Table {
    value
        .get(key)
        .and_then(Value::as_table)
        .unwrap_or_else(|| panic!("the manifest has a [{key}] table"))
}

#[test]
fn the_crate_lints_are_the_workspace_lints_without_unsafe_code_plus_three() {
    let workspace = manifest(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml"));
    let mut expected = table(table(&workspace, "workspace"), "lints").clone();
    let rust = expected
        .get_mut("rust")
        .and_then(Value::as_table_mut)
        .expect("the workspace has Rust lints");
    assert_eq!(
        rust.remove("unsafe_code"),
        Some(Value::String("forbid".to_owned())),
        "the workspace forbids unsafe code"
    );
    for (group, lint) in ADDED {
        expected
            .get_mut(group)
            .and_then(Value::as_table_mut)
            .expect("the workspace has the group")
            .insert(lint.to_owned(), Value::String("deny".to_owned()));
    }
    let crate_manifest = manifest(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));
    assert_eq!(table(&crate_manifest, "lints"), &expected);
}
