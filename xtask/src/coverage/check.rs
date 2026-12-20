//! Checks the operations snapshot against the pins.

use super::pins::Pin;
use super::snapshot::Spec;

/// The service registry, relative to the workspace root.
pub(crate) const REGISTRY: &str = "docs/services/services.yaml";
/// The operations snapshot, relative to the workspace root.
pub(crate) const SNAPSHOT: &str = "docs/services/specs.json";

/// The findings about the snapshot: each pin needs exactly one entry, read at the pin's commit,
/// version, and files, whose operations come from those files; and each entry needs a pin.
pub(crate) fn findings(pins: &[Pin], specs: &[Spec]) -> Vec<String> {
    let refresh = "Run `cargo xtask coverage --refresh`.";
    let mut findings = Vec::new();
    for pin in pins {
        let entries: Vec<&Spec> = specs
            .iter()
            .filter(|spec| spec.short == pin.short)
            .collect();
        match entries[..] {
            [] => findings.push(format!(
                "{SNAPSHOT} has no entry for the spec pin of {} in {REGISTRY}. {refresh}",
                pin.short
            )),
            [spec] if !spec.matches(pin) => findings.push(format!(
                "{SNAPSHOT} doesn't match the spec pin of {} in {REGISTRY}. {refresh}",
                pin.short
            )),
            [spec] => {
                for operation in &spec.operations {
                    if !pin.files.contains(&operation.file) {
                        findings.push(format!(
                            "{SNAPSHOT} gives the operation {} of {} from {}, which the spec pin of {} doesn't list. {refresh}",
                            operation.id, pin.short, operation.file, pin.short
                        ));
                    }
                }
            }
            _ => findings.push(format!(
                "{SNAPSHOT} has {} entries for {}, but it holds one for each spec pin. {refresh}",
                entries.len(),
                pin.short
            )),
        }
    }
    for spec in specs {
        if !pins.iter().any(|pin| pin.short == spec.short) {
            findings.push(format!(
                "{SNAPSHOT} holds {}, which has no spec pin in {REGISTRY}. {refresh}",
                spec.short
            ));
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::super::snapshot::Operation;
    use super::*;

    const FILE: &str = "specification/stable/2022-12-01/subscriptions.json";

    fn pin(short: &str) -> Pin {
        Pin {
            short: short.to_owned(),
            commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            api_version: "2022-12-01".to_owned(),
            files: vec![FILE.to_owned()],
        }
    }

    fn operation(id: &str, file: &str) -> Operation {
        Operation {
            id: id.to_owned(),
            method: "GET".to_owned(),
            path: "/subscriptions".to_owned(),
            file: file.to_owned(),
            line: 1,
        }
    }

    fn spec(short: &str) -> Spec {
        Spec {
            short: short.to_owned(),
            commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            api_version: "2022-12-01".to_owned(),
            files: vec![FILE.to_owned()],
            operations: vec![operation("Subscriptions_List", FILE)],
        }
    }

    #[test]
    fn one_matching_entry_for_each_pin_passes() {
        assert_eq!(
            findings(&[pin("arm"), pin("vault")], &[spec("arm"), spec("vault")]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_snapshot_for_another_pin_is_stale() {
        let mut moved = pin("arm");
        moved.api_version = "2026-04-01".to_owned();

        assert_eq!(
            findings(&[moved], &[spec("arm")]),
            [
                "docs/services/specs.json doesn't match the spec pin of arm in docs/services/services.yaml. Run `cargo xtask coverage --refresh`."
            ]
        );
    }

    #[test]
    fn a_missing_or_duplicate_entry_fails() {
        let mut stale = spec("arm");
        stale.api_version = "2016-06-01".to_owned();

        assert_eq!(
            findings(&[pin("arm"), pin("vault")], &[spec("arm"), stale]),
            [
                "docs/services/specs.json has 2 entries for arm, but it holds one for each spec pin. Run `cargo xtask coverage --refresh`.",
                "docs/services/specs.json has no entry for the spec pin of vault in docs/services/services.yaml. Run `cargo xtask coverage --refresh`.",
            ]
        );
    }

    #[test]
    fn an_entry_without_a_pin_fails() {
        assert_eq!(
            findings(&[pin("arm")], &[spec("arm"), spec("graph")]),
            [
                "docs/services/specs.json holds graph, which has no spec pin in docs/services/services.yaml. Run `cargo xtask coverage --refresh`."
            ]
        );
    }

    #[test]
    fn an_operation_from_another_file_fails() {
        let mut other = spec("arm");
        other.operations.push(operation(
            "Tenants_List",
            "specification/stable/2022-12-01/tenants.json",
        ));

        assert_eq!(
            findings(&[pin("arm")], &[other]),
            [
                "docs/services/specs.json gives the operation Tenants_List of arm from specification/stable/2022-12-01/tenants.json, which the spec pin of arm doesn't list. Run `cargo xtask coverage --refresh`."
            ]
        );
    }
}
