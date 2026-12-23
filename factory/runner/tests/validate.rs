//! The workflow validator accepts the service build and rejects each broken contract.
#![cfg(test)]

use boon::{Compiler, Schemas};
use serde_json::{Map, Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::Duration,
};
use yaml_rust2::{Yaml, YamlEmitter, YamlLoader};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

/// A private workflow folder holding a copy of the fixture schemas, inside a private folder of
/// its own, the scope its schema references may read, removed when the test ends.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(self.0.parent().unwrap()).unwrap();
    }
}

impl Scratch {
    fn new(test: &str) -> Self {
        let scope = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("validate-{test}-{}", std::process::id()));
        if scope.exists() {
            fs::remove_dir_all(&scope).unwrap();
        }
        let root = scope.join("workflows");
        fs::create_dir_all(root.join("schemas")).unwrap();
        for entry in fs::read_dir(Path::new(FIXTURES).join("schemas")).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), root.join("schemas").join(entry.file_name())).unwrap();
        }
        Self(root)
    }

    fn validate(&self, workflow: &Value) -> Output {
        let mut text = String::new();
        YamlEmitter::new(&mut text)
            .dump(&to_yaml(workflow))
            .unwrap();
        self.validate_text(&text)
    }

    fn validate_text(&self, text: &str) -> Output {
        let path = self.0.join("workflow.yaml");
        fs::write(&path, text).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_runner"))
            .args(["validate", "--workflow"])
            .arg(&path)
            .env_remove("FACTORY_RUNNER_MINUTE")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A search that never ends would otherwise hang the test run: poll for about 10 seconds.
        let mut polls = 0;
        while child.try_wait().unwrap().is_none() {
            polls += 1;
            if polls > 2000 {
                child.kill().unwrap();
                panic!("the validator ran for more than 10 seconds");
            }
            thread::sleep(Duration::from_millis(5));
        }
        child.wait_with_output().unwrap()
    }
}

fn service_build_text() -> String {
    fs::read_to_string(Path::new(FIXTURES).join("service-build.yaml")).unwrap()
}

fn service_build() -> Value {
    let documents = YamlLoader::load_from_str(&service_build_text()).unwrap();
    to_value(&documents[0])
}

/// Converts the fixture's YAML into JSON values that a test can edit.
fn to_value(node: &Yaml) -> Value {
    match node {
        Yaml::String(text) => text.as_str().into(),
        Yaml::Integer(number) => (*number).into(),
        Yaml::Boolean(flag) => (*flag).into(),
        Yaml::Array(items) => items.iter().map(to_value).collect(),
        Yaml::Hash(entries) => entries
            .iter()
            .map(|(key, value)| (key.as_str().unwrap().to_owned(), to_value(value)))
            .collect::<Map<_, _>>()
            .into(),
        other => panic!("unexpected fixture value {other:?}"),
    }
}

fn to_yaml(value: &Value) -> Yaml {
    match value {
        Value::Null => Yaml::Null,
        Value::Bool(flag) => Yaml::Boolean(*flag),
        Value::Number(number) => number
            .as_i64()
            .map_or_else(|| Yaml::Real(number.to_string()), Yaml::Integer),
        Value::String(text) => Yaml::String(text.clone()),
        Value::Array(items) => Yaml::Array(items.iter().map(to_yaml).collect()),
        Value::Object(entries) => Yaml::Hash(
            entries
                .iter()
                .map(|(key, value)| (Yaml::String(key.clone()), to_yaml(value)))
                .collect(),
        ),
    }
}

fn step<'a>(workflow: &'a mut Value, id: &str) -> &'a mut Value {
    workflow["steps"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|step| step["id"] == id)
        .unwrap()
}

fn reads(workflow: &mut Value, id: &str, input: &str) {
    step(workflow, id)["inputs"]
        .as_array_mut()
        .unwrap()
        .push(input.into());
}

fn rejected(output: &Output) -> String {
    assert!(
        !output.status.success(),
        "expected a nonzero exit, got {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8(output.stderr.clone()).unwrap()
}

#[test]
fn validate_accepts_valid_workflow() {
    let output = Scratch::new("valid").validate_text(&service_build_text());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn a_workflow_of_one_step_is_reported_in_the_singular() {
    let one_step = "\
name: one-step
inputs: [service]
required_checks: [scope]
start: discover-behavior
steps:
  - id: discover-behavior
    kind: agent
    agent: Marin
    inputs: [service]
    output_schema: schemas/result.schema.json
    validation: [factory-schemas, validate]
    checks: [scope]
    transitions: { success: complete, failure: discover-behavior }
    limits: { attempts: 3, minutes: 60, spending: 20 }
    after_interruption: { mode: rerun }
";
    let output = Scratch::new("one-step").validate_text(one_step);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "workflow `one-step` is valid: 1 step\n"
    );
}

#[test]
fn validate_rejects_undefined_options_and_other_invalid_usage() {
    let cases: &[&[&str]] = &[
        &["--workflow"],
        &["--workflow", "service-build.yaml", "--state", "state"],
        &[
            "--workflow",
            "service-build.yaml",
            "--workflow",
            "service-build.yaml",
        ],
        &["--workflow", "service-build.yaml", "extra"],
    ];
    for args in cases {
        let out = Command::new(env!("CARGO_BIN_EXE_runner"))
            .arg("validate")
            .args(*args)
            .env_remove("FACTORY_RUNNER_MINUTE")
            .current_dir(FIXTURES)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "", "{args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.starts_with("usage: runner validate --workflow <file>\n"),
            "{args:?}: {stderr}"
        );
    }
}

