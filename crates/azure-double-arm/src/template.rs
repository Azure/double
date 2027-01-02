//! The template language of a deployment at resource group scope.
//!
//! A string that starts with `[` and ends with `]` is an
//! [expression](https://learn.microsoft.com/en-us/azure/azure-resource-manager/templates/template-expressions),
//! and one that starts with `[[` is a literal that loses its first bracket. An expression is a
//! function call, a string in single quotes, where `''` is one quote, or an integer, with any
//! number of property references `.name` and indexes `[...]` after it. [`FUNCTIONS`] names the
//! functions that Azure Double evaluates. The names of functions, parameters, variables and
//! properties compare without regard to case.
//!
//! [`Template::plan`] reads the whole template before a deployment writes anything: every
//! expression must parse and call functions in [`FUNCTIONS`], every expression that a parameter,
//! a resource or an output uses must evaluate, and every resource must have a type and an API
//! version that a running service serves. The value of `reference()` is the exception, because it
//! exists only once the resource does: the plan evaluates which resource it reads and what
//! stands beside it, and the deployment reads that resource when it needs the value. An error in
//! an expression that uses a `reference()` can therefore come after resources are written.
//!
//! A template can make an evaluation as long or as deep as its author likes, so [`BUDGET`],
//! [`DEPTH`] and [`NESTING`] bound one.

use std::cell::{Cell, RefCell};

use serde_json::{Map, Value, json};

use crate::{relaxed::Declaration, unique::unique_string};

/// The functions that Azure Double evaluates, in alphabetical order.
pub(crate) const FUNCTIONS: [&str; 10] = [
    "concat",
    "format",
    "parameters",
    "reference",
    "resourceGroup",
    "resourceId",
    "subscription",
    "tenant",
    "uniqueString",
    "variables",
];

/// How many resources
/// [a template may declare](https://learn.microsoft.com/en-us/azure/azure-resource-manager/templates/best-practices#template-limits).
const RESOURCES: usize = 800;

/// How many characters and values one evaluation may produce: Azure Double's own limit.
const BUDGET: usize = 16_000_000;

/// How deep values, calls, parameters and variables may nest while they're evaluated: Azure
/// Double's own limit.
const DEPTH: usize = 256;

/// How deep the calls and indexes of one expression may nest, and how many property references
/// and indexes it may hold: Azure Double's own limits.
const NESTING: (usize, usize) = (64, 256);

/// The members of a resource that say how to deploy it and aren't part of what its provider
/// gets.
const OWN_MEMBERS: [&str; 7] = [
    "apiVersion",
    "comments",
    "dependsOn",
    "metadata",
    "name",
    "resources",
    "type",
];

/// The members of a resource that change how Azure deploys it in a way that Azure Double
/// doesn't emulate.
const REFUSED_MEMBERS: [&str; 10] = [
    "asserts",
    "condition",
    "copy",
    "existing",
    "extension",
    "import",
    "resourceGroup",
    "resources",
    "scope",
    "subscriptionId",
];

/// Why a template can't be deployed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// An expression doesn't parse: where it is, the expression and what's wrong.
    Syntax {
        place: String,
        expression: String,
        problem: String,
    },
    /// A required parameter has no value: where the template declares it.
    Missing(Declaration),
    /// Resources depend on each other: the ID of the first of them in the template.
    Circular(String),
    /// A case that Azure Double doesn't emulate, as the sentence that says so.
    Unsupported(String),
}

fn unsupported<T>(message: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal::Unsupported(message.into()))
}

/// The resource group that a deployment deploys into.
#[derive(Debug)]
pub(crate) struct Scope {
    /// What `subscription()` returns.
    pub(crate) subscription: Value,
    /// What `resourceGroup()` returns.
    pub(crate) group: Value,
    /// What `tenant()` returns.
    pub(crate) tenant: Value,
    pub(crate) subscription_id: String,
    pub(crate) group_name: String,
}

/// A template, the parameters a request supplies for it and where it's deployed.
#[derive(Debug)]
pub(crate) struct Template<'a> {
    pub(crate) source: &'a Map<String, Value>,
    pub(crate) supplied: &'a Map<String, Value>,
    pub(crate) declarations: &'a [Declaration],
    pub(crate) scope: &'a Scope,
}

/// A resource of a template, ready to deploy.
#[derive(Debug)]
pub(crate) struct Resource {
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) location: Option<String>,
    /// The resources that must exist first, as positions in [`Plan::resources`], in the
    /// template's order.
    pub(crate) needs: Vec<usize>,
    /// Where the template declares the resource.
    place: String,
    /// What the provider gets, before its expressions are evaluated.
    body: Value,
}

/// What a deployment does.
#[derive(Debug)]
pub(crate) struct Plan<'a> {
    template: &'a Template<'a>,
    /// The deployment's `parameters`, as Azure reports them.
    pub(crate) parameters: Map<String, Value>,
    pub(crate) resources: Vec<Resource>,
    /// The resources as positions in `resources`, each group after the groups it depends on.
    pub(crate) waves: Vec<Vec<usize>>,
}

/// Reads the properties of the resource with an ID at an API version, for `reference()`.
pub(crate) type Read<'r> = dyn Fn(&str, &str) -> Result<Value, Refusal> + 'r;

/// The API versions at which a running service serves a resource type: none when no service does.
pub(crate) type Versions<'v> = dyn Fn(&str) -> Vec<&'static str> + 'v;

impl<'a> Template<'a> {
    /// Checks the whole template and works out what its deployment does.
    ///
    /// # Errors
    ///
    /// The first reason not to deploy the template. An expression that doesn't parse comes before
    /// every other one.
    pub(crate) fn plan(&'a self, versions: &Versions<'_>) -> Result<Plan<'a>, Refusal> {
        let mut unknown = None;
        for part in ["parameters", "variables", "resources", "outputs"] {
            if let Some(value) = named(self.source, part) {
                walk(value, &format!("template.{part}"), &mut unknown)?;
            }
        }
        if let Some(refusal) = unknown {
            return Err(refusal);
        }
        self.members()?;

