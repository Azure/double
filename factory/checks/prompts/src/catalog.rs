//! Accepted service coverage and the generated, checkout-local support summaries.
use crate::{
    Defect, defect,
    digest::sha256,
    docs, late, proof,
    registry::Registry,
    scope::{items, text},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::Path,
    process::{Command, Stdio},
};

const START: &str = "<!-- service-coverage:start -->";
const END: &str = "<!-- service-coverage:end -->";
const SCHEMA: &str = "factory/workflows/schemas/service-coverage.schema.json";

/// A durable catalog entry, computed only from the docs step's accepted inputs.
pub(crate) fn entry(
    registry: &Registry,
    [scope, discovery, scenarios, build, acceptance]: [&Value; 5],
) -> Result<Value, Vec<Defect>> {
    let Some(short) = registry.serving(text(scope, "service")) else {
        return Err(vec![defect(
            "provider-unregistered",
            text(scope, "service"),
        )]);
    };
    let mut defects = late::accept(acceptance, None, Some(scenarios));
    defects.extend(late::build(build, Some(scenarios), true));
    defects.extend(proof::check(acceptance, Some(build)));
    let (matrix, unregistered) =
        docs::matrix(registry, [scope, discovery, scenarios, build, acceptance]);
    defects.extend(unregistered);
    let mut supported = Vec::new();
    for implemented in items(build, "scenarios")
        .iter()
        .filter(|entry| text(entry, "status") == "implemented")
    {
        let id = text(implemented, "id");
        let case = items(scenarios, "scenarios")
            .iter()
            .find(|entry| text(&entry["case"], "id") == id);
        let control = items(&acceptance["control"], "scenarios")
            .iter()
            .find(|entry| text(entry, "id") == id);
        let outcome = control.map_or("", |entry| text(entry, "outcome"));
        if !matches!(outcome, "failed" | "error") {
            defects.push(defect("catalog-control-missing", id));
        }
        supported.push(json!({
            "id": id,
            "required": case.is_some_and(|entry| entry["required"] == true),
            "azure_validated": case.is_some_and(|entry| entry["azure_validated"] == true),
            "tests": implemented["tests"],
            "control_outcome": outcome
        }));
    }
    if supported.is_empty() || items(acceptance, "clients").is_empty() {
        defects.push(defect("catalog-unproven", short));
    }
    if !defects.is_empty() {
        return Err(defects);
    }
    let provided = docs::provided(scope, discovery);
    let mut versions: Vec<&str> = items(scope, "operations")
        .iter()
        .filter(|operation| {
            !provided
                .iter()
                .any(|(name, _)| name == text(operation, "name"))
        })
        .map(|operation| text(operation, "api_version"))
        .collect();
    versions.sort_unstable();
    versions.dedup();
    let mut clients: Vec<String> = items(acceptance, "clients")
        .iter()
        .flat_map(|client| client["versions"].as_object().into_iter().flatten())
        .map(|(package, version)| format!("{package} {}", version.as_str().unwrap_or_default()))
        .collect();
    clients.sort();
    clients.dedup();
    Ok(json!({
        "service": short,
        "scope": scope["service"],
        "api_versions": versions,
        "clients": clients,
        "product": acceptance["product"],
        "required": acceptance["required"],
        "scenarios": supported,
        "matrix_sha256": sha256(matrix.as_bytes())
    }))
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path)
        .map(|text| text.replace("\r\n", "\n"))
        .map_err(|error| format!("cannot read {}: {error}", path.display()))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|error| format!("cannot write {}: {error}", path.display()))
}

fn encoded(entry: &Value) -> Result<String, String> {
    serde_json::to_string_pretty(entry)
        .map(|text| format!("{text}\n"))
        .map_err(|error| error.to_string())
}

/// Checks a persisted entry's structure and the exact matrix on its service page.
fn validate(root: &Path, short: &str, entry: &Value) -> Result<Vec<Defect>, String> {
    let mut defects = crate::schema::validate(&root.join(SCHEMA), entry, 5)?;
    if text(entry, "service") != short {
        defects.push(defect("catalog-service-mismatch", short));
    }
    let page = read(&root.join(format!("docs/services/{short}.md"))).unwrap_or_default();
    let matrix = page
        .split_once(docs::START)
        .and_then(|(_, after)| after.split_once(docs::END))
        .map(|(matrix, _)| matrix);
    if matrix.is_none_or(|matrix| sha256(matrix.as_bytes()) != text(entry, "matrix_sha256")) {
        defects.push(defect("catalog-matrix-stale", short));
    }
    let mut ids = BTreeSet::new();
    for scenario in items(entry, "scenarios") {
        if !ids.insert(text(scenario, "id")) {
            defects.push(defect("catalog-scenario-duplicate", text(scenario, "id")));
        }
        let row = format!("| `{}` | Supported |", text(scenario, "id"));
        if !matrix.is_some_and(|matrix| matrix.lines().any(|line| line.starts_with(&row))) {
            defects.push(defect("catalog-scenario-missing", text(scenario, "id")));
        }
        let required = items(entry, "scenarios")
            .iter()
            .filter(|case| case["required"] == true)
            .count();
        if entry["required"].as_u64() != u64::try_from(required).ok() {
            defects.push(defect("catalog-required-count", short));
        }
    }
    let rows: BTreeSet<&str> = matrix
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            line.strip_prefix("| `")?
                .split_once("` | Supported |")
                .map(|(id, _)| id)
        })
        .collect();
    if ids != rows {
        defects.push(defect("catalog-scenarios-stale", short));
    }
    Ok(defects)
}

