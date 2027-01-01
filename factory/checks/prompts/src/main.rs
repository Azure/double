//! `prompts` checks the evidence a service-build, version-update, official-integration, or
//! pr-review step returns against that step's contract.
//!
//! - `prompts --workflow FILE --step ID --output FILE [--contract N] [--input NAME FILE]...
//!   [--shared PATH]... [--draft]` checks one step's output. It validates the output against the schema
//!   the workflow gives for the step, then applies the rules a schema can't state, which compare
//!   the output with the inputs it was built from. Because those rules compare values, from
//!   contract 22 every number in the output must read exactly: an integer within 64 bits, or a
//!   decimal equal to the shortest form of the 64-bit floating-point value it reads as. Exit
//!   status 0 prints ``step `ID` output passed its checks``. Exit status 1 prints one
//!   `ID: CODE: DETAIL` line per defect on standard error. Exit status 3 prints the same lines
//!   when a build's only defects come from an empty scenario list for committed work, as
//!   described under contract 10. Exit status 4 prints the same lines when, from contract 48, every
//!   defect of a check-and-repair output is about the evaluation's own output: `output-not-json`,
//!   `evidence-missing`, `schema-invalid`, `generated-value-seen`, `evaluation-file-missing`, or
//!   `package-record-missing`, and when, from contract 61, every defect of a test-client-view
//!   output is about its own output, as described under that contract. Exit status 5 prints the
//!   same lines when a defect is one only a new version of a run input fixes, such as
//!   `target-base-unresolved`, and prints each such input's name, such as `target-base`, on its
//!   own line of standard output. Exit status 6 prints the same lines when every defect is that
//!   this machine can't provision the build image a task runs in, such as when the input cache
//!   lacks a locked crate (`environment-unprovisioned`); with any other defect the check exits as
//!   it would for that one. Exit status 2 is a usage or file error.
//!
//!   `--contract` names the version of the step contract the workflow's validation asks for.
//!   The service-build workflow passes `--contract 56` to every step, the official-integration
//!   workflow `--contract 62`, the version-update workflow `--contract 22`, and the pr-review
//!   workflow `--contract 44`. A validation that passes none is checked under contract 1, which
//!   holds a step to the base fields and rules and not to the fields and rules a later contract
//!   adds.
//!
//!   From contract 4, build-the-fake returns `base`, the commit its build started from, and
//!   every file its commit changed since `base` lies in the paths the registry lists for the
//!   service the scenarios describe, or matches a shared path: a file any service build may
//!   change. From contract 25 the shared paths are the registry's `shared` list and `--shared`
//!   is refused; an earlier contract reads each `--shared PATH`. A path is a repository-relative
//!   file, or a directory followed by `/**`. The commit may also change the crate table of
//!   `docs/architecture.md`, and nothing else on that page, and the entries of the service's own
//!   suites in `xtask/src/acceptance_suite.rs` and `.github/workflows/ci-acceptance.yml`.
//!   Contract 4 also requires select-scope to list the Portal pages the build adds in
//!   `portal_pages`, and discover-behavior to list each client's documentation pages in
//!   `documentation`.
//!
//!   From contract 5, discover-behavior records each credential form the pinned clients send in
//!   `credential_forms`, and the scenarios send each form or list it as unsupported. From
//!   contract 5 the scenarios also pass the pack validator acceptance runs. A run that started
//!   under contract 4 or earlier is not asked for either.
//!
//!   From contract 6, write-service-docs records in `setup` the literal variable assignments its
//!   demonstrations run with, each for a variable a demonstration expands, and the `replay-demonstrations` step compares the page's demonstrations with
//!   what the accepted build printed when they were replayed: the replay ran the image the
//!   acceptance report accepted, under the recorded setup, and each command the page shows in a
//!   `console` block exited 0 and printed the output the page shows. A run that started under
//!   contract 5 or earlier has no replay step.
//!
//!   From contract 7, each locked or required scenario's client is a release the scope selected,
//!   so the scenarios check needs `--input select-scope` and reports `input-missing` without it,
//!   and each source of an answer to the build's route back is an `https://` URL or a file in
//!   the repository. A run that started under contract 6 or earlier keeps the senders and answer
//!   sources its check accepted.
//!
//!   From contract 8, a rerun of write-and-validate-scenarios reads the set it replaces as
//!   `--input write-and-validate-scenarios FILE`, `none` on a first run, and keeps its coverage:
//!   every scope item each prior required scenario covered at its API version, and every
//!   operation and requirement it covered together, is covered by a required scenario of the new
//!   set, or the prior scenario has a `dropped` entry with why and the sources, or the item, or
//!   the scenario's credential form, has an `unsupported` entry. A lost unit fails
//!   `scenario-dropped`, or `scenario-narrowed` when the scenario's ID remains, and a `dropped`
//!   entry naming no prior scenario fails `dropped-unknown`. A run that started under contract 7
//!   or earlier regenerates its scenarios without this comparison.
//!
//!   From contract 11, discover-behavior lists in `transports` every transport each analyzed
//!   client can use on each plane, each call shape travels over a transport its client lists,
//!   and each scope operation this service answers travels over a transport some analyzed client
//!   lists for its plane. A run that started under contract 10 or earlier is not asked for them.
//!
//!   From contract 12, each write-and-validate-scenarios case covers each scope operation this
//!   service answers at an API version the scope's `api_version` lists for it, and fails
//!   `api-version-undeclared` at any other. A case's `api_version` lists each version it sends,
//!   separated by commas, or is `omitted` alone, and fails `api-version-malformed` with an empty
//!   entry or `omitted` in a list. A negative case that shows the service refuses a
//!   version instead names it in `refused_api_version`, and fails `api-version-refusal-invalid`
//!   when it isn't negative, doesn't send it, or covers an operation the scope lists at it. A run
//!   that started under contract 11 or earlier accepts any version, as its scope could list only
//!   one. A rerun compares a prior case's coverage at each version it lists, so reordering the
//!   list or splitting it across scenarios keeps the coverage; a run that started under
//!   contract 11 or earlier compares the whole `api_version` as one version. From contract 12
//!   the version-update exercise-candidate check also proves a scenario at a candidate API
//!   version when any version its traced case lists is one, and fails a traced list with an
//!   empty entry or `omitted` in it as `api-version-malformed`; a run that started under
//!   contract 11 or earlier compares the whole `api_version`.
//!
//!   From contract 10, a build-the-fake output whose `scenarios` list is empty, whose `commit` is
//!   the repository's `HEAD`, whose package passed, and whose only other defects are the
//!   scenarios the empty list leaves out also reports `scenarios-unlisted` and exits 3, so the
//!   runner asks the build once for the list that describes its committed work instead of
//!   counting a failed attempt. A run that started under an earlier contract exits 1 for that
//!   output.
//!
//!   From contract 9, a step that routes back accepts a question result: the output
//!   `agent-dispatch` writes when the agent's reply ends by asking the operator a question,
//!   `{"reply_question": Q, ...}` with the same question asked at one of the step's route-back
//!   pointers, such as `/needs_evidence/select-scope`. Any other shape fails as
//!   `question-unroutable`. A step with no route back has no one to ask, so under every
//!   contract its question result fails as `reply-asks-question` and tells the agent to decide
//!   from the step's inputs. A question that a step it routes back to already answered, or
//!   recorded as a gap, in the input the check reads for that step fails as
//!   `reply-asks-question`, naming the question and what that step found. The same holds for
//!   each structured question in a step's route-back pointers, such as a scenarios or build
//!   result's `needs_evidence`, so a settled question isn't routed back again. Under contract 8 or
//!   earlier every question result fails as `reply-asks-question` with the question, as the reply
//!   failed before. The build's check reads `--input select-scope` and `--input
//!   discover-behavior` for this rule, and the scenarios check already reads both.
//!
//!   From contract 13, acceptance runs inside the CI build image unless
//!   `DOUBLE_ACCEPTANCE_HOST_CARGO=1` opts out: the acceptance and replay modes pass the
//!   `acceptance` check `--build-image`. A run on an earlier contract keeps the host's cargo
//!   unless `DOUBLE_ACCEPTANCE_BUILD_IMAGE=1` opts it in, which changes only where cargo runs.
//!   Setting both variables exits 2. `DOUBLE_ACCEPTANCE_DISABLE_SELINUX_LABELS=1` makes both
//!   modes also pass `--disable-selinux-labels`, for a host whose `SELinux` denies the run
//!   harness the engine socket.
//!
//!   From contract 14, `cargo xtask coverage --check`, which the build-the-fake check runs for a
//!   service with a `spec` pin or a build that changes `docs/services.md`, and the
//!   write-service-docs check runs when the service's page has an operations table or
//!   `docs/services.md` has the coverage table, or the build's commit had either, runs inside the
//!   same build image unless `DOUBLE_PROMPTS_HOST_CARGO=1` opts out. When a finding's remedy refreshes
//!   the snapshot or writes the operations table, the check carries it out in that image, and the
//!   finding tells the build to commit the changes it left. The task reads the image's clone of
//!   the committed `HEAD`, so the finding stays until they are committed. A run on an earlier
//!   contract keeps the host's cargo and the task's own remedies, unless
//!   `DOUBLE_PROMPTS_BUILD_IMAGE=1` opts it in, which runs the task in the build image under any
//!   contract, including a run with no `--contract`. Setting both variables is an error.
//!
//!   From contract 14 the write-service-docs check also runs `cargo xtask lint-content`, in the
//!   same build image and in its clone of the committed `HEAD`, and fails with `content-lint`
//!   when the committed tree breaks a content rule, so the docs agent never runs it itself.
//!   `DOUBLE_PROMPTS_HOST_CARGO=1` runs it with the host's cargo in the worktree instead.
//!
//!   From contract 15, publish-results records discovery's transport inventory in `transports`,
//!   and the check takes discover-behavior as an input to compare them. A run that started under
//!   contract 14 or earlier passes no discovery to publication and is not asked for it.
//!
//!   From contract 16, select-scope gives each operation this service answers over a protocol
//!   other than HTTP its protocol's public `contract`, and discover-behavior serves or records
//!   under `left_out` each transport variant an analyzed client lists. A run that started under
//!   contract 15 or earlier is not asked for either.
//!
//!   From contract 17, build-the-fake lists a listener for each protocol other than HTTP that an
//!   implemented scenario speaks, and names the runner for each scenario over a mounted file
//!   system or a block device. From contract 17 until contract 53, a protocol whose every
//!   operation the service answers sets `served_in` needs no listener. A run that started under
//!   contract 16 or earlier is not asked for them.
//!
//!   From contract 18, build-the-fake fails `commit-trailers-split` for each non-merge commit
//!   from `base` to `commit` whose message names a co-author in a `Co-authored-by` line that
//!   `git interpret-trailers --parse` doesn't read as a trailer, as when a blank line splits the
//!   lines into two paragraphs. A co-author that the body repeats and the final block lists
//!   passes.
//!
//!   From contract 20, an agent step's prompt gives the agent its step check as `{check}` to run on
//!   a draft before it replies. `--draft` makes the check skip what builds crates or needs the
//!   build image: write-service-docs' `cargo xtask coverage --check` and `cargo xtask
//!   lint-content`, and build-the-fake's `cargo xtask coverage --check` and, from contract 27,
//!   its package build. For build-protocol-crates it runs the checks that read only Git and
//!   stops before the first Cargo step, so the crate build and the dependency policy are left
//!   out. It reports every other defect the full check reports, prints one
//!   `ID: skipped: NAME: WHY` line on standard output for each check it left out, and never
//!   starts the build image or the host's cargo. A draft that passes is not a verdict: the
//!   runner's check after the reply, without `--draft`, decides.
//!
//!   From contract 21, the `register-service` command step registers a new service before its
//!   build, and build-the-fake starts from the commit `--input register-service FILE` gives
//!   rather than the protocol crates' commit, failing `input-missing` without it. A run that
//!   started under contract 20 or earlier has no registration step and keeps the protocol
//!   crates' commit as its base.
//!
//!   From contract 22, the contract that routes the service build by the recorded outcome, the
//!   check refuses a number in the output that doesn't read exactly. A written scenario locks
//!   from an authorized reference run only with the expected result the passing runs record for
//!   it in `answers`, every run counted whatever its order, and cites that run's ID, date, and
//!   artifact. The official result holds the case of each required scenario that didn't pass in
//!   `cases`; the client test lists each operation select-package marks unsupported as a
//!   limitation, and never lists a scenario that passed or an item one covers; and the returned
//!   result lists each such operation in `unsupported`. A run on an earlier contract keeps the
//!   outputs its check accepted: the first authorized run that passed a case locks it as `azure`
//!   citing that authorization, else the first run with no result holds it, an official result
//!   needs no `cases`, and the check compares numbers as they read.
//!
//!   A check-and-repair output a run retains cites only files that attempt wrote under the
//!   run's folder, relative to the state directory: each scenario's `artifact`, failing
//!   `evaluation-file-missing` or `evaluation-file-stale`, and `package.record`, failing
//!   `package-record-missing` or `package-record-stale`. From contract 26, `package.record` is
//!   required.
//!
//!   From contract 27, the build-the-fake check builds the package and runs its tests itself
//!   with `cargo test --workspace --locked`, in the build image's clone of the committed `HEAD`,
//!   with no network, the same image the coverage task runs in.
//!   [The factory guide](https://github.com/Azure/double/blob/main/docs/factory/README.md#prompts-check-rules)
//!   says when the check runs a failed command again and which output `package-failed`
//!   reports. The build's `package.result` doesn't pass or fail the step, and
//!   a build whose commit isn't the working directory's `HEAD` fails `package-failed`. The check
//!   skips the package during a review, or while a question waits for a scenario that exists
//!   and that the build leaves not implemented. `DOUBLE_PROMPTS_HOST_CARGO=1` runs the command
//!   with the host's cargo in the worktree instead. A run that started under contract 26 or
//!   earlier fails `package-failed` when the build records a failed package, under the same
//!   exceptions. `--draft` leaves the package build out and lists it as skipped.
//!
//!   From contract 53, build-protocol-crates names the protocols it implemented or reused in
//!   `protocols` instead of listing crates in `crates`, and the protocol registry,
//!   `factory/protocols.yaml`, records each protocol's `runtime`, what it `requires`, and its
//!   `implementation` path. The check reads the registry at the step's `base` and `commit`: each
//!   needed protocol has an entry at `commit` whose implementation exists there and lies where its
//!   runtime puts it, under `crates/` for `server` and `portal/protocols/` for `browser`, and a
//!   `new` server protocol's is a crate directory `crates/<name>`; the step keeps every entry
//!   `base` has and adds only the protocols it lists as `new`. It changes only those
//!   implementations, the registry, the workspace files and the crate table of
//!   `docs/architecture.md`, and Cargo checks only the crates among them. build-the-fake needs a
//!   listener for each spoken protocol whose entry requires a `listener`, read from the registry
//!   at its `commit`, and fails `listener-not-required` for one whose entry doesn't. When a listed
//!   protocol runs in the browser, the build may also change its service's own portal module,
//!   `portal/extensions/<short>/`, its built files in `portal/extensions/modules/<short>/`, and
//!   its test, `portal/extensions/tests/<short>.test.mjs`. select-scope rejects `served_in`.
//!   A run that started under contract 52 or earlier keeps `crates`, a crate for every protocol
//!   other than HTTP, and a listener for every one with a default port, except, from contract 16,
//!   a protocol whose every answered operation sets `served_in`.
//!
//!   From contract 56, select-scope fails `matrix-wording` when the text the coverage matrix
//!   copies breaks a content wording rule of `cargo xtask lint-content`: the `experience`,
//!   `tradeoffs`, and `sources` of each experience whose `choice` is `not-emulated`, each alone
//!   and in the matrix row made from them.
//!
//!   A test-client-view output a run retains cites, as each scenario's `artifact`, only files
//!   that attempt wrote in the run's `client-view` folder, failing `client-file-missing` or
//!   `client-file-stale`. When select-package pins a container image, expose-controls and
//!   test-client-view fail `commands-empty` for an empty `commands`.
//!
//!   From contract 57, expose-controls names the acceptance `suite`, and the runner-owned
//!   `run-client-tests` step runs the clients with `--run-client-tests`. Its check fails
//!   `product-mismatch` for a report whose `product` isn't the pinned image by digest,
//!   `client-run-missing` for a report with no run ID or no scenario a client runner reported,
//!   `client-untested` for a released client of the scope, at its version, that no scenario's
//!   `runner` reports running, and, in a run, `client-report-missing` or `client-report-changed`
//!   when the report kept at `runs/<run>/client-view/client-tests.json` is gone or differs from
//!   the output.
//!   test-client-view reads `--input run-client-tests FILE`, failing `input-missing` without it:
//!   each scenario cites that kept report as its `artifact`, failing `client-report-uncited`,
//!   the kept report still equals the input, failing `client-report-missing` or
//!   `client-report-changed`, and each scenario's outcome is the report's, failing
//!   `client-outcome-mismatch`, each scenario's client is a released client the scope pins at
//!   the version the report's `runner` observed for it, failing `client-runner-mismatch`, or
//!   `client-scenario-unreported` for a scenario the report lacks or marks missing. A run on contract 56 or earlier keeps the per-file rule above.
//!
//!   From contract 58, expose-controls reads its `suite`, a repository path, with the acceptance
//!   check's suite parser and the specification pack the suite cites with the pack validator,
//!   failing `suite-invalid` with the suite's path and the parser's reason, or `pack-invalid`
//!   with the pack's path and the validator's reason, before `run-client-tests` starts.
//!
//!   From contract 59, expose-controls may list in `unserved` a scope client whose operations
//!   select-package marks all unsupported, with those operations, and `run-client-tests` needs
//!   no scenario that client ran. An entry naming a client the scope doesn't pin, an operation
//!   outside the scope, or one the package serves fails `unserved-invalid`, and its client
//!   still needs a scenario it ran.
//!
//!   From contract 60, `run-client-tests` fails `case-error-missing` for a failed case whose
//!   `detail` is empty or one word, such as an exception's type name, and test-client-view's
//!   `scenario-failed` finding quotes the error the report's case recorded: on one line, with
//!   words that look like credentials redacted, and cut at 400 characters.
//!
//!   From contract 61, a test-client-view output whose every defect only that output decides,
//!   given its inputs and the kept report, exits 4, so the workflow returns it to
//!   test-client-view rather than to expose-controls; `official::OWN_OUTPUT` lists those defects.
//!   A scenario whose runner reports no client the scope pins at its version fails
//!   `client-run-unpinned`, which only another client run corrects. At every contract,
//!   `client-runner-mismatch` names the packages a scenario's runner reports when none is the
//!   case's client, and a `client-report-uncited` citation built from the report's own `run`,
//!   the acceptance run's ID, says so.
//!
//!   An input named `use-case` is the run's use case as markdown text, an input named `service` is
//!   the build request as text, and an input named `target-base` is text whose first line names
//!   the commit the build starts from; every other input is
//!   JSON. An input whose file is `none` is absent, as the runner passes the output of a step that
//!   routes back when no route back is active, and so is an input with an empty path, as the runner
//!   passes for an optional input whose step the run didn't take. When build-the-fake or, from
//!   contract 9, write-and-validate-scenarios routed back to select-scope or discover-behavior,
//!   that step's check reads the asking step as `--input build-the-fake FILE` or `--input
//!   write-and-validate-scenarios FILE`, and its `evidence_answers` answer each question that step
//!   asked it, or record a gap, with the sources read, from contract 7 each an `https://` URL or a
//!   file in the repository. The check also reads the step's earlier result as `--input STEP FILE`,
//!   and fails a reply that changes any of its fields other than `evidence_answers` and `gaps`.
//!   From contract 28, when the workflow routes discover-behavior back to select-scope at
//!   `/needs_evidence/select-scope`, discovery may ask scope there about a dependency library in
//!   scope that sends no requests, naming it in `client`, instead of analyzing it, and the
//!   select-scope check reads discovery as `--input discover-behavior FILE`: scope answers each
//!   question and may drop the clients discovery named from `clients`, and no other client. A
//!   named client stays, and a drop fails as `client-kept` and an ask as `client-unanalyzed`,
//!   when the fake issues tokens, since the token validator stays a client, when discovery
//!   records a credential form it sends, or when no client discovery analyzed lists it in
//!   `dependencies`. A question discovery's reply ends with has no route back and fails as
//!   `reply-asks-question`. A run on contract 27 or earlier keeps its verdicts: a discovery
//!   result with `needs_evidence` fails the schema, and every scope client it leaves out fails as
//!   `client-unanalyzed`.
//!   From contract 38, the build serves its operations without startup credentials: each Rust
//!   line its commit adds outside tests that reads the process environment or command line
//!   fails as `environment-read`, and each constant or static it adds that holds key material,
//!   a key, secret, or password name with a base64 literal or a connection string with a key
//!   field, fails as `credential-constant`. A key an official emulator's publisher documents,
//!   such as Azurite's, passes when a comment directly above it cites the publisher's page, and
//!   fails as `credential-uncited` without one. A file in a `tests` folder, named `tests.rs`, or
//!   marked `#![cfg(test)]`, and an inline item a `#[cfg(test)]` marks, belong to tests. A run on
//!   a contract before 38 isn't asked.
//!   From contract 43, build-the-fake may route a defect in a locked scenario's comparison back to
//!   write-and-validate-scenarios at `/needs_evidence/write-and-validate-scenarios`, naming the
//!   scenarios, the assertion, the actual and expected values, and the sources; a run on an
//!   earlier contract fails such a result as `driver-defect-unrouted`. The scenarios step's check
//!   reads the build as `--input build-the-fake FILE`, and its `evidence_answers` answer each
//!   defect or record a gap, with located sources, as `question-unanswered` and `answer-unsourced`
//!   say. A reply differs from the set it replaces only in the `comparison_rules` of a case a
//!   defect names, and in its `expected_result` when an answer to that defect cites a source
//!   (`expected-result-uncited`); any other change to a case, and a removed, added or renamed
//!   case, fails as `driver-case-changed`.
//!   From contract 48, a check-and-repair output whose every defect is one of the six exit-status-4 codes listed under `--output`
//!   exits with status 4, and the runner checks the step again, spending its own attempts, instead
//!   of sending the build back. Any other defect, `package-failed`, `scenario-failed`,
//!   `scenario-unevaluated`, `unknown-scenario`, `evaluation-file-stale`,
//!   `package-record-stale`, or, from contract 51, `repair-open`, keeps exit status 1 and the build.
//!
//!   From contract 42, write-service-docs reconciles the page with the guides, the Markdown files
//!   directly under `docs/` other than `docs/services.md`. A claim names the service when it holds
//!   a registry form of the service or its provider crate outside link targets and URLs. A guide
//!   section the page links or whose heading names the service, whose text before its first
//!   subsection names a pinned client with its version, fails
//!   `guide-setting-unmentioned: VAR (PATH#ANCHOR)` for each environment variable it shows as a
//!   setting that the page neither names nor reaches by a link to that section. When the build
//!   implements a scenario, a guide line with a claim that says `501`, `no provider`,
//!   `without a provider`, `no route`, `serves no`, or `unserved`, other than of an unknown or
//!   unrouted path or a request-log status filter, fails `guide-stale: PATH:LINE` when the claim
//!   names a request path of the scope's operations, or names no request path and names the
//!   service or lies in a section whose heading names it. From the build's commit, a guide change
//!   outside the text about the service there, or a new guide file, fails
//!   `guide-edit-outside: PATH:LINE`. A run on a contract before 42 isn't asked.
//!   From contract 44, a review whose result is `ready for maintainer review` without the
//!   maintainer line before its report's first table, or `no problems found` with it, fails
//!   `review-maintainer`. A run on a contract before 44 isn't asked.
//!   From contract 52, the official integration's return-result step and the service build's call
//!   steps take the integration's result only as a commit: with the run's `target-base` as input,
//!   a result whose `base` isn't the target base's commit fails `base-mismatch`, one whose
//!   `commit` is its base or doesn't add or change a file it lists in `tests` or `documentation`
//!   fails `integration-uncommitted`, and one whose service worktree isn't at `commit` with
//!   nothing uncommitted fails `worktree-unchecked`. A `commit` that doesn't descend from `base`
//!   fails `commit-not-descendant`, a target base Git can't resolve `target-base-unresolved`, and
//!   commits Git can't compare `diff-failed`. Return-result also fails
//!   `integration-uncommitted` for a file expose-controls lists in `files`. It retries such a
//!   result, so it doesn't reach the call step, which has one attempt. A result the run already
//!   accepted, which `runner revalidate` checks again, isn't held to the worktree, since later
//!   steps commit on it. Under the `both` outcome build-protocol-crates reads
//!   `--input integrate-before-double FILE` and starts from that result's `commit` instead of the
//!   target base.
//!   From contract 54, the build may remove its own service from the table under Not Emulated in
//!   `docs/services.md`. A run on a contract before 54 that does fails `table-not-owned`.
//!   With the `service` input, select-scope records the outcome the request's `Outcome:` line names
//!   for a service with an official implementation, or holds the run until the request names one
//!   clearly; without it, select-scope records only what a workflow from before outcomes routes.
//!   With the `integrate-before-double` input, the scenarios take over each required scenario the
//!   official implementation didn't pass, and publish-results reports that result as `official`.
//!   From contract 51, an evaluation that records a repair for the builder fails as `repair-open`,
//!   one line for each such repair with its role, defect, the design principle or value it breaks,
//!   and evidence, so the run returns to the build with them instead of reaching acceptance. A
//!   repair with no `principle` passes. The runner returns an evaluation only for
//!   defects in its own output and gives every other failure to the agent of the step its failure
//!   transition names, the builder, so only a repair for the builder fails; one for any other role
//!   passes rather than loop on a build that can't make it. A comparison stricter than its
//!   expected result needs is a repair for the builder too, which sends it back to the scenarios
//!   step. What the build can't do, such as a change to the scope, a benchmark on dedicated
//!   hardware, or a maintainer's decision, goes in the evaluation's `follow_ups`, which doesn't
//!   fail it, and the publish-results check reads the evaluation as `--input check-and-repair
//!   FILE` and fails each follow-up its result leaves out of `follow_ups` or changes, and each
//!   repair for another role, or with no `principle`, without a follow-up of its own whose `item`
//!   is its `defect` and whose `source` is its `evidence`, as `follow-up-dropped`. A run on a
//!   contract before 51 passes an evaluation whatever repairs it records, and its publish-results
//!   check reads no evaluation, so a workflow pinned to 48 that passes no `--input
//!   check-and-repair` still publishes.
//! - `prompts --run-acceptance --evaluation FILE [--contract N]` runs the `acceptance` check on the image and
//!   suite the evaluation step recorded, prints the report, and exits with the check's status.
//! - `prompts --run-client-tests --input select-package FILE --input expose-controls FILE
//!   [--contract N]` runs the released clients of the suite the controls name against the
//!   emulator image the package selection pinned, by digest, through the `acceptance` check with
//!   its control run. It keeps the report at `client-view/client-tests.json` in the folder of
//!   the run that retains the package selection, prints it, and exits 0 whether or not the
//!   scenarios passed. A report counts as a run only with a run ID and a scenario a client
//!   runner reported. When the clients can't run, it leaves no report, prints nothing, says
//!   `the client tests didn't run` and why on standard error, and exits 2.
//! - `prompts --replay-demonstrations --docs FILE --evaluation FILE --acceptance FILE
//!   [--contract N]` replays the demonstrations of the page the docs output names, read from the working directory, on the
//!   image the acceptance report accepted with the suite the evaluation recorded. It runs the
//!   `acceptance` check's `--replay` mode, prints the transcript, and exits with its status.
//! - `prompts --coverage-matrix [--contract N] --input NAME FILE... [--details ROW]...` prints a
//!   service page's coverage matrix, generated from the `select-scope`, `discover-behavior`,
//!   `write-and-validate-scenarios`, `build-the-fake`, and `run-acceptance` outputs, in the
//!   layout of contract `N`, the version the run's write-service-docs validation passes, or of
//!   contract 1 when none is given: from contract 16 a service that speaks a protocol other than
//!   HTTP gets one table per protocol. Each
//!   `--details` names a row, by its first cell without code marks, whose evidence cell links to
//!   the page's `Coverage details` table. A provider resolves through
//!   `docs/services/services.yaml` in the working directory; an unregistered one prints
//!   `write-service-docs: provider-unregistered: OPERATION: PROVIDER` on standard error and
//!   exits 1, as a `--details` row the matrix doesn't have prints `details-row-unknown`. Exit
//!   status 2 is a usage or file error.
//! - `prompts --provided-operations --input select-scope FILE` prints each scope operation that
//!   has a `provided_by`, one per line as `NAME: provided by SHORT`, with the provider's short
//!   name from `docs/services/services.yaml` in the working directory, or `none` when the scope
//!   has no such operation. Discovery's prompt from contract 19 tells the agent to run it and to
//!   record every listed operation under `external_operations` or `dependencies`. Exit status 2
//!   is a usage or file error.
//! - `prompts --copy-input --input NAME FILE` prints `FILE` as it is. The pr-review workflow's
//!   `check-input` command step runs it, so the step's check holds the `pull-request` input to
//!   its schema before an agent runs. Exit status 2 is a usage or file error.
//! - `prompts --draft-flaky-test-issues --input build-the-fake FILE` prints the step output: a
//!   draft issue for each flaky test that a build check reported, read from the record of the run
//!   that retains `FILE`. It files nothing. Exit status 2 is a usage or file error.
//! - `prompts --register-service --input select-scope FILE --input build-protocol-crates FILE`
//!   registers the scope's service in the repository whose root is the working directory, which
//!   is at the protocol crates' commit and clean. For a service `docs/services/services.yaml`
//!   doesn't serve, it appends the entry, adds and links the provider crate with a declaration
//!   that serves no route, adds the empty executable test module, commits those files, and
//!   prints the step output with the new commit. A service the registry already serves gets no
//!   commit when its entry lists `tests/acceptance/<short>/**`, and otherwise a commit that adds
//!   that one path; one an earlier run registered gets that run's commit. The step's check fails
//!   `acceptance-unowned` for an entry without that path. Exit status 1 prints one
//!   `register-service: CODE: DETAIL` line per reason it refuses, such as `name-taken`, or
//!   `short-invalid` for a short name whose test module would start with a digit or be a Rust
//!   keyword, and writes nothing. Exit status 2 is a usage, file, or Git error; a commit that
//!   fails leaves the working tree as it was.
//! - `prompts --xtask-coverage [--check | --refresh]` runs `cargo xtask coverage`, for a
//!   maintainer rather than an agent's step, in the repository that holds the working directory, inside the pinned build image unless
//!   `DOUBLE_PROMPTS_HOST_CARGO=1` opts out, prints what it prints, and exits with its status.
//!   Setting `DOUBLE_PROMPTS_BUILD_IMAGE=1` too is an error.
//!   `--check` writes nothing and has no network; the write mode and `--refresh` may write only
//!   `docs/services` and `docs/services.md`, and only `--refresh`, which reads the pinned
//!   specifications, reaches the network.
//! - `prompts --service-links DIR` checks the service folders in `DIR`, normally
//!   `docs/services` at the top of a published stack: the registry `DIR/services.yaml` names no
//!   service twice, each folder is a registered service's and holds its root page `README.md`,
//!   no page lies beside the folders, and every relative link in the folder's pages resolves
//!   to a file and to the heading its fragment names. Exit status 1
//!   prints one `service-links: CODE: DETAIL` line per defect.
//! - `prompts --target-base-update --from FILE --to FILE` checks that the commit whose full ID
//!   is the first line of `--to`, blank lines aside, may replace the one `--from` names as the
//!   target base of a run in progress, in the repository whose root is the working directory.
//!   The update must descend from the recorded base and change only the paths in `ALLOWED` in
//!   `update.rs`, the newer files that the procedure for a run in progress in
//!   `docs/factory/README.md` lists. Exit status 1 prints one
//!   `target-base-update: CODE: DETAIL` line per defect: `target-base-not-commit` when the
//!   first line of `--from` or `--to` isn't a commit's full ID, such as a branch name or an
//!   annotated tag's ID, `target-base-unresolved`, `update-not-descendant`, or
//!   `path-not-factory` for each other path the update changes. With `--before-build`
//!   and a run's `--state` and `--run` in place of `--from`, the update may change any path, and
//!   the check instead requires what `update.rs` says, from the run's record, its working
//!   directory, and the official repository: `run-not-stopped`, `outcome-not-double`,
//!   `update-not-later`, `work-above-base`, `worktree-changed` for each changed path, or
//!   `update-not-on-main`. `--target` is the branch the operator says the run's change targets,
//!   which the record doesn't hold, and any branch but `main` is `target-not-main`. With
//!   `--blocked-on-target-base` and a run's `--state` and `--run` in place of `--from`, the run's
//!   record must show it blocked with cause `missing-input` on `target-base`
//!   (`run-not-blocked-on-target-base`), and the update may change any path but must be another
//!   commit (`update-not-later`). It prints each path the update changes.
//!   Exit status 2 is a usage, file, or Git error.
mod coverage;
mod crates;
mod credentials;
#[path = "../../../runner/src/run/digest.rs"]
mod digest;
mod docs;
mod driver;
mod external;
mod flaky;
mod forms;
mod guides;
mod issues;
mod late;
#[path = "../../acceptance/src/link_local.rs"]
mod link_local;
mod listeners;
mod lists;
mod maintainer;
mod markdown;
mod numbers;
mod official;
mod operations;
mod outcome;
mod pins;
mod proof;
mod protocols;
mod provided;
mod question;
mod record;
mod register;
mod registry;
mod rerun;
mod review;
mod run;
mod scenarios;
mod schema;
mod scope;
#[path = "../../acceptance/src/setup.rs"]
mod setup;
#[path = "../../../../xtask/src/guide_check/shown.rs"]
mod shown;
mod sources;
#[path = "../../acceptance/src/suite.rs"]
#[expect(
    dead_code,
    reason = "expose-controls reads a suite only to check it, so the fields and methods the \
              acceptance check runs with go unused here"
)]
mod suite;
mod trailers;
mod transports;
mod update;
mod usecase;
mod version;
mod workflow;

