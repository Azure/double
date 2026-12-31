//! The Git REST requests that the Azure DevOps listener refuses. Each refusal names what is
//! wrong, and leaves the repository's branches, pushes, and pull requests as they were.

use serde_json::{Value, json};

use crate::devops_agents::{Organization, PAT};
use crate::devops_pipelines::{named_project, project};
use crate::support::instance::Answer;

const MAIN: &str = "refs/heads/main";
const TOPIC: &str = "refs/heads/topic";
const ZERO: &str = "0000000000000000000000000000000000000000";
const UNKNOWN: &str = "ffffffffffffffffffffffffffffffffffffffff";

/// A repository whose `main` branch holds two commits, the first of which adds `/README.md`.
struct Repository {
    organization: Organization,
    project: String,
    /// The path of the repository's REST routes, below the organization.
    path: String,
    first: String,
    head: String,
}

impl Repository {
    fn start() -> Self {
        let organization = Organization::start();
        let project = project(&organization);
        let created = create(&organization, &project, &json!({"name": "refusals"}));
        assert_eq!(created.status, 201, "{}", created.text());
        let id = created.json()["id"].as_str().expect("an ID").to_owned();
        let mut repository = Self {
            path: format!("{project}/_apis/git/repositories/{id}"),
            organization,
            project,
            first: ZERO.to_owned(),
            head: ZERO.to_owned(),
        };
        for path in ["/README.md", "/guide.md"] {
            let body = push(MAIN, &repository.head, &commit(&add(path)));
            let pushed = repository.post("pushes", &body);
            assert_eq!(pushed.status, 201, "{}", pushed.text());
            let head = pushed.json()["refUpdates"][0]["newObjectId"].clone();
            repository.first = repository.head;
            repository.head = head.as_str().expect("a commit ID").into();
        }
        repository
    }

    /// Reads `path`, which may end in query parameters.
    fn get(&self, path: &str) -> Answer {
        let mark = if path.contains('?') { '&' } else { '?' };
        let path = format!("{}/{path}{mark}api-version=7.1", self.path);
        self.organization.call("GET", &path, PAT, b"")
    }

    fn post(&self, path: &str, body: &Value) -> Answer {
        self.send("POST", path, body)
    }

    fn send(&self, method: &str, path: &str, body: &Value) -> Answer {
        let path = format!("{}/{path}?api-version=7.1", self.path);
        self.organization
            .call(method, &path, PAT, body.to_string().as_bytes())
    }

    /// The repository's branches, and its pushes with their ref updates.
    fn state(&self) -> [Value; 2] {
        ["refs", "pushes?searchCriteria.includeRefUpdates=true"].map(|path| {
            let answer = self.get(path);
            assert_eq!(answer.status, 200, "{}", answer.text());
            answer.json()
        })
    }
}

fn create(organization: &Organization, project: &str, body: &Value) -> Answer {
    let path = format!("{project}/_apis/git/repositories?api-version=7.1");
    organization.call("POST", &path, PAT, body.to_string().as_bytes())
}

fn push(branch: &str, old: &str, commit: &Value) -> Value {
    json!({"refUpdates": [{"name": branch, "oldObjectId": old}], "commits": [commit]})
}

fn commit(change: &Value) -> Value {
    json!({"comment": "Change a file", "changes": [change]})
}

fn add(path: &str) -> Value {
    json!({
        "changeType": "add",
        "item": {"path": path},
        "newContent": {"content": "text\n", "contentType": "rawtext"},
    })
}

#[track_caller]
fn refused(answer: &Answer, status: u16, code: &str, message: &str) {
    assert_eq!(answer.status, status, "{message}: {}", answer.text());
    assert_eq!(answer.json(), json!({"typeKey": code, "message": message}));
}

#[track_caller]
fn invalid(answer: &Answer, message: &str) {
    refused(answer, 400, "InvalidGitInput", message);
}

#[track_caller]
fn unsupported(answer: &Answer, message: &str) {
    refused(answer, 501, "AzureDoubleUnsupported", message);
}

