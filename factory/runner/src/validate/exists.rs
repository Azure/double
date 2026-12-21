//! Decides whether a schema node allows a value, and so whether an output can have the property
//! it describes: by building a value that boon, a JSON Schema evaluator, accepts, or by proving
//! with rules that hold for every schema that no value exists. A node it can do neither for is
//! undecided, and the hold check refuses it under Support only proven behavior.
use super::reach::{Reach, Refused, Spot};
use super::{CONSTRAINING, allowed};
use regex_syntax::hir::{Class, Hir, HirKind};
use serde_json::{Map, Number, Value};
use std::{
    cell::Cell,
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    ops::Deref,
};

/// Whether some value fits a schema node.
#[derive(PartialEq, Eq)]
pub(super) enum Verdict {
    Possible,
    Impossible,
    Undecided,
}

/// The kinds of JSON value, as bits: a number is an integer when it has no fraction, as JSON
/// Schema counts `1.0` as an integer.
pub(super) const NULL: u8 = 1;
pub(super) const BOOLEAN: u8 = 2;
pub(super) const STRING: u8 = 4;
pub(super) const ARRAY: u8 = 8;
pub(super) const OBJECT: u8 = 16;
pub(super) const INTEGER: u8 = 32;
pub(super) const FRACTION: u8 = 64;
pub(super) const ALL: u8 = 127;

/// The kinds in the order the check builds values of them, cheapest first.
const ORDER: [u8; 7] = [NULL, BOOLEAN, INTEGER, FRACTION, STRING, ARRAY, OBJECT];

/// The deepest the check follows nested schemas and references.
const DEEPEST: usize = 24;

/// The most choices of `anyOf`, `oneOf`, and `if` branches the check tries for one value.
const MOST_ALTERNATIVES: usize = 64;

/// The most schema nodes one choice of branches combines.
const MOST_FACTORS: usize = 256;

/// The most values the check builds for one array item, from which unique items are chosen.
const MOST_ITEMS: usize = 4;

/// The most schema nodes the check visits to decide one schema, so that a schema whose
/// references nest it in itself many times over ends the search undecided.
const MOST_STEPS: usize = 20_000;

/// The schema files, with the steps left to decide one schema.
struct Search<'a> {
    reach: &'a Reach,
    left: Cell<usize>,
}

impl Search<'_> {
    /// Takes one step, or says that none is left.
    fn step(&self) -> bool {
        let left = self.left.get();
        self.left.set(left.saturating_sub(1));
        left > 0
    }
}

impl Deref for Search<'_> {
    type Target = Reach;

    fn deref(&self) -> &Reach {
        self.reach
    }
}

/// Whether two JSON values are equal as JSON Schema compares them: numbers by their exact value,
/// so that `1` equals `1.0`, inside arrays and objects too, and objects regardless of key order.
/// A whole number never passes through a double, which would round one beyond 2^53.
pub(super) fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (integer(x), integer(y)) {
            (Some(x), Some(y)) => x == y,
            (None, None) => x
                .as_f64()
                .zip(y.as_f64())
                .is_some_and(|(x, y)| x.partial_cmp(&y) == Some(Ordering::Equal)),
            _ => false,
        },
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(key, x)| y.get(key).is_some_and(|y| same(x, y)))
        }
        _ => a == b,
    }
}

/// A whole number smaller than 2^127 in size, exactly: an integer as it is read, or a double
/// with no fraction, which below 2^127 converts without rounding. `None` for a number with a
/// fraction and for a double of 2^127 or more, which no smaller number equals.
fn integer(number: &Number) -> Option<i128> {
    const LIMIT: f64 = 170_141_183_460_469_231_731_687_303_715_884_105_728.0;
    if let Some(whole) = number.as_i64() {
        return Some(whole.into());
    }
    if let Some(whole) = number.as_u64() {
        return Some(whole.into());
    }
    let double = number.as_f64()?;
    if double.fract() != 0.0 || !(-LIMIT..LIMIT).contains(&double) {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the number is whole and within the i128 range"
    )]
    Some(double as i128)
}

/// The kind of a value.
pub(super) fn kind_of(value: &Value) -> u8 {
    match value {
        Value::Null => NULL,
        Value::Bool(_) => BOOLEAN,
        Value::String(_) => STRING,
        Value::Array(_) => ARRAY,
        Value::Object(_) => OBJECT,
        Value::Number(number) => {
            let whole = number.is_i64()
                || number.is_u64()
                || number.as_f64().is_some_and(|number| number.fract() == 0.0);
            if whole { INTEGER } else { FRACTION }
        }
    }
}

