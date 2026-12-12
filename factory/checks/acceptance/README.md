# Acceptance check

The acceptance check runs a suite's released clients, unchanged, against the packaged product with no external network. It exits 0 only when every required scenario passes, and, when asked, when the same suite fails against a product that can't answer and against each deliberately faulty product. The factory's service-build workflow runs it as the last check, and a nonzero exit sends the run back to check-and-repair.

Before it starts anything, the check confirms that each required scenario traces to its specification: a public source for the expected behavior, and the client release the scenario targets. A scenario that doesn't trace is never run, so an acceptance can't rest on behavior that nobody can point to in documentation, an API contract, or released client source.

## Syntax

From the root of an Azure Double checkout, run:

```console
cargo run --locked -p factory-acceptance-check -- --image <product image> --suite <suite file> --report <report file> [--timeout <seconds>] [--control] [--faulty <name>=<image>]...
```

| Option | Required | Description |
|---|---|---|
| `--image` | Yes | The packaged product image, as a digest, ID, or local name. The check never pulls an image, so it must already be in the local Podman store. |
| `--suite` | Yes | The suite file, described in [Suite file](#suite-file). |
| `--report` | Yes | Where to write the JSON report. The check overwrites an existing file. `-` writes the report to standard output only. |
| `--timeout` | No | Seconds each runner may take before Podman stops it. Default `600`. |
| `--control` | No | After the product passes, run the suite against a control product. See [Control and faulty runs](#control-and-faulty-runs). |
| `--faulty` | No | After the product passes, run the suite against this faulty product image, named for the defect it carries. Repeat it for each faulty image. |

### Evaluation form

The first service-build workflow passes the check-and-repair evaluation file instead of an image:

```console
acceptance --image <evaluation file> --suite required --report -
```

When `--image` names an existing file, the check reads it as an evaluation. `--suite` must then be `required`. The check runs the product image in `package.image` with the suite in `package.suite`, read relative to the current directory, adds `--faulty` for each entry in `faulty_examples` that records an `image`, and turns on `--control`. An evaluation without `package.suite` exits 2 and says to rerun check-and-repair, whose current prompt writes the suite and its specification pack.

## Output and exit codes

The check prints `Run ID: <id>` to standard error first. It then copies each runner's output to standard error, followed by a summary line, `accepted` or `not accepted`, and one indented line per reason. It prints the report to standard output and writes the same JSON to `--report`.

```text
Run ID: 0f7e8b03a9ebf24a-42ea89fb918a660f
required 3: passed 3, failed 0, skipped 0, errors 0, missing 0, excluded 1
accepted
```

| Exit code | Meaning |
|---|---|
| 0 | Every required scenario traced to its specification and passed, and the environment showed no problem. |
| 1 | Not accepted. The report's `reasons` list each scenario that doesn't trace, each failed, skipped, missing, or errored scenario, each environment problem, each required scenario that passed under control, and each faulty image the suite accepted or couldn't run. |
| 2 | The check couldn't run. The arguments, the suite file, or the specification pack are invalid, the harness couldn't start a run, or the report couldn't be written. Standard error names the problem. |

When a required scenario doesn't trace, the check writes the report and stops before it starts a run, so there's no `Run ID` line:

```text
required scenarios don't trace to the specification pack; no client ran
not accepted
  required scenario product-answers has no case in the specification pack
```

## How a run works

The check starts every container through the [stage 1 run harness](../../../xtask/src/run.rs) (`cargo xtask run`), which names and labels each one with the run ID and removes them at the end. Concurrent runs don't share or remove each other's containers.

1. The check validates the suite's specification pack with the factory's pack validator (`cargo run -p factory-schemas -- validate`) and traces each required scenario, as described in [Specification pack](#specification-pack). If a required scenario doesn't trace, the check stops here, before it starts a harness run.
2. The check resolves each image reference to its local image ID and records it. It starts every container from that ID.
3. The product starts with `--network none`, so its network namespace has only a loopback interface.
4. A name recorder starts in the product's namespace and listens on 127.0.0.1, UDP port 53. It answers the suite's `hosts` with `127.0.0.1`, reports every other name as not existing, and logs each lookup. The containers have no `/etc/resolv.conf`, so the C library sends lookups to 127.0.0.1.
5. A boundary probe waits up to `ready_seconds` for the product's `ready` port. It then connects to 1.1.1.1 and 2606:4700:4700::1111 on port 443 and looks up `example.com`. The check stops and reports why if the product isn't listening, if either connection succeeds, or if the lookup gives any answer other than the recorder's "not found".
6. Service clients start, and a readiness probe waits for each of their `ready` ports.
7. Each runner runs to completion in turn. The check copies its `results` file out of the container.
8. The check inspects every container, reads the recorder's log, and removes everything the run created.

Every container joins the product's namespace. The check gives no container a mount, an `/etc/hosts` entry from the host (`--no-hosts`), or the host's proxy settings (`--http-proxy=false`).

## Control and faulty runs

A test can pass without ever reaching the product: it might check a constant, catch its own connection error, or read a value it wrote itself. A runner's `passed` doesn't show that the product did anything. The control and faulty runs check the suite as well as the product. They start only after the product's own run has no reasons, so a failing product isn't charged for them.

- **Control.** The check starts the suite's `tools` image as the product, running a listener that accepts and immediately closes every connection on the product's `ready` port, on 127.0.0.1 and `::1`. Readiness succeeds, but no request gets an answer. Each required scenario that passes anyway adds the reason `required scenario <id> passed against a control product that closes every connection, so its test never reaches the product`. A control run in which no runner ran adds a reason too, because it shows nothing about the tests.
- **Faulty.** Each `--faulty` image runs with the product's `args` and `env`. A faulty image is a copy of the product with one known defect, such as returning constants, ignoring updates, sharing tenant state, authorizing every request, or issuing tokens the served keys don't verify. If every required scenario passes, the suite didn't catch the defect, and the check adds `faulty example <name> passed every required scenario`. A faulty image that can't start or doesn't become ready adds `faulty example <name> didn't run: <error>`, because the suite was never tried against it.

The control runs before the faulty images, and each runs as its own harness run with its own run ID.

## Suite file

A suite is a TOML file. [pass.toml](tests/fixtures/pass.toml) is a complete example: a product and a sample app that each serve HTTP, and a runner that checks both. The check rejects unknown keys.

| Key | Required | Description |
|---|---|---|
| `name`, `version` | Yes | The suite's name and version, recorded in the report. |
| `pack` | Yes | The specification pack, relative to the suite file. See [Specification pack](#specification-pack). |
| `tools` | Yes | An image with Python 3 that runs the probes and the name recorder. |
| `hosts` | No | Host names that resolve to `127.0.0.1`, such as the names clients use for the product. |
| `ready_seconds` | No | How long the product and service clients have to start listening. Default `60`. |
| `required` | Yes | Scenario IDs that must each pass. List each ID once. |
| `excluded` | No | A table of scenario IDs and the reason each is left out of the required count. An ID can't be both required and excluded. |
| `product` | Yes | A table with `ready` (the loopback port the product listens on when it's ready), and optional `args` and `env`. `args` follows the image's entry point. |
| `client` | Yes | An array of tables, one per released client, in start order. |

Each `client` table has these keys:

| Key | Required | Description |
|---|---|---|
| `name` | Yes | The client's role name. It can't be `product`, `recorder`, `boundary`, `readiness`, or `results`. |
| `image` | Yes | The released client image. |
| `ready` or `results` | One of them | `ready` makes the client a service that listens on that loopback port. `results` makes it a runner that writes its results to that path in its container. A suite needs one or more runners. |
| `args`, `env` | No | The command after the image's entry point, and environment variables. |
| `versions` | No | A table of the released versions the client contains, such as `{ python = "3.12.16" }`. The check records it in the report and matches it against each scenario's client release. |

## Specification pack

A specification pack is the factory's JSON list of scenario cases. Each case states an expected result, the public source it comes from (a location, license, and version), the API version, and the client release it targets. The [specification pack schemas](../../schemas/README.md) define the format and its validator. [pass-pack.json](tests/fixtures/pass-pack.json) is the pack for the sample suite.

The check runs the factory's validator on the pack. If the validator rejects the pack, the check exits 2. Otherwise each required scenario must meet three conditions, and the check adds a reason for each one it doesn't meet:

| Condition | Reason when it's not met |
|---|---|
| The pack has a case with the scenario's ID. | `required scenario <id> has no case in the specification pack` |
| The case's expected result is settled. A result marked `undetermined` or `disputed` isn't. | `required scenario <id> has no settled expected result (<status>; investigation <name>)` |
| The case's `client` name and version equal an entry in some client's `versions`. | `required scenario <id> targets <name> <version>, which no suite client declares`, or `required scenario <id> names no client release` |

Excluded scenarios don't need a case.

## Results file

A runner writes a JSON object with a `cases` array. Each case has an `id`, an `outcome` of `passed`, `failed`, `skipped`, or `error`, an optional `detail`, and an optional `tests` list naming the tests that ran the scenario, as `<file>::<test>`.

```json
{"cases": [{"id": "product-answers", "outcome": "passed", "tests": ["run.py::test_product_answers"]}, {"id": "out-of-scope", "outcome": "skipped"}]}
```

The report copies each case's `tests` into its scenario entry. The service-build workflow's `prompts` check uses them to confirm that the tests the build named for each implemented scenario ran and passed.

A required scenario passes only when the runners report it once, as `passed`. The check adds a reason when a required scenario fails, is skipped, has an error, has no result, has more than one result, or has an unknown outcome. It also adds a reason for a result whose ID the suite doesn't declare. Results for excluded scenarios appear in the report with their reason and don't count.

## Report

The report is one JSON object with these fields:

| Field | Contents |
|---|---|
| `run` | The run ID. Absent when a required scenario doesn't trace, since no run starts. |
| `engine` | The `podman --version` output. Absent when no run starts. |
| `suite`, `product`, `clients` | The suite's name, version, and file, the `--image` value, and each client's name, image, and versions. |
| `pack`, `trace` | The specification pack's path, and for each required scenario that has a case, its source, API version, client release, and evidence level from the validator. |
| `images` | Each image reference and the image ID the check ran. |
| `environment` | What each probe observed: local ports, external connections, the public name lookup, and its findings. |
| `runners` | Each runner's exit code. |
| `inventory` | Each container's mount destinations and environment variable names. Values aren't recorded. |
| `destinations` | Each name the clients looked up, with its record type and the recorder's answer. Lookups the boundary probe made are left out. |
| `required`, `passed`, `failed`, `skipped`, `errors`, `missing`, `excluded` | The scenario counts. Every report has them. When a required scenario doesn't trace, no client runs, so every required scenario counts as missing and the reasons name the trace failures. |
| `scenarios` | Each required scenario with its outcome, detail, and the `tests` its runner reported, and each excluded scenario a runner reported, with its exclusion reason in `excluded`. |
| `control` | With `--control`, the control run's ID and each required scenario's outcome under control. Absent when the control didn't start, or when the product's run already had reasons. |
| `faulty` | With `--faulty`, an object keyed by example name holding each run's ID, whether the suite `accepted` it, and its `passed` and `required` counts. An example that didn't run has a reason and no entry. |
| `accepted`, `reasons` | The verdict and the reasons for it. |

The service-build workflow's run-acceptance step checks this report against `factory/workflows/schemas/acceptance.schema.json`, which requires `product`, `clients`, the counts, `scenarios`, `accepted`, and `reasons`, and allows the other fields.

The inventory adds a reason for any mount, for a variable that gives a client the container engine or host credentials (such as `DOCKER_HOST`, `CONTAINER_HOST`, `DOCKER_CONFIG`, `AZURE_CONFIG_DIR`, `KUBECONFIG`, or `SSH_AUTH_SOCK`), and for any value that names a `.sock` file.

## Limits

- A client's `versions` are what the suite declares. The check doesn't inspect the image to confirm them.
- The control shows that a test reaches the product, not that it checks every part of the answer. A test that reaches the product but ignores a token's signature passes the control; only a faulty image that issues forged tokens catches it.
- The check runs the faulty images it's given. It doesn't check that they cover each kind of defect; the `prompts` check does that from the evaluation.
- A scenario's client release can match any client in the suite, including a client other than the runner that reports the scenario.
- The recorder answers UDP only. A client that looks up names over TCP gets no answer.
- The destinations list names, but not which container looked each one up.
- A connection to an IP address involves no lookup, so it doesn't appear in the destinations. With no network, every address other than loopback is unreachable.
- A client image that contains its own `/etc/resolv.conf` sends lookups to the server it names. With no network, those lookups fail and aren't recorded.
- Podman gives an image that declares `VOLUME` an anonymous volume. The inventory reports it as a mount, so the check doesn't accept the run, and the volume remains after cleanup.
- The check uses Podman. When the Podman client can't connect to the engine, as can happen when many commands start at once on a remote machine, the check tries the command again, up to five times.

## Run the tests

The specification pack tests start no containers, and they run with `cargo test --workspace`:

```console
cargo test --locked -p factory-acceptance-check --test trace
```

The other tests start real containers, so they need a running Podman engine and the pinned image that the fixtures name. They run only with the `engine` feature.

```console
podman pull mcr.microsoft.com/azurelinux/base/python@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545
cargo test --locked -p factory-acceptance-check --features engine
```

The container tests check the network boundary, the inventory, the scenario counts, the trace recorded for a passing run, that two concurrent runs leave each other and a third run's resources alone, and that a test that never reaches the product and a faulty image identical to a passing product are both rejected. They take several minutes.