// covers: azure-devops Repositories_Create
#[test]
fn a_repository_needs_a_usable_name_and_its_own_project() {
    let organization = Organization::start();
    let project = project(&organization);
    let long = "n".repeat(129);
    for name in ["", " ", "a/b", "a\\b", "a?b", "a#b", "a\nb", &long] {
        invalid(
            &create(&organization, &project, &json!({"name": name})),
            "A local repository needs a nonempty name up to 128 bytes without URL separators.",
        );
    }
    let other = named_project(&organization, "Other");
    let other = json!({"name": "other", "project": {"id": other}});
    invalid(
        &create(&organization, &project, &other),
        "The repository's project ID must match the request's project.",
    );
    let path = format!("{project}/_apis/git/repositories?api-version=7.1");
    let listed = organization.json("GET", &path, PAT, &Value::Null);
    assert_eq!(listed, json!({"count": 0, "value": []}));

    let longest = json!({"name": "n".repeat(128), "project": {"id": project}});
    let created = create(&organization, &project, &longest);
    assert_eq!(created.status, 201, "{}", created.text());
}

#[test]
fn a_read_of_what_the_repository_lacks_is_refused() {
    let mut repository = Repository::start();
    let text = repository.get("items?path=/README.md&includeContent=true");
    assert_eq!(text.status, 200, "{}", text.text());
    assert_eq!(text.json()["content"], "text\n");
    let version = "items?path=/README.md&versionDescriptor.version";
    for (path, code) in [
        ("pushes/99".to_owned(), "PushNotFound"),
        (format!("commits/{UNKNOWN}"), "CommitNotFound"),
        ("items?path=/missing.md".to_owned(), "ItemNotFound"),
        (format!("{version}=missing"), "BranchNotFound"),
        (
            format!("{version}={UNKNOWN}&versionDescriptor.versionType=commit"),
            "CommitNotFound",
        ),
    ] {
        let message =
            "The requested Git object does not exist in this organization, project and repository.";
        refused(&repository.get(&path), 404, code, message);
    }

    let empty = json!({"name": "empty"});
    let created = create(&repository.organization, &repository.project, &empty);
    assert_eq!(created.status, 201, "{}", created.text());
    repository.path = format!("{}/_apis/git/repositories/empty", repository.project);
    refused(
        &repository.get("items?path=/README.md"),
        404,
        "BranchNotFound",
        "The requested Git object does not exist in this organization, project and repository.",
    );
}

#[test]
fn a_read_with_an_unusable_option_is_refused() {
    let repository = Repository::start();
    let item = "items?path=/README.md";
    let count = "includeCommits must be an integer from 0 to 16.";
    for (path, message) in [
        ("pushes/1?includeCommits=17".to_owned(), count),
        ("pushes/1?includeCommits=all".to_owned(), count),
        (
            "pushes/1?includeRefUpdates=yes".to_owned(),
            "includeRefUpdates must be a boolean.",
        ),
        (
            "pushes?searchCriteria.includeRefUpdates=yes".to_owned(),
            "searchCriteria.includeRefUpdates must be a boolean.",
        ),
        (
            "pushes?searchCriteria.fromDate=yesterday".to_owned(),
            "searchCriteria.fromDate must be an RFC 3339 or RFC 2822 date.",
        ),
        (
            format!("{item}&includeContent=yes"),
            "includeContent must be a boolean.",
        ),
        (
            format!("{item}&versionDescriptor.version=v1&versionDescriptor.versionType=tag"),
            "Item versions support only a branch or commit.",
        ),
    ] {
        unsupported(&repository.get(&path), message);
    }
    invalid(&repository.get("items"), "A file path is required.");
    invalid(
        &repository.get(&format!("{item}&versionDescriptor.versionType=commit")),
        "A commit version is required.",
    );
}

#[test]
fn a_repository_that_does_not_exist_is_refused() {
    let mut repository = Repository::start();
    repository.path = format!("{}/_apis/git/repositories/missing", repository.project);
    let update = json!([{"name": MAIN, "oldObjectId": ZERO, "newObjectId": repository.head}]);
    for answer in [
        repository.get("refs"),
        repository.get("pushes"),
        repository.post("refs", &update),
        repository.post("pushes", &push(MAIN, ZERO, &commit(&add("/a.md")))),
    ] {
        let message =
            "The requested Git object does not exist in this organization, project and repository.";
        refused(&answer, 404, "RepositoryNotFound", message);
    }
}

