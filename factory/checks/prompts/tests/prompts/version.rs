//! The version-update workflow's step checks, through the shipped `prompts` binary, on a
//! released client that adds an API version for operations the emulator already covers:
//! azure-mgmt-resource 23.3.0, whose default api-version is 2024-11-01, after a run tested
//! 23.1.1 at 2022-09-01.
use crate::{
    support::{Checked, Tree, checked, repo},
    walk::build_runner,
};
use serde_json::{Value, json};
use std::{
    fs,
    process::{Command, Stdio},
};

/// The workflow file, relative to the copy's root.
pub(crate) const WORKFLOW: &str = "factory/workflows/version-update.yaml";

/// The step prompts the runner expands for the workflow's agent steps.
const PROMPTS: &str = "factory/prompts/version-update";

/// The commit a service-build run that resolved a difference tested.
pub(crate) const RESOLVED_COMMIT: &str = "a41d0c7e93b25f8e1c6d4a0b7e2f9c3d5a8b1e60";

/// A private copy with the version-update workflow and its prompts beside the service build.
pub(crate) fn tree(test: &str) -> Tree {
    let tree = Tree::new(test);
    let to = tree.work().join(WORKFLOW);
    fs::copy(repo().join(WORKFLOW), to).unwrap();
    let prompts = tree.work().join(PROMPTS);
    fs::create_dir_all(&prompts).unwrap();
    for entry in fs::read_dir(repo().join(PROMPTS)).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), prompts.join(entry.file_name())).unwrap();
    }
    tree
}

