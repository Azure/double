# Continuous integration

GitHub triggers the [CI workflow](../.github/workflows/ci.yml) for pull requests against any branch and for pushes to `main`. Its matrix includes three parallel tasks, each in its own job. [cargo xtask ci](xtask.md#cargo-xtask-ci) runs the standard suite. [cargo xtask lint](xtask.md#cargo-xtask-lint) reports formatting, Clippy, rustdoc, content and dependency-policy failures without waiting for the suite. [cargo xtask verus](#state-store-proof) checks the state store's write decision.

The trigger does not guarantee that every job starts. Runs for the same pull request share a [concurrency group](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/control-workflow-concurrency), so a new revision cancels the previous run. Pushes to `main` share a separate group. A new push can replace a waiting run, including its proof job, without canceling the active run.

Each job checks out the commit under test on an Ubuntu runner and uses Podman to run an [Azure Linux](https://learn.microsoft.com/en-us/azure/azure-linux/) 4 container image pinned by digest, in two stages.

First, a networked container prepares everything the task needs. As root, it installs the C compiler and linker, Git, `script`, and the `dev` account, and receives a copy of the checkout. As `dev`, it verifies the SHA-256 checksum of `rustup-init`, installs the toolchain pinned in [rust-toolchain.toml](../rust-toolchain.toml) and cargo-deny, and downloads the advisory database and every crate in `Cargo.lock`. Cargo downloads crates from crates.io. Of these jobs, only `cargo xtask ci` needs Node.js and the portal's locked packages. A Podman volume holds the `dev` home directory, including the toolchain, crates and checkout. The job saves the system packages and account in a local image and removes the preparation container. The container, volume and image have names unique to the run, attempt and task. A final step removes them even if the job fails. The workflow caches nothing between runs.

Then a new container from that image, with the same volume, runs with `--network none`, so its only network interface is loopback. An isolation check opens a TCP connection to `192.0.2.1`, an address reserved for documentation. It passes only when the connection fails with `Network is unreachable`, and it prints that error. The container then runs the job's task as `dev` with `CARGO_NET_OFFLINE=true`. The job fails when the isolation check or any step of its task fails, and its log shows both results.

The `runtime` job runs the engine-isolation checks on the Ubuntu host with Podman, including concurrent workspace checks, then runs the workspace suite in an offline Azure Linux container. The failed check, failed cleanup, and concurrent worktrees jobs run only some steps, as the [isolated workspace checks](hermetic-runs.md#isolated-workspace-checks) describe. The acceptance run job runs the whole suite. The input cache job installs system and npm packages from an [input cache](hermetic-runs.md#input-cache) with no network. The acceptance build image job fills an input cache with the locked crates and the system packages, builds the dev container image from [.devcontainer/Containerfile](../.devcontainer/Containerfile), as the portal job does, and runs the [acceptance check](../factory/checks/acceptance/README.md#build-image) with `--build-image` on a real worktree, so both of the check's cargo commands run in the build image it provisions from that image and the cache; it then checks that the run leaves no labelled container, image, or volume. The [concurrent engine-host check](hermetic-runs.md#concurrent-engine-host-check) describes its requirements and evidence.

The workflow can only read the repository contents. Each action it uses is pinned to a full commit SHA, with its version tag in a comment.

[Dependabot](https://docs.github.com/en/code-security/reference/supply-chain-security/dependabot-options-reference) checks weekly for new versions of the workflow's actions and of the crates the workspace depends on, as set in [.github/dependabot.yml](../.github/dependabot.yml). It proposes a version update only after that version has been public for 7 days, which gives others time to find and report a compromised release. Security updates don't wait. Action updates arrive together in one pull request, and each crate update arrives in its own. Action updates keep each action pinned to a full commit SHA with the version tag in a comment, as GitHub's [supported ecosystems page](https://docs.github.com/en/code-security/reference/supply-chain-security/supported-ecosystems-and-repositories#github-actions) describes.

## State store proof

Only the `cargo xtask verus` job prepares Verus. With `CI_TASK=verus`, the `system` step of [prepare.sh](../xtask/ci/prepare.sh) installs `unzip`. The `tools` step checks the x86-64 archive against the [pinned checksum](../xtask/ci/verus.toml) before extraction and fetches the [proof workspace's locked crates](../crates/azure-double-state/verus/Cargo.lock).

The offline job sets `VERUS_Z3_PATH` to the bundled solver and runs [cargo xtask verus](xtask.md#cargo-xtask-verus). Look for `azure_double_state::Precondition::check` in the JSON report. A missing or failed proof fails the job, even if the generated methods pass. After a successful proof, the job runs [the fault cases](../xtask/tests/verus.rs) in a disposable checkout. The job fails if the checker accepts a fault. The standard suite runs [the input checks](../xtask/tests/verus_inputs.rs) without Verus.

[Reproduce the proof and test the checker locally](local-checks.md#verify-the-state-store-precondition). The [proof boundary](design/state-store.md#precondition-proof) explains why the store tests and released-client checks still matter.

## Samples

The [Samples workflow](../.github/workflows/samples.yml) checks the samples under `samples/`. It runs on a pull request or a push to `main` that touches a sample or something every sample builds on: the Rust crates, the pinned base image and toolchain, the `.cargo` settings, the factory, the portal's built pages, `xtask`, or the workflow itself. It also runs on demand from the Actions tab. A change that touches none of those runs no sample job.

Each sample is one entry in the workflow's matrix, and one job runs [`cargo xtask sample <name> test`](xtask.md#cargo-xtask-sample) for it. To add a sample, add it to the table in [xtask/src/sample.rs](../xtask/src/sample.rs) and one entry to the matrix. A test checks that the two lists name the same samples.

For the Contoso Expenses sample, the task builds the sample's dev container image from its Containerfile, then runs the sample's tests in that image with no network. The image has no browser, so the browser tests skip there and the HTTP tests run.

## Branch rules

[.github/rulesets/protect-main.json](../.github/rulesets/protect-main.json) holds the intended rules for `main`. It requires a pull request, squash merges, linear history, resolved review threads, the CLA check, every check that the [CI workflow](../.github/workflows/ci.yml) reports on a pull request, and an up-to-date branch. It blocks deleting and force pushing `main`, and requires no approval. The required checks keep a pull request from merging before its CI finishes: without them, auto-merge merges an approved pull request while its CI is still running, so a change that breaks the build can reach `main`. Each job reports one check named after the job, one for each matrix entry, such as `runtime (cleanup scope)`. A test in [xtask/src/required_checks.rs](../xtask/src/required_checks.rs), which `cargo xtask ci` runs, fails when the file doesn't require a check that the workflow reports or requires one that no job reports, so a change that adds or renames a job updates the file too.

[Importing a ruleset](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/managing-rulesets-for-a-repository#importing-a-ruleset) adds a second one and GitHub [applies both](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/about-rulesets#about-rule-layering), so a repository admin replaces the active ruleset for `main` with the file instead. `gh api repos/Azure/double/rulesets` lists the rulesets and their IDs. From a checkout of `main`, with the ID of the branch ruleset for `main` in place of `<id>`, this command replaces its name, conditions, bypass list, and every rule with the file's:

```sh
gh api --method PUT repos/Azure/double/rulesets/<id> --input .github/rulesets/protect-main.json
```

The file itself doesn't change the rules in effect until an admin runs that command. A stacked pull request targets another branch, so these rules apply to it only after it's retargeted to `main`. `gh api repos/Azure/double/rules/branches/main` shows the rules in effect.