#[test]
fn a_ref_update_that_cannot_apply_changes_no_branch() {
    let repository = Repository::start();
    let before = repository.state();
    let (first, head) = (repository.first.as_str(), repository.head.as_str());
    let update = |name: &str, old: &str, new: &str| json!({"name": name, "oldObjectId": old, "newObjectId": new});

    let topic = update(TOPIC, ZERO, head);
    for updates in [json!([]), json!([topic, topic])] {
        unsupported(
            &repository.post("refs", &updates),
            "Local ref updates support one branch per request.",
        );
    }
    invalid(
        &repository.post("refs", &json!([{"name": MAIN, "oldObjectId": head}])),
        "A ref update needs newObjectId.",
    );
    let upper = "F".repeat(40);
    for (old, new) in [("main", head), (head, "main"), (head, &upper)] {
        invalid(
            &repository.post("refs", &json!([update(MAIN, old, new)])),
            "Ref object IDs must be 40 lowercase hexadecimal digits.",
        );
    }
    unsupported(
        &repository.post("refs", &json!([update(MAIN, head, first)])),
        "Non-fast-forward branch updates are outside this Git scenario.",
    );
    for (name, old, new, status) in [
        ("refs/tags/v1", ZERO, head, "invalidRefName"),
        ("refs/tags/v1", head, ZERO, "invalidRefName"),
        (MAIN, first, head, "staleOldObjectId"),
        (MAIN, head, UNKNOWN, "unresolvableToCommit"),
    ] {
        let answer = repository.post("refs", &json!([update(name, old, new)]));
        assert_eq!(answer.status, 200, "{}", answer.text());
        let result = &answer.json()["value"][0];
        assert_eq!(result["updateStatus"], status, "{result}");
        assert_eq!(result["success"], false, "{result}");
    }
    assert_eq!(repository.state(), before);
}

#[test]
fn a_push_that_cannot_apply_adds_nothing() {
    let repository = Repository::start();
    let before = repository.state();
    let head = repository.head.as_str();
    let good = commit(&add("/new.md"));

    let one = "A push supports one branch ref update and 1 to 16 commits, without an explicit newObjectId.";
    let update = json!({"name": MAIN, "oldObjectId": head});
    let explicit = json!({"name": MAIN, "oldObjectId": head, "newObjectId": UNKNOWN});
    for (updates, commits) in [
        (json!([]), json!([good])),
        (json!([update, update]), json!([good])),
        (json!([update]), json!([])),
        (json!([update]), json!(vec![good.clone(); 17])),
        (json!([explicit]), json!([good])),
    ] {
        let body = json!({"refUpdates": updates, "commits": commits});
        unsupported(&repository.post("pushes", &body), one);
    }
    for (name, old) in [("refs/tags/v1", ZERO), (MAIN, "main")] {
        invalid(
            &repository.post("pushes", &push(name, old, &good)),
            "A push needs a valid refs/heads branch and a 40-digit lowercase hexadecimal oldObjectId.",
        );
    }

    let bounds =
        "A commit needs a nonempty comment up to 4096 bytes and 1 to 256 text-file changes.";
    let many: Vec<_> = (0..257).map(|n| add(&format!("/{n}.md"))).collect();
    for unusable in [
        json!({"comment": "", "changes": [add("/new.md")]}),
        json!({"comment": "c".repeat(4097), "changes": [add("/new.md")]}),
        json!({"comment": "None", "changes": []}),
        json!({"comment": "Many", "changes": many}),
    ] {
        unsupported(
            &repository.post("pushes", &push(MAIN, head, &unusable)),
            bounds,
        );
    }
    let twice = json!({"comment": "Twice", "changes": [add("/new.md"), add("/new.md")]});
    let long = format!("/{}", "p".repeat(1024));
    for unusable in [
        twice,
        commit(&add(&long)),
        commit(&add("new.md")),
        commit(&add("/../new.md")),
        commit(&add("/.git/config")),
    ] {
        invalid(
            &repository.post("pushes", &push(MAIN, head, &unusable)),
            "Commit paths must be distinct absolute file paths without traversal segments or .git directories.",
        );
    }
    assert_eq!(repository.state(), before);
}

