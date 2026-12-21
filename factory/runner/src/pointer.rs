//! JSON Pointer reference tokens, as RFC 6901 defines them and `serde_json::Value::pointer`,
//! which the runner uses to read a branch's `when`, decodes them.

/// The decoded reference tokens of `pointer`, or `None` when it isn't a JSON pointer.
///
/// The empty pointer has no tokens, and any other pointer starts with `/`. Each token decodes `~1`
/// to `/` and then `~0` to `~`, so `/service~1behavior` names the key `service/behavior` and
/// `/a~01` names `a~1`.
#[must_use]
pub fn tokens(pointer: &str) -> Option<Vec<String>> {
    if pointer.is_empty() {
        return Some(Vec::new());
    }
    let rest = pointer.strip_prefix('/')?;
    Some(
        rest.split('/')
            .map(|token| token.replace("~1", "/").replace("~0", "~"))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::tokens;
    use serde_json::{Map, Value, json};

    /// The object that holds `leaf` at the keys `pointer` names.
    fn at(pointer: &str, leaf: Value) -> Value {
        tokens(pointer)
            .unwrap()
            .into_iter()
            .rev()
            .fold(leaf, |value, key| {
                Value::Object(Map::from_iter([(key, value)]))
            })
    }

    #[test]
    fn tokens_decode_as_serde_json_reads_them() {
        for pointer in [
            "/needs_evidence/select-scope",
            "/questions/service~1behavior",
            "/questions/a~0b",
            "/a~01/~10",
            "/",
            "/a//b",
        ] {
            let value = at(pointer, json!([1]));
            assert_eq!(
                value.pointer(pointer),
                Some(&json!([1])),
                "{pointer}: {value}"
            );
        }
        assert_eq!(tokens("/a~01").unwrap(), ["a~1"]);
        assert_eq!(tokens("/service~1behavior").unwrap(), ["service/behavior"]);
        assert_eq!(tokens(""), Some(Vec::new()));
        assert_eq!(tokens("needs_evidence"), None);
    }
}
