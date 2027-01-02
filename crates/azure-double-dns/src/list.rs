//! The pages of a zone or record set list: the query parameters a list takes, and the link from one
//! page to the next.

use azure_double_provider::http::StatusCode;
use azure_double_provider::{Call, Host, Request, paging};
use serde_json::{Value, json};

use crate::{Answer, Operation};

/// The query parameter that gives the most items a list's page holds.
const TOP: &str = "$top";

/// The query parameter that keeps the record sets whose names end with a dot and its value.
const SUFFIX: &str = "$recordsetnamesuffix";

/// The query parameter in a list's `nextLink` that says where the next page starts, which the
/// [`ListRecordSetsByZone`](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/examples/ListRecordSetsByZone.json)
/// example names. Its value is Azure Double's own.
const CURSOR: &str = "$skipToken";

/// The items on a page when the request sends no `$top`, by the parameter's description in the
/// specification.
const PAGE: usize = 100;

impl Operation<'_> {
    /// The query parameters the operation takes besides `api-version`.
    pub(crate) fn parameters(self) -> &'static [&'static str] {
        match self {
            Self::ListGroupZones { .. } | Self::ListZones { .. } => &[TOP, CURSOR],
            Self::ListRecords { .. }
            | Self::ListAllRecords { .. }
            | Self::ListRecordsByType { .. } => &[TOP, SUFFIX, CURSOR],
            _ => &[],
        }
    }
}

/// Azure Double's `501` for a query parameter other than `api-version` and the ones in `served`.
pub(crate) fn refuse_query(request: &Request, served: &[&str]) -> Result<(), Answer> {
    request
        .uri()
        .query()
        .unwrap_or_default()
        .split('&')
        .map(|field| paging::field(field).0)
        .find(|name| {
            !name.is_empty()
                && !name.eq_ignore_ascii_case("api-version")
                && !served.iter().any(|served| name.eq_ignore_ascii_case(served))
        })
        .map_or(Ok(()), |name| {
            Err(Answer::unsupported(&format!(
                "Azure Double doesn't implement the query parameter {name} for this Azure DNS operation."
            )))
        })
}

/// The one value of the query parameter `name`, in any letter case, or Azure Double's `501` for a
/// parameter sent more than once.
fn parameter(request: &Request, name: &str) -> Result<Option<String>, Answer> {
    let mut values = request
        .uri()
        .query()
        .unwrap_or_default()
        .split('&')
        .map(paging::field)
        .filter(|(sent, _)| sent.eq_ignore_ascii_case(name))
        .map(|(_, value)| value);
    let value = values.next();
    if values.next().is_some() {
        return Err(Answer::unsupported(&format!(
            "Azure Double doesn't implement more than one {name}."
        )));
    }
    Ok(value)
}

/// The page of a list that a request asks for.
#[derive(Debug)]
pub(crate) struct Page {
    /// The most items it holds.
    top: usize,
    /// The ending of the keys it keeps, when the request sent a `$recordsetnamesuffix`.
    suffix: Option<String>,
    /// The key of the last item on the page before it.
    after: Option<String>,
}

impl Page {
    /// Reads the page of a list whose keys start with `prefix` and satisfy `is_key`. No source shows
    /// Azure DNS's answer to a `$top` that isn't a positive `int32` in decimal digits, an empty
    /// suffix, or a `$skipToken` that doesn't name a position in such a list, so each gets Azure
    /// Double's `501`. A position needs no item there, since a write can remove the item a link
    /// names.
    pub(crate) fn of(
        request: &Request,
        prefix: &str,
        is_key: impl Fn(&str) -> bool,
    ) -> Result<Self, Answer> {
        let top = parameter(request, TOP)?.map_or(Ok(PAGE), |top| {
            top.parse::<i32>()
                .ok()
                .filter(|number| *number > 0 && !top.starts_with('+'))
                .and_then(|top| usize::try_from(top).ok())
                .ok_or_else(|| {
                    Answer::unsupported(
                        "Azure Double doesn't implement a $top that isn't an integer from 1 to 2147483647.",
                    )
                })
        })?;
        let suffix = match parameter(request, SUFFIX)? {
            Some(suffix) if suffix.is_empty() => {
                return Err(Answer::unsupported(
                    "Azure Double doesn't implement an empty $recordsetnamesuffix.",
                ));
            }
            suffix => suffix.map(|suffix| format!(".{}", suffix.to_ascii_lowercase())),
        };
        let after = match parameter(request, CURSOR)? {
            None => None,
            Some(cursor) => Some(
                paging::decode(&cursor)
                    .filter(|key| key.starts_with(prefix) && is_key(key))
                    .ok_or_else(|| {
                        Answer::unsupported(
                            "Azure Double doesn't implement a $skipToken that doesn't name a position in the list, as the ones in a nextLink do.",
                        )
                    })?,
            ),
        };
        Ok(Self { top, suffix, after })
    }

