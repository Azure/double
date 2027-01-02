//! The hash behind the template function
//! [`uniqueString()`](https://learn.microsoft.com/en-us/azure/azure-resource-manager/templates/template-functions-string#uniquestring).
//!
//! Microsoft documents the function as a 64-bit hash written as 13 characters, without the
//! algorithm. Microsoft's
//! [Terraform provider](https://github.com/Azure/terraform-provider-azapi/blob/2eef855d2a56570c52e89680f2ba39aa22f9c906/internal/services/functions/unique_string_function.go)
//! publishes one: a form of
//! [MurmurHash3](https://github.com/aappleby/smhasher/blob/master/src/MurmurHash3.cpp) with two
//! halves of 32 bits, written in base 32. The tests compare it with the values that Azure's own expression engine gives in
//! the released Bicep CLI.

const C1: u32 = 0x239b_961b;
const C2: u32 = 0xab0e_9789;
const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

/// The 13 characters that `uniqueString()` returns for `parts`.
pub(crate) fn unique_string(parts: &[&str]) -> String {
    let hash = hash(parts.join("-").as_bytes());
    (0..13)
        .map(|index| {
            let five = (hash << (5 * index)) >> 59;
            LETTERS
                .iter()
                .zip(0_u64..)
                .find_map(|(letter, value)| (value == five).then_some(char::from(*letter)))
                .unwrap_or_default()
        })
        .collect()
}

fn hash(data: &[u8]) -> u64 {
    let (mut h1, mut h2) = (0_u32, 0_u32);
    let (blocks, tail) = data.as_chunks::<8>();
    for block in blocks {
        h1 ^= first(word(&block[..4]));
        h1 = h1
            .rotate_left(19)
            .wrapping_add(h2)
            .wrapping_mul(5)
            .wrapping_add(0x561c_cd1b);
        h2 ^= second(word(&block[4..]));
        h2 = h2
            .rotate_left(13)
            .wrapping_add(h1)
            .wrapping_mul(5)
            .wrapping_add(0x0bca_a747);
    }
    let (low, high) = tail.split_at(tail.len().min(4));
    h1 ^= first(word(low));
    h2 ^= second(word(high));
    // The algorithm takes the length modulo 2^32.
    let length = u32::try_from(data.len() & 0xffff_ffff).unwrap_or_default();
    h1 ^= length;
    h2 ^= length;
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    h1 = mixed(h1);
    h2 = mixed(h2);
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    (u64::from(h2) << 32) | u64::from(h1)
}

/// Up to four bytes as a little-endian number.
fn word(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .rev()
        .fold(0, |word, byte| (word << 8) | u32::from(*byte))
}

fn first(word: u32) -> u32 {
    word.wrapping_mul(C1).rotate_left(15).wrapping_mul(C2)
}

fn second(word: u32) -> u32 {
    word.wrapping_mul(C2).rotate_left(17).wrapping_mul(C1)
}

fn mixed(mut hash: u32) -> u32 {
    hash ^= hash >> 16;
    hash = hash.wrapping_mul(0x85eb_ca6b);
    hash ^= hash >> 13;
    hash = hash.wrapping_mul(0xc2b2_ae35);
    hash ^ (hash >> 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values of `uniqueString()` in the parameters file that Bicep CLI 0.50.24 builds with
    /// `bicep build-params`. They cover every length of the last block, and a last block whose
    /// bytes aren't ASCII.
    #[test]
    fn the_values_are_those_of_azures_expression_engine() {
        for (parts, expected) in [
            (&[""][..], "aaaaaaaaaaaaa"),
            (&["a"][..], "eveiun73364hy"),
            (&["ab"][..], "twldla3s3qb3q"),
            (&["abc"][..], "cgtzqvhu4i23s"),
            (&["abcd"][..], "2vkzoblxv4fya"),
            (&["abcde"][..], "5a3qs7ylzrs64"),
            (&["abcdef"][..], "rmkkamh3kazwq"),
            (&["abcdefg"][..], "logmp4qgzfm46"),
            (&["abcdefgh"][..], "q7ncvd5x2rx4e"),
            (&["abcdefghi"][..], "zignisl6otg3u"),
            (&["abcdefghij"][..], "s77tephpvrszy"),
            (&["abcdefghijk"][..], "zpyeg3yeec2n4"),
            (&["abcdefghijkl"][..], "h2323qhpep2mk"),
            (&["abcdefghijklm"][..], "drrqz7xt5wi54"),
            (&["abcdefghijklmn"][..], "mtnklesoylqx6"),
            (&["abcdefghijklmno"][..], "2j5jl7lcvuht4"),
            (&["abcdefghijklmnop"][..], "nf52qyvaxyvd2"),
            (&["abcdefghijklmnopq"][..], "2ahal3dpckrxy"),
            (&["fu"][..], "6rkxbspxjmsho"),
            (&["fubar"][..], "cj2xpqsiwjfne"),
            (&["fu", "bar"][..], "q5wxoscxs5j6k"),
            (&["a", "b", "c"][..], "gmauwwrtcq2xa"),
            (&["", "x"][..], "nlosci5xn523q"),
            (&["zzzzz"][..], "54ynifseigjkw"),
            (&["ZZZZZZ"][..], "nsjomqt2ltc3g"),
            (&["9999999"][..], "i6gpp3gl4nh42"),
            (&["é"][..], "5i6hbiqzwuby6"),
            (&["日本語テスト"][..], "drqo2wkqa32h4"),
            (
                &["aaaaaaaa-0000-4000-8000-000000000001", "rg-deploy"][..],
                "vjxf52zxly5rc",
            ),
            (
                &["/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/resourceGroups/rg-deploy"][..],
                "fuqhhiyingfd6",
            ),
            (
                &[
                    "/subscriptions/12345678-1234-1234-1234-123456789012/resourceGroups/my-rg",
                    "Microsoft.Storage/storageAccounts",
                ][..],
                "z22rah77jfqry",
            ),
            (
                &[
                    "/subscriptions/00000000-0000-0000-0000-000000000000",
                    "resource-id",
                ][..],
                "cwvxuqg24sifi",
            ),
        ] {
            assert_eq!(unique_string(parts), expected, "{parts:?}");
        }
    }
}
