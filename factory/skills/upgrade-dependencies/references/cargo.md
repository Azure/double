# Cargo

Update the crates in `Cargo.toml` and `Cargo.lock`.

- List compatible releases with `cargo update --dry-run --verbose --config 'registry.global-min-publish-age="7 days"'`, and update each group with `cargo update -p <crate>` and the same `--config`. Fix an advisory with `cargo update -p <crate> --precise <patched version>`.
- Cargo applies the cooldown only through the `pubtime` field of the registry index, and a mirror that omits the field lets every version through. Check the publish date of each version that the lockfile changes, `version.created_at` from `https://crates.io/api/v1/crates/<crate>/<version>`. Only an advisory's patched version is exempt: report any other version that the fix moves into the cooldown.
- In each commit, run `cargo xtask notices` and commit both notice files. Update `THIRD-PARTY-NOTICES.overrides.toml` as [release notices](../../../../docs/dependency-policy.md#release-notices) describes, and list each changed override with its source in the description.
- Follow the [dependency policy](../../../../docs/dependency-policy.md#fix-a-failing-check), and trace duplicates as [allowed duplicate versions](../../../../docs/dependency-policy.md#allowed-duplicate-versions) describes. Update related crates together when they can agree, and hold back an update that still fails `cargo xtask deny` or Clippy's `multiple_crate_versions` lint. Leave `deny.toml` and lint settings unchanged.
- When `cargo update -p` moves a crate that keeps its version to an older version of a dependency, restore the crate's entry from `main`, and confirm that `cargo tree --locked --target all` accepts the lockfile.
- Checks: `cargo xtask deny` and `cargo xtask notices --check` on each commit, and `cargo xtask ci` on the branch.
- A major upgrade changes a requirement in a `Cargo.toml`.
