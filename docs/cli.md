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

The help starts with a notice that Azure Double never stands in for Azure in production. `Usage` lists the options, `Command groups` lists the groups and the syntax that each one uses, and `Options` describes each option.

```console
$ ./target/debug/azure-double --help
Azure Double is a test double. It never stands in for Azure in production.

Usage: azure-double [--help | --version]

Command groups:
  directory  Check directory configuration.
  Group syntax: azure-double <group> [<subgroup>] <command> [arguments]

Options:
  --help     Show this help.
  --version  Print the package name and version.
$ echo "exit $?"
exit 0
```

## Check a directory configuration

A directory configuration is a JSON file that describes tenants and the users, groups, and applications in each one, using fictional test data. `azure-double directory check <file>` checks that a file has this shape. It only reads the file: it doesn't change the file, start an emulator, or contact Azure. Run `azure-double directory --help` to list the command and its syntax.

Check a file after you write or change it, and in a script before you rely on it. The exit status says whether the file is valid, and the report names the field to fix. Use fictional data only; never put production credentials in the file.

The root object has a non-empty `tenants` array. Every tenant has a GUID `id`, non-empty `domain` and `displayName` strings, and `users`, `groups`, and `applications` arrays. Every user has a GUID `id` and non-empty `userPrincipalName`, `displayName`, and `password` strings. Every group has a GUID `id`, non-empty `displayName` and `mailNickname` strings, a Boolean `securityEnabled` value, and a `members` array of GUIDs that identify users or groups in the same tenant. Every application has a GUID `appId`, a non-empty `displayName`, and `redirectUris`, `certificates`, and `graphApplicationPermissions` arrays of non-empty strings. Tenant IDs and domains are unique in the file. In each tenant, user and group IDs are unique, and application IDs are unique. These comparisons ignore case. Unrecognized fields do not affect validation.

1. Save this fictional configuration as `directory.json`:

   ```json
   {
     "tenants": [
       {
         "id": "784a16c7-f35a-4302-aea4-6f8c3619f42c",
         "domain": "home.test",
         "displayName": "Home",
         "users": [
           {
             "id": "e89b2e30-8b27-434e-886e-ab6c6ded30cb",
             "userPrincipalName": "member@home.test",
             "displayName": "Member",
             "password": "not-a-real-password"
           }
         ],
         "groups": [
           {
             "id": "3b200c10-c256-4a6e-ab17-77b4b5825602",
             "displayName": "Administrators",
             "mailNickname": "administrators",
             "securityEnabled": true,
             "members": ["e89b2e30-8b27-434e-886e-ab6c6ded30cb"]
           }
         ],
         "applications": [
           {
             "appId": "4011f379-f70e-4593-837d-9a40242fb760",
             "displayName": "Web app",
             "redirectUris": ["http://localhost:5080/signin-oidc"],
             "certificates": [],
             "graphApplicationPermissions": ["User.Read.All"]
           }
         ]
       }
     ]
   }
   ```

2. Check the file. A valid file prints one line with the counts and exits with status `0`:

   ```console
   $ ./target/debug/azure-double directory check directory.json
   {"applications":1,"groups":1,"tenants":1,"users":1,"valid":true}
   $ echo "exit $?"
   exit 0
   ```

On success, the command writes one JSON object to standard output with `valid: true` and total `tenants`, `users`, `groups`, and `applications` counts, then exits with status `0`. If the file cannot be read, contains invalid JSON, or does not match the directory shape, it writes a JSON object with `valid: false` and an `errors` array to standard error, then exits with status `1`. Validation errors identify the field path without echoing supplied values. Invalid JSON errors include the line and column. Unknown directory commands and missing or extra arguments exit with status `2` and show the command syntax.

In this run, the file doesn't exist, so the report on standard error names the file as the problem:

```console
$ ./target/debug/azure-double directory check missing.json
{"errors":["file: could not be read; check that it exists and is readable"],"valid":false}
$ echo "exit $?"
exit 1
```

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

Command groups:
  directory  Check directory configuration.
  Group syntax: azure-double <group> [<subgroup>] <command> [arguments]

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
    first -- "directory" --> dircmd["Directory command<br/>see Check a directory configuration"]
    first -- "anything else" --> usage["Error on standard error<br/>exit 2"]
    extra -- "yes" --> usage
    extra -- "no" --> write{"Output written?"}
    write -- "yes" --> ok["exit 0"]
    write -- "no" --> fail["exit 1"]
```

| Status | Meaning |
|---|---|
| `0` | Help or version was written to standard output, or `directory check` found the file valid. |
| `1` | `directory check` found the file unreadable or invalid and reported it on standard error, or the CLI couldn't write its output and printed no message. |
| `2` | Usage error. Standard error names the problem and where to find the syntax. |

Status `1` appears when standard output can't accept the text, as with a full device:

```console
$ ./target/debug/azure-double --version >/dev/full
$ echo "exit $?"
exit 1
```

## Test the CLI

The [CLI tests](../crates/azure-double/tests/cli.rs) run the executable the way a person or script does. They check the help text, the version line, usage errors and their exit status, directory validation, and that no invocation waits for input. The `terminal` tests run the CLI on a pseudo-terminal and check when the banner and its color appear.

```console
$ cargo test --locked -p azure-double --test cli
   Compiling serde_core v1.0.230
   Compiling serde_json v1.0.157
   Compiling azure-double v0.1.0 (/tmp/work/crates/azure-double)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 3.11s
     Running tests/cli.rs (target/debug/build/azure-double/e626f6747754ff35/out/cli-e626f6747754ff35)

running 17 tests
test directory_check_reports_counts_for_valid_configuration ... ok
test directory_check_rejects_malformed_json_without_echoing_input ... ok
test directory_check_rejects_broken_membership_without_leaking_password ... ok
test version_output_is_machine_readable ... ok
test directory_check_usage_errors_show_the_command_syntax ... ok
test directory_help_lists_the_check_command ... ok
test help_lists_groups_and_notice ... ok
test unknown_command_is_actionable ... ok
test terminal::no_color_respected ... ok
test terminal::empty_no_color_keeps_color ... ok
test terminal::no_color_keeps_banner ... ok
test terminal::banner_precedes_help ... ok
test terminal::help_redirected_to_file_stays_plain ... ok
test terminal::version_on_terminal_has_no_banner ... ok
test closed_stdin_does_not_block ... ok
test terminal::banner_only_on_terminal ... ok
test terminal::usage_errors_on_terminal_show_only_the_error ... ok

test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s

$ echo "exit $?"
exit 0
```
