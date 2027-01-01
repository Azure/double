//! Filters: the part of the
//! [OData `$filter` syntax](https://learn.microsoft.com/azure/search/search-query-odata-filter)
//! that compares fields with constants, combines comparisons with `and`, `or`, `not`, and
//! parentheses, and calls
//! [`search.in`](https://learn.microsoft.com/azure/search/search-query-odata-search-in-function).

use std::cmp::Ordering;

use serde_json::{Number, Value};

use crate::indexes::Document;
use crate::schema::{Field, Schema};
use crate::values::{Primitive, Scalar, instant};
use crate::wire::Problem;

/// How many `not` operators and parentheses a filter may nest, so that reading one can't exhaust
/// the stack.
const DEPTH: usize = 100;

/// One token of a filter.
#[derive(Clone, Debug, PartialEq)]
enum Token {
    /// A name or an operator, such as `Rating`, `eq`, or `search.in`.
    Word(String),
    /// A quoted string, without its quotes.
    Text(String),
    /// A number or an instant.
    Literal(String),
    Open,
    Close,
    Comma,
}

/// A comparison operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operator {
    Equal,
    NotEqual,
    Greater,
    GreaterOrEqual,
    Less,
    LessOrEqual,
}

impl Operator {
    fn find(word: &str) -> Option<Self> {
        Some(match word {
            "eq" => Self::Equal,
            "ne" => Self::NotEqual,
            "gt" => Self::Greater,
            "ge" => Self::GreaterOrEqual,
            "lt" => Self::Less,
            "le" => Self::LessOrEqual,
            _ => return None,
        })
    }

    /// Whether two values that compare as `ordering` satisfy the operator. Values that don't
    /// order, such as null and a number, are only unequal.
    fn holds(self, ordering: Option<Ordering>) -> bool {
        match self {
            Self::Equal => ordering == Some(Ordering::Equal),
            Self::NotEqual => ordering != Some(Ordering::Equal),
            Self::Greater => ordering == Some(Ordering::Greater),
            Self::GreaterOrEqual => ordering.is_some_and(Ordering::is_ge),
            Self::Less => ordering == Some(Ordering::Less),
            Self::LessOrEqual => ordering.is_some_and(Ordering::is_le),
        }
    }
}

/// A filter that was read against the fields of an index.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Filter {
    All(Vec<Filter>),
    Any(Vec<Filter>),
    Not(Box<Filter>),
    Constant(bool),
    Compare {
        field: String,
        primitive: Primitive,
        operator: Operator,
        literal: Scalar,
    },
    In {
        field: String,
        values: Vec<String>,
    },
}

impl Filter {
    /// Reads `filter` against the fields of `schema`.
    pub(crate) fn read(filter: &str, schema: &Schema) -> Result<Self, Problem> {
        let mut parser = Parser {
            tokens: tokens(filter)?,
            at: 0,
            depth: 0,
            schema,
        };
        let filter = parser.any()?;
        match parser.next() {
            None => Ok(filter),
            Some(_) => Err(Problem::expression("The filter has text after its end.")),
        }
    }

    /// Whether `document` satisfies the filter.
    pub(crate) fn matches(&self, document: &Document) -> bool {
        match self {
            Self::All(filters) => filters.iter().all(|filter| filter.matches(document)),
            Self::Any(filters) => filters.iter().any(|filter| filter.matches(document)),
            Self::Not(filter) => !filter.matches(document),
            Self::Constant(value) => *value,
            Self::In { field, values } => document
                .get(field)
                .and_then(Value::as_str)
                .is_some_and(|value| values.iter().any(|one| one == value)),
            Self::Compare {
                field,
                primitive,
                operator,
                literal,
            } => {
                let value = document
                    .get(field)
                    .map_or(Scalar::Null, |value| primitive.read(value));
                operator.holds(value.compare(literal))
            }
        }
    }
}

/// Splits `filter` into tokens.
fn tokens(filter: &str) -> Result<Vec<Token>, Problem> {
    let mut tokens = Vec::new();
    let mut rest = filter.trim_start();
    while let Some(first) = rest.chars().next() {
        let (token, length) = match first {
            '(' => (Token::Open, 1),
            ')' => (Token::Close, 1),
            ',' => (Token::Comma, 1),
            '\'' => quoted(rest)?,
            _ => {
                let length = rest
                    .find(|next: char| next.is_whitespace() || "(),'".contains(next))
                    .unwrap_or(rest.len());
                let word = rest[..length].to_owned();
                let token = if first.is_ascii_digit() || first == '-' {
                    Token::Literal(word)
                } else {
                    Token::Word(word)
                };
                (token, length)
            }
        };
        tokens.push(token);
        rest = rest[length..].trim_start();
    }
    Ok(tokens)
}