// covers: azure-devops Pushes_Create
// covers: azure-devops Pushes_Get
#[test]
fn a_push_and_a_read_of_it_accept_the_largest_counts() {
    let repository = Repository::start();
    let longest = format!("/{}", "p".repeat(1023));
    let mut commits = vec![commit(&add(&longest))];
    commits.extend((1..15).map(|n| commit(&add(&format!("/{n}.md")))));
    let changes: Vec<_> = (0..256).map(|n| add(&format!("/many/{n}.md"))).collect();
    commits.push(json!({"comment": "c".repeat(4096), "changes": changes}));
    let update = json!({"name": MAIN, "oldObjectId": repository.head});
    let body = json!({"refUpdates": [update], "commits": commits});
    let pushed = repository.post("pushes", &body);
    assert_eq!(pushed.status, 201, "{}", pushed.text());

    let id = pushed.json()["pushId"].clone();
    let read = repository.get(&format!("pushes/{id}?includeCommits=16"));
    assert_eq!(read.status, 200, "{}", read.text());
    let count = read.json()["commits"].as_array().map(Vec::len);
    assert_eq!(count, Some(16), "{}", read.text());
}

#[test]
fn a_file_change_that_cannot_apply_adds_nothing() {
    let repository = Repository::start();
    let before = repository.state();
    let change = |kind: &str, path: &str, content: Value| {
        let mut change = json!({"changeType": kind, "item": {"path": path}});
        if !content.is_null() {
            change["newContent"] = content;
        }
        let body = push(MAIN, &repository.head, &commit(&change));
        repository.post("pushes", &body)
    };
    let text = |content: &str, kind: &str| json!({"content": content, "contentType": kind});

    unsupported(
        &change("rename", "/README.md", Value::Null),
        "Commit changes support only add, edit and delete.",
    );
    unsupported(
        &change("delete", "/README.md", text("text", "rawtext")),
        "A deleted file must not include newContent.",
    );
    for (kind, path) in [
        ("add", "/README.md"),
        ("edit", "/new.md"),
        ("delete", "/new.md"),
    ] {
        invalid(
            &change(kind, path, Value::Null),
            "Add requires a new file; edit and delete require an existing file.",
        );
    }
    for (kind, path) in [("add", "/new.md"), ("edit", "/README.md")] {
        invalid(
            &change(kind, path, Value::Null),
            "Add and edit require newContent.",
        );
    }
    invalid(
        &change("add", "/new.md", text("not base64!", "base64encoded")),
        "newContent is not valid base64.",
    );
    unsupported(
        &change("add", "/new.md", text("text", "html")),
        "newContent supports rawtext or base64encoded UTF-8 text.",
    );
    let large = "x".repeat(1024 * 1024 + 1);
    unsupported(
        &change("add", "/new.md", text(&large, "rawtext")),
        "A local Git text file is limited to 1 MiB.",
    );
    assert_eq!(repository.state(), before);

    let largest = change("add", "/new.md", text(&large[1..], "rawtext"));
    assert_eq!(largest.status, 201, "{}", largest.text());
}

/// A repository with a `topic` branch at the head of `main`, ready for a pull request.
fn with_topic() -> Repository {
    let repository = Repository::start();
    let topic = json!([{"name": TOPIC, "oldObjectId": ZERO, "newObjectId": repository.head}]);
    let created = repository.post("refs", &topic);
    assert_eq!(created.status, 200, "{}", created.text());
    assert_eq!(created.json()["value"][0]["success"], true);
    repository
}

fn pull_request(title: &str, source: &str, target: &str) -> Value {
    json!({"title": title, "sourceRefName": source, "targetRefName": target})
}

