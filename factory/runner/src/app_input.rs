//! Offline inventory for an existing application.
#[path = "app_input/provisioning.rs"]
mod provisioning;

use provisioning::InlineDeployment;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Target {
    Resource {
        resource_type: String,
        api_version: String,
    },
    Sdk {
        service: String,
        package: String,
        package_version: String,
        symbol: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        api_version: Option<String>,
    },
}

impl Target {
    fn service(&self) -> &str {
        match self {
            Self::Resource { resource_type, .. } => resource_type.split('/').next().unwrap_or(""),
            Self::Sdk { service, .. } => service,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Evidence {
    Template { path: String, pointer: String },
    Source { path: String, line: usize },
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    target: Target,
    evidence: Vec<Evidence>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    services: BTreeSet<String>,
    observed: Vec<Observation>,
    unknowns: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    provisioning_evidence: Vec<InlineDeployment>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct App {
    bicep: Option<String>,
    reviewed_sources: BTreeSet<String>,
    sdk_calls: Vec<SdkCall>,
    #[serde(default)]
    existing_resources: Vec<Existing>,
    unknowns: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SdkCall {
    service: String,
    package: String,
    package_version: String,
    symbol: String,
    path: String,
    line: usize,
    call: String,
    api_version: Option<AnchoredVersion>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnchoredVersion {
    value: String,
    path: String,
    line: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Existing {
    resource_type: String,
    api_version: String,
    path: String,
    line: usize,
}

fn read<T: DeserializeOwned>(path: &str) -> Result<T> {
    let bytes = fs::read(path).map_err(|error| format!("cannot read input: {error}"))?;
    // Do not echo application data from an invalid input.
    serde_json::from_slice(&bytes).map_err(|error| {
        format!(
            "invalid JSON input at line {}, column {}",
            error.line(),
            error.column()
        )
    })
}

fn require_text(values: &[&str]) -> Result<()> {
    if values
        .iter()
        .any(|value| value.trim().is_empty() || value.trim() != *value)
    {
        return Err("expected nonempty text without surrounding whitespace".into());
    }
    Ok(())
}

fn app_file(root: &Path, name: &str) -> Result<PathBuf> {
    let path = Path::new(name);
    if path.as_os_str().is_empty()
        || !path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err("app files must be relative to the application directory".into());
    }
    let file = root
        .join(path)
        .canonicalize()
        .map_err(|error| format!("app file is missing: {error}"))?;
    if !file.starts_with(root) || !file.is_file() {
        return Err("app file must resolve to a file inside the application directory".into());
    }
    Ok(file)
}

fn anchor(
    text: &str,
    path: String,
    line: usize,
    needle: &str,
    matches: impl FnOnce(&str, &str) -> bool,
) -> Result<Evidence> {
    require_text(&[needle])?;
    if !line
        .checked_sub(1)
        .and_then(|index| text.lines().nth(index))
        .is_some_and(|source| matches(source, needle))
    {
        return Err(format!(
            "source evidence does not match the reviewed line {line}"
        ));
    }
    Ok(Evidence::Source { path, line })
}

fn literal_resource(resource_type: &str, api_version: &str) -> bool {
    // Keep casing and version spelling as emitted. Expressions are not exact identities.
    let literal = |text: &str| {
        !text.is_empty()
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
    };
    resource_type.contains('/') && resource_type.split('/').all(literal) && literal(api_version)
}

fn resource(resource_type: &str, api_version: &str) -> Option<Target> {
    literal_resource(resource_type, api_version).then(|| Target::Resource {
        resource_type: resource_type.into(),
        api_version: api_version.into(),
    })
}

fn valid_pointer(pointer: &str) -> bool {
    pointer.starts_with('/')
        && pointer
            .split('~')
            .skip(1)
            .all(|part| part.starts_with(['0', '1']))
}

/// Handles both array resources and symbolic-name collections, including inline module templates.
struct Collector<'a> {
    path: &'a str,
    observed: &'a mut BTreeMap<Target, Vec<Evidence>>,
    unknowns: &'a mut Vec<String>,
    provisioning: Vec<InlineDeployment>,
}

impl Collector<'_> {
    fn walk(&mut self, node: &Value, parent: &str) {
        let pointer = format!("{parent}/resources");
        let values: Vec<(String, &Value)> = match node.get("resources") {
            Some(Value::Array(entries)) => entries
                .iter()
                .enumerate()
                .map(|(index, entry)| (index.to_string(), entry))
                .collect(),
            Some(Value::Object(entries)) => entries
                .iter()
                .map(|(key, entry)| (key.replace('~', "~0").replace('/', "~1"), entry))
                .collect(),
            None => return,
            _ => {
                self.unknowns
                    .push(format!("Unrecognized resource collection at {pointer}."));
                return;
            }
        };
        for (key, entry) in values {
            let here = format!("{pointer}/{key}");
            let ty = entry.get("type").and_then(Value::as_str).unwrap_or("");
            let properties = entry.get("properties");
            if ty.eq_ignore_ascii_case("Microsoft.Resources/deployments")
                && let Some(nested) = properties.and_then(|value| value.get("template"))
            {
                if nested.is_object() {
                    if let Some(deployment) =
                        InlineDeployment::from_template(entry, self.path, &here)
                    {
                        self.provisioning.push(deployment);
                    } else {
                        self.unknowns
                            .push(format!("Unresolved inline deployment identity at {here}."));
                    }
                    self.walk(nested, &format!("{here}/properties/template"));
                } else {
                    self.unknowns
                        .push(format!("Unresolved inline deployment at {here}."));
                }
                continue;
            }
            if ty.eq_ignore_ascii_case("Microsoft.Resources/deployments")
                && properties.is_some_and(|value| value.get("templateLink").is_some())
            {
                self.unknowns
                    .push(format!("Unresolved linked deployment at {here}."));
                continue;
            }
            if entry.get("extension").is_some() || entry.get("import").is_some() {
                self.unknowns
                    .push(format!("Unresolved provider extension at {here}."));
                continue;
            }
            if let Some(target) = entry
                .get("apiVersion")
                .and_then(Value::as_str)
                .and_then(|version| resource(ty, version))
            {
                self.observed
                    .entry(target)
                    .or_default()
                    .push(Evidence::Template {
                        path: self.path.into(),
                        pointer: here.clone(),
                    });
            } else {
                self.unknowns.push(format!(
                    "Unresolved resource type or API version at {here}."
                ));
            }
            if entry.get("resources").is_some() {
                // A relative nested ARM type needs parent context. Do not silently flatten it.
                self.unknowns.push(format!(
                    "Nested resource declarations require review at {here}."
                ));
            }
        }
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn inventory(app: App) -> Result<Inventory> {
    let root = env::current_dir().map_err(|error| error.to_string())?;
    let root = root.canonicalize().map_err(|error| error.to_string())?;
    if app.reviewed_sources.is_empty() {
        return Err("supply at least one reviewed source file".into());
    }
    if app.bicep.is_none() && !app.existing_resources.is_empty() {
        return Err("existing resource observations require local Bicep source".into());
    }
    let mut sources = BTreeMap::new();
    for path in &app.reviewed_sources {
        sources.insert(path.as_str(), load_source(&root, path)?);
    }
    let mut observed = BTreeMap::<_, Vec<_>>::new();
    for call in app.sdk_calls {
        require_text(&[
            &call.service,
            &call.package,
            &call.package_version,
            &call.symbol,
        ])?;
        let source = sources
            .get(call.path.as_str())
            .ok_or("SDK call must cite a reviewed source file")?;
        let mut evidence = vec![anchor(
            source,
            call.path,
            call.line,
            &call.call,
            |line, call| line.contains(call),
        )?];
        let api_version = if let Some(api) = call.api_version {
            let source = sources
                .get(api.path.as_str())
                .ok_or("SDK API version must cite a reviewed source file")?;
            evidence.push(anchor(
                source,
                api.path,
                api.line,
                &api.value,
                |line, version| {
                    line.split(|c: char| !c.is_ascii_alphanumeric() && !".-_".contains(c))
                        .any(|token| token == version)
                },
            )?);
            Some(api.value)
        } else {
            None
        };
        let target = Target::Sdk {
            service: call.service,
            package: call.package,
            package_version: call.package_version,
            symbol: call.symbol,
            api_version,
        };
        observed.entry(target).or_default().extend(evidence);
    }
    let mut unknowns = app.unknowns;
    let provisioning_evidence = resource_inventory(
        &root,
        app.bicep,
        app.existing_resources,
        &mut observed,
        &mut unknowns,
    )?;
    let services = observed
        .keys()
        .map(|target| target.service().to_owned())
        .collect();
    let observed = observed
        .into_iter()
        .map(|(target, evidence)| Observation { target, evidence })
        .collect();
    Ok(Inventory {
        services,
        observed,
        unknowns,
        provisioning_evidence,
    })
}

fn load_source(root: &Path, path: &str) -> Result<String> {
    fs::read_to_string(app_file(root, path)?)
        .map_err(|error| format!("cannot read app source as UTF-8: {error}"))
}

fn resource_inventory(
    root: &Path,
    bicep: Option<String>,
    existing_resources: Vec<Existing>,
    observed: &mut BTreeMap<Target, Vec<Evidence>>,
    unknowns: &mut Vec<String>,
) -> Result<Vec<InlineDeployment>> {
    for item in existing_resources {
        let Some(target) = resource(&item.resource_type, &item.api_version) else {
            return Err("existing resource requires an exact type and version".into());
        };
        if Path::new(&item.path)
            .extension()
            .and_then(|ext| ext.to_str())
            != Some("bicep")
        {
            return Err("existing resource must cite a Bicep file".into());
        }
        let text = load_source(root, &item.path)?;
        let literal = format!("'{}@{}' existing", item.resource_type, item.api_version);
        let evidence = anchor(&text, item.path, item.line, &literal, |line, literal| {
            line.contains(literal)
        })?;
        observed.entry(target).or_default().push(evidence);
    }
    if let Some(bicep) = bicep {
        let template = compile_bicep(&app_file(root, &bicep)?)?;
        let mut collector = Collector {
            path: &bicep,
            observed,
            unknowns,
            provisioning: Vec::new(),
        };
        collector.walk(&template, "");
        Ok(collector.provisioning)
    } else {
        unknowns.push(
            "No Bicep entry point supplied; resource types and API versions remain unknown.".into(),
        );
        Ok(Vec::new())
    }
}

fn compile_bicep(entry: &Path) -> Result<Value> {
    if entry.extension().and_then(|ext| ext.to_str()) != Some("bicep") {
        return Err("the Bicep entry point must be a .bicep file".into());
    }
    let output = Command::new("bicep")
        .arg("build")
        .arg(entry)
        .args(["--stdout", "--no-restore"])
        .env("BICEP_TELEMETRY_OPTOUT", "1")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cannot start Bicep: {error}"))?;
    if !output.status.success() {
        return Err(format!("Bicep build failed ({})", output.status));
    }
    let template: Value = serde_json::from_slice(&output.stdout).map_err(|error| {
        format!(
            "Bicep did not emit valid template JSON at line {}, column {}",
            error.line(),
            error.column()
        )
    })?;
    if !template.is_object() {
        return Err("Bicep did not emit a template object".into());
    }
    Ok(template)
}

fn check_inventory(inventory: &Inventory) -> Result<()> {
    for item in &inventory.observed {
        check_observation(item)?;
    }
    let targets: BTreeSet<_> = inventory.observed.iter().map(|item| &item.target).collect();
    let services: BTreeSet<_> = targets
        .iter()
        .map(|target| target.service().to_owned())
        .collect();
    if targets.len() != inventory.observed.len()
        || inventory.services != services
        || inventory
            .observed
            .iter()
            .any(|item| item.evidence.is_empty())
    {
        return Err(
            "inventory must contain unique targets with evidence and matching services".into(),
        );
    }
    for unknown in &inventory.unknowns {
        if require_text(&[unknown]).is_err() {
            return Err(
                "inventory unknowns must be nonempty text without surrounding whitespace".into(),
            );
        }
    }
    for deployment in &inventory.provisioning_evidence {
        deployment.check()?;
    }
    Ok(())
}

fn check_observation(item: &Observation) -> Result<()> {
    if let Target::Resource {
        resource_type,
        api_version,
    } = &item.target
        && !literal_resource(resource_type, api_version)
    {
        return Err("inventory resource requires an exact type and version".into());
    }
    for evidence in &item.evidence {
        let path = match evidence {
            Evidence::Source { line: 0, .. } => {
                return Err("inventory source evidence line must be at least 1".into());
            }
            Evidence::Source { path, .. } => path,
            Evidence::Template { path, pointer } => {
                if matches!(&item.target, Target::Sdk { .. }) {
                    return Err("inventory SDK evidence must cite a source line".into());
                }
                if !valid_pointer(pointer) {
                    return Err(
                        "inventory template evidence must use a slash-prefixed JSON pointer".into(),
                    );
                }
                path
            }
        };
        if path.trim().is_empty() {
            return Err("inventory evidence path must be nonempty".into());
        }
    }
    Ok(())
}

fn emit(value: &impl Serialize) -> Result<()> {
    let text = serde_json::to_string(value).map_err(|error| error.to_string())?;
    write_line(&mut io::stdout().lock(), &text)
        .map_err(|error| format!("cannot write inventory: {error}"))
}

fn write_line(out: &mut impl Write, text: &str) -> io::Result<()> {
    writeln!(out, "{text}")?;
    out.flush()
}

fn report(out: &mut impl Write, text: &str, status: u8) -> ExitCode {
    if write_line(out, text).is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::from(status)
}

fn run(args: &[String]) -> Result<()> {
    match args {
        [verb, app] if verb == "inventory" => {
            let inventory = inventory(read(app)?)?;
            check_inventory(&inventory)?;
            emit(&inventory)
        }
        [verb, output] if verb == "check-inventory" => check_inventory(&read(output)?),
        _ => Err("expected inventory or check-inventory".into()),
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn main() -> ExitCode {
    match run(&env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => report(&mut io::stderr().lock(), &format!("app-input: {error}"), 1),
    }
}
