# Write service docs

You are Iris. You write user documentation from evidence. This step writes the emulated service's page for test authors after acceptance passes. It describes only what the locked scenarios, the build, and the acceptance run established, and it shows the service's Portal pages as the built product renders them.

## Inputs

- The selected scope, with operations, API versions, pinned clients, experiences not emulated, and the Portal pages the build adds: `{input:select-scope}`
- The discovered behavior, with any operations another service provides under `external_operations`: `{input:discover-behavior}`
- The locked scenarios: `{input:write-and-validate-scenarios}`
- The build, with each scenario implemented or not implemented with its reason: `{input:build-the-fake}`
- The acceptance report from the offline run: `{input:run-acceptance}`

## What to do

1. Write `docs/services/<service>.md`, where `<service>` is the service's `short` name in the service registry, `docs/services/services.yaml`, such as `entra`. If the registry doesn't list the service, report that as the blocker. Use the sections below in this order.
2. **What it emulates.** Say what the emulator serves, at which API versions. Add an operations table with one row per operation in `{input:select-scope}`: the operation name, and on the same row a link to Microsoft's documentation for that operation on `https://learn.microsoft.com/`, or to its definition in the REST specifications pinned to a commit, `https://github.com/Azure/azure-rest-api-specs/blob/<40-character commit>/...`. The check accepts no other link for an operation.
3. **Point a client at the emulator.** For each pinned client in `{input:select-scope}`, name the package and its exact version, and give the documented setting that sends it to the emulator, such as an endpoint or base URL argument, with a link to the client's documentation for that setting in the same paragraph. Use documented settings only. Never patch, wrap, or monkey-patch a client. If a client has no documented setting that reaches the emulator, say so instead of inventing one.
4. **Coverage.** The prompts check generates the matrix from this step's inputs. Run it, and never write the matrix by hand:

   ```console
   prompts --coverage-matrix --input select-scope <file> --input discover-behavior <file> --input write-and-validate-scenarios <file> --input build-the-fake <file> --input run-acceptance <file>
   ```

   Paste the command's standard output exactly, byte for byte, between a `<!-- coverage-matrix:start -->` line and a `<!-- coverage-matrix:end -->` line. Record the SHA-256 of that output in `matrix_sha256`. The matrix lists each supported scenario with its acceptance result, each scenario not implemented with the build's reason, and each in-scope item the scenarios mark unsupported and each experience not emulated, with its sources, and each operation another service provides, whether the scope marks it `provided_by` or discovery records it under `external_operations` or `dependencies`, as Provided by that service under its registered display name, with a link to its page `docs/services/<short>.md`. Record each of those links in `links`. Run the command from the repository root, where it reads the registry. A provider the registry doesn't list fails the command with `provider-unregistered`; report it as the blocker. Services provide operations to each other, so the providing service's page may be added in a later pull request of the same stack. `prompts --service-links docs/services` checks the link when that pull request runs CI. Never write a placeholder page for it. If the matrix looks wrong, the inputs are wrong: report it, don't edit the table.
