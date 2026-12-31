//! Which text a recording may hold.
//!
//! A recording goes into a public repository, so it may hold no secret and no identifier. A value
//! that the run knows is looked for in the encodings a message can use. A value that the run doesn't
//! know, such as a signature or an ID that Azure made up, is recognized by its form, and a recording
//! may hold it only if the suite's rules list it.

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use base64::alphabet;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::{DecodePaddingMode, general_purpose::STANDARD};
use percent_encoding::percent_decode_str;
use regex::{Captures, Regex};

/// How many encodings can be around a value, such as Base64 in percent-encoded text.
const DEPTH: usize = 3;

/// Decodes a part of a longer text, whose last bits can belong to what follows it.
const LENIENT: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_allow_trailing_bits(true)
        .with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a pattern of this file is a regular expression")
}

/// Finds a private value in a text.
#[derive(Debug)]
pub struct Search {
    /// Characters that can be Base64.
    encoded: Regex,
    /// Characters that can be bytes in hexadecimal.
    hexadecimal: Regex,
    json_escape: Regex,
    xml_escape: Regex,
    /// The forms of a secret or an identifier, each with what it is.
    forms: Vec<(Regex, &'static str)>,
    /// The host of an address.
    host: Regex,
    /// A word that can be Base64, with its padding.
    word: Regex,
    /// Hexadecimal digits of one case that are too long for a word.
    long_hexadecimal: Regex,
}

impl Default for Search {
    fn default() -> Self {
        Self::new()
    }
}

impl Search {
    /// Compiles the patterns.
    ///
    /// # Panics
    ///
    /// Never, because the patterns are constant and a test compiles them.
    #[must_use]
    pub fn new() -> Self {
        Self {
            encoded: pattern("[A-Za-z0-9+/_-]{8,}"),
            hexadecimal: pattern("[0-9A-Fa-f]{8,}"),
            json_escape: pattern(r#"\\(?:u([0-9A-Fa-f]{4})|([/"\\])|[bfnrt])"#),
            xml_escape: pattern("&(?:#x([0-9A-Fa-f]{1,6})|#([0-9]{1,7})|(amp|lt|gt|quot|apos));"),
            forms: [
                (
                    r"(?i)[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}",
                    "a GUID",
                ),
                (r"(?:[0-9]{1,3}\.){3}[0-9]{1,3}", "an IP address"),
                (
                    r"(?i)[0-9a-f]{1,4}(?::[0-9a-f]{0,4}){3,}|[0-9a-f]{2,4}::[0-9a-f]{0,4}",
                    "an IP address",
                ),
                // A domain starts with a letter or a digit, `[` before an IP address, or a placeholder.
                (r"[^\s@]+@[\p{L}\p{N}\[{][^\s@]*", "an email address"),
                // Any name with dots, because an internal network can use any ending.
                (
                    r"(?i)[a-z0-9_-]+(?:\.[a-z0-9_-]+)*\.(?:xn--[a-z0-9-]+|[a-z]{2,})\b",
                    "a host name",
                ),
            ]
            .map(|(form, name)| (pattern(form), name))
            .into(),
            host: pattern("://([^/?#\"'<>\\s{}]+)"),
            word: pattern("[A-Za-z0-9+/_-]{6,}={0,2}"),
            long_hexadecimal: pattern("[0-9a-f]{12,}|[0-9A-F]{12,}"),
        }
    }

    /// Whether `text` holds `value` in any case, as it is or in percent-encoding, a JSON or XML
    /// escape, Base64, or hexadecimal, also one inside another.
    #[must_use]
    pub fn holds(&self, text: &str, value: &str) -> bool {
        if value.is_empty() {
            return false;
        }
        let mut forms = vec![value.to_ascii_lowercase().into_bytes()];
        // A key is Base64 itself, and can appear without its padding, in the URL alphabet, or
        // decoded.
        let bare = value.trim_end_matches('=');
        if bare.len() >= 16 {
            forms.push(bare.to_ascii_lowercase().into_bytes());
            forms.push(
                bare.replace('+', "-")
                    .replace('/', "_")
                    .to_ascii_lowercase()
                    .into_bytes(),
            );
            if let Ok(key) = STANDARD.decode(value)
                && key.len() >= 16
            {
                forms.push(key.to_ascii_lowercase());
            }
        }
        let mut seen = BTreeSet::new();
        let mut texts = vec![text.as_bytes().to_vec()];
        for _ in 0..=DEPTH {
            let mut next = Vec::new();
            for text in texts {
                let lower = text.to_ascii_lowercase();
                if forms.iter().any(|form| contains(&lower, form)) {
                    return true;
                }
                let decoded = self.decodings(&String::from_utf8_lossy(&text));
                next.extend(decoded.into_iter().filter(|text| seen.insert(text.clone())));
            }
            texts = next;
        }
        false
    }

    /// What `text` can stand for: itself without its escapes, itself without what can separate the
    /// parts of a value, such as line breaks in Base64 or the zero bytes of UTF-16, and each part of
    /// it that can be Base64 or hexadecimal, decoded.
    fn decodings(&self, text: &str) -> Vec<Vec<u8>> {
        let separates = |char: char| char.is_whitespace() || matches!(char, '\0' | '-' | ',' | ':');
        let mut found = vec![
            self.unescaped(text).into_bytes(),
            text.replace(separates, "").into_bytes(),
        ];
        for part in self.encoded.find_iter(text) {
            let part = part.as_str().replace('-', "+").replace('_', "/");
            // The encoded value can start after other characters of the same alphabet.
            for start in 0..4 {
                let part = &part[start..];
                // One character more than whole groups can't be Base64.
                let whole = part.len() - usize::from(part.len() % 4 == 1);
                found.extend(LENIENT.decode(&part[..whole]));
            }
        }
        for part in self.hexadecimal.find_iter(text) {
            for start in 0..2 {
                found.push(
                    part.as_str().as_bytes()[start..]
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .filter_map(|pair| {
                            u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()
                        })
                        .collect(),
                );
            }
        }
        found
    }

    /// `text` without its percent-encoding and its JSON and XML escapes.
    fn unescaped(&self, text: &str) -> String {
        let character = |code: &str, radix: u32| {
            u32::from_str_radix(code, radix)
                .ok()
                .and_then(char::from_u32)
                .map(String::from)
        };
        let text = percent_decode_str(text).decode_utf8_lossy();
        let text = self.json_escape.replace_all(&text, |part: &Captures<'_>| {
            match (part.get(1), part.get(2)) {
                (Some(code), _) => character(code.as_str(), 16).unwrap_or_default(),
                (_, Some(same)) => same.as_str().to_owned(),
                // A line break or a tab, which can separate the parts of a value.
                _ => " ".to_owned(),
            }
        });
        self.xml_escape
            .replace_all(&text, |part: &Captures<'_>| {
                let code = |group: usize, radix| {
                    part.get(group)
                        .and_then(|code| character(code.as_str(), radix))
                };
                code(1, 16).or_else(|| code(2, 10)).unwrap_or_else(|| {
                    match part.get(3).map(|name| name.as_str()) {
                        Some("amp") => "&".to_owned(),
                        Some("lt") => "<".to_owned(),
                        Some("gt") => ">".to_owned(),
                        Some("quot") => "\"".to_owned(),
                        Some("apos") => "'".to_owned(),
                        _ => String::new(),
                    }
                })
            })
            .into_owned()
    }