use registry::Registry;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str =
    "usage: prompts --workflow FILE --step ID --output FILE [--contract N] [--input NAME FILE]...
                [--shared PATH]... [--draft]
       prompts --run-acceptance --evaluation FILE [--contract N]
       prompts --run-client-tests --input select-package FILE --input expose-controls FILE
                [--contract N]
       prompts --replay-demonstrations --docs FILE --evaluation FILE --acceptance FILE
                [--contract N]
       prompts --coverage-matrix [--contract N] --input NAME FILE... [--details ROW]...
       prompts --provided-operations --input select-scope FILE
       prompts --copy-input --input NAME FILE
       prompts --draft-flaky-test-issues --input build-the-fake FILE
       prompts --register-service --input select-scope FILE --input build-protocol-crates FILE
                [--contract N]
       prompts --service-links DIR
       prompts --target-base-update --from FILE --to FILE
       prompts --target-base-update --before-build --target BRANCH --state DIR --run RUN
                --to FILE
       prompts --target-base-update --blocked-on-target-base --state DIR --run RUN --to FILE
       prompts --xtask-coverage [--check | --refresh]";

/// One defect in a step's output: a stable code and what it concerns.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Defect {
    pub(crate) code: &'static str,
    pub(crate) detail: String,
}

/// A defect with `code` about `detail`.
pub(crate) fn defect(code: &'static str, detail: impl Into<String>) -> Defect {
    Defect {
        code,
        detail: detail.into(),
    }
}

