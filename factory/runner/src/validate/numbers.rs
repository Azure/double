//! Finds the numbers in a schema that the hold check can't compare exactly. boon, the JSON Schema
//! evaluator that tests the values the check builds, compares numbers as doubles, and JSON Schema
//! compares them by their exact value. The two agree on a number that is zero, or between 2^-53
//! and 2^53 in size and written as the shortest decimal that reads back as its double: such
//! numbers are equal, or one is the larger, exactly when their doubles are. A `multipleOf` agrees
//! too when it is also a whole number, because dividing such a number by it rounds to a whole
//! number only when the exact quotient is one. Any other number in a `const`, an `enum`, a bound,
//! or a `multipleOf` that the check reads, it refuses under Support only proven behavior.
use super::reach::{Reach, Spot};
use serde_json::{Map, Number, Value};
use std::collections::BTreeSet;

/// 2^53: a double holds every whole number up to it, and not every one beyond.
const LARGEST: f64 = 9_007_199_254_740_992.0;

/// 2^-53: a quotient of a number at least this size by a step of at most 2^53 is not so small
/// that the double rounding it loses digits.
const SMALLEST: f64 = 1.0 / LARGEST;

/// A number that the hold check can't compare exactly, as it is written, and where it is.
pub(super) enum Inexact {
    /// A number that a double doesn't hold exactly.
    Number(String, Spot),
    /// A `multipleOf` that isn't a whole number.
    Step(String, Spot),
}

/// Whether the double `number` is one the check compares exactly: zero, or between 2^-53 and
/// 2^53 in size.
pub(super) fn held(number: f64) -> bool {
    number == 0.0 || (SMALLEST..=LARGEST).contains(&number.abs())
}

/// Whether the number written `text` is one the check compares exactly: its double is held, and
/// the shortest decimal that reads back as that double has the value that `text` has.
fn exact(text: &str) -> bool {
    let Some(number) = text
        .parse::<Number>()
        .ok()
        .as_ref()
        .and_then(Number::as_f64)
    else {
        return false;
    };
    held(number) && decimal(text).is_some() && decimal(text) == decimal(&format!("{number:e}"))
}

/// The value of the number written `text`, in JSON or in Rust's exponent form: whether it is
/// negative, its digits without leading or trailing zeros, and the power of ten that scales them.
/// Zero has no digits and no sign. `None` for an exponent too large to read.
fn decimal(text: &str) -> Option<(bool, String, i64)> {
    let (negative, text) = text
        .strip_prefix('-')
        .map_or((false, text), |rest| (true, rest));
    let (mantissa, exponent) = match text.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i64>().ok()?),
        None => (text, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    let digits = digits.trim_start_matches('0');
    let kept = digits.trim_end_matches('0');
    if kept.is_empty() {
        return Some((false, String::new(), 0));
    }
    let shifted = i64::try_from(digits.len() - kept.len()).ok()?;
    let exponent = exponent
        .checked_sub(i64::try_from(fraction.len()).ok()?)?
        .checked_add(shifted)?;
    Some((negative, kept.to_owned(), exponent))
}

/// The schema nodes left to read, the files read so far, and whether every file is read whole.
struct Scan<'a> {
    reach: &'a Reach,
    open: Vec<Spot>,
    docs: BTreeSet<String>,
    wide: bool,
}

/// The first number that the check can't compare exactly in the schema at `spot`, in a subschema
/// that it applies, or in a schema it references: in a `const` or an `enum`, at any depth, in
/// `minimum`, `maximum`, `exclusiveMinimum`, and `exclusiveMaximum`, and in `multipleOf`, which
/// also has to be whole. A definition counts only where a reference leads, and the value of a
/// keyword that applies no subschema, such as `title` or one that JSON Schema doesn't define,
/// never counts. A reference that the check can't follow to a JSON pointer, such as an anchor, a
/// `$dynamicRef`, or a `$recursiveRef`, may lead to any subschema or definition in a file that is
/// read, so the check then reads every such file whole, its definitions too.
pub(super) fn inexact(reach: &Reach, spot: &Spot) -> Option<Inexact> {
    let mut scan = Scan {
        reach,
        open: vec![spot.clone()],
        docs: BTreeSet::new(),
        wide: false,
    };
    let mut seen = BTreeSet::new();
    while let Some(spot) = scan.open.pop() {
        if !seen.insert((spot.clone(), scan.wide)) {
            continue;
        }
        scan.docs.insert(spot.doc.clone());
        if scan.wide {
            scan.open.push(root(&spot.doc));
        }
        let Some(node) = reach.value(&spot) else {
            continue;
        };
        if let Some(found) = scan.schema(&node, &spot) {
            return Some(found);
        }
    }
    None
}

