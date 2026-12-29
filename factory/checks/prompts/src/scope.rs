//! Rules for the scope and discovery outputs that compare them with each other and the design.
use crate::{
    Defect, defect, external,
    registry::Registry,
    sources::{at_commit, relative_file, web},
};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Component, Path};

/// The array at `key`, or nothing.
pub(crate) fn items<'v>(value: &'v Value, key: &str) -> &'v [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

/// The text at `key`, or an empty string.
pub(crate) fn text<'v>(value: &'v Value, key: &str) -> &'v str {
    value[key].as_str().unwrap_or_default()
}

/// Each question the build routed back to `step` has an entry in `evidence_answers` with the
/// question as the build wrote it: an answer, or a gap that says no source settles it, with the
/// sources read. The schema requires the answer or gap and the sources. When `located_sources`
/// holds, as it does from contract 7, each source is an `https://` URL or a file in this
/// repository, such as an acceptance suite's verified recipe for running a released client
/// offline.
pub(crate) fn answered(
    output: &Value,
    build: Option<&Value>,
    step: &str,
    located_sources: bool,
) -> Vec<Defect> {
    let Some(build) = build else {
        return Vec::new();
    };
    let answers = items(output, "evidence_answers");
    let unanswered = items(&build["needs_evidence"], step)
        .iter()
        .map(|question| text(question, "question"))
        .filter(|question| {
            !answers
                .iter()
                .any(|answer| text(answer, "question") == *question)
        })
        .map(|question| defect("question-unanswered", question));
    let unsourced = answers
        .iter()
        .filter(|answer| located_sources && !items(answer, "sources").iter().all(located))
        .map(|answer| {
            defect(
                "answer-unsourced",
                format!(
                    "{}: each source is an https:// URL or the path of a file in this repository",
                    text(answer, "question")
                ),
            )
        });
    unanswered.chain(unsourced).collect()
}

/// A reply to a route back keeps the step's earlier result, which the scenarios and the build
/// already rest on, and adds only answers and gaps. Each other top-level field that differs from
/// `earlier` is a defect, because the run returns straight to the build, and so is an earlier
/// answer or gap the reply leaves out. The one exception is `clients`, which may leave out the
/// earlier clients in `droppable`, the clients discovery asked scope about because they send no
/// requests and that [`stays`] lets scope drop, and must otherwise stay as it was.
pub(crate) fn kept(output: &Value, earlier: Option<&Value>, droppable: &[&Value]) -> Vec<Defect> {
    const ADDED: [&str; 2] = ["evidence_answers", "gaps"];
    let Some(earlier) = earlier else {
        return Vec::new();
    };
    let (Some(fields), Some(before)) = (output.as_object(), earlier.as_object()) else {
        return Vec::new();
    };
    let keys: BTreeSet<&String> = fields.keys().chain(before.keys()).collect();
    let changed = keys
        .into_iter()
        .filter(|key| !ADDED.contains(&key.as_str()))
        .filter(|key| fields.get(*key) != before.get(*key))
        .filter(|key| key.as_str() != "clients" || !dropped_only(output, earlier, droppable));
    let dropped = ADDED.iter().filter(|key| {
        let now = items(output, key);
        items(earlier, key).iter().any(|entry| !now.contains(entry))
    });
    changed
        .map(String::as_str)
        .chain(dropped.copied())
        .map(|key| defect("changed-on-route-back", format!("`{key}`")))
        .collect()
}

/// Whether the clients of `output` are those of `earlier` without some of `droppable`, in the
/// same order.
fn dropped_only(output: &Value, earlier: &Value, droppable: &[&Value]) -> bool {
    let now = items(output, "clients");
    let left: Vec<&Value> = items(earlier, "clients")
        .iter()
        .filter(|client| {
            now.contains(client) || !droppable.iter().any(|asked| same_client(client, asked))
        })
        .collect();
    now.len() == left.len() && now.iter().zip(left).all(|(client, kept)| client == kept)
}

/// The step that asks scope about clients that send no requests to the service.
pub(crate) const CLIENT_ASKER: &str = "discover-behavior";