/// The step contract that routes the service build by the recorded outcome, and from which the
/// check holds the official result's cases, reference answers, and exact numbers.
pub(crate) const ROUTING: u8 = 22;

/// The step contract from which a check-and-repair failure whose findings are all about the
/// evaluation's own output exits with [`OWN_OUTPUT`], so the runner checks the step again instead
/// of sending the build back.
const OWN_OUTPUT_FROM: u8 = 48;

/// The exit status that says every finding is about the output itself.
const OWN_OUTPUT: u8 = 4;

/// The findings of a check-and-repair output that are about the evaluation's own output: the
/// output isn't JSON, doesn't match its schema or lacks a required property, reuses a value the
/// scenarios hold, or cites a file the attempt didn't write or names no package record. Every
/// other finding keeps the existing route to the build. `scenario-failed` and `package-failed`
/// name defects in the build; the rest, such as a scenario the evaluation left out and a file
/// from an earlier attempt, are outside the codes issue 1042 names and stay on that route until
/// a run shows they need a retry.
const OWN_OUTPUT_CODES: [&str; 6] = [
    "output-not-json",
    "evidence-missing",
    "schema-invalid",
    "generated-value-seen",
    "evaluation-file-missing",
    "package-record-missing",
];

/// The newest step contract this check knows, [`docs::MATRIX_WORDING`]. Contract 19 adds
/// the list of provided operations to discovery's prompt, contract 20 adds the step check to the
/// prompts of the agent steps, contract 21 registers a new service before its build, contract 22
/// is [`ROUTING`], contract 25 reads the shared files from the registry, contract 26 requires
/// the evaluation to name the record of its own package run, contract 27 has the build-the-fake
/// check build the package and run its tests itself, contract 28,
/// [`scope::CLIENT_ROUTE`], routes a scope client that sends no requests from discovery back to
/// scope, contract 38 fails a build that reads the process environment or holds a credential
/// constant, contract 42, [`guides::FROM`], reconciles the service page with the
/// repository's guides, contract 43, [`driver::FROM`], routes a defect in the locked
/// scenarios' comparison from the build back to the scenarios step, contract 44,
/// [`review::FROM`], holds a review's result to its maintainer line, contract 48,
/// [`OWN_OUTPUT_FROM`], exits with [`OWN_OUTPUT`] for a check-and-repair failure that only
/// names the evaluation's own output, contract 51, [`late::REPAIRS_ROUTE_FROM`], returns an
/// evaluation that records a repair for the builder to the build and carries its follow-ups to
/// the published result, contract 52, [`official::COMMITTED`], takes the official
/// integration only as a commit, contract 53, [`crates::REGISTERED`], records where each
/// protocol is implemented in the protocol registry, contract 54, [`late::NOT_EMULATED`], lets a
/// build remove its own service from the services that aren't emulated, contract 56,
/// [`docs::MATRIX_WORDING`], holds the scope text the coverage matrix copies to the content wording
/// rules, contract 57, [`official::CLIENT_RUN`], runs the official integration's client tests
/// in a runner step whose report the client test classifies, contract 58,
/// [`official::SUITE_CHECKED`], checks the suite and pack those client tests run before the run
/// step starts, and contract 59, [`official::UNSERVED`], exempts from the client-run rule a scope
/// client that the controls list in `unserved` because the official package serves none of its
/// operations, and contract 60, [`official::CLIENT_ERROR`], has a failed client case record its
/// error and brings that error to the repair, and contract 61, [`official::CLIENT_REPAIR`],
/// returns a client test that fails only on its own output to the client test, and contract 62,
/// [`official::REPORT_PATH`], gives the client test the exact path of the kept client report.
const CURRENT: u8 = official::REPORT_PATH;