        let evaluator = Evaluator::new(self);
        let mut plan = Plan {
            template: self,
            parameters: Map::new(),
            resources: self.resources(&evaluator, versions)?,
            waves: Vec::new(),
        };
        plan.parameters = self.parameters(&evaluator)?;
        plan.link(&evaluator)?;
        plan.waves = waves(&plan.resources)?;
        plan.check_outputs(&evaluator)?;
        Ok(plan)
    }

    /// The member `part` of the template, when it's an object.
    fn part(&self, part: &str) -> Option<&'a Map<String, Value>> {
        named(self.source, part).and_then(Value::as_object)
    }

    /// Refuses a template whose own members Azure Double doesn't read as Azure would.
    fn members(&self) -> Result<(), Refusal> {
        for (name, value) in self.source {
            let known = match name.to_ascii_lowercase().as_str() {
                "metadata" => true,
                "$schema" | "contentversion" => value.is_string(),
                "parameters" | "variables" | "outputs" => value.is_object() || value.is_null(),
                "resources" => value.is_array(),
                _ => absent(value),
            };
            if !known {
                return unsupported(format!(
                    "Azure Double doesn't emulate a template with this '{name}'."
                ));
            }
        }
        let group_schema = named(self.source, "$schema")
            .and_then(Value::as_str)
            .is_some_and(|schema| {
                schema
                    .trim_end_matches('#')
                    .to_ascii_lowercase()
                    .ends_with("/deploymenttemplate.json")
            });
        if !group_schema {
            return unsupported(
                "Azure Double deploys only a template whose '$schema' is a deploymentTemplate.json \
                 schema, the one for a resource group.",
            );
        }
        for part in ["contentVersion", "resources"] {
            if named(self.source, part).is_none() {
                return unsupported(format!(
                    "Azure Double doesn't emulate a template without '{part}'."
                ));
            }
        }
        if self
            .part("variables")
            .is_some_and(|variables| named(variables, "copy").is_some())
        {
            return unsupported("Azure Double doesn't emulate 'copy' in 'template.variables'.");
        }
        for part in ["variables", "outputs"] {
            let place = format!("template.{part}");
            if let Some(place) = self.part(part).and_then(|members| copies(members, &place)) {
                return unsupported(format!(
                    "Azure Double doesn't emulate the 'copy' at '{place}'."
                ));
            }
        }
        Ok(())
    }

    /// Each declared parameter with its type and value, as Azure reports them.
    fn parameters(&self, evaluator: &Evaluator<'_>) -> Result<Map<String, Value>, Refusal> {
        let none = Map::new();
        let declared = self.part("parameters").unwrap_or(&none);
        for name in self.supplied.keys() {
            if named(declared, name).is_none() {
                return unsupported(format!(
                    "Azure Double doesn't emulate a value for the parameter '{name}', which the \
                     template doesn't declare."
                ));
            }
        }
        // In the template's order, so that the first missing one is the one that Azure names.
        let mut reported = Map::new();
        for declaration in self.declarations {
            let name = &declaration.name;
            let value = evaluator.parameter(name, "template.parameters")?;
            let kind = named(declared, name)
                .and_then(kind_of)
                .unwrap_or(Kind::Object);
            reported.insert(camel_case(name), kind.report(&value));
        }
        Ok(reported)
    }

    /// The template's resources, each without what it depends on.
    fn resources(
        &self,
        evaluator: &Evaluator<'_>,
        versions: &Versions<'_>,
    ) -> Result<Vec<Resource>, Refusal> {
        let declared = named(self.source, "resources")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        if declared.len() > RESOURCES {
            return unsupported(format!(
                "Azure Double doesn't emulate a template with more than {RESOURCES} resources."
            ));
        }
        // Types come first, so that a template is refused for one whatever else it holds.
        let mut kinds = Vec::new();
        for (index, resource) in declared.iter().enumerate() {
            let place = format!("template.resources[{index}]");
            let Some(resource) = resource.as_object() else {
                return unsupported(format!(
                    "Azure Double doesn't emulate the resource at '{place}', which isn't an object."
                ));
            };
            let kind = evaluator.required(resource, "type", &place)?;
            if kind.eq_ignore_ascii_case("Microsoft.Resources/deployments") {
                return unsupported(format!(
                    "Azure Double doesn't emulate the nested deployment at '{place}'."
                ));
            }
            let served = versions(&kind);
            if served.is_empty() {
                return unsupported(format!(
                    "Azure Double doesn't deploy the resource type '{kind}' at '{place}'. No \
                     running service serves it."
                ));
            }
            kinds.push((resource, place, kind, served));
        }
        let mut resources: Vec<Resource> = Vec::new();
        for (resource, place, kind, served) in kinds {
            let version = evaluator.required(resource, "apiVersion", &place)?;
            if !served.contains(&version.as_str()) {
                return unsupported(format!(
                    "Azure Double doesn't serve '{kind}' at the apiVersion '{version}' of \
                     '{place}'. It serves {}.",
                    served.join(", ")
                ));
            }
            let resource = self.resource(evaluator, resource, place, kind, version)?;
            if resources
                .iter()
                .any(|other| other.id.eq_ignore_ascii_case(&resource.id))
            {
                return unsupported(format!(
                    "Azure Double doesn't emulate a template that declares '{}' more than once.",
                    resource.id
                ));
            }
            resources.push(resource);
        }
        Ok(resources)
    }

    fn resource(
        &self,
        evaluator: &Evaluator<'_>,
        source: &Map<String, Value>,
        place: String,
        kind: String,
        version: String,
    ) -> Result<Resource, Refusal> {
        for (name, value) in source {
            let refused = REFUSED_MEMBERS
                .iter()
                .any(|refused| refused.eq_ignore_ascii_case(name));
            if refused && !absent(value) {
                return unsupported(format!("Azure Double doesn't emulate '{place}.{name}'."));
            }
        }
        if let Some(copy) = copies(source, &place) {
            return unsupported(format!("Azure Double doesn't emulate '{copy}'."));
        }
        let name = evaluator.required(source, "name", &place)?;
        let id = self
            .scope
            .resource_id(&kind, &name.split('/').collect::<Vec<_>>())
            .ok_or_else(|| {
                Refusal::Unsupported(format!(
                    "Azure Double doesn't emulate the name '{name}' of '{place}' for the type \
                     '{kind}'. A name has one part for each part of the type after its namespace, \
                     and each part is made of letters, digits, '-', '.', '_', '(' and ')'."
                ))
            })?;
        let location = match named(source, "location") {
            None | Some(Value::Null) => None,
            Some(_) => Some(evaluator.required(source, "location", &place)?),
        };
        let body = source
            .iter()
            .filter(|(name, _)| !OWN_MEMBERS.iter().any(|own| own.eq_ignore_ascii_case(name)))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        Ok(Resource {
            id,
            kind,
            name,
            version,
            location,
            needs: Vec::new(),
            place,
            body: Value::Object(body),
        })
    }
}

impl Plan<'_> {
    /// Works out which resources each resource needs, from its `dependsOn` and from the
    /// resources that its expressions read with `reference()`.
    fn link(&mut self, evaluator: &Evaluator<'_>) -> Result<(), Refusal> {
        let source = named(self.template.source, "resources");
        for index in 0..self.resources.len() {
            let resource = &self.resources[index];
            let place = format!("{}.dependsOn", resource.place);
            let listed = source
                .and_then(|resources| resources.get(index)?.as_object())
                .and_then(|source| named(source, "dependsOn"))
                .filter(|listed| !listed.is_null());
            let mut needs = Vec::new();
            if let Some(listed) = listed {
                let Value::Array(listed) = evaluator.value(listed, &place, References::Refused)?
                else {
                    return unsupported(format!(
                        "Azure Double doesn't emulate a '{place}' that isn't an array."
                    ));
                };
                for name in listed {
                    let found = name.as_str().and_then(|name| self.find(name));
                    let Some(found) = found else {
                        return unsupported(format!(
                            "Azure Double doesn't emulate {name} in '{place}', which isn't the \
                             name or the ID of exactly one resource in the template."
                        ));
                    };
                    needs.push(found);
                }
            }
            let read = RefCell::new(Vec::new());
            evaluator.value(&resource.body, &resource.place, References::Noted(&read))?;
            for reference in read.take() {
                let (id, _) = self.target(&reference)?;
                needs.extend(self.position(&id));
            }
            needs.sort_unstable();
            needs.dedup();
            self.resources[index].needs = needs;
        }
        Ok(())
    }

    /// The position of the resource with an ID.
    fn position(&self, id: &str) -> Option<usize> {
        self.resources
            .iter()
            .position(|resource| resource.id.eq_ignore_ascii_case(id))
    }

    /// The position of the only resource that `name` names: by its ID, by its type and name as
    /// its ID ends with them, or by its name.
    fn find(&self, name: &str) -> Option<usize> {
        let named = |resource: &Resource| {
            resource.name.eq_ignore_ascii_case(name)
                || resource.id.eq_ignore_ascii_case(name)
                || resource
                    .id
                    .split_once("/providers/")
                    .is_some_and(|(_, end)| end.eq_ignore_ascii_case(name))
        };
        let mut found = (0..self.resources.len()).filter(|index| named(&self.resources[*index]));
        let first = found.next();
        first.filter(|_| found.next().is_none())
    }

    /// The ID and the API version that a `reference()` reads.
    fn target(&self, reference: &Reference) -> Result<(String, String), Refusal> {
        let Reference {
            name,
            version,
            place,
        } = reference;
        let found = self.find(name).map(|index| &self.resources[index]);
        let id = found.map_or(name, |resource| &resource.id);
        let Some(version) = version
            .as_ref()
            .or_else(|| found.map(|resource| &resource.version))
        else {
            return unsupported(format!(
                "Azure Double doesn't emulate the reference() of '{name}' at '{place}'. A \
                 resource that the template doesn't declare, or declares more than once by that \
                 name, needs its resource ID and an API version."
            ));
        };
        let whole = id.starts_with('/') && id.split('/').skip(1).all(plain);
        if !whole || !plain(version) {
            return unsupported(format!(
                "Azure Double doesn't emulate the reference() of '{name}' at '{version}' in \
                 '{place}', which isn't a resource ID and an API version."
            ));
        }
        Ok((id.clone(), version.clone()))
    }

    /// Checks each output as far as it can be evaluated before the resources exist.
    fn check_outputs(&self, evaluator: &Evaluator<'_>) -> Result<(), Refusal> {
        let none = Map::new();
        for (name, output) in self.template.part("outputs").unwrap_or(&none) {
            let place = format!("template.outputs.{name}");
            let (kind, source) = output_parts(output, &place)?;
            let read = RefCell::new(Vec::new());
            let value = evaluator.value(source, &place, References::Noted(&read))?;
            let read = read.take();
            // A value that depends on a `reference()` as a whole is null here, and has no type yet.
            if read.is_empty() || !value.is_null() {
                kind.check(&value, &place)?;
            }
            for reference in read {
                self.target(&reference)?;
            }
        }
        Ok(())
    }

    /// What the provider of the resource at `index` gets.
    ///
    /// # Errors
    ///
    /// Why an expression in it can't be evaluated.
    pub(crate) fn body(&self, index: usize, read: &Read<'_>) -> Result<Value, Refusal> {
        let resource = &self.resources[index];
        Evaluator::new(self.template).value(
            &resource.body,
            &resource.place,
            References::Read(&|reference| {
                let (id, version) = self.target(&reference)?;
                read(&id, &version)
            }),
        )
    }

    /// The deployment's `outputs`, as Azure reports them, or `None` when the template has none.
    ///
    /// # Errors
    ///
    /// Why an output can't be evaluated.
    pub(crate) fn outputs(&self, read: &Read<'_>) -> Result<Option<Map<String, Value>>, Refusal> {
        let Some(declared) = self.template.part("outputs") else {
            return Ok(None);
        };
        let evaluator = Evaluator::new(self.template);
        let mut outputs = Map::new();
        for (name, output) in declared {
            let place = format!("template.outputs.{name}");
            let (kind, source) = output_parts(output, &place)?;
            let value = evaluator.value(
                source,
                &place,
                References::Read(&|reference| {
                    let (id, version) = self.target(&reference)?;
                    read(&id, &version)
                }),
            )?;
            kind.check(&value, &place)?;
            outputs.insert(camel_case(name), kind.report(&value));
        }
        Ok((!outputs.is_empty()).then_some(outputs))
    }
}

