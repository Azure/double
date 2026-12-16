# Manage the installation root

Azure Double creates a local certificate authority for each installation, the *installation root*, to issue HTTPS server certificates for local names and addresses. Use the `azure-double certificate` commands to get the root certificate for a client or change the system trust store. Prefer [trusting the root in one shell](#trust-the-root-in-one-shell) for tests that don't need a system-wide change. The [certificates design](design/certificates.md) explains the root's name constraints.

| Command | What it does | Changes a trust store |
|---|---|---|
| `env` | Prints shell settings that make programs started from that shell trust the root | No |
| `export` | Prints the root certificate in PEM form, the text form that starts with `-----BEGIN CERTIFICATE-----` | No |
| `trust` | Adds the root to the system trust store | Yes |
| `untrust` | Removes every Azure Double root from the system trust store | Yes |
| `rotate` | Replaces the root with a new one, and trusts the new root in place of the old one | Yes |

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

`export` prints the root certificate for a program that takes a certificate file, such as `curl --cacert`:

```console
$ ./target/debug/azure-double certificate export > azure-double-root.pem
$ echo "exit $?"
exit 0
$ openssl x509 -in azure-double-root.pem -noout -subject
subject=O=Azure Double, CN=Azure Double Local Root D731635B
```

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