/// The contract from which discovery asks scope about a dependency library in scope that sends
/// no requests, and scope may drop it. A run on an earlier contract keeps the verdicts its check
/// gave: its pinned workflow has no such route back, but its check reads the current one.
pub(crate) const CLIENT_ROUTE: u8 = 28;

/// The pointer in discovery's output at which it asks scope about clients that send no
/// requests to the service.
pub(crate) const CLIENT_QUESTIONS: &str = "/needs_evidence/select-scope";

/// The clients `discovery` asks scope about at [`CLIENT_QUESTIONS`].
pub(crate) fn asked_clients(discovery: &Value) -> Vec<&Value> {
    discovery
        .pointer(CLIENT_QUESTIONS)
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|question| &question["client"])
        .filter(|client| client.is_object())
        .collect()
}

/// Why `client`, which `discovery` asks scope about, stays a scope client, or `None` when scope
/// may drop it. Step 2 of the select-scope prompt keeps the pinned token validator and a package
/// a client hands credential building to as clients, so only a dependency library leaves: one
/// that a client discovery analyzed lists in its `dependencies`, that sends no credential form
/// discovery records, in a scope whose fake issues no tokens, because the validator of those
/// tokens can itself be a dependency of a client.
pub(crate) fn stays(
    client: &Value,
    discovery: &Value,
    scope: Option<&Value>,
) -> Option<&'static str> {
    let issues_tokens = scope.is_some_and(|scope| {
        items(scope, "operations").iter().any(|operation| {
            operation["plane"] == "identity" && operation.get("provided_by").is_none()
        })
    });
    if issues_tokens {
        return Some(
            "the fake issues tokens, so the scope's clients include the pinned token validator, \
             which stays a client",
        );
    }
    let sends_forms = items(discovery, "credential_forms")
        .iter()
        .any(|form| same_client(&form["client"], client));
    if sends_forms {
        return Some(
            "discovery records a credential form it sends, so it builds credentials and stays a \
             client",
        );
    }
    let depended_on = items(discovery, "clients").iter().any(|analyzed| {
        !same_client(&analyzed["client"], client)
            && items(analyzed, "dependencies").iter().any(|dependency| {
                text(dependency, "name") == text(client, "package")
                    && text(dependency, "version") == text(client, "version")
            })
    });
    if !depended_on {
        return Some(
            "no client discovery analyzed lists it in `dependencies`, so it isn't a dependency \
             library, and a client the tests use directly, such as the token validator, stays a \
             client",
        );
    }
    None
}

/// The clients `discovery` asks scope about that the select-scope reply in `output` may drop
/// from the `earlier` scope, and a `client-kept` defect for each other asked client the reply
/// drops, naming why it stays.
pub(crate) fn dropped<'v>(
    output: &Value,
    discovery: &'v Value,
    earlier: Option<&Value>,
) -> (Vec<&'v Value>, Vec<Defect>) {
    let mut droppable = Vec::new();
    let mut defects = Vec::new();
    let now = items(output, "clients");
    for client in asked_clients(discovery) {
        match stays(client, discovery, earlier) {
            None => droppable.push(client),
            Some(why) if !now.iter().any(|kept| same_client(kept, client)) => {
                let named = format!("{} {}", text(client, "package"), text(client, "version"));
                defects.push(defect("client-kept", format!("{named}: {why}")));
            }
            Some(_) => {}
        }
    }
    (droppable, defects)
}

/// A `client-unanalyzed` defect for each client of `scope` that `discovery` asks scope about
/// instead of analyzing, when scope can't drop it, naming why it stays.
pub(crate) fn refused(discovery: &Value, scope: Option<&Value>) -> Vec<Defect> {
    let listed = scope.map_or(&[][..], |scope| items(scope, "clients"));
    asked_clients(discovery)
        .into_iter()
        .filter(|client| listed.iter().any(|entry| same_client(entry, client)))
        .filter_map(|client| {
            let why = stays(client, discovery, scope)?;
            let named = format!("{} {}", text(client, "package"), text(client, "version"));
            Some(defect(
                "client-unanalyzed",
                format!("{named}: discovery asked scope about it, but {why}"),
            ))
        })
        .collect()
}

/// Whether two clients name the same package at the same version.
fn same_client(one: &Value, other: &Value) -> bool {
    text(one, "package") == text(other, "package") && text(one, "version") == text(other, "version")
}