/// The type and the value of an output.
fn output_parts<'o>(output: &'o Value, place: &str) -> Result<(Kind, &'o Value), Refusal> {
    let members = output.as_object();
    for name in members.into_iter().flat_map(Map::keys) {
        if !["type", "value", "metadata"]
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name))
        {
            return unsupported(format!("Azure Double doesn't emulate '{place}.{name}'."));
        }
    }
    let value = members.and_then(|output| named(output, "value"));
    match (kind_of(output), value) {
        (Some(kind), Some(value)) => Ok((kind, value)),
        _ => unsupported(format!(
            "Azure Double doesn't emulate the output at '{place}' without a type it knows and a \
             value."
        )),
    }
}

/// The resources in groups, each after the groups that it needs.
fn waves(resources: &[Resource]) -> Result<Vec<Vec<usize>>, Refusal> {
    let mut unmet: Vec<usize> = resources.iter().map(|one| one.needs.len()).collect();
    let mut needed_by = vec![Vec::new(); resources.len()];
    for (index, resource) in resources.iter().enumerate() {
        for need in &resource.needs {
            needed_by[*need].push(index);
        }
    }
    let mut ready: Vec<usize> = (0..resources.len())
        .filter(|index| unmet[*index] == 0)
        .collect();
    let mut waves = Vec::new();
    while !ready.is_empty() {
        let mut next = Vec::new();
        for waiting in ready.iter().flat_map(|index| &needed_by[*index]) {
            unmet[*waiting] -= 1;
            if unmet[*waiting] == 0 {
                next.push(*waiting);
            }
        }
        next.sort_unstable();
        waves.push(std::mem::replace(&mut ready, next));
    }
    let circular =
        (0..resources.len()).find(|index| unmet[*index] > 0 && needs_itself(resources, *index));
    circular.map_or(Ok(waves), |index| {
        Err(Refusal::Circular(resources[index].id.clone()))
    })
}

/// Whether the resource at `index` needs itself, directly or through others.
fn needs_itself(resources: &[Resource], index: usize) -> bool {
    let mut seen = vec![false; resources.len()];
    let mut next = resources[index].needs.clone();
    while let Some(need) = next.pop() {
        if need == index {
            return true;
        }
        if !std::mem::replace(&mut seen[need], true) {
            next.extend(&resources[need].needs);
        }
    }
    false
}

/// Whether `part` is one segment of a path that needs no encoding.
pub(crate) fn plain(part: &str) -> bool {
    !part.is_empty()
        && !part.chars().all(|character| character == '.')
        && part
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "-._()".contains(character))
}

impl Scope {
    /// The ID of a resource in the group, or `None` when `names` don't fit the type.
    fn resource_id(&self, kind: &str, names: &[&str]) -> Option<String> {
        resource_id(&self.subscription_id, &self.group_name, kind, names)
    }
}

/// The ID of a resource, or `None` when `names` don't fit the type.
fn resource_id(subscription: &str, group: &str, kind: &str, names: &[&str]) -> Option<String> {
    use std::fmt::Write as _;

    let (namespace, types) = kind.split_once('/')?;
    let types: Vec<&str> = types.split('/').collect();
    let fits = types.len() == names.len()
        && [subscription, group, namespace]
            .iter()
            .chain(&types)
            .chain(names)
            .all(|part| plain(part));
    let mut id =
        format!("/subscriptions/{subscription}/resourceGroups/{group}/providers/{namespace}");
    for (kind, name) in types.iter().zip(names) {
        let _ = write!(id, "/{kind}/{name}");
    }
    fits.then_some(id)
}

/// The member of `object` with a name, whatever its case.
pub(crate) fn named<'v>(object: &'v Map<String, Value>, name: &str) -> Option<&'v Value> {
    object.get(name).or_else(|| {
        object
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value)
    })
}

/// Whether a member says nothing: `null`, or an empty array or object.
pub(crate) fn absent(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(members) => members.is_empty(),
        _ => false,
    }
}

/// Where an object holds a `copy` array, which repeats a property.
fn copies(object: &Map<String, Value>, place: &str) -> Option<String> {
    object.iter().find_map(|(name, value)| {
        let place = format!("{place}.{name}");
        if name.eq_ignore_ascii_case("copy") && value.is_array() {
            return Some(place);
        }
        copies_in(value, &place)
    })
}

fn copies_in(value: &Value, place: &str) -> Option<String> {
    match value {
        Value::Object(members) => copies(members, place),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .find_map(|(index, item)| copies_in(item, &format!("{place}[{index}]"))),
        _ => None,
    }
}

/// A name as Azure reports a parameter or an output: the capital letters it starts with become
/// small, except the last of them when a small letter follows it, as `NewNSG` becomes `newNSG`.
fn camel_case(name: &str) -> String {
    let characters: Vec<char> = name.chars().collect();
    let capitals = characters
        .iter()
        .take_while(|character| character.is_uppercase())
        .count();
    let small = if capitals > 1 && capitals < characters.len() {
        capitals - 1
    } else {
        capitals
    };
    characters
        .iter()
        .enumerate()
        .flat_map(|(index, character)| {
            let lower = index < small;
            lower
                .then(|| character.to_lowercase())
                .into_iter()
                .flatten()
                .chain((!lower).then_some(*character))
        })
        .collect()
}

/// The type of a parameter or an output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Array,
    Bool,
    Int,
    Object,
    SecureObject,
    SecureString,
    String,
}

/// The type that a parameter or an output declares, when Azure Double knows it.
fn kind_of(declaration: &Value) -> Option<Kind> {
    let name = named(declaration.as_object()?, "type")?.as_str()?;
    [
        Kind::Array,
        Kind::Bool,
        Kind::Int,
        Kind::Object,
        Kind::SecureObject,
        Kind::SecureString,
        Kind::String,
    ]
    .into_iter()
    .find(|kind| kind.name().eq_ignore_ascii_case(name))
}

impl Kind {
    /// The type as Azure reports it.
    const fn name(self) -> &'static str {
        match self {
            Self::Array => "Array",
            Self::Bool => "Bool",
            Self::Int => "Int",
            Self::Object => "Object",
            Self::SecureObject => "SecureObject",
            Self::SecureString => "SecureString",
            Self::String => "String",
        }
    }

    /// A parameter or an output as Azure reports it. A secure one has no value.
    fn report(self, value: &Value) -> Value {
        match self {
            Self::SecureObject | Self::SecureString => json!({"type": self.name()}),
            _ => json!({"type": self.name(), "value": value}),
        }
    }

    fn check(self, value: &Value, place: &str) -> Result<(), Refusal> {
        let fits = match self {
            Self::Array => value.is_array(),
            Self::Bool => value.is_boolean(),
            Self::Int => value.is_i64(),
            Self::Object | Self::SecureObject => value.is_object(),
            Self::SecureString | Self::String => value.is_string(),
        };
        if fits {
            return Ok(());
        }
        unsupported(format!(
            "Azure Double doesn't emulate a value of '{place}' that isn't of its type, {}.",
            self.name()
        ))
    }
}

/// A parsed expression.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Expression {
    Text(String),
    Integer(i64),
    Call(String, Vec<Expression>),
    Property(Box<Expression>, String),
    Index(Box<Expression>, Box<Expression>),
}

impl Expression {
    /// Visits this expression and the ones inside it, until `visit` says not to look inside one.
    fn visit<'e, E>(&'e self, visit: &mut dyn FnMut(&'e Self) -> Result<bool, E>) -> Result<(), E> {
        if !visit(self)? {
            return Ok(());
        }
        match self {
            Self::Text(_) | Self::Integer(_) => Ok(()),
            Self::Call(_, arguments) => arguments
                .iter()
                .try_for_each(|argument| argument.visit(visit)),
            Self::Property(inner, _) => inner.visit(visit),
            Self::Index(inner, index) => {
                inner.visit(visit)?;
                index.visit(visit)
            }
        }
    }
}

/// The expression that a string is, or `None` when it's a literal.
fn expression_text(text: &str) -> Option<&str> {
    if text.starts_with("[[") {
        return None;
    }
    text.strip_prefix('[')?.strip_suffix(']')
}

