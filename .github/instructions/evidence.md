# Evidence and testing

A check counts as evidence when it could have failed but passed against the artifact ([Evidence decides](../../docs/design/principles.md#p13-evidence-decides)). Examples include an experiment, a test traced to a requirement, or a screenshot from a real run. Cite the check, the command or capture that produced it, and its result.

- Every code change must include both test updates that exercise the change and documentation updates that explain it, in the same pull request.
- Write tests before code. Give each test a name, criteria, input, and expected outcome. Lock the tests and their criteria before implementation and don't change the criteria afterward.
- Use red-green test-driven development: write a test for the missing behavior, run it against the unchanged implementation, and confirm it fails for the expected reason (red). Implement the behavior, then run the same test and confirm it passes (green).
- Run the Azure Double implementation under test and assert the behavior the test names. Mocks can stand in for dependencies, not for the Azure Double code whose behavior the test claims to verify. A test that exercises only mocks, makes no assertion, asserts a different behavior, or serves as a placeholder doesn't count.
- Keep tests hermetic. Follow the [acceptance environment](../../docs/design/factory.md#acceptance-environment) and [Tests control every input](../../docs/design/principles.md#p7-tests-control-every-input). Give each run its own acceptance container. Derive container names, networks, volumes, directories, and state from the run's identity. Choose ports at run time. Never read, change, or remove another run's resources or change host-wide settings. Clean up only what the run created.
- Never weaken, skip, delete, or mark a test as expected to fail to make a change pass. Fix a known defect with a test that passes after the fix. Have someone other than the test's author check it against the locked criteria.
- Use the repository's existing checks when available. Never invent a test command or claim a check passed without running it. Report what changed, the results of the checks, and any limitations.
