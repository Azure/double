# Link-local addresses

A cloud host serves some endpoints at fixed link-local addresses that released clients call by default. The managed identity endpoint, for example, is the [Instance Metadata Service at 169.254.169.254](https://learn.microsoft.com/en-us/azure/virtual-machines/instance-metadata-service), port 80. Some clients take an endpoint override, as the [client endpoint probes](../../client-endpoints.md) record for IMDS, but a test of the default path sets none. A product that emulates such an endpoint listens on that address, so the acceptance suite lists it in `addresses`. The [acceptance check](../../../factory/checks/acceptance/README.md) then adds each address to the loopback interface of the run's network namespace, and the run still has no route off the host.

## How the check adds an address

1. Before any container starts, the check confirms that you approved the suite's `tools` image, as [Approve the tools image](#approve-the-tools-image) describes, and asks Podman whether it runs rootless. On any other engine it exits 2 with `a suite with addresses runs only on rootless Podman`, and no container starts. On a rootless engine, a capability a container gets applies only inside the engine's user namespace. The report records `rootless`.
2. A holder from the suite's `tools` image runs `acceptance-tools hold` with `--network none` and owns the namespace.
3. A setup container joins the holder's namespace and runs `acceptance-tools addresses <address>...` as its entry point. It runs with `--cap-drop all --cap-add NET_ADMIN`, `--security-opt no-new-privileges`, a read-only root file system, and a 30-second limit. The program checks every address before it adds the first, then runs `/usr/sbin/ip address add <address>/32 dev lo scope host` with only fixed words and the addresses it parsed. The suite supplies no command. The setup container exits before the product starts.
4. The product, the name recorder, the probes, and the clients join the holder's namespace with no added capability. The recorder answers the suite's `hosts` with 127.0.0.1 in that namespace too.

The addresses stay on the loopback interface, so the boundary probe still requires both external connections to fail. The check adds `NET_ADMIN` only to the setup container, and only in the run's own namespace. After the run, the check inspects every container. The [report's inventory](../../../factory/checks/acceptance/README.md#report) lists each container's added and effective capabilities, whether it ran privileged, whether its root file system was read-only, whether it could gain new privileges, and its time limit. Each of these adds a reason, and the run isn't accepted:

- A container other than the setup container adds a capability, or holds `NET_ADMIN` or `SYS_ADMIN`.
- The setup container adds or holds anything other than exactly `NET_ADMIN`.
- Any container runs privileged.
- The setup container's record doesn't show a read-only root file system, no new privileges, and the 30-second limit.

With `--control`, the control run starts its own holder and setup container, and the check inspects them with the same rules. With `--replay`, the check starts the product the same way, and the container that runs a service page's demonstrations joins the holder's namespace too, so a demonstration that calls a declared address reaches the product there.

## Which addresses a suite can list

Each entry is one IPv4 address in 169.254.0.0/16, bare or with a `/32` suffix. The check exits 2 with `address <entry> is not a single link-local IPv4 address in 169.254.0.0/16` for any other entry, including a public address, a loopback address, a wider prefix, or an IPv6 address. A public address on the loopback interface would answer calls meant to leave the host. The setup program checks the same rule again inside its container, so it adds nothing when any entry is refused.

## Name the tools image by digest

The setup container runs from the `tools` image with `NET_ADMIN`, so a suite with `addresses` names that image by its name and full content digest, `<name>@sha256:<64 lowercase hexadecimal digits>`. The name is an image name as Podman writes one: an optional registry host and port, path components of lowercase letters and digits joined by `.`, `_`, `__`, or dashes, and an optional tag. A tag alone, a digest of another length or in capitals, or a digest without a valid image name exits 2 with `a suite with addresses names its tools image by digest`. A later build under the same tag doesn't change the image a pinned suite runs.

Podman gives a local build a digest. Build the tools image with `--iidfile`, as [Run the tests](../../../factory/checks/acceptance/README.md#run-the-tests) does, and read the digest of the image ID that build wrote, not of the tag, which another build can move in between. The command prints the whole digest, `sha256:` included, so put it after the `@`:

```console
podman image inspect --format '{{.Digest}}' "$(cat "$iid")"
```

```toml
tools = "localhost/acceptance-check-tools@<digest Podman prints>"
addresses = ["169.254.169.254"]
```

The report's `images` records the image ID that reference resolved to, and every tools container in the run starts from that ID. The inventory records each container's `image`.

## Approve the tools image

A suite file chooses its `tools` image, and a digest fixes which bytes run but not that they were built from the check's Containerfile. So the check runs the setup container only from an image you approve: set `ACCEPTANCE_TOOLS_IMAGE` to the reference you built, and put the same reference in the suite:

```bash
export ACCEPTANCE_TOOLS_IMAGE="localhost/acceptance-check-tools@$(podman image inspect --format '{{.Digest}}' "$(cat "$iid")")"
```

For a suite with `addresses`, the check exits 2 before it calls Podman when the variable is unset or empty, when it isn't a name and full digest, or when it differs from the suite's `tools`. A suite without `addresses` starts no setup container and needs no approval.

## Sample suite and tests

[addresses.toml](../../../factory/checks/acceptance/tests/fixtures/addresses.toml) is a complete suite with two addresses, `169.254.169.254/32` and `169.254.170.2`. Its product listens on each, port 80, before it listens on its ready port, 127.0.0.1 port 8080. Its runner asks the product by the suite's host name on port 8080 and at each link-local address, and passes a case only on status 200 with the server's directory listing. Its `tools` names the image by tag, so replace it with the digest reference above before running it.

The address tests in the check's `acceptance` test target read the digest reference from the `ACCEPTANCE_TOOLS_IMAGE` environment variable, which also approves it for the check, and every address test in the run uses that image:

- With both addresses declared and `--control`, all three cases pass, so setup added every address, not only the first. The trace ties each of the two link-local cases to its pack case, the boundary stays closed, the holder, setup container, recorder, and boundary probe each start from the approved image's ID, and only the setup container adds and holds `NET_ADMIN`, with its restrictions. In the control run, each case records a failure, as the control requires: the call by name reaches the control product, which closes the connection (`RemoteDisconnected` or `ECONNRESET`), and each link-local call is refused (`ECONNREFUSED`), because the address exists but nothing listens on it. The test doesn't move the tools image's tag during a run.
- Without the addresses, both link-local calls fail with `ENETUNREACH`, while the call by name still passes, and no holder or setup container starts.
- With both addresses declared and `--replay`, a demonstration that calls each address from the product image exits 0 and prints the product's `200`, and the inventory holds the same holder, setup container, and capabilities as a client run.
- On rootless Podman, in a disposable `--network none` namespace, the setup program with the setup container's capability and restrictions refuses each entry outside 169.254.0.0/16 even after a valid one, and an empty list. The loopback interface's addresses are the same afterward. The run harness reserves, labels, and removes every container this test starts, so it never touches another run's containers.

The `refused` test target runs the check with a stand-in for Podman and needs no engine. It shows that the check refuses a suite with a non-link-local address, a tools image not named by an image name and a full digest, or a tools image that `ACCEPTANCE_TOOLS_IMAGE` doesn't approve, before it calls Podman. For a client run and for a replay, it refuses a rootful engine after one `podman info` call, before any run starts.
