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
  No command groups are available.
  Group syntax: azure-double <group> [<subgroup>] <command> [arguments]

Options:
  --help     Show this help.
  --version  Print the package name and version.
$ echo "exit $?"
exit 0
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
  No command groups are available.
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
    first -- "anything else" --> usage["Error on standard error<br/>exit 2"]
    extra -- "yes" --> usage
    extra -- "no" --> write{"Output written?"}
    write -- "yes" --> ok["exit 0"]
    write -- "no" --> fail["exit 1"]
```

| Status | Meaning |
|---|---|
| `0` | Help or version was written to standard output. |
| `1` | The CLI couldn't write its output. It prints no message. |
| `2` | Usage error. Standard error names the unexpected argument. |

Status `1` appears when standard output can't accept the text, as with a full device:

```console
$ ./target/debug/azure-double --version >/dev/full
$ echo "exit $?"
exit 1
```

## Test the CLI

The [CLI tests](../crates/azure-double/tests/cli.rs) run the executable the way a person or script does. They check the help text, the version line, usage errors and their exit status, and that no invocation waits for input. The `terminal` tests run the CLI on a pseudo-terminal and check when the banner and its color appear.

```console
$ cargo test --locked -p azure-double --test cli
   Compiling azure-double v0.1.0 (/tmp/work/crates/azure-double)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.44s
     Running tests/cli.rs (target/debug/build/azure-double/c4b4443cfc4ecc65/out/cli-c4b4443cfc4ecc65)

running 12 tests
test help_lists_groups_and_notice ... ok
test version_output_is_machine_readable ... ok
test unknown_command_is_actionable ... ok
test terminal::empty_no_color_keeps_color ... ok
test terminal::banner_precedes_help ... ok
test terminal::no_color_respected ... ok
test terminal::version_on_terminal_has_no_banner ... ok
test terminal::help_redirected_to_file_stays_plain ... ok
test terminal::no_color_keeps_banner ... ok
test closed_stdin_does_not_block ... ok
test terminal::banner_only_on_terminal ... ok
test terminal::usage_errors_on_terminal_show_only_the_error ... ok

test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s

$ echo "exit $?"
exit 0
```