/// The kinds a JSON Schema type name allows: every kind for a name JSON Schema doesn't define.
fn named(kind: &str) -> u8 {
    match kind {
        "null" => NULL,
        "boolean" => BOOLEAN,
        "string" => STRING,
        "array" => ARRAY,
        "object" => OBJECT,
        "number" => INTEGER | FRACTION,
        "integer" => INTEGER,
        _ => ALL,
    }
}

/// The kinds a schema node's `type` allows: every kind without one.
fn typed(node: &Value) -> u8 {
    match node.get("type") {
        Some(Value::String(kind)) => named(kind),
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(Value::as_str)
            .fold(0, |kinds, kind| kinds | named(kind)),
        _ => ALL,
    }
}

/// Whether a schema node constrains a value by `type`, `const`, and `enum` alone.
fn simple(node: &Value) -> bool {
    match node {
        Value::Bool(_) => true,
        Value::Object(object) => object.keys().all(|keyword| {
            !CONSTRAINING.contains(&keyword.as_str())
                || ["type", "const", "enum"].contains(&keyword.as_str())
        }),
        _ => false,
    }
}

/// Whether a schema node allows every value: `true`, or an object of annotations alone.
fn accepts_all(node: &Value) -> bool {
    match node {
        Value::Bool(value) => *value,
        Value::Object(object) => object
            .keys()
            .all(|keyword| !CONSTRAINING.contains(&keyword.as_str())),
        _ => false,
    }
}

/// The length of the array a schema node's `keyword` holds, or 0.
fn length(node: &Value, keyword: &str) -> usize {
    node.get(keyword)
        .and_then(Value::as_array)
        .map_or(0, Vec::len)
}

/// Whether some value of a kind in `mask` fits the schema at `spot`. A schema that boon can't
/// compile is undecided. A node with only `type`, `const`, and `enum` is decided by them, and
/// one with a `const` or an `enum` by testing each value it lists with boon. Otherwise the node
/// allows no value when the rules of `never` prove it, and some value when the check builds one
/// that boon accepts; else it is undecided.
pub(super) fn exists(reach: &Reach, spot: &Spot, mask: u8) -> Verdict {
    let Some(node) = reach.value(spot) else {
        return Verdict::Undecided;
    };
    if reach.verify(spot, &Value::Null).is_none() {
        return Verdict::Undecided;
    }
    if simple(&node) {
        let kinds = match &node {
            Value::Bool(true) => mask,
            Value::Bool(false) => 0,
            _ => typed(&node) & mask,
        };
        let possible = match allowed(&node) {
            Some(values) => values.into_iter().any(|value| kind_of(value) & kinds != 0),
            None => kinds != 0,
        };
        return if possible {
            Verdict::Possible
        } else {
            Verdict::Impossible
        };
    }
    if let Some(values) = allowed(&node) {
        let mut unknown = false;
        for value in values
            .into_iter()
            .filter(|value| kind_of(value) & mask != 0)
        {
            match reach.verify(spot, value) {
                Some(true) => return Verdict::Possible,
                Some(false) => {}
                None => unknown = true,
            }
        }
        return if unknown {
            Verdict::Undecided
        } else {
            Verdict::Impossible
        };
    }
    let search = Search {
        reach,
        left: Cell::new(MOST_STEPS),
    };
    if never(&search, spot, mask, 0) {
        Verdict::Impossible
    } else if witness(&search, std::slice::from_ref(spot), mask, 0, 1).is_empty() {
        Verdict::Undecided
    } else {
        Verdict::Possible
    }
}

/// The first `$ref` that this check can't follow in the schema at `spot`, in a schema it
/// references, or anywhere else in a file that holds one of them, since boon compiles each such
/// file whole: the reference, where it is, and why. References inside `const`, `enum`,
/// `default`, and `examples`, which are values, not schemas, don't count.
pub(super) fn unreadable(reach: &Reach, spot: &Spot) -> Option<(String, Spot, Refused)> {
    let mut seen = BTreeSet::new();
    let mut open = vec![spot.clone()];
    while let Some(spot) = open.pop() {
        if seen.len() > 4096 || !seen.insert(spot.clone()) {
            continue;
        }
        let node = reach.value(&spot)?;
        if let Some(found) = walk(reach, &node, &spot, &mut open) {
            return Some(found);
        }
        open.push(Spot {
            doc: spot.doc,
            pointer: String::new(),
        });
    }
    None
}

