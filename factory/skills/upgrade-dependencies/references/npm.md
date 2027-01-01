# npm

Update the npm packages the project builds with: the portal in `portal/` and the dev container CLI test in `xtask/tests/dev-container-cli/`. The packages in `tests/` and `crates/azure-double/tests/clients/` are clients under test, which [clients.md](clients.md) covers.

- List compatible releases with `npm outdated` in each folder, and update each group with `npm install <package>@<version>` there, so that `package-lock.json` changes with it. Add `--before <date seven days ago>` to each `npm install`, or check each version's date with `npm view <package> time`.
- For the portal, update [portal/THIRD-PARTY-NOTICES.txt](../../../../portal/THIRD-PARTY-NOTICES.txt) when a package that the portal ships changes, and run `cargo xtask notices`, as [release notices](../../../../docs/dependency-policy.md#release-notices) describes. Build and check the portal as the [portal guide](../../../../portal/README.md) describes.
- For the dev container CLI test, run it as the [dev container page](../../../../docs/dev-container.md) describes.
- After a portal update, run `npm run build` in `portal/` and commit its output.
- Checks: `cargo xtask notices --check` and `cargo xtask portal-assets --check` for the portal, the dev container CLI test for its folder, and `cargo xtask ci` on the branch.
- A major upgrade changes a range in a `package.json`.
