//! The reader of a deployment request's body.
//!
//! Azure CLI sends a template file as its user wrote it, inside a body whose `template` key has
//! no quotes: the
//! [recording of `az deployment group create`](https://github.com/Azure/azure-cli/blob/5af7f6b7cc7c74fb9432db9b5f1718882d0b359f/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_group_deployment.yaml)
//! holds `template:{` and the file's `//` and `/* */` comments. So this reader accepts comments,
//! property names without quotes and line breaks inside a string, the
//! [multi-line strings](https://learn.microsoft.com/en-us/azure/azure-resource-manager/templates/syntax#multi-line-strings)
//! of the template syntax, besides JSON.
//!
//! Azure's refusal of a deployment without a required parameter names the line and the column of
//! the parameter's declaration in the template, so the reader also notes where each one is.

use std::collections::BTreeSet;
use std::iter::Peekable;
use std::str::CharIndices;

use serde_json::{Map, Number, Value};

/// How deep the arrays and objects of a body may nest: Azure Double's own limit, because the
/// reader calls itself for each level.
const DEPTH: usize = 128;

/// A deployment request's body.
#[derive(Debug)]
pub(crate) struct Body {
    pub(crate) value: Value,
    /// Each parameter that the template declares, in the template's order.
    pub(crate) declarations: Vec<Declaration>,
    /// The first property that an object holds twice, whatever the case of the names.
    pub(crate) repeated: Option<String>,
}

/// Where a template declares a parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Declaration {
    pub(crate) name: String,
    /// The line of the declaration's value, counted from 1 at the template's own first line.
    pub(crate) line: usize,
    /// The column of the value's first character, counted from 1. On the template's first line
    /// it counts from the template's first character.
    pub(crate) column: usize,
}

/// Reads `body`.
///
/// # Errors
///
/// What the reader expected, and the line and column in the body where it's missing.
pub(crate) fn read(body: &[u8]) -> Result<Body, String> {
    let text = std::str::from_utf8(body).map_err(|error| format!("it isn't UTF-8: {error}"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = Reader {
        text,
        characters: text.char_indices().peekable(),
        template: 0,
        declared: Vec::new(),
        repeated: None,
    };
    let value = reader.value(Part::Body, 0)?;
    reader.blanks()?;
    if reader.characters.peek().is_some() {
        return Err(reader.problem("the end of the body"));
    }
    let template = reader.template;
    let repeated = reader.repeated;
    let declarations = reader
        .declared
        .into_iter()
        .map(|(name, start)| {
            let (line, column) = place(&text[template..start]);
            Declaration { name, line, column }
        })
        .collect();
    Ok(Body {
        value,
        declarations,
        repeated,
    })
}

/// The line and the column of the character that follows `before`, each counted from 1.
fn place(before: &str) -> (usize, usize) {
    let line = before.matches('\n').count() + 1;
    let start = before.rfind('\n').map_or(0, |at| at + 1);
    (line, before[start..].chars().count() + 1)
}

/// The part of a body that a value is, as far as the reader tells them apart.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Body,
    Properties,
    Template,
    Parameters,
    Other,
}

impl Part {
    /// The part that the member `name` of this part is.
    fn member(self, name: &str) -> Self {
        match self {
            Self::Body if name.eq_ignore_ascii_case("properties") => Self::Properties,
            Self::Properties if name.eq_ignore_ascii_case("template") => Self::Template,
            Self::Template if name.eq_ignore_ascii_case("parameters") => Self::Parameters,
            _ => Self::Other,
        }
    }
}

struct Reader<'t> {
    text: &'t str,
    characters: Peekable<CharIndices<'t>>,
    /// Where the template starts.
    template: usize,
    /// Each declared parameter's name and where its value starts.
    declared: Vec<(String, usize)>,
    /// The first property that an object holds twice.
    repeated: Option<String>,
}

