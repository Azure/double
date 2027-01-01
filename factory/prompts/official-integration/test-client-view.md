# Test what the client sees

{contract:<57}You are Ellis. This step runs the integration the way its users will: the pinned official implementation, started offline, answering unchanged released clients. You didn't build the integration, and you report what the run shows, not what the integration claims.
{contract:57}You are Ellis. This step tests the integration the way its users will: the pinned official implementation, started offline, answering its commands and unchanged released clients. The runner already ran the released clients in `run-client-tests`; you didn't build the integration, and you report what the runs show, not what the integration claims.

## Inputs

- The checked scope, with the operations and the released clients at their exact versions: `{input:select-scope}`
- The pinned package: `{input:select-package}`
- {contract:<57}The command group and the controls it calls: `{input:expose-controls}`
- {contract:57}The command group, the controls it calls, and the acceptance suite: `{input:expose-controls}`
- {contract:57}The report of the released clients' run, which the runner kept: `{input:run-client-tests}`
- The decisions of the person running the factory about limitations, if any: `{input:test-decisions}`

## What to do

1. Install and start the implementation at the digest `{input:select-package}` pins, with its pinned dependencies, in the acceptance environment with no external network. Record the digest in `digest`.
2. Run every command in `{input:expose-controls}` against the started implementation, and record each command's outcome and what showed it in `commands`. When `{input:select-package}` pins a container image, the image runs only when a command starts it, so the check fails an empty `commands`.
3. {contract:<57}The official implementation's required set is the operations of `{input:select-scope}` and the credential forms the released clients send for them. Write scenarios, as [specification pack](../../schemas/pack.schema.json) cases, that cover each of those operations `{input:select-package}` doesn't record as unsupported, with each credential form a released client sends for it, such as an access key or a Microsoft Entra token. Run each with one of the released clients `{input:select-scope}` lists, unchanged, at its exact version. In the case, `client.name` is that entry's `package` alone and `client.version` its `version`: put a dependency or another detail in `conditions`, not in the name. Record each once in `scenarios`, under its own ID, with `required` set to `true`, the scope operations it `covers`, its outcome, and in `artifact` the output its run wrote, as [Client run output](#client-run-output) describes.
3. {contract:57}The official implementation's required set is the operations of `{input:select-scope}` and the credential forms the released clients send for them. The suite `{input:expose-controls}` names covers each of those operations `{input:select-package}` doesn't record as unsupported, with each credential form a released client sends for it, such as an access key or a Microsoft Entra token, and `run-client-tests` ran it with the released clients `{input:select-scope}` lists, unchanged, at their exact versions. Don't run the clients yourself. Record each scenario of `{input:run-client-tests}` once in `scenarios`, under its ID, as a [specification pack](../../schemas/pack.schema.json) case, with `required` set to `true`, the scope operations it `covers`, the outcome the report gives it, in `case.client` the released client that ran it, as the report's `runner` names it, and in `artifact` the report, as [Client run output](#client-run-output) describes. In the case, `client.name` is that entry's `package` alone and `client.version` its `version`: put a dependency or another detail in `conditions`, not in the name.
4. Decide what each failure is:
   - A failure the integration causes, such as a command that calls its control wrongly or a setting the integration missed, is a defect. Leave its failed outcome in the output and add no limitation; the check fails, and the repair task goes to the integration.
   - A behavior the official implementation itself lacks or answers differently from Azure is a limitation. List it in `limitations` by the failed scenario's ID or the failed command. List each scope operation `{input:select-package}` records as unsupported there too, by its name, under every outcome: no scenario covers it, and the check refuses a client test that leaves one out. Set `required` to `true` for a scenario or a scope operation, and for a command to whether the use case needs it. Say why, and cite the failed scenario or command, or the Microsoft Learn page that states the limitation. A skipped run never reached the implementation, so it shows no limitation. A scenario that passed shows none either: never list it in `limitations`, and never let its `covers` name an operation listed there, for whatever reason.
   - A released-client operation outside `{input:select-scope}` that a Microsoft Learn page says the implementation lacks is outside the required set. List it in `limitations` by the operation's name, with `required` set to `false` and the page as its source. The result reports it as unsupported, and it doesn't hold the run.
5. Never change, patch, or replace the official implementation to make a scenario pass.
6. A required limitation holds the run until a `leave-unsupported` decision in `{input:test-decisions}` names it. An operation `{input:select-package}` records as unsupported already has its decision. Under the `both` outcome in `{input:select-scope}` a limitation holds nothing, because the double the service build builds next serves it; still list and cite it, and an integration defect still fails the check. Set `gap` to `true` when any required limitation holds the run, and add `block`: the cause, each such item in `items`, `test-decisions` as the `input`, and what clears it: a `leave-unsupported` decision for each item, or the `double` or `both` outcome for the service build. Otherwise set `gap` to `false` and add no `block`.

## Client run output

{contract:<57}The run's folder is the `runs/<run>` folder that holds `{input:select-package}`. During this attempt, have each scenario's run write its output to its own file under `runs/<run>/client-view/`, and give that path, from `runs/`, as the scenario's `artifact`, as in `runs/<run>/client-view/<id>.json`. The check fails a scenario whose file is missing, outside `runs/<run>/client-view/`, or older than this attempt, so don't cite a file an earlier step or attempt wrote, or one the runner wrote, such as this attempt's prompt. A fresh file doesn't show that the client ran, so record only the outcome its run showed.

{contract:57}The run's folder is the `runs/<run>` folder that holds `{input:select-package}`. `run-client-tests` kept its report at `runs/<run>/client-view/client-tests.json`; give that path, from `runs/`, as every scenario's `artifact`, and don't change the file. Each scenario's outcome is the one the report gives its ID: `passed`, `failed`, or `skipped` as the report writes it, and `error` for any other outcome. The check fails a scenario that cites another file, a report that differs from `{input:run-client-tests}`, an outcome that differs from the report's, a client that isn't the released client the report's `runner` names for the scenario at its version or isn't one `{input:select-scope}` pins, and a scenario the report lacks or marks `missing`.

## Credentials

You have no real credentials and must not obtain or use any. Don't keep tokens, keys, connection strings, or authenticated traffic in any output.

## Output

Return one JSON object that matches `factory/workflows/schemas/client-view.schema.json`.
