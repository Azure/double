//! The branch policy configurations that the Azure DevOps listener refuses, on a create and on an
//! update. Each refusal names what is wrong, and leaves the project's configurations as they were.

use serde_json::{Value, json};

use crate::devops_agents::{Organization, PAT};
use crate::devops_pipelines::project;
use crate::support::instance::Answer;

const MINIMUM_REVIEWERS: &str = "fa4e907d-c16b-4a4c-9dfa-4906e5d171dd";
const STATUS: &str = "cbdc66da-9728-4af8-aada-9a5a32e4a226";

/// A project with one stored configuration, of the policy type that a test changes.
struct Policies {
    organization: Organization,
    /// The path of the project's configurations, below the organization.
    path: String,
    /// The body that created the stored configuration.
    valid: Value,
    id: u64,
}

impl Policies {
    fn start(valid: Value) -> Self {
        let organization = Organization::start();
        let project = project(&organization);
        let mut policies = Self {
            path: format!("{project}/_apis/policy/configurations"),
            organization,
            valid,
            id: 0,
        };
        let created = policies.send("POST", "", &policies.valid);
        assert_eq!(created.status, 200, "{}", created.text());
        policies.id = created.json()["id"].as_u64().expect("an ID");
        policies
    }

    fn send(&self, method: &str, path: &str, body: &Value) -> Answer {
        let path = format!("{}{path}?api-version=7.1", self.path);
        self.organization
            .call(method, &path, PAT, body.to_string().as_bytes())
    }

    fn list(&self) -> Value {
        let path = format!("{}?api-version=7.1", self.path);
        let answer = self.organization.call("GET", &path, PAT, b"");
        assert_eq!(answer.status, 200, "{}", answer.text());
        answer.json()
    }

    /// The valid body with the value at `pointer` replaced, or added to its object.
    fn with(&self, pointer: &str, value: &Value) -> Value {
        let mut body = self.valid.clone();
        let (parent, name) = pointer.rsplit_once('/').expect("a JSON pointer");
        let parent = body.pointer_mut(parent).expect("the parent exists");
        if let Some(items) = parent.as_array_mut() {
            items[name.parse::<usize>().expect("an index")] = value.clone();
        } else {
            parent[name] = value.clone();
        }
        body
    }

    /// Creates a configuration from `body`, and replaces the stored one with it. Both are
    /// refused in the same way, and neither changes a configuration.
    #[track_caller]
    fn refuses(&self, body: &Value, status: u16, code: &str, message: &str) {
        let before = self.list();
        assert_eq!(before["count"], 1);
        for (method, path) in [("POST", String::new()), ("PUT", format!("/{}", self.id))] {
            let answer = self.send(method, &path, body);
            assert_eq!(answer.status, status, "{method} {body}: {}", answer.text());
            assert_eq!(
                answer.json(),
                json!({"typeKey": code, "message": message}),
                "{method} {body}"
            );
        }
        assert_eq!(self.list(), before, "{body}");
    }

    #[track_caller]
    fn invalid(&self, body: &Value, message: &str) {
        self.refuses(body, 400, "InvalidGitInput", message);
    }
}

fn scope() -> Value {
    json!([{"repositoryId": null, "refName": "refs/heads/main", "matchKind": "exact"}])
}

fn reviewers() -> Value {
    json!({
        "isEnabled": true,
        "isBlocking": true,
        "type": {"id": MINIMUM_REVIEWERS},
        "settings": {"minimumApproverCount": 1, "scope": scope()},
    })
}

fn status() -> Value {
    json!({
        "isEnabled": true,
        "isBlocking": true,
        "type": {"id": STATUS},
        "settings": {"statusName": "build", "scope": scope()},
    })
}

// covers: azure-devops Configurations_Create
// covers: azure-devops Configurations_List
#[test]
fn a_configuration_is_an_object_with_settings() {
    let policies = Policies::start(reviewers());
    for body in [json!([]), json!("policy"), json!([reviewers()])] {
        policies.invalid(&body, "A policy configuration must be an object.");
    }
    for settings in [json!(null), json!([]), json!("settings")] {
        policies.invalid(
            &policies.with("/settings", &settings),
            "A policy configuration needs settings.",
        );
    }
}

