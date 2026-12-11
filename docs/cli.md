# Azure Double CLI

Run `azure-double --help` to see the available command groups and options. Running `azure-double` without arguments shows the same help. Neither invocation starts an emulator or waits for input.

For scripts, use `azure-double --version`. It writes one line to standard output: the package name, a space, and the package version. Help and version both exit with status `0` on success.

An unknown command or option exits with status `2`. The CLI names the unexpected argument on standard error and leaves standard output empty. Run `azure-double --help` to check the spelling and syntax.