/// A step's passing fixture output, or a workflow input. `tested` is the service-build run's
/// published result; `resolve-difference` is a service-build result for the candidate.
pub(crate) fn fixture(name: &str) -> Value {
    let base = repo().join("factory/fixtures/prompts");
    let file = match name {
        "candidate" => base.join("version-update/inputs/candidate.json"),
        "tested" => base.join("service-build/returned/publish-results.json"),
        "references" => base.join("service-build/inputs/references.json"),
        "resolve-difference" => return resolved(),
        _ => base.join(format!("version-update/returned/{name}.json")),
    };
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

/// The service build's result after it resolved the difference for the candidate versions.
fn resolved() -> Value {
    let mut result = fixture("tested");
    let candidate = fixture("candidate");
    result["commit"] = json!(RESOLVED_COMMIT);
    result["versions"] = json!({ "api": candidate["api"], "clients": candidate["clients"] });
    result["pull_request"] = json!({
        "title": "Support azure-mgmt-resource 23.3.0 for resource groups",
        "body": "## Description\n\nResource groups answer azure-mgmt-resource 23.3.0 at api-version 2024-11-01. All 5 required scenarios passed with the released client.\n"
    });
    result
}

/// A comparison that found a behavior change in rg-delete and asks the service build to
/// resolve it for the candidate versions.
pub(crate) fn changed() -> Value {
    let mut comparison = fixture("compare-versions");
    comparison["changes"][0]["behavior_change"] = json!(true);
    comparison["changes"][0]["reason"] = json!(
        "The candidate run failed rg-delete while the tested client passed it, and the only \
         difference for ResourceGroups_Delete is the location header the candidate contract \
         declares for 202."
    );
    comparison["behavior_changed"] = json!(true);
    comparison["resolve"] = json!({
        "use_case": "A Python application deletes a resource group through azure-mgmt-resource 23.3.0 at api-version 2024-11-01 and waits for the deletion to finish, as the 202 response's location header tells the client.",
        "versions": { "api": ["2024-11-01"], "clients": { "azure-mgmt-resource": "23.3.0" } }
    });
    comparison
}

/// Adds to the comparison's `resolve.use_case` a requirement for each `transport` change, naming
/// its client, protocol, version, plane and ports as code, so the service build's scope carries
/// it.
pub(crate) fn carry(comparison: &mut Value) {
    let mut use_case = comparison["resolve"]["use_case"]
        .as_str()
        .unwrap()
        .to_owned();
    use_case.push('\n');
    for change in comparison["changes"].as_array().unwrap() {
        if change["area"] == "transport" {
            use_case.push_str(&requirement(change));
        }
    }
    comparison["resolve"]["use_case"] = json!(use_case);
}

/// The use-case list item that states `change`'s transport as a requirement.
pub(crate) fn requirement(change: &Value) -> String {
    let field = |name: &str| change[name].as_str().unwrap().to_owned();
    let ports: Vec<String> = change["ports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|port| format!("`{port}`"))
        .collect();
    format!(
        "\n- The application reaches `{}` over `{}` `{}` on the `{}` plane on port {}, as the \
         candidate client can.",
        field("client"),
        field("protocol"),
        field("version"),
        field("plane"),
        ports.join(" and ")
    )
}

/// A comparison whose candidate client adds two AMQP 1.0 variants on the data plane, one on port
/// 5671 and one over `WebSockets` on 443, each recorded as its own `transport` change, with a
/// `resolve` that doesn't state either yet.
pub(crate) fn two_amqp_variants() -> Value {
    let mut comparison = fixture("compare-versions");
    let base = comparison["candidate"]["transports"][0]["transports"][0].clone();
    for (port, switch) in [
        (5671, "transport_type=TransportType.Amqp"),
        (443, "transport_type=TransportType.AmqpOverWebsocket"),
    ] {
        let mut amqp = base.clone();
        amqp["protocol"] = json!("amqp");
        amqp["plane"] = json!("data");
        amqp["version"] = json!("1.0");
        amqp["interaction"] = json!("session");
        amqp["ports"] = json!([port]);
        amqp["default"] = json!(false);
        amqp["switch"] = json!(switch);
        comparison["candidate"]["transports"][0]["transports"]
            .as_array_mut()
            .unwrap()
            .push(amqp);
        comparison["changes"].as_array_mut().unwrap().push(json!({
            "area": "transport",
            "client": "azure-mgmt-resource",
            "plane": "data",
            "protocol": "amqp",
            "version": "1.0",
            "ports": [port],
            "tested": "No AMQP transport.",
            "candidate": format!("An AMQP 1.0 transport on the data plane on port {port}."),
            "behavior_change": true,
            "reason": "The candidate client can reach the service over a protocol the emulator doesn't serve.",
            "sources": ["https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-protocol-guide"]
        }));
    }
    comparison["behavior_changed"] = json!(true);
    comparison["resolve"] = changed()["resolve"].clone();
    comparison
}

/// The inputs each step's validation passes, in the workflow's order.
fn inputs_of(step: &str) -> &'static [&'static str] {
    match step {
        "compare-versions" => &["candidate", "tested"],
        "prepare-candidate" => &["compare-versions", "tested"],
        "exercise-candidate" => &["prepare-candidate", "compare-versions"],
        "resolve-difference" => &["compare-versions"],
        "record-coverage" => &[
            "compare-versions",
            "prepare-candidate",
            "exercise-candidate",
            "tested",
        ],
        _ => &[],
    }
}

/// Checks `output` as `step`'s output, with `inputs` replacing the step's fixture inputs, under
/// the contract the shipped workflow's validation passes for `step`, as a version-update run
/// does.
pub(crate) fn check(tree: &Tree, step: &str, output: &Value, inputs: &[(&str, &Value)]) -> Checked {
    check_under(&shipped_contract(step), tree, step, output, inputs)
}

/// The contract the shipped workflow's validation of `step` passes after `--contract`.
fn shipped_contract(step: &str) -> String {
    let workflow = fs::read_to_string(repo().join(WORKFLOW)).unwrap();
    let validation = workflow
        .lines()
        .find(|line| line.contains(&format!("--step, {step}, ")))
        .unwrap_or_else(|| panic!("no validation for {step} in {WORKFLOW}"));
    let start = validation.find("--contract, \"").unwrap() + "--contract, \"".len();
    let end = start + validation[start..].find('"').unwrap();
    validation[start..end].to_owned()
}

/// Checks `output` as `step`'s output under `contract`, as a run started under that
/// contract's workflow.
fn check_under(
    contract: &str,
    tree: &Tree,
    step: &str,
    output: &Value,
    inputs: &[(&str, &Value)],
) -> Checked {
    let output = tree.write(step, output).display().to_string();
    let mut args: Vec<String> = ["--workflow", WORKFLOW, "--step", step, "--output", &output]
        .into_iter()
        .map(str::to_owned)
        .collect();
    args.extend(["--contract".to_owned(), contract.to_owned()]);
    for name in inputs_of(step) {
        let value = inputs
            .iter()
            .find(|(given, _)| given == name)
            .map_or_else(|| fixture(name), |(_, value)| (*value).clone());
        let path = tree.write(&format!("input-{name}"), &value);
        args.extend(["--input".to_owned(), (*name).to_owned()]);
        args.push(path.display().to_string());
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    tree.prompts(&args)
}

/// The runner validates the workflow: every input resolves, every branch reads a boolean, and
/// no path completes without the candidate run and the coverage record.
pub(crate) fn version_update_workflow_is_valid() {
    let tree = tree("version-valid");
    let out = Command::new(build_runner())
        .args(["validate", "--workflow", WORKFLOW])
        .env("PATH", tree.path())
        .env_remove("FACTORY_RUNNER_MINUTE")
        .current_dir(tree.work())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let out = checked(&out);
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    assert_eq!(out.stdout, "workflow `version-update` is valid: 5 steps\n");
}

/// Each step's fixture passes its checks, and so does a comparison that found a change.
pub(crate) fn every_version_step_fixture_passes() {
    let tree = tree("version-fixtures");
    for step in [
        "compare-versions",
        "prepare-candidate",
        "exercise-candidate",
        "record-coverage",
    ] {
        check(&tree, step, &fixture(step), &[]).passes(step);
    }
    let changed = changed();
    check(&tree, "compare-versions", &changed, &[]).passes("compare-versions");
    let resolved = fixture("resolve-difference");
    check(
        &tree,
        "resolve-difference",
        &resolved,
        &[("compare-versions", &changed)],
    )
    .passes("resolve-difference");
}

/// A comparison describes the versions the run was given, against the commit they were tested
/// at, and names only scenarios the tested run reported.
pub(crate) fn comparison_matches_the_versions_given() {
    let tree = tree("version-compare");
    let step = "compare-versions";
    let mut other = fixture(step);
    other["candidate"]["clients"][0]["version"] = json!("23.2.0");
    check(&tree, step, &other, &[]).names("compare-versions: version-mismatch: ");
    let mut moved = fixture(step);
    moved["tested"]["commit"] = json!(RESOLVED_COMMIT);
    check(&tree, step, &moved, &[]).names("compare-versions: version-mismatch: ");
    let mut unknown = fixture(step);
    unknown["affected"] = json!(["rg-delete", "rg-purge"]);
    check(&tree, step, &unknown, &[]).names("compare-versions: unknown-scenario: rg-purge");
    let mut invalid = fixture("candidate");
    invalid["clients"][0]["version"] = json!(">=23.3.0");
    check(&tree, step, &fixture(step), &[("candidate", &invalid)])
        .names("compare-versions: input-invalid: candidate");
}

/// Both sides cite their contract and their client source at a pinned version or commit.
pub(crate) fn comparison_cites_both_sides() {
    let tree = tree("version-sources");
    let step = "compare-versions";
    let mut missing = fixture(step);
    missing["sources"].as_array_mut().unwrap().pop();
    check(&tree, step, &missing, &[]).names("compare-versions: source-missing: candidate client");
    let mut unpinned = fixture(step);
    let source = &mut unpinned["sources"][2]["source"];
    source.as_object_mut().unwrap().remove("commit");
    source["retrieved_on"] = json!("2025-03-03");
    check(&tree, step, &unpinned, &[])
        .names("compare-versions: source-unpinned: candidate contract");
}

/// A behavior change sets the comparison's flag and asks the service build for exactly the
/// candidate versions.
pub(crate) fn behavior_change_needs_a_resolution() {
    let tree = tree("version-resolve");
    let step = "compare-versions";
    let mut unflagged = changed();
    unflagged["behavior_changed"] = json!(false);
    unflagged.as_object_mut().unwrap().remove("resolve");
    check(&tree, step, &unflagged, &[]).names("compare-versions: behavior-flag-mismatch: ");
    let mut unresolved = changed();
    unresolved.as_object_mut().unwrap().remove("resolve");
    check(&tree, step, &unresolved, &[]).names("compare-versions: resolve-missing: ");
    let mut tested = changed();
    tested["resolve"]["versions"]["clients"] = json!({ "azure-mgmt-resource": "23.1.1" });
    check(&tree, step, &tested, &[]).names("compare-versions: resolve-version-mismatch: ");
}

/// The client versions a comparison hands the service build accept the same compact prerelease
/// a candidate client version does, and the separated form still passes.
pub(crate) fn resolve_client_version_accepts_compact_prerelease() {
    let tree = tree("version-resolve-prerelease");
    let step = "compare-versions";
    let mut comparison = changed();
    let mut candidate = fixture("candidate");

    for version in ["1.10.0-b1", "1.10.0b1", "1.10.0rc2"] {
        candidate["clients"][0]["version"] = json!(version);
        comparison["candidate"]["clients"][0]["version"] = json!(version);
        comparison["candidate"]["transports"][0]["client"]["version"] = json!(version);
        comparison["resolve"]["versions"]["clients"]["azure-mgmt-resource"] = json!(version);
        check(&tree, step, &comparison, &[("candidate", &candidate)]).passes(step);
    }

    let mut comparison = changed();
    for version in [json!("1.10.0b"), json!("1.10"), json!(110)] {
        comparison["resolve"]["versions"]["clients"]["azure-mgmt-resource"] = version;
        let checked = check(&tree, step, &comparison, &[]);
        let invalid: Vec<&str> = checked
            .stderr
            .lines()
            .filter(|line| line.contains("schema-invalid"))
            .collect();
        assert_eq!(invalid.len(), 1, "{}", checked.stderr);
        assert!(
            invalid[0].starts_with(
                "compare-versions: schema-invalid: /resolve/versions/clients/azure-mgmt-resource: "
            ),
            "{}",
            checked.stderr
        );
    }
}

/// An update whose candidate client adds a transport, or changes one, records it as a
/// `transport` change that alters behavior, so the service build scopes it. A comparison that
/// leaves it out fails; a run that started before the contract asked for inventories doesn't.
pub(crate) fn added_transport_becomes_a_scoped_item() {
    let tree = tree("version-transport");
    let step = "compare-versions";
    let mut added = fixture(step);
    let mut amqp = added["candidate"]["transports"][0]["transports"][0].clone();
    amqp["protocol"] = json!("amqp");
    amqp["plane"] = json!("data");
    amqp["version"] = json!("1.0");
    amqp["interaction"] = json!("session");
    amqp["ports"] = json!([5671]);
    amqp["default"] = json!(false);
    amqp["switch"] = json!("transport_type=TransportType.Amqp");
    added["candidate"]["transports"][0]["transports"]
        .as_array_mut()
        .unwrap()
        .push(amqp);
    check(&tree, step, &added, &[]).names(
        "compare-versions: transport-unscoped: azure-mgmt-resource: amqp on the data plane, version \
         1.0, port 5671 is new",
    );

    let mut scoped = added.clone();
    let resolve = changed()["resolve"].clone();
    scoped["changes"].as_array_mut().unwrap().push(json!({
        "area": "transport",
        "client": "azure-mgmt-resource",
        "plane": "data",
        "protocol": "amqp",
        "version": "1.0",
        "ports": [5671],
        "tested": "No AMQP transport.",
        "candidate": "An AMQP 1.0 transport on the data plane, selected by transport_type.",
        "behavior_change": true,
        "reason": "The candidate client can reach the service over a protocol the emulator doesn't serve.",
        "sources": ["https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-protocol-guide"]
    }));
    scoped["behavior_changed"] = json!(true);
    scoped["resolve"] = resolve;
    // The service build receives `resolve.use_case` as its use case, so a use case about
    // something else would leave the AMQP transport out of its scope.
    check(&tree, step, &scoped, &[]).names(
        "compare-versions: resolve-transport-missing: azure-mgmt-resource: amqp on the data plane, \
         version 1.0, port 5671",
    );
    carry(&mut scoped);
    check(&tree, step, &scoped, &[]).passes(step);
    let use_case = scoped["resolve"]["use_case"].as_str().unwrap();
    assert!(
        use_case.lines().any(|line| line
            == "- The application reaches `azure-mgmt-resource` over `amqp` `1.0` on the `data` \
                plane on port `5671`, as the candidate client can."),
        "{use_case}"
    );

    let mut moved = fixture(step);
    moved["candidate"]["transports"][0]["transports"][0]["ports"] = json!([443, 8443]);
    check(&tree, step, &moved, &[]).names(
        "compare-versions: transport-unscoped: azure-mgmt-resource: http on the control plane, \
         version 1.1, port 443, 8443 is changed",
    );

    let mut published = fixture("tested");
    published["transports"] = moved["candidate"]["transports"].clone();
    check(&tree, step, &fixture(step), &[("tested", &published)])
        .names("compare-versions: version-mismatch: tested transports");

    let mut pinned = fixture(step);
    for side in ["tested", "candidate"] {
        pinned[side].as_object_mut().unwrap().remove("transports");
    }
    check_under("3", &tree, step, &pinned, &[]).passes(step);
}

/// Each side's inventory lists each of that side's clients exactly once and no other client,
/// whether the tested inventory comes from the tested run or from the tested clients' source.
pub(crate) fn inventory_lists_each_client_once() {
    let tree = tree("version-inventory-clients");
    let step = "compare-versions";
    let second = json!({ "language": "Python", "package": "azure-identity", "version": "1.19.0" });
    let mut candidate = fixture("candidate");
    candidate["clients"]
        .as_array_mut()
        .unwrap()
        .push(second.clone());
    let mut omitted = fixture(step);
    omitted["candidate"]["clients"]
        .as_array_mut()
        .unwrap()
        .push(second.clone());
    let checked = check(&tree, step, &omitted, &[("candidate", &candidate)]);
    checked.names("compare-versions: transport-inventory-missing: candidate azure-identity 1.19.0");

    let mut listed = omitted.clone();
    let mut entry = listed["candidate"]["transports"][0].clone();
    entry["client"] = second.clone();
    listed["candidate"]["transports"]
        .as_array_mut()
        .unwrap()
        .push(entry.clone());
    let checked = check(&tree, step, &listed, &[("candidate", &candidate)]);
    assert!(
        !checked.stderr.contains("transport-inventory"),
        "{}",
        checked.stderr
    );
    checked.names(
        "compare-versions: transport-unscoped: azure-identity: http on the control plane, version \
         1.1, port 443 is new",
    );

    let mut twice = listed.clone();
    twice["candidate"]["transports"]
        .as_array_mut()
        .unwrap()
        .push(entry);
    check(&tree, step, &twice, &[("candidate", &candidate)])
        .names("compare-versions: transport-inventory-duplicate: candidate azure-identity 1.19.0");

    let mut stranger = fixture(step);
    stranger["candidate"]["transports"][0]["client"]["version"] = json!("23.2.0");
    let checked = check(&tree, step, &stranger, &[]);
    checked.names(
        "compare-versions: transport-inventory-missing: candidate azure-mgmt-resource 23.3.0",
    );
    checked.names(
        "compare-versions: transport-inventory-mismatch: candidate azure-mgmt-resource 23.2.0 \
         isn't one of the candidate clients",
    );

    let mut tested = fixture("tested");
    tested["versions"]["clients"]
        .as_array_mut()
        .unwrap()
        .push(second.clone());
    tested.as_object_mut().unwrap().remove("transports");
    let mut fallback = fixture(step);
    fallback["tested"]["clients"]
        .as_array_mut()
        .unwrap()
        .push(second);
    check(&tree, step, &fallback, &[("tested", &tested)])
        .names("compare-versions: transport-inventory-missing: tested azure-identity 1.19.0");
}

/// Each new or changed transport is scoped by its own change, for its client, plane and
/// protocol, so one change can't scope two transports that share a protocol.
pub(crate) fn each_transport_change_is_scoped_on_its_own() {
    let tree = tree("version-transport-each");
    let step = "compare-versions";
    let mut both = fixture(step);
    let mut data = both["candidate"]["transports"][0]["transports"][0].clone();
    data["plane"] = json!("data");
    let transports = both["candidate"]["transports"][0]["transports"]
        .as_array_mut()
        .unwrap();
    transports[0]["ports"] = json!([443, 8443]);
    transports.push(data);
    both["changes"].as_array_mut().unwrap().push(json!({
        "area": "transport",
        "client": "azure-mgmt-resource",
        "plane": "control",
        "protocol": "http",
        "version": "1.1",
        "ports": [443, 8443],
        "tested": "HTTPS on port 443.",
        "candidate": "HTTPS on ports 443 and 8443.",
        "behavior_change": true,
        "reason": "The candidate client can connect on a port the emulator doesn't serve.",
        "sources": ["https://learn.microsoft.com/azure/azure-resource-manager/management/overview"]
    }));
    both["behavior_changed"] = json!(true);
    both["resolve"] = changed()["resolve"].clone();
    carry(&mut both);
    let checked = check(&tree, step, &both, &[]);
    checked.names(
        "compare-versions: transport-unscoped: azure-mgmt-resource: http on the data plane, version \
         1.1, port 443 is new",
    );
    assert_eq!(checked.stderr.lines().count(), 1, "{}", checked.stderr);
}

/// Each `transport` change that alters behavior matches one new or changed candidate transport,
/// so a change for a variant the candidate doesn't list, or lists unchanged, can't start a service
/// build for it, even with a use-case requirement that states it.
pub(crate) fn transport_change_matches_a_difference() {
    let tree = tree("version-transport-unmatched");
    let step = "compare-versions";
    let amqp = json!({
        "area": "transport",
        "client": "azure-mgmt-resource",
        "plane": "data",
        "protocol": "amqp",
        "version": "1.0",
        "ports": [5671],
        "tested": "No AMQP transport.",
        "candidate": "An AMQP 1.0 transport on the data plane.",
        "behavior_change": true,
        "reason": "The candidate client can reach the service over AMQP.",
        "sources": ["https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-protocol-guide"]
    });
    let mut unlisted = fixture(step);
    unlisted["changes"]
        .as_array_mut()
        .unwrap()
        .push(amqp.clone());
    unlisted["behavior_changed"] = json!(true);
    unlisted["resolve"] = changed()["resolve"].clone();
    carry(&mut unlisted);
    let checked = check(&tree, step, &unlisted, &[]);
    checked.names(
        "compare-versions: transport-change-unmatched: azure-mgmt-resource: amqp on the data \
         plane, version 1.0, port 5671 is recorded",
    );
    assert_eq!(checked.stderr.lines().count(), 1, "{}", checked.stderr);

    let mut unchanged = fixture(step);
    let mut http = amqp.clone();
    http["plane"] = json!("control");
    http["protocol"] = json!("http");
    http["version"] = json!("1.1");
    http["ports"] = json!([443]);
    unchanged["changes"].as_array_mut().unwrap().push(http);
    unchanged["behavior_changed"] = json!(true);
    unchanged["resolve"] = changed()["resolve"].clone();
    carry(&mut unchanged);
    check(&tree, step, &unchanged, &[]).names(
        "compare-versions: transport-change-unmatched: azure-mgmt-resource: http on the control \
         plane, version 1.1, port 443 is recorded",
    );

    let mut twice = two_amqp_variants();
    let first = twice["changes"].as_array().unwrap()
        [twice["changes"].as_array().unwrap().len() - 2]
        .clone();
    twice["changes"].as_array_mut().unwrap().push(first);
    carry(&mut twice);
    check(&tree, step, &twice, &[]).names(
        "compare-versions: transport-change-unmatched: azure-mgmt-resource: amqp on the data \
         plane, version 1.0, port 5671 is recorded",
    );
    let mut once = two_amqp_variants();
    carry(&mut once);
    check(&tree, step, &once, &[]).passes(step);
}

/// Each transport change needs a use-case requirement of its own that names its ports, so a
/// requirement for the AMQP variant on 5671 doesn't carry the one on 443 to the service build.
pub(crate) fn each_port_variant_reaches_the_child() {
    let tree = tree("version-transport-ports");
    let step = "compare-versions";
    let both = two_amqp_variants();
    let changes = both["changes"].as_array().unwrap();
    let (first, second) = (
        requirement(&changes[changes.len() - 2]),
        requirement(&changes[changes.len() - 1]),
    );
    let missing = "compare-versions: resolve-transport-missing: azure-mgmt-resource: amqp on the \
                   data plane, version 1.0, port 443";

    let mut one = both.clone();
    let use_case = format!(
        "{}\n{}",
        one["resolve"]["use_case"].as_str().unwrap(),
        first
    );
    one["resolve"]["use_case"] = json!(use_case);
    let checked = check(&tree, step, &one, &[]);
    checked.names(missing);
    assert_eq!(checked.stderr.lines().count(), 1, "{}", checked.stderr);

    let mut shared = both.clone();
    let mut item = first.clone();
    item.insert_str(item.len() - 1, ", and on port `443`");
    let use_case = format!(
        "{}\n{item}",
        shared["resolve"]["use_case"].as_str().unwrap()
    );
    shared["resolve"]["use_case"] = json!(use_case);
    check(&tree, step, &shared, &[]).names(missing);

    let mut each = both;
    let use_case = format!(
        "{}\n{}{}",
        each["resolve"]["use_case"].as_str().unwrap(),
        first,
        second
    );
    each["resolve"]["use_case"] = json!(use_case);
    check(&tree, step, &each, &[]).passes(step);
}

/// A transport change states what changed, not only which transport: a credential change on the
/// same variant needs a requirement naming the new credential, and only a paragraph or list item
/// states one, never a code block or table row.
pub(crate) fn transport_requirement_names_what_changed() {
    let tree = tree("version-transport-carried");
    let step = "compare-versions";
    let mut credential = fixture(step);
    credential["candidate"]["transports"][0]["transports"][0]["credential"] = json!("account-key");
    credential["changes"].as_array_mut().unwrap().push(json!({
        "area": "transport",
        "client": "azure-mgmt-resource",
        "plane": "control",
        "protocol": "http",
        "version": "1.1",
        "ports": [443],
        "tested": "HTTPS on port 443 with a bearer token.",
        "candidate": "HTTPS on port 443 with an account key.",
        "behavior_change": true,
        "reason": "The candidate client signs in with a credential the emulator doesn't accept.",
        "sources": ["https://learn.microsoft.com/azure/azure-resource-manager/management/overview"]
    }));
    credential["behavior_changed"] = json!(true);
    credential["resolve"] = changed()["resolve"].clone();
    let base = credential["resolve"]["use_case"]
        .as_str()
        .unwrap()
        .to_owned();
    let item = requirement(credential["changes"].as_array().unwrap().last().unwrap());
    let missing = "compare-versions: resolve-transport-missing: azure-mgmt-resource: http on the \
                   control plane, version 1.1, port 443";

    let mut generic = credential.clone();
    generic["resolve"]["use_case"] = json!(format!("{base}\n{item}"));
    let checked = check(&tree, step, &generic, &[]);
    checked.names(missing);
    assert!(
        checked.stderr.contains("credential, account-key"),
        "{}",
        checked.stderr
    );

    let named = item.replace(
        ", as the",
        ", signing in with `credential` `account-key`, as the",
    );
    let mut fenced = credential.clone();
    fenced["resolve"]["use_case"] = json!(format!("{base}\n\n```text\n{named}\n```\n"));
    check(&tree, step, &fenced, &[]).names(missing);

    // Only a fence of the opening character, at least as long, closes a block, so a shorter fence
    // or one of tildes inside a four-backtick block is the block's text, and so is the item after
    // it; the item after the matching fence counts.
    for inner in ["```", "~~~"] {
        let mut long = credential.clone();
        long["resolve"]["use_case"] =
            json!(format!("{base}\n\n````markdown\n{inner}\n{named}\n````\n"));
        check(&tree, step, &long, &[]).names(missing);
    }
    let mut after = credential.clone();
    after["resolve"]["use_case"] = json!(format!("{base}\n\n````markdown\n```\n`````\n\n{named}"));
    check(&tree, step, &after, &[]).passes(step);

    // Markdown renders a line indented four spaces after a blank line as code, even when it
    // starts with `- `, but the same indentation under a list item nests an item.
    let mut indented = credential.clone();
    indented["resolve"]["use_case"] = json!(format!("{base}\n\n    {}", named.trim()));
    check(&tree, step, &indented, &[]).names(missing);
    let mut nested = credential.clone();
    nested["resolve"]["use_case"] = json!(format!(
        "{base}\n- The candidate client signs in differently:\n\n    {}",
        named.trim()
    ));
    check(&tree, step, &nested, &[]).passes(step);

    // A fence inside a list item opens and closes at the item's indentation, so the next item
    // after a fenced example under `10. Example` states the requirement.
    let cells = named.trim().trim_start_matches("- ");
    let mut example = credential.clone();
    example["resolve"]["use_case"] = json!(format!(
        "{base}\n\n10. Example:\n\n    ```text\n    transport = \"https\"\n    ```\n11. {cells}\n"
    ));
    check(&tree, step, &example, &[]).passes(step);

    let mut row = credential.clone();
    row["resolve"]["use_case"] = json!(format!(
        "{base}\n\n| Requirement |\n| --- |\n| {cells} |\n| The rest. |\n"
    ));
    check(&tree, step, &row, &[]).names(missing);

    // GitHub renders a table whose rows have no outer pipes, too.
    let mut unpiped = credential.clone();
    unpiped["resolve"]["use_case"] = json!(format!(
        "{base}\n\nRequirement | Port\n--- | ---\n{cells} | `443`\nThe rest. | none\n"
    ));
    check(&tree, step, &unpiped, &[]).names(missing);

    // Only inline code the requirement renders counts: backticks in an HTML comment or block, or
    // escaped with a backslash, aren't code.
    let plain = item.trim_end();
    for hidden in [
        format!("{plain} <!-- `credential` `account-key` -->\n"),
        format!("{plain}\n<div>\n`credential` `account-key`\n</div>\n"),
        format!("{plain}\n<!--\n`credential` `account-key`\n-->\n"),
        named.replace(
            "`credential` `account-key`",
            "\\`credential` \\`account-key`",
        ),
    ] {
        let mut unrendered = credential.clone();
        unrendered["resolve"]["use_case"] = json!(format!("{base}\n{hidden}"));
        check(&tree, step, &unrendered, &[]).names(missing);
    }

    let mut stated = credential;
    stated["resolve"]["use_case"] = json!(format!("{base}\n{named}"));
    check(&tree, step, &stated, &[]).passes(step);
}

/// Each changed fact pairs with the value that follows it, so a requirement that swaps the
/// candidate values of two changed facts doesn't state the change.
pub(crate) fn transport_requirement_pairs_each_fact_with_its_value() {
    let tree = tree("version-transport-pairs");
    let step = "compare-versions";
    let mut swapped = fixture(step);
    swapped["tested"]["transports"][0]["transports"][0]["default"] = json!(false);
    swapped["tested"]["transports"][0]["transports"][0]["switch"] = json!("transport=\"https\"");
    let mut tested = fixture("tested");
    tested["transports"] = swapped["tested"]["transports"].clone();
    let candidate = &mut swapped["candidate"]["transports"][0]["transports"][0];
    candidate["sni"] = json!(false);
    candidate["default"] = json!(true);
    let change = json!({
        "area": "transport",
        "client": "azure-mgmt-resource",
        "plane": "control",
        "protocol": "http",
        "version": "1.1",
        "ports": [443],
        "tested": "HTTPS on port 443 with SNI, not the default transport.",
        "candidate": "HTTPS on port 443 without SNI, as the default transport.",
        "behavior_change": true,
        "reason": "The candidate client connects without SNI by default.",
        "sources": ["https://learn.microsoft.com/azure/azure-resource-manager/management/overview"]
    });
    swapped["changes"]
        .as_array_mut()
        .unwrap()
        .push(change.clone());
    swapped["behavior_changed"] = json!(true);
    swapped["resolve"] = changed()["resolve"].clone();
    let base = swapped["resolve"]["use_case"].as_str().unwrap().to_owned();
    let item = requirement(&change);
    let stated = |sni: &str, default: &str| {
        item.replace(
            ", as the",
            &format!(", with `sni` `{sni}` and `default` `{default}`, as the"),
        )
    };
    let mut wrong = swapped.clone();
    wrong["resolve"]["use_case"] = json!(format!("{base}\n{}", stated("true", "false")));
    check(&tree, step, &wrong, &[("tested", &tested)]).names(
        "compare-versions: resolve-transport-missing: azure-mgmt-resource: http on the control \
         plane, version 1.1, port 443",
    );
    let mut right = swapped;
    right["resolve"]["use_case"] = json!(format!("{base}\n{}", stated("false", "true")));
    check(&tree, step, &right, &[("tested", &tested)]).passes(step);
}

/// A changed fact compares against the tested variant on the same ports, not a sibling variant:
/// when the 5671 variant moves from a bearer token to an account key, the 443 variant already
/// using an account key doesn't make the new credential go without saying.
pub(crate) fn transport_change_compares_with_its_own_variant() {
    let tree = tree("version-transport-sibling");
    let step = "compare-versions";
    let mut comparison = fixture(step);
    let base = comparison["tested"]["transports"][0]["transports"][0].clone();
    for side in ["tested", "candidate"] {
        for (port, credential) in [(5671, "bearer-token"), (443, "account-key")] {
            let mut amqp = base.clone();
            amqp["protocol"] = json!("amqp");
            amqp["plane"] = json!("data");
            amqp["version"] = json!("1.0");
            amqp["interaction"] = json!("session");
            amqp["ports"] = json!([port]);
            amqp["default"] = json!(false);
            amqp["switch"] = json!("transport_type=TransportType.Amqp");
            amqp["credential"] = json!(if side == "candidate" {
                "account-key"
            } else {
                credential
            });
            comparison[side]["transports"][0]["transports"]
                .as_array_mut()
                .unwrap()
                .push(amqp);
        }
    }
    let mut tested = fixture("tested");
    tested["transports"] = comparison["tested"]["transports"].clone();
    let change = json!({
        "area": "transport",
        "client": "azure-mgmt-resource",
        "plane": "data",
        "protocol": "amqp",
        "version": "1.0",
        "ports": [5671],
        "tested": "AMQP on port 5671 with a bearer token.",
        "candidate": "AMQP on port 5671 with an account key.",
        "behavior_change": true,
        "reason": "The candidate client signs in with a credential the emulator doesn't accept.",
        "sources": ["https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-protocol-guide"]
    });
    comparison["changes"]
        .as_array_mut()
        .unwrap()
        .push(change.clone());
    comparison["behavior_changed"] = json!(true);
    comparison["resolve"] = changed()["resolve"].clone();
    let use_case = comparison["resolve"]["use_case"]
        .as_str()
        .unwrap()
        .to_owned();
    let item = requirement(&change);

    let mut generic = comparison.clone();
    generic["resolve"]["use_case"] = json!(format!("{use_case}\n{item}"));
    let checked = check(&tree, step, &generic, &[("tested", &tested)]);
    checked.names(
        "compare-versions: resolve-transport-missing: azure-mgmt-resource: amqp on the data plane, \
         version 1.0, port 5671",
    );
    assert!(
        checked.stderr.contains("credential, account-key"),
        "{}",
        checked.stderr
    );
    let mut stated = comparison;
    let named = item.replace(
        ", as the",
        ", signing in with `credential` `account-key`, as the",
    );
    stated["resolve"]["use_case"] = json!(format!("{use_case}\n{named}"));
    check(&tree, step, &stated, &[("tested", &tested)]).passes(step);
}

/// Two transports on one variant and the same ports, one that keeps its values and one whose
/// credential changes: the change is the one that differs, so its requirement names the new
/// credential whichever order either inventory lists them in, and the unchanged sibling can't
/// stand in for it.
pub(crate) fn same_port_sibling_change_names_its_own_fact() {
    let tree = tree("version-transport-same-port");
    let step = "compare-versions";
    let siblings = |reversed: bool| {
        let mut comparison = fixture(step);
        let base = comparison["tested"]["transports"][0]["transports"][0].clone();
        for side in ["tested", "candidate"] {
            let mut list = vec![("session", "bearer-token"), ("stream", "bearer-token")];
            if side == "candidate" {
                list[1].1 = "account-key";
            }
            if reversed {
                list.reverse();
            }
            for (interaction, credential) in list {
                let mut amqp = base.clone();
                amqp["protocol"] = json!("amqp");
                amqp["plane"] = json!("data");
                amqp["version"] = json!("1.0");
                amqp["interaction"] = json!(interaction);
                amqp["ports"] = json!([5671]);
                amqp["default"] = json!(false);
                amqp["switch"] = json!("transport_type=TransportType.Amqp");
                amqp["credential"] = json!(credential);
                comparison[side]["transports"][0]["transports"]
                    .as_array_mut()
                    .unwrap()
                    .push(amqp);
            }
        }
        let change = json!({
            "area": "transport",
            "client": "azure-mgmt-resource",
            "plane": "data",
            "protocol": "amqp",
            "version": "1.0",
            "ports": [5671],
            "tested": "AMQP streams on port 5671 with a bearer token.",
            "candidate": "AMQP streams on port 5671 with an account key.",
            "behavior_change": true,
            "reason": "The candidate client signs in with a credential the emulator doesn't accept.",
            "sources": ["https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-protocol-guide"]
        });
        comparison["changes"]
            .as_array_mut()
            .unwrap()
            .push(change.clone());
        comparison["behavior_changed"] = json!(true);
        comparison["resolve"] = changed()["resolve"].clone();
        let mut run = fixture("tested");
        run["transports"] = comparison["tested"]["transports"].clone();
        (comparison, run, requirement(&change))
    };
    for reversed in [false, true] {
        let (comparison, run, item) = siblings(reversed);
        let use_case = comparison["resolve"]["use_case"]
            .as_str()
            .unwrap()
            .to_owned();
        let mut generic = comparison.clone();
        generic["resolve"]["use_case"] = json!(format!("{use_case}\n{item}"));
        check(&tree, step, &generic, &[("tested", &run)]).names(
            "compare-versions: resolve-transport-missing: azure-mgmt-resource: amqp on the data \
             plane, version 1.0, port 5671",
        );
        let mut stated = comparison;
        let named = item.replace(
            ", as the",
            ", signing in with `credential` `account-key`, as the",
        );
        stated["resolve"]["use_case"] = json!(format!("{use_case}\n{named}"));
        check(&tree, step, &stated, &[("tested", &run)]).passes(step);
    }
}

/// Two variants of one protocol that both move to new ports each compare with their own tested
/// variant, paired one for one by the switch that selects them, whatever order the inventories
/// list them in. When nothing pairs them, the comparison reports the ambiguity.
pub(crate) fn moved_variants_pair_one_for_one() {
    let tree = tree("version-transport-moved");
    let step = "compare-versions";
    let amqp = "transport_type=TransportType.Amqp";
    let websocket = "transport_type=TransportType.AmqpOverWebsocket";
    let variants = |switches: [&str; 2], reversed: bool| {
        let mut comparison = fixture(step);
        let base = comparison["tested"]["transports"][0]["transports"][0].clone();
        let mut tested = vec![
            (5671, "bearer-token", switches[0]),
            (443, "account-key", switches[1]),
        ];
        if reversed {
            tested.reverse();
        }
        let candidate = [
            (5672, "account-key", switches[0]),
            (8443, "account-key", switches[1]),
        ];
        for (side, list) in [("tested", tested.as_slice()), ("candidate", &candidate)] {
            for &(port, credential, switch) in list {
                let mut variant = base.clone();
                variant["protocol"] = json!("amqp");
                variant["plane"] = json!("data");
                variant["version"] = json!("1.0");
                variant["interaction"] = json!("session");
                variant["ports"] = json!([port]);
                variant["default"] = json!(false);
                variant["switch"] = json!(switch);
                variant["credential"] = json!(credential);
                comparison[side]["transports"][0]["transports"]
                    .as_array_mut()
                    .unwrap()
                    .push(variant);
            }
        }
        for (port, before) in [(5672, 5671), (8443, 443)] {
            comparison["changes"].as_array_mut().unwrap().push(json!({
                "area": "transport",
                "client": "azure-mgmt-resource",
                "plane": "data",
                "protocol": "amqp",
                "version": "1.0",
                "ports": [port],
                "tested": format!("AMQP on port {before}."),
                "candidate": format!("AMQP on port {port} with an account key."),
                "behavior_change": true,
                "reason": "The candidate client connects on a port the emulator doesn't serve.",
                "sources": ["https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-protocol-guide"]
            }));
        }
        comparison["behavior_changed"] = json!(true);
        comparison["resolve"] = changed()["resolve"].clone();
        let mut run = fixture("tested");
        run["transports"] = comparison["tested"]["transports"].clone();
        (comparison, run)
    };
    let state = |comparison: &mut Value, named: bool| {
        let changes = comparison["changes"].as_array().unwrap().clone();
        let mut use_case = comparison["resolve"]["use_case"]
            .as_str()
            .unwrap()
            .to_owned();
        use_case.push('\n');
        for change in changes
            .iter()
            .filter(|change| change["area"] == "transport")
        {
            let item = requirement(change);
            if named && change["ports"][0] == 5672 {
                use_case.push_str(&item.replace(
                    ", as the",
                    ", signing in with `credential` `account-key`, as the",
                ));
            } else {
                use_case.push_str(&item);
            }
        }
        comparison["resolve"]["use_case"] = json!(use_case);
    };
    for reversed in [false, true] {
        let (mut generic, run) = variants([amqp, websocket], reversed);
        let mut stated = generic.clone();
        state(&mut generic, false);
        check(&tree, step, &generic, &[("tested", &run)]).names(
            "compare-versions: resolve-transport-missing: azure-mgmt-resource: amqp on the data \
             plane, version 1.0, port 5672",
        );
        state(&mut stated, true);
        check(&tree, step, &stated, &[("tested", &run)]).passes(step);

        let (mut unpaired, run) = variants([amqp, amqp], reversed);
        state(&mut unpaired, true);
        check(&tree, step, &unpaired, &[("tested", &run)]).names(
            "compare-versions: transport-predecessor-ambiguous: azure-mgmt-resource: amqp on the \
             data plane, version 1.0, port 5672",
        );
    }
}

/// A client can list several variants of one protocol on a plane. Unchanged variants compare
/// one for one with the tested ones, and each moved variant needs its own change.
pub(crate) fn protocol_variants_compare_one_for_one() {
    let tree = tree("version-transport-variants");
    let step = "compare-versions";
    let mut both = fixture(step);
    for side in ["tested", "candidate"] {
        let transports = both[side]["transports"][0]["transports"]
            .as_array_mut()
            .unwrap();
        let mut second = transports[0].clone();
        second["version"] = json!("2");
        transports.push(second);
    }
    let mut tested = fixture("tested");
    tested["transports"] = both["tested"]["transports"].clone();
    check(&tree, step, &both, &[("tested", &tested)]).passes(step);

    let mut moved = both.clone();
    for variant in moved["candidate"]["transports"][0]["transports"]
        .as_array_mut()
        .unwrap()
    {
        variant["ports"] = json!([443, 8443]);
    }
    let change = json!({
        "area": "transport",
        "client": "azure-mgmt-resource",
        "plane": "control",
        "protocol": "http",
        "version": "1.1",
        "ports": [443, 8443],
        "tested": "HTTPS on port 443.",
        "candidate": "HTTPS on ports 443 and 8443.",
        "behavior_change": true,
        "reason": "The candidate client can connect on a port the emulator doesn't serve.",
        "sources": ["https://learn.microsoft.com/azure/azure-resource-manager/management/overview"]
    });
    moved["changes"]
        .as_array_mut()
        .unwrap()
        .push(change.clone());
    moved["behavior_changed"] = json!(true);
    moved["resolve"] = changed()["resolve"].clone();
    carry(&mut moved);
    let unscoped = "compare-versions: transport-unscoped: azure-mgmt-resource: http on the control \
                    plane, version 2, port 443, 8443 is changed";
    let checked = check(&tree, step, &moved, &[("tested", &tested)]);
    checked.names(unscoped);
    assert_eq!(checked.stderr.lines().count(), 1, "{}", checked.stderr);

    let mut repeated = moved.clone();
    repeated["changes"]
        .as_array_mut()
        .unwrap()
        .push(change.clone());
    repeated["resolve"] = changed()["resolve"].clone();
    carry(&mut repeated);
    let checked = check(&tree, step, &repeated, &[("tested", &tested)]);
    checked.names(unscoped);
    checked.names("compare-versions: transport-change-unmatched: azure-mgmt-resource: ");
    assert_eq!(checked.stderr.lines().count(), 2, "{}", checked.stderr);

    let mut each = moved;
    let mut second = change;
    second["version"] = json!("2");
    each["changes"].as_array_mut().unwrap().push(second);
    each["resolve"] = changed()["resolve"].clone();
    carry(&mut each);
    check(&tree, step, &each, &[("tested", &tested)]).passes(step);
}

/// A comparison matches transports by their structured facts. Different wording of how sign-in
/// travels, or different citations, leave a transport unchanged; a different kind of credential
/// changes it.
pub(crate) fn transports_compare_by_structured_facts() {
    let tree = tree("version-transport-facts");
    let step = "compare-versions";
    let mut reworded = fixture(step);
    reworded["candidate"]["transports"][0]["transports"][0]["sign_in"] =
        json!("ARMChallengeAuthenticationPolicy adds an Azure Resource Manager bearer token.");
    check(&tree, step, &reworded, &[]).passes(step);

    let mut credential = fixture(step);
    credential["candidate"]["transports"][0]["transports"][0]["credential"] = json!("account-key");
    check(&tree, step, &credential, &[]).names(
        "compare-versions: transport-unscoped: azure-mgmt-resource: http on the control plane, \
         version 1.1, port 443 is changed",
    );
}

/// The candidate keeps every scenario the tested run required and every affected one, built
/// for the candidate client.
pub(crate) fn candidate_keeps_every_required_scenario() {
    let tree = tree("version-prepare");
    let step = "prepare-candidate";
    let mut dropped = fixture(step);
    dropped["scenarios"].as_array_mut().unwrap().pop();
    check(&tree, step, &dropped, &[])
        .names("prepare-candidate: required-scenario-dropped: rg-delete");
    let mut open = fixture(step);
    open["scenarios"]
        .as_array_mut()
        .unwrap()
        .push(json!("rg-created-vs-existing"));
    check(&tree, step, &open, &[]).passes(step);
    let mut tested = fixture(step);
    tested["clients"][0]["version"] = json!("23.1.1");
    check(&tree, step, &tested, &[]).names("prepare-candidate: version-mismatch: ");
    let mut failed = fixture(step);
    failed["package"]["result"] = json!("failed");
    check(&tree, step, &failed, &[]).names("prepare-candidate: package-failed: ");
}

/// The candidate run proves the candidate client and API version on the prepared image, and
/// the control run shows the scenarios reached the product.
pub(crate) fn candidate_run_uses_the_candidate_client() {
    let tree = tree("version-exercise");
    let step = "exercise-candidate";
    let mut old = fixture(step);
    old["clients"][0]["versions"] = json!({ "azure-mgmt-resource": "23.1.1" });
    check(&tree, step, &old, &[]).names("exercise-candidate: candidate-client-not-run: ");
    let mut api = fixture(step);
    api["trace"]["rg-delete"]["api_version"] = json!("2022-09-01");
    check(&tree, step, &api, &[]).names("exercise-candidate: candidate-api-not-run: rg-delete");
    let mut other = fixture(step);
    other["product"] = json!(format!("sha256:{}", "e".repeat(64)));
    check(&tree, step, &other, &[]).names("exercise-candidate: product-mismatch: ");
    let mut control = fixture(step);
    control["control"]["scenarios"][4]["outcome"] = json!("passed");
    check(&tree, step, &control, &[]).names("exercise-candidate: control-passed: rg-delete");
    let mut failed = fixture(step);
    failed["scenarios"][4]["outcome"] = json!("failed");
    check(&tree, step, &failed, &[]).names("exercise-candidate: scenario-not-passed: rg-delete");
}

/// From contract 12 a case's `api_version` lists each version its request sends, and the
/// candidate run proves the candidate API when any listed version is one the candidate names.
/// Contract 11 and earlier compare the whole `api_version` as one version.
pub(crate) fn candidate_run_reads_each_listed_api_version() {
    let tree = tree("version-api-list");
    let step = "exercise-candidate";
    let mut both = fixture(step);
    both["trace"]["rg-delete"]["api_version"] = json!("2022-09-01, 2024-11-01");
    check(&tree, step, &both, &[]).passes(step);
    check_under("11", &tree, step, &both, &[])
        .names("exercise-candidate: candidate-api-not-run: rg-delete");
    let mut neither = fixture(step);
    neither["trace"]["rg-delete"]["api_version"] = json!("2021-04-01, 2022-09-01");
    check(&tree, step, &neither, &[]).names("exercise-candidate: candidate-api-not-run: rg-delete");
    check_under("11", &tree, step, &fixture(step), &[]).passes(step);
    for given in ["2024-11-01,", "omitted, 2024-11-01"] {
        let mut malformed = fixture(step);
        malformed["trace"]["rg-delete"]["api_version"] = json!(given);
        check(&tree, step, &malformed, &[]).names(&format!(
            "exercise-candidate: api-version-malformed: rg-delete: `{given}`: "
        ));
    }
}

/// The candidate's control run shows a scenario reached the product only with a recorded
/// failure. A skip, an error, or no result under control is a defect.
pub(crate) fn candidate_control_needs_a_recorded_failure() {
    let tree = tree("version-control");
    let step = "exercise-candidate";
    for outcome in ["skipped", "error", "missing"] {
        let mut control = fixture(step);
        control["control"]["scenarios"][4]["outcome"] = json!(outcome);
        check(&tree, step, &control, &[]).names(&format!(
            "exercise-candidate: control-inconclusive: rg-delete: {outcome} under the control \
             product, not a recorded failure"
        ));
    }
    let mut absent = fixture(step);
    absent["control"]["scenarios"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["id"] != "rg-delete");
    check(&tree, step, &absent, &[]).names(
        "exercise-candidate: control-inconclusive: rg-delete: no result under the control product",
    );
}

/// The service build's answer covers the candidate versions with every required scenario
/// passed, or reports the gap that stops the update.
pub(crate) fn resolution_reports_the_candidate_or_a_gap() {
    let tree = tree("version-resolved");
    let step = "resolve-difference";
    let changed = changed();
    let given = [("compare-versions", &changed)];
    let mut tested = fixture(step);
    tested["versions"] = fixture("tested")["versions"].clone();
    check(&tree, step, &tested, &given).names("resolve-difference: resolve-version-mismatch: ");
    let mut short = fixture(step);
    short["passed"] = json!(4);
    check(&tree, step, &short, &given).names("resolve-difference: resolve-unproven: ");
    let mut gap = fixture(step);
    gap["gap"] = json!(true);
    gap["gaps"] = json!([]);
    check(&tree, step, &gap, &given).names("resolve-difference: gap-unexplained: ");
}

/// Support is recorded only from a candidate run where every required scenario passed, and
/// the tested version's row stays as the tested run published it.
pub(crate) fn coverage_keeps_prior_results() {
    let tree = tree("version-coverage");
    let step = "record-coverage";
    let mut report = fixture("exercise-candidate");
    report["scenarios"][4]["outcome"] = json!("failed");
    let mut unproven = fixture(step);
    unproven["results"][4]["outcome"] = json!("failed");
    check(&tree, step, &unproven, &[("exercise-candidate", &report)])
        .names("record-coverage: support-unproven: rg-delete");
    let mut changed = fixture(step);
    changed["matrix"][0]["passed"] = json!(4);
    check(&tree, step, &changed, &[]).names("record-coverage: prior-result-changed: ");
    let mut dropped = fixture(step);
    dropped["matrix"].as_array_mut().unwrap().remove(0);
    check(&tree, step, &dropped, &[]).names("record-coverage: prior-result-missing: ");
    let mut moved = fixture(step);
    moved["matrix"][1]["commit"] = json!(RESOLVED_COMMIT);
    check(&tree, step, &moved, &[]).names("record-coverage: candidate-row-mismatch: ");
    let mut results = fixture(step);
    results["results"][4]["outcome"] = json!("skipped");
    check(&tree, step, &results, &[]).names("record-coverage: result-mismatch: rg-delete");
}
