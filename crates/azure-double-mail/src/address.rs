//! The check that an address is an email address, and the key an inbox is kept under.

use crate::MailError;

/// The most characters an address can have in lowercase. This is the mailbox's own limit on
/// Unicode characters. It isn't a count of the octets that Simple Mail Transfer Protocol (SMTP)
/// limits a path to.
const LONGEST: usize = 254;

/// Checks `text` as an email address given in `field`, and returns the key of its inbox: the
/// address without surrounding space, in lowercase.
///
/// Every check reads the key, not the text, because lowercasing can change an address's length,
/// so an address passes only if its key does. The key is also a valid address whose key is
/// itself, so a key finds its inbox again and an export that holds it imports back.
pub(crate) fn key(field: &'static str, text: &str) -> Result<String, MailError> {
    let invalid = |reason: &'static str| MailError::InvalidAddress {
        field,
        address: text.to_owned(),
        reason,
    };
    let address = text.trim().to_lowercase();
    if address.is_empty() {
        return Err(invalid("it is empty"));
    }
    if address.chars().count() > LONGEST {
        return Err(invalid("it is longer than 254 characters"));
    }
    if address.chars().any(is_forbidden) {
        return Err(invalid("it has a character that an address can't have"));
    }
    let Some((name, domain)) = address.split_once('@') else {
        return Err(invalid("it has no '@'"));
    };
    if domain.contains('@') {
        return Err(invalid("it has more than one '@'"));
    }
    if name.is_empty() {
        return Err(invalid("nothing comes before the '@'"));
    }
    if domain.is_empty() {
        return Err(invalid("nothing comes after the '@'"));
    }
    if domain.split('.').any(str::is_empty) {
        return Err(invalid("its domain has an empty label"));
    }
    Ok(address)
}

/// Whether an address can't contain `character`: space, a control character, or one of the
/// characters that set a display name, a group, or a quoted string apart from the address.
fn is_forbidden(character: char) -> bool {
    character.is_whitespace()
        || character.is_control()
        || matches!(
            character,
            '(' | ')' | '<' | '>' | '[' | ']' | ':' | ';' | ',' | '\\' | '"'
        )
}

#[cfg(test)]
mod tests {
    use super::{LONGEST, key};

    fn reason(text: &str) -> &'static str {
        match key("to", text) {
            Err(crate::MailError::InvalidAddress { reason, .. }) => reason,
            other => panic!("expected an invalid address, got {other:?}"),
        }
    }

    #[test]
    fn a_key_is_the_trimmed_address_in_lowercase() {
        assert_eq!(
            key("to", "  Alex.Lee@Contoso.Example "),
            Ok("alex.lee@contoso.example".to_owned())
        );
    }

    #[test]
    fn an_address_needs_one_at_sign_between_a_name_and_a_domain() {
        assert_eq!(reason(""), "it is empty");
        assert_eq!(reason("   "), "it is empty");
        assert_eq!(reason("alex"), "it has no '@'");
        assert_eq!(reason("a@b@contoso.example"), "it has more than one '@'");
        assert_eq!(reason("@contoso.example"), "nothing comes before the '@'");
        assert_eq!(reason("alex@"), "nothing comes after the '@'");
    }

    #[test]
    fn the_domain_has_no_empty_label() {
        assert_eq!(reason("alex@.example"), "its domain has an empty label");
        assert_eq!(reason("alex@contoso."), "its domain has an empty label");
        assert_eq!(
            reason("alex@contoso..example"),
            "its domain has an empty label"
        );
    }

    #[test]
    fn an_address_has_no_space_control_or_display_name_characters() {
        assert_eq!(
            reason("alex lee@contoso.example"),
            "it has a character that an address can't have"
        );
        assert_eq!(
            reason("Alex <alex@contoso.example>"),
            "it has a character that an address can't have"
        );
        assert_eq!(
            reason("alex\n@contoso.example"),
            "it has a character that an address can't have"
        );
    }

    #[test]
    fn an_address_is_at_most_254_characters() {
        let name = "a".repeat(LONGEST - "@contoso.example".len());
        assert_eq!(
            key("to", &format!("{name}@contoso.example")),
            Ok(format!("{name}@contoso.example"))
        );
        assert_eq!(
            reason(&format!("{name}a@contoso.example")),
            "it is longer than 254 characters"
        );
    }

    #[test]
    fn the_key_of_any_single_character_address_is_its_own_key() {
        for character in char::MIN..=char::MAX {
            let address = format!("{character}@contoso.example");
            if let Ok(canonical) = key("to", &address) {
                assert_eq!(
                    key("to", &canonical).as_deref(),
                    Ok(canonical.as_str()),
                    "U+{:04X} gives a key that isn't its own key",
                    u32::from(character)
                );
            }
        }
    }
}
