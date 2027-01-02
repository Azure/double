//! Tests of the DER writer and reader.

use super::{Reader, SEQUENCE, integer, oid_content, sequence, small_unsigned, tlv, unsigned};

#[test]
fn long_lengths_and_integers_round_trip() {
    let content = vec![7_u8; 300];
    let element = tlv(0x04, &content);
    assert_eq!(element.get(..4), Some([0x04, 0x82, 0x01, 0x2c].as_slice()));
    let mut reader = Reader::new(&element);
    assert_eq!(reader.expect(0x04), Some(content.as_slice()));
    assert!(reader.is_empty());
    assert_eq!(unsigned(&[0, 0, 0x80]), vec![0x02, 0x02, 0x00, 0x80]);
    assert_eq!(tlv(0x05, &[]), vec![0x05, 0x00]);
    for value in [0, 1, 127, 128, 2048, u32::MAX] {
        let encoded = sequence(&[&integer(value)]);
        let mut inner = Reader::new(&encoded).nested(SEQUENCE).expect("a sequence");
        let content = inner.expect(0x02).expect("an integer");
        assert_eq!(small_unsigned(content), Some(value));
    }
}

#[test]
fn a_malformed_length_or_integer_is_refused() {
    let malformed: [&[u8]; 8] = [
        &[],
        &[0x04],
        // A length past the end of the input.
        &[0x04, 0x02, 0x00],
        // An indefinite length.
        &[0x04, 0x80, 0x00, 0x00],
        // Lengths in more bytes than they need.
        &[0x04, 0x81, 0x01, 0x00],
        &[0x04, 0x82, 0x00, 0x01, 0x00],
        // A length of more than four bytes.
        &[0x04, 0x85, 0x01, 0x00, 0x00, 0x00, 0x00],
        &[0x04, 0x84, 0xff, 0xff, 0xff, 0xff],
    ];
    for input in malformed {
        assert!(Reader::new(input).any().is_none(), "{input:02x?}");
    }
    assert_eq!(small_unsigned(&[]), None);
    assert_eq!(small_unsigned(&[0xff]), None);
    assert_eq!(small_unsigned(&[1, 0, 0, 0, 0]), None);
}

#[test]
fn object_identifiers_use_base_128_arcs() {
    // sha256WithRSAEncryption, 1.2.840.113549.1.1.11.
    assert_eq!(
        oid_content(&[1, 2, 840, 113_549, 1, 1, 11]),
        vec![0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b]
    );
}