/// Choices that need the service's own behavior discovered before scenarios are written.
pub(crate) const DISCOVERED: [&str; 3] = ["emulate", "local-runtime", "review-surface"];

/// HTTP methods an operation can send.
const METHODS: [&str; 6] = ["GET", "PUT", "PATCH", "POST", "DELETE", "HEAD"];

/// The protocol an operation or call names, or `http` when it names none.
pub(crate) fn protocol(value: &Value) -> &str {
    match text(value, "protocol").trim() {
        "" => "http",
        given => given,
    }
}

/// A request path reduced to what the join compares: lower case, without the scheme, host,
/// query, or a trailing slash, and with every `{parameter}` written `{}`.
fn route(path: &str) -> String {
    let path = path.trim();
    let path = match path.find("://") {
        Some(at) => {
            let rest = &path[at + 3..];
            rest.find('/').map_or("/", |slash| &rest[slash..])
        }
        None => path,
    };
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let mut reduced = String::new();
    let mut inside = false;
    for c in path.to_lowercase().chars() {
        match c {
            '{' => {
                inside = true;
                reduced.push_str("{}");
            }
            '}' => inside = false,
            _ if !inside => reduced.push(c),
            _ => {}
        }
    }
    let trimmed = reduced.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// The method and route an HTTP operation names: its own `method` and `path`, or, for a scope
/// written before operations had them, the first method word in its name and the path after it.
/// An operation in another protocol names none.
fn request(operation: &Value) -> Option<(String, String)> {
    if protocol(operation) != "http" {
        return None;
    }
    let method = text(operation, "method");
    let path = text(operation, "path");
    if !method.is_empty() && !path.is_empty() {
        return Some((method.to_uppercase(), route(path)));
    }
    let name = text(operation, "name");
    let words: Vec<&str> = name.split_whitespace().collect();
    let at = words
        .iter()
        .position(|word| METHODS.contains(&word.trim_end_matches(':')))?;
    let path = words[at + 1..]
        .iter()
        .find(|word| word.starts_with('/') || word.contains("://"))?;
    let path = path.split([';', ',']).next().unwrap_or_default();
    Some((words[at].trim_end_matches(':').to_owned(), route(path)))
}

/// The method and route a recorded HTTP entry gives in its own `method` and `path`.
fn sent(entry: &Value) -> Option<(String, String)> {
    let method = text(entry, "method").trim();
    let path = text(entry, "path");
    (protocol(entry) == "http" && !method.is_empty() && !path.trim().is_empty())
        .then(|| (method.to_uppercase(), route(path)))
}

/// The entry in `found` that a scope operation refers to: one in the same protocol that, when
/// both name a request, sends the same method to the same route, and otherwise whose `key` field
/// equals the operation's name. Two HTTP operations that share a name, as Service Bus's and
/// Resource Manager's `Subscriptions_Get` do, are different operations when their requests differ.
pub(crate) fn matching<'v>(operation: &Value, found: &'v [Value], key: &str) -> Option<&'v Value> {
    let name = text(operation, "name");
    let spoken = protocol(operation);
    let wanted = request(operation);
    found.iter().find(|entry| {
        protocol(entry) == spoken
            && match (&wanted, sent(entry)) {
                (Some(wanted), Some(sent)) => *wanted == sent,
                _ => text(entry, key) == name,
            }
    })
}

/// How a defect names a scope operation: its method and path, or its protocol and name, and the
/// service that answers it.
fn described(operation: &Value) -> String {
    let method = text(operation, "method").trim();
    let path = text(operation, "path").trim();
    let request = if protocol(operation) == "http" && !method.is_empty() && !path.is_empty() {
        format!("{} {path}", method.to_uppercase())
    } else {
        format!("{} {}", protocol(operation), text(operation, "name"))
    };
    match text(operation, "provided_by").trim() {
        "" => format!("{request} answered by this service"),
        provider => format!("{request} provided by {provider}"),
    }
}