/// An argument that isn't Unicode gets the usage, as any other argument the runner can't use.
#[cfg(unix)]
#[test]
fn validate_rejects_an_argument_that_is_not_unicode() {
    use std::os::unix::ffi::OsStringExt;
    let name = std::ffi::OsString::from_vec(b"service-build\xff.yaml".to_vec());
    let out = Command::new(env!("CARGO_BIN_EXE_runner"))
        .args(["validate", "--workflow"])
        .arg(name)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(stderr.starts_with("usage: "), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
}

#[test]
fn validate_rejects_missing_transition() {
    let mut workflow = service_build();
    step(&mut workflow, "build-the-fake")["transitions"]
        .as_object_mut()
        .unwrap()
        .remove("failure")
        .unwrap();
    let error = rejected(&Scratch::new("transition").validate(&workflow));
    assert!(
        error.contains("step `build-the-fake`") && error.contains("failure transition"),
        "{error}"
    );
}

#[test]
fn validate_accepts_checked_paths_that_join_after_a_retry() {
    let mut workflow = service_build();
    step(&mut workflow, "official-integration")["transitions"] =
        json!({"success": "publish-results", "failure": "select-scope"});
    step(&mut workflow, "publish-results")["inputs"] = json!([]);
    let output = Scratch::new("checked-join").validate(&workflow);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn validate_rejects_a_failure_that_joins_the_success_path() {
    let mut workflow = service_build();
    step(&mut workflow, "official-integration")["transitions"] =
        json!({"success": "publish-results", "failure": "publish-results"});
    let output = Scratch::new("unchecked-join").validate(&workflow);
    assert_eq!(output.status.code(), Some(1));
    let error = rejected(&output);
    assert!(
        error.contains(
            "path select-scope -> official-integration -> publish-results -> complete \
             reaches complete without passing required checks `scenarios`, `package`, `acceptance`"
        ),
        "{error}"
    );
}

#[test]
fn validate_breaks_shortest_path_ties_by_transition_order() {
    let mut workflow = service_build();
    step(&mut workflow, "discover-behavior")["transitions"]["success"] = "publish-results".into();
    step(&mut workflow, "discover-behavior")["checks"] = json!(["scenarios", "acceptance"]);
    step(&mut workflow, "official-integration")["transitions"]["success"] =
        "publish-results".into();
    step(&mut workflow, "official-integration")["checks"] = json!(["package"]);
    let output = Scratch::new("shortest-tie").validate(&workflow);
    assert_eq!(output.status.code(), Some(1));
    let error = rejected(&output);
    assert!(
        error.contains(
            "path select-scope -> discover-behavior -> publish-results -> complete \
             reaches complete without passing required checks `package`"
        ),
        "{error}"
    );
}

/// Each step may pass its own check or skip it, so the routes to `complete` pass every
/// subset of 24 checks. The validator still answers well within its 10-second test limit.
#[test]
fn validate_handles_many_independent_checks() {
    let mut workflow = service_build();
    let template = step(&mut workflow, "discover-behavior").clone();
    let count = 24;
    let checks: Vec<String> = (0..count).map(|i| format!("check-{i}")).collect();
    let steps: Vec<Value> = (0..count)
        .map(|i| {
            let mut step = template.clone();
            let next = if i + 1 == count {
                "complete".to_string()
            } else {
                format!("choose-{}", i + 1)
            };
            let skip = if i + 1 == count {
                "blocked".to_string()
            } else {
                next.clone()
            };
            step["id"] = format!("choose-{i}").into();
            step["inputs"] = json!([]);
            step["checks"] = json!([checks[i]]);
            step["transitions"] = json!({"success": next, "failure": skip});
            step
        })
        .collect();
    workflow["required_checks"] = json!(checks);
    workflow["start"] = "choose-0".into();
    workflow["steps"] = json!(steps);
    let output = Scratch::new("many-checks").validate(&workflow);
    assert_eq!(output.status.code(), Some(1));
    let error = rejected(&output);
    assert!(
        error.contains("reaches complete without passing required checks `check-22`"),
        "{error}"
    );
}

#[test]
fn validate_rejects_unbounded_step() {
    let mut workflow = service_build();
    step(&mut workflow, "run-acceptance")["limits"]
        .as_object_mut()
        .unwrap()
        .remove("attempts")
        .unwrap();
    let error = rejected(&Scratch::new("unbounded").validate(&workflow));
    assert!(
        error.contains("step `run-acceptance`") && error.contains("attempt limit"),
        "{error}"
    );
}

#[test]
fn validate_rejects_unreachable_complete() {
    let mut workflow = service_build();
    step(&mut workflow, "build-the-fake")["transitions"]["success"] = "publish-results".into();
    let error = rejected(&Scratch::new("skipped-check").validate(&workflow));
    let path = "select-scope -> discover-behavior -> write-and-validate-scenarios \
                -> build-the-fake -> publish-results -> complete";
    assert!(error.contains(path), "{error}");
    assert!(
        error.contains("package") && error.contains("acceptance"),
        "{error}"
    );
}

/// A route back returns to the step that took it, so a workflow whose only way to `complete`
/// runs onward from a route back target is rejected: the build's own success blocks, and only
/// its route back target goes on to complete. The build reads the target, so the route back itself
/// is allowed and the path check has to find the problem.
#[test]
fn validate_rejects_completion_only_through_a_route_back() {
    let mut workflow = service_build();
    reads(&mut workflow, "build-the-fake", "check-and-repair");
    step(&mut workflow, "official-integration")["transitions"]["success"] = "blocked".into();
    step(&mut workflow, "build-the-fake")["transitions"] = json!({
        "success": "blocked",
        "failure": "build-the-fake",
        "branches": [{"when": "/artifacts", "to": "check-and-repair", "route_back": 1}],
    });
    let error = rejected(&Scratch::new("route-back-onward").validate(&workflow));
    assert!(
        error.contains("no path from `select-scope` reaches complete"),
        "{error}"
    );
}

/// A route back skips the steps between its caller and its target, so the target's inputs must
/// be produced before the caller can route back. Here the ordinary path runs `check-and-repair`
/// before `run-acceptance`, but `build-the-fake` routes straight back to `run-acceptance`. The build
/// reads its target, so the route back itself is allowed and the input check has to find the problem.
#[test]
fn validate_rejects_a_route_back_past_a_producer() {
    let mut workflow = service_build();
    reads(&mut workflow, "build-the-fake", "run-acceptance");
    step(&mut workflow, "build-the-fake")["transitions"] = json!({
        "success": "check-and-repair",
        "failure": "build-the-fake",
        "branches": [{"when": "/artifacts", "to": "run-acceptance", "route_back": 1}],
    });
    let error = rejected(&Scratch::new("route-back-producer").validate(&workflow));
    assert!(
        error.contains(
            "step `run-acceptance` reads the output of `check-and-repair`, but a path from the \
             start step reaches `run-acceptance` before `check-and-repair` passes"
        ),
        "{error}"
    );
}

/// A route back goes only to a step the routing step reads, so the target has passed before the
/// route back and the routing step reads its answer on return.
#[test]
fn validate_rejects_a_route_back_to_a_step_not_read() {
    let mut workflow = service_build();
    step(&mut workflow, "build-the-fake")["transitions"] = json!({
        "success": "check-and-repair",
        "failure": "build-the-fake",
        "branches": [{"when": "/artifacts", "to": "discover-behavior", "route_back": 1}],
    });
    let error = rejected(&Scratch::new("route-back-unread").validate(&workflow));
    assert!(
        error.contains(
            "a route back goes to a step this step reads, and `discover-behavior` isn't in its \
             inputs"
        ),
        "{error}"
    );
}

/// The route back limit belongs to the step, so its route back branches can't set different
/// limits: with `1` on one and `3` on the other, a result asking both would let the first run
/// again under the second's limit.
#[test]
fn validate_rejects_different_route_back_limits_on_one_step() {
    let mut workflow = service_build();
    reads(&mut workflow, "build-the-fake", "discover-behavior");
    step(&mut workflow, "build-the-fake")["transitions"] = json!({
        "success": "check-and-repair",
        "failure": "build-the-fake",
        "branches": [
            {"when": "/artifacts", "to": "write-and-validate-scenarios", "route_back": 1},
            {"when": "/artifacts", "to": "discover-behavior", "route_back": 3},
        ],
    });
    let error = rejected(&Scratch::new("route-back-limits").validate(&workflow));
    assert!(
        error.contains("step `build-the-fake`")
            && error.contains("its route backs share one limit, but set `route_back` to 1, 3"),
        "{error}"
    );
}

/// A route back condition is a JSON Pointer, so `~1` names a `/` in a property and `~0` a `~`. The
/// validator reads the schema with the decoded names, as the runner reads the output.
#[test]
fn validate_decodes_an_escaped_route_back_condition() {
    let scratch = Scratch::new("escaped-route-back");
    let path = scratch.0.join("schemas/result.schema.json");
    let mut schema: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    schema["properties"]["questions"] = json!({
        "type": "object",
        "properties": {"service/behavior": {"type": "array"}, "a~b": {"type": "array"}},
    });
    fs::write(&path, schema.to_string()).unwrap();
    let mut workflow = service_build();
    reads(&mut workflow, "build-the-fake", "discover-behavior");
    let route = |when: &str| {
        json!({
            "success": "check-and-repair",
            "failure": "build-the-fake",
            "branches": [{"when": when, "to": "discover-behavior", "route_back": 1}],
        })
    };
    for when in ["/questions/service~1behavior", "/questions/a~0b"] {
        step(&mut workflow, "build-the-fake")["transitions"] = route(when);
        let output = scratch.validate(&workflow);
        assert!(
            output.status.success(),
            "{when}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    step(&mut workflow, "build-the-fake")["transitions"] = route("/questions/service~1behaviour");
    let error = rejected(&scratch.validate(&workflow));
    assert!(
        error.contains("route back condition `/questions/service~1behaviour` is not an array"),
        "{error}"
    );
}

/// Runs the validator on edited fixture text and returns the findings it must report.
fn text_rejected(label: &str, text: &str) -> String {
    rejected(&Scratch::new(label).validate_text(text))
}

#[test]
fn validate_rejects_ambiguous_yaml() {
    let fixture = service_build_text();
    let edit = |from: &str, to: &str| {
        assert!(fixture.contains(from), "{from}");
        fixture.replacen(from, to, 1)
    };
    let cases = [
        (
            "repeated key",
            edit(
                "start: select-scope\n",
                "start: select-scope\nstart: publish-results\n",
            ),
            "line 5 column 1: key `start` appears more than once",
        ),
        (
            "repeated nested key",
            edit("spending: 5 }", "spending: 5, attempts: 3 }"),
            "key `attempts` appears more than once",
        ),
        (
            "anchor and alias",
            edit(
                "limits: { attempts: 2, minutes: 30, spending: 5 }",
                "limits: &bounds { attempts: 2, minutes: 30, spending: 5 }",
            )
            .replacen(
                "limits: { attempts: 1, minutes: 480, spending: 60 }",
                "limits: *bounds",
                1,
            ),
            "anchors and aliases are not supported",
        ),
        (
            "anchored scalar",
            edit("agent: Linden\n", "agent: &who Linden\n"),
            "line 8 column 17: anchors and aliases are not supported",
        ),
        (
            "anchored sequence",
            edit(
                "inputs: [service, use-case, versions]",
                "inputs: &i [service, use-case, versions]",
            ),
            "line 9 column 16: anchors and aliases are not supported",
        ),
        (
            "second document",
            format!("{fixture}---\nname: other\n"),
            "more than one YAML document",
        ),
        ("no document", String::new(), "contains no YAML document"),
        (
            "collection key",
            format!("? [name]\n: other\n{fixture}"),
            "line 1 column 3: a mapping key is not a string",
        ),
        (
            "number key",
            format!("1: other\n{fixture}"),
            "the document has a key that is not a string",
        ),
        (
            "empty value",
            edit("agent: Linden\n", "agent:\n"),
            "`/steps/0/agent` is null; no factory field accepts null",
        ),
        (
            "spending of 2^63",
            edit("spending: 5 }", "spending: 9223372036854775808 }"),
            "`/steps/0/limits/spending` is `9223372036854775808`, not a 64-bit signed integer",
        ),
        (
            "fraction",
            edit("spending: 5 }", "spending: 5.5 }"),
            "`/steps/0/limits/spending` is `5.5`, not a 64-bit signed integer",
        ),
    ];
    for (name, text, finding) in cases {
        let error = text_rejected("yaml", &text);
        assert!(error.contains(finding), "{name}: {error}");
    }
}

#[test]
fn validate_rejects_misspelled_field() {
    let text = service_build_text().replacen("after_interruption:", "after_interuption:", 1);
    let error = text_rejected("misspelled", &text);
    assert!(
        error.contains("unknown field `after_interuption`"),
        "{error}"
    );
}

type Edit = fn(&mut Value);

/// Edited copies that are still valid, because they spell the same values differently, sit at
/// a bound, or use an optional field.
const VALID: [(&str, Edit); 16] = [
    ("service build", |_| {}),
    ("agent step that only reads", |w| {
        step(w, "build-the-fake")["read_only"] = true.into();
    }),
    ("agent step asked again after a commit", |w| {
        step(w, "build-the-fake")["ask_again_after_commit"] = true.into();
    }),
    ("whole number written as a float", |w| {
        step(w, "select-scope")["limits"]["spending"] = 5.0.into();
    }),
    ("largest spending limit", |w| {
        step(w, "select-scope")["limits"]["spending"] = i64::MAX.into();
    }),
    ("optional read of a later step", |w| {
        let discover = step(w, "discover-behavior");
        discover["optional_inputs"] = json!(["publish-results"]);
        push(&mut discover["validation"], "{input:publish-results}");
    }),
    ("branch that holds with its output's block", |w| {
        let hold = json!({ "when": "/official_implementation", "to": "blocked", "hold": "/block" });
        push(
            &mut step(w, "select-scope")["transitions"]["branches"],
            hold,
        );
    }),
    (
        "branch that holds with a block whose fields list their values",
        |w| {
            holds(w, "block-fields.schema.json", "/listed");
        },
    ),
    (
        "branch that holds with a required input the step reads",
        |w| {
            holds(w, "block-fields.schema.json", "/read_input");
        },
    ),
    (
        "branch that holds with a required input that may be null",
        |w| {
            holds(w, "block-fields.schema.json", "/nullable_input");
        },
    ),
    (
        "branch that holds with a fixed block whose input the step reads",
        |w| {
            holds(w, "block-fields.schema.json", "/fixed_read_input");
        },
    ),
    (
        "branch that holds with an optional input that lists neither a string nor null",
        |w| {
            holds(w, "block-fields.schema.json", "/numbered_input");
        },
    ),
    (
        "branch that holds with a required string input when the step reads a workflow input",
        |w| {
            holds(w, "block-fields.schema.json", "/required_string_input");
        },
    ),
    (
        "branch that holds with a required input that may be null when the step reads no \
         workflow input",
        |w| {
            holds(
                w,
                "block-fields.schema.json",
                "/required_nullable_string_input",
            );
            step(w, "select-scope")["inputs"] = json!([]);
        },
    ),
    (
        "branch whose condition names a property with `/` through its escape `~1`",
        |w| {
            holds(w, "block-fields.schema.json", "/listed");
            let branches = &mut step(w, "select-scope")["transitions"]["branches"];
            let last = branches.as_array_mut().unwrap().last_mut().unwrap();
            last["when"] = "/review~1held".into();
        },
    ),
    (
        "call step that derives an input from a property of a step input",
        |w| {
            step(w, "official-integration")["derived_inputs"] =
                json!({ "use-case": { "from": "select-scope", "at": "/operations" } });
        },
    ),
];

fn remove(workflow: &mut Value, id: &str, object: &str, field: &str) {
    let step = step(workflow, id);
    let target = if object.is_empty() {
        step
    } else {
        &mut step[object]
    };
    target.as_object_mut().unwrap().remove(field).unwrap();
}

fn push(list: &mut Value, item: impl Into<Value>) {
    list.as_array_mut().unwrap().push(item.into());
}

/// Points `select-scope` at the output schema `schema` and adds a branch that holds the run with
/// the block at `hold`.
fn holds(workflow: &mut Value, schema: &str, hold: &str) {
    let select = step(workflow, "select-scope");
    select["output_schema"] = format!("schemas/{schema}").into();
    let branch = json!({ "when": "/official_implementation", "to": "blocked", "hold": hold });
    push(&mut select["transitions"]["branches"], branch);
}

/// Edited copies of the fixture, each broken in one way, with the finding the validator reports.
const CASES: &[(&str, &str, Edit)] = &[
    (
        "command step that only reads",
        "only an agent step may set `read_only`",
        |w| {
            step(w, "check-and-repair")["read_only"] = true.into();
        },
    ),
    (
        "command step asked again after a commit",
        "only an agent step may set `ask_again_after_commit`",
        |w| {
            step(w, "check-and-repair")["ask_again_after_commit"] = true.into();
        },
    ),
    (
        "asked again after a commit as text",
        "invalid type: string",
        |w| {
            step(w, "build-the-fake")["ask_again_after_commit"] = "yes".into();
        },
    ),
    ("extra top-level field", "unknown field `owner`", |w| {
        w["owner"] = "factory".into();
    }),
    (
        "uppercase workflow name",
        "workflow `Service-Build` must start with a lowercase letter",
        |w| {
            w["name"] = "Service-Build".into();
        },
    ),
    (
        "repeated workflow input",
        "input `service` is declared more than once",
        |w| {
            push(&mut w["inputs"], "service");
        },
    ),
    (
        "repeated required check",
        "required check `package` is declared more than once",
        |w| {
            push(&mut w["required_checks"], "package");
        },
    ),
    (
        "no required checks",
        "between 1 and 64 required checks",
        |w| {
            w["required_checks"] = json!([]);
        },
    ),
    (
        "65 required checks",
        "between 1 and 64 required checks",
        |w| {
            w["required_checks"] = (0..65).map(|n| format!("check-{n}")).collect();
        },
    ),
    (
        "no steps",
        "start step `select-scope` does not exist",
        |w| {
            w["steps"] = json!([]);
        },
    ),
    ("no start", "missing field `start`", |w| {
        w.as_object_mut().unwrap().remove("start");
    }),
    (
        "missing start step",
        "start step `begin` does not exist",
        |w| {
            w["start"] = "begin".into();
        },
    ),
    (
        "repeated step",
        "step `publish-results` is declared more than once",
        |w| {
            let copy = step(w, "publish-results").clone();
            push(&mut w["steps"], copy);
        },
    ),
    (
        "step named complete",
        "step `complete` uses a reserved target name",
        |w| {
            step(w, "publish-results")["id"] = "complete".into();
        },
    ),
    (
        "step named blocked",
        "step `blocked` uses a reserved target name",
        |w| {
            step(w, "publish-results")["id"] = "blocked".into();
        },
    ),
    (
        "step id with a leading digit",
        "step `9publish` must start with a lowercase letter",
        |w| {
            step(w, "publish-results")["id"] = "9publish".into();
        },
    ),
    (
        "step named like an input",
        "step `publish-results` has the same name as an input",
        |w| {
            push(&mut w["inputs"], "publish-results");
        },
    ),
    (
        "required check that no step passes",
        "no step passes required check `review`",
        |w| {
            push(&mut w["required_checks"], "review");
        },
    ),
    ("extra step field", "unknown field `notes`", |w| {
        step(w, "build-the-fake")["notes"] = "extra".into();
    }),
    ("no kind", "step `build-the-fake`: no kind", |w| {
        remove(w, "build-the-fake", "", "kind");
    }),
    (
        "agent field on a command step",
        "a command step has an `agent` field",
        |w| {
            step(w, "check-and-repair")["agent"] = "Rowan".into();
        },
    ),
    (
        "null agent on a command step",
        "`/steps/5/agent` is null",
        |w| {
            step(w, "check-and-repair")["agent"] = Value::Null;
        },
    ),
    (
        "null workflow on an agent step",
        "`/steps/4/workflow` is null",
        |w| {
            step(w, "build-the-fake")["workflow"] = Value::Null;
        },
    ),
    (
        "blank command program",
        "a command step needs its `command` field",
        |w| {
            step(w, "check-and-repair")["command"] = json!([" ", "test"]);
        },
    ),
    (
        "command step without a command",
        "step `check-and-repair`: a command step needs its `command` field",
        |w| {
            remove(w, "check-and-repair", "", "command");
        },
    ),
    (
        "blank agent",
        "step `select-scope`: an agent step needs its `agent` field",
        |w| {
            step(w, "select-scope")["agent"] = " ".into();
        },
    ),
    (
        "malformed child workflow name",
        "step `official-integration`: a workflow step needs its `workflow` field",
        |w| {
            step(w, "official-integration")["workflow"] = "Official_Integration".into();
        },
    ),
    (
        "no inputs list",
        "step `build-the-fake`: no inputs list",
        |w| {
            remove(w, "build-the-fake", "", "inputs");
        },
    ),
    (
        "unknown input",
        "input `scenarios` is neither a workflow input nor another step",
        |w| {
            step(w, "build-the-fake")["inputs"] = json!(["scenarios"]);
        },
    ),
    (
        "step that lists itself as an input",
        "step `build-the-fake`: input `build-the-fake` is neither a workflow input nor another step",
        |w| {
            push(&mut step(w, "build-the-fake")["inputs"], "build-the-fake");
        },
    ),
    (
        "validation placeholder for an input the step doesn't list",
        "step `build-the-fake`: `{input:scenarios}` names no input of the step",
        |w| {
            push(
                &mut step(w, "build-the-fake")["validation"],
                "{input:scenarios}",
            );
        },
    ),
    (
        "command placeholder for an input the step doesn't list",
        "step `publish-results`: `{input:acceptance}` names no input of the step",
        |w| {
            push(
                &mut step(w, "publish-results")["command"],
                "{input:acceptance}",
            );
        },
    ),
    (
        "interruption check placeholder for an input the step doesn't list",
        "step `publish-results`: `{input:results}` names no input of the step",
        |w| {
            push(
                &mut step(w, "publish-results")["after_interruption"]["command"],
                "{input:results}",
            );
        },
    ),
    (
        "no output schema",
        "step `build-the-fake`: no output schema",
        |w| {
            remove(w, "build-the-fake", "", "output_schema");
        },
    ),
    (
        "absent output schema file",
        "output schema `schemas/absent.schema.json`:",
        |w| {
            step(w, "build-the-fake")["output_schema"] = "schemas/absent.schema.json".into();
        },
    ),
    (
        "absolute output schema",
        "output schema `/schemas/result.schema.json` must be relative to the workflow",
        |w| {
            step(w, "build-the-fake")["output_schema"] = "/schemas/result.schema.json".into();
        },
    ),
    (
        "output schema that isn't an object",
        "output schema `schemas/not-an-object.json` is not a JSON object",
        |w| {
            step(w, "build-the-fake")["output_schema"] = "schemas/not-an-object.json".into();
        },
    ),
    (
        "no validation command",
        "step `discover-behavior`: no validation command",
        |w| {
            remove(w, "discover-behavior", "", "validation");
        },
    ),
    (
        "blank validation program",
        "the validation command has no program",
        |w| {
            step(w, "discover-behavior")["validation"] = json!([" "]);
        },
    ),
    (
        "undeclared check",
        "`review` is not a required check of the workflow",
        |w| {
            step(w, "build-the-fake")["checks"] = json!(["review"]);
        },
    ),
    (
        "no success transition",
        "step `build-the-fake`: no success transition",
        |w| {
            remove(w, "build-the-fake", "transitions", "success");
        },
    ),
    (
        "no transitions",
        "step `build-the-fake`: no success transition",
        |w| {
            remove(w, "build-the-fake", "", "transitions");
        },
    ),
    (
        "no failure transition",
        "step `build-the-fake`: no failure transition",
        |w| {
            remove(w, "build-the-fake", "transitions", "failure");
        },
    ),
    (
        "failure completes",
        "a failure transition cannot complete the workflow",
        |w| {
            step(w, "run-acceptance")["transitions"]["failure"] = "complete".into();
        },
    ),
    (
        "output failure completes",
        "an output failure transition cannot complete the workflow",
        |w| {
            step(w, "run-acceptance")["transitions"]["output_failure"] = "complete".into();
        },
    ),
    (
        "output failure to an unknown step",
        "transition to unknown step `nowhere`",
        |w| {
            step(w, "run-acceptance")["transitions"]["output_failure"] = "nowhere".into();
        },
    ),
    (
        "output failure to another step",
        "an output failure transition returns to its own step `run-acceptance` or to `blocked`, \
         not `build-the-fake`",
        |w| {
            step(w, "run-acceptance")["transitions"]["output_failure"] = "build-the-fake".into();
        },
    ),
    ("extra transition field", "unknown field `retry`", |w| {
        step(w, "build-the-fake")["transitions"]["retry"] = "build-the-fake".into();
    }),
    (
        "unknown success target",
        "step `run-acceptance`: transition to unknown step `publish`",
        |w| {
            step(w, "run-acceptance")["transitions"]["success"] = "publish".into();
        },
    ),
    (
        "unknown failure target",
        "step `publish-results`: transition to unknown step `blokced`",
        |w| {
            step(w, "publish-results")["transitions"]["failure"] = "blokced".into();
        },
    ),
    ("extra branch field", "unknown field `otherwise`", |w| {
        step(w, "select-scope")["transitions"]["branches"][0]["otherwise"] = "blocked".into();
    }),
    (
        "branch condition without a slash",
        "branch condition `official_implementation` is not a boolean",
        |w| {
            step(w, "select-scope")["transitions"]["branches"][0]["when"] =
                "official_implementation".into();
        },
    ),
    (
        "branch on a list",
        "branch condition `/operations` is not a boolean",
        |w| {
            step(w, "select-scope")["transitions"]["branches"][0]["when"] = "/operations".into();
        },
    ),
    (
        "no attempt limit",
        "step `run-acceptance`: no attempt limit",
        |w| {
            remove(w, "run-acceptance", "limits", "attempts");
        },
    ),
    (
        "no limits",
        "step `run-acceptance`: no attempt limit",
        |w| {
            remove(w, "run-acceptance", "", "limits");
        },
    ),
    (
        "zero attempt limit",
        "the attempt limit must be at least 1",
        |w| {
            step(w, "run-acceptance")["limits"]["attempts"] = 0.into();
        },
    ),
    ("attempt limit beyond 32 bits", "expected u32", |w| {
        step(w, "run-acceptance")["limits"]["attempts"] = 4_294_967_296_u64.into();
    }),
    (
        "no time limit",
        "step `run-acceptance`: no time limit",
        |w| {
            remove(w, "run-acceptance", "limits", "minutes");
        },
    ),
    (
        "zero time limit",
        "the time limit must be at least 1 minute",
        |w| {
            step(w, "publish-results")["limits"]["minutes"] = 0.into();
        },
    ),
    ("time limit beyond 32 bits", "expected u32", |w| {
        step(w, "publish-results")["limits"]["minutes"] = 4_294_967_296_u64.into();
    }),
    (
        "no spending limit",
        "step `select-scope`: no spending limit",
        |w| {
            remove(w, "select-scope", "limits", "spending");
        },
    ),
    (
        "fractional spending limit",
        "`/steps/0/limits/spending` is `5.5`, not a 64-bit signed integer",
        |w| {
            step(w, "select-scope")["limits"]["spending"] = 5.5.into();
        },
    ),
    ("negative spending limit", "expected u64", |w| {
        step(w, "select-scope")["limits"]["spending"] = (-1).into();
    }),
    (
        "spending limit beyond 63 bits",
        "is `18446744073709551615`, not a 64-bit signed integer",
        |w| {
            // The schema validator compares numbers as floats, so this case stays well past 2^63;
            // `validate_rejects_ambiguous_yaml` checks the exact bound.
            step(w, "select-scope")["limits"]["spending"] = u64::MAX.into();
        },
    ),
    ("extra limit", "unknown field `retries`", |w| {
        step(w, "run-acceptance")["limits"]["retries"] = 2.into();
    }),
    (
        "no interruption behavior",
        "step `build-the-fake`: no behavior after interruption",
        |w| {
            remove(w, "build-the-fake", "", "after_interruption");
        },
    ),
    ("verify without a command", "missing field `command`", |w| {
        step(w, "publish-results")["after_interruption"] = json!({ "mode": "verify" });
    }),
    (
        "verify with a blank program",
        "the interruption check command has no program",
        |w| {
            step(w, "publish-results")["after_interruption"]["command"] = json!([""]);
        },
    ),
    (
        "verify with an extra field",
        "unknown field `retries`",
        |w| {
            step(w, "publish-results")["after_interruption"]["retries"] = 2.into();
        },
    ),
    ("rerun with a command", "unknown field `command`", |w| {
        step(w, "build-the-fake")["after_interruption"]["command"] = json!(["cargo", "build"]);
    }),
    (
        "skipped check",
        "path select-scope -> discover-behavior -> write-and-validate-scenarios -> build-the-fake -> publish-results -> complete reaches complete without passing required checks `package`, `acceptance`",
        |w| {
            step(w, "build-the-fake")["transitions"]["success"] = "publish-results".into();
        },
    ),
    (
        "repair loop skips a check",
        "path select-scope -> discover-behavior -> write-and-validate-scenarios -> build-the-fake -> check-and-repair -> run-acceptance -> publish-results -> complete reaches complete without passing required checks `package`",
        |w| {
            step(w, "check-and-repair")["transitions"]["failure"] = "run-acceptance".into();
        },
    ),
    (
        "failure back to the start",
        "path select-scope -> discover-behavior -> write-and-validate-scenarios -> build-the-fake -> publish-results -> complete reaches complete without passing required checks `package`, `acceptance`",
        |w| {
            step(w, "discover-behavior")["transitions"]["failure"] = "select-scope".into();
            step(w, "build-the-fake")["transitions"]["success"] = "publish-results".into();
        },
    ),
    (
        "shorter of two skipping paths",
        "path select-scope -> discover-behavior -> write-and-validate-scenarios -> run-acceptance -> publish-results -> complete reaches complete without passing required checks `scenarios`, `package`",
        |w| {
            step(w, "write-and-validate-scenarios")["transitions"]["failure"] =
                "run-acceptance".into();
        },
    ),
    (
        "no path to complete",
        "no path from `select-scope` reaches complete",
        |w| {
            step(w, "official-integration")["transitions"]["success"] = "blocked".into();
            step(w, "publish-results")["transitions"]["success"] = "blocked".into();
        },
    ),
    (
        "unreachable step",
        "step `select-scope` is unreachable from the start step",
        |w| {
            w["start"] = "discover-behavior".into();
        },
    ),
    (
        "read before its step passes",
        "step `discover-behavior` reads the output of `check-and-repair`, but a path from the start \
         step reaches `discover-behavior` before `check-and-repair` passes",
        |w| {
            push(
                &mut step(w, "discover-behavior")["inputs"],
                "check-and-repair",
            );
        },
    ),
    (
        "optional input the step also reads",
        "step `discover-behavior`: optional input `select-scope` is also one of the step's inputs",
        |w| {
            step(w, "discover-behavior")["optional_inputs"] = json!(["select-scope"]);
        },
    ),
    (
        "optional workflow input",
        "step `discover-behavior`: optional input `versions` is not another step",
        |w| {
            step(w, "discover-behavior")["optional_inputs"] = json!(["versions"]);
        },
    ),
    (
        "step that lists itself as an optional input",
        "step `discover-behavior`: optional input `discover-behavior` is not another step",
        |w| {
            step(w, "discover-behavior")["optional_inputs"] = json!(["discover-behavior"]);
        },
    ),
    (
        "hold on a branch that doesn't block",
        "step `select-scope`: branch hold `/block` needs a branch to `blocked`",
        |w| {
            step(w, "select-scope")["transitions"]["branches"][0]["hold"] = "/block".into();
        },
    ),
    (
        "hold that names no output property",
        "step `select-scope`: branch hold `/reason` is not a property in the output schema",
        |w| {
            let hold = json!({
                "when": "/official_implementation", "to": "blocked", "hold": "/reason"
            });
            push(
                &mut step(w, "select-scope")["transitions"]["branches"],
                hold,
            );
        },
    ),
    (
        "hold that names a boolean",
        "step `select-scope`: branch hold `/official_implementation` names a property that can't \
         hold a block: an object with `cause` and `clears`",
        |w| {
            let hold = json!({
                "when": "/official_implementation",
                "to": "blocked",
                "hold": "/official_implementation",
            });
            push(
                &mut step(w, "select-scope")["transitions"]["branches"],
                hold,
            );
        },
    ),
    (
        "hold whose cause is an integer",
        "step `select-scope`: branch hold `/block` names a block whose `cause` can't be a string",
        |w| {
            let select = step(w, "select-scope");
            select["output_schema"] = "schemas/integer-cause.schema.json".into();
            let hold = json!({
                "when": "/official_implementation", "to": "blocked", "hold": "/block"
            });
            push(&mut select["transitions"]["branches"], hold);
        },
    ),
    (
        "hold whose cause is a constant number",
        "step `select-scope`: branch hold `/numbered_cause` names a block whose `cause` can't be \
         a string",
        |w| holds(w, "block-fields.schema.json", "/numbered_cause"),
    ),
    (
        "hold whose clears lists no string",
        "step `select-scope`: branch hold `/numbered_clears` names a block whose `clears` can't \
         be a string",
        |w| holds(w, "block-fields.schema.json", "/numbered_clears"),
    ),
    (
        "hold whose required input lists neither a string nor null",
        "step `select-scope`: branch hold `/required_numbered_input` names a block whose \
         required `input` can be neither null nor a workflow input that the step reads",
        |w| holds(w, "block-fields.schema.json", "/required_numbered_input"),
    ),
    (
        "hold whose required string input names no input of a step that reads no workflow input",
        "step `select-scope`: branch hold `/required_string_input` names a block whose required \
         `input` can be neither null nor a workflow input that the step reads",
        |w| {
            holds(w, "block-fields.schema.json", "/required_string_input");
            step(w, "select-scope")["inputs"] = json!([]);
        },
    ),
    (
        "hold whose closed block requires a field it doesn't declare",
        "step `select-scope`: branch hold `/closed_requires_undeclared` names a block that \
         requires `note` and closes its properties without declaring it, so no output can hold \
         the run",
        |w| holds(w, "block-fields.schema.json", "/closed_requires_undeclared"),
    ),
    (
        "hold whose cause has a minimum length above its maximum",
        "step `select-scope`: branch hold `/unmeasured_cause` names a block whose `cause` can't \
         be a string",
        |w| holds(w, "block-fields.schema.json", "/unmeasured_cause"),
    ),
    (
        "hold whose cause admits no value",
        "step `select-scope`: branch hold `/false_cause` names a block whose `cause` can't be a \
         string",
        |w| holds(w, "block-fields.schema.json", "/false_cause"),
    ),
    (
        "hold whose cause const and enum share no value",
        "step `select-scope`: branch hold `/disjoint_cause` names a block whose `cause` can't be \
         a string",
        |w| holds(w, "block-fields.schema.json", "/disjoint_cause"),
    ),
    (
        "hold whose closed block leaves out clears",
        "step `select-scope`: branch hold `/closed_without_clears` names a property that can't \
         hold a block: an object with `cause` and `clears`",
        |w| holds(w, "block-fields.schema.json", "/closed_without_clears"),
    ),
    (
        "hold whose required input names no input the step reads",
        "step `select-scope`: branch hold `/unread_input` names a block whose required `input` \
         can be neither null nor a workflow input that the step reads",
        |w| holds(w, "block-fields.schema.json", "/unread_input"),
    ),
    (
        "hold whose fixed block names an input the step doesn't read",
        "step `select-scope`: branch hold `/fixed_unread_input` names a block whose `const` or \
         `enum` lists only blocks whose `input` isn't a workflow input that the step reads",
        |w| holds(w, "block-fields.schema.json", "/fixed_unread_input"),
    ),
    (
        "hold whose listed blocks name only inputs the step doesn't read",
        "step `select-scope`: branch hold `/listed_unread_inputs` names a block whose `const` or \
         `enum` lists only blocks whose `input` isn't a workflow input that the step reads",
        |w| holds(w, "block-fields.schema.json", "/listed_unread_inputs"),
    ),
    (
        "hold whose required input lists null outside its type and an input the step doesn't read",
        "step `select-scope`: branch hold `/typed_null_unread_input` names a block whose required \
         `input` can be neither null nor a workflow input that the step reads",
        |w| holds(w, "block-fields.schema.json", "/typed_null_unread_input"),
    ),
    (
        "hold whose listed blocks pair a null input outside its type with an input the step \
         doesn't read",
        "step `select-scope`: branch hold `/listed_typed_null_unread_input` names a block whose \
         `const` or `enum` lists only blocks whose `input` isn't a workflow input that the step \
         reads",
        |w| {
            holds(
                w,
                "block-fields.schema.json",
                "/listed_typed_null_unread_input",
            );
        },
    ),
    (
        "hold whose fixed block has a cause its field doesn't allow",
        "step `select-scope`: branch hold `/fixed_cause_outside_its_field` names a property that \
         can't hold a block",
        |w| {
            holds(
                w,
                "block-fields.schema.json",
                "/fixed_cause_outside_its_field",
            );
        },
    ),
    (
        "hold whose fixed block lacks an input the block requires",
        "step `select-scope`: branch hold `/fixed_without_required_input` names a property that \
         can't hold a block",
        |w| {
            holds(
                w,
                "block-fields.schema.json",
                "/fixed_without_required_input",
            );
        },
    ),
    (
        "hold whose fixed block has a field its closed properties leave out",
        "step `select-scope`: branch hold `/fixed_outside_closed_properties` names a property \
         that can't hold a block",
        |w| {
            holds(
                w,
                "block-fields.schema.json",
                "/fixed_outside_closed_properties",
            );
        },
    ),
    (
        "output schema that climbs through `..`",
        "output schema `schemas/../schemas/result.schema.json` must stay inside the workflow's \
         directory",
        |w| {
            step(w, "build-the-fake")["output_schema"] =
                "schemas/../schemas/result.schema.json".into();
        },
    ),
    (
        "derived input on an agent step",
        "step `discover-behavior`: only a workflow step derives inputs",
        |w| {
            step(w, "discover-behavior")["derived_inputs"] =
                json!({ "use-case": { "from": "select-scope", "at": "/operations" } });
        },
    ),
    (
        "uppercase derived input",
        "derived input `Use-case` must start with a lowercase letter",
        |w| {
            step(w, "official-integration")["derived_inputs"] =
                json!({ "Use-case": { "from": "select-scope", "at": "/operations" } });
        },
    ),
    (
        "derived input the step also reads",
        "step `official-integration`: derived input `target-base` is also one of the step's inputs",
        |w| {
            step(w, "official-integration")["derived_inputs"] =
                json!({ "target-base": { "from": "select-scope", "at": "/operations" } });
        },
    ),
    (
        "derived input from a name the step doesn't read",
        "derived input `use-case` reads `versions`, which is not one of the step's inputs",
        |w| {
            step(w, "official-integration")["derived_inputs"] =
                json!({ "use-case": { "from": "versions", "at": "/operations" } });
        },
    ),
    (
        "derived input from an absent property",
        "derived input `use-case` reads `/service`, which is not a property in `select-scope`'s output",
        |w| {
            step(w, "official-integration")["derived_inputs"] =
                json!({ "use-case": { "from": "select-scope", "at": "/service" } });
        },
    ),
];

/// Cases that only the validator rejects: JSON Schema can't follow paths through the steps or
/// match a name in one field against the names declared in another.
const CHECKER_ONLY: &[&str] = &[
    "missing start step",
    "absolute output schema",
    "output schema that isn't an object",
    "repeated step",
    "step named like an input",
    "required check that no step passes",
    "unknown input",
    "step that lists itself as an input",
    "validation placeholder for an input the step doesn't list",
    "command placeholder for an input the step doesn't list",
    "interruption check placeholder for an input the step doesn't list",
    "absent output schema file",
    "undeclared check",
    "unknown success target",
    "unknown failure target",
    "output failure to an unknown step",
    "output failure to another step",
    "branch on a list",
    "skipped check",
    "repair loop skips a check",
    "failure back to the start",
    "shorter of two skipping paths",
    "no path to complete",
    "unreachable step",
    "read before its step passes",
    "optional input the step also reads",
    "optional workflow input",
    "step that lists itself as an optional input",
    "hold that names no output property",
    "hold that names a boolean",
    "hold whose cause is an integer",
    "hold whose cause is a constant number",
    "hold whose clears lists no string",
    "hold whose required input lists neither a string nor null",
    "hold whose required string input names no input of a step that reads no workflow input",
    "hold whose closed block requires a field it doesn't declare",
    "hold whose cause has a minimum length above its maximum",
    "hold whose cause admits no value",
    "hold whose cause const and enum share no value",
    "hold whose closed block leaves out clears",
    "hold whose required input names no input the step reads",
    "hold whose fixed block names an input the step doesn't read",
    "hold whose listed blocks name only inputs the step doesn't read",
    "hold whose required input lists null outside its type and an input the step doesn't read",
    "hold whose listed blocks pair a null input outside its type with an input the step doesn't \
     read",
    "hold whose fixed block has a cause its field doesn't allow",
    "hold whose fixed block lacks an input the block requires",
    "hold whose fixed block has a field its closed properties leave out",
    "output schema that climbs through `..`",
    "derived input the step also reads",
    "derived input from a name the step doesn't read",
    "derived input from an absent property",
];

#[test]
fn validate_reports_each_broken_contract() {
    let scratch = Scratch::new("contract");
    let mut wrong = Vec::new();
    for (name, edit) in VALID {
        let mut workflow = service_build();
        edit(&mut workflow);
        let output = scratch.validate(&workflow);
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            wrong.push(format!("{name}: refused: {error}"));
        }
    }
    for (name, finding, edit) in CASES {
        let mut workflow = service_build();
        edit(&mut workflow);
        let output = scratch.validate(&workflow);
        let error = String::from_utf8_lossy(&output.stderr);
        if output.status.success() || !error.contains(finding) {
            let shown = String::from_utf8_lossy(&output.stdout);
            wrong.push(format!("{name}: {}: {shown}{error}", output.status));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Holds on the blocks of `subset.schema.json`, each with what `runner validate` reports about
/// it, or `None` for a block whose schema stays inside the subset of JSON Schema the check reads.
const SUBSET: &[(&str, Option<&str>)] = &[
    (
        "/unevaluated",
        Some(
            "uses `unevaluatedProperties` at `schemas/subset.schema.json#/properties/unevaluated`",
        ),
    ),
    (
        "/patterned",
        Some("uses `patternProperties` at `schemas/subset.schema.json#/properties/patterned`"),
    ),
    (
        "/named",
        Some("uses `propertyNames` at `schemas/subset.schema.json#/properties/named`"),
    ),
    (
        "/counted",
        Some("uses `maxProperties` at `schemas/subset.schema.json#/properties/counted`"),
    ),
    (
        "/extended",
        Some("uses `additionalProperties` at `schemas/subset.schema.json#/properties/extended`"),
    ),
    (
        "/combined",
        Some("uses `allOf` at `schemas/subset.schema.json#/properties/combined`"),
    ),
    (
        "/either",
        Some("uses `anyOf` at `schemas/subset.schema.json#/properties/either/properties/cause`"),
    ),
    (
        "/one",
        Some("uses `oneOf` at `schemas/subset.schema.json#/properties/one`"),
    ),
    (
        "/negated",
        Some("uses `not` at `schemas/subset.schema.json#/properties/negated`"),
    ),
    (
        "/conditional",
        Some("uses `if` at `schemas/subset.schema.json#/properties/conditional`"),
    ),
    (
        "/typed",
        Some(
            "uses `type` beside `$ref` at \
             `schemas/subset.schema.json#/properties/typed/properties/cause`",
        ),
    ),
    (
        "/opened",
        Some(
            "uses `additionalProperties` beside `$ref` at \
             `schemas/subset.schema.json#/properties/opened`",
        ),
    ),
    (
        "/result/block",
        Some(
            "uses `$ref` at `schemas/subset.schema.json#/properties/result`, before the end of \
             the pointer",
        ),
    ),
    (
        "/anchored",
        Some(
            "uses `$ref` to `#blk` at `schemas/subset.schema.json#/properties/anchored`, whose \
             fragment isn't a JSON pointer",
        ),
    ),
    (
        "/encoded",
        Some(
            "uses `$ref` to `#/$defs/a%20block` at \
             `schemas/subset.schema.json#/properties/encoded`, whose fragment isn't a JSON \
             pointer",
        ),
    ),
    (
        "/nested/block",
        Some(
            "uses `properties` naming `block` at \
             `schemas/subset.schema.json#/properties/nested/allOf/0/properties`",
        ),
    ),
    (
        "/constant",
        Some("names a property that can't hold a block"),
    ),
    ("/listed", Some("names a property that can't hold a block")),
    (
        "/untyped/block",
        Some(
            "passes through `schemas/subset.schema.json#/properties/untyped`, which allows an \
             array",
        ),
    ),
    (
        "/scalar/block",
        Some(
            "passes through `schemas/subset.schema.json#/properties/scalar`, which can't be an \
             object",
        ),
    ),
    (
        "/patterned_input",
        Some(
            "uses `pattern` at \
             `schemas/subset.schema.json#/properties/patterned_input/properties/input`",
        ),
    ),
    (
        "/measured_fixed_cause",
        Some(
            "uses `minLength` at \
             `schemas/subset.schema.json#/properties/measured_fixed_cause/properties/cause`",
        ),
    ),
    (
        "/listed_long_cause",
        Some(
            "uses `maxLength` at \
             `schemas/subset.schema.json#/properties/listed_long_cause/properties/cause`",
        ),
    ),
    ("/guarded/block", None),
    ("/referenced", None),
];

#[test]
fn validate_reads_only_a_stated_subset_of_json_schema_for_a_hold() {
    let scratch = Scratch::new("subset");
    for (hold, finding) in SUBSET {
        let mut workflow = service_build();
        holds(&mut workflow, "subset.schema.json", hold);
        let output = scratch.validate(&workflow);
        let Some(finding) = finding else {
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{hold}: {error}");
            continue;
        };
        let error = rejected(&output);
        let expected = format!("step `select-scope`: branch hold `{hold}` {finding}");
        assert!(error.contains(&expected), "{hold}: {error}");
        let subset = "; this check reads only `type`, `properties`, `required`";
        assert_eq!(
            finding.starts_with("uses"),
            error.contains(subset),
            "{hold}: {error}"
        );
    }
}

/// A valid block under a parent whose `not` forbids it: no output that passes the schema has the
/// block, so `runner validate` refuses the hold, and accepts it once the parent allows the block.
#[test]
fn validate_rejects_a_hold_whose_parent_forbids_its_block() {
    let scratch = Scratch::new("forbidden");
    let mut workflow = service_build();
    holds(&mut workflow, "forbidden.schema.json", "/block");
    let error = rejected(&scratch.validate(&workflow));
    let expected = "step `select-scope`: branch hold `/block` names a property that no output \
                    can have: no object that `schemas/forbidden.schema.json#` allows has `block`";
    assert!(error.contains(expected), "{error}");
    let path = scratch.0.join("schemas").join("forbidden.schema.json");
    let mut schema: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    schema.as_object_mut().unwrap().remove("not").unwrap();
    fs::write(
        scratch.0.join("schemas").join("allowed.schema.json"),
        schema.to_string(),
    )
    .unwrap();
    let mut workflow = service_build();
    holds(&mut workflow, "allowed.schema.json", "/block");
    let output = scratch.validate(&workflow);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{error}");
}

/// Holds under the parents of `conditions.schema.json`, each with what `runner validate` reports
/// about it, or `None` for a hold that some output can have: conditions that forbid the block,
/// conditions the check doesn't decide, required properties that can't be present, and blocks
/// that require or list a property whose schema is `false`.
const CONDITIONS: &[(&str, Option<&str>)] = &[
    (
        "/negated/block",
        Some(
            "names a property that no output can have: no object that \
             `schemas/conditions.schema.json#/properties/negated` allows has `block`",
        ),
    ),
    (
        "/all/block",
        Some(
            "names a property that no output can have: no object that \
             `schemas/conditions.schema.json#/properties/all` allows has `block`",
        ),
    ),
    (
        "/any/block",
        Some(
            "names a property that no output can have: no object that \
             `schemas/conditions.schema.json#/properties/any` allows has `block`",
        ),
    ),
    (
        "/one/block",
        Some(
            "names a property that no output can have: no object that \
             `schemas/conditions.schema.json#/properties/one` allows has `block`",
        ),
    ),
    (
        "/then/block",
        Some(
            "names a property that no output can have: no object that \
             `schemas/conditions.schema.json#/properties/then` allows has `block`",
        ),
    ),
    (
        "/else/block",
        Some(
            "names a property that no output can have: no object that \
             `schemas/conditions.schema.json#/properties/else` allows has `block`",
        ),
    ),
    (
        "/fixed/block",
        Some(
            "names a property that no output can have: no object that \
             `schemas/conditions.schema.json#/properties/fixed` allows has `block`",
        ),
    ),
    (
        "/vetoed/block",
        Some(
            "names a property that no output can have: no object that \
             `schemas/conditions.schema.json#/properties/vetoed` allows has `block`",
        ),
    ),
    (
        "/ghost/block",
        Some(
            "names a property that no output can have: no object that \
             `schemas/conditions.schema.json#/properties/ghost` allows has `block`",
        ),
    ),
    (
        "/depended/block",
        Some("uses `dependentRequired` at `schemas/conditions.schema.json#/properties/depended`"),
    ),
    (
        "/dependent/block",
        Some("uses `dependentSchemas` at `schemas/conditions.schema.json#/properties/dependent`"),
    ),
    (
        "/named/block",
        Some("uses `propertyNames` at `schemas/conditions.schema.json#/properties/named`"),
    ),
    (
        "/typed/block",
        Some(
            "uses `type` at \
             `schemas/conditions.schema.json#/properties/typed/if/properties/flag`",
        ),
    ),
    (
        "/numbered/block",
        Some(
            "uses `const` with a value other than a boolean, a string, or null at \
             `schemas/conditions.schema.json#/properties/numbered/if/properties/count`",
        ),
    ),
    (
        "/referenced/block",
        Some(
            "uses `$ref` at \
             `schemas/conditions.schema.json#/properties/referenced/properties/flag`, a property \
             whose value a condition tests",
        ),
    ),
    (
        "/noted",
        Some(
            "names a block that requires `note`, whose schema is `false`, so no output can hold \
             the run",
        ),
    ),
    (
        "/listed_noted",
        Some("names a property that can't hold a block"),
    ),
    ("/gapped/block", None),
    ("/scoped/block", None),
    ("/spared/block", None),
    ("/quiet", None),
];

#[test]
fn validate_decides_the_conditions_on_the_way_to_a_hold() {
    decides("conditions", CONDITIONS);
}

/// Holds under the parents of `siblings.schema.json`, each with what `runner validate` reports
/// about it, or `None` for a hold that some output can have: properties beside the block that a
/// parent requires or its conditions name, whose schemas allow a value or none, through `false`
/// nested in an object, a reference, an array of `false`, or numbers that differ by value, and a
/// schema the check can neither satisfy nor prove empty; and blocks that require a property no
/// value fits, list one whose nested value its schema refuses, or constrain `cause` by a
/// `pattern` and a length.
const SIBLINGS: &[(&str, Option<&str>)] = &[
    (
        "/impossible/block",
        Some(
            "names a property that no output can have: no object that \
             `schemas/siblings.schema.json#/properties/impossible` allows has `block`",
        ),
    ),
    ("/optional/block", None),
    (
        "/referenced/block",
        Some(
            "names a property that no output can have: no object that \
             `schemas/siblings.schema.json#/properties/referenced` allows has `block`",
        ),
    ),
    (
        "/mentioned/block",
        Some(
            "names a property that no output can have: no object that \
             `schemas/siblings.schema.json#/properties/mentioned` allows has `block`",
        ),
    ),
    ("/nested/block", None),
    (
        "/unequal_counts/block",
        Some(
            "names a property that no output can have: no object that \
             `schemas/siblings.schema.json#/properties/unequal_counts` allows has `block`",
        ),
    ),
    (
        "/unsettled/block",
        Some(
            "uses a schema at \
             `schemas/siblings.schema.json#/properties/unsettled/properties/extra` for which \
             this check can neither build a value nor prove there is none",
        ),
    ),
    (
        "/noted_deep",
        Some(
            "names a block that requires `note`, whose schema allows no value, so no output can \
             hold the run",
        ),
    ),
    (
        "/listed_deep",
        Some("names a property that can't hold a block"),
    ),
    (
        "/short_cause",
        Some(
            "uses a schema at \
             `schemas/siblings.schema.json#/properties/short_cause/properties/cause` for which \
             this check can neither build a value nor prove there is none",
        ),
    ),
    ("/long_cause", None),
];

#[test]
fn validate_decides_whether_the_properties_beside_a_hold_can_have_a_value() {
    decides("siblings", SIBLINGS);
}

/// `const` and `enum` compare numbers by value, as JSON Schema does, also inside arrays and
/// objects: `runner validate` accepts each hold beside or in a block that lists `1.0` where
/// another keyword lists `1`, and boon, a JSON Schema evaluator, accepts an output with each.
#[test]
fn validate_compares_listed_numbers_by_value() {
    let scratch = Scratch::new("numbers");
    let path = scratch.0.join("schemas").join("siblings.schema.json");
    let mut schemas = Schemas::new();
    let index = Compiler::new()
        .compile(path.to_str().unwrap(), &mut schemas)
        .unwrap();
    let block = json!({ "cause": "c", "clears": "k" });
    let output = json!({
        "official_implementation": true,
        "counted": { "block": block, "count": 1 },
        "listed_counts": { "block": block, "count": [1, { "a": 2 }] },
        "listed_number": { "cause": "No outcome.", "clears": "An outcome.", "note": 1 },
    });
    if let Err(error) = schemas.validate(&output, index) {
        panic!("boon refuses {output}: {error}");
    }
    for hold in ["/counted/block", "/listed_counts/block", "/listed_number"] {
        let mut workflow = service_build();
        holds(&mut workflow, "siblings.schema.json", hold);
        let output = scratch.validate(&workflow);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{hold}: {error}");
    }
}

/// Holds beside or in schemas that compare numbers. `runner validate` accepts equal numbers
/// written as an integer and as a decimal, up to 2^53, and a number that no schema it reads
/// compares, also one in a definition that nothing references or under a keyword that JSON
/// Schema doesn't define. It refuses, with the number and where it is, an integer beyond 2^53, a
/// decimal that rounds when read, such as `9007199254740993.0` or `0.10000000000000001`, also
/// nested in a listed value, behind a reference, in a definition that an anchor reaches, in a
/// bound, in a property a condition compares, and in a listed block; a number smaller than 2^-53,
/// where dividing by a step underflows; and a step that isn't a whole number. Each refused schema
/// but the last allows no value as JSON Schema compares its numbers, and some value as a double
/// compares them.
const EXACT: &[(&str, Option<&str>)] = &[
    ("/one/block", None),
    ("/largest/block", None),
    ("/unread/block", None),
    ("/unused/block", None),
    ("/annotated/block", None),
    (
        "/beyond/block",
        Some(
            "uses the number `9007199254740993` at \
             `schemas/exact.schema.json#/properties/beyond/properties/count/const`, which this \
             check can't compare exactly",
        ),
    ),
    (
        "/rounded/block",
        Some(
            "uses the number `9007199254740993.0` at \
             `schemas/exact.schema.json#/properties/rounded/properties/count/enum/0`, which this \
             check can't compare exactly",
        ),
    ),
    (
        "/nested/block",
        Some(
            "uses the number `9007199254740993` at \
             `schemas/exact.schema.json#/properties/nested/properties/count/const/0/n`, which \
             this check can't compare exactly",
        ),
    ),
    (
        "/spelled/block",
        Some(
            "uses the number `0.10000000000000001` at \
             `schemas/exact.schema.json#/properties/spelled/properties/count/enum/0`, which this \
             check can't compare exactly",
        ),
    ),
    (
        "/bounded/block",
        Some(
            "uses the number `9007199254740993` at \
             `schemas/exact.schema.json#/properties/bounded/properties/count/const`, which this \
             check can't compare exactly",
        ),
    ),
    (
        "/tiny/block",
        Some(
            "uses the number `5e-324` at \
             `schemas/exact.schema.json#/properties/tiny/properties/count/maximum`, which this \
             check can't compare exactly",
        ),
    ),
    (
        "/referenced/block",
        Some(
            "uses the number `9007199254740993` at `schemas/exact.schema.json#/$defs/beyond/const`, \
             which this check can't compare exactly",
        ),
    ),
    (
        "/anchored/block",
        Some(
            "uses the number `9007199254740993` at \
             `schemas/anchored.schema.json#/$defs/beyond/const`, which this check can't compare \
             exactly",
        ),
    ),
    (
        "/compared/block",
        Some(
            "uses the number `9007199254740993` at \
             `schemas/exact.schema.json#/properties/compared/properties/kind/const`, which this \
             check can't compare exactly",
        ),
    ),
    (
        "/listed",
        Some(
            "uses the number `9007199254740993` at \
             `schemas/exact.schema.json#/properties/listed/const/n`, which this check can't \
             compare exactly",
        ),
    ),
    (
        "/stepped/block",
        Some(
            "uses the step `0.75` at \
             `schemas/exact.schema.json#/properties/stepped/properties/count/multipleOf`, which \
             isn't a whole number, so this check can't decide its multiples exactly",
        ),
    ),
    (
        "/decimal/block",
        Some(
            "uses the step `0.5` at \
             `schemas/exact.schema.json#/properties/decimal/properties/count/multipleOf`, which \
             isn't a whole number, so this check can't decide its multiples exactly",
        ),
    ),
];

#[test]
fn validate_compares_numbers_exactly_or_refuses_them() {
    decides("exact", EXACT);
}

/// Every keyword that JSON Schema 2020-12, or a draft before it, uses to constrain a value or to
/// decide where a reference leads.
const KEYWORDS: &[&str] = &[
    "$id",
    "$ref",
    "$dynamicRef",
    "$recursiveRef",
    "type",
    "const",
    "enum",
    "properties",
    "required",
    "additionalProperties",
    "patternProperties",
    "propertyNames",
    "unevaluatedProperties",
    "dependentSchemas",
    "dependentRequired",
    "dependencies",
    "maxProperties",
    "minProperties",
    "allOf",
    "anyOf",
    "oneOf",
    "not",
    "if",
    "then",
    "else",
    "prefixItems",
    "items",
    "additionalItems",
    "contains",
    "unevaluatedItems",
    "maxItems",
    "minItems",
    "uniqueItems",
    "maxContains",
    "minContains",
    "multipleOf",
    "maximum",
    "exclusiveMaximum",
    "minimum",
    "exclusiveMinimum",
    "maxLength",
    "minLength",
    "pattern",
    "format",
];

/// Where a hold meets a keyword: on the way to the block, in the block, in its `cause`, or in its
/// `input`, each with the keywords `runner validate` decides there. It refuses every other one
/// by name, and `additionalProperties` that is a schema rather than a boolean.
const PLACES: [(&str, &[&str]); 4] = [
    (
        "on the way",
        &[
            "type",
            "properties",
            "required",
            "additionalProperties",
            "allOf",
            "anyOf",
            "oneOf",
            "not",
            "if",
            "then",
            "else",
        ],
    ),
    (
        "in the block",
        &[
            "type",
            "properties",
            "required",
            "additionalProperties",
            "const",
            "enum",
            "$ref",
        ],
    ),
    (
        "in `cause`",
        &[
            "type",
            "const",
            "enum",
            "$ref",
            "pattern",
            "minLength",
            "maxLength",
            "format",
        ],
    ),
    ("in `input`", &["type", "const", "enum", "$ref"]),
];

/// A value of `keyword` at place `place` of `PLACES` that leaves the block `{"cause": "c",
/// "clears": "k"}` valid there, or `None` for `$ref`, which replaces the node.
fn keyword_sample(keyword: &str, place: usize) -> Option<Value> {
    let block = json!({ "cause": "c", "clears": "k" });
    Some(match keyword {
        "$ref" => return None,
        "$id" => json!("https://example.com/held"),
        "$dynamicRef" | "$recursiveRef" => json!("#"),
        "type" => [
            json!("object"),
            json!("object"),
            json!("string"),
            json!(["string", "null"]),
        ][place]
            .clone(),
        "const" => [json!({ "block": block }), block, json!("c"), Value::Null][place].clone(),
        "enum" => json!([keyword_sample("const", place)]),
        "properties" => [
            json!({ "block": held_block() }),
            held_block()["properties"].clone(),
        ]
        .get(place)
        .cloned()
        .unwrap_or_else(|| json!({})),
        "required" => [json!(["block"]), json!(["cause", "clears"])]
            .get(place)
            .cloned()
            .unwrap_or_else(|| json!([])),
        "additionalProperties" | "not" => json!(false),
        "patternProperties" | "dependentSchemas" | "dependentRequired" | "dependencies" => {
            json!({})
        }
        "allOf" | "anyOf" | "oneOf" | "prefixItems" => json!([true]),
        "pattern" => json!("^c$"),
        "format" => json!("regex"),
        "minProperties" | "minItems" | "minContains" | "minimum" | "exclusiveMinimum" => json!(0),
        "maxProperties" | "maxItems" | "maxContains" | "maxLength" | "minLength" | "multipleOf"
        | "maximum" | "exclusiveMaximum" => json!(1),
        _ => json!(true),
    })
}

/// The block that `keyword_schema` holds the run with, before it adds a keyword.
fn held_block() -> Value {
    json!({
        "type": "object",
        "required": ["cause", "clears"],
        "properties": {
            "cause": { "type": "string" },
            "clears": { "type": "string" },
            "input": { "type": ["string", "null"] },
        },
    })
}

/// An output schema whose property `p` holds a block, with `value` given to `keyword` at place
/// `place` of `PLACES`, or that node replaced by a `$ref` to a copy of it when `value` is `None`;
/// and where the keyword is.
fn keyword_schema(place: usize, keyword: &str, value: Option<Value>) -> (Value, String) {
    let parent = json!({ "type": "object", "properties": { "block": held_block() } });
    let mut defs = json!({ "parent": parent, "block": held_block() });
    defs["text"] = held_block()["properties"]["cause"].clone();
    defs["input"] = held_block()["properties"]["input"].clone();
    let mut held = if place == 0 { parent } else { held_block() };
    let (node, name, at) = match place {
        0 => (&mut held, "parent", "/properties/p".to_owned()),
        1 => (&mut held, "block", "/properties/p".to_owned()),
        _ => {
            let field = if place == 2 { "cause" } else { "input" };
            let name = if place == 2 { "text" } else { "input" };
            let at = format!("/properties/p/properties/{field}");
            (&mut held["properties"][field], name, at)
        }
    };
    match value {
        Some(value) => node[keyword] = value,
        None => *node = json!({ "$ref": format!("#/$defs/{name}") }),
    }
    let schema = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "properties": { "official_implementation": { "type": "boolean" }, "p": held },
        "$defs": defs,
    });
    (schema, at)
}

/// Each keyword a hold meets on the way to its block, in the block, in its `cause`, and in its
/// `input`: `runner validate` either decides it, accepting a hold that boon, a JSON Schema
/// evaluator, accepts an output for, or refuses it by name and place under Support only proven
/// behavior; `$id` and a draft other than 2020-12 refuse the whole file.
#[test]
fn validate_decides_or_refuses_by_name_each_keyword_a_hold_meets() {
    let scratch = Scratch::new("keywords");
    let mut wrong = Vec::new();
    let mut files = 0;
    for (place, (named_place, decided)) in PLACES.iter().enumerate() {
        let samples = KEYWORDS
            .iter()
            .map(|keyword| (*keyword, keyword_sample(keyword, place)));
        let opened = ("additionalProperties", Some(json!({})));
        for (keyword, value) in samples.chain(std::iter::once(opened)) {
            let schema_valued = keyword == "additionalProperties" && value != Some(json!(false));
            let (schema, at) = keyword_schema(place, keyword, value);
            let file = format!("keyword-{files}.schema.json");
            files += 1;
            let path = scratch.0.join("schemas").join(&file);
            fs::write(&path, schema.to_string()).unwrap();
            let hold = if place == 0 { "/p/block" } else { "/p" };
            let mut workflow = service_build();
            holds(&mut workflow, &file, hold);
            let output = scratch.validate(&workflow);
            let error = String::from_utf8_lossy(&output.stderr);
            let shown = if schema_valued { " as a schema" } else { "" };
            let label = format!("`{keyword}`{shown} {named_place}");
            if decided.contains(&keyword) && !schema_valued {
                let mut schemas = Schemas::new();
                let compiled = evaluator()
                    .compile(
                        &format!("{}#/properties/p", path.to_str().unwrap()),
                        &mut schemas,
                    )
                    .unwrap();
                let block = json!({ "cause": "c", "clears": "k" });
                let output_value = if place == 0 {
                    json!({ "block": block })
                } else {
                    block
                };
                if !output.status.success() {
                    wrong.push(format!("{label}: refused: {error}"));
                } else if schemas.validate(&output_value, compiled).is_err() {
                    wrong.push(format!(
                        "{label}: accepted, but boon refuses {output_value}"
                    ));
                }
                continue;
            }
            let named = if keyword == "$id" {
                format!(
                    "uses a schema file, `schemas/{file}`, that follows a draft other than JSON \
                     Schema 2020-12 or gives a node an `$id`"
                )
            } else {
                format!("uses `{keyword}` at `schemas/{file}#{at}`")
            };
            let expected = format!("step `select-scope`: branch hold `{hold}` {named}");
            if output.status.success()
                || !error.contains(&expected)
                || !error.contains("Support only proven behavior")
            {
                wrong.push(format!("{label}: {}: {error}", output.status));
            }
        }
    }
    let (mut schema, _) = keyword_schema(0, "type", keyword_sample("type", 0));
    schema["$schema"] = "http://json-schema.org/draft-07/schema#".into();
    fs::write(
        scratch.0.join("schemas").join("draft.schema.json"),
        schema.to_string(),
    )
    .unwrap();
    let mut workflow = service_build();
    holds(&mut workflow, "draft.schema.json", "/p/block");
    let output = scratch.validate(&workflow);
    let error = String::from_utf8_lossy(&output.stderr);
    let expected = "step `select-scope`: branch hold `/p/block` uses a schema file, \
                    `schemas/draft.schema.json`, that follows a draft other than JSON Schema \
                    2020-12";
    if output.status.success() || !error.contains(expected) {
        wrong.push(format!("draft-07: {}: {error}", output.status));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Checks each hold in `cases` on the parents of `tests/fixtures/schemas/{name}.schema.json`: a
/// hold with a finding is rejected with it, and the reason and the principle follow exactly the
/// findings outside the subset the check reads; a hold without one is accepted.
fn decides(name: &str, cases: &[(&str, Option<&str>)]) {
    let scratch = Scratch::new(name);
    let file = format!("{name}.schema.json");
    let mut wrong = Vec::new();
    for (hold, finding) in cases {
        let mut workflow = service_build();
        holds(&mut workflow, &file, hold);
        let output = scratch.validate(&workflow);
        let error = String::from_utf8_lossy(&output.stderr);
        let Some(finding) = finding else {
            if !output.status.success() {
                wrong.push(format!("{hold}: refused: {error}"));
            }
            continue;
        };
        let expected = format!("step `select-scope`: branch hold `{hold}` {finding}");
        let reason = "; this check reads only `type`, `properties`, `required`";
        let principle = "Support only proven behavior";
        let outside = finding.starts_with("uses");
        if output.status.success()
            || !error.contains(&expected)
            || error.contains(reason) != outside
            || error.contains(principle) != outside
        {
            wrong.push(format!("{hold}: {}: {error}", output.status));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The conditions that the generated parents of a hold combine, each with a label: booleans, the
/// block's presence, `flag`'s presence, and values of `flag` and `kind`.
fn condition_atoms() -> Vec<(&'static str, Value)> {
    vec![
        ("true", json!(true)),
        ("false", json!(false)),
        ("block", json!({ "required": ["block"] })),
        ("no block", json!({ "not": { "required": ["block"] } })),
        ("flag", json!({ "required": ["flag"] })),
        (
            "flag true",
            json!({ "properties": { "flag": { "const": true } } }),
        ),
        (
            "kind a",
            json!({ "properties": { "kind": { "enum": ["a"] } } }),
        ),
    ]
}

/// Every parent of a block that applies one condition keyword to one, two, or three atoms, with
/// `flag` optional or required, and `kind` declared or left out of closed properties.
fn generated_parents() -> Vec<(String, Value)> {
    let atoms = condition_atoms();
    let mut conditions = Vec::new();
    for (x, a) in &atoms {
        conditions.push((format!("not {x}"), json!({ "not": a })));
        for (y, b) in &atoms {
            conditions.push((format!("allOf [{x}, {y}]"), json!({ "allOf": [a, b] })));
            conditions.push((format!("anyOf [{x}, {y}]"), json!({ "anyOf": [a, b] })));
            conditions.push((format!("oneOf [{x}, {y}]"), json!({ "oneOf": [a, b] })));
            conditions.push((format!("if {x} then {y}"), json!({ "if": a, "then": b })));
            conditions.push((format!("if {x} else {y}"), json!({ "if": a, "else": b })));
            for (z, c) in &atoms {
                let condition = json!({ "if": a, "then": b, "else": c });
                conditions.push((format!("if {x} then {y} else {z}"), condition));
            }
        }
    }
    let mut parents = Vec::new();
    for (label, condition) in conditions {
        for required in [false, true] {
            for closed in [false, true] {
                let mut parent = condition.clone();
                parent["type"] = "object".into();
                parent["properties"] = json!({
                    "block": { "$ref": "#/$defs/block" },
                    "flag": { "type": "boolean" },
                });
                if closed {
                    parent["additionalProperties"] = false.into();
                } else {
                    parent["properties"]["kind"] = json!({ "type": "string" });
                }
                if required {
                    parent["required"] = json!(["flag"]);
                }
                let label = format!("{label}, flag required {required}, closed {closed}");
                parents.push((label, parent));
            }
        }
    }
    parents
}

/// Objects with the block to try against each generated parent: `flag` absent, true, or false,
/// `kind` absent, the value a condition tests, or another, and `detail` absent or each value of
/// `sibling_values`. A generated parent tests only presence and these values, and each sibling
/// schema that allows a value allows one of these, so these objects stand for every object with
/// the block.
fn parent_candidates() -> Vec<Value> {
    let mut candidates = Vec::new();
    for flag in [None, Some(json!(true)), Some(json!(false))] {
        for kind in [None, Some(json!("a")), Some(json!("b"))] {
            for detail in sibling_values() {
                let mut candidate = json!({ "block": { "cause": "c", "clears": "k" } });
                if let Some(flag) = &flag {
                    candidate["flag"] = flag.clone();
                }
                if let Some(kind) = &kind {
                    candidate["kind"] = kind.clone();
                }
                if let Some(detail) = detail {
                    candidate["detail"] = detail;
                }
                candidates.push(candidate);
            }
        }
    }
    candidates
}

/// Schemas for a property beside a hold's block, each with a label: schemas that allow a value
/// and schemas that allow none, through `false`, nesting, references, arrays, numbers equal or
/// unequal by value, numeric bounds, lengths, and applicators. The check refuses the ones in
/// `REFUSED_SIBLINGS`, which it can neither satisfy nor prove empty.
fn sibling_schemas() -> Vec<(&'static str, Value)> {
    vec![
        ("false", json!(false)),
        ("true", json!(true)),
        ("empty", json!({})),
        (
            "object requiring false",
            json!({ "type": "object", "required": ["x"], "properties": { "x": false } }),
        ),
        (
            "object requiring a long string",
            json!({
                "type": "object",
                "required": ["x"],
                "properties": { "x": { "type": "string", "minLength": 2 } },
            }),
        ),
        (
            "closed object requiring an undeclared property",
            json!({ "type": "object", "required": ["x"], "additionalProperties": false }),
        ),
        (
            "array of false",
            json!({ "type": "array", "minItems": 1, "items": false }),
        ),
        (
            "array of strings",
            json!({ "type": "array", "minItems": 1, "items": { "type": "string" } }),
        ),
        (
            "two unique of 1 and 1.0",
            json!({
                "type": "array",
                "minItems": 2,
                "uniqueItems": true,
                "items": { "enum": [1, 1.0] },
            }),
        ),
        ("reference to none", json!({ "$ref": "#/$defs/never" })),
        ("reference to text", json!({ "$ref": "#/$defs/text" })),
        ("1.0 listed as 1", json!({ "const": 1.0, "enum": [1] })),
        (
            "nested numbers equal",
            json!({ "const": [1.0, { "a": 2.0 }], "enum": [[1, { "a": 2 }]] }),
        ),
        (
            "nested numbers unequal",
            json!({ "const": [1.5], "enum": [[1]] }),
        ),
        ("integer 2.0", json!({ "type": "integer", "const": 2.0 })),
        ("integer 1.5", json!({ "type": "integer", "enum": [1.5] })),
        (
            "pattern and its negation",
            json!({ "type": "string", "pattern": "^a$", "not": { "pattern": "a" } }),
        ),
        (
            "false or null",
            json!({ "anyOf": [false, { "type": "null" }] }),
        ),
        (
            "number from 0.25 to 0.75",
            json!({ "type": "number", "minimum": 0.25, "maximum": 0.75 }),
        ),
        (
            "integer from 0.25 to 0.75",
            json!({ "type": "integer", "minimum": 0.25, "maximum": 0.75 }),
        ),
        (
            "length 2 to 1",
            json!({ "type": "string", "minLength": 2, "maxLength": 1 }),
        ),
        (
            "one of two strings",
            json!({ "oneOf": [{ "type": "string" }, { "type": "string" }] }),
        ),
        (
            "all of string and number",
            json!({ "allOf": [{ "type": "string" }, { "type": "number" }] }),
        ),
        ("not anything", json!({ "not": {} })),
        ("date", json!({ "type": "string", "format": "date" })),
    ]
}

/// The sibling schemas the check refuses: no value satisfies any of them, but proving it takes
/// more than the check decides.
const REFUSED_SIBLINGS: &[&str] = &[
    "two unique of 1 and 1.0",
    "pattern and its negation",
    "one of two strings",
];

/// The values a sibling may take in a candidate, `None` for none: for each schema of
/// `sibling_schemas` that allows a value, one it allows.
fn sibling_values() -> Vec<Option<Value>> {
    let values = [
        json!("x"),
        json!({ "x": "ab" }),
        json!(["x"]),
        json!(1),
        json!([1, { "a": 2 }]),
        json!(2),
        json!(null),
        json!(0.5),
        json!("2000-01-01"),
    ];
    std::iter::once(None)
        .chain(values.into_iter().map(Some))
        .collect()
}

/// The `$defs` that the generated schemas reference: a schema that allows no value and one that
/// allows any string.
fn sibling_defs() -> Value {
    json!({
        "never": {
            "type": "object",
            "required": ["text"],
            "properties": { "text": { "type": "string", "minLength": 2, "maxLength": 1 } },
        },
        "text": { "type": "string" },
    })
}

/// Parents of a block beside a property `detail` with each sibling schema, which the parent
/// requires, requires with its properties closed, or requires through `anyOf` whenever it has
/// the block.
fn sibling_parents() -> Vec<(String, Value)> {
    let mut parents = Vec::new();
    for (label, detail) in sibling_schemas() {
        let properties = json!({ "block": { "$ref": "#/$defs/block" }, "detail": detail });
        let required =
            json!({ "type": "object", "required": ["detail"], "properties": properties });
        let mut closed = required.clone();
        closed["additionalProperties"] = false.into();
        let named = json!({
            "type": "object",
            "properties": properties,
            "anyOf": [{ "required": ["detail"] }, { "not": { "required": ["block"] } }],
        });
        for (shape, parent) in [
            ("required", required),
            ("required, closed", closed),
            ("named by anyOf", named),
        ] {
            parents.push((format!("detail {label}, {shape}"), parent));
        }
    }
    parents
}

/// How a differential test's holds came out: accepted or rejected as boon decides, refused as
/// outside the subset the check reads, or decided against boon.
#[derive(Default)]
struct Tally {
    accepted: usize,
    rejected: usize,
    refused: Vec<String>,
    mismatches: Vec<String>,
}

impl Tally {
    /// Counts one hold, `label`, given the finding `runner validate` reports for it, if any, and
    /// whether some output the schema allows holds the run.
    fn count(&mut self, label: &str, finding: Option<&str>, satisfiable: bool) {
        match finding {
            Some(line) if line.contains(" uses ") => {
                self.refused
                    .push(format!("{label}: satisfiable {satisfiable}: {line}"));
            }
            None if satisfiable => self.accepted += 1,
            Some(_) if !satisfiable => self.rejected += 1,
            _ => {
                let verdict = finding.unwrap_or("accepted");
                self.mismatches
                    .push(format!("{label}: satisfiable {satisfiable}, {verdict}"));
            }
        }
    }

    /// Reports the counts and fails on any mismatch, or any refusal other than of a schema in
    /// `REFUSED_SIBLINGS` that no value satisfies.
    #[expect(
        clippy::print_stderr,
        reason = "the counts are the differential's evidence, shown when the test runs with --nocapture"
    )]
    fn check(self, what: &str) {
        let unexpected: Vec<&String> = self
            .refused
            .iter()
            .filter(|line| {
                !line.contains("satisfiable false")
                    || !REFUSED_SIBLINGS
                        .iter()
                        .any(|label| line.contains(&format!(" {label},")))
            })
            .collect();
        let total = self.accepted + self.rejected + self.refused.len() + self.mismatches.len();
        let summary = format!(
            "{what}: {total} holds, {} accepted, {} rejected, {} refused, {} mismatched",
            self.accepted,
            self.rejected,
            self.refused.len(),
            self.mismatches.len()
        );
        eprintln!("{summary}");
        assert!(
            self.mismatches.is_empty() && unexpected.is_empty(),
            "{summary}\nmismatched:\n{}\nrefused unexpectedly:\n{}",
            self.mismatches.join("\n"),
            unexpected
                .iter()
                .map(|line| line.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}

/// A JSON Schema evaluator that asserts `format`, as the prompts check does when it validates a
/// step's output.
fn evaluator() -> Compiler {
    let mut compiler = Compiler::new();
    compiler.enable_format_assertions();
    compiler
}

/// `runner validate` accepts a hold under a parent with conditions exactly when some object the
/// parent allows has the block, for every combination of `not`, `allOf`, `anyOf`, `oneOf`, and
/// `if`, `then`, and `else` over the generated atoms, and for each sibling schema beside the
/// block. boon, a JSON Schema evaluator, decides which candidate objects each parent allows.
#[test]
fn validate_accepts_a_hold_exactly_when_its_parent_allows_the_block() {
    let scratch = Scratch::new("parents");
    let candidates = parent_candidates();
    let mut parents = generated_parents();
    parents.extend(sibling_parents());
    let mut tally = Tally::default();
    for (chunk, part) in parents.chunks(HOLDS_PER_RUN).enumerate() {
        let file = format!("parents-{chunk}.schema.json");
        let mut properties = Map::new();
        properties.insert(
            "official_implementation".into(),
            json!({ "type": "boolean" }),
        );
        for (index, (_, parent)) in part.iter().enumerate() {
            properties.insert(format!("p{index}"), parent.clone());
        }
        let schema = json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object",
            "properties": properties,
            "$defs": {
                "block": {
                    "type": "object",
                    "required": ["cause", "clears"],
                    "properties": { "cause": { "type": "string" }, "clears": { "type": "string" } },
                },
                "never": sibling_defs()["never"],
                "text": sibling_defs()["text"],
            },
        });
        let path = scratch.0.join("schemas").join(&file);
        fs::write(&path, schema.to_string()).unwrap();
        let mut workflow = service_build();
        let select = step(&mut workflow, "select-scope");
        select["output_schema"] = format!("schemas/{file}").into();
        for index in 0..part.len() {
            let hold = format!("/p{index}/block");
            let branch =
                json!({ "when": "/official_implementation", "to": "blocked", "hold": hold });
            push(&mut select["transitions"]["branches"], branch);
        }
        let output = scratch.validate(&workflow);
        let error = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.success(), error.is_empty(), "{error}");
        let mut compiler = evaluator();
        let mut schemas = Schemas::new();
        let path = path.to_str().unwrap();
        for (index, (label, _)) in part.iter().enumerate() {
            let finding = error
                .lines()
                .find(|line| line.contains(&format!("branch hold `/p{index}/block` ")));
            let parent = compiler
                .compile(&format!("{path}#/properties/p{index}"), &mut schemas)
                .unwrap();
            let satisfiable = candidates
                .iter()
                .any(|candidate| schemas.validate(candidate, parent).is_ok());
            tally.count(label, finding, satisfiable);
        }
    }
    tally.check("parents");
}

/// The block properties that the generated hold blocks combine, each with a label and its schema,
/// or `None` where the block doesn't declare it. `versions` is a workflow input that
/// `select-scope` reads, unless the test empties its inputs, and `target-base` is one it never
/// reads.
fn block_fields() -> [Vec<(&'static str, Option<Value>)>; 4] {
    [
        vec![
            ("-", None),
            ("string", Some(json!({ "type": "string" }))),
            ("const 0", Some(json!({ "const": 0 }))),
            (
                "length 2 to 1",
                Some(json!({ "type": "string", "minLength": 2, "maxLength": 1 })),
            ),
            (
                "length 1 to 1",
                Some(json!({ "type": "string", "minLength": 1, "maxLength": 1 })),
            ),
        ],
        vec![("-", None), ("string", Some(json!({ "type": "string" })))],
        vec![
            ("-", None),
            ("false", Some(json!(false))),
            ("string", Some(json!({ "type": "string" }))),
            (
                "string, nullable",
                Some(json!({ "type": "string", "nullable": true })),
            ),
            ("null", Some(json!({ "type": "null" }))),
            (
                "string or null",
                Some(json!({ "type": ["string", "null"] })),
            ),
            ("const read", Some(json!({ "const": "versions" }))),
            ("const unread", Some(json!({ "const": "target-base" }))),
            (
                "enum null, unread",
                Some(json!({ "enum": [null, "target-base"] })),
            ),
            (
                "string, enum null, read",
                Some(json!({ "type": "string", "enum": [null, "versions"] })),
            ),
            (
                "string, enum null, unread",
                Some(json!({ "type": "string", "enum": [null, "target-base"] })),
            ),
            ("integer", Some(json!({ "type": "integer" }))),
        ],
        vec![("-", None), ("string", Some(json!({ "type": "string" })))],
    ]
}

/// The `const` or `enum` a generated block lists its values in, with a label, or `None`.
fn block_listings() -> Vec<(&'static str, Option<(&'static str, Value)>)> {
    let block = |extra: Value| {
        let mut block = json!({ "cause": "No outcome.", "clears": "An outcome." });
        block
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        block
    };
    vec![
        ("-", None),
        (
            "const with read input",
            Some(("const", block(json!({ "input": "versions" })))),
        ),
        ("const without input", Some(("const", block(json!({}))))),
        (
            "enum of null input with note, unread input",
            Some((
                "enum",
                json!([
                    block(json!({ "input": null, "note": "n" })),
                    block(json!({ "input": "target-base" })),
                ]),
            )),
        ),
    ]
}

/// Whether the runner holds the run with `block` and its input resumes it: `cause` and `clears`
/// are strings, and `input` is absent, null, or a workflow input in `resumable`.
fn holds_the_run(block: &Value, resumable: &[&str]) -> bool {
    let Some(object) = block.as_object() else {
        return false;
    };
    let text = |field: &str| matches!(object.get(field), Some(Value::String(_)));
    let resumes = match object.get("input") {
        None | Some(Value::Null) => true,
        Some(Value::String(name)) => resumable.contains(&name.as_str()),
        Some(_) => false,
    };
    text("cause") && text("clears") && resumes
}

/// Blocks to try against each generated schema: every listed block, and blocks with one string
/// for `cause` and `clears`, every kind of `input`, and a `note` or none. A generated schema
/// constrains each field by kind and listed values alone, so one value of each kind and each
/// listed value stand for all the blocks it allows.
fn candidate_blocks() -> Vec<Value> {
    let mut blocks: Vec<Value> = Vec::new();
    for (_, listing) in block_listings() {
        match listing {
            Some(("const", block)) => blocks.push(block),
            Some((_, Value::Array(listed))) => blocks.extend(listed),
            _ => {}
        }
    }
    let inputs = [
        None,
        Some(Value::Null),
        Some(json!("versions")),
        Some(json!("target-base")),
    ];
    for input in inputs {
        for note in [None, Some(json!("n"))] {
            let mut block = json!({ "cause": "c", "clears": "k" });
            if let Some(input) = &input {
                block["input"] = input.clone();
            }
            if let Some(note) = note {
                block["note"] = note;
            }
            blocks.push(block);
        }
    }
    blocks
}

/// Every combination of closed properties, required names, field schemas, and listed blocks that
/// the generated blocks cover, each schema with a label that names its parts.
fn generated_blocks() -> Vec<(String, Value)> {
    let names = ["cause", "clears", "input", "note"];
    let mut blocks = vec![(String::new(), json!({ "type": "object", "properties": {} }))];
    for (name, choices) in names.into_iter().zip(block_fields()) {
        let mut grown = Vec::new();
        for (label, block) in &blocks {
            for (choice, schema) in &choices {
                let mut block = block.clone();
                if let Some(schema) = schema {
                    block["properties"][name] = schema.clone();
                }
                grown.push((format!("{label}{name} {choice}, "), block));
            }
        }
        blocks = grown;
    }
    let mut generated = Vec::new();
    for (label, block) in blocks {
        for mask in 0..16_u8 {
            let required: Vec<&str> = (0..4)
                .filter(|bit| mask & (1 << bit) != 0)
                .map(|bit| names[bit])
                .collect();
            for closed in [false, true] {
                for (listing, listed) in block_listings() {
                    // The check refuses a length beside a listed block, which it doesn't measure.
                    if listed.is_some() && label.starts_with("cause length") {
                        continue;
                    }
                    let mut block = block.clone();
                    block["required"] = json!(required);
                    if closed {
                        block["additionalProperties"] = false.into();
                    }
                    if let Some((keyword, value)) = listed {
                        block[keyword] = value;
                    }
                    let label =
                        format!("{label}required {required:?}, closed {closed}, listed {listing}");
                    generated.push((label, block));
                }
            }
        }
    }
    generated
}

/// The holds each workflow in the differential test carries. The validator copies the output
/// schema for each hold it checks, so one schema with thousands of holds runs for minutes.
const HOLDS_PER_RUN: usize = 32;

/// `runner validate` accepts a hold exactly when some block that the output schema allows holds
/// the run and resumes it, for every combination of closed properties, required names, field
/// schemas, listed blocks, and workflow inputs read that the generated blocks cover, and for each
/// sibling schema as a `note` beside `cause` and `clears`. boon, a JSON Schema evaluator, decides
/// which candidate blocks each schema allows.
#[test]
fn validate_accepts_a_hold_exactly_when_some_block_can_hold_the_run() {
    let scratch = Scratch::new("satisfiable");
    let suites = [
        (generated_blocks(), candidate_blocks()),
        (sibling_blocks(), sibling_block_candidates()),
    ];
    let mut tally = Tally::default();
    for (suite, (blocks, candidates)) in suites.iter().enumerate() {
        for read in [true, false] {
            let resumable: &[&str] = if read { &["versions"] } else { &[] };
            for (chunk, part) in blocks.chunks(HOLDS_PER_RUN).enumerate() {
                let file = format!("blocks-{suite}-{read}-{chunk}.schema.json");
                let mut properties = Map::new();
                properties.insert(
                    "official_implementation".into(),
                    json!({ "type": "boolean" }),
                );
                for (index, (_, block)) in part.iter().enumerate() {
                    properties.insert(format!("p{index}"), block.clone());
                }
                let schema = json!({
                    "$schema": "https://json-schema.org/draft/2020-12/schema",
                    "type": "object",
                    "properties": properties,
                    "$defs": sibling_defs(),
                });
                let path = scratch.0.join("schemas").join(&file);
                fs::write(&path, schema.to_string()).unwrap();
                let mut workflow = service_build();
                let select = step(&mut workflow, "select-scope");
                select["output_schema"] = format!("schemas/{file}").into();
                if !read {
                    select["inputs"] = json!([]);
                }
                for index in 0..part.len() {
                    let hold = format!("/p{index}");
                    let branch = json!({
                        "when": "/official_implementation",
                        "to": "blocked",
                        "hold": hold,
                    });
                    push(&mut select["transitions"]["branches"], branch);
                }
                let output = scratch.validate(&workflow);
                let error = String::from_utf8(output.stderr).unwrap();
                assert_eq!(output.status.success(), error.is_empty(), "{error}");
                let mut compiler = evaluator();
                let mut schemas = Schemas::new();
                let path = path.to_str().unwrap();
                for (index, (label, _)) in part.iter().enumerate() {
                    let finding = error
                        .lines()
                        .find(|line| line.contains(&format!("branch hold `/p{index}` ")));
                    let held = compiler
                        .compile(&format!("{path}#/properties/p{index}"), &mut schemas)
                        .unwrap();
                    let satisfiable = candidates.iter().any(|block| {
                        holds_the_run(block, resumable) && schemas.validate(block, held).is_ok()
                    });
                    let reads = if read { "versions" } else { "nothing" };
                    tally.count(
                        &format!("{label}, step reads {reads}"),
                        finding,
                        satisfiable,
                    );
                }
            }
        }
    }
    tally.check("blocks");
}

/// The values a generated sibling block lists for its `note`: numbers written as fractions where
/// the sibling schemas write integers, nested and not, and values of other kinds.
fn listed_notes() -> [Value; 4] {
    [
        json!(1.0),
        json!([1.0, { "a": 2.0 }]),
        json!({ "x": "ab" }),
        json!("x"),
    ]
}

/// Blocks with string `cause` and `clears` and a `note` of each sibling schema, required or
/// not, and listing no block or one block with each of `listed_notes`.
fn sibling_blocks() -> Vec<(String, Value)> {
    let mut blocks = Vec::new();
    for (label, note) in sibling_schemas() {
        for required in [false, true] {
            let listings = std::iter::once(None).chain(listed_notes().into_iter().map(Some));
            for listed in listings {
                let mut block = json!({
                    "type": "object",
                    "required": ["cause", "clears"],
                    "properties": {
                        "cause": { "type": "string" },
                        "clears": { "type": "string" },
                        "note": note,
                    },
                });
                if required {
                    push(&mut block["required"], json!("note"));
                }
                let listing = match listed {
                    Some(value) => {
                        let listed = json!({ "cause": "c", "clears": "k", "note": value });
                        let shown = listed["note"].to_string();
                        block["const"] = listed;
                        shown
                    }
                    None => "-".into(),
                };
                let label = format!("note {label}, required {required}, listed {listing}");
                blocks.push((label, block));
            }
        }
    }
    blocks
}

/// Blocks to try against each sibling block: with `note` absent, each of `sibling_values`, and
/// each of `listed_notes`. A sibling block constrains only `note` beyond the kinds of `cause`
/// and `clears`, and each note schema that allows a value allows one of these.
fn sibling_block_candidates() -> Vec<Value> {
    let notes = sibling_values()
        .into_iter()
        .chain(listed_notes().into_iter().map(Some));
    notes
        .map(|note| {
            let mut block = json!({ "cause": "c", "clears": "k" });
            if let Some(note) = note {
                block["note"] = note;
            }
            block
        })
        .collect()
}

/// On Windows, `C:x` resolves against drive C's current directory, not the workflow.
#[cfg(windows)]
#[test]
fn validate_rejects_drive_relative_output_schema() {
    let scratch = Scratch::new("drive-relative");
    let mut workflow = service_build();
    step(&mut workflow, "build-the-fake")["output_schema"] = "C:schemas/result.schema.json".into();
    let error = rejected(&scratch.validate(&workflow));
    assert!(
        error.contains(
            "output schema `C:schemas/result.schema.json` must be relative to the workflow"
        ),
        "{error}"
    );
}

/// A hold follows a `$ref` to another file only when the reference's file part is a plain
/// relative path, `/`-separated names of letters, digits, `.`, `_`, and `-`, and that file,
/// with its links resolved, is in the folder that holds the workflow's folder; the validator
/// refuses any other reference before it reads the file. Each refused name is a file the
/// validator could read where the platform allows the name, so only the confinement refuses it.
#[test]
fn validate_reads_schemas_only_inside_the_folder_that_holds_the_workflow() {
    let scratch = Scratch::new("confined");
    let schemas = scratch.0.join("schemas");
    let scope = scratch.0.parent().unwrap();
    let block = json!({ "$defs": { "block": {
        "type": "object",
        "required": ["cause", "clears"],
        "properties": { "cause": { "type": "string" }, "clears": { "type": "string" } }
    } } })
    .to_string();
    let beyond = scope.parent().unwrap().join(format!(
        "outside-confined-{}.schema.json",
        std::process::id()
    ));
    fs::write(&beyond, &block).unwrap();
    fs::write(scratch.0.join("outside.schema.json"), &block).unwrap();
    fs::write(scope.join("outside.schema.json"), &block).unwrap();
    fs::write(schemas.join("beside.schema.json"), &block).unwrap();
    fs::create_dir(schemas.join("nested")).unwrap();
    let accepted = [
        "beside.schema.json",
        "./beside.schema.json",
        "nested/../beside.schema.json",
        "../outside.schema.json",
        "../../outside.schema.json",
    ];
    let escaped = format!(
        "../../../outside-confined-{}.schema.json",
        std::process::id()
    );
    // A link beside the output schema to a file outside the scope, where links exist.
    let linked = cfg!(unix).then_some("link.schema.json");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&beyond, schemas.join("link.schema.json")).unwrap();
    let outside = std::iter::once(escaped.as_str()).chain(linked);
    let unplain = [
        beyond.to_str().unwrap(),
        "C:outside.schema.json",
        r"..\outside.schema.json",
        r"\\server\share\outside.schema.json",
        r"\\?\C:\outside.schema.json",
    ];
    #[cfg(unix)]
    for name in &unplain[1..] {
        fs::write(schemas.join(name), &block).unwrap();
    }
    let fields = fs::read_to_string(schemas.join("block-fields.schema.json")).unwrap();
    let hold = |file: &str| {
        let mut schema: Value = serde_json::from_str(&fields).unwrap();
        let reference = format!("{file}#/$defs/block");
        schema["properties"]["referenced"] = json!({ "$ref": reference });
        fs::write(schemas.join("references.schema.json"), schema.to_string()).unwrap();
        let mut workflow = service_build();
        holds(&mut workflow, "references.schema.json", "/referenced");
        (reference, scratch.validate(&workflow))
    };
    for file in accepted {
        let (_, output) = hold(file);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{file}: {error}");
    }
    let refusals = outside
        .map(|file| {
            (
                file,
                "to a file outside the folder that holds the workflow's folder",
            )
        })
        .chain(
            unplain
                .into_iter()
                .map(|file| (file, "whose file part isn't a plain relative path")),
        );
    for (file, why) in refusals {
        let (reference, output) = hold(file);
        let error = rejected(&output);
        let expected = format!(
            "step `select-scope`: branch hold `/referenced` names a schema reference, \
             `{reference}` at `schemas/references.schema.json#/properties/referenced`, {why}"
        );
        assert!(error.contains(&expected), "{file}: {error}");
    }
    fs::remove_file(beyond).unwrap();
}

/// An output schema whose file, its links resolved, is outside the workflow's directory is
/// refused, though the file it links to is a schema the validator could read.
#[cfg(unix)]
#[test]
fn validate_refuses_an_output_schema_linked_outside_the_workflow() {
    let scratch = Scratch::new("linked-output");
    let elsewhere = Scratch::new("linked-output-elsewhere");
    let target = elsewhere.0.join("schemas").join("result.schema.json");
    let linked = scratch.0.join("schemas").join("linked.schema.json");
    std::os::unix::fs::symlink(target, linked).unwrap();
    let mut workflow = service_build();
    step(&mut workflow, "build-the-fake")["output_schema"] = "schemas/linked.schema.json".into();
    let error = rejected(&scratch.validate(&workflow));
    assert!(
        error.contains(
            "output schema `schemas/linked.schema.json` must stay inside the workflow's directory"
        ),
        "{error}"
    );
}

const SCHEMA: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/schema/workflow.schema.json"
);

fn schema_accepts(workflow: &Value) -> bool {
    let mut schemas = Schemas::new();
    let schema = Compiler::new()
        .compile(SCHEMA, &mut schemas)
        .expect("compile the workflow schema");
    schemas.validate(workflow, schema).is_ok()
}

/// The schema accepts every copy the validator accepts and rejects every copy the validator
/// rejects, except the ones listed in `CHECKER_ONLY`.
#[test]
fn schema_and_checker_agree_on_fixtures() {
    for (name, edit) in VALID {
        let mut workflow = service_build();
        edit(&mut workflow);
        assert!(schema_accepts(&workflow), "{name}");
    }
    for &name in CHECKER_ONLY {
        assert!(CASES.iter().any(|case| case.0 == name), "{name}");
    }
    for (name, _, edit) in CASES {
        let mut workflow = service_build();
        edit(&mut workflow);
        assert_eq!(
            schema_accepts(&workflow),
            CHECKER_ONLY.contains(name),
            "{name}: schema accepts"
        );
    }
}