// covers: azure-devops Pull Requests_Create
// covers: azure-devops Refs_Update Refs
#[test]
fn a_pull_request_needs_a_usable_title_and_two_existing_branches() {
    let repository = with_topic();
    let mut described = pull_request("Title", TOPIC, MAIN);
    described["description"] = json!("d".repeat(16385));
    for body in [
        pull_request(" ", TOPIC, MAIN),
        pull_request(&"t".repeat(4097), TOPIC, MAIN),
        pull_request("Title", MAIN, MAIN),
        described,
    ] {
        invalid(
            &repository.post("pullRequests", &body),
            "A PR needs a nonempty title up to 4096 bytes, an optional description up to 16384 bytes, and distinct source and target branches.",
        );
    }
    let missing = "refs/heads/missing";
    invalid(
        &repository.post("pullRequests", &pull_request("Title", missing, MAIN)),
        "The PR source branch does not exist in this repository.",
    );
    invalid(
        &repository.post("pullRequests", &pull_request("Title", TOPIC, missing)),
        "The PR target branch does not exist in this repository.",
    );
    let listed = repository.get("pullRequests");
    assert_eq!(listed.status, 200, "{}", listed.text());
    assert_eq!(listed.json()["value"], json!([]));

    let mut longest = pull_request(&"t".repeat(4096), TOPIC, MAIN);
    longest["description"] = json!("d".repeat(16384));
    let created = repository.post("pullRequests", &longest);
    assert_eq!(created.status, 201, "{}", created.text());
}

// covers: azure-devops Pull Request Reviewers_Create Pull Request Reviewers
// covers: azure-devops Pull Request Reviewers_List
#[test]
fn a_reviewer_assignment_that_cannot_apply_changes_no_reviewer() {
    let repository = with_topic();
    let created = repository.post("pullRequests", &pull_request("Title", TOPIC, MAIN));
    assert_eq!(created.status, 201, "{}", created.text());
    let reviewers = format!("pullRequests/{}/reviewers", created.json()["pullRequestId"]);
    let batch =
        |count: usize| -> Value { (0..count).map(|n| json!({"id": format!("r{n}")})).collect() };
    let largest = repository.post(&reviewers, &batch(100));
    assert_eq!(largest.status, 200, "{}", largest.text());
    let before = repository.get(&reviewers).json();
    assert_eq!(before["count"], 100, "{before}");

    for body in [json!([]), json!({"id": "added"}), batch(101)] {
        invalid(
            &repository.post(&reviewers, &body),
            "Reviewer assignment needs 1 to 100 identity references.",
        );
    }
    // Each batch starts with a usable reviewer, which must not be assigned either.
    let after_one =
        |refused: Value| repository.post(&reviewers, &json!([{"id": "added"}, refused]));
    invalid(&after_one(json!("r1")), "A reviewer must be an object.");
    invalid(
        &after_one(json!({"displayName": "Avery Green"})),
        "A reviewer ID is required.",
    );
    invalid(
        &after_one(json!({"id": "a/b"})),
        "Reviewer IDs must be URL-safe and match the path when supplied.",
    );
    unsupported(
        &after_one(json!({"id": "r1", "isRequired": true})),
        "Reviewer assignment supports id, displayName, uniqueName and vote only.",
    );
    unsupported(
        &after_one(json!({"id": "r1", "vote": 10})),
        "Bulk reviewer assignment takes identity references; set votes through the individual reviewer PUT.",
    );
    for names in [
        json!({"id": "r1", "displayName": ""}),
        json!({"id": "r1", "displayName": 1}),
        json!({"id": "r1", "uniqueName": 1}),
    ] {
        invalid(
            &after_one(names),
            "Reviewer displayName and uniqueName must be text; displayName cannot be empty.",
        );
    }
    invalid(
        &repository.send(
            "PUT",
            &format!("{reviewers}/r1"),
            &json!({"id": "r2", "vote": 10}),
        ),
        "Reviewer IDs must be URL-safe and match the path when supplied.",
    );
    assert_eq!(repository.get(&reviewers).json(), before);
}