/// `operation-ambiguous` for each entry discovery records as another service's that more than
/// one scope operation refers to, because they share its name and no method and path tell them
/// apart. Each such entry is returned so that no operation it names is judged by it.
fn ambiguous<'v>(
    operations: &[Value],
    discovery: &'v Value,
    defects: &mut Vec<Defect>,
) -> Vec<&'v Value> {
    let mut found = Vec::new();
    for entry in external::entries(Some(discovery)) {
        let claimants: Vec<String> = operations
            .iter()
            .filter(|operation| matching(operation, std::slice::from_ref(entry), "name").is_some())
            .map(described)
            .collect();
        if let [first @ .., last] = claimants.as_slice()
            && !first.is_empty()
        {
            defects.push(defect(
                "operation-ambiguous",
                format!(
                    "{}: discovery's entry matches {} scope operations, {} and {last}; give \
                     each its method and path in select-scope and here, which tell them apart",
                    text(entry, "name"),
                    claimants.len(),
                    first.join(", ")
                ),
            ));
            found.push(entry);
        }
    }
    found
}

/// Whether a released client discovery analyzed at a pinned commit records the call it sends
/// for a scope operation, in the operation's protocol, citing the file and line that builds it at
/// that commit.
fn called(operation: &Value, discovery: &Value) -> bool {
    let name = text(operation, "name");
    let spoken = protocol(operation);
    items(discovery, "clients")
        .iter()
        .filter(|client| {
            !text(client, "repository").trim().is_empty()
                && !text(client, "commit").trim().is_empty()
        })
        .any(|client| {
            items(client, "call_shapes").iter().any(|call| {
                text(call, "operation") == name
                    && protocol(call) == spoken
                    && pinned(
                        text(call, "source"),
                        text(client, "repository"),
                        text(client, "commit"),
                    )
            })
        })
}

/// `call-unpinned` for each recorded call shape in a protocol other than HTTP whose source isn't
/// a file and line in its client's repository at the client's commit. Every such call shape is
/// checked, not only the one that answers a selected operation. A call shape without a source is
/// left to the schema.
fn unpinned(discovery: &Value) -> Vec<Defect> {
    let mut defects = Vec::new();
    for (at, client) in items(discovery, "clients").iter().enumerate() {
        let repository = text(client, "repository");
        let commit = text(client, "commit");
        for (index, call) in items(client, "call_shapes").iter().enumerate() {
            let source = text(call, "source");
            if protocol(call) == "http" || source.trim().is_empty() {
                continue;
            }
            let recorded = !repository.trim().is_empty() && !commit.trim().is_empty();
            if !recorded || !pinned(source, repository, commit) {
                defects.push(defect(
                    "call-unpinned",
                    format!(
                        "/clients/{at}/call_shapes/{index}: cite the file and line that builds \
                         it in the client's repository at its recorded commit"
                    ),
                ));
            }
        }
    }
    defects
}

/// Whether `source` cites a file and line in the client's repository `repo` at `commit`: a path
/// relative to the repository, with no scheme or drive, or the `<repository>/blob/<commit>/<path>`
/// URL of a file there, spelled as the schemas' `https_url` asks,
/// whose fragment is one line anchor, `#L<line>` or `#L<first>-L<last>`, with lines counted from 1
/// and a range in order.
pub(crate) fn pinned(source: &str, repo: &str, commit: &str) -> bool {
    let Some((file, line)) = source.split_once('#') else {
        return false;
    };
    let number = |part: &str| {
        part.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| part.parse::<u64>().ok())
            .flatten()
            .filter(|line| *line > 0)
    };
    let lines = line
        .strip_prefix('L')
        .is_some_and(|line| match line.split_once("-L") {
            Some((first, last)) => number(first).zip(number(last)).is_some_and(|(a, b)| a <= b),
            None => number(line).is_some(),
        });
    let located = if file.contains("://") {
        web(file) && at_commit(file, repo, commit)
    } else {
        relative_file(file)
    };
    lines && located && !file.chars().any(char::is_whitespace)
}

/// `specification-unpinned` when the contract cites only published protocol documentation and
/// an operation in it is HTTP, which the REST specification at a commit describes.
fn specification(discovery: &Value) -> Option<Defect> {
    let contract = &discovery["contract"];
    contract["specification"].get("published")?;
    let http: Vec<&str> = items(contract, "operations")
        .iter()
        .filter(|operation| protocol(operation) == "http")
        .map(|operation| text(operation, "operation_id"))
        .collect();
    (!http.is_empty()).then(|| {
        defect(
            "specification-unpinned",
            format!(
                "{}: an HTTP operation needs the REST specification's repository, commit, tag, \
                 and files",
                http.join(", ")
            ),
        )
    })
}

