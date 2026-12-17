//! Offline inventory of reviewed SDK and source evidence.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Component, Path, PathBuf},
    process::ExitCode,
};

type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Target {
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
            Self::Sdk { service, .. } => service,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Evidence {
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
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct App {
    bicep: Option<String>,
    reviewed_sources: BTreeSet<String>,
    sdk_calls: Vec<SdkCall>,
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
        .map_err(|_| "app file is missing".to_owned())?;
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

fn inventory(app: App) -> Result<Inventory> {
    if app.bicep.is_some() {
        return Err("source-only inventory requires bicep to be null".into());
    }
    let root = env::current_dir().map_err(|error| error.to_string())?;
    let root = root.canonicalize().map_err(|error| error.to_string())?;
    if app.reviewed_sources.is_empty() {
        return Err("supply at least one reviewed source file".into());
    }
    let mut sources = BTreeMap::new();
    for path in &app.reviewed_sources {
        let text = fs::read_to_string(app_file(&root, path)?)
            .map_err(|_| "cannot read app source as UTF-8".to_owned())?;
        sources.insert(path.as_str(), text);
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
    unknowns.push(
        "No Bicep entry point supplied; resource types and API versions remain unknown.".into(),
    );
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
    })
}

fn check_inventory(inventory: &Inventory) -> Result<()> {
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
        require_text(&[unknown])?;
    }
    Ok(())
}

fn emit(value: &impl Serialize) -> Result<()> {
    println!(
        "{}",
        serde_json::to_string(value).map_err(|error| error.to_string())?
    );
    Ok(())
}

fn run(args: &[String]) -> Result<()> {
    match args {
        [verb, app] if verb == "inventory" => emit(&inventory(read(app)?)?),
        [verb, output] if verb == "check-inventory" => check_inventory(&read(output)?),
        _ => Err("expected inventory or check-inventory".into()),
    }
}

fn main() -> ExitCode {
    match run(&env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("app-input: {error}");
            ExitCode::FAILURE
        }
    }
}
