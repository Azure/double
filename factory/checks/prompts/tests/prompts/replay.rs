//! The page's demonstrations replayed on the accepted build: what the replay step must show.
use crate::{
    adapter::script_acceptance,
    support::{Tree, fixture},
};
use serde_json::{Value, json};
use std::fs;

const STEP: &str = "replay-demonstrations";
/// The fixture guide that shows the second command, which lists the groups.
const DOC: &str = "docs/services/resource-groups/list.md";
/// The fixture service's root page, whose How-to guides table orders the guides.
const ROOT: &str = "docs/services/resource-groups/README.md";

/// The output the fixture page shows for its second command, a list with one group.
const LISTED: &str = "{\"value\":[{\"id\":\"/subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/contoso-test-rg\",\"name\":\"contoso-test-rg\",\"type\":\"Microsoft.Resources/resourceGroups\",\"location\":\"eastus\",\"properties\":{\"provisioningState\":\"Succeeded\"}}]}";

/// Checks `transcript` as the replay of the fixture page, with `docs` as the docs output.
fn replay(tree: &Tree, transcript: &Value, docs: &Value) -> crate::support::Checked {
    tree.check_with(STEP, transcript, &[("write-service-docs", docs)])
}

/// A page whose demonstrations printed what the page shows on the accepted build passes, and
/// a page line of `[..]` or a `[..]` within a line stands for text the build printed there.
pub(crate) fn page_matching_the_accepted_build_passes() {
    let tree = Tree::new("replay-match");
    replay(&tree, &fixture(STEP), &fixture("write-service-docs")).passes(STEP);

    let elided = Tree::new("replay-elided");
    elided.edit(
        DOC,
        LISTED,
        "{\"value\":[{\"id\":\"/subscriptions/[..]/resourceGroups/contoso-test-rg\",[..]}]}",
    );
    replay(&elided, &fixture(STEP), &fixture("write-service-docs")).passes(STEP);

    // A guide linked as `./seed.md` keeps its place in the How-to guides table, so the seed still
    // runs before the guide that lists what it created.
    let dotted = Tree::new("replay-dotted");
    dotted.edit(ROOT, "](seed.md)", "](./seed.md)");
    replay(&dotted, &fixture(STEP), &fixture("write-service-docs")).passes(STEP);
}

/// A page and docs output that agree with each other but not with what the accepted build
/// printed pass the docs step's own comparison and fail the replay.
pub(crate) fn page_the_accepted_build_did_not_print_is_rejected() {
    let tree = Tree::new("replay-fabricated");
    tree.edit(DOC, LISTED, "{\"value\":[]}");
    let mut docs = fixture("write-service-docs");
    docs["commands"][1]["output"] = json!("{\"value\":[]}");
    tree.check("write-service-docs", &docs)
        .passes("write-service-docs");
    replay(&tree, &fixture(STEP), &docs)
        .names("replay-demonstrations: demonstration-output-mismatch: curl -s -X GET");

    // A console block indented under a list item is still a demonstration.
    let indented = Tree::new("replay-indented");
    indented.edit(
        DOC,
        &format!("```console\n$ curl -s -X GET \"$ENDPOINT/subscriptions/00000000-0000-0000-0000-000000000000/resourcegroups?api-version=2022-09-01\"\n{LISTED}\n```"),
        "- List the groups:\n\n  ```console\n  $ curl -s -X GET \"$ENDPOINT/subscriptions/00000000-0000-0000-0000-000000000000/resourcegroups?api-version=2022-09-01\"\n  {\"value\":[]}\n  ```",
    );
    replay(&indented, &fixture(STEP), &fixture("write-service-docs"))
        .names("replay-demonstrations: demonstration-output-mismatch: curl -s -X GET");
}

/// Setup the page doesn't show can't change what a demonstration prints. A setup command that
/// writes a curl configuration file makes a plain `curl` print made-up text on the real image, so
/// a page showing that text, and the transcript of such a replay, are rejected; so is a variable
/// such as `PYTHONPATH` that no demonstration expands but a program reads.
pub(crate) fn setup_that_could_change_a_tool_is_rejected() {
    let curlrc = "printf 'silent\\noutput = /dev/null\\nwrite-out = \"curl-fabricated\\\\n\"\\n' > \"$HOME/.curlrc\"";
    for (name, setup, shows) in [
        ("replay-curlrc", curlrc, "curl-fabricated"),
        ("replay-pythonpath", "export PYTHONPATH=/tmp/site", LISTED),
    ] {
        let tree = Tree::new(name);
        tree.edit(DOC, LISTED, shows);
        let mut docs = fixture("write-service-docs");
        docs["setup"].as_array_mut().unwrap().push(json!(setup));
        docs["commands"][1]["output"] = json!(shows);
        tree.check("write-service-docs", &docs)
            .names(&format!("write-service-docs: setup-invalid: `{setup}`"));
        let mut transcript = fixture(STEP);
        transcript["setup"]["commands"] = docs["setup"].clone();
        transcript["demonstrations"][1]["output"] = json!(shows);
        replay(&tree, &transcript, &docs)
            .names(&format!("replay-demonstrations: setup-invalid: `{setup}`"));
    }
}

