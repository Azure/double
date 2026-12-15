# Azure Double CLI

The `azure-double` command-line program lets people and scripts work with Azure Double from a terminal. Command groups use the form `azure-double <group> [<subgroup>] <command> [arguments]`.

Run `azure-double --help` to see the available command groups and options. Running `azure-double` without arguments shows the same help. Neither invocation starts an emulator or waits for input.

For scripts, use `azure-double --version`. It writes one line to standard output: the package name, a space, and the package version. Help and version both exit with status `0` on success.

An unknown command, unknown option, or extra argument exits with status `2`. The CLI names the unexpected argument on standard error and leaves standard output empty. Run `azure-double --help` to check the spelling and syntax.

## Build the CLI

The [Rust workspace](../CONTRIBUTING.md#build-and-check-the-rust-workspace) builds the executable. From the repository root:

1. Build the package.

   ```console
   $ cargo build --locked -p azure-double
       Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.01s
   $ echo "exit $?"
   exit 0
   ```

   The first build also prints a `Compiling` line for each crate.

2. Run the executable from `target/debug`, as the examples on this page do. To run it by name, add `target/debug` to your `PATH`.

## Show help

The help starts with a notice that Azure Double never stands in for Azure in production. `Usage` lists the options, `Commands` lists the commands that stand alone, `Command groups` lists the groups and the syntax that each one uses, `Management commands` lists the commands that read or change a running Azure Double, and `Options` describes each option.

```console
$ ./target/debug/azure-double --help
Azure Double is a test double. It never stands in for Azure in production.

Usage: azure-double [--help | --version]

Commands:
  start  Run Azure Double on this machine.
  Run 'azure-double start --help' for its options.

Command groups:
  directory   Check a tenant document.
  management  Print the reference for the management commands and API.
  portal      Run the Azure Double portal on this machine.
  Group syntax: azure-double <group> [<subgroup>] <command> [arguments]

Management commands:
  tenant import           Create a tenant from a JSON file of Microsoft Graph resources, or replace one at the version you read.
  tenant list             List the tenants, with how many resources of each kind they have.
  tenant show             Show a whole tenant as a tenant document.
  tenant delete           Delete a tenant and everything in it, at the version you read.
  tenant resource list    List the resources of one kind in a tenant.
  tenant resource show    Show one resource in a tenant.
  tenant resource set     Create a resource in a tenant, or replace one at the version you read.
  tenant resource delete  Delete a resource that nothing else refers to, at the version you read.
  fault list              List the fault rules.
  fault show              Show one fault rule and how many more requests it answers.
  fault set               Answer the next requests on a Microsoft Graph path with 429 Too Many Requests, or change such a rule at the version you read.
  fault delete            Delete a fault rule at the version you read.
  These read or change a running Azure Double.
  Run 'azure-double <command> --help' for a command's options.

Options:
  --help     Show this help.
  --version  Print the package name and version.
$ echo "exit $?"
exit 0
```

## Check a tenant document

A *tenant document* is the JSON file that `azure-double tenant import` reads: one Microsoft Entra tenant, written as the Microsoft Graph v1.0 resources it holds. [Tenants](management.md#tenants) lists its keys and the Graph resource page each one follows. `azure-double directory check <file>` checks a tenant document with the same check the import makes, in [azure-double-directory](../crates/azure-double-directory/src/lib.rs), so a document that passes imports into an empty Azure Double. The command only reads the file: it doesn't change the file, start Azure Double, or contact Azure. Run `azure-double directory --help` to list the command and its syntax.

Check a document after you write or change it, and in a script before you import it. The exit status says whether the document is valid, and the report names the field to fix and the published page that describes it. Use fictional data only; never put a real password or secret in a tenant document.

1. Save this fictional tenant document as `tenant.json`:

   ```json
   {
     "organization": {
       "id": "784a16c7-f35a-4302-aea4-6f8c3619f42c",
       "displayName": "Home",
       "verifiedDomains": [{ "name": "home.test", "isDefault": true, "isInitial": true }]
     },
     "users": [
       {
         "id": "e89b2e30-8b27-434e-886e-ab6c6ded30cb",
         "displayName": "Member",
         "userPrincipalName": "member@home.test",
         "accountEnabled": true,
         "passwordProfile": { "password": "Not-a-real-password-1" }
       }
     ],
     "groups": [
       {
         "id": "3b200c10-c256-4a6e-ab17-77b4b5825602",
         "displayName": "Administrators",
         "mailNickname": "administrators",
         "mailEnabled": false,
         "securityEnabled": true,
         "members@odata.bind": [
           "https://graph.microsoft.com/v1.0/directoryObjects/e89b2e30-8b27-434e-886e-ab6c6ded30cb"
         ]
       }
     ]
   }
   ```

2. Check the document. A valid document prints one line with the tenant ID and how many resources of each kind it holds, and exits with status `0`:

   ```console
   $ ./target/debug/azure-double directory check tenant.json
   {"appRoleAssignments":0,"applications":0,"groups":1,"oauth2PermissionGrants":0,"servicePrincipals":0,"tenant":"784a16c7-f35a-4302-aea4-6f8c3619f42c","users":1,"valid":true}
   $ echo "exit $?"
   exit 0
   ```

On success, the command writes one JSON object to standard output with `valid: true`, the `tenant` ID, and a count for each key of the document other than `organization`, then exits with status `0`. If the file can't be read, isn't JSON, isn't a JSON object, is larger than the 16 MiB a management request can send as `tenant import` sends it, or breaks a rule that `tenant import` enforces, the command writes a JSON object with `valid: false` and an `errors` array to standard error, then exits with status `1`. The check stops at the first problem, as the import does, so the array holds one error with three fields:

| Field | Holds |
|---|---|
| `path` | Where the problem is, such as `users[0].id`. `file` means the file couldn't be read, and `document` means a problem with the document as a whole: it isn't valid JSON, isn't a JSON object, or is too large for `tenant import` to send. |
| `message` | The message `tenant import` gives for the same document, with how to fix it. |
| `doc` | The page that describes the field: the Microsoft Graph reference for the resource or property, or [Tenants](management.md#tenants) for the document as a whole. |

A message can name an ID or sign-in name from the document, as the import's does, but never a password or a client secret. For invalid JSON, it gives the line and column instead of the text. Unknown directory commands and missing or extra arguments exit with status `2` and show the command syntax.

In this run, `bad-id.json` is `tenant.json` with the user's `id` changed to `member`, which isn't a GUID:

```console
$ ./target/debug/azure-double directory check bad-id.json
{"errors":[{"doc":"https://learn.microsoft.com/en-us/graph/api/resources/user","message":"users[0].id is \"member\", which isn't a GUID. Write it as 32 hexadecimal digits in the form 00000000-0000-0000-0000-000000000000.","path":"users[0].id"}],"valid":false}
$ echo "exit $?"
exit 1
```

In this run, the file doesn't exist, so the report names the file as the problem:

```console
$ ./target/debug/azure-double directory check missing.json
{"errors":[{"doc":"https://github.com/Azure/double/blob/main/docs/management.md#tenants","message":"The file can't be read. Check that it exists and that you can read it.","path":"file"}],"valid":false}
$ echo "exit $?"
exit 1
```

The [directory tests](../crates/azure-double/tests/directory.rs) run the check on every document in the [tenant document corpus](../crates/azure-double-directory/tests/corpus.json), which the [import tests](../crates/azure-double-directory/tests/import.rs) also import, and check that both give the same answer.

## Start Azure Double

[Start Azure Double](start-azure-double.md) to run all service listeners, choose ports, and read the startup output.

## Start the portal

`azure-double portal start` runs only the portal listener, with no other Azure Double service. It binds only to `127.0.0.1`, chooses a free port by default, and prints its URL when the listener is ready. Open that URL in a browser. Press Ctrl+C, or send SIGINT or SIGTERM on Unix, to stop the server; the command then exits with status `0`.

The command serves the portal pages and scripts embedded in the executable. It reads no portal files at run time, contacts no CDN, and makes no outbound calls. Browser navigation stays on the loopback origin.

| Command | Behavior |
|---|---|
| `azure-double portal start` | Choose a free port and print a human-readable readiness line. |
| `azure-double portal start --port <port>` | Bind the selected local port. Use `0` to let the operating system choose one. |
| `azure-double portal start --output json` | Print one JSON readiness object containing `url` and `ready: true`. |

Direct requests to `/` and `/about` open the Overview and About pages. The live status view reads `GET /api/status`. That JSON response reports the running portal address, Azure Double package version, and available CLI capabilities. It contains no configuration values or credentials.

Requests under `/api/management` go to the management API, which [Manage Azure Double](management.md) describes. For pages and built assets, `GET` serves the content and `HEAD` returns the same status and headers without the body. Unknown paths return `404`; other methods return `405` with `Allow: GET, HEAD`. If a selected port is already in use, the command prints an actionable error to standard error and exits with status `1`. The [Portal guide](portal.md) describes the pages and status view.

In this run, the portal starts on a free port, which differs on each run:

```console
$ ./target/debug/azure-double portal start
Portal ready at http://127.0.0.1:34449/ (press Ctrl+C to stop)
```

With `--output json`, the readiness line is one JSON object:

```console
$ ./target/debug/azure-double portal start --output json
{"url":"http://127.0.0.1:39373/","ready":true}
```

In this run, a second command asks for the port that the first portal already uses. Standard output stays empty, and the error names the port:

```console
$ ./target/debug/azure-double portal start --port 34449
Port 34449 is already in use. Stop the program that uses it, or choose another port with --port.
$ echo "exit $?"
exit 1
```

## Manage a running Azure Double

The management commands, such as `azure-double tenant import` and `azure-double fault set`, read or change the data of a running Azure Double through its management API. Each one sends one HTTP request to the portal listener, at `http://127.0.0.1:7400/` unless `--portal <url>` names another loopback address, and prints the answer as text, or as the API's JSON with `--output json`. The portal sends the same requests. `azure-double management reference` prints every management command with its request and options. [Manage Azure Double](management.md) describes how to use them and how a provider declares them.

## Banner
When standard error is an interactive terminal, `azure-double` and `azure-double --help` write a small banner to standard error before the help. The banner shows the Azure Double mark, a blue cube tilted on its corner with a half-filled white circle, beside the name and a one-line description. It takes eight lines of art followed by one blank line before the help. The art is 16 columns wide, and the widest line, the one with the description, is 59 columns. The banner is written in one piece and never waits for input. Other invocations, including `--version` and usage errors, never show it, and standard output never contains the banner, color, or escape sequences.

The banner draws the cube in the 256-color palette's blue: index 32, which the standard xterm palette defines as `#0087D7`. The circle uses index 231, which that palette defines as `#FFFFFF`. The contrast ratios here assume the standard xterm palette, because a terminal theme can redefine both colors. The blue has a contrast ratio of 5.45:1 against a black terminal background, 4.32:1 against `#1E1E1E`, and 3.86:1 against white, above the 3:1 that [WCAG 2.1](https://www.w3.org/TR/WCAG21/#non-text-contrast) asks of graphics. The white circle always sits on the blue, at 3.86:1. The name and description use the terminal's own text color.

The banner and color follow where standard error goes, and the following table shows each case.

| Standard error | `NO_COLOR` | Result |
|---|---|---|
| Interactive terminal | Unset or empty | Banner in color |
| Interactive terminal | Any other value | Banner without color: the cube in the terminal's text color with the circle as a cutout, and no ANSI escape sequences |
| File, pipe, or closed | Any | Nothing on standard error |

To keep color off, set `NO_COLOR` to any non-empty value, as the [NO_COLOR convention](https://no-color.org/) describes. For example, `NO_COLOR=1 azure-double --help` shows the banner without color. The CLI doesn't read `TERM`, so it still writes 256-color escape sequences when `TERM` is `dumb` or names a 16-color terminal. On a terminal that can't show those colors, set `NO_COLOR`. To hide the banner entirely, redirect standard error, as in `azure-double --help 2>/dev/null`. The help on standard output stays the same in every case.

This screenshot shows the banner in color, because the color carries meaning there. The console block after it shows the same run without color.

![Terminal running azure-double --help with the color banner above the help, callouts 1 to 4. No user data shown.](images/cli-banner.png)

1. The help command, run on an interactive terminal.
2. The banner on standard error: the mark in 256-color blue with a white circle, beside the name and description.
3. The help on standard output, the same as without a terminal.
4. The exit status.

To see the banner without color, set `NO_COLOR`. In this run, `script` gives the CLI a terminal, and `sed` trims the spaces that pad each line of the art:

```console
$ NO_COLOR=1 script -qec './target/debug/azure-double --help' /dev/null | sed 's/ *\r*$//'
        ▄▄█▄
   ▄▄▄▀▀▀▀██▄
▄███▀  ██▄▄▀█
 ██    ▀███▄ █    Azure Double
  █     ▀██▀ ██   Local test doubles for Azure applications
   █▄    ▀▀▄███▀
   ▀██▄▄▄▄▀▀▀
    ▀█▀▀

Azure Double is a test double. It never stands in for Azure in production.

Usage: azure-double [--help | --version]

Commands:
  start  Run Azure Double on this machine.
  Run 'azure-double start --help' for its options.

Command groups:
  directory   Check a tenant document.
  management  Print the reference for the management commands and API.
  portal      Run the Azure Double portal on this machine.
  Group syntax: azure-double <group> [<subgroup>] <command> [arguments]

Management commands:
  tenant import           Create a tenant from a JSON file of Microsoft Graph resources, or replace one at the version you read.
  tenant list             List the tenants, with how many resources of each kind they have.
  tenant show             Show a whole tenant as a tenant document.
  tenant delete           Delete a tenant and everything in it, at the version you read.
  tenant resource list    List the resources of one kind in a tenant.
  tenant resource show    Show one resource in a tenant.
  tenant resource set     Create a resource in a tenant, or replace one at the version you read.
  tenant resource delete  Delete a resource that nothing else refers to, at the version you read.
  fault list              List the fault rules.
  fault show              Show one fault rule and how many more requests it answers.
  fault set               Answer the next requests on a Microsoft Graph path with 429 Too Many Requests, or change such a rule at the version you read.
  fault delete            Delete a fault rule at the version you read.
  These read or change a running Azure Double.
  Run 'azure-double <command> --help' for a command's options.

Options:
  --help     Show this help.
  --version  Print the package name and version.
$ echo "exit $?"
exit 0
```

With standard error redirected, the help starts on its first line:

```console
$ ./target/debug/azure-double --help 2>/dev/null | head -n 1
Azure Double is a test double. It never stands in for Azure in production.
$ echo "exit $?"
exit 0
```

To keep a screen reader from reading the art, run `azure-double --help 2>/dev/null`. The help is on standard output, so the screen reader reads only the help.

## Print the version

The version line has two fields separated by one space, so a script can split it.

```console
$ ./target/debug/azure-double --version
azure-double 0.1.0
$ echo "exit $?"
exit 0
```

## Usage errors

The error names the unexpected argument in double quotes. Quotes, backslashes, and control characters in the argument are escaped, as in `"a\"b"`.

```console
$ ./target/debug/azure-double --verbose
Unknown command or option "--verbose". Run 'azure-double --help' for usage.
$ echo "exit $?"
exit 2
$ ./target/debug/azure-double --version now
Unexpected argument "now". Run 'azure-double --help' for usage.
$ echo "exit $?"
exit 2
```

The message goes to standard error only. Hiding standard error leaves no output, and hiding standard output leaves the message:

```console
$ ./target/debug/azure-double serve 2>/dev/null
$ echo "exit $?"
exit 2
$ ./target/debug/azure-double serve >/dev/null
Unknown command or option "serve". Run 'azure-double --help' for usage.
$ echo "exit $?"
exit 2
```

## Exit status

The CLI picks its exit status like this:

```mermaid
flowchart TD
    start["azure-double [arguments]"] --> first{"First argument"}
    first -- "none or --help" --> extra{"Another argument?"}
    first -- "--version" --> extra
    first -- "start" --> startcmd["Start command<br/>see Start Azure Double"]
    first -- "directory" --> dircmd["Directory command<br/>see Check a tenant document"]
    first -- "a management command" --> mgmtcmd["Management command<br/>see Manage a running Azure Double"]
    first -- "anything else" --> usage["Error on standard error<br/>exit 2"]
    extra -- "yes" --> usage
    extra -- "no" --> write{"Output written?"}
    write -- "yes" --> ok["exit 0"]
    write -- "no" --> fail["exit 1"]
```

| Status | Meaning |
|---|---|
| `0` | Help or version was written to standard output, `directory check` found the tenant document valid, `start` or `portal start` stopped after Ctrl+C, or a management command succeeded. |
| `1` | `directory check` found the file unreadable or the tenant document invalid, `start` or `portal start` couldn't bind a listener, or Azure Double refused a management request or didn't answer it, and the CLI reported it on standard error; or the CLI couldn't write its output and printed no message. |
| `2` | Usage error. Standard error names the problem and where to find the syntax. |

Status `1` appears when standard output can't accept the text, as with a full device:

```console
$ ./target/debug/azure-double --version >/dev/full
$ echo "exit $?"
exit 1
```

## Test the CLI

The [CLI tests](../crates/azure-double/tests/cli.rs) run the executable the way a person or script does. They check the help text, the version line, usage errors and their exit status, and that no invocation waits for input. The [directory tests](../crates/azure-double/tests/directory.rs) run `directory check` on the tenant document corpus. The [start tests](../crates/azure-double/tests/start.rs) run `azure-double start` and send HTTP requests to each listener. The `terminal` tests run the CLI on a pseudo-terminal and check when the banner and its color appear. The [management tests](../crates/azure-double/tests/management.rs) and [fault tests](../crates/azure-double/tests/fault.rs) start Azure Double, send management commands and API requests to it, and check the answers, the errors, and the versions.

```console
$ cargo test --locked -p azure-double --test cli
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.78s
     Running tests/cli.rs (target/debug/build/azure-double/217821edf39361c9/out/cli-217821edf39361c9)

running 17 tests
test help_lists_the_start_command ... ok
test start_help_lists_each_listener_option_and_its_default ... ok
test portal_help_lists_start_options ... ok
test version_output_is_machine_readable ... ok
test help_lists_groups_and_notice ... ok
test unknown_command_is_actionable ... ok
test portal_rejects_invalid_arguments_with_group_help ... ok
test terminal::empty_no_color_keeps_color ... ok
test terminal::version_on_terminal_has_no_banner ... ok
test terminal::help_redirected_to_file_stays_plain ... ok
test terminal::banner_precedes_help ... ok
test terminal::banner_only_on_terminal ... ok
test terminal::no_color_respected ... ok
test closed_stdin_does_not_block ... ok
test terminal::usage_errors_on_terminal_show_only_the_error ... ok
test terminal::no_color_keeps_banner ... ok
test start_rejects_invalid_arguments_with_its_help ... ok

test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.15s

$ cargo test --locked -p azure-double --test directory
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running tests/directory.rs (target/debug/build/azure-double/8c34f9fa5b6b3bbc/out/directory-8c34f9fa5b6b3bbc)

running 9 tests
test check_reports_a_file_it_cannot_read ... ok
test check_reads_a_document_that_starts_with_a_byte_order_mark ... ok
test check_reads_what_tenant_show_writes ... ok
test check_reports_where_json_breaks_without_echoing_it ... ok
test check_wants_a_json_object ... ok
test help_says_the_check_reads_a_tenant_document ... ok
test usage_errors_show_the_command_syntax ... ok
test check_accepts_every_document_that_imports_and_counts_what_it_holds ... ok
test check_refuses_every_document_that_import_refuses_with_the_same_message ... ok

test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.20s
```