/// Each defect code that only a new version of a run input fixes, with that input's name. The
/// step's agent can't change an input, so the check exits with [`INPUT_ONLY_STATUS`] and names
/// the input, and the runner stops the step instead of dispatching another attempt.
const INPUT_ONLY: [(&str, &str); 1] = [("target-base-unresolved", "target-base")];

/// The exit status that says some finding needs a new version of a run input.
const INPUT_ONLY_STATUS: u8 = 5;

/// The exit status that says the machine couldn't provision what a task needs, so the output
/// wasn't fully checked. The runner waits for the environment instead of counting an attempt.
const UNPROVISIONED_STATUS: u8 = 6;

/// The steps that route back to select-scope and discover-behavior with questions.
const ASKERS: [&str; 2] = ["write-and-validate-scenarios", "build-the-fake"];

/// The steps whose questions scope and discovery answer under `contract`: the scenarios step
/// routes back from contract 9, and the build under every contract.
fn askers(contract: u8) -> impl Iterator<Item = &'static str> {
    ASKERS
        .into_iter()
        .filter(move |asker| contract >= 9 || *asker == "build-the-fake")
}

/// What the command line asks for.
enum Mode {
    Step {
        workflow: PathBuf,
        step: String,
        output: PathBuf,
        contract: u8,
        inputs: Vec<(String, PathBuf)>,
        shared: Vec<String>,
        draft: bool,
    },
    Acceptance {
        evaluation: PathBuf,
        contract: u8,
    },
    ClientTests {
        package: PathBuf,
        controls: PathBuf,
        contract: u8,
    },
    Replay {
        docs: PathBuf,
        evaluation: PathBuf,
        acceptance: PathBuf,
        contract: u8,
    },
    Matrix {
        inputs: Vec<(String, PathBuf)>,
        details: Vec<String>,
        contract: u8,
    },
    Provided {
        scope: PathBuf,
    },
    Copy {
        file: PathBuf,
    },
    DraftFlakyTestIssues {
        build: PathBuf,
    },
    Register {
        scope: PathBuf,
        crates: PathBuf,
    },
    ServiceLinks {
        dir: PathBuf,
    },
    TargetBaseUpdate {
        from: update::From,
        to: PathBuf,
    },
    XtaskCoverage {
        flag: Option<String>,
    },
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn arguments() -> Result<Mode, String> {
    let mut args = env::args().skip(1);
    let mut flags = std::collections::BTreeMap::new();
    let (mut inputs, mut shared, mut details) = (Vec::new(), Vec::new(), Vec::new());
    let (mut acceptance, mut replay, mut matrix, mut provided) = (false, false, false, false);
    let (mut xtask, mut draft, mut register, mut update) = (false, false, false, false);
    let (mut copy, mut flaky, mut client) = (false, false, false);
    let mut task_flags = Vec::new();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--run-acceptance" => acceptance = true,
            "--run-client-tests" => client = true,
            "--replay-demonstrations" => replay = true,
            "--coverage-matrix" => matrix = true,
            "--provided-operations" => provided = true,
            "--register-service" => register = true,
            "--copy-input" => copy = true,
            "--draft-flaky-test-issues" => flaky = true,
            "--target-base-update" => update = true,
            "--before-build" | "--blocked-on-target-base" => flags.extend([(flag, String::new())]),
            "--xtask-coverage" => xtask = true,
            "--draft" => draft = true,
            "--check" | "--refresh" => task_flags.push(flag),
            "--input" => inputs.push(input_argument(&mut args)?),
            "--details" => details.push(args.next().ok_or("`--details` needs a row")?),
            "--shared" => shared.push(shared_argument(&mut args)?),
            "--workflow" | "--step" | "--output" | "--contract" | "--evaluation"
            | "--service-links" | "--docs" | "--acceptance" | "--from" | "--to" | "--state"
            | "--run" | "--target" => {
                flag_value(&mut flags, &flag, &mut args)?;
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    let command =
        acceptance || replay || matrix || provided || register || update || copy || flaky || client;
    if xtask || !task_flags.is_empty() {
        let modes = command || draft || !flags.is_empty();
        let other = modes || !inputs.is_empty() || !shared.is_empty() || !details.is_empty();
        return xtask_mode(xtask, task_flags, other);
    }
    let links = flags.contains_key("--service-links");
    let contract = if links {
        1
    } else {
        contract(flags.remove("--contract"))?
    };
    let mut take = |flag: &str| flags.remove(flag).ok_or(format!("`{flag}` is required"));
    if (command || links) && (draft || !shared.is_empty()) {
        return Err("`--shared` and `--draft` apply only to a step check".to_owned());
    }
    if !matrix && !details.is_empty() {
        return Err("`--details` applies only to `--coverage-matrix`".to_owned());
    }
    let mode = if update {
        update_mode(&inputs, &mut flags)?
    } else if matrix {
        Mode::Matrix {
            inputs,
            details,
            contract,
        }
    } else if provided {
        provided_mode(&inputs)?
    } else if register {
        register_mode(&inputs)?
    } else if copy {
        copy_mode(&inputs)?
    } else if flaky {
        flaky_mode(&inputs)?
    } else if client {
        client_mode(&inputs, contract)?
    } else if links {
        Mode::ServiceLinks {
            dir: take("--service-links")?.into(),
        }
    } else if replay {
        Mode::Replay {
            docs: take("--docs")?.into(),
            evaluation: take("--evaluation")?.into(),
            acceptance: take("--acceptance")?.into(),
            contract,
        }
    } else if acceptance {
        Mode::Acceptance {
            evaluation: take("--evaluation")?.into(),
            contract,
        }
    } else {
        Mode::Step {
            workflow: take("--workflow")?.into(),
            step: take("--step")?,
            output: take("--output")?.into(),
            contract,
            inputs,
            shared,
            draft,
        }
    };
    unused_flags(&flags, mode)
}

/// The path pattern after `--shared`.
fn shared_argument(args: &mut impl Iterator<Item = String>) -> Result<String, String> {
    let path = args.next().ok_or("`--shared` needs a path")?;
    registry::pattern(&path)?;
    Ok(path)
}

/// Records the value after a flag that takes one, once.
fn flag_value(
    flags: &mut std::collections::BTreeMap<String, String>,
    flag: &str,
    args: &mut impl Iterator<Item = String>,
) -> Result<(), String> {
    let value = args.next().ok_or(format!("`{flag}` needs a value"))?;
    match flags.insert(flag.to_owned(), value) {
        Some(_) => Err(format!("`{flag}` is given twice")),
        None => Ok(()),
    }
}

/// The mode, unless a flag was given that it doesn't use.
fn unused_flags(
    flags: &std::collections::BTreeMap<String, String>,
    mode: Mode,
) -> Result<Mode, String> {
    match flags.keys().next() {
        Some(flag) => Err(format!("`{flag}` doesn't apply here")),
        None => Ok(mode),
    }
}

/// The name and file after `--input`.
fn input_argument(args: &mut impl Iterator<Item = String>) -> Result<(String, PathBuf), String> {
    let name = args.next().ok_or("`--input` needs a name and a file")?;
    let path = args.next().ok_or("`--input` needs a name and a file")?;
    Ok((name, PathBuf::from(path)))
}

/// The `--provided-operations` mode, given only the `select-scope` input.
fn provided_mode(inputs: &[(String, PathBuf)]) -> Result<Mode, String> {
    match inputs {
        [(name, scope)] if name == "select-scope" => Ok(Mode::Provided {
            scope: scope.clone(),
        }),
        _ => Err("`--provided-operations` needs `--input select-scope FILE`".to_owned()),
    }
}

/// The `--copy-input` mode, given one input.
fn copy_mode(inputs: &[(String, PathBuf)]) -> Result<Mode, String> {
    match inputs {
        [(_, file)] => Ok(Mode::Copy { file: file.clone() }),
        _ => Err("`--copy-input` needs one `--input NAME FILE`".to_owned()),
    }
}

/// The `--draft-flaky-test-issues` mode, given only the `build-the-fake` input.
fn flaky_mode(inputs: &[(String, PathBuf)]) -> Result<Mode, String> {
    match inputs {
        [(name, build)] if name == "build-the-fake" => Ok(Mode::DraftFlakyTestIssues {
            build: build.clone(),
        }),
        _ => Err("`--draft-flaky-test-issues` needs `--input build-the-fake FILE`".to_owned()),
    }
}

/// The `--target-base-update` mode, given `--to` and one of `--from`, `--before-build` with
/// `--target`, `--state`, and `--run`, or `--blocked-on-target-base` with `--state` and `--run`,
/// all taken from `flags`, and no input.
fn update_mode(
    inputs: &[(String, PathBuf)],
    flags: &mut std::collections::BTreeMap<String, String>,
) -> Result<Mode, String> {
    if !inputs.is_empty() {
        return Err("`--target-base-update` takes no `--input`".to_owned());
    }
    let mut take = |flag: &str| flags.remove(flag).ok_or(format!("`{flag}` is required"));
    Ok(Mode::TargetBaseUpdate {
        to: take("--to")?.into(),
        from: if take("--before-build").is_ok() {
            update::From::Run {
                target: take("--target")?,
                state: take("--state")?.into(),
                run: take("--run")?,
            }
        } else if take("--blocked-on-target-base").is_ok() {
            update::From::Blocked {
                state: take("--state")?.into(),
                run: take("--run")?,
            }
        } else {
            update::From::File(take("--from")?.into())
        },
    })
}

/// The `--register-service` mode, given only the `select-scope` and `build-protocol-crates`
/// inputs.
fn register_mode(inputs: &[(String, PathBuf)]) -> Result<Mode, String> {
    let find = |name: &str| {
        inputs
            .iter()
            .find(|(given, _)| given == name)
            .map(|(_, path)| path.clone())
    };
    match (find("select-scope"), find("build-protocol-crates")) {
        (Some(scope), Some(crates)) if inputs.len() == 2 => Ok(Mode::Register { scope, crates }),
        _ => Err(
            "`--register-service` needs `--input select-scope FILE` and \
             `--input build-protocol-crates FILE`"
                .to_owned(),
        ),
    }
}

/// The `--run-client-tests` mode, given only the `select-package` and `expose-controls` inputs.
fn client_mode(inputs: &[(String, PathBuf)], contract: u8) -> Result<Mode, String> {
    let find = |name: &str| {
        inputs
            .iter()
            .find(|(given, _)| given == name)
            .map(|(_, path)| path.clone())
    };
    match (find("select-package"), find("expose-controls")) {
        (Some(package), Some(controls)) if inputs.len() == 2 => Ok(Mode::ClientTests {
            package,
            controls,
            contract,
        }),
        _ => Err(
            "`--run-client-tests` needs `--input select-package FILE` and \
             `--input expose-controls FILE`"
                .to_owned(),
        ),
    }
}

/// The contract `given` after `--contract`, or contract 1 when none is given.
fn contract(given: Option<String>) -> Result<u8, String> {
    match given {
        None => Ok(1),
        Some(given) => given
            .parse::<u8>()
            .ok()
            .filter(|n| (1..=CURRENT).contains(n))
            .ok_or(format!(
                "`--contract` is a contract from 1 to {CURRENT}, not `{given}`"
            )),
    }
}

/// The `--xtask-coverage` mode, given with at most one of the task's `flags`, `--check` or
/// `--refresh`, and no `other` mode, input, or value.
fn xtask_mode(xtask: bool, mut flags: Vec<String>, other: bool) -> Result<Mode, String> {
    if !xtask {
        return Err("`--check` and `--refresh` apply only to `--xtask-coverage`".to_owned());
    }
    if other {
        return Err("`--xtask-coverage` takes only `--check` or `--refresh`".to_owned());
    }
    if flags.len() > 1 {
        return Err("give one of `--check` and `--refresh`".to_owned());
    }
    Ok(Mode::XtaskCoverage { flag: flags.pop() })
}

/// Reads a file as one JSON value: an unreadable file is an error, unparsable text a defect.
pub(crate) fn read_json(path: &Path) -> Result<Result<Value, String>, String> {
    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    Ok(serde_json::from_slice(&bytes).map_err(|error| error.to_string()))
}

/// Reads each named input; an input that isn't JSON becomes a defect. The use case, the target
/// base, and the service request are text. An input with an empty path is absent.
fn read_inputs(
    inputs: &[(String, PathBuf)],
    defects: &mut Vec<Defect>,
) -> Result<Vec<(String, Value)>, String> {
    let mut read = Vec::new();
    for (name, path) in inputs {
        if path.as_os_str().is_empty() || path.as_os_str() == "none" {
            continue;
        }
        if name == "use-case" || name == "target-base" || name == "service" {
            let text = fs::read_to_string(path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            read.push((name.clone(), Value::String(text)));
            continue;
        }
        match read_json(path)? {
            Ok(value) => read.push((name.clone(), value)),
            Err(error) => defects.push(defect("input-not-json", format!("{name}: {error}"))),
        }
    }
    Ok(read)
}

/// The schema defects of a step that isn't routed. A contract before
/// [`late::REPAIRS_ROUTE_FROM`] refuses `follow_ups`, because its publish-results check wouldn't
/// hold the published result to them.
fn judge_schema(schema: &Path, output: &Value, contract: u8) -> Result<Vec<Defect>, String> {
    let omitted = (contract < late::REPAIRS_ROUTE_FROM).then_some("follow_ups");
    schema::validate_without(schema, output, contract, omitted)
}

/// A routed step's output under its schema and content checks. A reply to a route back keeps
/// its earlier result, so a defect that result has too, under a check that changed after it
/// passed, stays with it.
fn judge_routed<'v>(
    step: &str,
    schema: &Path,
    output: &Value,
    workflow: &Path,
    contract: u8,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Result<Vec<Defect>, String> {
    // Discovery's questions for scope belong only to a run that routes them back, so any other
    // run's result that asks them fails the schema as it did before the route.
    let omitted = (step == scope::CLIENT_ASKER && !routes_clients(workflow, contract))
        .then_some("needs_evidence");
    let mut judged = schema::validate_without(schema, output, contract, omitted)?;
    judged.extend(routed(step, output, workflow, contract, input)?);
    if let Some(earlier) = input(step) {
        let mut before = schema::validate_without(schema, earlier, contract, omitted)?;
        before.extend(routed(step, earlier, workflow, contract, input)?);
        judged.retain(|found| !before.contains(found));
    }
    Ok(judged)
}

/// The defects in a routed step's clients. In a run that routes discovery back to scope, scope
/// answers discovery's questions and may drop a dependency library discovery asked about, and
/// no client step 2 of its prompt keeps; otherwise the step keeps every earlier client.
fn answer_clients<'v>(
    step: &str,
    output: &Value,
    workflow: &Path,
    contract: u8,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    let discovery = input(scope::CLIENT_ASKER)
        .filter(|_| step == "select-scope" && routes_clients(workflow, contract));
    let mut droppable = Vec::new();
    if let Some(discovery) = discovery {
        defects.extend(scope::answered(
            output,
            Some(discovery),
            step,
            contract >= 7,
        ));
        let (dropped, kept) = scope::dropped(output, discovery, input(step));
        droppable = dropped;
        defects.extend(kept);
    }
    defects.extend(scope::kept(output, input(step), &droppable));
    defects
}

/// The build-protocol-crates rules for `output`, after the `defects` the step's earlier checks
/// found. The crate check reads Git and runs Cargo, so it runs only for a well-formed report with
/// well-formed inputs. From contract 16 the crates follow the public contracts the scope gives,
/// so the scope is a required input.
fn protocol_crates<'v>(
    mut defects: Vec<Defect>,
    output: &Value,
    workflow: &Path,
    contract: u8,
    input: &impl Fn(&str) -> Option<&'v Value>,
    draft: bool,
) -> Vec<Defect> {
    if contract >= 16 && input("select-scope").is_none() {
        defects.push(defect("input-missing", "select-scope"));
        return defects;
    }
    let registered = contract >= crates::REGISTERED;
    defects.extend(crates::shaped(output, registered));
    if defects.is_empty() {
        defects.extend(crates::built(
            output,
            input("discover-behavior"),
            official::crates_base(contract, input),
            input("select-scope").filter(|_| contract >= 16),
            &workflow::root(workflow),
            draft,
            registered,
        ));
    }
    defects
}

/// What [`numbers::exact`] finds in the text of the output file `path`.
fn numbers_as_written(path: &Path) -> Result<Option<Defect>, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    Ok(numbers::exact(&text))
}