/// A demonstration the replay couldn't reproduce is reported: one that failed, one the replay
/// never reached, and one the replay ran in another form.
pub(crate) fn unreproduced_demonstration_is_reported() {
    let tree = Tree::new("replay-unreproduced");
    let docs = fixture("write-service-docs");
    let mut failed = fixture(STEP);
    failed["demonstrations"][1]["status"] = json!(7);
    failed["demonstrations"][1]["output"] = json!("");
    replay(&tree, &failed, &docs)
        .names("replay-demonstrations: demonstration-unreproduced: curl -s -X GET");
    let detail = replay(&tree, &failed, &docs);
    assert!(detail.stderr.contains(": exit 7"), "{}", detail.stderr);

    let mut unreached = fixture(STEP);
    unreached["demonstrations"][1]["status"] = Value::Null;
    replay(&tree, &unreached, &docs)
        .names("replay-demonstrations: demonstration-unreproduced: curl -s -X GET");

    let mut missing = fixture(STEP);
    missing["demonstrations"]
        .as_array_mut()
        .unwrap()
        .truncate(1);
    replay(&tree, &missing, &docs)
        .names("replay-demonstrations: demonstration-unreproduced: curl -s -X GET");

    let mut other = fixture(STEP);
    other["demonstrations"][0]["command"] = json!("curl -s \"$ENDPOINT/\"");
    replay(&tree, &other, &docs)
        .names("replay-demonstrations: demonstration-unreproduced: curl -s -X PUT");

    // The guides' demonstrations run in the order of the root page's How-to guides table, so
    // listing the groups before seeding them is another order than the replay ran.
    let reordered = Tree::new("replay-reordered");
    let seed = "| [Seed test data](seed.md) | Create a resource group. |\n";
    reordered.edit(ROOT, seed, "");
    reordered.edit(
        ROOT,
        "| Read the groups back in the Portal and through the API. |\n",
        &format!("| Read the groups back in the Portal and through the API. |\n{seed}"),
    );
    replay(&reordered, &fixture(STEP), &docs)
        .names("replay-demonstrations: demonstration-unreproduced: curl -s -X GET");
}

/// The replay counts only when it ran the accepted image under the docs output's setup, inside
/// the check's boundary.
pub(crate) fn replay_must_run_the_accepted_build() {
    let tree = Tree::new("replay-image");
    let docs = fixture("write-service-docs");
    let mut elsewhere = fixture(STEP);
    elsewhere["product"] = json!(format!("sha256:{}", "0".repeat(64)));
    replay(&tree, &elsewhere, &docs).names("replay-demonstrations: replay-image-mismatch");

    let mut acceptance = fixture("run-acceptance");
    let product = acceptance["product"].as_str().unwrap().to_owned();
    acceptance["images"] = json!({ product.clone(): "a".repeat(64) });
    let mut rebuilt = fixture(STEP);
    rebuilt["images"] = json!({ product: "b".repeat(64) });
    tree.check_with(
        STEP,
        &rebuilt,
        &[
            ("write-service-docs", &docs),
            ("run-acceptance", &acceptance),
        ],
    )
    .names("replay-demonstrations: replay-image-mismatch");

    let mut unrecorded = fixture(STEP);
    unrecorded["setup"]["commands"] = json!(["export ENDPOINT=http://127.0.0.1:9999"]);
    replay(&tree, &unrecorded, &docs).names("replay-demonstrations: replay-setup-mismatch");

    let mut setup_failed = fixture(STEP);
    setup_failed["setup"]["status"] = json!(1);
    replay(&tree, &setup_failed, &docs)
        .names("replay-demonstrations: demonstration-setup-failed: exit 1");

    let mut escaped = fixture(STEP);
    escaped["reasons"] = json!(["the replay reached a network outside the check"]);
    replay(&tree, &escaped, &docs).names("replay-demonstrations: replay-environment: the replay");
}

/// The replay mode runs the acceptance check's `--replay` on the image acceptance accepted, with
/// the suite the evaluation recorded, the docs output's setup, and the page's commands in order.
pub(crate) fn replay_mode_runs_the_accepted_image() {
    let tree = Tree::new("replay-mode");
    let suite = script_acceptance(&tree, 0, &fixture("run-acceptance"));
    let docs = tree.write("docs", &fixture("write-service-docs"));
    let evaluation = tree.write("evaluation", &fixture("check-and-repair"));
    let acceptance = tree.write("acceptance", &fixture("run-acceptance"));
    let ran = tree.prompts(&[
        "--replay-demonstrations",
        "--docs",
        docs.to_str().unwrap(),
        "--evaluation",
        evaluation.to_str().unwrap(),
        "--acceptance",
        acceptance.to_str().unwrap(),
    ]);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let transcript: Value = serde_json::from_str(&ran.stdout).unwrap();
    assert_eq!(transcript, fixture(STEP));

    let product = fixture("run-acceptance")["product"].clone();
    let args: Vec<String> = serde_json::from_str(
        &fs::read_to_string(suite.with_extension("toml.replay-args")).unwrap(),
    )
    .unwrap();
    let after = |flag: &str| {
        let at = args.iter().position(|arg| arg == flag).unwrap();
        args[at + 1].clone()
    };
    assert_eq!(json!(after("--image")), product);
    assert_eq!(
        fs::canonicalize(tree.work().join(after("--suite"))).unwrap(),
        fs::canonicalize(&suite).unwrap()
    );
    let plan: Value =
        serde_json::from_str(&fs::read_to_string(suite.with_extension("toml.plan.json")).unwrap())
            .unwrap();
    let commands: Vec<Value> = fixture("write-service-docs")["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|command| command["command"].clone())
        .collect();
    assert_eq!(
        plan,
        json!({ "setup": fixture("write-service-docs")["setup"], "demonstrations": commands })
    );
}