/// The root node of the file `doc`.
fn root(doc: &str) -> Spot {
    Spot {
        doc: doc.to_owned(),
        pointer: String::new(),
    }
}

impl Scan<'_> {
    /// The first inexact number in the schema `node` at `spot`, or in a list of schemas: in the
    /// keywords that compare numbers and in the subschemas that boon applies to a value. The
    /// value of any other keyword is never compared, and a definition is read only where a
    /// reference leads, or once every file is read whole.
    fn schema(&mut self, node: &Value, spot: &Spot) -> Option<Inexact> {
        match node {
            Value::Array(list) => list
                .iter()
                .enumerate()
                .find_map(|(index, item)| self.schema(item, &spot.child(&[&index.to_string()]))),
            Value::Object(object) => {
                self.references(object, spot);
                object.iter().find_map(|(keyword, value)| {
                    let at = spot.child(&[keyword]);
                    match keyword.as_str() {
                        "const" | "enum" => self.values(value, &at),
                        "minimum" | "maximum" | "exclusiveMinimum" | "exclusiveMaximum"
                            if value.is_number() =>
                        {
                            self.number(value, &at)
                        }
                        "multipleOf" if value.is_number() => {
                            self.number(value, &at).or_else(|| {
                                let whole = value.as_f64().is_some_and(|step| step.fract() == 0.0);
                                (!whole).then(|| Inexact::Step(self.text(value, &at), at.clone()))
                            })
                        }
                        "not"
                        | "if"
                        | "then"
                        | "else"
                        | "additionalProperties"
                        | "propertyNames"
                        | "unevaluatedProperties"
                        | "items"
                        | "prefixItems"
                        | "additionalItems"
                        | "contains"
                        | "unevaluatedItems"
                        | "allOf"
                        | "anyOf"
                        | "oneOf" => self.schema(value, &at),
                        "properties" | "patternProperties" | "dependentSchemas"
                        | "dependencies" => self.named(value, &at),
                        "$defs" | "definitions" if self.wide => self.named(value, &at),
                        _ => None,
                    }
                })
            }
            _ => None,
        }
    }

    /// The first inexact number in the schemas that the object `value` at `at` holds by name.
    fn named(&mut self, value: &Value, at: &Spot) -> Option<Inexact> {
        let Value::Object(all) = value else {
            return None;
        };
        all.iter()
            .find_map(|(name, schema)| self.schema(schema, &at.child(&[name])))
    }

    /// Adds where the references of the schema `object` at `spot` lead to the nodes left to read.
    fn references(&mut self, object: &Map<String, Value>, spot: &Spot) {
        if let Some(Value::String(reference)) = object.get("$ref") {
            match self.reach.resolve(spot, reference) {
                Ok(Some(target)) => self.open.push(target),
                Ok(None) => self.widen(spot, reference),
                Err(_) => {}
            }
        }
        for keyword in ["$dynamicRef", "$recursiveRef"] {
            if let Some(Value::String(reference)) = object.get(keyword) {
                self.widen(spot, reference);
            }
        }
    }

    /// Reads every file whole from now on, the file `reference` names among them.
    fn widen(&mut self, spot: &Spot, reference: &str) {
        if !self.wide {
            self.wide = true;
            self.open.extend(self.docs.iter().map(|doc| root(doc)));
        }
        let file = reference.split('#').next().unwrap_or_default();
        if let Ok(Some(target)) = self.reach.resolve(spot, file) {
            self.open.push(target);
        }
    }

    /// The first inexact number in `value`, listed by a `const` or an `enum` at `at`.
    fn values(&self, value: &Value, at: &Spot) -> Option<Inexact> {
        match value {
            Value::Number(_) => self.number(value, at),
            Value::Array(list) => list
                .iter()
                .enumerate()
                .find_map(|(index, item)| self.values(item, &at.child(&[&index.to_string()]))),
            Value::Object(object) => object
                .iter()
                .find_map(|(key, item)| self.values(item, &at.child(&[key]))),
            _ => None,
        }
    }

    /// `value`, the number at `at`, as its file writes it, when the check can't compare it
    /// exactly, or can't read how the file writes it.
    fn number(&self, value: &Value, at: &Spot) -> Option<Inexact> {
        match self.reach.literal(at) {
            Some(text) => (!exact(&text)).then(|| Inexact::Number(text, at.clone())),
            None => Some(Inexact::Number(value.to_string(), at.clone())),
        }
    }

    /// The number at `at` as its file writes it, or as `value` prints.
    fn text(&self, value: &Value, at: &Spot) -> String {
        self.reach.literal(at).unwrap_or_else(|| value.to_string())
    }
}
