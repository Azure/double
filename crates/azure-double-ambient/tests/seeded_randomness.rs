//! The same seed gives the same identifiers, and different environments get different seeds.

use std::collections::HashSet;

use azure_double_ambient::Randomness;
use azure_double_guid::Guid;

fn draw(source: &mut Randomness, count: usize) -> Vec<Guid> {
    (0..count).map(|_| source.next_guid()).collect()
}

#[test]
fn same_seed_gives_same_identifiers() {
    let mut first = Randomness::from_seed(42);
    let mut second = Randomness::from_seed(42);

    let drawn = draw(&mut first, 5);

    assert_eq!(first.seed(), 42);
    assert_eq!(drawn, draw(&mut second, 5));
    assert_eq!(drawn.iter().collect::<HashSet<_>>().len(), 5, "{drawn:?}");
}

#[test]
fn different_seeds_give_different_identifiers() {
    let first = draw(&mut Randomness::from_seed(1), 5);
    let second = draw(&mut Randomness::from_seed(2), 5);

    let shared: Vec<_> = first.iter().filter(|guid| second.contains(guid)).collect();
    assert!(shared.is_empty(), "{shared:?}");
}

#[test]
fn new_environments_draw_different_seeds() {
    let seeds: HashSet<u64> = (0..64).map(|_| Randomness::new().seed()).collect();

    assert_eq!(seeds.len(), 64, "{seeds:?}");
}

#[test]
fn recorded_seed_reproduces_identifiers() {
    let mut environment = Randomness::new();
    let recorded = environment.seed();
    let drawn = draw(&mut environment, 3);

    let mut rerun = Randomness::from_seed(recorded);
    assert_eq!(draw(&mut rerun, 3), drawn);

    let mut reseeded = Randomness::from_seed(recorded.wrapping_add(1));
    reseeded.next_guid();
    reseeded.set_seed(recorded);
    assert_eq!(reseeded.seed(), recorded);
    assert_eq!(draw(&mut reseeded, 3), drawn);
}

/// A seed recorded by one build reproduces the same identifiers in a later build, so the sequence
/// for a seed is fixed.
///
/// The expected values come from Sebastiano Vigna's public-domain `SplitMix64` reference,
/// <https://prng.di.unimi.it/splitmix.c>, computed outside this crate. Each identifier takes two
/// outputs, the first as the high 64 bits, and then sets the version 4 and variant bits from
/// RFC 9562 section 4. For seed 1234567 the first two outputs are 6457827717110365317 and
/// 3203168211198807973.
#[test]
fn identifiers_match_reference_values() {
    let drawn: Vec<String> = draw(&mut Randomness::from_seed(1_234_567), 3)
        .iter()
        .map(Guid::to_string)
        .collect();

    assert_eq!(
        drawn,
        [
            "599ed017-fb08-4c85-ac73-f08458540fa5",
            "883ebce5-a3f2-4c77-bfbe-f740e9177b3f",
            "e3b83467-08cb-4ecd-ac4f-7dbc989944f6",
        ]
    );
}

#[test]
fn identifiers_are_version_4_guids() {
    for guid in draw(&mut Randomness::from_seed(0), 100) {
        let text = guid.to_string();
        let bytes = text.as_bytes();

        assert_eq!(bytes.len(), 36, "{text}");
        for (index, byte) in bytes.iter().enumerate() {
            if [8, 13, 18, 23].contains(&index) {
                assert_eq!(*byte, b'-', "{text}");
            } else {
                assert!(matches!(byte, b'0'..=b'9' | b'a'..=b'f'), "{text}");
            }
        }
        assert_eq!(bytes[14], b'4', "{text}");
        assert!(matches!(bytes[19], b'8' | b'9' | b'a' | b'b'), "{text}");
    }
}
