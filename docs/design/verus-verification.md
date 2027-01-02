# Verifying Rust decisions with Verus

This proposal describes when a [Verus](https://github.com/verus-lang/verus) proof adds to a client test and how contributors check that the proof covers the Rust function Azure Double runs. A **contract** states which result a function must return for each input. A proof checks the code against that contract. It cannot establish that the contract matches [Azure](https://learn.microsoft.com/en-us/azure/).

## What the state store proof covers

[`cargo xtask verus`](../xtask.md#cargo-xtask-verus) checks each **target** that the [tool pins](../../xtask/ci/verus.toml) list. The state store's target is the executable [`azure_double_state::Precondition::check`](../../crates/azure-double-state/src/lib.rs). For example, when a write requires a specific version and the observed version differs, the [proof](state-store.md#precondition-proof) establishes that the decision refuses the write and reports the observed version.

The proof does not check how the store reads that version or what it writes. The [stale write test](../../crates/azure-double/tests/flag.rs#L130-L169) sends two changes with the same `ETag` (a version identifier). It checks that the server refuses the second change, the command reports the error, and the flag keeps its value and version. The [store tests](state-store.md#tests) also check which changes other callers can observe.

## When another proof helps

A candidate starts with a [scenario](principles.md#terms) and a property that matters to its client. For example, a client that follows page links needs to reach the end without skipping a result. A test can follow several links. A proof can check that every next offset advances without overflowing, even at the largest representable collection size.

The target is a synchronous function with no side effects. The same inputs always give the same result. The function takes all its inputs as arguments, including [service time](../ambient-sources.md#time) when time matters. The contract covers every value of the input types without a precondition that an unverified caller must meet. A request handler calls the same function that Verus checks. A copy written only for the proof cannot establish what the handler does.

A reviewer compares the contract's `ensures` clauses (the guarantees about the result) with the scenario and the [evidence for the service](../../.github/instructions/evidence.md#emulator-behavior). The reviewer distinguishes published behavior from Azure Double's choices and checks whether the contract rules out both a wrong success and a wrong refusal. For example, a function that always returns an empty page meets a size limit. It fails a contract that also specifies exactly which positions the page contains.

Released clients still exercise the built product. Integration tests, [reference models](../factory/README.md#reference-models-and-generated-tests) and replay tests still check behavior outside the function. The proof excludes network traffic, asynchronous execution, storage and concurrency. It adds no operation to [service coverage](../services.md).

Accepting this design does not approve more targets. Maintainers decide separately whether to expand the pilot. They compare the added guarantee with the measured cost of the [hosted proof job](../continuous-integration.md#verus-proofs) and of maintaining the proof. The comparison separates total job time from time spent compiling dependencies, verifying code and testing the checker. It also accounts for time spent writing and reviewing contracts, repairing proofs after code changes and updating the pinned tools. Without evidence that the benefit justifies those costs, the state store remains the only target.

## Check for multiple targets

The [checker](../../xtask/src/verus.rs) verifies each [proof package](../../crates/azure-double-state/verus/Cargo.toml) that builds a production source. Each package is a **root** that Verus checks, distinct from dependencies such as the Verus standard library (`vstd`). A proof relies on Verus, its solver and the library's specifications of Rust operations.

The [local check](../local-checks.md#verify-the-verus-proofs) and the [continuous integration job](../../.github/workflows/ci-xtask.yml) run offline after preparation, which fetches each listed proof's locked crates. Ordinary builds and tests need neither Verus nor `vstd`.

The `[[proofs]]` list in the [tool pins](../../xtask/ci/verus.toml) associates each proof package with its production package and source and the full paths of its executable targets. [list.rs](../../xtask/src/verus/list.rs) compares the list with the packages that opt in through `package.metadata.verus.verify`, and follows the production package's `mod` declarations, read as Rust tokens, to the listed source. An empty list, a missing or unexpected opt-in, a different library source, a source that only a test build compiles, a declaration on the way to it behind a condition that a production build's configuration doesn't settle, or a failed [dependency check](../dependency-policy.md) stops the run.

The checker uses the [pinned tools](../../xtask/ci/verus.toml) and each proof's locked dependencies in one fresh build directory, and passes `--no-cheating` to each root. The first root compiles `vstd` and the others reuse that build. No root shares a proof result or reuses one from an earlier run.

Each root must produce one fresh, complete report from the pinned verifier with at least one verified function and no errors. Each listed target must appear exactly once in its own root's report with a successful result in executable (`exec`) mode. For example, if one root covers parsing and formatting, a result for parsing alone fails. A dependency, a generated method or a proof helper cannot stand in for either function.

The command reports success only after all targets pass and the checked inputs, including the module files that link each source to its production package, still match the ones read at the start. Its [JSON summary](../xtask.md#cargo-xtask-verus) lists each root, its targets and their results. A failed root's message names the root and the cause; a changed input stops the command with a message that names no root. Either failure exits with a nonzero status.

The [input tests](../../xtask/tests/verus_inputs.rs) and [fault tests](../../xtask/tests/verus.rs) exercise the checker in disposable checkouts with the repository's roots and a sample proof. They keep the repository's targets passing alongside the sample, then make one root's postcondition false, or remove, repeat or move one target's result while the other roots pass. They also edit a source or the module file that declares it during verification. Each fault stops the command for the expected reason.
## High-value verification candidates

The table describes the expected benefit of one change to the checker and six possible proofs. The contracts below each address a risk that a few passing examples can miss. The linked client and integration tests check the surrounding behavior independently.

| Candidate | Scenario | Why this is high-value |
|---|---|---|
| [Checking multiple targets](#check-for-multiple-targets) | A contributor checks a parser and a formatter together. | A positive count can hide an unchecked formatter. Requiring a fresh result for each function catches the omission even when the parser passes. |
| [Collection page ranges](#microsoft-graph-page-ranges) | A [Microsoft Graph](https://learn.microsoft.com/en-us/graph/paging) client follows pages of group memberships. | A skipped membership can change an access decision. The contract rules out skips, repeats and loops for every offset and positive page size on stable results. |
| [GUID parsing](#guid-parsing) | An [Azure DevOps](https://learn.microsoft.com/en-us/rest/api/azure/devops/git/pull-requests/get-pull-requests-by-project?view=azure-devops-rest-7.1) client filters pull requests by a repository's globally unique identifier (GUID). | A malformed filter can look like a search with no matches. The contract covers every spelling, including a single bad digit or misplaced hyphen. |
| [GUID formatting](#guid-formatting) | A client reads an [Azure Key Vault](https://learn.microsoft.com/en-us/azure/key-vault/secrets/about-secrets) request identifier. | A lost digit can make a request hard to trace. The round trips cover every 128-bit value and every accepted spelling, including leading zeros. |
| [Secret pages](#key-vault-secret-pages) | A Key Vault client lists secrets, versions or deleted secrets. | Stopping one page early can hide a recoverable secret. One contract covers full and partial last pages at every allowed page size across all three lists. |
| [Bearer token claims](#bearer-token-claims) | A client presents a token at its expiration time. | A one-second error can change which refusal the client sees. The contract covers every ordering of the start, expiration and service times, including equality. |
| [Subscription API versions](#subscription-api-versions) | A client reads or lists [Azure Resource Manager](https://learn.microsoft.com/en-us/rest/api/resources/subscriptions/list?view=rest-resources-2022-12-01) subscriptions. | Picking the first of two versions can return the wrong fields. The contract rules out selecting a version from any repeated fields, even identical ones. |

### Microsoft Graph page ranges

The target is the range calculation that [`page_with_size`](../../crates/azure-double/src/graph.rs#L619-L666) takes from [`range::page`](../../crates/azure-double/src/graph/range.rs). It takes the filtered count `n`, a decoded offset `start` and the effective [page size](../services/graph/routes.md#routes-and-queries) `limit`. The [query parser](../../crates/azure-double/src/graph/query.rs) rejects a zero `$top`. The input type for `limit`, `NonZeroUsize`, excludes zero too.

An offset past `n` fails. Otherwise the page starts at `start` and contains exactly `min(limit, n - start)` consecutive positions. At `start == n` the page is empty. The next offset exists exactly when more items remain. It advances by the number returned without overflow. Starting at zero and following those offsets visits each position once and terminates if the filtered results and their order stay the same. The [collection test](../../tests/acceptance/graph/Program.cs#L236-L287) follows the actual `@odata.nextLink` values through the client.

### Key Vault secret pages

The decision in [`page`](../../crates/azure-double-keyvault/src/paging.rs) uses the [decoded query values](../services/key-vault/secrets.md). An absent `maxresults` sets a limit of 25 items. A supplied value that fails to parse as an integer from 1 through 25 gives [`BadParameter`](../../crates/azure-double/tests/key_vault_backup.rs#L895-L916). Azure Double uses offset zero if `continuation` is absent or fails to parse as a `usize`.

An offset at or beyond the end gives an empty page without a next offset. Otherwise the page takes the smaller of the limit and the number of remaining items, in order. The offset for `nextLink` exists exactly when items remain after the page. It points to the first remaining item without overflow. The [client test](../../tests/acceptance/key-vault/run.py#L354-L388) checks metadata and follows links for secrets, versions and deleted secrets. Neither paging proof covers link encoding or changes to the collection between requests.

### GUID parsing

The [GUID parser](../../crates/azure-double-guid/src/lib.rs#L78-L99) accepts exactly 32 hexadecimal digits in groups of 8, 4, 4, 4 and 12, with one hyphen between groups. The digits (`0` to `9`, `a` to `f` or `A` to `F`) give the 128-bit value, most significant digit first. The parser returns `ParseGuidError` for all other text, including extra spaces, braces and misplaced hyphens.

The [repository filter](../../crates/azure-double-devops/src/scenarios.rs#L1646-L1672) uses that result when a client lists pull requests by project in Azure DevOps. The [client test](../../tests/clients/azure-devops/reads.test.js#L86-L121) checks how the service distinguishes unsupported spellings from invalid text. That distinction belongs to the caller.

### GUID formatting

For every 128-bit value, the text that [`Guid` displays](../../crates/azure-double-guid/src/lib.rs#L63-L76) uses the same groups, lowercase digits and all leading zeros. Parsing that text recovers the value. Formatting any accepted input after parsing changes only uppercase letters to lowercase.

The target covers the text, not identifier generation or writing the text to a stream. For example, Key Vault [formats a request identifier](../../crates/azure-double-keyvault/src/lib.rs#L224-L244) for `x-ms-request-id`. The [client test](../../tests/acceptance/key-vault/dotnet/Scenarios.cs#L90-L99) checks that the header has a value. The [header test](../../crates/azure-double/tests/key_vault_backup.rs#L746-L770) checks the spelling.

### Bearer token claims

The proposed target in [`check`](../../crates/azure-double-bearer/src/lib.rs#L155-L174) compares four parsed claims with the expected issuer, the allowed audiences and service time (`now`). The issuer (`iss`) and audience (`aud`) are strings. The not-before time (`nbf`), expiration time (`exp`) and `now` are unsigned Unix seconds. The caller rejects a missing or mistyped value for any of these claims. Token decoding, tenant lookup, discovery, key selection and signature verification stay outside the proof. The server still checks the signature.

An issuer mismatch, an audience outside the list, `nbf > now` or `exp == now` gives `None`. Otherwise `exp < now` gives `Expired` with both times, and `exp > now` gives `Current`. Only `Current` passes [`verify`](../../crates/azure-double-bearer/src/lib.rs#L66-L78). The [Graph client test](../../tests/acceptance/graph/Program.cs#L348-L360) checks refusals. The [expired token test](../../crates/azure-double/tests/arm_subscriptions.rs#L702-L736) checks the two times in the response.

### Subscription API versions

For Azure Resource Manager subscription reads and lists, [`check_version`](../../crates/azure-double-arm/src/lib.rs#L457-L481) runs after authentication. Only fields with the literal name `api-version` count, in request order. If the field is absent, the result is `MissingApiVersionParameter`. Exactly one field with a [supported version](../services/arm/README.md#read-a-subscription) selects that version. A bare field counts as an empty value. An empty value, an unsupported version or more than one field gives `InvalidApiVersionParameter`, even when two supported values are identical.

The [registered cloud test](../../crates/azure-double/tests/cloud_register.rs#L312-L376) signs in and reads a subscription. The [refusal tests](../../crates/azure-double/tests/arm_subscriptions.rs#L567-L638) check the responses, including the literal field-name and bare-field parsing rules, authentication order, and Azure Double's choice to reject every repeated value and list those values in request order. 

The proof checks [`select`](../../crates/azure-double-arm/src/api_version.rs), which `check_version` calls, and takes the parsed values and supported versions as inputs. It proves which of the three outcomes applies, and that a selected position is in range and holds the value sent. The proof leaves out:

- query parsing
- authentication and the order of the checks
- subscription lookup
- the mapping to HTTP errors
- message and response formatting
- whether this contract matches Azure

Rejecting repeated values, including identical supported values, and the wording and ordering of their error message are Azure Double's choices, not claims about Azure's behavior. Repeat the proof and its control when the selection decision or its production call changes. Repeat the HTTP tests when parsing, authentication order, response rendering or error details change.