/// Checks each `$ref` in `node`, at `spot`, and adds each node one leads to to `open`.
fn walk(
    reach: &Reach,
    node: &Value,
    spot: &Spot,
    open: &mut Vec<Spot>,
) -> Option<(String, Spot, Refused)> {
    match node {
        Value::Array(list) => list
            .iter()
            .enumerate()
            .find_map(|(index, item)| walk(reach, item, &spot.child(&[&index.to_string()]), open)),
        Value::Object(object) => {
            if let Some(Value::String(reference)) = object.get("$ref") {
                match reach.resolve(spot, reference) {
                    Err(refused) => return Some((reference.clone(), spot.clone(), refused)),
                    Ok(target) => open.extend(target),
                }
            }
            object.iter().find_map(|(key, value)| match key.as_str() {
                "const" | "enum" | "default" | "examples" => None,
                _ => walk(reach, value, &spot.child(&[key]), open),
            })
        }
        _ => None,
    }
}

/// The kinds of value the schema at `spot` may allow: a superset of the kinds it allows, from
/// its `type`, `const`, and `enum`, the kinds of what it references and every `allOf` branch,
/// the kinds of some `anyOf` and `oneOf` branch, of `then` or `else`, and none under a `not`
/// that allows every value.
fn kinds(reach: &Search<'_>, spot: &Spot, depth: usize) -> u8 {
    let Some(node) = reach.value(spot).filter(|_| reach.step()) else {
        return ALL;
    };
    let object = match &node {
        Value::Bool(value) => return if *value { ALL } else { 0 },
        Value::Object(object) => object,
        _ => return ALL,
    };
    if depth > DEEPEST || !reach.plain(&spot.doc) {
        return ALL;
    }
    let below = |tokens: &[&str]| kinds(reach, &spot.child(tokens), depth + 1);
    let mut bits = typed(&node);
    if let Some(values) = allowed(&node) {
        bits &= values
            .into_iter()
            .fold(0, |kinds, value| kinds | kind_of(value));
    }
    if let Some(Value::String(reference)) = object.get("$ref")
        && let Ok(Some(target)) = reach.resolve(spot, reference)
    {
        bits &= kinds(reach, &target, depth + 1);
    }
    for index in 0..length(&node, "allOf") {
        bits &= below(&["allOf", &index.to_string()]);
    }
    for keyword in ["anyOf", "oneOf"] {
        let count = length(&node, keyword);
        if count > 0 {
            bits &= (0..count).fold(0, |kinds, index| {
                kinds | below(&[keyword, &index.to_string()])
            });
        }
    }
    if object.get("not").is_some_and(accepts_all) {
        bits = 0;
    }
    if object.contains_key("if") {
        let branch = |keyword: &str| {
            if object.contains_key(keyword) {
                below(&[keyword])
            } else {
                ALL
            }
        };
        bits &= branch("then") | branch("else");
    }
    bits
}

/// Whether no value of a kind in `mask` fits the schema at `spot`, by rules that hold for every
/// schema: `false`; no kind left by `kinds`; a referenced schema, an `allOf` branch, every
/// `anyOf` or `oneOf` branch, or the `then` and `else` that apply allowing no value; and for
/// each kind left, bounds that no value of it meets. It reads only files that follow JSON
/// Schema 2020-12 and give no node an `$id`, and proves nothing about any other.
fn never(reach: &Search<'_>, spot: &Spot, mask: u8, depth: usize) -> bool {
    let Some(node) = reach.value(spot).filter(|_| reach.step()) else {
        return false;
    };
    let object = match &node {
        Value::Bool(value) => return !*value || mask == 0,
        Value::Object(object) => object,
        _ => return false,
    };
    if depth > DEEPEST || !reach.plain(&spot.doc) {
        return false;
    }
    let bits = kinds(reach, spot, depth) & mask;
    if bits == 0 {
        return true;
    }
    let below = |tokens: &[&str]| never(reach, &spot.child(tokens), mask, depth + 1);
    if let Some(Value::String(reference)) = object.get("$ref")
        && let Ok(Some(target)) = reach.resolve(spot, reference)
        && never(reach, &target, mask, depth + 1)
    {
        return true;
    }
    if (0..length(&node, "allOf")).any(|index| below(&["allOf", &index.to_string()])) {
        return true;
    }
    for keyword in ["anyOf", "oneOf"] {
        let count = length(&node, keyword);
        if count > 0 && (0..count).all(|index| below(&[keyword, &index.to_string()])) {
            return true;
        }
    }
    if let Some(condition) = object.get("if") {
        let branch = |keyword: &str| object.contains_key(keyword).then(|| below(&[keyword]));
        let (then, otherwise) = (branch("then"), branch("else"));
        if (then == Some(true) && otherwise == Some(true))
            || (accepts_all(condition) && then == Some(true))
            || (otherwise == Some(true) && below(&["if"]))
        {
            return true;
        }
    }
    ORDER
        .into_iter()
        .filter(|kind| bits & kind != 0)
        .all(|kind| kind_never(reach, spot, object, kind, depth))
}