/// Parses every expression in `value`, and notes the first one that Azure Double doesn't
/// evaluate.
///
/// # Errors
///
/// The first expression that doesn't parse.
fn walk(value: &Value, place: &str, unknown: &mut Option<Refusal>) -> Result<(), Refusal> {
    match value {
        Value::String(text) => {
            let Some(source) = expression_text(text) else {
                return Ok(());
            };
            let expression = match parse(source, place) {
                Ok(expression) => expression,
                Err(refusal @ Refusal::Unsupported(_)) => {
                    unknown.get_or_insert(refusal);
                    return Ok(());
                }
                Err(refusal) => return Err(refusal),
            };
            let checked = expression.visit(&mut |part| match part {
                Expression::Call(name, _) if function(name).is_none() => unsupported(format!(
                    "Azure Double doesn't evaluate the template function '{name}' at '{place}'. \
                     It evaluates {}.",
                    FUNCTIONS.join(", ")
                )),
                _ => Ok(true),
            });
            if let Err(refusal) = checked {
                unknown.get_or_insert(refusal);
            }
            Ok(())
        }
        Value::Array(items) => items
            .iter()
            .enumerate()
            .try_for_each(|(index, item)| walk(item, &format!("{place}[{index}]"), unknown)),
        Value::Object(members) => members.iter().try_for_each(|(name, member)| {
            if name.eq_ignore_ascii_case("metadata") {
                return Ok(());
            }
            walk(member, &format!("{place}.{name}"), unknown)
        }),
        Value::Null | Value::Bool(_) | Value::Number(_) => Ok(()),
    }
}

/// The function in [`FUNCTIONS`] with a name.
fn function(name: &str) -> Option<&'static str> {
    FUNCTIONS
        .into_iter()
        .find(|function| function.eq_ignore_ascii_case(name))
}

/// Parses the text between an expression's brackets.
fn parse(source: &str, place: &str) -> Result<Expression, Refusal> {
    let mut parser = Parser {
        characters: source.chars().collect(),
        at: 0,
        links: 0,
        deep: false,
    };
    parser.whole().map_err(|problem| {
        if parser.deep {
            return Refusal::Unsupported(format!(
                "Azure Double doesn't evaluate the expression at '{place}', which nests deeper \
                 than {} levels or holds more than {} property references and indexes.",
                NESTING.0, NESTING.1
            ));
        }
        Refusal::Syntax {
            place: place.to_owned(),
            expression: source.to_owned(),
            problem,
        }
    })
}

struct Parser {
    characters: Vec<char>,
    at: usize,
    /// How many property references and indexes were read.
    links: usize,
    /// Whether the expression goes past [`NESTING`].
    deep: bool,
}

impl Parser {
    fn whole(&mut self) -> Result<Expression, String> {
        let expression = self.expression(0)?;
        self.blanks();
        match self.peek() {
            None => Ok(expression),
            Some(other) => Err(format!(
                "unexpected '{other}' at position {} after the expression",
                self.at
            )),
        }
    }

    fn peek(&self) -> Option<char> {
        self.characters.get(self.at).copied()
    }

    fn blanks(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }

    fn expect(&mut self, wanted: char) -> Result<(), String> {
        self.blanks();
        match self.peek() {
            Some(found) if found == wanted => {
                self.at += 1;
                Ok(())
            }
            Some(found) => Err(format!(
                "expected '{wanted}' at position {} but found '{found}'",
                self.at
            )),
            None => Err(format!(
                "expected '{wanted}' at position {} but the expression ended",
                self.at
            )),
        }
    }

    fn expression(&mut self, depth: usize) -> Result<Expression, String> {
        if depth >= NESTING.0 {
            self.deep = true;
            return Err("the expression nests too deep".to_owned());
        }
        self.blanks();
        let mut expression = match self.peek() {
            Some('\'') => self.text()?,
            Some(c) if c.is_ascii_digit() || c == '-' => self.integer()?,
            Some(c) if c.is_ascii_alphabetic() => self.call(depth)?,
            Some(other) => {
                return Err(format!("unexpected '{other}' at position {}", self.at));
            }
            None => return Err(format!("expected a value at position {}", self.at)),
        };
        loop {
            self.blanks();
            if self.links > NESTING.1 {
                self.deep = true;
                return Err("the expression is too long".to_owned());
            }
            self.links += 1;
            match self.peek() {
                Some('.') => {
                    self.at += 1;
                    let name = self.name();
                    if name.is_empty() {
                        return Err(format!("expected a property name at position {}", self.at));
                    }
                    expression = Expression::Property(Box::new(expression), name);
                }
                Some('[') => {
                    self.at += 1;
                    let index = self.expression(depth + 1)?;
                    self.expect(']')?;
                    expression = Expression::Index(Box::new(expression), Box::new(index));
                }
                _ => {
                    self.links -= 1;
                    return Ok(expression);
                }
            }
        }
    }

    fn name(&mut self) -> String {
        let start = self.at;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        {
            self.at += 1;
        }
        self.characters[start..self.at].iter().collect()
    }

    fn call(&mut self, depth: usize) -> Result<Expression, String> {
        let name = self.name();
        self.expect('(')?;
        let mut arguments = Vec::new();
        self.blanks();
        if self.peek() == Some(')') {
            self.at += 1;
            return Ok(Expression::Call(name, arguments));
        }
        loop {
            arguments.push(self.expression(depth + 1)?);
            self.blanks();
            match self.peek() {
                Some(',') => self.at += 1,
                Some(')') => {
                    self.at += 1;
                    return Ok(Expression::Call(name, arguments));
                }
                Some(other) => {
                    return Err(format!(
                        "expected ',' or ')' at position {} but found '{other}'",
                        self.at
                    ));
                }
                None => {
                    return Err(format!(
                        "expected ',' or ')' at position {} but the expression ended",
                        self.at
                    ));
                }
            }
        }
    }

    fn text(&mut self) -> Result<Expression, String> {
        let start = self.at;
        self.at += 1;
        let mut text = String::new();
        loop {
            match self.peek() {
                Some('\'') if self.characters.get(self.at + 1) == Some(&'\'') => {
                    text.push('\'');
                    self.at += 2;
                }
                Some('\'') => {
                    self.at += 1;
                    return Ok(Expression::Text(text));
                }
                Some(c) => {
                    text.push(c);
                    self.at += 1;
                }
                None => {
                    return Err(format!(
                        "the string that starts at position {start} has no closing quote"
                    ));
                }
            }
        }
    }

    fn integer(&mut self) -> Result<Expression, String> {
        let start = self.at;
        if self.peek() == Some('-') {
            self.at += 1;
        }
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        let digits: String = self.characters[start..self.at].iter().collect();
        digits
            .parse()
            .map(Expression::Integer)
            .map_err(|error| format!("'{digits}' at position {start} isn't an integer: {error}"))
    }
}

/// What a `reference()` names.
#[derive(Debug)]
struct Reference {
    name: String,
    version: Option<String>,
    place: String,
}

/// What an evaluation does with `reference()`.
#[derive(Clone, Copy)]
enum References<'r> {
    /// Refuses it: the value is needed before any resource exists.
    Refused,
    /// Notes what each one names. The string that holds one evaluates to `null`.
    Noted(&'r RefCell<Vec<Reference>>),
    /// Reads the resource.
    Read(&'r dyn Fn(Reference) -> Result<Value, Refusal>),
}

/// Evaluates the values of a template.
struct Evaluator<'a> {
    template: &'a Template<'a>,
    /// The parameters and variables that are being evaluated.
    resolving: RefCell<Vec<String>>,
    /// How much was produced, for [`BUDGET`].
    spent: Cell<usize>,
    /// How deep the evaluation is, for [`DEPTH`].
    depth: Cell<usize>,
}

impl<'a> Evaluator<'a> {
    const fn new(template: &'a Template<'a>) -> Self {
        Self {
            template,
            resolving: RefCell::new(Vec::new()),
            spent: Cell::new(0),
            depth: Cell::new(0),
        }
    }

    /// Runs one level of an evaluation that calls itself.
    fn level<T>(
        &self,
        place: &str,
        run: impl FnOnce() -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        let depth = self.depth.get();
        if depth >= DEPTH {
            return unsupported(format!(
                "Azure Double doesn't evaluate '{place}', which nests deeper than {DEPTH} levels."
            ));
        }
        self.depth.set(depth + 1);
        let result = run();
        self.depth.set(depth);
        result
    }

    fn spend(&self, amount: usize, place: &str) -> Result<(), Refusal> {
        let spent = self.spent.get().saturating_add(amount);
        self.spent.set(spent);
        if spent > BUDGET {
            return unsupported(format!(
                "Azure Double stopped evaluating the template at '{place}', because its values \
                 are longer than {BUDGET} characters."
            ));
        }
        Ok(())
    }

    /// A member of a resource that must be a string.
    fn required(
        &self,
        resource: &Map<String, Value>,
        member: &str,
        place: &str,
    ) -> Result<String, Refusal> {
        let place = format!("{place}.{member}");
        let value = named(resource, member)
            .map(|value| self.value(value, &place, References::Refused))
            .transpose()?;
        match value {
            Some(Value::String(text)) => Ok(text),
            _ => unsupported(format!(
                "Azure Double doesn't emulate a template whose '{place}' isn't a string."
            )),
        }
    }

    /// `value` with each expression in it evaluated.
    fn value(
        &self,
        value: &Value,
        place: &str,
        references: References<'_>,
    ) -> Result<Value, Refusal> {
        self.level(place, || match value {
            Value::String(text) => self.string(text, place, references),
            Value::Array(items) => {
                self.spend(1, place)?;
                items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| self.value(item, &format!("{place}[{index}]"), references))
                    .collect()
            }
            Value::Object(members) => {
                self.spend(1, place)?;
                let mut evaluated = Map::new();
                for (name, member) in members {
                    if expression_text(name).is_some() {
                        return unsupported(format!(
                            "Azure Double doesn't evaluate the property name '{name}' in \
                             '{place}'."
                        ));
                    }
                    let member = self.value(member, &format!("{place}.{name}"), references)?;
                    evaluated.insert(name.clone(), member);
                }
                Ok(Value::Object(evaluated))
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {
                self.spend(1, place)?;
                Ok(value.clone())
            }
        })
    }

