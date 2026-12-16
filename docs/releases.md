# Releases

Maintainers release Azure Double through the [Release workflow](../.github/workflows/release.yml). It uses [rust-crate-release](https://github.com/dblock/rust-crate-release) to validate the source, prepare the version and changelog, push the release commit and tag, create a GitHub Release, and prepare the next development version.

This is a **GitHub-only source release**. It does not publish to crates.io, build installers, or attach compiled binaries. GitHub provides source archives for the release tag. The workspace's `publish = false` policy stays in place. The separate [packaging and artifact-check tasks](xtask.md#cargo-xtask-package) build and test installable Linux artifacts.

## Set up release access

The workflow starts only by manual dispatch, and its job runs only on the default branch of `Azure/double`. Anyone with write access to the repository can dispatch it. Merge the release workflow and configuration onto that branch before using the Actions page or `gh workflow run`. Neither a pull request nor a tag push starts a release.

The pinned reusable workflow runs its job in a GitHub environment called `release`. Azure Double doesn't require that environment to be protected. GitHub [creates a missing environment](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments) with no protection when a workflow first names it, so the first release creates `release` and no one approves the job. The release goes to GitHub only and the job inherits no secrets, so the environment guards no registry credential, and the workflow already runs only on the default branch. Maintainers who want a second person to approve each release add required reviewers to the environment in the repository settings, which takes admin access. The approval then holds the release job, not the dispatch. `gh api repos/Azure/double/environments/release --jq .protection_rules` prints the rules in effect. Allow the pinned `dblock/rust-crate-release` reusable workflow under the repository's Actions policy.

The release job needs permission to read its retained Actions artifacts and write repository contents. The reusable workflow also declares `id-token: write` for its crate-publishing mode. GitHub does not start a called workflow that declares a permission its caller does not grant, as its [reusable workflow reference](https://docs.github.com/en/actions/reference/workflows-and-actions/reusing-workflow-configurations) describes, so this workflow grants it. GitHub-only releases do not request a registry identity or token. The workflow pushes its release commit and its next-development commit straight to the default branch and creates the `vX.Y.Z` tag. A workflow token does not bypass branch or tag rules. The [checked-in rules for `main`](../.github/rulesets/protect-main.json) require a pull request and passing status checks for every change and name no bypass actor. **When rules like these are in effect, the release push fails.** The file shows what maintainers import, not what is in effect, so read the live rules before the first release: `gh api repos/Azure/double/rules/branches/main` lists the rules that apply to `main`, and `gh api repos/Azure/double/rulesets` lists the rulesets, including any for tags. When they block the push, maintainers decide how a release may push, for example a bypass actor for the release identity, and change the ruleset through a reviewed pull request. Do not disable branch protection to make a run pass.

No crates.io account, registry token, or trusted publisher is needed. The workflow does not accept a personal access token or inherit repository secrets.

## Prepare a release

1. Review the changes on the default branch and the entries under `[Unreleased]` in [the changelog](../CHANGELOG.md). State the actual supported services, API versions, and released clients in the release notes; passing a build is not evidence of additional service coverage.
2. Set the intended stable version in `crates/azure-double/Cargo.toml` through a reviewed pull request. Run `cargo check` to update its local package entry, then review and commit `Cargo.lock` as well. Keep the existing dependency versions unchanged.
3. Check that the commit in the workflow's `uses:` line and its `tool-ref` match. The toolchain input matches [rust-toolchain.toml](../rust-toolchain.toml); update both when the repository changes toolchain. The cargo-deny version matches the [CI workflow](../.github/workflows/ci.yml).
4. Merge the preparation changes, then dispatch the workflow from the default branch:

   ```shell
   gh workflow run release.yml --repo Azure/double --ref main
   ```

5. If the `release` environment has required reviewers, one of them approves the job when GitHub prompts. Inspect the workflow result, the `vX.Y.Z` tag, the dated changelog entry, the GitHub Release notes, and the next-development commit. The release tag points at the release version, not the next development version. The first release also replaces the changelog's `[Unreleased]` link to the branch history with a comparison from the new tag, and links the new version to its release page.

The manifest supplies the release version; dispatching does not guess whether the release should be major, minor, or patch. A successful release prepares the next patch development version, so review that version before the next release.

## Validation and publication

The workflow prepares the pinned Rust toolchain, locked Cargo and Portal dependencies, cargo-deny and its advisory database before validation. It runs `cargo xtask ci` against the prepared source. A failed check stops publication. The release tooling and checks run on the reusable workflow's Ubuntu host; this workflow does not establish Azure Linux runtime compatibility or additional emulator coverage.

Before it pushes, the tool uploads the prepared release files as a workflow artifact, so that a failed run can be recovered from them. When a run is retried, the tool checks the source commit, version, tag, and GitHub Release themselves. It does not trust a previous run's status.

The following sequence separates local preparation from changes to the GitHub repository:

```mermaid
sequenceDiagram
    actor Maintainer
    participant Actions as Release workflow
    participant Tool as rust-crate-release
    participant GitHub
    Maintainer->>Actions: Dispatch on default branch
    Actions->>Tool: Prepare version and changelog
    Tool->>Tool: Validate prepared source
    alt Validation fails
        Tool-->>Actions: Stop before publication
    else Validation passes
        Tool->>GitHub: Retain recovery evidence
        Tool->>GitHub: Push release commit and tag
        Tool->>GitHub: Create GitHub Release with notes
        Tool->>GitHub: Push next development version
    end
```

## Recover a failed run

A failed run can have pushed a tag or created a GitHub Release before a later step failed. Inspect its logs, retained artifacts, remote commits, tags, and the GitHub Release before retrying. Do not delete a published version, move its tag, or rerun blindly.

Follow the pinned release tool's [recovery procedure](https://github.com/dblock/rust-crate-release/blob/9b2691c4af26db2fdb3b1a9cea0fb2a6507adeab/docs/recovery.md). Resolve a branch-protection or Actions-policy failure through the repository's maintainers rather than weakening checks. A failure during next-development preparation does not mean the published version should be released again.
