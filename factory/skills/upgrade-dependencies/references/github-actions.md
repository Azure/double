# GitHub Actions

Update the actions in `.github/workflows/*.yml`, except the generated `.lock.yml` files, and in each `action.yml`, and the GitHub Agentic Workflows version.

- Pin each action to the full commit SHA of its release, with its version tag in a comment, as [AGENTS.md](../../../../AGENTS.md) requires. Check that the tag points to that commit, and that its release is past the cooldown.
- Never edit a generated `.lock.yml` by hand. For an agentic workflow, change the GitHub Agentic Workflows version everywhere it appears: [CONTRIBUTING](../../../../CONTRIBUTING.md), the [consistency audit](../../../../docs/consistency-audit.md), `.github/aw/actions-lock.json`, and the [contribution review workflows](../../../../docs/contribution-review-workflows.md) page, whose claims about that version's behavior you recheck. Then install that version with `gh extension install github/gh-aw --pin <version>`, run `gh aw compile --strict`, and commit each regenerated `.lock.yml` with it. A Dependabot pull request that edits a `.lock.yml` is included in full when the compiled file has the same action versions.
- Leave the Copilot CLI `engine.version` in `.github/workflows/*.md` as pinned, and report a newer release: the [contribution review workflows](../../../../docs/contribution-review-workflows.md) page explains why it is pinned.
- Checks: `cargo xtask lint-content` for the pinned version rule, and `cargo xtask ci` on the branch. The pull request's own workflow runs show that each changed workflow still runs.
- A major upgrade moves an action to a new major tag.