    fn string(
        &self,
        text: &str,
        place: &str,
        references: References<'_>,
    ) -> Result<Value, Refusal> {
        let Some(source) = expression_text(text) else {
            self.spend(1 + text.len(), place)?;
            let literal = text.strip_prefix('[').filter(|rest| rest.starts_with('['));
            return Ok(Value::from(literal.unwrap_or(text)));
        };
        let expression = parse(source, place)?;
        let value = self.evaluate(&expression, place, references)?;
        Ok(value.unwrap_or(Value::Null))
    }

    /// The value of an expression, or `None` when it depends on a `reference()` that was only
    /// noted. The parts that don't depend on one are still evaluated.
    fn evaluate(
        &self,
        expression: &Expression,
        place: &str,
        references: References<'_>,
    ) -> Result<Option<Value>, Refusal> {
        self.level(place, || match expression {
            Expression::Text(text) => {
                self.spend(1 + text.len(), place)?;
                Ok(Some(Value::from(text.as_str())))
            }
            Expression::Integer(number) => Ok(Some(Value::from(*number))),
            Expression::Call(name, arguments) => {
                let result = self.call(name, arguments, place, references)?;
                self.spend(result.as_ref().map_or(1, weight), place)?;
                Ok(result)
            }
            Expression::Property(inner, name) => self
                .evaluate(inner, place, references)?
                .map(|inner| member(&inner, name, place))
                .transpose(),
            Expression::Index(inner, index) => {
                let inner = self.evaluate(inner, place, references)?;
                match (inner, self.evaluate(index, place, references)?) {
                    (_, Some(index)) if !index.is_string() && !index.is_u64() => {
                        cannot(place, &format!("the value has no item {index}"))
                    }
                    (Some(inner), Some(index)) => item(&inner, &index, place).map(Some),
                    _ => Ok(None),
                }
            }
        })
    }

    /// The result of a call, or `None` when it depends on a `reference()` that was only noted.
    fn call(
        &self,
        name: &str,
        arguments: &[Expression],
        place: &str,
        references: References<'_>,
    ) -> Result<Option<Value>, Refusal> {
        let function = function(name).unwrap_or(name);
        let scope = self.template.scope;
        let result = match (function, arguments) {
            ("resourceGroup", []) => scope.group.clone(),
            ("subscription", []) => scope.subscription.clone(),
            ("tenant", []) => scope.tenant.clone(),
            ("reference", _) => match references {
                References::Read(read) => read(self.reference(arguments, place)?)?,
                References::Noted(noted) => {
                    let reference = self.reference(arguments, place)?;
                    noted.borrow_mut().push(reference);
                    return Ok(None);
                }
                References::Refused => {
                    return cannot(
                        place,
                        "its value is needed before the resources exist, so it can't use \
                         reference()",
                    );
                }
            },
            ("resourceGroup" | "subscription" | "tenant", _) => {
                return cannot(place, &format!("{function}() takes no arguments here"));
            }
            _ => {
                let arguments = arguments
                    .iter()
                    .map(|argument| self.evaluate(argument, place, references))
                    .collect::<Result<Vec<_>, _>>()?;
                if arguments.iter().any(Option::is_none) {
                    self.check_known(function, arguments, place)?;
                    return Ok(None);
                }
                let arguments: Vec<Value> = arguments.into_iter().flatten().collect();
                self.apply(function, &arguments, place)?
            }
        };
        Ok(Some(result))
    }

    /// What `function` makes of its arguments.
    fn apply(&self, function: &str, arguments: &[Value], place: &str) -> Result<Value, Refusal> {
        match (function, arguments) {
            ("parameters", [Value::String(name)]) => self.parameter(name, place),
            ("variables", [Value::String(name)]) => self.variable(name, place),
            ("concat", [_, ..]) => concat(arguments, place),
            ("format", [Value::String(pattern), values @ ..]) => {
                format_text(pattern, values, place)
            }
            ("resourceId", _) => self.resource_id(arguments, place),
            ("uniqueString", [_, ..]) => unique(arguments, place),
            _ => cannot(
                place,
                &format!("{function}() doesn't take these arguments here"),
            ),
        }
    }

    /// Checks a call with arguments that a `reference()` decides, each of them `None`, as far as
    /// the other arguments tell.
    fn check_known(
        &self,
        function: &str,
        arguments: Vec<Option<Value>>,
        place: &str,
    ) -> Result<(), Refusal> {
        let unchecked = match (function, arguments.as_slice()) {
            ("parameters" | "variables", [None]) | ("format", [None, ..]) => true,
            ("concat", arguments) => arguments.iter().all(Option::is_none),
            // The type is the argument with a slash, and it decides how many names follow.
            ("resourceId", arguments) => !arguments
                .iter()
                .flatten()
                .any(|known| known.as_str().is_some_and(|known| known.contains('/'))),
            _ => false,
        };
        if unchecked {
            return Ok(());
        }
        let arguments: Vec<Value> = if function == "concat" {
            arguments.into_iter().flatten().collect()
        } else {
            // A text that each of these functions takes for any of its other arguments.
            let any = || Value::from("x");
            arguments
                .into_iter()
                .map(|argument| argument.unwrap_or_else(any))
                .collect()
        };
        self.apply(function, &arguments, place).map(|_| ())
    }

    /// What a `reference()` with these arguments names.
    fn reference(&self, arguments: &[Expression], place: &str) -> Result<Reference, Refusal> {
        let arguments = arguments
            .iter()
            .map(|argument| self.evaluate(argument, place, References::Refused))
            .collect::<Result<Vec<_>, _>>()?;
        let (name, version) = match arguments.as_slice() {
            [Some(Value::String(name))] => (name, None),
            [Some(Value::String(name)), Some(Value::String(version))] => {
                (name, Some(version.clone()))
            }
            _ => {
                return cannot(
                    place,
                    "reference() takes a resource and an API version here, and not 'Full'",
                );
            }
        };
        Ok(Reference {
            name: name.clone(),
            version,
            place: place.to_owned(),
        })
    }

    /// Evaluates a parameter or a variable, unless it's already being evaluated.
    fn resolve(
        &self,
        what: String,
        place: &str,
        run: impl FnOnce() -> Result<Value, Refusal>,
    ) -> Result<Value, Refusal> {
        if self.resolving.borrow().contains(&what) {
            return cannot(place, &format!("the {what} uses itself"));
        }
        self.resolving.borrow_mut().push(what);
        let result = run();
        self.resolving.borrow_mut().pop();
        result
    }

    /// The value of a parameter, which has the type and the limits that the template declares.
    fn parameter(&self, name: &str, place: &str) -> Result<Value, Refusal> {
        let declared = self
            .template
            .part("parameters")
            .and_then(|parameters| named(parameters, name));
        let Some(declared) = declared else {
            return cannot(place, &format!("the template has no parameter '{name}'"));
        };
        let place = format!("template.parameters.{name}");
        let (Some(kind), Some(members)) = (kind_of(declared), declared.as_object()) else {
            return unsupported(format!(
                "Azure Double doesn't emulate the type of the parameter at '{place}'."
            ));
        };
        let value = match named(self.template.supplied, name) {
            Some(supplied) => {
                let value = supplied
                    .as_object()
                    .and_then(|supplied| named(supplied, "value"));
                let Some(value) = value else {
                    return unsupported(format!(
                        "Azure Double doesn't emulate a parameter '{name}' without a 'value'."
                    ));
                };
                value.clone()
            }
            None => match named(members, "defaultValue") {
                Some(default) => {
                    let what = format!("parameter '{}'", name.to_ascii_lowercase());
                    let place = format!("{place}.defaultValue");
                    self.resolve(what, &place, || {
                        self.value(default, &place, References::Refused)
                    })?
                }
                None => return Err(Refusal::Missing(self.declaration(name))),
            },
        };
        kind.check(&value, &place)?;
        limits(members, &value, &place)?;
        Ok(value)
    }

    /// Where the template declares a parameter.
    fn declaration(&self, name: &str) -> Declaration {
        self.template
            .declarations
            .iter()
            .find(|declaration| declaration.name.eq_ignore_ascii_case(name))
            .cloned()
            .unwrap_or_else(|| Declaration {
                name: name.to_owned(),
                line: 0,
                column: 0,
            })
    }

    fn variable(&self, name: &str, place: &str) -> Result<Value, Refusal> {
        let in_default = self
            .resolving
            .borrow()
            .iter()
            .any(|what| what.starts_with("parameter"));
        if in_default {
            return cannot(place, "a parameter's default value can't use variables()");
        }
        let variable = self
            .template
            .part("variables")
            .and_then(|variables| named(variables, name));
        let Some(variable) = variable else {
            return cannot(place, &format!("the template has no variable '{name}'"));
        };
        let what = format!("variable '{}'", name.to_ascii_lowercase());
        self.resolve(what, place, || {
            self.value(
                variable,
                &format!("template.variables.{name}"),
                References::Refused,
            )
        })
    }

