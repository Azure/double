//! `Documents_SearchPost` of the pinned `search.json`: a simple query over the searchable fields,
//! with a filter, an order, a field selection, a total count, and pages.
//!
//! Every result has an `@search.score` of 1, because Azure Double doesn't rank results.

use std::cmp::Ordering;

use azure_double_provider::http::StatusCode;
use azure_double_provider::{Response, response};
use azure_double_state::Store;
use serde_json::{Map, Value, json};

use crate::documents::project;
use crate::filter::Filter;
use crate::indexes::{Document, Index};
use crate::schema::{Field, Schema, is_unset};
use crate::text::Query;
use crate::values::Scalar;
use crate::wire::{API_VERSION, Problem};

/// The properties of a `SearchRequest` that the provider emulates.
const MODELED: &[&str] = &[
    "search",
    "searchFields",
    "searchMode",
    "queryType",
    "filter",
    "orderby",
    "select",
    "count",
    "skip",
    "top",
];

/// The number of results on a page when the request doesn't say, and at most.
/// [Service limits](https://learn.microsoft.com/azure/search/search-limits-quotas-capacity) and
/// [paging](https://learn.microsoft.com/azure/search/search-pagination-page-layout) give both.
const PAGE: usize = 50;
const LARGEST_PAGE: usize = 1000;
/// The most results that `search.json` lets a request skip.
const LARGEST_SKIP: usize = 100_000;
/// The most clauses an
/// [`orderby`](https://learn.microsoft.com/azure/search/search-query-odata-orderby) may have.
const CLAUSES: usize = 32;

/// The body of a search request.
struct Body(Map<String, Value>);

impl Body {
    fn read(body: &[u8]) -> Result<Self, Problem> {
        let Ok(Value::Object(body)) = serde_json::from_slice(body) else {
            return Err(Problem::Invalid(
                "The request body must be a JSON search request.".to_owned(),
            ));
        };
        match body
            .iter()
            .find(|(name, value)| !MODELED.contains(&name.as_str()) && !is_unset(value))
        {
            Some((name, _)) => Err(Problem::Unmodeled(format!("the search parameter {name}"))),
            None => Ok(Self(body)),
        }
    }

    /// What `read` makes of the property `name`, or `None` when it's absent or null.
    fn property<'a, T>(
        &'a self,
        name: &str,
        kind: &str,
        read: impl FnOnce(&'a Value) -> Option<T>,
    ) -> Result<Option<T>, Problem> {
        match self.0.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => read(value)
                .map(Some)
                .ok_or_else(|| Problem::Invalid(format!("{name} must be {kind}."))),
        }
    }

    fn text(&self, name: &str) -> Result<Option<&str>, Problem> {
        self.property(name, "a string", Value::as_str)
    }

    fn number(&self, name: &str) -> Result<Option<usize>, Problem> {
        self.property(name, "a whole number that isn't negative", |value| {
            usize::try_from(value.as_u64()?).ok()
        })
    }
}

/// A search request, read against the fields of an index.
struct Request<'a> {
    query: Query,
    search_fields: Vec<&'a Field>,
    /// Whether a document must hold every word of the query.
    all: bool,
    filter: Option<Filter>,
    /// The fields to order by, and whether each is descending.
    order: Vec<(&'a Field, bool)>,
    select: Vec<&'a Field>,
    count: bool,
    skip: usize,
    top: Option<usize>,
}

impl<'a> Request<'a> {
    fn read(body: &Body, schema: &'a Schema) -> Result<Self, Problem> {
        match body.text("queryType")? {
            None | Some("simple") => {}
            Some(other) => return Err(Problem::Unmodeled(format!("the query type {other}"))),
        }
        let all = match body.text("searchMode")? {
            None | Some("any") => false,
            Some("all") => true,
            Some(_) => {
                return Err(Problem::Invalid(
                    "searchMode must be any or all.".to_owned(),
                ));
            }
        };
        let filter = match body.text("filter")?.map(str::trim) {
            None | Some("") => None,
            Some(filter) => Some(Filter::read(filter, schema)?),
        };
        let skip = body.number("skip")?.unwrap_or_default();
        if skip > LARGEST_SKIP {
            return Err(Problem::Invalid(format!(
                "skip can't be greater than {LARGEST_SKIP}."
            )));
        }
        Ok(Self {
            query: Query::read(body.text("search")?.unwrap_or_default())?,
            search_fields: search_fields(body.text("searchFields")?, schema)?,
            all,
            filter,
            order: order(body.text("orderby")?, schema)?,
            select: schema.select(body.text("select")?)?,
            count: body
                .property("count", "true or false", Value::as_bool)?
                .unwrap_or_default(),
            skip,
            top: body.number("top")?,
        })
    }

