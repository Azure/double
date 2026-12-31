//! Every item the use case puts in scope is accounted for. Select-scope quotes each paragraph,
//! list item, table row, and code block of the use case as a requirement, with the fields and
//! behaviors it names, or sets it aside with a reason. The scenarios then cover each requirement
//! and each name it lists, or say in an `unsupported` entry why they can't.
use crate::{
    Defect, defect,
    markdown::{self, Block, Document, Kind, collapse},
    scope::{items, text},
};
use azure_double_markdown::without_list_markers;
use serde_json::Value;
use std::collections::BTreeSet;

/// The strings in an array field.
fn strings<'v>(value: &'v Value, key: &str) -> Vec<&'v str> {
    items(value, key).iter().filter_map(Value::as_str).collect()
}

/// Checks the scope's accounting of the use case: each requirement's names against its quote,
/// and, when the use case is given, every block against the requirements and set-aside entries.
/// A scope without requirements predates the accounting; `required` says whether the contract
/// asks for the use case to check it against.
pub(crate) fn account(scope: &Value, use_case: Option<&str>, required: bool) -> Vec<Defect> {
    let mut defects = Vec::new();
    let requirements = items(scope, "requirements");
    let mut ids = BTreeSet::new();
    for requirement in requirements {
        let id = text(requirement, "id");
        if !ids.insert(id) {
            defects.push(defect("requirement-id-repeated", id));
        }
        defects.extend(names(requirement));
    }
    let Some(use_case) = use_case else {
        if required {
            defects.push(defect("use-case-missing", ""));
        }
        return defects;
    };
    if !required && requirements.is_empty() && items(scope, "set_aside").is_empty() {
        return defects;
    }
    let document = markdown::parse(use_case);
    for requirement in requirements {
        let quote = collapse(text(requirement, "quote"));
        if let Some(code) = misquoted(&quote, &document.blocks) {
            defects.push(defect(code, text(requirement, "id")));
        }
    }
    defects.extend(accounted(scope, &document));
    defects
}

/// Each code span the requirement quotes is a name or context, and each name and context entry
/// is in the quote.
fn names(requirement: &Value) -> Vec<Defect> {
    let id = text(requirement, "id");
    let quote = collapse(text(requirement, "quote"));
    let names = strings(requirement, "names");
    let context = strings(requirement, "context");
    let mut defects = Vec::new();
    for span in markdown::code_spans(&quote) {
        if !names.contains(&span.as_str()) && !context.contains(&span.as_str()) {
            defects.push(defect("name-unclassified", format!("{id}: {span}")));
        }
    }
    let lower = quote.to_lowercase();
    for name in names.iter().chain(&context) {
        if !lower.contains(&collapse(name).to_lowercase()) {
            defects.push(defect("name-not-quoted", format!("{id}: {name}")));
        }
    }
    defects
}

/// Whether `quote` is the whole of `block`. A list item's quote may start with a list marker,
/// which isn't compared.
fn quotes(quote: &str, block: &Block) -> bool {
    block.text == quote || block.kind == Kind::Item && block.text == without_list_markers(quote)
}

/// Why a quote isn't one whole block of the use case, if it isn't.
fn misquoted(quote: &str, blocks: &[Block]) -> Option<&'static str> {
    if blocks.iter().any(|block| quotes(quote, block)) {
        return None;
    }
    let contained = blocks
        .iter()
        .filter(|block| quote.contains(&block.text))
        .count();
    let part = !quote.is_empty() && blocks.iter().any(|block| block.text.contains(quote));
    if contained >= 2 || part {
        Some("quote-not-one-block")
    } else {
        Some("quote-not-in-use-case")
    }
}

/// Every block is quoted by a requirement or a set-aside entry, or sits under a set-aside
/// heading; every set-aside quote and heading is in the use case.
fn accounted(scope: &Value, document: &Document) -> Vec<Defect> {
    let mut defects = Vec::new();
    let mut quoted: Vec<String> = items(scope, "requirements")
        .iter()
        .map(|requirement| collapse(text(requirement, "quote")))
        .collect();
    let mut headings = BTreeSet::new();
    for entry in items(scope, "set_aside") {
        if entry.get("heading").is_some() {
            let heading = collapse(text(entry, "heading"));
            if !document.headings.contains(&heading) {
                defects.push(defect("heading-not-in-use-case", heading.clone()));
            }
            headings.insert(heading);
        } else {
            let quote = collapse(text(entry, "quote"));
            if !document.blocks.iter().any(|block| quotes(&quote, block)) {
                defects.push(defect("quote-not-in-use-case", quote.clone()));
            }
            quoted.push(quote);
        }
    }
    for block in &document.blocks {
        let set_aside = block.headings.iter().any(|h| headings.contains(h));
        if !set_aside && !quoted.iter().any(|quote| quotes(quote, block)) {
            defects.push(defect("use-case-unaccounted", block.text.clone()));
        }
    }
    defects
}

/// Text reduced for comparing names: lower case, with `_` and `-` as spaces and each run of
/// whitespace as one space, so `check existence` matches `check_existence`.
fn plain(text: &str) -> String {
    collapse(&text.to_lowercase().replace(['_', '-'], " "))
}

/// Collects the string leaves of a case field into `into`.
fn leaves(value: &Value, into: &mut String) {
    match value {
        Value::String(text) => {
            into.push(' ');
            into.push_str(text);
        }
        Value::Array(entries) => entries.iter().for_each(|entry| leaves(entry, into)),
        Value::Object(fields) => fields.values().for_each(|field| leaves(field, into)),
        _ => {}
    }
}

/// The scenarios cover every requirement: a required scenario that lists the requirement in
/// `covers` and whose action or expected result mentions every name the requirement lists, or
/// an `unsupported` entry for the requirement or for the names no scenario can assert. A name
/// that appears only in the initial state, comparison rules, or conditions doesn't count, so a
/// rule such as "ignore `keyVaultDns`" can't stand in for checking it.
pub(crate) fn cover(scenarios: &Value, scope: &Value) -> Vec<Defect> {
    let mut defects = Vec::new();
    let unsupported = items(scenarios, "unsupported");
    for requirement in items(scope, "requirements") {
        let id = text(requirement, "id");
        let declared: Vec<&Value> = unsupported
            .iter()
            .filter(|entry| text(entry, "item") == id)
            .collect();
        if declared.iter().any(|entry| entry.get("names").is_none()) {
            continue;
        }
        let excused: BTreeSet<&str> = declared
            .iter()
            .flat_map(|entry| strings(entry, "names"))
            .collect();
        let covering: Vec<&Value> = items(scenarios, "scenarios")
            .iter()
            .filter(|entry| entry["required"].as_bool() != Some(false))
            .filter(|entry| strings(entry, "covers").contains(&id))
            .collect();
        if covering.is_empty() {
            defects.push(defect("requirement-uncovered", id));
            continue;
        }
        let mut said = String::new();
        for entry in &covering {
            leaves(&entry["case"]["action"], &mut said);
            leaves(&entry["case"]["expected_result"], &mut said);
        }
        let said = plain(&said);
        for name in strings(requirement, "names") {
            if !excused.contains(name) && !said.contains(&plain(name)) {
                defects.push(defect("requirement-narrowed", format!("{id}: {name}")));
            }
        }
    }
    defects
}