    /// The ID from a type and names, after an optional subscription ID and resource group name.
    fn resource_id(&self, arguments: &[Value], place: &str) -> Result<Value, Refusal> {
        let texts: Option<Vec<&str>> = arguments.iter().map(Value::as_str).collect();
        let scope = self.template.scope;
        texts
            .and_then(|texts| {
                let at = texts.iter().position(|text| text.contains('/'))?;
                let (before, rest) = texts.split_at(at);
                let (subscription, group) = match before {
                    [] => (scope.subscription_id.as_str(), scope.group_name.as_str()),
                    [group] => (scope.subscription_id.as_str(), *group),
                    [subscription, group] => (*subscription, *group),
                    _ => return None,
                };
                let (kind, names) = rest.split_first()?;
                resource_id(subscription, group, kind, names)
            })
            .map_or_else(
                || {
                    cannot(
                        place,
                        "resourceId() takes an optional subscription ID and resource group name, \
                         a resource type, and one name for each part of the type after its \
                         namespace",
                    )
                },
                |id| Ok(Value::from(id)),
            )
    }
}

fn cannot<T>(place: &str, why: &str) -> Result<T, Refusal> {
    unsupported(format!(
        "Azure Double can't evaluate the expression at '{place}': {why}."
    ))
}

/// How much a value counts toward [`BUDGET`].
fn weight(value: &Value) -> usize {
    match value {
        Value::String(text) => 1 + text.len(),
        Value::Array(items) => 1 + items.iter().map(weight).sum::<usize>(),
        Value::Object(members) => {
            1 + members
                .iter()
                .map(|(name, member)| name.len() + weight(member))
                .sum::<usize>()
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => 1,
    }
}

/// The property of `value` with a name.
fn member(value: &Value, name: &str, place: &str) -> Result<Value, Refusal> {
    value
        .as_object()
        .and_then(|members| named(members, name))
        .cloned()
        .map_or_else(
            || cannot(place, &format!("the value has no property '{name}'")),
            Ok,
        )
}

/// The item of an array at a position, or the property of an object with a name.
fn item(value: &Value, index: &Value, place: &str) -> Result<Value, Refusal> {
    if let Some(name) = index.as_str() {
        return member(value, name, place);
    }
    index
        .as_u64()
        .and_then(|index| value.as_array()?.get(usize::try_from(index).ok()?))
        .cloned()
        .map_or_else(
            || cannot(place, &format!("the value has no item {index}")),
            Ok,
        )
}

/// A string or an integer as a part of a longer string.
fn piece(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => number.as_i64().map(|number| number.to_string()),
        _ => None,
    }
}

/// The arguments one after the other: arrays into an array, strings and integers into a string.
fn concat(arguments: &[Value], place: &str) -> Result<Value, Refusal> {
    let arrays: Option<Vec<&Vec<Value>>> = arguments.iter().map(Value::as_array).collect();
    if let Some(arrays) = arrays {
        return Ok(arrays.into_iter().flatten().cloned().collect());
    }
    let pieces: Option<String> = arguments.iter().map(piece).collect();
    pieces.map_or_else(
        || {
            cannot(
                place,
                "concat() takes only arrays, or only strings and integers, here",
            )
        },
        |text| Ok(Value::from(text)),
    )
}

/// The hash of the arguments, which must be strings.
fn unique(arguments: &[Value], place: &str) -> Result<Value, Refusal> {
    let parts: Option<Vec<&str>> = arguments.iter().map(Value::as_str).collect();
    parts.map_or_else(
        || cannot(place, "uniqueString() takes only strings here"),
        |parts| Ok(Value::from(unique_string(&parts))),
    )
}

/// `pattern` with each `{n}` replaced with the value at that position, and each doubled brace
/// with one.
fn format_text(pattern: &str, values: &[Value], place: &str) -> Result<Value, Refusal> {
    let mut text = String::new();
    let mut rest = pattern;
    while let Some(at) = rest.find(['{', '}']) {
        text.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(after) = rest.strip_prefix("{{") {
            text.push('{');
            rest = after;
        } else if let Some(after) = rest.strip_prefix("}}") {
            text.push('}');
            rest = after;
        } else {
            let item = rest
                .strip_prefix('{')
                .and_then(|rest| rest.split_once('}'))
                .filter(|(index, _)| index.bytes().all(|digit| digit.is_ascii_digit()))
                .and_then(|(index, after)| {
                    let value = values.get(index.parse::<usize>().ok()?)?;
                    Some((piece(value)?, after))
                });
            let Some((item, after)) = item else {
                return cannot(
                    place,
                    "format() takes only '{n}' here, for a string or an integer among its \
                     arguments",
                );
            };
            if text.len() + item.len() > BUDGET {
                return cannot(place, "the text that format() makes is too long");
            }
            text.push_str(&item);
            rest = after;
        }
    }
    text.push_str(rest);
    Ok(Value::from(text))
}