/// Whether the node at `spot`, `object`, allows no value of `kind` by its own keywords for that
/// kind: lengths, property counts and required properties, item counts and required items, and
/// numeric bounds that no value of the kind meets.
fn kind_never(
    reach: &Search<'_>,
    spot: &Spot,
    object: &Map<String, Value>,
    kind: u8,
    depth: usize,
) -> bool {
    let count = |keyword: &str| object.get(keyword).and_then(Value::as_u64);
    let below = |tokens: &[&str]| never(reach, &spot.child(tokens), ALL, depth + 1);
    match kind {
        STRING => count("minLength")
            .zip(count("maxLength"))
            .is_some_and(|(least, most)| least > most),
        OBJECT => {
            let (least, most) = (count("minProperties"), count("maxProperties"));
            let required: BTreeSet<&str> = object
                .get("required")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let declared = object.get("properties").and_then(Value::as_object);
            let patterned = object.contains_key("patternProperties");
            least.zip(most).is_some_and(|(least, most)| least > most)
                || most.is_some_and(|most| u64::try_from(required.len()).is_ok_and(|n| n > most))
                || required.iter().any(|name| {
                    if declared.is_some_and(|all| all.contains_key(*name)) {
                        below(&["properties", name])
                    } else {
                        !patterned
                            && object.contains_key("additionalProperties")
                            && below(&["additionalProperties"])
                    }
                })
        }
        ARRAY => {
            let least = count("minItems").unwrap_or(0);
            let most = count("maxItems");
            let prefix = object
                .get("prefixItems")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            let prefix = u64::try_from(prefix).unwrap_or(u64::MAX);
            let wanted = count("minContains").unwrap_or(1);
            let contained = object.contains_key("contains");
            most.is_some_and(|most| least > most)
                || (0..least.min(prefix)).any(|index| below(&["prefixItems", &index.to_string()]))
                || (least > prefix && object.contains_key("items") && below(&["items"]))
                || (contained
                    && wanted > 0
                    && (below(&["contains"])
                        || most.is_some_and(|most| wanted > most)
                        || count("maxContains").is_some_and(|most| wanted > most)))
        }
        INTEGER | FRACTION => numbers_never(object, kind),
        _ => false,
    }
}

/// The lower and upper bounds a node's `minimum`, `exclusiveMinimum`, `maximum`, and
/// `exclusiveMaximum` set, each with whether it excludes its value.
type Bounds = (Option<(f64, bool)>, Option<(f64, bool)>);

fn bounds<'a>(nodes: impl IntoIterator<Item = &'a Map<String, Value>>) -> Bounds {
    let (mut lower, mut upper): Bounds = (None, None);
    for object in nodes {
        for (keyword, strict) in [("minimum", false), ("exclusiveMinimum", true)] {
            if let Some(bound) = object.get(keyword).and_then(Value::as_f64) {
                let tighter = lower.is_none_or(|(known, was)| {
                    bound > known
                        || (bound.partial_cmp(&known) == Some(Ordering::Equal) && strict && !was)
                });
                if tighter {
                    lower = Some((bound, strict));
                }
            }
        }
        for (keyword, strict) in [("maximum", false), ("exclusiveMaximum", true)] {
            if let Some(bound) = object.get(keyword).and_then(Value::as_f64) {
                let tighter = upper.is_none_or(|(known, was)| {
                    bound < known
                        || (bound.partial_cmp(&known) == Some(Ordering::Equal) && strict && !was)
                });
                if tighter {
                    upper = Some((bound, strict));
                }
            }
        }
    }
    (lower, upper)
}