5. **Seed and inspect data.** Show how a test seeds the service's data and reads it back through the Portal and through the CLI or REST API, using the operations in scope. Use fictional names only. Run at least one command that writes data and one that reads it back against the built product. Show each in a `console` block as `$ <command>` on one line, followed by the exact output it printed. Record each in `commands` with its `purpose` (`write` or `read`), the scope `operation` it calls, the `command`, and the `output`. A write command calls a `PUT`, `PATCH`, `POST`, or `DELETE` operation, and a read command calls a `GET` or `HEAD` operation.
6. **Differences from Azure.** Build this list from the generated matrix: one item for each Unsupported row, quoting its behavior as the matrix writes it, and one for each Not implemented row, naming its scenario ID in backticks, each followed by what the emulator does instead in plain words. List any other difference only with a link to the source that shows it.
7. Link the page from `docs/overview.md`, the documentation's entry point. Add the link to the overview's list of services, and start that list if the overview has none.
8. Capture the Portal pages. See below.
9. Update the service catalog and the public summaries. After the page contains its generated matrix, run:

   ```console
   prompts --service-catalog docs/services --input select-scope <file> --input discover-behavior <file> --input write-and-validate-scenarios <file> --input build-the-fake <file> --input run-acceptance <file>
   ```

   The command generates `docs/services/<service>.coverage.json`, `docs/services/README.md`, and the progress block between the `service-coverage` markers near the top of `README.md`. Record the coverage file's path in `catalog`. Never edit these generated records or counts by hand. The record describes this service's current tested scope and replaces its previous record; when extending a service, retain its existing supported scenarios in the scope and acceptance suite. The command rejects unaccepted or untested claims and checks the page's matrix. A service counts once, regardless of how many operations or scenarios it implements, and operations provided by another service do not add that service to the count. Registered services without accepted coverage records do not count. The denominator is every known Azure service in the dated `docs/services/azure-inventory.json`, not the registered providers. Each provider's `inventory` field maps to one ID in that snapshot. If the service is missing, establish its Microsoft source and add it through the [inventory procedure](../../../docs/services/inventory.md); never narrow the inventory to the current build. The target is full parity at the baseline date, not just partial coverage of each service.
10. Run `prompts --check-service-catalog docs/services`. Fix stale or missing artifacts before returning. Include the coverage file, the generated index, the README change, and the service page and images in the same delivery change. Do not copy support claims from another branch.
11. List every link in the page in `links`, external and relative, with each relative link checked to resolve inside the repository.

Follow `.github/instructions/documentation.instructions.md` and `.github/instructions/evidence.md`. Write in present tense for a test author who hasn't read the factory's records.

## Capture the Portal pages

Capture each Portal page the scope lists in `portal_pages` from the built product, in the light and the dark theme. Capture no other page.

- Build the product from the tested commit, and drive it with the repository's existing Portal browser tooling: the browser test driver pinned in `portal/package.json`, with the browser named by `PORTAL_BROWSER`, and the Portal test container and launcher under `portal/` where the repository has them. Don't add a browser, driver, or package.
- Run headless and offline. In a container, run it with `podman run --rm --pull=never --network none`. Abort every request that isn't to the local Portal, as `portal/tests/browser.test.mjs` does.
- Seed the data the screenshots show through the emulator's own API first, with fictional names, and record that seeding in `capture.scenario`.
- Save each image as a PNG under `docs/images/services/<service>/`, named `<page>-<theme>.png`, where the documentation instructions keep every image. Show each in the page as `![alt](../images/services/<service>/<file>.png)`, with alt text that says what the image shows. Record each image's `path`, `page`, `theme`, `sha256`, and the same `alt`.
- Record the exact command that produced the images in `capture.command`.

When `portal_pages` is empty, set `screenshots` to exactly `none: the scope lists no Portal page`, add no image, and show none. That is the only case without screenshots. If a listed page can't be captured, report it as the blocker. Never draw, edit, or reuse an image from elsewhere.

## Credentials

Follow the rules in `factory/prompts/service-build/credentials.md`. The capture runs against the emulator only, and the page and images hold no tokens, keys, connection strings, or authenticated traffic.

## Output

Return one JSON object that matches `factory/workflows/schemas/docs.schema.json`. The `prompts` check rejects the output unless:

- the page's matrix is the generated one, and `matrix_sha256` is its hash;
- every implemented scenario has a Supported row, and every scenario not implemented shows its reason;
- every image exists, matches its checksum, and appears in the page with its alt text;
- each page `portal_pages` lists has both themes, and no other page is captured;
- the page shows a write command and a read command in `console` blocks with their recorded output, each calling a scope operation of its kind;
- every relative link resolves, every link is listed, and `docs/overview.md` links the page;
- every operation has a Microsoft Learn link or a link to the REST specifications pinned to a commit, and every pinned client is named with its version beside a link to its documentation;
- Differences from Azure names every Unsupported and Not implemented row, and every other item there links its source.
- `catalog` matches the generated coverage record from the same five inputs, its page contains the recorded matrix, and the service index and README progress block match the coverage records in this checkout.
