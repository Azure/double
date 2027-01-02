# Install or build the Azure Double CLI

Use the Linux installer to run `azure-double` by name on an x86-64 or arm64 machine, extract the archive for [macOS](#install-on-macos) or [Windows](#install-on-windows), or build a debug executable from the repository root. For a first run with the installed command, follow [Build Azure Double from Source](building.md).

## Install the CLI

The Linux installer comes as three files, which [cargo xtask package](xtask.md#cargo-xtask-package) builds:

| File | What it holds |
|---|---|
| `azure-double-<version>-<target>-install.sh` | The installer: a shell script followed by the files it installs |
| `azure-double-<version>-<target>.tar.gz` | The same files in a `tar.gz` archive |
| `SHA256SUMS` | The SHA-256 checksum of the other two files |

The target in the file names says which CPU and which C library the executable uses:

- The [latest GitHub Release](https://github.com/Azure/double/releases/latest) holds the files for `x86_64-unknown-linux-musl`, for x86-64 machines, and for `aarch64-unknown-linux-musl`, for arm64 machines. `uname -m` prints `x86_64` or `aarch64`, the first word of the target for your machine. Their executables link the musl C library statically, so they need no C library on the machine, and the distribution's C library version doesn't matter. Before a release ships, [cargo xtask artifact-check](xtask.md#cargo-xtask-artifact-check) installs and starts each one in clean containers of Azure Linux 4, Ubuntu 22.04, Debian 12, and Alpine 3.25, on a machine of its architecture.
- A local build from a source checkout writes the files for `x86_64-unknown-linux-gnu`. Its executable links the GNU C library of the machine that built it, so it runs there and on machines with the same or a newer GNU C library.

Both install the same files under a prefix: the executable `bin/azure-double`, and `share/doc/azure-double/LICENSE` and `share/doc/azure-double/THIRD-PARTY-NOTICES.txt`.

To make the three files from a source checkout on x86-64, follow the build step in [Install on Linux](building.md#install-on-linux). On arm64 Linux, build them with `cargo xtask package --target aarch64-unknown-linux-musl` after you install musl's C compiler, as [cargo xtask package](xtask.md#cargo-xtask-package) describes, and run the commands below from `target/package` with that target in the file names. Run the checks and installer below from `target/package`, or from the directory that holds all three files if you already have them. The installer needs no network, compiler, or container engine. It needs only `sh` and the core utilities `id`, `mkdir`, `tail`, `head`, `wc`, `chmod`, `mv`, and `rm`, so it also works where `tar` and `gzip` aren't installed, as in the [Azure Linux](https://learn.microsoft.com/en-us/azure/azure-linux/) 4 core image. Then run `azure-double` in the same shell.

A GitHub Release of Azure Double also holds a container image for each Linux architecture, which [Run a release image](container-image.md#run-a-release-image) describes. Its `SHA256SUMS` lists the images, the files of both Linux targets, and the macOS and Windows archives. When you downloaded only the Linux files for your machine from a release, check them with `grep -- "-$(uname -m)-unknown-linux-musl" SHA256SUMS | sha256sum -c` in place of the first command below, and confirm that both Linux files print `OK` before you run the installer. It checks only the lines of those files, so it doesn't fail on the files you didn't download, and it also works with BusyBox's `sha256sum` in Alpine. The commands below show the files of a local x86-64 build of a commit that no release names, whose [build version](releases.md#build-versions) is `<version>-dev+3f2c9a1b4d5e`, where `<version>` is the version in `crates/azure-double/Cargo.toml`. Replace the version and the target in the file names with those of the files you built or downloaded:

```console
$ sha256sum --check SHA256SUMS
azure-double-<version>-dev+3f2c9a1b4d5e-x86_64-unknown-linux-gnu-install.sh: OK
azure-double-<version>-dev+3f2c9a1b4d5e-x86_64-unknown-linux-gnu.tar.gz: OK
$ sh azure-double-<version>-dev+3f2c9a1b4d5e-x86_64-unknown-linux-gnu-install.sh
Installed azure-double <version>-dev+3f2c9a1b4d5e in /home/dev/.local/bin/azure-double.
$ azure-double --version
azure-double <version>-dev+3f2c9a1b4d5e
```

Where the installer puts the files depends on the account that runs it:

- As root, it installs under `/usr/local`, so `azure-double` is in `/usr/local/bin`, which is on the default `PATH` of every account.
- As any other account, it installs under `~/.local`, so `azure-double` is in `~/.local/bin`. On Azure Linux, the `~/.bashrc` that a new account gets from `/etc/skel` puts `~/.local/bin` on the `PATH` of every Bash login shell.

The installer installs only into a directory that's already on `PATH`, so the command works by name right away. When `~/.local/bin` isn't on `PATH`, it installs nothing, names the directory, and exits with status `1`:

```console
$ sh azure-double-<version>-dev+3f2c9a1b4d5e-x86_64-unknown-linux-gnu-install.sh
azure-double: /home/dev/.local/bin is not on PATH, so nothing was installed.
Add /home/dev/.local/bin to PATH and run this installer again, or run it as root to install into /usr/local/bin.
$ echo "exit $?"
exit 1
```

Run the installer from a file, as `sh <file>`. It reads the files it installs from itself, so it refuses to run from standard input, as in `sh < <file>` or a pipe. It writes each file beside its destination and checks its length, and it replaces the installed files only when every one is complete. An incomplete installer exits with status `1`, says that nothing was installed, and leaves an installed `azure-double` as it was. Running a complete installer again replaces the installed files. To uninstall, delete `bin/azure-double` and the `share/doc/azure-double` directory under the prefix.

On a machine with `tar`, the archive unpacks into a prefix in one command. It holds one directory, named like the archive without `.tar.gz`, and `--strip-components=1` drops that directory's name:

```shell
tar -xzf azure-double-*-x86_64-unknown-linux-gnu.tar.gz -C /usr/local --strip-components=1
```

[cargo xtask artifact-check](xtask.md#cargo-xtask-artifact-check) checks the files and runs the installer in a clean Azure Linux 4 container, as root and as another account, and checks where it installs and what it prints. For a release, it also installs and starts `azure-double` in the other distributions above. It runs the Linux build that matches the machine running Podman, and checks the files of the other builds without running them, so a release runs it on an x86-64 and an arm64 Linux machine. On a Mac and on Windows, it extracts and starts that system's archive.

## Install on macOS

Stable releases after 0.2.0 and recent `next` pre-releases attach `azure-double-<version>-aarch64-apple-darwin.tar.gz`, for a Mac with Apple silicon. The page of each release lists its files. Its executable loads only libraries that macOS provides, so it needs nothing else. A release has no installer for macOS and no files for an Intel Mac. Set the version, download the archive with the [GitHub CLI](https://cli.github.com/), check it, and extract it under `~/.local`:

```shell
version=1.2.3
gh release download "v$version" --repo Azure/double --pattern "*-aarch64-apple-darwin.tar.gz" --pattern SHA256SUMS
mkdir -p ~/.local
grep -- "-aarch64-apple-darwin" SHA256SUMS | shasum -a 256 -c &&
  tar -xzf "azure-double-$version-aarch64-apple-darwin.tar.gz" -C ~/.local --strip-components=1 &&
  ~/.local/bin/azure-double --version
```

The last command prints the file name and `OK`, then the version. When the checksum is wrong, it prints `FAILED` and extracts nothing. Add `~/.local/bin` to your `PATH` to run `azure-double` by name.

The executable isn't signed with an Apple developer certificate or notarized. macOS checks for that only when a file has a quarantine mark, which browsers add. Files that `gh` or `curl` downloads have no mark. To uninstall, delete `bin/azure-double` and `share/doc/azure-double` under `~/.local`.

You can also run the release's container image on a Mac with Podman or Docker, as [Run a release image](container-image.md#run-a-release-image) describes. The run commands in that guide publish the portal and the emulated services on the Mac's loopback address, so open the portal at `http://127.0.0.1:7400/`. Run management commands in the container with `podman exec` or `docker exec`.

## Install on Windows

Stable releases after 0.2.0 and recent `next` pre-releases attach `azure-double-<version>-x86_64-pc-windows-msvc.tar.gz`, for x86-64 Windows. The page of each release lists its files. Its executable loads only libraries that Windows provides, so it needs no Visual C++ redistributable. A release has no installer for Windows. In PowerShell, set the version, download the archive, check it, and extract it:

```powershell
$version = '1.2.3'
$archive = "azure-double-$version-x86_64-pc-windows-msvc.tar.gz"
$download = New-Item -ItemType Directory -ErrorAction Stop -Path (
  Join-Path ([System.IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
)
$prefix = "$env:LOCALAPPDATA\Programs\azure-double"
try {
  gh release download "v$version" --repo Azure/double --pattern $archive --pattern SHA256SUMS --dir $download.FullName
  if ($LASTEXITCODE -ne 0) { throw "Download failed for v$version (gh exit code $LASTEXITCODE)." }

  $archivePath = Join-Path $download.FullName $archive
  $line = "$((Get-FileHash -LiteralPath $archivePath -ErrorAction Stop).Hash.ToLower())  $archive"
  $checksums = Get-Content -LiteralPath (Join-Path $download.FullName SHA256SUMS) -ErrorAction Stop
  if ($checksums -cnotcontains $line) { throw "The checksum of $archive is wrong." }

  New-Item -ItemType Directory -Force -Path $prefix -ErrorAction Stop | Out-Null
  tar -xzf $archivePath -C $prefix --strip-components=1
  if ($LASTEXITCODE -ne 0) { throw "Extraction failed for $archive (tar exit code $LASTEXITCODE)." }

  & "$prefix\bin\azure-double.exe" --version
} finally {
  Remove-Item -LiteralPath $download.FullName -Recurse -Force
}
```

The commands use a fresh temporary download directory and remove it when they finish. A failed download or checksum check stops the commands before extraction. A failed extraction stops them before they run the executable. On success, the executable prints its version. Add the `bin` folder under the install prefix to your `PATH` to run `azure-double` by name. The executable isn't signed, so Windows can warn about a copy that a browser downloaded. To uninstall, delete the prefix folder.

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

2. Run the executable from `target/debug`, as the examples linked from the [CLI guide](cli.md) do. To run it by name, add `target/debug` to your `PATH`.