/// The string literal that `rest` starts with, in which two quotes stand for one, and its length
/// with the quotes.
fn quoted(rest: &str) -> Result<(Token, usize), Problem> {
    let mut text = String::new();
    let mut at = 1;
    while let Some(length) = rest[at..].find('\'') {
        text.push_str(&rest[at..at + length]);
        at += length + 1;
        if !rest[at..].starts_with('\'') {
            return Ok((Token::Text(text), at));
        }
        text.push('\'');
        at += 1;
    }
    Err(Problem::expression(
        "A string literal has no closing quote.",
    ))
}

struct Parser<'a> {
    tokens: Vec<Token>,
    at: usize,
    depth: usize,
    schema: &'a Schema,
}

impl<'a> Parser<'a> {
    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        token
    }

    /// Takes the next token when it's `token`.
    fn take(&mut self, token: &Token) -> bool {
        let found = self.tokens.get(self.at) == Some(token);
        self.at += usize::from(found);
        found
    }

    fn take_word(&mut self, word: &str) -> bool {
        self.take(&Token::Word(word.to_owned()))
    }

    fn expect(&mut self, token: &Token, name: &str) -> Result<(), Problem> {
        if self.take(token) {
            Ok(())
        } else {
            Err(Problem::expression(&format!("{name} is expected.")))
        }
    }

    /// The comparison operator that comes next, if one does.
    fn operator(&self) -> Option<Operator> {
        match self.tokens.get(self.at) {
            Some(Token::Word(word)) => Operator::find(word),
            _ => None,
        }
    }

    fn any(&mut self) -> Result<Filter, Problem> {
        let mut filters = vec![self.all()?];
        while self.take_word("or") {
            filters.push(self.all()?);
        }
        Ok(Filter::Any(filters))
    }

    fn all(&mut self) -> Result<Filter, Problem> {
        let mut filters = vec![self.term()?];
        while self.take_word("and") {
            filters.push(self.term()?);
        }
        Ok(Filter::All(filters))
    }

    /// A comparison, or an expression that is true or false by itself.
    fn term(&mut self) -> Result<Filter, Problem> {
        if let Some(Token::Word(name)) = self.tokens.get(self.at).cloned()
            && !is_reserved(&name)
        {
            self.at += 1;
            let field = self.field(&name)?;
            return match self.operator() {
                Some(operator) => {
                    self.at += 1;
                    self.comparison(field, operator)
                }
                None => flag(field),
            };
        }
        let filter = self.operand()?;
        if self.operator().is_some() {
            return Err(Problem::Unmodeled(
                "a filter comparison whose left side isn't a field".to_owned(),
            ));
        }
        Ok(filter)
    }

    /// What `not` applies to, which binds tighter than a comparison: a Boolean field, a constant,
    /// a function, or an expression in parentheses.
    fn operand(&mut self) -> Result<Filter, Problem> {
        match self.next() {
            Some(Token::Open) => {
                let filter = self.nested(Self::any)?;
                self.expect(&Token::Close, "A closing parenthesis")?;
                Ok(filter)
            }
            Some(Token::Word(word)) => match word.as_str() {
                "not" => Ok(Filter::Not(Box::new(self.nested(Self::operand)?))),
                "true" => Ok(Filter::Constant(true)),
                "false" => Ok(Filter::Constant(false)),
                "search.in" => self.search_in(),
                name => flag(self.field(name)?),
            },
            Some(Token::Text(_) | Token::Literal(_)) => Err(Problem::Unmodeled(
                "a filter that starts a comparison with a constant".to_owned(),
            )),
            Some(Token::Close | Token::Comma) | None => Err(Problem::expression(
                "A comparison, search.in, or a parenthesized expression is expected.",
            )),
        }
    }

    /// Reads a part one level deeper.
    fn nested(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<Filter, Problem>,
    ) -> Result<Filter, Problem> {
        if self.depth == DEPTH {
            return Err(Problem::expression("The filter nests too deeply."));
        }
        self.depth += 1;
        let filter = read(self);
        self.depth -= 1;
        filter
    }

    /// The single-valued, filterable field `name`.
    fn field(&self, name: &str) -> Result<&'a Field, Problem> {
        if name.starts_with("geo.")
            || name.starts_with("search.")
            || name.ends_with("/any")
            || name.ends_with("/all")
        {
            return Err(Problem::Unmodeled(format!("{name} in a filter")));
        }
        if matches!(name, "null" | "NaN" | "INF") {
            return Err(Problem::Unmodeled(
                "a filter that starts a comparison with a constant".to_owned(),
            ));
        }
        let field = self.schema.field(name)?;
        field.require(field.filterable, "filterable")?;
        if field.kind.collection {
            return Err(Problem::expression(&format!(
                "The collection field '{name}' can't be compared with a single value."
            )));
        }
        Ok(field)
    }

    /// The comparison of `field` with the constant that comes next.
    fn comparison(&mut self, field: &Field, operator: Operator) -> Result<Filter, Problem> {
        let primitive = field.kind.primitive;
        let literal = self.literal()?;
        if !primitive.compares_with(&literal) {
            return Err(Problem::expression(&format!(
                "The constant's type doesn't match the type of the field '{}', {}.",
                field.name,
                field.kind.name()
            )));
        }
        if !matches!(operator, Operator::Equal | Operator::NotEqual) {
            if literal == Scalar::Null {
                return Err(Problem::expression("Null compares only with eq and ne."));
            }
            if primitive == Primitive::Boolean {
                return Err(Problem::Unmodeled(
                    "the order of Boolean values in a filter".to_owned(),
                ));
            }
        }
        Ok(Filter::Compare {
            field: field.name.clone(),
            primitive,
            operator,
            literal,
        })
    }

    fn literal(&mut self) -> Result<Scalar, Problem> {
        match self.next() {
            Some(Token::Text(text)) => Ok(Scalar::Text(text)),
            Some(Token::Word(word)) if word == "null" => Ok(Scalar::Null),
            Some(Token::Word(word)) if word == "true" => Ok(Scalar::Boolean(true)),
            Some(Token::Word(word)) if word == "false" => Ok(Scalar::Boolean(false)),
            Some(Token::Word(word) | Token::Literal(word))
                if matches!(word.as_str(), "NaN" | "INF" | "-INF") =>
            {
                Err(Problem::Unmodeled("NaN and infinite numbers".to_owned()))
            }
            Some(Token::Literal(text)) => number(&text)
                .map(Scalar::Number)
                .or_else(|| instant(&text).map(Scalar::Instant))
                .ok_or_else(|| {
                    Problem::expression(&format!("'{text}' isn't a number or an instant."))
                }),
            _ => Err(Problem::expression("A constant is expected.")),
        }
    }

    /// `search.in(field, 'values')` or `search.in(field, 'values', 'delimiters')`, whose values
    /// split at each space and comma unless the third argument gives other delimiters.
    fn search_in(&mut self) -> Result<Filter, Problem> {
        self.expect(&Token::Open, "An opening parenthesis")?;
        let Some(Token::Word(name)) = self.next() else {
            return Err(Problem::expression("search.in needs a field first."));
        };
        let field = self.field(&name)?;
        if field.kind.primitive != Primitive::String {
            return Err(Problem::expression(&format!(
                "search.in needs a string field, and '{name}' isn't one."
            )));
        }
        self.expect(&Token::Comma, "A comma")?;
        let values = self.argument()?;
        let delimiters = if self.take(&Token::Comma) {
            self.argument()?
        } else {
            " ,".to_owned()
        };
        self.expect(&Token::Close, "A closing parenthesis")?;
        Ok(Filter::In {
            field: name,
            values: values
                .split(|character| delimiters.contains(character))
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .collect(),
        })
    }

    fn argument(&mut self) -> Result<String, Problem> {
        match self.next() {
            Some(Token::Text(text)) => Ok(text),
            _ => Err(Problem::expression("search.in needs a string here.")),
        }
    }
}