#[test]
fn a_scope_entry_names_one_branch_and_a_repository_id() {
    let policies = Policies::start(reviewers());
    for entry in [json!("refs/heads/main"), json!(null), json!([])] {
        policies.invalid(
            &policies.with("/settings/scope/0", &entry),
            "Each scope entry must be an object.",
        );
    }
    for kind in [json!("suffix"), json!(""), json!(null), json!(1)] {
        policies.invalid(
            &policies.with("/settings/scope/0/matchKind", &kind),
            "A scope matchKind is exact, prefix or defaultBranch.",
        );
    }
    for repository in [json!("two words"), json!(""), json!(1)] {
        policies.invalid(
            &policies.with("/settings/scope/0/repositoryId", &repository),
            "A scope repositoryId is a repository ID or null.",
        );
    }
    for kind in ["prefix", "defaultBranch", "DEFAULTBRANCH"] {
        policies.refuses(
            &policies.with("/settings/scope/0/matchKind", &json!(kind)),
            501,
            "AzureDoubleUnsupported",
            "The double matches scope branches exactly only.",
        );
    }
}

#[test]
fn a_later_scope_entry_is_checked_too() {
    let policies = Policies::start(reviewers());
    let mut entries = scope();
    entries
        .as_array_mut()
        .expect("a scope array")
        .push(json!({"refName": "main", "matchKind": "exact"}));
    policies.invalid(
        &policies.with("/settings/scope", &entries),
        "A scope refName must be a full branch name like refs/heads/main.",
    );
}

#[test]
fn a_status_policy_applies_by_default_or_once_a_status_is_posted() {
    let policies = Policies::start(status());
    for applicability in [json!(2), json!(-1), json!("1"), json!(true)] {
        policies.invalid(
            &policies.with("/settings/policyApplicability", &applicability),
            "The status policy's policyApplicability is 0 or null to apply by default, or 1 to apply once a status is posted.",
        );
    }
    for applicability in [json!(null), json!(0), json!(1)] {
        let body = policies.with("/settings/policyApplicability", &applicability);
        let updated = policies.send("PUT", &format!("/{}", policies.id), &body);
        assert_eq!(updated.status, 200, "{}", updated.text());
        assert_eq!(
            updated.json()["settings"]["policyApplicability"],
            applicability
        );
    }
}

/// Refuses each of `refused` as a setting of the stored policy with `message`, and accepts and
/// returns each of `unset`.
#[track_caller]
fn serves_only_unset(
    policies: &Policies,
    message: &str,
    refused: &[(&str, Value)],
    unset: &[(&str, Value)],
) {
    for (name, value) in refused {
        policies.refuses(
            &policies.with(&format!("/settings/{name}"), value),
            501,
            "AzureDoubleUnsupported",
            message,
        );
    }
    for (name, value) in unset {
        let body = policies.with(&format!("/settings/{name}"), value);
        let updated = policies.send("PUT", &format!("/{}", policies.id), &body);
        assert_eq!(updated.status, 200, "{name}: {}", updated.text());
        assert_eq!(updated.json()["settings"][name], *value, "{name}");
    }
}

#[test]
fn a_status_author_and_file_name_filter_are_accepted_only_when_unset() {
    let author = json!("10000000-0000-4000-8000-000000000001");
    serves_only_unset(
        &Policies::start(status()),
        "The double serves the settings statusName, statusGenre, defaultDisplayName, policyApplicability, invalidateOnSourceUpdate of this policy type, and accepts authorId, filenamePatterns only when they are empty or false.",
        &[
            ("authorId", author),
            ("filenamePatterns", json!(["/src/*"])),
            ("unknown", json!(null)),
        ],
        &[
            ("authorId", json!(null)),
            ("authorId", json!("")),
            ("filenamePatterns", json!([])),
        ],
    );
}

#[test]
fn settings_that_reset_or_require_votes_are_accepted_only_when_unset() {
    let names = [
        "resetOnSourcePush",
        "resetRejectionsOnSourcePush",
        "requireVoteOnLastIteration",
        "requireVoteOnEachIteration",
        "blockLastPusherVote",
    ];
    serves_only_unset(
        &Policies::start(reviewers()),
        "The double serves the settings minimumApproverCount, creatorVoteCounts, allowDownvotes of this policy type, and accepts resetOnSourcePush, resetRejectionsOnSourcePush, requireVoteOnLastIteration, requireVoteOnEachIteration, blockLastPusherVote only when they are empty or false.",
        &names.map(|name| (name, json!(true))),
        &names.map(|name| (name, json!(false))),
    );
}
