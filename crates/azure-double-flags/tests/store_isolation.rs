//! Clones share flag values and versions; separately constructed stores keep them independent.

use azure_double_flags::{Flags, TEST};

#[test]
fn clones_share_updates_but_separately_constructed_flags_do_not() {
    let first = Flags::new();
    let second = Flags::new();
    let reader = first.clone();
    let first_before = first.get(TEST).expect("the test flag is declared");
    let second_before = second.get(TEST).expect("the test flag is declared");

    let updated = first
        .set(TEST, !first_before.on, Some(first_before.version))
        .expect("the test flag is at the version read");

    assert_eq!(updated.on, !first_before.on);
    assert!(updated.version > first_before.version);
    assert_eq!(reader.get(TEST), Some(updated));
    assert_eq!(second.get(TEST), Some(second_before));
}