    /// Answers the page of `items`, which come in the order of their keys, each written by
    /// `document`. A page with more items after it has a `nextLink`. The next page starts after
    /// the last key of this one, so a write between the two repeats no item and skips none that
    /// stays.
    pub(crate) fn answer<'a, T: 'a>(
        &self,
        call: &Call<'_>,
        items: impl Iterator<Item = (&'a str, &'a T)>,
        document: impl Fn(&T) -> Value,
    ) -> Answer {
        let mut items = items
            .filter(|(key, _)| self.after.as_deref().is_none_or(|after| *key > after))
            .filter(|(key, _)| {
                self.suffix
                    .as_deref()
                    .is_none_or(|suffix| key.ends_with(suffix))
            })
            .peekable();
        let mut last = "";
        let mut value = Vec::new();
        while value.len() < self.top {
            let Some((key, item)) = items.next() else {
                break;
            };
            last = key;
            value.push(document(item));
        }
        let mut body = json!({ "value": value });
        if items.peek().is_some() {
            let link = paging::next_link(
                call,
                Host::ResourceManager,
                CURSOR,
                |name| paging::field(name).0.eq_ignore_ascii_case(CURSOR),
                last,
            );
            body["nextLink"] = link.into();
        }
        Answer::json(StatusCode::OK, body)
    }
}

#[cfg(test)]
mod tests {
    use azure_double_provider::{Bytes, http};

    use super::*;
    use crate::records;

    fn request(query: &str) -> Request {
        http::Request::builder()
            .uri(format!("/zones{query}"))
            .body(Bytes::new())
            .expect("a request")
    }

    #[test]
    fn a_query_parameter_the_operation_does_not_take_is_refused() {
        for (query, served) in [
            ("", &[][..]),
            ("?", &[]),
            ("?api-version=2018-05-01", &[]),
            ("?API-Version=2018-05-01&", &[]),
            ("?%24top=1&$Top=1", &[TOP]),
        ] {
            assert!(refuse_query(&request(query), served).is_ok(), "{query}");
        }
        for (query, served) in [
            ("?api-version=2018-05-01&$top=1", &[][..]),
            ("?%24top=1", &[SUFFIX]),
            ("?$recordsetnamesuffix=a", &[TOP, CURSOR]),
            ("?expand", &[TOP]),
        ] {
            assert!(refuse_query(&request(query), served).is_err(), "{query}");
        }
    }

    fn read_page(query: &str, prefix: &str) -> Result<Page, Answer> {
        Page::of(&request(query), prefix, |key| {
            records::is_key(key, "contoso.example")
        })
    }

    #[test]
    fn a_page_reads_its_size_suffix_and_position() {
        let page = read_page("?api-version=2018-05-01", "A/").expect("a page");
        assert_eq!((page.top, page.suffix, page.after), (PAGE, None, None));
        let query = format!(
            "?%24TOP=2147483647&$recordsetnamesuffix=Dev%2Eeu&$skiptoken={}",
            paging::encode("A/www")
        );
        let page = read_page(&query, "A/").expect("a page");
        assert_eq!(page.top, 2_147_483_647);
        assert_eq!(page.suffix.as_deref(), Some(".dev.eu"));
        assert_eq!(page.after.as_deref(), Some("A/www"));
    }

    #[test]
    fn a_page_refuses_values_no_source_covers() {
        let other = format!("?$skipToken={}", paging::encode("MX/www"));
        let bare = format!("?$skipToken={}", paging::encode("A/"));
        for query in [
            "?$top",
            "?$top=",
            "?$top=0",
            "?$top=-1",
            "?$top=ten",
            "?$top=1.5",
            "?$top=%2B5",
            "?$top=2147483648",
            "?$top=1&%24top=1",
            "?$recordsetnamesuffix=",
            "?$recordsetnamesuffix=a&$recordsetnamesuffix=b",
            "?$skipToken=",
            "?$skipToken=zz",
            "?$skipToken=QS93d3c=",
            &other,
            &bare,
        ] {
            let refused = read_page(query, "A/").expect_err(query);
            assert_eq!(
                refused.response().status(),
                StatusCode::NOT_IMPLEMENTED,
                "{query}"
            );
        }
        for key in ["zz", "a/www", "DS/www", "A/", "A/WWW", "A/w w", "A/a/b"] {
            let query = format!("?$skipToken={}", paging::encode(key));
            assert!(read_page(&query, "").is_err(), "{key}");
        }
        for key in ["A/www", "NS/@", "PTR/1", "TXT/*.dev"] {
            let query = format!("?$skipToken={}", paging::encode(key));
            assert!(read_page(&query, "").is_ok(), "{key}");
        }
    }
}
