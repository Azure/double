//! Checks the Bicep file of a sample, as `cargo xtask sample <name> infra`. The check compiles the
//! file with the Bicep CLI, which it takes from the `BICEP` variable or the `PATH`, and fails on
//! any warning. Then it lists every resource type and API version that the compiled template
//! declares, and fails on one that Azure Double's Resource Manager doesn't serve, so a sample's
//! infrastructure never names something that the emulator would refuse.
//!
//! The factory's app inventory, in `factory/runner`, compiles Bicep too, but the two differ on
//! purpose. It accepts warnings and keeps the compiler's text out of its errors, and this check
//! fails on a warning and prints it. Its example also records Bicep 0.24.24, which has no types
//! for the API versions that Azure Double serves.
//!
//! Azure Double serves no deployments, so a module's deployment is the one thing that the check
//! allows without a served version. It's the gap that [`DEPLOYMENT`] records.

use std::error::Error;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// The resource types and API versions that Azure Double's Resource Manager serves, as its
/// [operations page](../../docs/services/arm/operations.md) lists them. A test checks each pair against
/// that page.
const SERVED: &[(&str, &str)] = &[
    ("Microsoft.Resources/resourceGroups", "2025-04-01"),
    ("Microsoft.Resources/resourceGroups", "2024-11-01"),
    ("Microsoft.Resources/resourceGroups", "2022-09-01"),
    ("Microsoft.KeyVault/vaults", "2026-05-15"),
];

/// What a Bicep module compiles to: a deployment of a nested template. Azure Double serves no
/// deployments, so the check looks inside it, and leaves it out of the list of what's unserved.
const DEPLOYMENT: &str = "Microsoft.Resources/deployments";

/// Compiles `file` with `bicep` and checks what it declares.
///
/// # Errors
///
/// Returns an error when the Bicep CLI can't run, reports a warning or an error, or emits JSON
/// that isn't a template, and when the template declares a resource type or API version that Azure
/// Double doesn't serve.
pub fn check(bicep: &OsString, file: &Path) -> Result<String, Box<dyn Error>> {
    let template = compile(bicep, file)?;
    let declared = declarations(&template);
    if declared.is_empty() {
        return Err(format!("{} declares no resource.", file.display()).into());
    }
    let problems = problems(&declared);
    if !problems.is_empty() {
        return Err(format!(
            "{} declares what Azure Double doesn't serve:\n{}",
            file.display(),
            problems.join("\n")
        )
        .into());
    }
    let mut report = format!(
        "{} compiles and declares only what Azure Double serves:\n",
        file.display()
    );
    for (kind, version) in declared.iter().filter(|(kind, _)| kind != DEPLOYMENT) {
        let _ = writeln!(report, "  {kind}@{version}");
    }
    Ok(report)
}

/// The template that `bicep build` writes for `file`, without restoring any module from a registry.
fn compile(bicep: &OsString, file: &Path) -> Result<Value, Box<dyn Error>> {
    let output = Command::new(bicep)
        .arg("build")
        .arg(file)
        .args(["--stdout", "--no-restore"])
        .env("BICEP_TELEMETRY_OPTOUT", "1")
        .output()
        .map_err(|error| {
            format!(
                "could not start {}: {error}. Set BICEP to the Bicep CLI, or put it on the PATH.",
                bicep.to_string_lossy()
            )
        })?;
    let messages = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() || !messages.trim().is_empty() {
        return Err(format!(
            "bicep build {} reported:\n{}",
            file.display(),
            messages.trim_end()
        )
        .into());
    }
    serde_json::from_slice(&output.stdout).map_err(|error| {
        format!("bicep build {} wrote no template: {error}.", file.display()).into()
    })
}

/// Every `(type, apiVersion)` that `template` declares, in order, with those of the templates
/// nested in its deployments after the deployment that holds them.
fn declarations(template: &Value) -> Vec<(String, String)> {
    let resources: Vec<&Value> = match &template["resources"] {
        Value::Array(list) => list.iter().collect(),
        // A template of language version 2 keys its resources by symbolic name.
        Value::Object(map) => map.values().collect(),
        _ => Vec::new(),
    };
    let mut found = Vec::new();
    for resource in resources {
        let text = |key: &str| resource[key].as_str().unwrap_or_default().to_owned();
        found.push((text("type"), text("apiVersion")));
        found.extend(declarations(&resource["properties"]["template"]));
    }
    found
}

