# Check package security

The security check runs authentication, authorization, and tenant-isolation cases against a built package. Each case starts the package, sends a series of HTTP requests, and states the response each request must get. The check fails when the package answers any request differently, so use it after changing how a service checks credentials, roles, or tenants.

## Run the check

From the workspace root, build the check and the fixture package, then run the check on the tenant-store fixtures:

```powershell
cargo build --locked -p factory-security-check --bin security --example tenant-store
target/debug/security --artifact target/debug/examples/tenant-store --fixtures factory/fixtures/security/tenant-store --report -
```

The package is any program that serves HTTP. The check starts it with no arguments, once for each case, so no case sees another case's state. The program's first line on standard output must be a JSON object such as `{"url":"http://127.0.0.1:5000/","ready":true}`. The `url` field gives the address of the running service, and `ready` must be `true`. The check waits 30 seconds for that line and reads and discards the program's later output. It stops the program when the case ends.

The check writes a JSON report to the file named by `--report`, or to standard output when the name is `-`. The report lists each case with its kind, its description, its source, whether it passed, and the responses that differed. Each failed case also adds one line to standard error that names the case and every step that went wrong:

```text
case `reader-cannot-write` failed: step 2 (PUT /items/report as tenant-a-reader): status 204, expected 403; step 3 (GET /items/report as tenant-a-reader): body `second`, expected `first`
```

The check exits with 0 when every case passes. It exits with 1 when a case fails or the fixtures directory has no case files, and with 2 when the arguments are wrong.

`cargo test --locked -p factory-security-check` runs two tests on the tenant store in [`examples`](examples). The first runs the check on the tenant-store cases, which the store must pass. The second runs `tenant-store` on the cases in `sources`, where the check must pass the cases with a versioned and a retrieved source and fail the cases that name no source, have a source that is both versioned and retrieved, or have a retrieval date that doesn't exist.

## Write a case

A fixtures directory holds one JSON file per case, and the file name is the case name. The check reads the `.json` files directly in the directory, in name order, and ignores other files. A case file has these fields, and any other field is an error:

| Field | Meaning |
|---|---|
| `description` | What the case shows, in one sentence. The report repeats it. |
| `kind` | `authentication`, `authorization`, or `tenant-isolation`. The report repeats it. |
| `source` | The documentation, API contract, or client source that establishes the expected responses. The report repeats it. |
| `steps` | The requests to send, in order, to one running package. Each step is `{"request": {...}, "response": {...}}`. |

A request has these fields:

| Field | Meaning |
|---|---|
| `method` | The HTTP method, such as `GET` or `PUT`. |
| `path` | The path, starting with `/`. The check appends it to the path in the package's URL. |
| `token` | Optional. The check sends it as `Authorization: Bearer <token>`. Leave it out to send an anonymous request. |
| `body` | Optional. The request body, sent as text. |

The `source` follows the [source rules for a specification pack](../../schemas/README.md#write-a-scenario), and the check reads it with the same code. A local `location` is relative to the case file. A case whose source is missing or malformed fails, and its line on standard error gives the reason. The check doesn't open the location, so a reviewer confirms that the source says what the case expects.

The tenant-store cases cite [`contract.md`](../../fixtures/security/tenant-store/contract.md), a fictional contract written for these tests. A case for an emulated Azure service cites the service's documentation, its published API specification, or the released client source.

A response has a `status`, the HTTP status code the package must return, and an optional `body`, the exact text it must return. The check doesn't compare the body when the case leaves it out. A response to `HEAD` has no body, as HTTP requires, so the check reads none and compares it as empty text.

The check keeps sending steps after a response differs, so the report shows every difference in the case. It stops the case when a request gets no response, because the package may have stopped.

Each case checks one behavior and confirms it with a later request. For example, `reader-cannot-write` stores an item as a writer, tries to replace it as a reader, and then reads it to confirm the item didn't change. A status code alone can't show that a rejected request had no effect.