/// Checks one step's output under `contract`; the defects, or an error that stops the check.
fn check_step(
    workflow: &Path,
    step: &str,
    output: &Path,
    contract: u8,
    inputs: &[(String, PathBuf)],
    shared: &[String],
    draft: bool,
) -> Result<Vec<Defect>, String> {
    let schema = workflow::output_schema(workflow, step)?;
    let mut defects = Vec::new();
    let retained = output;
    let output = match read_json(output)? {
        Ok(value) => value,
        Err(error) => return Ok(vec![defect("output-not-json", error)]),
    };
    if contract >= ROUTING {
        defects.extend(numbers_as_written(retained)?);
    }
    let read = read_inputs(inputs, &mut defects)?;
    let input = |name: &str| {
        read.iter()
            .find(|(given, _)| given == name)
            .map(|(_, value)| value)
    };
    if let Some(asked) = question::asked(&output, step, workflow, contract, &input)? {
        defects.extend(asked);
        return Ok(defects);
    }
    if !ROUTED.contains(&step) {
        defects.extend(judge_schema(&schema, &output, contract)?);
    }
    defects.extend(question::repeated(
        &output, step, workflow, contract, &input,
    )?);
    let current = contract >= 2;
    match step {
        step if ROUTED.contains(&step) => {
            defects.extend(judge_routed(
                step, &schema, &output, workflow, contract, &input,
            )?);
            for asker in askers(contract) {
                defects.extend(scope::answered(&output, input(asker), step, contract >= 7));
            }
            defects.extend(answer_clients(step, &output, workflow, contract, &input));
        }
        "write-and-validate-scenarios" => {
            defects.extend(write_scenarios(
                &output, workflow, contract, current, &input,
            )?);
        }
        "build-protocol-crates" => {
            defects = protocol_crates(defects, &output, workflow, contract, &input, draft);
        }
        "register-service" => {
            defects.extend(register::check(&output, &workflow::root(workflow), &input));
        }
        "build-the-fake" => {
            defects.extend(build_the_fake(
                &output, workflow, contract, &input, shared, draft,
            )?);
            if contract >= 10 {
                let built = builds_package(&output, contract, &input, draft);
                defects.extend(late::unlisted(&output, workflow, &defects, built));
            }
        }
        "check-and-repair" => defects.extend(judge(&output, retained, workflow, &input, contract)?),
        "run-acceptance" => defects.extend(run_acceptance(&output, retained, &input)),
        "replay-demonstrations" => defects.extend(replay(&output, &input, workflow, contract)),
        step if version::STEPS.contains(&step) => {
            defects.extend(version::check(step, &output, workflow, contract, &input)?);
        }
        step if official::STEPS.contains(&step) => {
            let attempt = record::attempt(retained, step);
            defects.extend(official::check(
                step,
                &output,
                workflow,
                contract,
                &input,
                attempt.as_ref(),
            )?);
        }
        "write-service-docs" => {
            let registry = Registry::load(workflow)?;
            let place = operations::place(contract)?;
            let tasks = (!draft).then_some((place, contract >= operations::BUILD_IMAGE));
            defects.extend(docs::check(
                &registry, &output, workflow, contract, input, tasks,
            ));
            defects.extend(docs::setup(&output, workflow, contract));
        }
        "publish-results" => defects.extend(publish_results(&output, workflow, &input, contract)?),
        "review" => defects.extend(review::check(&output, input("pull-request"), contract)),
        _ => {}
    }
    Ok(defects)
}