impl Reader<'_> {
    /// Where the next character is.
    fn at(&mut self) -> usize {
        self.characters
            .peek()
            .map_or(self.text.len(), |(at, _)| *at)
    }

    fn peek(&mut self) -> Option<char> {
        self.characters.peek().map(|(_, character)| *character)
    }

    fn problem(&mut self, wanted: &str) -> String {
        let at = self.at();
        let (line, column) = place(&self.text[..at]);
        match self.peek() {
            Some(found) => {
                format!("expected {wanted} at line {line}, column {column}, but found '{found}'")
            }
            None => format!("expected {wanted} at line {line}, column {column}, but the body ends"),
        }
    }

    /// Passes over white space and comments.
    fn blanks(&mut self) -> Result<(), String> {
        loop {
            match self.peek() {
                Some(character) if character.is_whitespace() => {
                    self.characters.next();
                }
                Some('/') => {
                    self.characters.next();
                    match self.peek() {
                        Some('/') => {
                            while self.characters.next_if(|(_, c)| *c != '\n').is_some() {}
                        }
                        Some('*') => {
                            self.characters.next();
                            self.comment()?;
                        }
                        _ => return Err(self.problem("a comment")),
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    /// Passes over the rest of a `/* */` comment.
    fn comment(&mut self) -> Result<(), String> {
        let mut star = false;
        loop {
            match self.characters.next() {
                Some((_, '/')) if star => return Ok(()),
                Some((_, character)) => star = character == '*',
                None => return Err(self.problem("the end of a comment")),
            }
        }
    }

    fn value(&mut self, part: Part, depth: usize) -> Result<Value, String> {
        self.blanks()?;
        if depth > DEPTH {
            return Err(format!("it nests deeper than {DEPTH} levels"));
        }
        match self.peek() {
            Some('{') => self.object(part, depth).map(Value::Object),
            Some('[') => self.array(depth).map(Value::Array),
            Some('"') => self.string().map(Value::String),
            Some(_) => self.word(),
            None => Err(self.problem("a value")),
        }
    }

    fn object(&mut self, part: Part, depth: usize) -> Result<Map<String, Value>, String> {
        if part == Part::Template {
            self.template = self.at();
        }
        self.characters.next();
        let mut members = Map::new();
        let mut names = BTreeSet::new();
        self.blanks()?;
        if self.characters.next_if(|(_, c)| *c == '}').is_some() {
            return Ok(members);
        }
        loop {
            self.blanks()?;
            let name = self.name()?;
            self.blanks()?;
            if self.characters.next_if(|(_, c)| *c == ':').is_none() {
                return Err(self.problem("':'"));
            }
            self.blanks()?;
            if part == Part::Parameters {
                let start = self.at();
                self.declared.push((name.clone(), start));
            }
            let value = self.value(part.member(&name), depth + 1)?;
            if !names.insert(name.to_ascii_lowercase()) {
                self.repeated.get_or_insert_with(|| name.clone());
            }
            members.insert(name, value);
            self.blanks()?;
            match self.peek() {
                Some(',') => {
                    self.characters.next();
                }
                Some('}') => {
                    self.characters.next();
                    return Ok(members);
                }
                _ => return Err(self.problem("',' or '}'")),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Vec<Value>, String> {
        self.characters.next();
        let mut items = Vec::new();
        self.blanks()?;
        if self.characters.next_if(|(_, c)| *c == ']').is_some() {
            return Ok(items);
        }
        loop {
            items.push(self.value(Part::Other, depth + 1)?);
            self.blanks()?;
            match self.peek() {
                Some(',') => {
                    self.characters.next();
                }
                Some(']') => {
                    self.characters.next();
                    return Ok(items);
                }
                _ => return Err(self.problem("',' or ']'")),
            }
        }
    }

    /// A property name, with or without quotes.
    fn name(&mut self) -> Result<String, String> {
        if self.peek() == Some('"') {
            return self.string();
        }
        let start = self.at();
        while self
            .characters
            .next_if(|(_, c)| c.is_alphanumeric() || matches!(c, '_' | '$'))
            .is_some()
        {}
        let end = self.at();
        if start == end {
            return Err(self.problem("a property name"));
        }
        Ok(self.text[start..end].to_owned())
    }

    /// A string in double quotes, which may hold line breaks.
    fn string(&mut self) -> Result<String, String> {
        let start = self.at();
        self.characters.next();
        let mut escaped = false;
        loop {
            match self.characters.next() {
                Some((_, '"')) if !escaped => break,
                Some((_, character)) => escaped = character == '\\' && !escaped,
                None => return Err(self.problem("the end of a string")),
            }
        }
        let end = self.at();
        // JSON's own reader decodes the escapes, once the line breaks it refuses are escaped.
        let written = self.text[start..end]
            .replace('\n', "\\n")
            .replace('\r', "\\r")
            .replace('\t', "\\t");
        serde_json::from_str(&written).map_err(|error| {
            let (line, column) = place(&self.text[..start]);
            format!("the string at line {line}, column {column} isn't a JSON string: {error}")
        })
    }

    /// A number, `true`, `false` or `null`.
    fn word(&mut self) -> Result<Value, String> {
        let start = self.at();
        while self
            .characters
            .next_if(|(_, c)| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
            .is_some()
        {}
        let end = self.at();
        match &self.text[start..end] {
            "" => Err(self.problem("a value")),
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            "null" => Ok(Value::Null),
            word => serde_json::from_str::<Number>(word)
                .map(Value::Number)
                .map_err(|_error| {
                    let (line, column) = place(&self.text[..start]);
                    format!("'{word}' at line {line}, column {column} isn't a JSON value")
                }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Declaration, read};
    use serde_json::{Value, json};

    fn value(body: &str) -> Value {
        read(body.as_bytes()).expect("the body reads").value
    }

    /// JSON reads as JSON's own reader reads it, with escapes, numbers and empty containers.
    #[test]
    fn json_reads_as_json() {
        let body = r#" {"a": [1, -2.5, 1e3, true, false, null, [], {}], "b": "q\"\\\u00e9\n"} "#;
        assert_eq!(
            value(body),
            serde_json::from_str::<Value>(body).expect("JSON")
        );
    }

    /// What Azure CLI sends besides JSON: a key without quotes, both kinds of comment and a
    /// string over two lines.
    #[test]
    fn a_template_file_reads_as_its_user_wrote_it() {
        let body = "{\"properties\": {template:{ // one\n \"a\": /* two * / */ \"x\n y\",\n\
                    \"url\": \"https://a\"}}}";
        assert_eq!(
            value(body),
            json!({"properties": {"template": {"a": "x\n y", "url": "https://a"}}})
        );
    }

    /// The first repeated property is kept by name, and the case of a name doesn't matter.
    #[test]
    fn a_repeated_property_is_named() {
        let repeated = |body: &str| read(body.as_bytes()).expect("the body reads").repeated;
        assert_eq!(
            repeated(r#"{"a": {"b": 1}, "b": [{"a": 1}, {"a": 2}]}"#),
            None
        );
        assert_eq!(
            repeated(r#"{"a": [{"b": 1, "B": 2}], "A": 3}"#),
            Some("B".to_owned())
        );
    }

    /// A declaration's line and column are the template's own, wherever the body puts it.
    #[test]
    fn a_declaration_is_placed_in_the_template() {
        let body = "{\"properties\": {\n\n  template:{\n  \"parameters\": {\n    \"one\": {},\n\
                    \"two\"  : { \"parameters\": {\"inner\": {}} }}},\n\"parameters\": {\"three\": {}}}}";
        let declared = |name: &str, line, column| Declaration {
            name: name.to_owned(),
            line,
            column,
        };
        assert_eq!(
            read(body.as_bytes()).expect("the body reads").declarations,
            [declared("one", 3, 12), declared("two", 4, 10)]
        );
        let single = r#"{"properties":{"template":{"parameters":{"one":{}}}}}"#;
        assert_eq!(
            read(single.as_bytes())
                .expect("the body reads")
                .declarations,
            [declared("one", 1, 22)]
        );
    }

    /// A body that doesn't read says what was expected and where.
    #[test]
    fn a_malformed_body_names_the_place() {
        for (body, problem) in [
            (
                "",
                "expected a value at line 1, column 1, but the body ends",
            ),
            (
                "{\"a\" 1}",
                "expected ':' at line 1, column 6, but found '1'",
            ),
            (
                "{\"a\": 1\n \"b\": 2}",
                "expected ',' or '}' at line 2, column 2, but found '\"'",
            ),
            (
                "{\"a\": 1,}",
                "expected a property name at line 1, column 9, but found '}'",
            ),
            (
                "[1 2]",
                "expected ',' or ']' at line 1, column 4, but found '2'",
            ),
            ("[tru]", "'tru' at line 1, column 2 isn't a JSON value"),
            (
                "{} {}",
                "expected the end of the body at line 1, column 4, but found '{'",
            ),
            (
                "/* open",
                "expected the end of a comment at line 1, column 8, but the body ends",
            ),
            (
                "/ 1",
                "expected a comment at line 1, column 2, but found ' '",
            ),
            (
                "\"open",
                "expected the end of a string at line 1, column 6, but the body ends",
            ),
        ] {
            assert_eq!(
                read(body.as_bytes()).map(|read| read.value),
                Err(problem.to_owned()),
                "{body}"
            );
        }
        let deep = "[".repeat(100_000);
        assert_eq!(
            read(deep.as_bytes()).map(|read| read.value),
            Err("it nests deeper than 128 levels".to_owned())
        );
    }
}
