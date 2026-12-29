# Azure DevOps acceptance clients

The [Git acceptance driver](git_smart_http.rs) runs the released Git 2.98.0 client against a separately started Azure Double. Build the `devops_git_smart_http` example with the `engine` feature. Run it in the offline acceptance network with `DEVOPS_GIT` set to the absolute path of the pinned Git executable, `DEVOPS_ORIGIN` set to the product's `https://localhost:<port>` Azure DevOps origin, and `DEVOPS_ROOT` set to the exported root certificate from the same product. The image also needs `curl` for the separate REST fixture calls. Pass `--list` to print the scenario names, and `--test` followed by one of them to run it. To use another Git release, set `DEVOPS_GIT_VERSION` to the version that `git --version` prints after `git version `. Each invocation gets its own Git home and organization, and checks the Git version before sending requests. The driver uses its own executable as Git askpass for the challenge and proactive authentication cases, and as a Git `pre-push` hook that moves a branch through REST for the atomic push case.

The [devops_git test](../../../crates/azure-double/tests/devops_git.rs) builds the driver, starts Azure Double, and runs every scenario with the `git` and `curl` on `PATH`, whichever versions those are. The [Coverage workflow](../../../docs/continuous-integration.md#test-coverage) runs it on each pull request and each push to `main`. Run it from the repository root:

```bash
cargo test --locked -p azure-double --features engine --test devops_git
```