/// The least integer that a lower bound allows and the greatest that an upper bound allows.
fn whole_bounds((lower, upper): Bounds) -> (Option<f64>, Option<f64>) {
    let least = lower.map(|(bound, strict)| {
        if strict {
            bound.floor() + 1.0
        } else {
            bound.ceil()
        }
    });
    let most = upper.map(|(bound, strict)| {
        if strict {
            bound.ceil() - 1.0
        } else {
            bound.floor()
        }
    });
    (least, most)
}

/// Whether a node's numeric bounds allow no number of `kind`, an integer or a fraction. It
/// proves nothing from a bound of 2^53 or more in size, beyond which a float drops integers.
fn numbers_never(object: &Map<String, Value>, kind: u8) -> bool {
    let bounds @ (lower, upper) = bounds([object]);
    let exact = |bound: Option<(f64, bool)>| {
        bound.is_none_or(|(bound, _)| bound.abs() < 9_007_199_254_740_992.0)
    };
    if !exact(lower) || !exact(upper) {
        return false;
    }
    if let (Some((low, low_strict)), Some((high, high_strict))) = (lower, upper) {
        match low.partial_cmp(&high) {
            Some(Ordering::Greater) => return true,
            Some(Ordering::Equal) => {
                return low_strict || high_strict || (kind == FRACTION && low.fract() == 0.0);
            }
            _ => {}
        }
    }
    if kind == INTEGER
        && let (Some(least), Some(most)) = whole_bounds(bounds)
    {
        return least > most;
    }
    false
}

/// The schema nodes that one choice of branches combines, each with where it is.
type Factors = Vec<(Spot, Value)>;

/// What is left to combine for one choice of branches: a node, or a choice between lists of
/// nodes, of which the first is taken and each other starts a choice of its own.
#[derive(Clone)]
enum Pending {
    Node(Spot),
    Choice(Vec<Vec<Spot>>),
}

/// The nodes that a value fitting every node in `spots` has to fit, for each choice of the
/// `anyOf` and `oneOf` branch to fit and of whether `if` and `then` or `else` apply, up to
/// `MOST_ALTERNATIVES` choices: each node, what it references, and its `allOf` branches. A
/// choice with `false` among its nodes allows no value and is left out.
fn expand(reach: &Search<'_>, spots: &[Spot]) -> Vec<Factors> {
    let mut done = Vec::new();
    let start: Vec<Pending> = spots.iter().rev().cloned().map(Pending::Node).collect();
    let mut open: Vec<(Factors, Vec<Pending>)> = vec![(Vec::new(), start)];
    while let Some((mut factors, mut queue)) = open.pop() {
        let alive = loop {
            let Some(pending) = queue.pop() else {
                break true;
            };
            if factors.len() >= MOST_FACTORS || !reach.step() {
                break true;
            }
            let spot = match pending {
                Pending::Node(spot) => spot,
                Pending::Choice(options) => {
                    let mut options = options.into_iter();
                    let first = options.next();
                    for option in options {
                        if done.len() + open.len() < MOST_ALTERNATIVES {
                            let mut forked = queue.clone();
                            forked.extend(option.into_iter().rev().map(Pending::Node));
                            open.push((factors.clone(), forked));
                        }
                    }
                    queue.extend(first.into_iter().flatten().rev().map(Pending::Node));
                    continue;
                }
            };
            let object = match reach.value(&spot) {
                Some(Value::Bool(false)) => break false,
                Some(Value::Object(object)) => object,
                _ => continue,
            };
            queue.extend(branches(reach, &spot, &object).into_iter().rev());
            factors.push((spot, Value::Object(object)));
        };
        if alive {
            done.push(factors);
        }
    }
    done
}

/// What a value fitting the node `object` at `spot` has to fit besides it: what it references,
/// its `allOf` branches, a choice of its `anyOf` and of its `oneOf` branches, and a choice of
/// `if` with `then` or of `else`.
fn branches(reach: &Reach, spot: &Spot, object: &Map<String, Value>) -> Vec<Pending> {
    let below = |tokens: &[&str]| spot.child(tokens);
    let count = |keyword: &str| {
        object
            .get(keyword)
            .and_then(Value::as_array)
            .map_or(0, Vec::len)
    };
    let mut next = Vec::new();
    if let Some(Value::String(reference)) = object.get("$ref")
        && let Ok(Some(target)) = reach.resolve(spot, reference)
    {
        next.push(Pending::Node(target));
    }
    for index in 0..count("allOf") {
        next.push(Pending::Node(below(&["allOf", &index.to_string()])));
    }
    for keyword in ["anyOf", "oneOf"] {
        if count(keyword) > 0 {
            let options =
                (0..count(keyword)).map(|index| vec![below(&[keyword, &index.to_string()])]);
            next.push(Pending::Choice(options.collect()));
        }
    }
    if object.contains_key("if") {
        let mut taken = vec![below(&["if"])];
        taken.extend(object.contains_key("then").then(|| below(&["then"])));
        let other: Vec<Spot> = object
            .contains_key("else")
            .then(|| below(&["else"]))
            .into_iter()
            .collect();
        next.push(Pending::Choice(vec![taken, other]));
    }
    next
}