fn retain(before: &Value, after: Option<&Value>, defects: &mut Vec<Defect>) {
    for case in items(before, "scenarios") {
        if !after.is_some_and(|after| {
            items(after, "scenarios")
                .iter()
                .any(|entry| entry["id"] == case["id"])
        }) {
            defects.push(defect("catalog-coverage-lost", text(case, "id")));
        }
    }
}

/// HEAD retains the previous delivery's coverage even if its working-tree record is deleted.
fn committed(
    root: &Path,
    registry: &Registry,
    records: &BTreeMap<String, Value>,
) -> Result<Vec<Defect>, String> {
    let mut defects = Vec::new();
    if !root.join(".git").exists() {
        return Ok(defects);
    }
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(root)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("cannot read committed coverage: {error}"))
    };
    let listed = git(&[
        "ls-tree",
        "--name-only",
        "-r",
        "HEAD",
        "--",
        "docs/services",
    ])?;
    if !listed.status.success() {
        return Err(format!(
            "cannot list committed coverage: {}",
            String::from_utf8_lossy(&listed.stderr)
        ));
    }
    for path in String::from_utf8_lossy(&listed.stdout).lines() {
        let Some(short) = path
            .strip_prefix("docs/services/")
            .and_then(|path| path.strip_suffix(".coverage.json"))
            .filter(|short| registry.has_short(short))
        else {
            continue;
        };
        let shown = git(&["show", &format!("HEAD:{path}")])?;
        if !shown.status.success() {
            return Err(format!("cannot read committed coverage: {path}"));
        }
        let before: Value = serde_json::from_slice(&shown.stdout)
            .map_err(|error| format!("invalid committed coverage {path}: {error}"))?;
        retain(&before, records.get(short), &mut defects);
    }
    Ok(defects)
}

/// Reads only coverage committed alongside this checkout, never other branches or run state.
fn records(
    root: &Path,
    registry: &Registry,
    replacement: Option<&Value>,
) -> Result<(BTreeMap<String, Value>, Vec<Defect>), String> {
    let mut records = BTreeMap::new();
    let mut defects = registry.duplicates();
    for file in fs::read_dir(root.join("docs/services")).map_err(|error| error.to_string())? {
        let file = file.map_err(|error| error.to_string())?;
        let name = file.file_name();
        let Some(short) = name
            .to_str()
            .and_then(|name| name.strip_suffix(".coverage.json"))
        else {
            continue;
        };
        if !registry.has_short(short) {
            defects.push(defect("catalog-unregistered", short));
            continue;
        }
        let value: Value = match serde_json::from_str(&read(&file.path())?) {
            Ok(value) => value,
            Err(error) => {
                defects.push(defect("catalog-not-json", format!("{short}: {error}")));
                continue;
            }
        };
        if let Some(replacement) = replacement.filter(|entry| text(entry, "service") == short) {
            retain(&value, Some(replacement), &mut defects);
            continue;
        }
        records.insert(short.to_owned(), value);
    }
    if let Some(entry) = replacement {
        records.insert(text(entry, "service").to_owned(), entry.clone());
    }
    for (short, entry) in &records {
        defects.extend(validate(root, short, entry)?);
    }
    Ok((records, defects))
}

fn cell(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('|', "\\|")
}