/// One line for each declaration that Azure Double doesn't serve.
fn problems(declared: &[(String, String)]) -> Vec<String> {
    declared
        .iter()
        .filter(|(kind, _)| kind != DEPLOYMENT)
        .filter_map(|(kind, version)| {
            let versions: Vec<&str> = SERVED
                .iter()
                .filter(|(served, _)| served.eq_ignore_ascii_case(kind))
                .map(|(_, version)| *version)
                .collect();
            if versions.is_empty() {
                Some(format!(
                    "  {kind}@{version}: Azure Double serves no resource of this type."
                ))
            } else if versions.contains(&version.as_str()) {
                None
            } else {
                Some(format!(
                    "  {kind}@{version}: Azure Double serves this type at {}.",
                    versions.join(", ")
                ))
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pairs(found: &[(&str, &str)]) -> Vec<(String, String)> {
        found
            .iter()
            .map(|(kind, version)| ((*kind).to_owned(), (*version).to_owned()))
            .collect()
    }

    #[test]
    fn a_modules_nested_template_is_read_after_its_deployment() {
        let template = json!({"resources": [
            {"type": "Microsoft.Resources/resourceGroups", "apiVersion": "2024-11-01"},
            {"type": DEPLOYMENT, "apiVersion": "2025-04-01", "properties": {"template": {
                "resources": [{"type": "Microsoft.KeyVault/vaults", "apiVersion": "2026-05-15"}]
            }}}
        ]});
        assert_eq!(
            declarations(&template),
            pairs(&[
                ("Microsoft.Resources/resourceGroups", "2024-11-01"),
                (DEPLOYMENT, "2025-04-01"),
                ("Microsoft.KeyVault/vaults", "2026-05-15"),
            ])
        );
    }

    #[test]
    fn resources_keyed_by_symbolic_name_are_read_too() {
        let template = json!({"languageVersion": "2.0", "resources": {
            "group": {"type": "Microsoft.Resources/resourceGroups", "apiVersion": "2024-11-01"}
        }});
        assert_eq!(
            declarations(&template),
            pairs(&[("Microsoft.Resources/resourceGroups", "2024-11-01")])
        );
        assert_eq!(declarations(&json!({})), Vec::<(String, String)>::new());
    }

    #[test]
    fn served_types_at_served_versions_and_deployments_pass() {
        let declared = pairs(&[
            ("Microsoft.Resources/resourceGroups", "2025-04-01"),
            ("Microsoft.Resources/resourceGroups", "2024-11-01"),
            ("Microsoft.Resources/resourceGroups", "2022-09-01"),
            (DEPLOYMENT, "2025-04-01"),
            ("microsoft.keyvault/vaults", "2026-05-15"),
        ]);
        assert_eq!(problems(&declared), Vec::<String>::new());
    }

    #[test]
    fn an_unserved_type_or_version_is_named_with_what_is_served() {
        let declared = pairs(&[
            ("Microsoft.KeyVault/vaults", "2023-07-01"),
            ("Microsoft.Storage/storageAccounts", "2023-05-01"),
        ]);
        assert_eq!(
            problems(&declared),
            [
                "  Microsoft.KeyVault/vaults@2023-07-01: Azure Double serves this type at 2026-05-15.",
                "  Microsoft.Storage/storageAccounts@2023-05-01: Azure Double serves no resource of this type.",
            ]
        );
    }

    #[test]
    fn every_served_pair_is_on_the_resource_manager_page() {
        let page = include_str!("../../docs/services/arm/operations.md");
        for (kind, version) in SERVED {
            let name = kind.rsplit('/').next().unwrap().to_ascii_lowercase();
            let found = page
                .lines()
                .any(|line| line.contains(version) && line.to_ascii_lowercase().contains(&name));
            assert!(found, "no line of the page names {kind} with {version}");
        }
    }

    #[test]
    fn a_missing_bicep_cli_says_how_to_find_one() {
        let error = check(
            &OsString::from("no-such-bicep-cli"),
            Path::new("main.bicep"),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("Set BICEP"), "{error}");
    }

    /// A new temporary directory, removed on drop, for a stand-in Bicep CLI.
    #[cfg(unix)]
    struct Scratch(std::path::PathBuf);

    #[cfg(unix)]
    impl Scratch {
        #[expect(
            clippy::disallowed_methods,
            reason = "the test harness owns its environment, arguments, and scratch directories"
        )]
        fn new(name: &str) -> Self {
            let directory = std::env::temp_dir()
                .join(format!("xtask-sample-infra-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&directory);
            std::fs::create_dir_all(&directory).unwrap();
            Self(directory)
        }
    }

    #[cfg(unix)]
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_warning_from_the_compiler_fails_the_check() {
        let directory = Scratch::new("warning");
        let script = directory.0.join("bicep");
        crate::executable::write_executable(
            &script,
            "#!/bin/sh\necho 'main.bicep(1,1) : Warning BCP081: no types.' >&2\necho '{\"resources\": []}'\n",
        );
        let error = check(&script.into_os_string(), Path::new("main.bicep"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("Warning BCP081"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn the_compiler_receives_the_telemetry_opt_out() {
        let directory = Scratch::new("telemetry");
        let script = directory.0.join("bicep");
        crate::executable::write_executable(
            &script,
            "#!/bin/sh\necho \"opt out: $BICEP_TELEMETRY_OPTOUT\" >&2\n",
        );
        let error = check(&script.into_os_string(), Path::new("main.bicep"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("opt out: 1"), "{error}");
    }

    /// Runs the test above again in a process whose caller left telemetry on, so that it can't
    /// pass on a value that it inherited.
    #[cfg(unix)]
    #[test]
    fn the_telemetry_opt_out_overrides_the_callers_setting() {
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "sample_infra::tests::the_compiler_receives_the_telemetry_opt_out",
            ])
            .env("BICEP_TELEMETRY_OPTOUT", "0")
            .output()
            .unwrap();
        let report = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && report.contains("1 passed"),
            "{report}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_compiled_template_that_declares_only_served_resources_passes() {
        let directory = Scratch::new("served");
        let script = directory.0.join("bicep");
        crate::executable::write_executable(
            &script,
            "#!/bin/sh\necho '{\"resources\": [{\"type\": \"Microsoft.Resources/resourceGroups\", \"apiVersion\": \"2024-11-01\"}]}'\n",
        );
        let report = check(&script.into_os_string(), Path::new("main.bicep")).unwrap();
        assert!(
            report.contains("Microsoft.Resources/resourceGroups@2024-11-01"),
            "{report}"
        );
    }
}