/// Up to `most` values of a kind in `mask` that every node in `spots` allows, as boon decides,
/// built from the nodes each choice of branches combines: the values a `const` or `enum` lists,
/// or values of each kind the nodes' `type` allows that meet their bounds, lengths, patterns,
/// formats, required properties, and item counts.
fn witness(reach: &Search<'_>, spots: &[Spot], mask: u8, depth: usize, most: usize) -> Vec<Value> {
    let mut found: Vec<Value> = Vec::new();
    if depth > DEEPEST {
        return found;
    }
    let fits = |value: &Value| {
        spots
            .iter()
            .all(|spot| reach.verify(spot, value) == Some(true))
    };
    for factors in expand(reach, spots) {
        let bits = factors
            .iter()
            .fold(mask, |bits, (_, node)| bits & typed(node));
        if let Some(values) = factors.iter().find_map(|(_, node)| allowed(node)) {
            let values = values
                .into_iter()
                .filter(|value| kind_of(value) & bits != 0);
            take(&mut found, values.cloned(), &fits, most);
        } else {
            for kind in ORDER.into_iter().filter(|kind| bits & kind != 0) {
                let values = match kind {
                    NULL => vec![Value::Null],
                    BOOLEAN => vec![Value::Bool(true), Value::Bool(false)],
                    INTEGER | FRACTION => numbers(&factors, kind),
                    STRING => strings(&factors),
                    ARRAY => arrays(reach, &factors, depth),
                    _ => objects(reach, &factors, depth),
                };
                take(&mut found, values.into_iter(), &fits, most);
                if found.len() >= most {
                    return found;
                }
            }
        }
        if found.len() >= most {
            return found;
        }
    }
    found
}

/// Adds to `found` each of `values` that `fits` and isn't in it yet, until it holds `most`.
fn take(
    found: &mut Vec<Value>,
    values: impl Iterator<Item = Value>,
    fits: &impl Fn(&Value) -> bool,
    most: usize,
) {
    for value in values {
        if found.len() >= most {
            return;
        }
        if !found.iter().any(|known| same(known, &value)) && fits(&value) {
            found.push(value);
        }
    }
}

/// The largest `keyword` among the nodes, a count.
fn largest(factors: &Factors, keyword: &str) -> Option<u64> {
    factors
        .iter()
        .filter_map(|(_, node)| node.get(keyword).and_then(Value::as_u64))
        .max()
}

/// Numbers of `kind` to try: 0, 1, -1, and a half, the numbers next to the bounds, the middle
/// between them, and multiples of each `multipleOf` near them. It keeps only numbers that a
/// double holds exactly, so that boon tests each one exactly.
fn numbers(factors: &Factors, kind: u8) -> Vec<Value> {
    let objects = factors.iter().filter_map(|(_, node)| node.as_object());
    let bounds @ (lower, upper) = bounds(objects);
    let steps: Vec<f64> = factors
        .iter()
        .filter_map(|(_, node)| node.get("multipleOf").and_then(Value::as_f64))
        .filter(|step| *step > 0.0)
        .collect();
    let mut all = vec![0.0, 1.0, -1.0, 0.5, -0.5];
    let (least, most) = whole_bounds(bounds);
    for edge in [least, most].into_iter().flatten() {
        all.push(edge);
        for step in &steps {
            all.push((edge / step).ceil() * step);
            all.push((edge / step).floor() * step);
        }
    }
    all.extend(&steps);
    if let Some((low, _)) = lower {
        all.extend([low + 0.5, low + 0.25]);
    }
    if let Some((high, _)) = upper {
        all.extend([high - 0.5, high - 0.25]);
    }
    if let (Some((low, _)), Some((high, _))) = (lower, upper) {
        all.push(low + (high - low) / 2.0);
    }
    all.into_iter()
        .filter(|number| super::numbers::held(*number))
        .filter_map(Number::from_f64)
        .map(Value::Number)
        .filter(|value| kind_of(value) == kind)
        .collect()
}