/// The `publish-results` rules: the result reports what acceptance and the scenarios show, from
/// contract 15 the transports discovery recorded, under `both` the official result unchanged,
/// and from contract 51 each follow-up the evaluation recorded.
fn publish_results<'v>(
    output: &Value,
    workflow: &Path,
    input: &dyn Fn(&str) -> Option<&'v Value>,
    contract: u8,
) -> Result<Vec<Defect>, String> {
    let mut defects = late::publish(
        output,
        input("write-and-validate-scenarios"),
        input("run-acceptance"),
    );
    let discovery = input("discover-behavior");
    defects.extend(transports::published(contract, output, discovery));
    defects.extend(outcome::published(output, input("integrate-before-double")));
    if contract >= late::REPAIRS_ROUTE_FROM {
        let evaluation = input("check-and-repair");
        defects.extend(late::follow_ups(output, evaluation, &builder(workflow)?));
    }
    Ok(defects)
}

/// The `replay-demonstrations` rules from contract 6: the replay ran the accepted image under the
/// docs output's setup, and the page shows what each demonstration printed there.
fn replay<'v>(
    output: &Value,
    input: &dyn Fn(&str) -> Option<&'v Value>,
    workflow: &Path,
    contract: u8,
) -> Vec<Defect> {
    if contract < 6 {
        return Vec::new();
    }
    match (input("write-service-docs"), input("run-acceptance")) {
        (Some(docs), Some(acceptance)) => {
            docs::replayed(output, docs, acceptance, &workflow::root(workflow))
        }
        (docs, acceptance) => [("write-service-docs", docs), ("run-acceptance", acceptance)]
            .into_iter()
            .filter(|(_, given)| given.is_none())
            .map(|(name, _)| defect("input-missing", name))
            .collect(),
    }
}

/// The steps a build routes back to.
const ROUTED: [&str; 2] = ["select-scope", "discover-behavior"];

/// Whether discovery may ask scope about the clients it names: from contract
/// [`scope::CLIENT_ROUTE`], when `workflow` routes discover-behavior back to select-scope at
/// [`scope::CLIENT_QUESTIONS`]. A run on an earlier contract reads the current workflow, which
/// has the route back its pinned workflow lacks, so the contract keeps its verdicts.
fn routes_clients(workflow: &Path, contract: u8) -> bool {
    contract >= scope::CLIENT_ROUTE
        && workflow::route_backs(workflow, scope::CLIENT_ASKER)
            .unwrap_or_default()
            .iter()
            .any(|(to, when)| to == "select-scope" && when == scope::CLIENT_QUESTIONS)
}