    /// What a part of `text` looks like, when it can be a secret or an identifier and `fixed`
    /// doesn't have it. The answer doesn't hold that part.
    #[must_use]
    pub fn suspicious(&self, text: &str, fixed: &BTreeMap<String, String>) -> Option<&'static str> {
        let unknown = |part: &str| !fixed.contains_key(part);
        let mut text = text.to_owned();
        for _ in 0..=DEPTH {
            for (form, name) in &self.forms {
                if form.find_iter(&text).any(|part| unknown(part.as_str())) {
                    return Some(name);
                }
            }
            if self.host.captures_iter(&text).any(|part| unknown(&part[1])) {
                return Some("a host name");
            }
            if self
                .word
                .find_iter(&text)
                .any(|part| self.opaque(part.as_str()) && unknown(part.as_str()))
            {
                return Some("an encoded value");
            }
            let next = self.unescaped(&text);
            if next == text {
                break;
            }
            text = next;
        }
        None
    }

    /// Whether a run of Base64 characters looks like a value that a program made up, and not like
    /// words: padded Base64 with a digit or a symbol, or 20 characters of it with letters of both
    /// cases, 12 hexadecimal digits, or 16 letters and digits of both cases.
    fn opaque(&self, text: &str) -> bool {
        let digit = |text: &str| text.bytes().any(|byte| byte.is_ascii_digit());
        let both_cases = |text: &str| {
            text.bytes().any(|byte| byte.is_ascii_lowercase())
                && text.bytes().any(|byte| byte.is_ascii_uppercase())
        };
        let bare = text.trim_end_matches('=');
        if bare.len() < text.len()
            && text.len().is_multiple_of(4)
            && (digit(bare) || bare.contains('+') || text.len() >= 20 && both_cases(bare))
        {
            return true;
        }
        if self
            .long_hexadecimal
            .find_iter(bare)
            .any(|part| digit(part.as_str()))
        {
            return true;
        }
        bare.split(['+', '/', '_', '-'])
            .any(|part| part.len() >= 16 && digit(part) && both_cases(part))
    }
}

fn contains(text: &[u8], part: &[u8]) -> bool {
    text.windows(part.len()).any(|window| window == part)
}
