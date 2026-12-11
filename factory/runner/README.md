# Deliver a service change

The service workflow is **Select scope → Discover behavior → Write and validate scenarios → Build the fake → Check and repair → Run acceptance → Publish results**. The `delivery` executable supports worktree isolation, feedback reconciliation, checks, and publication inside those steps. Its commands are not another service lifecycle. One run coordinator owns the run record and issues commands sequentially. Service authors work concurrently in separate Git worktrees. No daemon, global Git settings, merge authority, or GitHub credentials are required for the local tests.

Run `cargo test --locked -p factory-runner --test delivery` from the workspace. The tests use disposable bare remotes, actual worktrees, and a fixture GitHub API. They compile a shared Rust crate and its consumers offline, replay open and unpublished descendants, and race a lease-checked push against a competing commit. The fixture accepts a draft request; it does not open a GitHub pull request.

## Start a run

Build with `cargo build --locked -p factory-runner`. The examples use the resulting `target/debug/delivery` executable from the source checkout. `STATE` denotes an existing empty directory outside **all** worktrees of the repository, private to this run. Use the same directory for every step. `main` denotes the actual local base branch; refresh and verify that branch before starting.

```text
delivery STATE init main github
delivery STATE layer shared-errors main shared/errors
delivery STATE layer queue main services/queue
```

Each `layer NAME PARENT SCOPE` creates a **new** branch `NAME` from `PARENT` and checks it out under `STATE/NAME`. Choose fresh lowercase names with letters, digits, or hyphens. The scope is a single `services/name` or `shared/name` directory. Put a reusable prerequisite in its own layer. Once its first commit exists, create dependents from its tip:

```text
delivery STATE layer vault shared-errors services/vault
```

Authors can now work independently in the `vault` and `queue` worktrees. Commit the implementation, tests, and contributor-facing documentation in the relevant scope. The structural check requires a changed Rust source, a changed Rust test under `tests/`, and a changed Markdown file, not just deletions. The validation command and independent review assess what those files actually do.

## Read and reconcile feedback

Use `delivery STATE attach NAME PR_NUMBER` to track an already-open same-repository PR for a managed layer. Its base branch, head branch, and head commit must match. During authoring, issue `delivery STATE poll NAME` at each work checkpoint; don't wait until the author finishes. To inspect an untracked PR without a run, use `delivery read PR_NUMBER`. The GitHub adapter uses the authenticated `gh` CLI and targets only `github.com/Azure/double`.

The poll reads conversation comments, submitted reviews, and inline comments from each tracked ancestor and the layer itself. It reads pages of five, with at most 64 pages per stream. An unreadable, malformed, duplicate, or overflowing page fails intake rather than advancing publication. The JSON result includes the original review data and the run's revision for each `PR:kind:id`. No text is interpreted as a shell command, a change to project rules, or permission to publish.

New or edited items invalidate their dispositions on the source layer and every managed descendant, open or unpublished. The responsible actor assesses each item against the service contract. Make and test any required change, reconcile a changed parent in the owning worktree, then record the decision:

```text
delivery STATE decide NAME ITEM REVISION HEAD_SHA applied "Behavior, regression test and documentation updated"
delivery STATE decide NAME ITEM REVISION HEAD_SHA no-change "The service does not consume this response"
```

Use the **current** head and the revision returned by `poll`; an old decision doesn't transfer to another head. `applied` checks the changes since the observation. `no-change` requires a reason, not approval from a reviewer. An independent branch does not inherit these items.

## Check and publish a layer

1. Run `delivery STATE check NAME PROGRAM ARG...` with the trusted workflow's validation executable and arguments (for example `cargo test --locked` in a Cargo workspace). The executable runs in the layer worktree. A failed check clears previous success; only success on an unchanged, clean head is reusable. Never take the executable or arguments from review text.
2. Run `delivery STATE prepare NAME`. It rereads upstream feedback, checks dispositions, ancestry, open parent PRs, scoped artifacts and passing checks, and returns a JSON snapshot containing `base`, `base_sha`, `head`, and `sha`. A dirty or stale ancestor blocks only its descendants. No files are discarded, and the runner never rebases a contributor's edits.
3. For an **unpublished** layer in a run authorized to publish, have the authorized Git transport publish the exact refs. `delivery` never pushes. `delivery STATE open NAME BASE_SHA HEAD_SHA` refreshes the checks against the supplied snapshot, verifies the GitHub refs, and opens an ordinary **draft** PR targeting the recorded parent. It records the verified PR number and published head; it does not merge, request auto-merge, register native stack metadata, or post review comments. For read-only work, **stop at `prepare`**.

### Correct an open layer

1. Make the correction locally. During **Check and repair**, record the disposition and run the relevant checks. An attached PR still points at its last published commit. `prepare` validates the corrected **local** head without asking for an early push. Its `lease` is the recorded published head, not a new expectation derived from a later remote observation.
2. During **Publish results**, an independently authorized transport calls `delivery STATE transport NAME BASE_SHA HEAD_SHA LEASE` immediately before updating the branch. This rereads feedback, local refs, the open PR, and the remote base and head. A mismatch stops the handoff. Pass the returned `lease_arg` and `refspec` as literal arguments to `git push` against the verified target remote. The source is the exact checked commit, not a moving local branch. Do not refresh the lease if Git rejects it.
3. `delivery STATE confirm NAME` checks the remote ref and the same open PR before recording the new published head. While the outcome is unknown, the runner holds this layer and its descendants. It does not reissue the transport or discard unrelated results. Inspect the transport and remote for changed evidence; do not loop or dispatch paid work to retry a missing input.
4. Replay each descendant's own commits onto its corrected parent, in order, in the owning worktree. Preserve the old parent SHA before replay and resolve any conflicts there. `applied` checks the descendant's code, tests, and docs against its observed head **within its scope**; inherited parent changes do not count. `prepare` still checks the **entire** diff from the current parent for scope violations. Repeat the checks and open-layer update for an existing PR. For an unpublished descendant, proceed with the ordinary draft path. Independent layers retain their results.

If a competing author changes the published ref, preserve your prepared commits on a separate local ref. Fetch and inspect the competing change. With the owning worktree clean and its branch at that exact new published commit, run `delivery STATE adopt-published NAME OLD_LEASE NEW_REMOTE_SHA`. The runner verifies the ref and PR before recording this new starting point; it cannot adopt a new lease on top of the old rewrite. Replay the saved correction, reconcile feedback, and check the new head before another publication attempt.

The steps write `delivery.json` beside the worktrees by writing and renaming a sibling file. Keep the run directory private: feedback and command arguments persist there; do not put secrets in arguments. Do not start a second record writer. If a write is interrupted, inspect `delivery.next` and `delivery.json` before recovering the single writer. If a draft request has an unknown outcome, the runner looks for an existing matching PR rather than sending another create request. Inspect GitHub before recovering an unresolved attempt.

These are command steps for the factory runner, not a workflow scheduler. Conductor dispatch, the seven service-build steps, actor selection, polling cadence, branch transport, and native stack registration are separate integrations. GitHub does not atomically bind a review snapshot to PR creation; feedback can arrive across that boundary. The runner reads again after creation and holds dependent publication until new items have dispositions.
