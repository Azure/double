//! The source format a specification pack uses for a case's source. Other factory checks use the
//! same format so that every expected behavior traces to its source in one way.

use serde::{Deserialize, Serialize};

/// Where an expected behavior comes from. A versioned source names its release or commit.
/// Unversioned material, such as a web page, records the date it was retrieved and the relevant
/// text instead.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(
    untagged,
    deny_unknown_fields,
    expecting = "a source with location, license and either version or retrieved_on and content"
)]
pub enum Source {
    /// A source with a release or commit.
    Versioned {
        /// A URL, or a local path relative to the file that cites the source.
        location: Text,
        /// The license that covers the source.
        license: Text,
        /// The release or commit.
        version: Text,
    },
    /// Unversioned material, kept as retrieved.
    Retrieved {
        /// A URL, or a local path relative to the file that cites the source.
        location: Text,
        /// The license that covers the source.
        license: Text,
        /// The date the material was retrieved.
        retrieved_on: Date,
        /// The relevant text, as retrieved.
        content: Text,
    },
}

impl Source {
    /// The source's URL or local path.
    #[must_use]
    pub fn location(&self) -> &str {
        match self {
            Self::Versioned { location, .. } | Self::Retrieved { location, .. } => {
                location.as_str()
            }
        }
    }
}

/// Text that contains more than whitespace.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(try_from = "String")]
pub struct Text(String);

impl Text {
    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Text {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.trim().is_empty() {
            Err("expected nonblank text")
        } else {
            Ok(Self(value))
        }
    }
}

/// A calendar date written `YYYY-MM-DD`.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(try_from = "String")]
pub struct Date(String);

impl TryFrom<String> for Date {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let invalid = "expected calendar date YYYY-MM-DD";
        let mut parts = value.split('-');
        let mut number = |width| {
            let part = parts.next().ok_or(invalid)?;
            if part.len() != width || !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid);
            }
            part.parse::<u16>().map_err(|_parse_error| invalid)
        };
        let year = number(4)?;
        let month = number(2)?;
        let day = number(2)?;
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let days = match month {
            2 => 28 + u16::from(leap),
            4 | 6 | 9 | 11 => 30,
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            _ => return Err(invalid),
        };
        if parts.next().is_some() || !(1..=days).contains(&day) {
            return Err(invalid);
        }
        Ok(Self(value))
    }
}