/// Strings to try: a sample of each `format`, each `pattern` rendered with its repetitions
/// grown step by step and padded to the least length, and letters of the least length.
fn strings(factors: &Factors) -> Vec<Value> {
    let least = largest(factors, "minLength").unwrap_or(0);
    let least = usize::try_from(least).unwrap_or(usize::MAX).min(4096);
    let mut all: Vec<String> = Vec::new();
    for (_, node) in factors {
        if let Some(format) = node.get("format").and_then(Value::as_str) {
            all.extend(samples(format).iter().map(|sample| (*sample).to_owned()));
        }
    }
    for (_, node) in factors {
        let Some(pattern) = node.get("pattern").and_then(Value::as_str) else {
            continue;
        };
        let Ok(hir) = regex_syntax::Parser::new().parse(pattern) else {
            continue;
        };
        for extra in 0..=u32::try_from(least.clamp(1, 32)).unwrap_or(32) {
            let mut text = String::new();
            if !render(&hir, extra, &mut text) {
                break;
            }
            let short = least.saturating_sub(text.chars().count());
            all.push(format!("{text}{}", "a".repeat(short)));
            all.push(format!("{}{text}", "a".repeat(short)));
            all.push(text);
        }
    }
    all.push("a".repeat(least.max(1)));
    all.push("a".repeat(least));
    let mut seen = BTreeSet::new();
    all.into_iter()
        .filter(|text| seen.insert(text.clone()))
        .map(Value::String)
        .collect()
}

/// A sample of each format that boon asserts.
fn samples(format: &str) -> &'static [&'static str] {
    match format {
        "date" => &["2000-01-01"],
        "date-time" => &["2000-01-01T00:00:00Z"],
        "time" => &["00:00:00Z"],
        "duration" => &["P1D"],
        "email" | "idn-email" => &["a@example.com"],
        "hostname" | "idn-hostname" => &["example.com"],
        "ipv4" => &["127.0.0.1"],
        "ipv6" => &["::1"],
        "uri" | "iri" => &["https://example.com/"],
        "uri-reference" | "iri-reference" | "uri-template" | "regex" => &["a"],
        "uuid" => &["00000000-0000-0000-0000-000000000000"],
        "json-pointer" => &["", "/a"],
        "relative-json-pointer" => &["0"],
        _ => &[],
    }
}

/// Appends to `out` a string that `hir` matches, with each repetition taken `extra` times more
/// than its least, as its most allows, and the first branch of each alternation. Each class
/// gives `a`, `0`, or `A` when it has one. `false` when `hir` matches no text this renders.
fn render(hir: &Hir, extra: u32, out: &mut String) -> bool {
    if out.len() > 4096 {
        return false;
    }
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => true,
        HirKind::Literal(literal) => match std::str::from_utf8(&literal.0) {
            Ok(text) => {
                out.push_str(text);
                true
            }
            Err(_) => false,
        },
        HirKind::Class(Class::Unicode(class)) => {
            let ranges: Vec<(char, char)> = class
                .ranges()
                .iter()
                .map(|r| (r.start(), r.end()))
                .collect();
            pick(&ranges).is_some_and(|picked| {
                out.push(picked);
                true
            })
        }
        HirKind::Class(Class::Bytes(class)) => {
            let ranges: Vec<(char, char)> = class
                .ranges()
                .iter()
                .filter(|r| r.start().is_ascii())
                .map(|r| (char::from(r.start()), char::from(r.end().min(0x7f))))
                .collect();
            pick(&ranges).is_some_and(|picked| {
                out.push(picked);
                true
            })
        }
        HirKind::Repetition(repetition) => {
            let count = repetition.min.saturating_add(extra);
            let count = repetition.max.map_or(count, |most| count.min(most));
            (0..count).all(|_| render(&repetition.sub, extra, out))
        }
        HirKind::Capture(capture) => render(&capture.sub, extra, out),
        HirKind::Concat(all) => all.iter().all(|part| render(part, extra, out)),
        HirKind::Alternation(all) => all.first().is_some_and(|part| render(part, extra, out)),
    }
}

