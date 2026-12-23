//! Reads a factory YAML file, such as a workflow definition or the protocol registry, into the JSON
//! data model that its types and schema use.
use serde_json::{Map, Value};
use std::collections::HashSet;
use yaml_rust2::{Event, Yaml, YamlLoader, parser::Parser};

/// Parses one YAML document.
///
/// # Errors
///
/// Returns an error for text that isn't one YAML document, and for duplicate keys, anchors,
/// aliases, keys that aren't strings, null values, and fractions, so each value in the file appears
/// once and means what it says.
pub fn parse(text: &str) -> Result<Value, String> {
    scan(text)?;
    let mut documents = YamlLoader::load_from_str(text).map_err(|error| error.to_string())?;
    let document = documents
        .pop()
        .ok_or("the file contains no YAML document")?;
    if !documents.is_empty() {
        return Err("the file contains more than one YAML document".into());
    }
    json(document, "")
}

/// Names a value by its JSON pointer, or the whole document for the empty pointer.
fn place(at: &str) -> String {
    if at.is_empty() {
        "the document".into()
    } else {
        format!("`{at}`")
    }
}

/// Converts a YAML node at the JSON pointer `at`. No field of a factory file accepts null or a
/// fraction, so both are errors here rather than values that the field checks would read as absent.
fn json(node: Yaml, at: &str) -> Result<Value, String> {
    Ok(match node {
        Yaml::Null => {
            return Err(format!(
                "{} is null; no factory field accepts null",
                place(at)
            ));
        }
        Yaml::Boolean(flag) => Value::Bool(flag),
        Yaml::Integer(number) => Value::from(number),
        Yaml::Real(text) => Value::from(
            whole(&text)
                .ok_or_else(|| format!("{} is `{text}`, not a 64-bit signed integer", place(at)))?,
        ),
        Yaml::String(text) => Value::String(text),
        Yaml::Array(items) => Value::Array(
            items
                .into_iter()
                .enumerate()
                .map(|(position, item)| json(item, &format!("{at}/{position}")))
                .collect::<Result<_, _>>()?,
        ),
        Yaml::Hash(entries) => {
            let mut map = Map::new();
            for (key, value) in entries {
                let Yaml::String(key) = key else {
                    return Err(format!("{} has a key that is not a string", place(at)));
                };
                let value = json(value, &format!("{at}/{key}"))?;
                map.insert(key, value);
            }
            Value::Object(map)
        }
        Yaml::Alias(_) | Yaml::BadValue => {
            return Err(format!("{} is not a valid YAML value", place(at)));
        }
    })
}

/// Reads a YAML float such as `2.0` or `1e3` as the integer it equals, as JSON Schema does.
fn whole(text: &str) -> Option<i64> {
    // The float closest to `i64::MAX` is 2^63, which is out of range.
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    let number: f64 = text.parse().ok()?;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the number is whole and within the i64 range"
    )]
    (number.fract() == 0.0 && (-LIMIT..LIMIT).contains(&number)).then_some(number as i64)
}

/// An open collection while scanning: a sequence, or a mapping with the keys seen so far.
enum Open {
    Sequence,
    Mapping {
        keys: HashSet<String>,
        key_next: bool,
    },
}

/// Walks the parser events and rejects what the loader would accept silently: anchors, aliases,
/// collection keys, and repeated keys.
fn scan(text: &str) -> Result<(), String> {
    let mut parser = Parser::new_from_str(text);
    let mut open: Vec<Open> = Vec::new();
    loop {
        let (event, mark) = parser.next_token().map_err(|error| error.to_string())?;
        let at =
            |problem: String| format!("line {} column {}: {problem}", mark.line(), mark.col() + 1);
        let is_key = matches!(open.last(), Some(Open::Mapping { key_next: true, .. }));
        match event {
            Event::StreamEnd => return Ok(()),
            // An alias names an earlier anchor, so rejecting anchors rejects every alias.
            Event::Scalar(_, _, 1.., _)
            | Event::SequenceStart(1.., _)
            | Event::MappingStart(1.., _) => {
                return Err(at("anchors and aliases are not supported".into()));
            }
            Event::SequenceStart(..) | Event::MappingStart(..) if is_key => {
                return Err(at("a mapping key is not a string".into()));
            }
            Event::SequenceStart(..) => open.push(Open::Sequence),
            Event::MappingStart(..) => open.push(Open::Mapping {
                keys: HashSet::new(),
                key_next: true,
            }),
            Event::Scalar(value, ..) => {
                if let Some(Open::Mapping { keys, key_next }) = open.last_mut() {
                    if *key_next && !keys.insert(value.clone()) {
                        return Err(at(format!("key `{value}` appears more than once")));
                    }
                    *key_next = !*key_next;
                }
            }
            Event::SequenceEnd | Event::MappingEnd => {
                open.pop();
                if let Some(Open::Mapping { key_next, .. }) = open.last_mut() {
                    *key_next = true;
                }
            }
            _ => {}
        }
    }
}
