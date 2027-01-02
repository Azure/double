//! The link from one page of a list to the next: a query field whose value names the last item of a
//! page, so that the next page starts after it.

use crate::resources::decode as percent_decode;
use crate::{Call, Host};

/// The name and value of one `&`-separated query field, percent-decoded.
///
/// A field without `=` has an empty value. Use it where `%24top` means `$top`. Resource Manager
/// reads `api-version` as the request sent it instead.
#[must_use]
pub fn field(field: &str) -> (String, String) {
    let (name, value) = field.split_once('=').unwrap_or((field, ""));
    (percent_decode(name), percent_decode(value))
}

/// The link to the page after the item `last`: the request's path and query on `host`, without the
/// fields whose name, as the request sent it, `is_cursor` accepts, and a field `cursor` for `last`.
///
/// `is_cursor` accepts exactly the names the list reads its cursor from, so that no earlier cursor
/// survives and every other field does.
#[must_use]
pub fn next_link(
    call: &Call<'_>,
    host: Host,
    cursor: &str,
    is_cursor: impl Fn(&str) -> bool,
    last: &str,
) -> String {
    let uri = call.request.uri();
    let mut query: Vec<&str> = uri
        .query()
        .unwrap_or_default()
        .split('&')
        .filter(|sent| !is_cursor(sent.split_once('=').map_or(*sent, |(name, _)| name)))
        .collect();
    let position = format!("{cursor}={}", encode(last));
    query.push(&position);
    format!(
        "{}{}?{}",
        call.origins
            .get(host)
            .unwrap_or_default()
            .trim_end_matches('/'),
        uri.path(),
        query.join("&")
    )
}

/// `text` as lowercase hexadecimal bytes, so that an item's name travels in a query unescaped.
#[must_use]
pub fn encode(text: &str) -> String {
    use std::fmt::Write as _;
    text.bytes().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

/// The text that [`encode`] encoded, or `None` if `hex` isn't such an encoding: an even number of
/// lowercase hexadecimal digits that spell UTF-8.
#[must_use]
pub fn decode(hex: &str) -> Option<String> {
    if !hex.len().is_multiple_of(2)
        || !hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return None;
    }
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(hex.get(index..index + 2)?, 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_reads_back_and_other_text_does_not() {
        for text in ["", "A/www", "caf\u{e9}"] {
            assert_eq!(decode(&encode(text)).as_deref(), Some(text));
        }
        for refused in ["a", "zz", "6A", "ff", "\u{e9}"] {
            assert_eq!(decode(refused), None, "{refused}");
        }
    }

    #[test]
    fn a_field_is_percent_decoded() {
        for (sent, name, value) in [
            ("%24top=1", "$top", "1"),
            ("a=b=c", "a", "b=c"),
            ("a", "a", ""),
            ("", "", ""),
        ] {
            assert_eq!(field(sent), (name.to_owned(), value.to_owned()), "{sent}");
        }
    }
}