/// The rules on the result of `step`, one of `ROUTED`, besides its schema and the answers to a
/// route back.
fn routed<'v>(
    step: &str,
    value: &Value,
    workflow: &Path,
    contract: u8,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Result<Vec<Defect>, String> {
    let mut defects = Vec::new();
    if step == "select-scope" {
        defects.extend(scope::select(value, &Registry::load(workflow)?));
        let request = input("service").and_then(Value::as_str);
        defects.extend(outcome::check(value, request));
        let use_case = input("use-case").and_then(Value::as_str);
        defects.extend(usecase::account(value, use_case, contract >= 3));
        if contract >= 16 {
            defects.extend(transports::contracted(value));
        }
        if contract >= crates::REGISTERED {
            defects.extend(crates::retired(value));
        }
        if contract >= docs::MATRIX_WORDING {
            defects.extend(docs::wording(value));
        }
    } else {
        let conditions = workflow::ambient_conditions(workflow)?;
        let registry = Registry::load(workflow)?;
        let scope = input("select-scope");
        // A run that routes discovery back to scope lets discovery ask about a dependency
        // library that sends no requests instead of analyzing it, and about no other client.
        let asked = if routes_clients(workflow, contract) {
            defects.extend(scope::refused(value, scope));
            scope::asked_clients(value)
        } else {
            Vec::new()
        };
        defects.extend(scope::discover(
            value,
            scope,
            &asked,
            &conditions,
            &registry,
        ));
        if contract >= 5 {
            defects.extend(forms::discovered(value, scope, &registry));
        }
        if contract >= 11 {
            defects.extend(transports::inventoried(value, scope));
        }
        if contract >= 16 {
            defects.extend(transports::chosen(value, scope));
        }
    }
    Ok(defects)
}

/// The `write-and-validate-scenarios` rules, which read the scope and discovery they build on
/// and, under `both`, the official result whose scenarios the double takes over. From contract 7
/// the selected-sender rule needs the scope, so an absent scope is a defect rather than a skipped
/// rule.
fn write_scenarios<'v>(
    output: &Value,
    workflow: &Path,
    contract: u8,
    current: bool,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Result<Vec<Defect>, String> {
    let mut defects = scenarios::check(
        output,
        input("references"),
        input("discover-behavior"),
        input("select-scope").filter(|_| contract >= 7),
        input("integrate-before-double"),
        contract >= ROUTING,
    );
    if contract >= 7 && input("select-scope").is_none() {
        defects.push(defect("input-missing", "select-scope"));
    }
    if contract >= driver::FROM {
        defects.extend(driver::answered(
            output,
            input("build-the-fake"),
            input("write-and-validate-scenarios"),
        ));
    }
    if contract >= 5 {
        defects.extend(scenarios::pack(output));
        defects.extend(forms::covered(output, input("discover-behavior")));
    }
    if let Some(scope) = input("select-scope") {
        if current {
            let registry = Registry::load(workflow)?;
            defects.extend(coverage::check(
                output,
                scope,
                input("discover-behavior"),
                &registry,
            ));
            if contract >= 12 {
                defects.extend(coverage::versions(
                    output,
                    scope,
                    input("discover-behavior"),
                    &registry,
                ));
            }
        }
        defects.extend(usecase::cover(output, scope));
        if contract >= 8 {
            defects.extend(rerun::kept(
                output,
                input("write-and-validate-scenarios"),
                scope,
                contract >= 12,
            ));
        }
    }
    defects.extend(outcome::takeover(
        output,
        input("select-scope"),
        input("integrate-before-double"),
    ));
    Ok(defects)
}

/// The build's defects: its base against the protocol crates, its scenarios against discovery,
/// from contract 4 the paths its commit changes, from contract 17 its listeners and the
/// runners it names, and from contract 38 the startup credentials its added lines read.
fn build_the_fake<'v>(
    output: &Value,
    workflow: &Path,
    contract: u8,
    input: &dyn Fn(&str) -> Option<&'v Value>,
    shared: &[String],
    draft: bool,
) -> Result<Vec<Defect>, String> {
    // From contract 21 the build starts from the registration, which holds the protocol crates.
    let (from, label) = if contract >= register::FROM {
        ("register-service", "registration's")
    } else {
        ("build-protocol-crates", "protocol crates'")
    };
    let root = workflow::root(workflow);
    let mut defects = crates::based(output, input(from), label, &root, contract >= 4);
    if contract >= register::FROM && input(from).is_none() {
        defects.push(defect("input-missing", from));
    }
    let checked = contract >= operations::PACKAGE_BUILD;
    defects.extend(driver::unrouted(output, contract));
    defects.extend(late::build(
        output,
        input("write-and-validate-scenarios"),
        input("discover-behavior"),
        contract >= 2,
        checked,
    ));
    if contract >= 4 {
        let registry = Registry::load(workflow)?;
        if contract >= 17 {
            for name in ["select-scope", "discover-behavior"] {
                if input(name).is_none() {
                    defects.push(defect("input-missing", name));
                }
            }
            if let (Some(scope), Some(_)) = (input("select-scope"), input("discover-behavior")) {
                defects.extend(listeners::addressed(
                    output,
                    input("write-and-validate-scenarios"),
                    scope,
                    input("discover-behavior"),
                    &registry,
                    (contract >= crates::REGISTERED)
                        .then(|| (root.as_path(), scope::text(output, "commit"))),
                ));
            }
        }
        // From contract 25 the shared files come from the registry, so a pinned workflow
        // that still passes `--shared` can't widen or narrow them.
        let registered = contract >= 25;
        if registered && !shared.is_empty() {
            return Err(
                "`--shared` isn't accepted from contract 25; list shared files under `shared` \
                 in docs/services/services.yaml"
                    .to_owned(),
            );
        }
        let mut allowed = if registered {
            registry.shared()
        } else {
            shared
        }
        .to_vec();
        if contract >= crates::REGISTERED
            && let Some(short) = input("write-and-validate-scenarios")
                .and_then(|scenarios| registry.serving(scope::text(scenarios, "service")))
        {
            allowed.extend(protocols::portal_module(
                &root,
                scope::text(output, "commit"),
                input("build-protocol-crates"),
                short,
            ));
        }
        defects.extend(late::owned(
            output,
            input("write-and-validate-scenarios"),
            &registry,
            &root,
            &allowed,
            if draft {
                None
            } else {
                Some(operations::place(contract)?)
            },
            builds_package(output, contract, input, draft)
                .then(|| target_base(&root, contract, input))
                .as_deref(),
        ));
        if registered {
            defects.extend(late::services_page(
                output,
                input("write-and-validate-scenarios"),
                &registry,
                &root,
                contract,
            ));
        }
        if contract >= credentials::FROM {
            defects.extend(credentials::sourced(output, &root));
        }
    }
    if contract >= trailers::FROM {
        defects.extend(trailers::check(output, &root));
    }
    Ok(defects)
}

/// Holds an evaluation to its scenarios and to the files its own attempt wrote, and from
/// contract [`late::REPAIRS_ROUTE_FROM`] fails each repair it records for the agent of the step
/// its failure transition leads to.
fn judge<'v>(
    output: &Value,
    retained: &Path,
    workflow: &Path,
    input: &dyn Fn(&str) -> Option<&'v Value>,
    contract: u8,
) -> Result<Vec<Defect>, String> {
    let attempt = record::attempt(retained, "check-and-repair");
    let scenarios = input("write-and-validate-scenarios");
    let mut defects = late::evaluate(output, scenarios, attempt.as_ref(), contract);
    if contract >= late::REPAIRS_ROUTE_FROM {
        defects.extend(late::repairs(output, &builder(workflow)?));
    }
    Ok(defects)
}

/// The names a repair's role can use for the builder, for the evaluation and the published result
/// alike: the agent of the step a failed evaluation leads to, that step, and `builder`.
fn builder(workflow: &Path) -> Result<[String; 3], String> {
    let (step, agent) = workflow::failure_target(workflow, "check-and-repair")?;
    Ok([agent, step, "builder".to_owned()])
}

/// Whether the build-the-fake check builds the package and runs its tests itself: from contract
/// [`operations::PACKAGE_BUILD`], outside a draft, unless a review or a question that waits for
/// a scenario lets the package fail.
fn builds_package<'v>(
    output: &Value,
    contract: u8,
    input: &dyn Fn(&str) -> Option<&'v Value>,
    draft: bool,
) -> bool {
    let scenarios = input("write-and-validate-scenarios");
    contract >= operations::PACKAGE_BUILD && !draft && !late::package_may_fail(output, scenarios)
}

/// The commit a failing test must be unchanged since to run once more, or an empty string when the
/// check can't tell. The build's own `base` holds what earlier steps of the run committed, so it's
/// the target base: from contract [`official::COMMITTED`] the commit the `target-base` input
/// gives, because under `both` the protocol crates start from the integration that the run
/// committed on it, and before that contract the crates' own `base`. The crates' `base` must
/// descend from it. [`flaky::unchanged`] refuses a name here, because a branch can move onto the
/// run's own commits.
fn target_base<'v>(root: &Path, contract: u8, input: &dyn Fn(&str) -> Option<&'v Value>) -> String {
    let started = input("build-protocol-crates").map_or("", |built| scope::text(built, "base"));
    if contract < official::COMMITTED {
        return started.to_owned();
    }
    input("target-base")
        .and_then(Value::as_str)
        .and_then(|target| target.trim().lines().next())
        .map(str::trim_end)
        .filter(|&target| {
            let descends = [
                "merge-base",
                "--is-ancestor",
                "--end-of-options",
                target,
                started,
            ];
            late::commit_id(started) && late::git(root, &descends).is_ok()
        })
        .unwrap_or_default()
        .to_owned()
}

/// The `run-acceptance` rules: every contract proves implemented claims. A pinned run passes no
/// inputs here, so the check reads what the run accepted from its record, and fails without it.
fn run_acceptance<'v>(
    output: &Value,
    retained: &Path,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    let needed = [
        "check-and-repair",
        "write-and-validate-scenarios",
        "build-the-fake",
    ];
    let given: Vec<&str> = needed.into_iter().filter(|n| input(n).is_none()).collect();
    let recorded = record::accepted(retained, &given);
    let find = |name: &str| {
        input(name).or_else(|| {
            recorded
                .iter()
                .find(|(step, _)| step == name)
                .map(|(_, value)| value)
        })
    };
    let absent: Vec<&str> = needed.into_iter().filter(|n| find(n).is_none()).collect();
    if !absent.is_empty() {
        defects.push(defect(
            "proof-inputs-missing",
            format!(
                "{}: pass each with `--input`, or validate the output where its run's \
                 record retains it",
                absent.join(", ")
            ),
        ));
    }
    let found = late::accept(
        output,
        find("check-and-repair"),
        find("write-and-validate-scenarios"),
    );
    if found.is_empty() && absent.is_empty() {
        defects.extend(proof::check(output, find("build-the-fake")));
    }
    defects.extend(found);
    defects
}