/// The defect of a `service` the registry doesn't serve whose name has a parenthesized part, with
/// the name without it. Registration derives the service's short name, crate, and test module
/// from the whole name, so `Azure Compute (Microsoft.Compute)` would register
/// `compute-microsoft-compute`. This step refuses it because it can still change the name.
fn parenthesized(service: &str, registry: &Registry) -> Option<Defect> {
    if !service.contains('(') || registry.serving(service).is_some() {
        return None;
    }
    let mut depth = 0_usize;
    let mut plain = String::new();
    for character in service.chars() {
        match character {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => plain.push(character),
            _ => {}
        }
    }
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let wanted = if plain.is_empty() {
        "the product's plain name".to_owned()
    } else {
        format!("`{plain}`")
    };
    Some(defect(
        "service-parenthesized",
        format!(
            "`{service}`: a new service's crate and test names come from its name, so write \
             {wanted}, without the part in parentheses"
        ),
    ))
}

/// The scope's official route agrees with the experiences it records, each operation another
/// service provides gives a registered service other than this one as its provider, and no two
/// operations this service answers share a name, because scenarios name what they cover by name
/// alone. A provider that is this service fails here, because discovery can record the operation
/// neither as this service's nor as another's, and only this step can drop the label. An
/// experience records `official` only when the official implementation alone serves it: not under
/// the `double` or `both` outcome, whose double serves every experience, and not while the outcome
/// holds the run. A service the registry doesn't serve has a plain name, as [`parenthesized`] says.
pub(crate) fn select(scope: &Value, registry: &Registry) -> Vec<Defect> {
    let service = text(scope, "service");
    let official = scope["official_implementation"].as_bool().unwrap_or(false);
    let doubled = scope["outcome"]
        .as_str()
        .filter(|outcome| ["double", "both"].contains(outcome));
    let held = scope["outcome_needed"] == true;
    let chosen: Vec<&str> = items(scope, "experiences")
        .iter()
        .filter(|entry| text(entry, "choice") == "official")
        .map(|entry| text(entry, "experience"))
        .collect();
    let mut defects = Vec::new();
    defects.extend(parenthesized(service, registry));
    for experience in items(scope, "experiences") {
        experience_sourced(experience, std::slice::from_ref(experience), &mut defects);
    }
    if !official {
        defects.extend(chosen.iter().map(|experience| {
            defect(
                "official-unrouted",
                format!(
                    "`{experience}` is served by an official emulator or local runtime, so \
                     official_implementation must be true"
                ),
            )
        }));
    } else if let Some(outcome) = doubled {
        defects.extend(chosen.iter().map(|experience| {
            defect(
                "official-doubled",
                format!(
                    "`{experience}` records the choice `official`, but the `{outcome}` outcome \
                     builds a double that serves it, so record how far the double goes"
                ),
            )
        }));
    } else if chosen.is_empty() && !held {
        defects.push(defect(
            "official-unrecorded",
            "official_implementation is true but no experience records the choice `official`",
        ));
    }
    let mut answered = BTreeSet::new();
    let mut repeated = BTreeSet::new();
    for operation in items(scope, "operations") {
        let provider = text(operation, "provided_by").trim();
        if provider.is_empty() {
            let name = text(operation, "name").trim();
            if !answered.insert(name) && repeated.insert(name) {
                defects.push(defect(
                    "operation-name-duplicate",
                    format!(
                        "{name}: more than one operation this service answers has this name, and \
                         a scenario names what it covers by name alone; write each operation's \
                         protocol before the name of each one outside HTTP, such as `smb {name}`"
                    ),
                ));
            }
        } else {
            let name = text(operation, "name");
            defects.extend(external::unregistered(name, provider, registry));
            defects.extend(external::own(name, provider, service, registry));
        }
    }
    defects
}

