# Clients Under Test

The acceptance suites in `tests/acceptance/`, the clients in `tests/clients/`, and the test clients in `crates/azure-double/tests/clients/` pin the Azure clients that Azure Double proves it works with. Their versions are test evidence.

- Leave each client version as pinned, including the tag of each client image in a `Containerfile` under `tests/`; take only a newer digest of the same tag. Report each newer client release as a candidate for the factory's [version-update workflow](../../../../docs/factory/workflows/version-update.md), which adds a version only after its required scenarios pass.
- Take only security fixes for the packages that a client brings in, such as `requests` or `urllib3`. Change the pin in the suite's requirements, and regenerate its lock the way the lock's header or the suite's README says, such as `pip-compile --generate-hashes` for a `requirements.txt` with that header, `npm install` for a `package-lock.json`, or `dotnet restore --force-evaluate` for a `packages.lock.json`. When neither says how, as for the `requirements-lock.txt` files of the acceptance suites, hold the fix back and report it.
- Checks: run each changed suite as its README says, and `cargo xtask ci` on the branch.
- This ecosystem has no major upgrades: a new client version goes to the version-update workflow.