fn joined(entry: &Value, key: &str) -> String {
    items(entry, key)
        .iter()
        .filter_map(Value::as_str)
        .map(cell)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Service breadth against the full dated inventory, distinct from complete API parity.
fn summaries(
    registry: &Registry,
    records: &BTreeMap<String, Value>,
    inventory: &Value,
) -> (String, String) {
    let services = items(inventory, "services");
    let total = services.len();
    let count = records.len();
    let filled = count * 20 / total;
    let percent = (count * 1000 + total / 2) / total;
    let date = text(inventory, "as_of");
    let progress = format!(
        "**Azure service coverage ({date}):** `[{}{}]` **{count} / {total} known services ({}.{}%)**.",
        "#".repeat(filled),
        "-".repeat(20 - filled),
        percent / 10,
        percent % 10
    );
    let block = format!(
        "{START}\n{progress}\n\nThe target is 100% Azure parity against a dated service inventory. \
         The bar counts services with tested partial coverage, not complete API parity. \
         [Coverage, tested clients, and limitations](docs/services/README.md).\n{END}"
    );
    let mut index = format!(
        "# Service coverage\n\n{progress}\n\n\
         The target is full parity with all known Azure services at a dated baseline, with \
         a matching Azure Double release. The denominator is the complete \
         [known-service inventory](azure-inventory.json), dated {date}, not the provider registry \
         or a selected initial scope. [Inventory maintenance](inventory.md) describes the sources, \
         counting rules, and weekly refresh. A service counts once \
         after released-client acceptance passes for at least one implemented scenario. \
         Listeners, directory data, and registration alone do not count. All counted services \
         have partial coverage; each service page defines its tested scope and limitations. \
         No accepted coverage means that this checkout has no published acceptance record for \
         that service, not that every operation is absent.\n\n\
         | Service | Coverage | API versions in scope | Tested clients | Passed scenarios |\n\
         |---|---|---|---|---|\n"
    );
    let registered: BTreeMap<_, _> = registry
        .entries()
        .filter_map(|(short, _)| registry.inventory(short).map(|id| (id, short)))
        .collect();
    for service in services {
        let name = text(service, "name");
        let short = registered.get(text(service, "id")).copied();
        if let Some((short, entry)) =
            short.and_then(|short| records.get(short).map(|entry| (short, entry)))
        {
            let _ = writeln!(
                index,
                "| [{}]({short}.md) | Partial | {} | {} | {} |",
                cell(name),
                joined(entry, "api_versions"),
                joined(entry, "clients"),
                items(entry, "scenarios").len()
            );
        } else {
            let _ = writeln!(
                index,
                "| [{}]({}) | No accepted coverage | - | - | - |",
                cell(name),
                text(service, "source")
            );
        }
    }
    index.push_str(
        "\nThe factory updates this catalog and the README after acceptance, before publishing \
         a service change. See [service delivery](../design/workflows/service-build.md#service-catalog).\n"
    );
    (block, index)
}

fn replace_block(readme: &str, block: &str) -> Result<String, String> {
    if readme.matches(START).count() != 1 || readme.matches(END).count() != 1 {
        return Err("README.md needs exactly one service-coverage marker pair".to_owned());
    }
    let (before, tail) = readme
        .split_once(START)
        .ok_or("README.md has no coverage start")?;
    let (_, after) = tail
        .split_once(END)
        .ok_or("README.md has no coverage end")?;
    Ok(format!("{before}{block}{after}"))
}

/// Updates the current service's entry and both summaries, or checks them without writing.
pub(crate) fn run(
    dir: &Path,
    replacement: Option<&Value>,
    check: bool,
) -> Result<Vec<Defect>, String> {
    let root = dir
        .parent()
        .and_then(Path::parent)
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let registry = Registry::read(&dir.join("services.yaml"))?;
    let inventory = crate::inventory::load(root, &registry)?;
    let (records, mut defects) = records(root, &registry, replacement)?;
    defects.extend(committed(root, &registry, &records)?);
    if !defects.is_empty() {
        return Ok(defects);
    }
    let (block, index) = summaries(&registry, &records, &inventory);
    let readme_path = root.join("README.md");
    let readme = read(&readme_path)?;
    let updated = replace_block(&readme, &block)?;
    if check {
        for (path, expected) in [("README.md", &updated), ("docs/services/README.md", &index)] {
            if read(&root.join(path)).as_deref() != Ok(expected.as_str()) {
                defects.push(defect("summary-stale", path));
            }
        }
    } else {
        if let Some(entry) = replacement {
            write(
                &dir.join(format!("{}.coverage.json", text(entry, "service"))),
                &encoded(entry)?,
            )?;
        }
        write(&readme_path, &updated)?;
        write(&dir.join("README.md"), &index)?;
    }
    Ok(defects)
}

/// The docs step must publish exactly its current evidence, plus fresh checkout summaries.
pub(crate) fn check(
    root: &Path,
    registry: &Registry,
    output: &Value,
    inputs: [&Value; 5],
) -> Vec<Defect> {
    let expected = match entry(registry, inputs) {
        Ok(expected) => expected,
        Err(defects) => return defects,
    };
    let path = format!("docs/services/{}.coverage.json", text(&expected, "service"));
    let mut defects = Vec::new();
    if text(output, "catalog") != path {
        defects.push(defect("catalog-path", &path));
    }
    match fs::read(root.join(&path)) {
        Ok(bytes) => {
            if serde_json::from_slice::<Value>(&bytes).ok().as_ref() != Some(&expected) {
                defects.push(defect("catalog-stale", &path));
            }
        }
        Err(_) => defects.push(defect("catalog-missing", &path)),
    }
    match run(&root.join("docs/services"), None, true) {
        Ok(found) => defects.extend(found),
        Err(error) => defects.push(defect("catalog-invalid", error)),
    }
    defects
}