/// Prints the coverage matrix generated from the five inputs [`docs::INPUTS`] names.
fn coverage_matrix(
    inputs: &[(String, PathBuf)],
    details: &[String],
    contract: u8,
) -> Result<ExitCode, String> {
    let mut read = Vec::new();
    for name in docs::INPUTS {
        let (_, path) = inputs
            .iter()
            .find(|(given, _)| given == name)
            .ok_or(format!("`--coverage-matrix` needs `--input {name} FILE`"))?;
        read.push(read_json(path)?.map_err(|error| format!("{name}: {error}"))?);
    }
    let [scope, discovery, scenarios, build, acceptance] = read.as_slice() else {
        return Err("`--coverage-matrix` needs five inputs".to_owned());
    };
    let registry = Registry::read(Path::new(registry::PATH))?;
    let (table, unregistered) = docs::matrix(
        &registry,
        [scope, discovery, scenarios, build, acceptance],
        details,
        contract >= 16,
    );
    if !unregistered.is_empty() {
        return Ok(report("write-service-docs", unregistered, ""));
    }
    io::stdout()
        .lock()
        .write_all(table.as_bytes())
        .map_err(|error| format!("cannot write the matrix: {error}"))?;
    Ok(ExitCode::SUCCESS)
}

/// Prints `file` as it is, so a command step's output is a run input that the step's check
/// then holds to the step's output schema.
fn copy_input(file: &Path) -> Result<ExitCode, String> {
    let bytes =
        fs::read(file).map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    io::stdout()
        .lock()
        .write_all(&bytes)
        .map_err(|error| format!("cannot write {}: {error}", file.display()))?;
    Ok(ExitCode::SUCCESS)
}

/// Prints the scope operations another service provides, from the `select-scope` input.
fn provided_operations(scope: &Path) -> Result<ExitCode, String> {
    let scope = read_json(scope)?.map_err(|error| format!("select-scope: {error}"))?;
    let registry = Registry::read(Path::new(registry::PATH))?;
    io::stdout()
        .lock()
        .write_all(provided::list(&scope, &registry).as_bytes())
        .map_err(|error| format!("cannot write the list: {error}"))?;
    Ok(ExitCode::SUCCESS)
}

/// Prints, on standard output, each check a draft run leaves out for `step` because it builds
/// crates or needs the build image under `contract`, so a clean draft is not read as a complete
/// check.
fn skipped(step: &str, contract: u8) {
    let tasks: &[(&str, &str)] = match step {
        "write-service-docs" => &[
            (
                "operations-check",
                "`cargo xtask coverage --check` on the generated tables needs the build image",
            ),
            (
                "content-lint",
                "`cargo xtask lint-content` needs the build image",
            ),
        ],
        "build-the-fake" if contract >= operations::PACKAGE_BUILD => &[
            (
                "operations-check",
                "`cargo xtask coverage --check` on the build commit needs the build image",
            ),
            (
                "package-failed",
                "`cargo test --workspace --locked` on the build commit needs the build image",
            ),
        ],
        "build-the-fake" => &[(
            "operations-check",
            "`cargo xtask coverage --check` on the build commit needs the build image",
        )],
        "build-protocol-crates" => &[(
            "crates-built",
            "the checks that run cargo on the commit need cargo; the Git checks ran",
        )],
        _ => &[],
    };
    let mut stdout = io::stdout().lock();
    for (code, why) in tasks {
        let _ = writeln!(stdout, "{step}: skipped: {code}: {why}");
    }
}

/// Registers the scope's service in the working directory's repository and prints the step
/// output, or prints each reason it refuses as `register-service: CODE: DETAIL` and exits 1.
fn register_service(scope: &Path, crates: &Path) -> Result<ExitCode, String> {
    let scope = read_json(scope)?.map_err(|error| format!("select-scope: {error}"))?;
    let crates = read_json(crates)?.map_err(|error| format!("build-protocol-crates: {error}"))?;
    match register::run(Path::new("."), &scope, &crates)? {
        Ok(output) => {
            writeln!(io::stdout().lock(), "{output}")
                .map_err(|error| format!("cannot write the output: {error}"))?;
            Ok(ExitCode::SUCCESS)
        }
        Err(refused) => Ok(report("register-service", refused, "")),
    }
}

/// Prints the step output: a draft issue for each flaky test the checks of `build`'s run reported.
fn draft_flaky_test_issues(build: &Path) -> Result<ExitCode, String> {
    writeln!(io::stdout().lock(), "{}", issues::drafts(build)?)
        .map_err(|error| format!("cannot write the output: {error}"))?;
    Ok(ExitCode::SUCCESS)
}

/// Checks that the target base `to` names may replace the one `from` gives on a run in
/// progress.
fn target_base_update(from: &update::From, to: &Path) -> Result<ExitCode, String> {
    let read = |path: &Path| {
        fs::read_to_string(path).map_err(|error| format!("cannot read {}: {error}", path.display()))
    };
    let to = read(to)?;
    let (defects, passed) = match from {
        update::From::File(from) => {
            let rule = update::Rule::FactoryFiles;
            (
                update::check(Path::new("."), &read(from)?, &to, rule)?,
                "the update descends from the target base and changes only factory files".into(),
            )
        }
        update::From::Run { target, state, run } => (
            if let Some(defect) = update::other_target(target) {
                vec![defect]
            } else {
                match update::stopped(state, run)? {
                    Ok((workdir, base)) => {
                        let rule = update::Rule::BeforeBuild;
                        update::check(&workdir, &read(&base)?, &to, rule)?
                    }
                    Err(defect) => vec![defect],
                }
            },
            "the update is a later commit of `main`, and the run stopped before it built anything"
                .into(),
        ),
        update::From::Blocked { state, run } => match update::blocked(state, run)? {
            Ok((workdir, base)) => {
                let base = read(&base)?;
                let defects = update::check(&workdir, &base, &to, update::Rule::Corrected)?;
                let passed = if defects.is_empty() {
                    update::entered(&workdir, &base, &to)?
                } else {
                    String::new()
                };
                (defects, passed)
            }
            Err(defect) => (vec![defect], String::new()),
        },
    };
    Ok(report("target-base-update", defects, &passed))
}

/// Prints each distinct defect as `step: code: detail`, or `passed`, and returns the exit status:
/// 5 when a defect is one only a new version of a run input fixes, with each such input's name
/// on its own line of standard output, 6 when every defect is that a task couldn't run because
/// this machine can't provision the build image, 3 when a `scenarios-unlisted` defect says that
/// only the list describing committed work is missing, otherwise 1.
fn report(step: &str, defects: Vec<Defect>, passed: &str) -> ExitCode {
    if defects.is_empty() {
        let _ = writeln!(io::stdout().lock(), "{passed}");
        return ExitCode::SUCCESS;
    }
    let inputs: BTreeSet<&str> = defects
        .iter()
        .filter_map(|found| {
            INPUT_ONLY
                .iter()
                .find(|(code, _)| *code == found.code)
                .map(|(_, input)| *input)
        })
        .collect();
    let unlisted = defects
        .iter()
        .any(|found| found.code == "scenarios-unlisted");
    let unprovisioned = defects
        .iter()
        .all(|found| found.code == operations::UNPROVISIONED);
    let mut stderr = io::stderr().lock();
    for found in defects.into_iter().collect::<BTreeSet<_>>() {
        // Indenting the later lines of a detail keeps them with their finding when the factory
        // runner quotes the output.
        let detail = found.detail.replace('\n', "\n  ");
        let _ = writeln!(stderr, "{step}: {}: {detail}", found.code);
    }
    if !inputs.is_empty() {
        let mut stdout = io::stdout().lock();
        for input in inputs {
            let _ = writeln!(stdout, "{input}");
        }
        ExitCode::from(INPUT_ONLY_STATUS)
    } else if unprovisioned {
        ExitCode::from(UNPROVISIONED_STATUS)
    } else if unlisted {
        ExitCode::from(3)
    } else {
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    let result = arguments().and_then(|mode| match mode {
        Mode::Step {
            workflow,
            step,
            output,
            contract,
            inputs,
            shared,
            draft,
        } => check_step(&workflow, &step, &output, contract, &inputs, &shared, draft).map(
            |defects| {
                if draft {
                    skipped(&step, contract);
                }
                let kind = if draft { "draft" } else { "output" };
                let own_output = official::own_output(&step, contract, &defects)
                    || step == "check-and-repair"
                        && contract >= OWN_OUTPUT_FROM
                        && !defects.is_empty()
                        && defects
                            .iter()
                            .all(|found| OWN_OUTPUT_CODES.contains(&found.code));
                let status = report(
                    &step,
                    defects,
                    &format!("step `{step}` {kind} passed its checks"),
                );
                if own_output {
                    ExitCode::from(OWN_OUTPUT)
                } else {
                    status
                }
            },
        ),
        Mode::Acceptance {
            evaluation,
            contract,
        } => run::acceptance(&evaluation, contract),
        Mode::ClientTests {
            package,
            controls,
            contract,
        } => run::client_tests(&package, &controls, contract),
        Mode::Replay {
            docs,
            evaluation,
            acceptance,
            contract,
        } => run::replay(&docs, &evaluation, &acceptance, contract),
        Mode::Matrix {
            inputs,
            details,
            contract,
        } => coverage_matrix(&inputs, &details, contract),
        Mode::Provided { scope } => provided_operations(&scope),
        Mode::Register { scope, crates } => register_service(&scope, &crates),
        Mode::Copy { file } => copy_input(&file),
        Mode::DraftFlakyTestIssues { build } => draft_flaky_test_issues(&build),
        Mode::XtaskCoverage { flag } => operations::coverage(flag.as_deref()),
        Mode::ServiceLinks { dir } => docs::service_links(&dir).map(|defects| {
            let passed = format!("every link in {} resolves", dir.display());
            report("service-links", defects, &passed)
        }),
        Mode::TargetBaseUpdate { from, to } => target_base_update(&from, &to),
    });
    result.unwrap_or_else(|error| {
        let _ = writeln!(io::stderr().lock(), "prompts: {error}\n{USAGE}");
        ExitCode::from(2)
    })
}