    /// The documents of `index` that match, in order. Documents that the order leaves equal are
    /// ordered by their key.
    fn hits<'i>(&self, index: &'i Index) -> Vec<&'i Document> {
        let mut hits: Vec<&Document> = index
            .documents
            .values()
            .map(AsRef::as_ref)
            .filter(|document| {
                self.filter
                    .as_ref()
                    .is_none_or(|filter| filter.matches(document))
                    && self.query.matches(document, &self.search_fields, self.all)
            })
            .collect();
        hits.sort_by(|first, second| {
            self.order
                .iter()
                .map(|(field, descending)| {
                    let ordering = value(first, field).order(&value(second, field));
                    if *descending {
                        ordering.reverse()
                    } else {
                        ordering
                    }
                })
                .find(|ordering| ordering.is_ne())
                .unwrap_or(Ordering::Equal)
        });
        hits
    }
}

/// The value of `field` in `document`, read for comparison.
fn value(document: &Document, field: &Field) -> Scalar {
    document
        .get(&field.name)
        .map_or(Scalar::Null, |value| field.kind.primitive.read(value))
}

/// The fields that the comma-separated `names` give, or every searchable field.
fn search_fields<'a>(names: Option<&str>, schema: &'a Schema) -> Result<Vec<&'a Field>, Problem> {
    match names.map(str::trim) {
        None | Some("") => Ok(schema
            .fields
            .iter()
            .filter(|field| field.searchable)
            .collect()),
        Some(names) => names
            .split(',')
            .map(|name| {
                let field = schema.field(name.trim())?;
                field.require(field.searchable, "searchable")?;
                Ok(field)
            })
            .collect(),
    }
}

/// The fields that `orderby` names, and whether each is descending.
fn order<'a>(orderby: Option<&str>, schema: &'a Schema) -> Result<Vec<(&'a Field, bool)>, Problem> {
    let Some(orderby) = orderby.map(str::trim).filter(|orderby| !orderby.is_empty()) else {
        return Ok(Vec::new());
    };
    if orderby.contains('(') {
        return Err(Problem::Unmodeled("a function in orderby".to_owned()));
    }
    let clauses: Vec<&str> = orderby.split(',').collect();
    if clauses.len() > CLAUSES {
        return Err(Problem::expression(&format!(
            "orderby has more than {CLAUSES} clauses."
        )));
    }
    clauses
        .into_iter()
        .map(|clause| {
            let words: Vec<&str> = clause.split_whitespace().collect();
            let (name, descending) = match words.as_slice() {
                [name] | [name, "asc"] => (name, false),
                [name, "desc"] => (name, true),
                _ => {
                    return Err(Problem::expression(&format!(
                        "The orderby clause '{}' isn't a field with an optional asc or desc.",
                        clause.trim()
                    )));
                }
            };
            let field = schema.field(name)?;
            field.require(field.sortable, "sortable")?;
            Ok((field, descending))
        })
        .collect()
}

/// `Documents_SearchPost`: a page of the documents of the index `name` that the request in `body`
/// matches. `origin` is the listener's, which the link to the next page starts with.
pub(crate) fn search(
    indexes: &Store<Index>,
    name: &str,
    origin: &str,
    body: &[u8],
) -> Result<Response, Problem> {
    let entry = indexes.get(name).ok_or(Problem::NotFound)?;
    let body = Body::read(body)?;
    let request = Request::read(&body, &entry.value.schema)?;
    let hits = request.hits(&entry.value);
    let size = request.top.unwrap_or(PAGE).min(LARGEST_PAGE);
    let value: Vec<Value> = hits
        .iter()
        .skip(request.skip)
        .take(size)
        .map(|document| {
            let mut result = project(document, &request.select);
            result.insert("@search.score".to_owned(), json!(1.0));
            Value::Object(result)
        })
        .collect();

    let mut page = Map::new();
    if request.count {
        page.insert("@odata.count".to_owned(), Value::from(hits.len()));
    }
    page.insert("value".to_owned(), Value::Array(value));
    let remaining = request.top.map(|top| top - size);
    if hits.len() > request.skip + size && remaining != Some(0) {
        let mut next = body.0;
        next.insert("skip".to_owned(), Value::from(request.skip + size));
        if let Some(remaining) = remaining {
            next.insert("top".to_owned(), Value::from(remaining));
        }
        page.insert("@search.nextPageParameters".to_owned(), Value::Object(next));
        page.insert(
            "@odata.nextLink".to_owned(),
            Value::from(format!(
                "{origin}indexes('{name}')/docs/search.post.search?api-version={API_VERSION}"
            )),
        );
    }
    Ok(response::json(StatusCode::OK, &Value::Object(page)))
}
