# Manage the installation root

Azure Double creates a local certificate authority for each installation, the *installation root*, to issue HTTPS server certificates for local names and addresses. Use the `azure-double certificate` commands to get the root certificate for a client or change the system trust store. Prefer [trusting the root in one shell](#trust-the-root-in-one-shell) or [in one browser profile](#trust-the-root-in-one-browser-profile) for tests that don't need a system-wide change. The [certificates design](design/certificates.md) explains the root's name constraints.

| Command | What it does | Changes a trust store |
|---|---|---|
| `env` | Prints shell settings that make programs started from that shell trust the root | No |
| `export` | Prints the root certificate in PEM form, the text form that starts with `-----BEGIN CERTIFICATE-----` | No |
| `trust` | Adds the root to the system trust store, or with `--browser-profile <dir>` to one browser profile | Yes |
| `untrust` | Removes every Azure Double root from the system trust store, or with `--browser-profile <dir>` the root from one browser profile | Yes |
| `rotate` | Replaces the root with a new one, and trusts the new root in place of the old one | Yes |
| `names` | Prints the names that the certificate `start` issues from the root covers for an [addressing](start-azure-double.md#choose-the-addressing): `localhost`, `127.0.0.1`, `::1`, and each name the addressing serves. It takes `--addressing`, `--name-suffix`, and `--output json`, and doesn't create the root | No |

The first command that needs the root creates it in the state directory: `$XDG_STATE_HOME/azure-double` when `XDG_STATE_HOME` is an absolute path, and otherwise `$HOME/.local/state/azure-double` on Linux and macOS, or `%LOCALAPPDATA%\azure-double` on Windows. The [XDG Base Directory Specification](https://specifications.freedesktop.org/basedir/latest/) says to ignore a relative `XDG_STATE_HOME`. When neither variable is an absolute path, the command says so on standard error and exits with status `1`.

If the state directory's permissions are too broad or a path is a symbolic link or Windows junction, the command reports the problem and exits with status `1`. Use a state directory under folders only you and administrators can change. On Windows, if the directory inherits access from its parent, the error shows an `icacls` command to restrict access. See the [certificates design](design/certificates.md) for the permission checks.

## Trust the root in one shell

`env` changes no trust store. Use it when only some programs, such as a test run, should trust the root. It prints `export` lines for two variables: `SSL_CERT_DIR`, a list of certificate directories that OpenSSL, curl, and .NET on Linux read, and `NODE_EXTRA_CA_CERTS`, a file of extra certificates that Node.js trusts. Run `azure-double certificate env` with the installed command. The first capture uses a debug build from the repository root with `HOME` set to `/home/dev`:

```console
$ ./target/debug/azure-double certificate env
export SSL_CERT_DIR='/home/dev/.local/state/azure-double/certificates'
export NODE_EXTRA_CA_CERTS='/home/dev/.local/state/azure-double/installation-root-certificate.pem'
$ echo "exit $?"
exit 0
```

On Windows, `env` prints PowerShell lines, and `SSL_CERT_DIR` separates directories with `;`. In this run, `LOCALAPPDATA` is `C:\ad-docs\Local`:

```console
PS> .\target\debug\azure-double.exe certificate env
$env:SSL_CERT_DIR = 'C:\ad-docs\Local\azure-double\certificates'
$env:NODE_EXTRA_CA_CERTS = 'C:\ad-docs\Local\azure-double\installation-root-certificate.pem'
```

To apply the settings in Bash, run `eval "$(azure-double certificate env)"`. In PowerShell, run `azure-double certificate env | Invoke-Expression`. Use `./target/debug/azure-double` in Bash or `.\target\debug\azure-double.exe` in PowerShell in place of `azure-double` when running a debug build from the repository root. Programs that the shell starts afterward trust the root, and the settings end with the shell. When `SSL_CERT_DIR` already names directories, the printed line keeps them after the Azure Double directory:

```console
$ SSL_CERT_DIR=/etc/ssl/certs ./target/debug/azure-double certificate env
export SSL_CERT_DIR='/home/dev/.local/state/azure-double/certificates:/etc/ssl/certs'
export NODE_EXTRA_CA_CERTS='/home/dev/.local/state/azure-double/installation-root-certificate.pem'
```

Node.js reads only one `NODE_EXTRA_CA_CERTS` file. When the variable already names another file, `env` prints no line for it, and says on standard error that Node.js programs trust the root only if that file also holds the root certificate.

`export` prints the root certificate for a program that takes a certificate file, such as `curl --cacert`. `export --out <file>` writes the certificate to the file in place of standard output, replaces a file that is there, and prints where. Put `--out` after `export`, and name a file in a directory that exists. The file gets the mode your umask gives, and it never holds a private key.

It needs no shell redirection. In Windows PowerShell 5.1, `>` [creates UTF-16LE files](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_character_encoding?view=powershell-5.1), which certificate readers reject. The text of an operating system error depends on the system:

```console
$ ./target/debug/azure-double certificate export --out azure-double-root.pem
{"certificate":"azure-double-root.pem"}
$ openssl x509 -in azure-double-root.pem -noout -subject
subject=O=Azure Double, CN=Azure Double Local Root FA34AA61
$ ./target/debug/azure-double certificate export --out missing/root.pem
Could not write missing/root.pem: No such file or directory (os error 2). Name a writable file.
$ echo "exit $?"
exit 1
```

## Trust the root in one browser profile

Microsoft Edge on Linux doesn't read `SSL_CERT_DIR` or `NODE_EXTRA_CA_CERTS`, so `env` doesn't make a browser trust the root. `trust --browser-profile <dir>` makes one browser profile trust it instead, without root and without a system-wide change. `<dir>` is the directory the browser gets with `--user-data-dir`. The command writes the installation root to `<dir>/Default/ServerCertificate`, the profile's database of certificates a user added, and changes nothing else. The opt-in adds trust for this root to the roots the browser already trusts. It doesn't replace that trust or turn off certificate validation: the browser still validates every certificate, and the root's name constraints limit the certificates it can vouch for to localhost and its subdomains, 127.0.0.0/8, and ::1. The system trust store, the shell, and every other profile stay unchanged. These facts come from runs of Microsoft Edge 159.0.4402.55 on Linux. Chromium and other browsers built on it keep the same database, but they weren't tested.

Use a new directory that only tests use, and close any browser that uses it first, because the browser reads the database only when it starts. The command never takes an option as the directory: a value after `--browser-profile` that starts with `-`, such as `--help`, is a usage error with exit status `2`, so name a directory that starts with `-` as `./-name`. The command resolves symbolic links and `..` in the directory first, then refuses, exits with status `1`, and changes nothing, not even the state directory where it keeps the installation root, for:

- a `..` after a directory that doesn't exist;
- a profile path that isn't valid UTF-8, because the printed commands couldn't name it exactly;
- a profile in `$XDG_CONFIG_HOME`, or in `$HOME/.config` when `XDG_CONFIG_HOME` isn't an absolute path, where browsers keep the profiles people use every day;
- a profile directory that is itself a symbolic link, even when named with a trailing `/`;
- a `Default` directory or database that is a symbolic link;
- a profile or `Default` directory that isn't a directory, that another user owns, or that the group or other users can write to;
- a profile a browser is using;
- a database that isn't a regular file, such as a named pipe;
- a database Azure Double can't read, or one that holds certificates Azure Double didn't add;
- a database whose Azure Double root has trust settings other than the ones Azure Double wrote, as when a person blocks the root in the browser. `trust` refuses it, and `untrust` removes it, so run `untrust` and then `trust` to trust the root again;
- a database with a `-wal` file or a non-empty `-journal` file, which holds changes the browser hasn't finished writing.

Keep the browser closed until the command exits. Just before it writes or removes the database, the command checks again for a running browser and for the `-wal` and `-journal` files, and checks that the profile directory, `Default` directory, and database are the ones it checked first. If any of that changed, as when a browser starts and writes the database, the command exits with status `1` and leaves the profile as it is. These checks catch a browser only when it starts or writes before the change, so they don't make it safe to use the profile while the command runs. If the database changes again while the command puts it back, the command keeps the newer database too, under a name that starts with `.ServerCertificate.`, and the error names that file. By then `trust` may have created the installation root in the state directory. The command creates missing directories readable only by their owner, and creates `Default` only inside the profile directory it checked, so a directory that takes the profile's place gets nothing. These examples run a debug build from the repository root as an ordinary user, with `HOME` set to `/home/dev`:

```console
$ ./target/debug/azure-double certificate trust --browser-profile /home/dev/edge-test
Change: Write /home/dev/edge-test/Default/ServerCertificate, the certificate database of the browser profile /home/dev/edge-test, to hold only the installation root 19:D1:BB:4C:2B:B3:AB:ED:56:D9:79:D2:99:14:9B:82:5C:19:75:45:DE:34:3A:AA:18:C8:AD:04:61:1F:CF:87.
Affects: Microsoft Edge started with --user-data-dir=/home/dev/edge-test accepts the certificates the installation root issues, which its name constraints limit to localhost and its subdomains, 127.0.0.0/8, and ::1, and still validates them. The system trust store and other profiles don't change.
Undo: azure-double certificate untrust --browser-profile /home/dev/edge-test, or delete /home/dev/edge-test
Trusted the installation root 19:D1:BB:4C:2B:B3:AB:ED:56:D9:79:D2:99:14:9B:82:5C:19:75:45:DE:34:3A:AA:18:C8:AD:04:61:1F:CF:87 in the browser profile /home/dev/edge-test.
$ echo "exit $?"
exit 0
$ ./target/debug/azure-double certificate trust --browser-profile /home/dev/edge-test
Nothing changed: the browser profile /home/dev/edge-test already trusts the installation root 19:D1:BB:4C:2B:B3:AB:ED:56:D9:79:D2:99:14:9B:82:5C:19:75:45:DE:34:3A:AA:18:C8:AD:04:61:1F:CF:87.
$ echo "exit $?"
exit 0
```

Then start the browser with that profile, for example `microsoft-edge --user-data-dir="$HOME/edge-test" https://localhost:8443/`, or pass the directory to `launchPersistentContext` in Playwright. A profile started without the opt-in shows `NET::ERR_CERT_AUTHORITY_INVALID` for the same page when Edge doesn't already trust the root from another source, such as the system trust store.

`untrust --browser-profile <dir>` removes the database, and the browser creates an empty one the next time it starts. It removes only that profile's opt-in, and doesn't remove the root from the system trust store or any other profile. Trust that comes from the system trust store is unaffected. Deleting the directory also undoes the opt-in. Its `Undo:` line prints the `trust` command only when that command writes back exactly the entry `untrust` removes: the current installation root, trusted. After `untrust` removes a root someone blocked, the line says that Azure Double can't restore the removed entry, and why. When the installation state doesn't hold the removed root, as after `rotate` or in a container without that state, the line prints `trust` with `--certificate <file>` and the fingerprint of the root the file must hold, but only if that import would accept the root: `untrust` applies the import's own checks to the removed certificate. When the import would refuse it, as for a root that has expired, the line says that Azure Double can't restore the removed entry, and why. `untrust` refuses the same profiles as `trust`, except a root whose trust settings changed, so it never removes certificates that Azure Double didn't add. These examples also show three refusals, including a profile that a running browser holds:

```console
$ ./target/debug/azure-double certificate untrust --browser-profile /home/dev/edge-test
Change: Remove /home/dev/edge-test/Default/ServerCertificate, the certificate database of the browser profile /home/dev/edge-test, which holds only the installation root 19:D1:BB:4C:2B:B3:AB:ED:56:D9:79:D2:99:14:9B:82:5C:19:75:45:DE:34:3A:AA:18:C8:AD:04:61:1F:CF:87.
Affects: The browser profile /home/dev/edge-test no longer adds trust for the installation root, and Microsoft Edge started with --user-data-dir=/home/dev/edge-test creates an empty certificate database. Only this profile's opt-in is removed: trust from the system trust store is unaffected, and other profiles don't change.
Undo: azure-double certificate trust --browser-profile /home/dev/edge-test
Removed the Azure Double installation root from the browser profile /home/dev/edge-test.
$ echo "exit $?"
exit 0
$ ./target/debug/azure-double certificate untrust --browser-profile /home/dev/edge-test
Nothing changed: the browser profile /home/dev/edge-test holds no Azure Double installation root.
$ echo "exit $?"
exit 0
$ mkdir -p /tmp/shared/Default && chmod 777 /tmp/shared/Default
$ ./target/debug/azure-double certificate trust --browser-profile /tmp/shared
/tmp/shared/Default isn't a directory that only you can change, so Azure Double doesn't change the browser profile. Use a new directory, or one you own that others can't write to.
$ echo "exit $?"
exit 1
$ microsoft-edge --headless --user-data-dir=/tmp/busy about:blank > /dev/null 2>&1 & sleep 5
$ ./target/debug/azure-double certificate trust --browser-profile /tmp/busy
A browser is using the profile /tmp/busy, and reads its certificates only when it starts. Close the browser, then run this command again.
$ echo "exit $?"
exit 1
$ kill $!
$ ./target/debug/azure-double certificate trust --browser-profile /home/dev/.config/microsoft-edge
/home/dev/.config/microsoft-edge is in /home/dev/.config, where browsers keep the profiles people use every day. Name a new directory for a browser profile only tests use.
$ echo "exit $?"
exit 1
```

`trust --browser-profile <dir> --certificate <file>` reads the supplied file without looking up installation state. The command never takes an option as the file: a value after `--certificate` that starts with `-`, such as `--help`, is a usage error with exit status `2`, so name a file that starts with `-` as `./-name`. It accepts exactly one certificate and no unrelated data: a PEM certificate block can have surrounding whitespace, while a DER certificate must have no extra bytes. The command rejects a file that holds a private key and installs only the public certificate.

For a browser in a container without Azure Double's state, run `azure-double certificate export` where Azure Double runs, copy only the public certificate file into the container, and trust it in a disposable profile there. The certificate must be one Azure Double could have generated as an installation root. Its serial number is one RFC 5280 allows, its own key signed it, it's valid now, and it's valid no longer than a generated root. It covers only localhost and its subdomains, 127.0.0.0/8 and ::1, and only TLS server authentication. These checks cover the certificate's format and limits, not its origin: a root that someone else built with the same limits passes them too. Use a certificate exported from your own installation:

```console
$ ./target/debug/azure-double certificate export > /home/dev/root.pem
$ echo "exit $?"
exit 0
$ ./target/debug/azure-double certificate trust --browser-profile /home/dev/edge-container --certificate /home/dev/root.pem
Change: Write /home/dev/edge-container/Default/ServerCertificate, the certificate database of the browser profile /home/dev/edge-container, to hold only the installation root 19:D1:BB:4C:2B:B3:AB:ED:56:D9:79:D2:99:14:9B:82:5C:19:75:45:DE:34:3A:AA:18:C8:AD:04:61:1F:CF:87.
Affects: Microsoft Edge started with --user-data-dir=/home/dev/edge-container accepts the certificates the installation root issues, which its name constraints limit to localhost and its subdomains, 127.0.0.0/8, and ::1, and still validates them. The system trust store and other profiles don't change.
Undo: azure-double certificate untrust --browser-profile /home/dev/edge-container, or delete /home/dev/edge-container
Trusted the installation root 19:D1:BB:4C:2B:B3:AB:ED:56:D9:79:D2:99:14:9B:82:5C:19:75:45:DE:34:3A:AA:18:C8:AD:04:61:1F:CF:87 in the browser profile /home/dev/edge-container.
$ echo "exit $?"
exit 0
```

`untrust --browser-profile <dir>` removes the root however `trust` added it. See the [browser-profile undo rules](#trust-the-root-in-one-browser-profile) for when the command can restore a removed entry. To trust the new root after `rotate`, run `trust --browser-profile <dir>` with the installation state, or export and import the new public certificate. The option works only on Linux.

## Trust the root on the system

Use `trust`, `untrust`, and `rotate` inside an Azure Linux 4 container. They add or remove certificates in `/etc/pki/ca-trust/source/anchors` and run `/usr/bin/update-ca-trust extract` to rebuild the bundle. If the directory or tool is missing, the command explains what it requires and exits with status `1`, before creating a root or changing a trust store. Debian, Ubuntu, and Windows trust stores aren't supported. The commands run only as the root user. `trust` and `rotate` refuse to run through `sudo`, because `sudo` can change `HOME` and so trust a different installation root from the one the user's programs use. Use them where the root user runs Azure Double, as in a container. Use `env` for process-only certificate settings.

Before it changes anything, each command prints three lines: `Change` says what it changes, `Affects` says which programs notice, and `Undo` gives the command that reverses it. To follow these examples, run the commands as root in an Azure Linux 4 container, with `HOME` set to `/root`:

```console
# azure-double certificate trust
Change: Add the installation root 27:53:AD:97:30:81:43:40:AF:CB:9C:62:3C:4E:88:D1:8F:5C:7D:EC:9C:1E:7C:86:AA:1C:D5:14:B7:F3:6B:7B to the trust store of this container as /etc/pki/ca-trust/source/anchors/azure-double-root-2753ad9730814340afcb9c623c4e88d18f5c7dec9c1e7c86aa1cd514b7f36b7b.crt, then rebuild the system certificate bundle with /usr/bin/update-ca-trust extract.
Affects: Programs in this container that use the system trust store accept the certificates the installation root issues for localhost, 127.0.0.0/8, and ::1.
Undo: azure-double certificate untrust
Trusted the installation root 27:53:AD:97:30:81:43:40:AF:CB:9C:62:3C:4E:88:D1:8F:5C:7D:EC:9C:1E:7C:86:AA:1C:D5:14:B7:F3:6B:7B.
# echo "exit $?"
exit 0
# azure-double certificate trust
Nothing changed: the system trust store already holds the installation root 27:53:AD:97:30:81:43:40:AF:CB:9C:62:3C:4E:88:D1:8F:5C:7D:EC:9C:1E:7C:86:AA:1C:D5:14:B7:F3:6B:7B.
```

`rotate` deletes the old root's key, so it can't be undone. A program that kept a copy of the old root certificate, such as a file that `export` wrote, keeps trusting the old root until that copy is removed. `env` settings name the same paths after a rotation, so they pick up the new root.

```console
# azure-double certificate rotate
Change: Replace the installation root 27:53:AD:97:30:81:43:40:AF:CB:9C:62:3C:4E:88:D1:8F:5C:7D:EC:9C:1E:7C:86:AA:1C:D5:14:B7:F3:6B:7B in /root/.local/state/azure-double with a new one and delete the old key, remove /etc/pki/ca-trust/source/anchors/azure-double-root-2753ad9730814340afcb9c623c4e88d18f5c7dec9c1e7c86aa1cd514b7f36b7b.crt from the trust store, add the new root to the trust store of this container as /etc/pki/ca-trust/source/anchors/azure-double-root-<fingerprint>.crt, then rebuild the system certificate bundle with /usr/bin/update-ca-trust extract.
Affects: Programs in this container that use the system trust store accept certificates from the new root only.
Undo: none, because the old root's key is deleted. To stop trusting the new root, run azure-double certificate untrust
Rotated the installation root. The system trust store holds only the new root, BC:C8:FF:E9:E6:30:C0:26:F9:39:E9:E6:D2:DE:ED:88:39:BA:EB:A3:F1:CE:20:34:7E:42:84:18:09:5A:49:A8.
# azure-double certificate untrust
Change: Remove /etc/pki/ca-trust/source/anchors/azure-double-root-bcc8ffe9e630c026f939e9e6d2deed8839baeba3f1ce20347e428418095a49a8.crt from the trust store of this container, then rebuild the system certificate bundle with /usr/bin/update-ca-trust extract.
Affects: Programs in this container that use the system trust store stop accepting the certificates that installation root issues.
Undo: azure-double certificate trust
Removed 1 Azure Double installation root from the system trust store.
# azure-double certificate untrust
Nothing changed: the system trust store holds no Azure Double installation root.
```

`untrust` doesn't read the state directory, so it also removes a root that another user or an earlier installation added. A command that finds nothing to change says so and exits with status `0`. A command that can't finish its change, for example because the rebuild command fails, names the problem on standard error and exits with status `1`. If `trust` or `untrust` can't rebuild the bundle, fix the reported problem and retry that command. The [certificates design](design/certificates.md) explains what a retry does.