/// A character in `ranges`: `a`, `0`, or `A` when one is there, else the first printable ASCII
/// character, else the first.
fn pick(ranges: &[(char, char)]) -> Option<char> {
    let has = |wanted: char| {
        ranges
            .iter()
            .any(|&(start, end)| start <= wanted && wanted <= end)
    };
    ['a', '0', 'A']
        .into_iter()
        .find(|wanted| has(*wanted))
        .or_else(|| (' '..='~').find(|wanted| has(*wanted)))
        .or_else(|| ranges.first().map(|&(start, _)| start))
}

/// An array to try: as many items as `minItems` and `minContains` ask, each a value that its
/// `prefixItems` or `items` schema and every `contains` allow, distinct under `uniqueItems`.
fn arrays(reach: &Search<'_>, factors: &Factors, depth: usize) -> Vec<Value> {
    let contained: Vec<Spot> = factors
        .iter()
        .filter(|(_, node)| node.get("contains").is_some())
        .map(|(spot, _)| spot.child(&["contains"]))
        .collect();
    let mut count = largest(factors, "minItems").unwrap_or(0);
    if !contained.is_empty() {
        count = count.max(largest(factors, "minContains").unwrap_or(1));
    }
    let Ok(count) = usize::try_from(count) else {
        return Vec::new();
    };
    if count > 64 {
        return Vec::new();
    }
    let unique = factors
        .iter()
        .any(|(_, node)| node.get("uniqueItems") == Some(&Value::Bool(true)));
    let mut built: BTreeMap<Vec<Spot>, Vec<Value>> = BTreeMap::new();
    let mut items: Vec<Value> = Vec::new();
    for index in 0..count {
        let mut spots: Vec<Spot> = factors
            .iter()
            .filter_map(|(spot, node)| {
                if index < length(node, "prefixItems") {
                    Some(spot.child(&["prefixItems", &index.to_string()]))
                } else {
                    node.get("items").map(|_| spot.child(&["items"]))
                }
            })
            .collect();
        spots.extend(contained.iter().cloned());
        let options = built
            .entry(spots.clone())
            .or_insert_with(|| witness(reach, &spots, ALL, depth + 1, MOST_ITEMS));
        let choice = if unique {
            options
                .iter()
                .find(|value| !items.iter().any(|item| same(item, value)))
        } else {
            options.first()
        };
        let Some(choice) = choice else {
            return Vec::new();
        };
        items.push(choice.clone());
    }
    vec![Value::Array(items)]
}

/// An object to try: each property the nodes require, with those `dependentRequired` adds and
/// as many more as `minProperties` asks, each a value that every schema the nodes give it
/// allows.
fn objects(reach: &Search<'_>, factors: &Factors, depth: usize) -> Vec<Value> {
    let mut names: Vec<String> = Vec::new();
    let add = |names: &mut Vec<String>, name: &str| {
        if !names.iter().any(|known| known == name) {
            names.push(name.to_owned());
        }
    };
    for (_, node) in factors {
        for name in node
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(name) = name.as_str() {
                add(&mut names, name);
            }
        }
    }
    loop {
        let before = names.len();
        for (_, node) in factors {
            let Some(all) = node.get("dependentRequired").and_then(Value::as_object) else {
                continue;
            };
            for (name, wanted) in all {
                if names.contains(name) {
                    for wanted in wanted
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                    {
                        add(&mut names, wanted);
                    }
                }
            }
        }
        if names.len() == before {
            break;
        }
    }
    let least = largest(factors, "minProperties").unwrap_or(0);
    let least = usize::try_from(least).unwrap_or(usize::MAX);
    for (_, node) in factors {
        for name in node
            .get("properties")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(name, _)| name)
        {
            if names.len() >= least {
                break;
            }
            add(&mut names, name);
        }
    }
    let mut filler = 0;
    while names.len() < least && names.len() <= 64 {
        add(&mut names, &format!("p{filler}"));
        filler += 1;
    }
    if names.len() > 64 {
        return Vec::new();
    }
    let mut object = Map::new();
    for name in names {
        let spots: Vec<Spot> = factors
            .iter()
            .filter_map(|(spot, node)| {
                if node
                    .get("properties")
                    .and_then(|all| all.get(&name))
                    .is_some()
                {
                    Some(spot.child(&["properties", &name]))
                } else if node.get("patternProperties").is_none() {
                    node.get("additionalProperties")
                        .map(|_| spot.child(&["additionalProperties"]))
                } else {
                    None
                }
            })
            .collect();
        let Some(value) = witness(reach, &spots, ALL, depth + 1, 1).into_iter().next() else {
            return Vec::new();
        };
        object.insert(name, value);
    }
    vec![Value::Object(object)]
}