/// Whether `source` starts with a location someone can open: an `https://` URL with a host, or
/// a path to a file in the repository, relative to its root, with an optional `#` fragment.
fn located(source: &Value) -> bool {
    let Some(location) = source.as_str().and_then(|s| s.split_whitespace().next()) else {
        return false;
    };
    if let Some(rest) = location.strip_prefix("https://") {
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        return host.contains('.') && !host.starts_with('.') && !host.ends_with('.');
    }
    let file = location.split('#').next().unwrap_or_default();
    let path = Path::new(file);
    !file.is_empty()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        && path.is_file()
}

/// Each `sources` entry of `entry` locates its source, and there is at least one.
fn sourced(entry: &Value) -> bool {
    let sources = items(entry, "sources");
    !sources.is_empty() && sources.iter().all(located)
}

/// A defect for `experience` unless each of `entries` has sources that all name a location.
fn experience_sourced(experience: &Value, entries: &[Value], defects: &mut Vec<Defect>) {
    if !entries.iter().all(sourced) {
        defects.push(defect(
            "experience-unsourced",
            format!(
                "{}: each source is an https:// URL or a repository path",
                text(experience, "experience")
            ),
        ));
    }
}

/// The discovery covers the scope and every ambient condition the design lists. A scope client
/// in `asked`, one discovery asks scope about because it sends no requests, needs no analysis.
pub(crate) fn discover(
    discovery: &Value,
    scope: Option<&Value>,
    asked: &[&Value],
    conditions: &[String],
    registry: &Registry,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    for anchor in conditions {
        let condition = &discovery["ambient"][anchor.as_str()];
        if condition.is_null() {
            defects.push(defect(
                "ambient-missing",
                format!(
                    "{anchor}: record its effect, or \"no effect found\" with the sources searched"
                ),
            ));
        } else if !sourced(condition) {
            defects.push(defect(
                "ambient-unsourced",
                format!("{anchor}: each source is an https:// URL or a repository path"),
            ));
        }
    }
    for experience in items(discovery, "experiences") {
        experience_sourced(experience, items(experience, "findings"), &mut defects);
    }
    defects.extend(external::check(discovery, registry));
    defects.extend(specification(discovery));
    defects.extend(unpinned(discovery));
    let Some(scope) = scope else {
        return defects;
    };
    let analyzed: Vec<&Value> = items(discovery, "clients")
        .iter()
        .map(|client| &client["client"])
        .collect();
    for client in items(scope, "clients") {
        let same = |seen: &&Value| same_client(seen, client);
        if !analyzed.iter().any(same) && !asked.iter().any(same) {
            defects.push(defect(
                "client-unanalyzed",
                format!("{} {}", text(client, "package"), text(client, "version")),
            ));
        }
    }
    let operations = items(&discovery["contract"], "operations");
    let unclear = ambiguous(items(scope, "operations"), discovery, &mut defects);
    for operation in items(scope, "operations") {
        let name = text(operation, "name");
        let provider = text(operation, "provided_by").trim();
        if let Some(entry) = external::entry(operation, discovery) {
            if !unclear.iter().any(|seen| std::ptr::eq(*seen, entry)) {
                defects.extend(external::mismatch(operation, entry, registry));
                defects.extend(external::untraced(operation, discovery));
            }
            continue;
        }
        if !provider.is_empty() {
            defects.push(defect(
                "operation-undiscovered",
                format!(
                    "{name}: provided by {provider}; record it under external_operations when a \
                     released client sends it, or under dependencies when this service does"
                ),
            ));
        } else if matching(operation, operations, "operation_id").is_none() {
            defects.push(defect("operation-undiscovered", name));
        } else if protocol(operation) != "http" && !called(operation, discovery) {
            defects.push(defect(
                "call-undiscovered",
                format!(
                    "{name}: record the {} call a pinned released client sends, with the file \
                     and line that builds it",
                    protocol(operation)
                ),
            ));
        }
    }
    for experience in items(scope, "experiences") {
        if !DISCOVERED.contains(&text(experience, "choice")) {
            continue;
        }
        let wanted = text(experience, "experience");
        let found = items(discovery, "experiences").iter().any(|entry| {
            text(entry, "experience") == wanted && !items(entry, "findings").is_empty()
        });
        if !found {
            defects.push(defect("experience-undiscovered", wanted));
        }
    }
    defects
}
