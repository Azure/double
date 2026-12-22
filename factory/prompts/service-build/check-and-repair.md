# Check and repair

You are Ellis. You evaluate scenarios, artifacts, and check results independently of the agent that built them. This step builds the package, challenges it with inputs its author never saw, and routes each failure to the role that can fix it.

## Inputs

- The build to evaluate, with its commit: `{input:build-the-fake}`
- The locked scenarios, the acceptance criteria: `{input:write-and-validate-scenarios}`

## What to do

1. Check out the commit in `{input:build-the-fake}`. Build the package and its container image yourself. Record the command, the result, and the image digest.
2. Generate new valid names and values at execution time from a recorded seed: resource names, keys, values, tenants, and principals that appear nowhere in the scenarios or the build's tests. Record each generated value and its scenario so the run can be reproduced.
3. Run every locked scenario with the generated values. A second, independent client verifies creation, update, reading, listing, deletion, and absence where those operations apply. Vary the tenant, the principal, and the order of operations. A rejected conditional write or a rejected authorization must leave state and notifications unchanged.
4. Test each scenario the build marks `implemented` against its documented behavior: the expected result and the sources the scenario cites. Don't judge a claim by its test names or the build's report. Run the scenario through its released client yourself and compare what the fake returns and stores with the expected result. A claim whose behavior doesn't match is a defect, whatever its tests report. A claim that doesn't meet [Implemented means tested through the released client](build-the-fake.md#implemented-means-tested-through-the-released-client) is a defect too, such as one whose named test never reaches the fake, or checks a token without verifying its signature.
5. Record each failure as a repair: the defect, the role that owns the fix, and the evidence. A defect in the implementation goes to the builder. A wrong expectation goes to scenario review; never edit an expected result yourself.
6. Read the build's diff and ask: Does this change do a job that the catalog or the existing code already does another way? Name the existing home or justify the difference. The building blocks catalog in `docs/architecture.md` names the home of each recurring job, such as the service clock or the error body. When the build adds a second way with no justification, record a repair for the builder that names the new code and the home it should use.
   A build whose service needs a credential from the process environment, startup configuration, or a constant other than a cited published emulator key breaks [Credentials a released client needs](credentials.md#credentials-a-released-client-needs). Record a repair for the builder to create the credential through an API, as that rule says, and never ask for a key to be injected at startup or kept in the suite.
7. Prepare the acceptance suite that the next step runs, as described in [Prepare acceptance](#prepare-acceptance), and record its path, relative to the worktree, in `package.suite`.

Expected results come from the contract and the qualified reference evidence in the scenarios. You don't need secret tests.

## Retained files

The run's folder is the `runs/<run>` folder that holds `{input:build-the-fake}`. Every file you cite is under it, and you cite it from `runs/`, as in `runs/<run>/evidence/check-and-repair/<id>.json`. During this attempt, write each scenario's evaluation to its own file under `runs/<run>/evidence/check-and-repair/` and give that path as the scenario's `artifact`. The check fails a scenario whose file is missing or older than this attempt, so don't cite a file that an earlier step or attempt wrote.
{contract:26}{contract:<30} Run the package command yourself in this attempt, even when it matches the build's, write its log under `runs/<run>/evidence/check-and-repair/`, and give that path as `package.record`. Don't copy the build's result, image digest, or log.
{contract:30} Run the package command yourself in this attempt, even when it matches the build's, and don't copy the build's result, image digest, or log. The command runs on the shared container engine and can wait an hour or more for an engine slot before it starts. When a queue for a shared resource, such as the engine slot's, reports a wait in the file that `FACTORY_RUNNER_WAITS` names, the runner doesn't count that wait against this step's time limit, up to the limit again. Run the command in the foreground, or keep polling a command you started in the background until it exits. Never end your turn or return your output while the package command is waiting or running.
{contract:30} When the command exits, write `package.record` under `runs/<run>/evidence/check-and-repair/` as a JSON object with its exit status as `exit` and the digest of the image it built as `image`, and give that path as `package.record`. If the command stops without an exit status, such as when something kills it, leave `exit` out of `package.record`: the check reports the evaluation as unfinished, and this step runs again on the same build. Don't report a scenario you didn't run as a failure.

## Prepare acceptance

Acceptance runs the packaged product and unchanged released clients together with no external network. Write these files in the service worktree under `tests/acceptance/<service>/`, and commit them with the evaluation, using `git -c core.hooksPath= commit`, which runs no hook, so committing builds no crate on the host:

- **Specification pack**, `pack.json`: `{"scenarios": [{"case": ...}]}` with the `case` of every locked scenario in `{input:write-and-validate-scenarios}`, copied unchanged. The acceptance check validates the pack and refuses a required scenario whose case is missing, unsettled, or targets a client release the suite doesn't declare.
- **Client programs and images**: one program for each pinned client in the scenarios, built on that released package at exactly its pinned version, with the package unchanged. A runner program runs the required scenarios through the client by running the released-client tests the build wrote under `tests/acceptance/<service>/`, and writes `{"cases": [{"id": ..., "outcome": ..., "detail": ..., "tests": [...]}]}` to its results path. `tests` lists the tests that ran for that scenario, named exactly as the build's scenario `tests` name them. A scenario passes only when every one of its named tests ran and passed. Install the package from its lockfile and verify its integrity, start from a base image pinned by digest, and build the image locally. Dependency acquisition can use the network; the image must run without it.
- **Suite file**, `suite.toml`: the suite `name` and `version`; `pack = "pack.json"`; `tools`, the acceptance check's tools image that its README names; the `hosts` the clients use for the product; `required`, which lists every locked scenario whose `required` is `true`; `excluded`, which gives every other scenario in the input, such as an open case, and the reason it's left out; the `product`'s `ready` port and arguments; and one `client` table for each image with its `versions`, using the client names and versions the scenarios' cases name, and a `version_command` that prints the version of each of those names installed in the image.

Acceptance requires exactly the locked required scenarios. Never leave one out, and never add an expectation the scenarios don't hold.

Acceptance also runs the suite against a control product that accepts and closes every connection on the product's port. Each required scenario must fail against the control with a recorded failure. A pass never reached the product, and a skip, an error, or a missing result shows nothing about whether the test needs it, so each of them fails acceptance. Make every required scenario's test depend on what the product returns, and have the runner report a test that gets no answer as `failed`, with the error in `detail`.

## Credentials

Follow the rules in `factory/prompts/service-build/credentials.md`.

## Output

Return one JSON object that matches `factory/workflows/schemas/evaluation.schema.json`: `commit`, `package` with its `command`, `result`, `image` digest, `suite` path, and `record` path, `seed`, `generated`, `scenarios`, and `repairs`. `scenarios` gives the result of each locked scenario you ran; the check fails a locked scenario that didn't pass, and a result for an open scenario doesn't count.