/// Checks a parameter's value against the limits that its declaration sets.
fn limits(declaration: &Map<String, Value>, value: &Value, place: &str) -> Result<(), Refusal> {
    let length = match value {
        Value::String(text) => i64::try_from(text.chars().count()).ok(),
        Value::Array(items) => i64::try_from(items.len()).ok(),
        _ => None,
    };
    for (name, limit) in declaration {
        let kept = match name.to_ascii_lowercase().as_str() {
            "type" | "defaultvalue" | "metadata" => true,
            "allowedvalues" => limit.as_array().is_some_and(|allowed| {
                allowed.contains(value)
                    || value
                        .as_array()
                        .is_some_and(|items| items.iter().all(|item| allowed.contains(item)))
            }),
            "minvalue" => value.as_i64() >= limit.as_i64() && limit.is_i64(),
            "maxvalue" => value.is_i64() && value.as_i64() <= limit.as_i64(),
            "minlength" => length >= limit.as_i64() && limit.is_i64(),
            "maxlength" => length.is_some() && length <= limit.as_i64(),
            _ => absent(limit),
        };
        if !kept {
            return unsupported(format!(
                "Azure Double doesn't emulate a value that '{place}.{name}' doesn't allow."
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Expression, Plan, Refusal, Scope, Template, parse};
    use crate::relaxed;
    use serde_json::{Map, Value, json};

    const SCHEMA: &str =
        "https://schema.management.azure.com/schemas/2019-04-01/deploymentTemplate.json#";
    const VAULTS: &str = "Microsoft.KeyVault/vaults";
    const GROUP: &str = "/subscriptions/sub-1/resourceGroups/group-a";

    fn versions(kind: &str) -> Vec<&'static str> {
        if kind.eq_ignore_ascii_case(VAULTS) {
            vec!["2023-07-01"]
        } else {
            Vec::new()
        }
    }

    /// Plans the deployment of a template that holds `parts` and the members it always needs,
    /// with `supplied` as its parameters, and passes the plan to `check`.
    fn with_plan<T>(
        parts: &Value,
        supplied: &Value,
        check: impl FnOnce(Result<Plan<'_>, Refusal>) -> T,
    ) -> T {
        let mut template = json!({"$schema": SCHEMA, "contentVersion": "1.0.0.0", "resources": []});
        for (name, part) in parts.as_object().expect("the parts are an object") {
            template[name] = part.clone();
        }
        let body = json!({"properties": {"template": template}}).to_string();
        let body = relaxed::read(body.as_bytes()).expect("the body is valid");
        let scope = Scope {
            subscription: json!({"id": "/subscriptions/sub-1", "subscriptionId": "sub-1"}),
            group: json!({"id": GROUP, "name": "group-a", "location": "eastus"}),
            tenant: json!({"tenantId": "tenant-1"}),
            subscription_id: "sub-1".to_owned(),
            group_name: "group-a".to_owned(),
        };
        let template = Template {
            source: body.value["properties"]["template"]
                .as_object()
                .expect("the template is an object"),
            supplied: supplied.as_object().expect("the parameters are an object"),
            declarations: &body.declarations,
            scope: &scope,
        };
        check(template.plan(&versions))
    }

    fn refusal(parts: &Value) -> Refusal {
        with_plan(parts, &json!({}), |plan| {
            plan.expect_err("the template is refused")
        })
    }

    /// The sentence that says which case isn't emulated.
    fn refused(parts: &Value, supplied: &Value) -> String {
        match with_plan(parts, supplied, |plan| {
            plan.expect_err("the template is refused")
        }) {
            Refusal::Unsupported(message) => message,
            other => panic!("expected a case that isn't emulated and got {other:?}"),
        }
    }

    fn vault(name: &str) -> Value {
        json!({"type": VAULTS, "apiVersion": "2023-07-01", "name": name, "location": "eastus"})
    }

    /// The value of an output with the given expression, in a template that holds `parts`.
    fn output(parts: &Value, kind: &str, value: &Value) -> Result<Value, Refusal> {
        let mut parts = parts.clone();
        parts["outputs"] = json!({"it": {"type": kind, "value": value}});
        with_plan(&parts, &json!({}), |plan| {
            let outputs = plan?.outputs(&no_read)?.expect("one output");
            Ok(outputs["it"]["value"].clone())
        })
    }

    fn no_read(id: &str, _version: &str) -> Result<Value, Refusal> {
        Err(Refusal::Unsupported(format!("read {id}")))
    }

    fn problem(source: &str) -> String {
        match parse(source, "here") {
            Err(Refusal::Syntax { problem, .. }) => problem,
            other => panic!("expected a syntax error and got {other:?}"),
        }
    }

    #[test]
    fn expressions_parse_as_the_template_syntax_writes_them() {
        let text = |text: &str| Expression::Text(text.to_owned());
        let call = |name: &str, arguments| Expression::Call(name.to_owned(), arguments);
        assert_eq!(
            parse("concat('it''s', parameters( 'a' ), -2)", "here"),
            Ok(call(
                "concat",
                vec![
                    text("it's"),
                    call("parameters", vec![text("a")]),
                    Expression::Integer(-2)
                ]
            ))
        );
        assert_eq!(
            parse("resourceGroup().tags['a'][0]", "here"),
            Ok(Expression::Index(
                Box::new(Expression::Index(
                    Box::new(Expression::Property(
                        Box::new(call("resourceGroup", Vec::new())),
                        "tags".to_owned()
                    )),
                    Box::new(text("a"))
                )),
                Box::new(Expression::Integer(0))
            ))
        );
        assert_eq!(
            problem("concat('a') extra"),
            "unexpected 'e' at position 12 after the expression"
        );
        for broken in [
            "",
            " ",
            "concat(",
            "concat('a'",
            "concat('a',)",
            "concat(,'a')",
            "'open",
            "a.",
            "a()[",
            "a()[0",
            "a().",
            "-",
            "99999999999999999999",
            "parameters",
        ] {
            assert_ne!(problem(broken), "", "{broken}");
        }
    }

    #[test]
    fn an_expression_that_nests_too_deep_is_not_emulated() {
        let deep = format!("{}'a'{}", "concat(".repeat(100), ")".repeat(100));
        assert!(matches!(parse(&deep, "here"), Err(Refusal::Unsupported(_))));
        let long = format!("resourceGroup(){}", ".a".repeat(300));
        assert!(matches!(parse(&long, "here"), Err(Refusal::Unsupported(_))));
    }

    #[test]
    fn a_syntax_error_comes_before_every_other_reason() {
        let storage = json!({"type": "Microsoft.Storage/storageAccounts"});
        assert!(matches!(
            refusal(&json!({"variables": {"a": "[toLower('A')]", "b": "[concat('a'"},
                "resources": [storage], "outputs": {"c": {"value": "[concat('a']"}}})),
            Refusal::Syntax { place, .. } if place == "template.outputs.c.value"
        ));
        let message = refused(
            &json!({"variables": {"a": "[toLower('A')]"}, "resources": [storage]}),
            &json!({}),
        );
        assert!(
            message.contains("'toLower' at 'template.variables.a'"),
            "{message}"
        );
        let message = refused(
            &json!({"parameters": {"missing": {"type": "string"}},
                "resources": [vault("one"), storage]}),
            &json!({}),
        );
        assert!(
            message.contains("'Microsoft.Storage/storageAccounts' at 'template.resources[1]'"),
            "{message}"
        );
    }

    #[test]
    fn a_resource_holds_the_evaluated_values() {
        let parts = json!({
            "parameters": {"prefix": {"type": "string", "defaultValue": "kv"},
                "Sku": {"type": "STRING", "defaultValue": "standard"},
                "secret": {"type": "secureString", "defaultValue": "hidden"}},
            "variables": {"name": "[concat(VARIABLES('start'), 1)]",
                "start": "[parameters('PREFIX')]"},
            "resources": [{"type": VAULTS, "apiVersion": "2023-07-01", "comments": "left out",
                "name": "[variables('name')]",
                "location": "[resourceGroup().location]",
                "tags": {"literal": "[[not an expression]",
                    "id": "[resourceId('Microsoft.KeyVault/vaults', variables('name'))]",
                    "other": "[resourceId('sub-2', 'group-b', 'A.B/c/d', 'e', 'f')]",
                    "text": "[format('{0}-{{{1}}}', 'a', 2)]",
                    "subscription": "[subscription().subscriptionId]"},
                "properties": {"tenantId": "[tenant().tenantId]",
                    "sku": {"name": "[parameters('sku')]"}, "list": [1, null, true]}}]
        });
        with_plan(&parts, &json!({"sku": {"value": "premium"}}), |plan| {
            let plan = plan.expect("the template is valid");
            assert_eq!(
                Value::Object(plan.parameters.clone()),
                json!({"prefix": {"type": "String", "value": "kv"},
                    "sku": {"type": "String", "value": "premium"},
                    "secret": {"type": "SecureString"}})
            );
            assert_eq!(
                plan.resources[0].id,
                format!("{GROUP}/providers/{VAULTS}/kv1")
            );
            assert_eq!(plan.resources[0].location.as_deref(), Some("eastus"));
            assert_eq!(
                plan.body(0, &no_read),
                Ok(json!({"location": "eastus",
                    "tags": {"literal": "[not an expression]",
                        "id": format!("{GROUP}/providers/{VAULTS}/kv1"),
                        "other": "/subscriptions/sub-2/resourceGroups/group-b/providers/A.B/c/e/d/f",
                        "text": "a-{2}", "subscription": "sub-1"},
                    "properties": {"tenantId": "tenant-1", "sku": {"name": "premium"},
                        "list": [1, null, true]}}))
            );
        });
    }

    #[test]
    fn a_missing_parameter_is_the_first_one_in_the_template() {
        let parts = json!({"parameters": {"a": {"type": "string", "defaultValue": ""},
            "b": {"type": "string"}, "c": {"type": "string"}}});
        assert!(matches!(
            refusal(&parts),
            Refusal::Missing(declaration) if declaration.name == "b" && declaration.line == 1
        ));
    }

    #[test]
    fn a_parameter_outside_its_declaration_is_not_emulated() {
        for (declared, sent) in [
            (json!({"type": "int"}), json!("1")),
            (json!({"type": "int"}), json!(1.5)),
            (json!({"type": "string"}), json!(null)),
            (json!({"type": "bool"}), json!("true")),
            (json!({"type": "array"}), json!({})),
            (json!({"type": "object"}), json!([])),
            (json!({"type": "int", "minValue": 3}), json!(2)),
            (json!({"type": "int", "maxValue": 3}), json!(4)),
            (json!({"type": "string", "minLength": 3}), json!("ab")),
            (json!({"type": "array", "maxLength": 1}), json!([1, 2])),
            (
                json!({"type": "string", "allowedValues": ["a"]}),
                json!("b"),
            ),
            (json!({"type": "string", "nullable": true}), json!("b")),
            (json!({"type": "duration"}), json!("b")),
        ] {
            let message = refused(
                &json!({"parameters": {"p": declared}}),
                &json!({"p": {"value": sent}}),
            );
            assert!(
                message.contains("template.parameters.p"),
                "{declared}: {message}"
            );
        }
        let parts = json!({"parameters": {"n": {"type": "int", "minValue": 1, "maxValue": 3},
            "s": {"type": "string", "minLength": 1, "maxLength": 3, "allowedValues": ["a"]},
            "l": {"type": "array", "allowedValues": ["a", "b"]}}});
        let sent = json!({"n": {"value": 3}, "s": {"value": "a"}, "l": {"value": ["b"]}});
        with_plan(&parts, &sent, |plan| {
            assert_eq!(plan.expect("the values are allowed").parameters.len(), 3);
        });
        assert!(refused(&json!({}), &json!({"extra": {"value": 1}})).contains("'extra'"));
        assert!(
            refused(
                &json!({"parameters": {"p": {"type": "string"}}}),
                &json!({"p": {"reference": {}}})
            )
            .contains("'p' without a 'value'")
        );
    }

    #[test]
    fn what_cannot_be_evaluated_is_named() {
        for (value, why) in [
            ("[parameters('none')]", "no parameter 'none'"),
            ("[variables('none')]", "no variable 'none'"),
            ("[variables('loop')]", "uses itself"),
            ("[resourceGroup().none]", "no property 'none'"),
            ("[variables('list')[2]]", "no item 2"),
            ("[variables('list')[-1]]", "no item -1"),
            ("[resourceGroup('other')]", "takes no arguments"),
            ("[concat('a', variables('list'))]", "concat()"),
            ("[concat()]", "concat()"),
            ("[format('{1}', 'a')]", "format()"),
            ("[format('{', 'a')]", "format()"),
            ("[format('}', 'a')]", "format()"),
            ("[format('{0:N}', 1)]", "format()"),
            ("[resourceId('A.B/c')]", "resourceId()"),
            ("[resourceId('a')]", "resourceId()"),
            ("[uniqueString()]", "uniqueString()"),
            ("[uniqueString('a', 1)]", "uniqueString()"),
            ("[resourceId('A.B/c', 'a/b')]", "resourceId()"),
        ] {
            let parts = json!({"variables": {"list": [1, 2], "loop": "[variables('loop')]"}});
            match output(&parts, "string", &json!(value)) {
                Err(Refusal::Unsupported(message)) => assert!(
                    message.contains(why) && message.contains("template."),
                    "{value}: {message}"
                ),
                other => panic!("{value}: {other:?}"),
            }
        }
    }

    /// What a `reference()` returns is known only after its resource exists, but what stands
    /// beside it is checked before.
    #[test]
    fn what_stands_beside_a_reference_is_checked() {
        let parts = |value: &str| {
            json!({"resources": [vault("one")], "variables": {"list": [1, 2]},
                "outputs": {"it": {"type": "string", "value": value}}})
        };
        for (value, why) in [
            (
                "[concat(variables('nope'), reference('one').a)]",
                "no variable 'nope'",
            ),
            (
                "[concat(reference('one').a, parameters('nope'))]",
                "no parameter 'nope'",
            ),
            (
                "[concat('a', reference('one').a, variables('list'))]",
                "concat()",
            ),
            ("[format('{5}', reference('one').a)]", "format()"),
            ("[uniqueString(reference('one').a, 1)]", "uniqueString()"),
            ("[resourceId('A.B/c/d', 'e', reference('one').a)]", ""),
            (
                "[resourceId('A.B/c/d/e', reference('one').a)]",
                "resourceId()",
            ),
            ("[parameters('a', reference('one').a)]", "parameters()"),
            ("[tenant(reference('one').a)]", "takes no arguments"),
            ("[reference('one').a[-1]]", "no item -1"),
            (
                "[reference('one')[variables('nope')]]",
                "no variable 'nope'",
            ),
            ("[reference('none').a]", "none"),
        ] {
            if why.is_empty() {
                with_plan(&parts(value), &json!({}), |plan| {
                    plan.expect("the value fits");
                });
                continue;
            }
            let message = refused(&parts(value), &json!({}));
            assert!(message.contains(why), "{value}: {message}");
        }
        let typed = |value: Value| {
            json!({"resources": [vault("one")],
                "outputs": {"it": {"type": "string", "value": value}}})
        };
        let message = refused(&typed(json!({"a": "[reference('one').a]"})), &json!({}));
        assert!(message.contains("isn't of its type, String"), "{message}");
        for value in [
            "[reference('one').a[0].b]",
            "[variables('list')[reference('one').a]]",
            "[variables(reference('one').a)]",
            "[format(reference('one').a, 1)]",
            "[resourceId(reference('one').a, 'b')]",
            "[uniqueString(reference('one').a, 'b')]",
            "[concat(reference('one').a, 'b', 1)]",
        ] {
            with_plan(&parts(value), &json!({}), |plan| {
                plan.expect("only the value decides");
            });
        }
    }

    #[test]
    fn outputs_are_evaluated_and_typed() {
        let parts = json!({"variables": {"list": [1, {"A": "b"}]}});
        for (kind, value, expected) in [
            ("string", json!("[variables('list')[1].a]"), json!("b")),
            ("int", json!("[variables('list')[0]]"), json!(1)),
            (
                "array",
                json!("[concat(variables('list'), variables('list'))]"),
                json!([1, {"A": "b"}, 1, {"A": "b"}]),
            ),
            ("object", json!({"a": "[concat('b')]"}), json!({"a": "b"})),
            ("bool", json!(false), json!(false)),
        ] {
            assert_eq!(output(&parts, kind, &value), Ok(expected), "{kind}");
        }
        output(&parts, "int", &json!("1")).unwrap_err();
    }

    #[test]
    fn a_resource_waits_for_what_it_depends_on_and_reads() {
        let mut last = vault("last");
        last["dependsOn"] = json!([
            "[resourceId('Microsoft.KeyVault/vaults', 'first')]",
            "Microsoft.KeyVault/vaults/FIRST"
        ]);
        let mut reader = vault("reader");
        reader["tags"] = json!({"uri": "[concat(reference('last').vaultUri, '!')]"});
        let parts = json!({"resources": [reader, last, vault("first"), vault("alone")],
            "outputs": {"uri": {"type": "string", "value": "[reference('first').vaultUri]"}}});
        with_plan(&parts, &json!({}), |plan| {
            let plan = plan.expect("the template is valid");
            assert_eq!(plan.waves, [vec![2, 3], vec![1], vec![0]]);
            let read = |id: &str, version: &str| {
                assert_eq!(version, "2023-07-01");
                Ok(json!({"vaultUri": id}))
            };
            let last = format!("{GROUP}/providers/{VAULTS}/last");
            assert_eq!(
                plan.body(0, &read).expect("it evaluates")["tags"]["uri"],
                format!("{last}!")
            );
            let outputs = plan.outputs(&read).expect("they evaluate").expect("one");
            assert_eq!(
                outputs["uri"]["value"],
                format!("{GROUP}/providers/{VAULTS}/first")
            );
        });
    }

    #[test]
    fn resources_that_wait_for_each_other_are_circular() {
        let mut one = vault("one");
        one["dependsOn"] = json!(["two"]);
        let mut two = vault("two");
        two["tags"] = json!({"a": "[reference('one').vaultUri]"});
        let mut waits = vault("waits");
        waits["dependsOn"] = json!(["one"]);
        assert_eq!(
            refusal(&json!({"resources": [waits, one, two]})),
            Refusal::Circular(format!("{GROUP}/providers/{VAULTS}/one"))
        );
    }

    #[test]
    fn other_template_features_are_named() {
        let with = |name: &str, value: Value| {
            let mut vault = vault("one");
            vault[name] = value;
            json!({"resources": [vault]})
        };
        let nested = json!({"type": "microsoft.resources/Deployments", "name": "inner"});
        for (parts, named) in [
            (json!({"functions": [{}]}), "'functions'"),
            (json!({"languageVersion": "2.0"}), "'languageVersion'"),
            (json!({"resources": {}}), "'resources'"),
            (
                json!({"$schema": "subscriptionDeploymentTemplate.json"}),
                "'$schema'",
            ),
            (json!({"variables": {"copy": []}}), "'template.variables'"),
            (
                json!({"variables": {"disks": {"copy": [{"name": "d", "count": 2, "input": 1}]}}}),
                "template.variables.disks",
            ),
            (
                json!({"outputs": {"it": {"type": "object", "value": {"copy": [{}]}}}}),
                "template.outputs.it.value",
            ),
            (
                json!({"outputs": {"it": {"type": "array", "copy": {"count": 2, "input": "a"}}}}),
                "template.outputs.it",
            ),
            (json!({"resources": [nested]}), "nested deployment"),
            (json!({"resources": [1]}), "template.resources[0]"),
            (with("condition", json!(false)), "resources[0].condition"),
            (with("copy", json!({"count": 2})), "resources[0].copy"),
            (with("resources", json!([{}])), "resources[0].resources"),
            (with("scope", json!("/")), "resources[0].scope"),
            (with("properties", json!({"copy": []})), "copy"),
            (with("apiVersion", json!("2015-06-01")), "2015-06-01"),
            (with("name", json!("a/b")), "'a/b'"),
            (with("name", json!("")), "the name ''"),
            (with("location", json!(1)), "resources[0].location"),
            (with("dependsOn", json!("one")), "resources[0].dependsOn"),
            (with("dependsOn", json!(["other"])), "\"other\""),
            (with("type", json!("[reference('one').a]")), "reference()"),
            (
                json!({"resources": [vault("one"), vault("ONE")]}),
                "more than once",
            ),
            (json!({"outputs": {"a": {"value": 1}}}), "outputs.a"),
            (
                json!({"outputs": {"a": {"type": "int", "value": 1, "condition": true}}}),
                "outputs.a.condition",
            ),
            (
                json!({"outputs": {"a": {"type": "string", "value": "[reference('x').b]"}}}),
                "reference() of 'x'",
            ),
        ] {
            let message = refused(&parts, &json!({}));
            assert!(message.contains(named), "{parts}: {message}");
        }
    }

    #[test]
    fn a_template_cannot_use_unbounded_time_or_space() {
        let mut variables = Map::new();
        variables.insert("v0".to_owned(), json!("0123456789"));
        for index in 1..64 {
            let before = index - 1;
            variables.insert(
                format!("v{index}"),
                json!(format!(
                    "[concat(variables('v{before}'), variables('v{before}'))]"
                )),
            );
        }
        let parts = json!({"variables": variables});
        output(&parts, "string", &json!("[variables('v3')]")).unwrap();
        assert!(matches!(
            output(&parts, "string", &json!("[variables('v63')]")),
            Err(Refusal::Unsupported(_))
        ));
        let chain: Map<String, Value> = (0..1000)
            .map(|index| {
                let next = index + 1;
                (
                    format!("v{index}"),
                    json!(format!("[variables('v{next}')]")),
                )
            })
            .collect();
        assert!(matches!(
            output(
                &json!({"variables": chain}),
                "string",
                &json!("[variables('v0')]")
            ),
            Err(Refusal::Unsupported(_))
        ));
    }
}