/// Whether `word` starts something other than a field.
fn is_reserved(word: &str) -> bool {
    matches!(word, "not" | "true" | "false" | "search.in")
}

/// The filter that a Boolean `field` is by itself.
fn flag(field: &Field) -> Result<Filter, Problem> {
    if field.kind.primitive != Primitive::Boolean {
        return Err(Problem::expression(&format!(
            "The field '{}' isn't an Edm.Boolean, so it can't be true or false by itself. Compare it with a constant, and put a comparison after not in parentheses.",
            field.name
        )));
    }
    Ok(Filter::Compare {
        field: field.name.clone(),
        primitive: Primitive::Boolean,
        operator: Operator::Equal,
        literal: Scalar::Boolean(true),
    })
}

/// The finite number that `text` writes.
fn number(text: &str) -> Option<Number> {
    text.parse::<i64>()
        .ok()
        .map(Number::from)
        .or_else(|| Number::from_f64(text.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{DEPTH, Filter};
    use crate::schema::Schema;
    use crate::wire::Problem;

    fn schema() -> Schema {
        let definition = json!({"name": "hotels", "fields": [
            {"name": "Id", "type": "Edm.String", "key": true},
            {"name": "Rating", "type": "Edm.Double"},
            {"name": "Rooms", "type": "Edm.Int64"},
            {"name": "Parking", "type": "Edm.Boolean"},
            {"name": "Renovated", "type": "Edm.DateTimeOffset"},
            {"name": "Tags", "type": "Collection(Edm.String)"},
            {"name": "Hidden", "type": "Edm.String", "filterable": false}
        ]});
        Schema::read(definition.to_string().as_bytes()).expect("a definition")
    }

    fn read(filter: &str) -> Result<Filter, Problem> {
        Filter::read(filter, &schema())
    }

    #[test]
    fn a_filter_selects_documents() {
        let document = |value: Value| value.as_object().expect("an object").clone();
        let one = document(
            json!({"Id": "1", "Rating": 4.5, "Rooms": 9_007_199_254_740_993_i64,
            "Parking": true, "Renovated": "2020-01-01T00:00:00Z"}),
        );
        let two = document(
            json!({"Id": "it's", "Rating": 3, "Rooms": null, "Parking": false,
            "Renovated": null}),
        );
        for (filter, first, second) in [
            ("Rating gt 3 and Parking eq true", true, false),
            ("Rating lt 2 or Id eq 'it''s'", false, true),
            ("Id eq '1' or Id eq 'it''s' and Parking", true, false),
            ("search.in(Id, '1,3')", true, false),
            ("search.in(Id, '2|1', '|')", true, false),
            ("Rating ge 3 and Rating le 4", false, true),
            ("not (Rating gt 4)", false, true),
            ("not Parking and not false", false, true),
            ("Parking", true, false),
            ("Rooms eq 9007199254740993", true, false),
            ("Rooms eq 9007199254740992", false, false),
            ("Rooms ne 1", true, true),
            ("Rooms lt 1", false, false),
            ("Renovated gt 2019-12-31T23:00:00-01:00", false, false),
            ("Renovated ge 2019-12-31T23:00:00-01:00", true, false),
            ("Renovated eq null", false, true),
        ] {
            let read = read(filter).expect(filter);
            assert_eq!(read.matches(&one), first, "{filter}");
            assert_eq!(read.matches(&two), second, "{filter}");
        }
    }

    #[test]
    fn a_filter_it_cant_read_is_invalid() {
        for filter in [
            "Missing eq 1",
            "Hidden eq 'a'",
            "Rating eq",
            "Rating is 1",
            "Rating",
            "Rating eq 'a'",
            "Id eq 1",
            "Rating gt null",
            "not Rating gt 5",
            "Tags eq 'a'",
            "(Rating eq 1",
            "Rating eq 1)",
            "Id eq 'a",
            "Rating eq 1-2",
            "search.in(Rating, '1')",
            "search.in(Id)",
        ] {
            let read = read(filter);
            assert!(
                matches!(read, Err(Problem::Invalid(_))),
                "{filter}: {read:?}"
            );
        }
    }

    #[test]
    fn a_filter_that_isnt_emulated_is_named() {
        for filter in [
            "Tags/any(t: t eq 'a')",
            "geo.distance(Place, geography'POINT(1 1)') lt 5",
            "search.ismatch('a')",
            "5 lt Rating",
            "(Parking) eq true",
            "not Parking eq true",
            "Parking gt false",
            "Rating lt INF",
            "Rating gt -INF",
        ] {
            let read = read(filter);
            assert!(
                matches!(read, Err(Problem::Unmodeled(_))),
                "{filter}: {read:?}"
            );
        }
    }

    #[test]
    fn a_filter_nests_to_a_limit() {
        let nest = |depth| format!("{}Parking{}", "(".repeat(depth), ")".repeat(depth));
        read(&nest(DEPTH)).expect("the deepest filter");
        assert!(matches!(read(&nest(DEPTH + 1)), Err(Problem::Invalid(_))));
        assert!(matches!(
            read(&"not ".repeat(100_000)),
            Err(Problem::Invalid(_))
        ));
    }
}
