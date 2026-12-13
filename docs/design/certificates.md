# Certificates

The `azure-double-tls` crate creates the certificates that Azure Double uses for HTTPS and selects one for each TLS handshake. Some clients, such as the .NET identity libraries, accept only HTTPS for metadata, keys, tokens, and Microsoft Graph. [Clients that refuse HTTP](values.md#clients-that-refuse-http) explains how Azure Double serves them. The crate creates a certificate authority for each installation, issues the server certificate for `localhost`, loads certificates that an operator supplies for other host names, and builds the [rustls](https://github.com/rustls/rustls) server configuration that selects among them. [rcgen](https://github.com/rustls/rcgen) builds the certificates, and [ring](https://github.com/briansmith/ring) provides the cryptography. The crate changes no trust store. Only the [certificate commands](#certificate-commands) do, when a person runs them.

## Installation root

`InstallationRoot::generate` in [src/root.rs](../../crates/azure-double-tls/src/root.rs) creates a root certificate authority for each installation. The root's name constraints limit the names it can certify.

| Field | Value |
|---|---|
| Key | ECDSA P-256 from the operating system's random source |
| Signature | ECDSA with SHA-256 |
| Subject | `O = Azure Double, CN = Azure Double Local Root <ID>`, where `<ID>` is the first 4 bytes of the key identifier in hexadecimal |
| Key identifier | The first 20 bytes of the SHA-256 hash of the public key, method 1 of [RFC 7093](https://www.rfc-editor.org/rfc/rfc7093#section-2) |
| Serial number | 16 random bytes |
| Basic constraints | Critical, certificate authority, path length 0 |
| Key usage | Critical, certificate signing and CRL signing |
| Extended key usage | TLS server authentication |
| Name constraints | Critical, permitting DNS `localhost`, IPv4 `127.0.0.0/8`, and IPv6 `::1/128` |
| Validity | From 1 hour before creation until 3,650 days after it |

A DNS name constraint covers the name and every subdomain, so the root can certify `localhost` and names such as `vault.localhost`. A verifier that enforces name constraints rejects a certificate that the root signs for any other DNS name or IP address, even when the root is in the verifier's trust store. The constraints don't limit email addresses, URIs, or other name forms, which a TLS client doesn't check against the server's name. The extended key usage limits other uses, such as signing email, but only in a verifier that applies a certificate authority's extended key usage to the certificates it signs. OpenSSL applies it when the caller names a purpose. rustls-webpki doesn't, because a rustls trust anchor holds only the subject, the public key, and the name constraints. Path length 0 means no other certificate authority can sit between the root and the certificates it signs.

The subject and key identifier derive from the key, so a root loaded from its file issues certificates that chain to the stored certificate. The validity starts an hour early so that a client whose clock runs slightly behind still accepts the certificates.

## Root storage

[src/root.rs](../../crates/azure-double-tls/src/root.rs) stores the root in `installation-root.pem` in the state directory the caller names. The file holds the PKCS #8 private key, then the certificate, both in PEM form with LF line endings. Unix systems, such as Linux and macOS, and Windows keep a root. On Unix, the state directory has mode `0700` and the file mode `0600`. On Windows, each has a protected access list that grants access only to the current user, `SYSTEM`, and Administrators, and the crate refuses any other entry that grants read access to the file or the right to change the directory. Elsewhere, `InstallationRoot::load_or_create` returns `RootError::Unsupported`, because the crate can't check who can read or change a file there.

Three functions read or write the root file:

| Function | When the file doesn't exist | When the file exists |
|---|---|---|
| `InstallationRoot::load_or_create` | Generates a root and stores it. | Loads the root. |
| `InstallationRoot::load` | Returns `None` and creates nothing. | Loads the root. |
| `InstallationRoot::replace` | Generates a root and stores it. | Generates a root and stores it in place of the old one. The old key is gone afterward. |

When the state directory doesn't exist, `load_or_create` and `replace` create it and any missing parents. Only the owner can open the directories they create (mode `0700`). A directory that already exists keeps its permissions. The root file has mode `0600`.

The root's key can sign certificates for local names, so no other user may read the file, replace it, or redirect it. Before the crate reads or writes the root, it makes these checks. Another user means any user ID other than the process's effective user ID.

| What | Refused when | Error |
|---|---|---|
| State directory | It's a symbolic link, belongs to another user, or lets other users change its entries (group or other write permission) | `NotPrivate` |
| Root file | It's a symbolic link or isn't a regular file, belongs to another user, or lets other users read or change it (any group or other permission) | `NotPrivate` |
| Root file | It's larger than 64 KiB | `Malformed` |

Each check runs on an open file descriptor, and the root file is opened relative to the open directory. A path swapped between a check and a read or write therefore can't redirect it. The checks cover the state directory and the files in it, but not the directories above it.

The following sequence shows how `load_or_create` reads or creates the root when two processes start at once.

```mermaid
sequenceDiagram
    participant A as First process
    participant B as Second process
    participant Dir as State directory
    A->>Dir: Read installation-root.pem
    Dir-->>A: Not found
    B->>Dir: Read installation-root.pem
    Dir-->>B: Not found
    A->>A: Generate a root
    B->>B: Generate a root
    A->>Dir: Write a new temporary file and link it as installation-root.pem
    Dir-->>A: Linked
    B->>Dir: Write a new temporary file and link it as installation-root.pem
    Dir-->>B: Already exists
    B->>Dir: Read installation-root.pem
    Dir-->>B: The first process's root
    A->>Dir: Remove its temporary file
    B->>Dir: Remove its temporary file
```

Each process writes its root to a new temporary file, flushes it to disk, and then creates `installation-root.pem` as a hard link to that file. Creating a link fails when the name already exists, so the first link wins, and every process uses the same root. A reader never sees a partly written file. The temporary file is removed in either case. The process then flushes the directory to disk, so the new name survives a crash. `replace` writes its temporary file the same way and renames it over `installation-root.pem`, so a reader sees the old root or the new one. The code holds no locks ([No locks](principles.md#p9-no-locks)).

An existing file is used only when it holds an ECDSA P-256 key and the certificate that `InstallationRoot::generate` makes for that key. Each field of the certificate must equal the field of a root rebuilt from the key, except the serial number and validity, and the key must have signed it. A file that another program writes therefore can't widen what the root certifies, for example by leaving out the name constraints. Any other file is reported as `RootError::Malformed`, and Azure Double doesn't replace it on its own, because a replaced root would no longer match the copy that a person added to a trust store. A version of Azure Double that changes the root's fields reports older roots as `Malformed` too. To replace such a file, remove it and run `azure-double certificate rotate`.

Root storage has these limits:

- Any program that runs as the same user can read the key and issue certificates for local names. A client that trusts the root accepts them.
- The directories above the state directory aren't checked. A parent that another user can change lets that user move the state directory aside.
- The root is valid for 10 years. `azure-double certificate rotate` replaces it sooner.

## Published certificate

`InstallationRoot::publish_certificate` writes the root certificate, without its key, to two files in the state directory. Programs that trust extra certificates from a file or a directory read them.

| File | Read through |
|---|---|
| `installation-root-certificate.pem` | `NODE_EXTRA_CA_CERTS`, which adds the certificates in one file to the roots that [Node.js](https://nodejs.org/docs/v26.15.0/api/cli.html#node_extra_ca_certsfile) trusts |
| `certificates/<hash>.0` | `SSL_CERT_DIR`, a list of certificate directories that [OpenSSL](https://docs.openssl.org/3.0/man7/openssl-env/), [curl](https://curl.se/docs/sslcerts.html#use-a-custom-ca-store), and .NET on Linux read |

`<hash>` is OpenSSL's subject name hash: the first 4 bytes of the SHA-1 digest of the subject's canonical encoding, read as a little-endian number and written as 8 lowercase hexadecimal digits. OpenSSL finds a certificate in a certificate directory only by that name ([`X509_LOOKUP_hash_dir`](https://docs.openssl.org/3.0/man3/X509_LOOKUP_hash_dir/)). The root's common name holds part of its key identifier, so a new root gets a new hash. .NET on Linux reads every file in each `SSL_CERT_DIR` directory, whatever its name ([`OpenSslCachedSystemStoreProvider.cs`](https://github.com/dotnet/runtime/blob/v10.0.0/src/libraries/System.Security.Cryptography/src/System/Security/Cryptography/X509Certificates/OpenSslCachedSystemStoreProvider.cs#L193-L245)). Publishing therefore removes every other file from `certificates`, so .NET doesn't keep trusting a replaced root.

The paths don't depend on the root, so settings that name them keep working after the root is replaced and published again. Each file is replaced in one step and has mode `0600`. Its temporary file is written in the state directory, so `certificates` never holds a partly written file. The checks on the state directory also apply to `certificates`.

## Certificate commands

The `azure-double certificate` commands are the only part of Azure Double that changes a trust store, and only `trust`, `untrust`, and `rotate` change one. Azure Double serves plain HTTP by default. It serves HTTPS only on listeners that the operator gives an origin, as [HTTPS listeners](#https-listeners) describes. The [CLI guide](../cli.md#manage-the-installation-root) shows each command's output.

The [CLI guide](../cli.md#manage-the-installation-root) lists the commands and the state directory that holds the root. `env`, `trust`, and `rotate` also publish the root's certificate, as [Published certificate](#published-certificate) describes, after they load, create, or replace the root. `export` loads or creates the root and publishes nothing.

`env` and `export` change no trust store. The `SSL_CERT_DIR` line keeps the directories the variable already names, after the Azure Double directory. With no `SSL_CERT_DIR`, OpenSSL and .NET use their default directory. With it, they read only the listed directories, but they still read the system bundle file, so the system's roots stay trusted. Node.js reads only one `NODE_EXTRA_CA_CERTS` file. When the variable already names another file, `env` leaves it unchanged and says so on standard error. `env` prints no `REQUESTS_CA_BUNDLE` line, because that variable replaces the bundle that Python Requests and the Azure CLI trust instead of adding to it ([Azure CLI behind a proxy](https://learn.microsoft.com/en-us/cli/azure/use-azure-cli-successfully-troubleshooting?view=azure-cli-latest#work-behind-a-proxy)).

## Trust stores

`trust`, `untrust`, and `rotate` run only on Linux and only as the root user. `trust` and `rotate` also refuse to run through `sudo`. `sudo` can change `HOME`, so either command run through it could trust a root other than the one the user's Azure Double serves. They therefore refuse to run when `SUDO_UID` names a user other than root. The three commands support two trust stores:

| System | Directory for added certificates | Rebuild command |
|---|---|---|
| Debian and Ubuntu | `/usr/local/share/ca-certificates` | `/usr/sbin/update-ca-certificates` ([manual](https://manpages.debian.org/bookworm/ca-certificates/update-ca-certificates.8.en.html)) |
| Fedora, Red Hat Enterprise Linux, and Azure Linux | `/etc/pki/ca-trust/source/anchors` | `/usr/bin/update-ca-trust extract` ([manual](https://www.mankier.com/8/update-ca-trust)) |

The root is added as `azure-double-root-<fingerprint>.crt`, where `<fingerprint>` is the certificate's SHA-256 fingerprint in lowercase hexadecimal, with mode `0644`. `untrust` and `rotate` remove only files with that name pattern. The rebuild command then regenerates the system bundle. When the rebuild fails, `trust` and `rotate` remove the file they just added and report both.

A failed rebuild leaves the bundle out of step with the certificate files, and the files alone don't show it: after a failed `untrust`, no added file remains, so a retry would otherwise find nothing to remove and succeed without rebuilding. Each command therefore writes `.azure-double-refresh-pending` in the same directory before it changes a file there, and removes it only after the rebuild succeeds. While that file exists, `trust` and `untrust` rebuild the bundle even when the files already match what they ask for. Neither tool reads the file: `update-ca-certificates` reads only `*.crt` files, and p11-kit, which `update-ca-trust` runs, skips a file that holds no certificate ([`token.c`, lines 197-207](https://github.com/p11-glue/p11-kit/blob/0.26.1/trust/token.c#L197)).

On Debian and Ubuntu, `update-ca-certificates` also links `/etc/ssl/certs/<name>.pem` to each added `<name>.crt` file, and `openssl rehash` links a subject-hash name such as `5be68a17.0` to that link. When a person removes an added file, `update-ca-certificates` leaves both links in place. It removes links only when its set of certificates changes, and removing an added file doesn't change that set ([`update-ca-certificates`, lines 98-124 and 178-194](https://sources.debian.org/src/ca-certificates/20250419%2Bdeb13u1/sbin/update-ca-certificates/#L98)). So `untrust` and `rotate` remove the `.pem` link of each file they remove, then run `/usr/bin/openssl rehash /etc/ssl/certs`, which replaces every subject-hash link in the directory. A trust store that `trust` and then `untrust` changed has the same files and links as before.

On Fedora, Red Hat Enterprise Linux, and Azure Linux, `update-ca-trust extract` also rebuilds the Java keystore `/etc/pki/ca-trust/extracted/java/cacerts`. The p11-kit tool it runs writes the time of the rebuild into every keystore entry, unless the `SOURCE_DATE_EPOCH` environment variable names a time ([`extract-jks.c`, lines 264-317](https://github.com/p11-glue/p11-kit/blob/0.26.1/trust/extract-jks.c#L264)). After `trust` and then `untrust`, that keystore holds the same certificates as before, with new dates. Every other file is as it was. The tests set `SOURCE_DATE_EPOCH` so that they can compare the keystore byte for byte.

Before a command changes the trust store, it prints three lines: `Change:` names the files and the rebuild command, `Affects:` names which programs start or stop trusting the root, and `Undo:` names the command that reverses the change. Inside a container, the lines say "this container" in place of "this system". `rotate` deletes the old key, so its undo line says the old root can't come back. A command that finds nothing to change prints `Nothing changed` and runs no rebuild.

## Authority leaf

`InstallationRoot::issue_authority_leaf` in [src/root.rs](../../crates/azure-double-tls/src/root.rs) issues the server certificate that every HTTPS listener presents for local names. Each call creates a new ECDSA P-256 key.

| Field | Value |
|---|---|
| Subject | `CN = localhost` |
| Subject alternative names | DNS `localhost`, DNS `*.vault.localhost`, IP `127.0.0.1`, and IP `::1` |
| Basic constraints | Critical, the certificate can't sign other certificates |
| Key usage | Critical, digital signature |
| Extended key usage | TLS server authentication |
| Authority key identifier | The root's key identifier |
| Validity | From 1 hour before issue until 397 days after it |

397 days is under the 825-day limit that [Apple platforms set](https://support.apple.com/en-us/103769) for every TLS server certificate, including certificates from roots that a person adds. The leaf's chain holds only the leaf, because the client must already have the root.

The Azure CLI reaches a vault at its name followed by the cloud's Key Vault suffix, so with the suffix `.vault.localhost` the vault `contoso` is `contoso.vault.localhost` ([CLI guide](../cli.md#register-with-the-azure-cli)). The wildcard name covers each such name. A wildcard matches exactly one label ([RFC 9525, section 6.3](https://www.rfc-editor.org/rfc/rfc9525#section-6.3)), so the leaf doesn't certify `a.contoso.vault.localhost`. The root's `localhost` constraint covers the wildcard, because a DNS name constraint covers every subdomain. rustls-webpki and `openssl verify` both accept the leaf for `contoso.vault.localhost`.

## Host certificates

Some applications call a Microsoft host name, such as `graph.microsoft.com`, because their code gives the client no other address, as the [CLI guide](../cli.md#serve-a-listener-over-https) describes for Microsoft Graph. Azure Double never creates a certificate for a name outside the root's constraints. A user running several local emulators can also give every emulator a certificate from one certificate authority, including for `localhost` and names under it. In both cases an operator supplies the certificate and key, and `HostCertificate::load` in [src/host_certificate.rs](../../crates/azure-double-tls/src/host_certificate.rs) checks them. The checks run in the following order, and the first failure returns its error.

| Check | Error |
|---|---|
| The name is a DNS name, or `*.` followed by a DNS name. [RFC 6066](https://www.rfc-editor.org/rfc/rfc6066#section-3) doesn't permit IP addresses as TLS server names. | `NotADnsName` |
| The certificate file can be read and holds valid PEM. | `Unreadable` |
| The certificate file holds at least one certificate. | `NoCertificate` |
| The key file can be read and holds valid PEM. | `Unreadable` |
| The key file holds a private key. | `NoKey` |
| The key is an RSA, ECDSA, or Ed25519 key that rustls supports. | `UnsupportedKey` |
| The first certificate parses. | `InvalidCertificate` |
| The key belongs to the first certificate. | `KeyMismatch` |
| The certificate's subject alternative names cover the name. A wildcard name needs a certificate that lists the same wildcard. | `NameNotCovered` |

Names are compared in lowercase, without a trailing dot. A wildcard name such as `*.vault.azure.net` covers each name exactly one label below the rest of the name, such as `contoso.vault.azure.net`, but not `vault.azure.net` or `a.b.vault.azure.net` ([RFC 9525, section 6.3](https://www.rfc-editor.org/rfc/rfc9525#section-6.3)). `host_matches` applies that rule everywhere a name meets a wildcard: in the resolver, in the checks that `azure-double start` runs on its origins, and in the listener that chooses a service by name. The certificate file can hold a chain, leaf first, and the resolver returns the whole chain. Loading a certificate doesn't check who issued it or when it expires. The client decides whether to accept the issuer and the validity period. Both files are read whole, with no size limit.

## Certificate selection

`HostResolver` in [src/resolver.rs](../../crates/azure-double-tls/src/resolver.rs) selects the certificate for each TLS handshake from the server name indication (SNI) that the client sends. Two host certificates with the same name return the `Duplicate` error. A resolver serves a set of names, each an exact name or a wildcard: `HostResolver::new` serves every host certificate's name, and `HostResolver::for_names` returns a resolver with the same certificates that serves only the names it's given. The following diagram shows the selection.

```mermaid
flowchart TD
    A["Client hello"] --> S{"Does the resolver serve the SNI?"}
    S -->|"Yes"| B{"Does the SNI equal a host certificate's name, ignoring case?"}
    S -->|"No"| D
    B -->|"Yes"| C["That host's certificate"]
    B -->|"No"| E{"Does a wildcard host certificate's name cover the SNI?"}
    E -->|"Yes"| F["That wildcard host's certificate"]
    E -->|"No"| D["Authority leaf"]
    A -->|"No SNI"| D
```

An exact name therefore wins over a wildcard that also covers it, and a host certificate for `localhost` or a name under it wins over the authority leaf. A handshake for an IP address or without a server name gets the authority leaf, and so does a handshake for `localhost` when no host certificate covers it. A handshake for any other name also gets the authority leaf, even when a host certificate covers that name but the resolver doesn't serve it. The client then rejects it, because the leaf doesn't certify that name.

`server_config` builds the rustls server configuration around the resolver. It uses the ring cryptography provider, the TLS 1.2 and 1.3 protocol versions that rustls enables by default, and no client certificates. The caller sets the ALPN protocols.

## Cryptography provider

The crate uses [ring](https://github.com/briansmith/ring) for all of its cryptography. [src/key.rs](../../crates/azure-double-tls/src/key.rs) and [src/root.rs](../../crates/azure-double-tls/src/root.rs) call ring directly to generate keys, hash public keys, and check the stored root's signature, and rustls's ring provider runs the handshakes. rcgen is built without its default features, so it signs through the crate's ring key and brings no second library.

rustls 0.23.48 marks its ring provider deprecated, with the note `no support for post-quantum algorithms`. A post-quantum key exchange protects recorded traffic from a future quantum computer. Azure Double's HTTPS traffic stays on the machine, between a local client and a loopback listener, so it doesn't need one. [src/resolver.rs](../../crates/azure-double-tls/src/resolver.rs) records this reason where it uses the provider.

rustls's default provider is [aws-lc-rs](https://github.com/aws/aws-lc-rs). It aims to keep the ring API, and with rustls 0.23.48 its licenses pass the [dependency policy](../dependency-policy.md) once this crate's ISC and BSD-3-Clause allowances are in place. The crate moves to aws-lc-rs when a rustls release removes the ring provider, or when ring stops receiving security fixes. That change replaces the `ring::` calls in `key.rs` and `root.rs` with their aws-lc-rs equivalents, switches the provider in `resolver.rs`, and removes the `windows-sys` 0.52 entry that only ring needs from the [allowed duplicate versions](../dependency-policy.md#allowed-duplicate-versions).

## HTTPS listeners

`azure-double start` serves HTTPS on each listener that the operator gives an `https://` origin ([CLI guide](../cli.md#serve-a-listener-over-https)). Every other listener serves plain HTTP. Only when at least one listener has an origin does the command build a resolver. It loads each `--host-certificate` first and checks that no two name the same host, so a start that refuses one leaves the state directory as it was. It then decides whether the run needs the installation root. The names that the HTTPS listeners serve are their origins' hosts, `login.microsoftonline.com` for the sign-in authority, and, when the Key Vault origin isn't a wildcard, each `<vault>.vault.localhost`, which only the authority leaf certifies. When host certificates cover every one of those names, the command neither creates nor loads the installation root, and no service trusts it. It issues the authority leaf from a root that it generates in memory, writes nowhere, and trusts nowhere, so the leaf serves only handshakes that no host certificate answers, and every client rejects it. Otherwise, it loads or creates the installation root, issues the authority leaf from it, and every service trusts the root. In both cases it builds one resolver from the leaf and the host certificates. Each HTTPS listener gets its own server configuration around `for_names` with the hosts of its own services, so it presents a host certificate only for those hosts, never for another listener's. The sign-in authority's hosts also include `login.microsoftonline.com`, where MSAL.NET sends instance discovery ([CLI guide](../cli.md#share-a-port-among-https-services)).

Because `login.microsoftonline.com` counts as a served name, a run that serves the sign-in authority over HTTPS needs a certificate for that name too, even when every origin is `localhost`, to leave the installation root out.

HTTPS origins with the same port share one listener ([CLI guide](../cli.md#share-a-port-among-https-services)). A listener whose hosts all belong to one service serves that service's routes, whatever name the client sent. A client that checks names reaches it only through that service's hosts or a name that the authority leaf certifies. A listener with several services chooses one for each request by the name that the request targets: the authority of an absolute-form request target, or else the `Host` header ([RFC 9112, section 3.2.2](https://www.rfc-editor.org/rfc/rfc9112#section-3.2.2)). An exact name wins over a wildcard. The listener answers `421 Misdirected Request` ([RFC 9110, section 15.5.20](https://www.rfc-editor.org/rfc/rfc9110#section-15.5.20)) when no service has that name, or when the name differs from the handshake's SNI. The second rule matters because the resolver chose the certificate for the SNI, which might not certify the name in the request. A connection without SNI may target only an IP address, because only a client that connects to an IP address omits SNI ([RFC 6066, section 3](https://www.rfc-editor.org/rfc/rfc6066#section-3)).

The configuration offers only `http/1.1` through *application-layer protocol negotiation* (ALPN), because the server speaks only HTTP/1.1. Each accepted connection has 10 seconds to complete its handshake. A handshake that fails or stalls closes only its own connection. After the handshake, the connection is served the same way as a plain HTTP connection.

Each HTTPS listener binds the addresses that the [CLI guide](../cli.md#choose-the-addresses-that-listeners-bind) describes, and its reported endpoint is its origin with the bound port. The endpoint leaves out port 443, as a URL parser does when it writes a URL back out. A wildcard origin keeps its wildcard in the endpoint, such as `https://*.vault.azure.net/`.

## Tests

`cargo test --workspace --locked` runs the crate's unit tests, [`tests/root_storage.rs`](../../crates/azure-double-tls/tests/root_storage.rs), and [`tests/published_certificate.rs`](../../crates/azure-double-tls/tests/published_certificate.rs). They control the clock and every file they read ([Tests control every input](principles.md#p7-tests-control-every-input)). They cover root uniqueness, the key identifier, the authority leaf's names, every host-certificate check including wildcard names, the selection rules in real handshakes, the one-label wildcard rule, an exact name over a wildcard, storage and its file format, directory permissions, malformed and mismatched root files, root files whose certificate isn't the installation root, and a creator that loses the race to link the file. They also cover each storage check: state and certificate directories that other users can change or that are symbolic links, and root files that other users can read, that are symbolic links, named pipes, or directories, or that are too large. They check `load`, `replace`, and publishing, including that publishing writes no key and removes a replaced root's certificate. No test checks the directory flush, because a test can't observe it without a crash, and no test runs as a second user, so the owner check is covered by a unit test of the rule alone.

[`tests/published_certificate_openssl.rs`](../../crates/azure-double-tls/tests/published_certificate_openssl.rs) checks that the published file's name equals `openssl x509 -subject_hash`, and that `openssl verify -CApath` finds the root in the published directory and accepts the authority leaf. It builds only with the `engine` feature.

[`tests/shared_port.rs`](../../crates/azure-double-provider-example/tests/shared_port.rs) in the example provider runs `azure-double start` with the sign-in authority, Microsoft Graph, and a wildcard Key Vault origin on one port. Through real handshakes, it checks that each name reaches its own provider, that the readiness `hosts` array lists each one, and that the listener refuses every other name with `421` or a certificate the client rejects. It also sends MSAL.NET's instance discovery request for `login.microsoftonline.com`, through a client that trusts only the operator's root, and checks that the authority receives it. Microsoft Graph serves the same path. With the authority at `localhost` on the shared port, the request reaches the authority through `login.microsoftonline.com` too. With the authority on another port, the handshake for `login.microsoftonline.com` on port 443 fails, whether Microsoft Graph has that port alone or shares it with Key Vault. A Microsoft Graph client that reaches the port of Key Vault alone also fails the handshake, instead of reaching Key Vault. A misdirected request that waits for `100 Continue` gets its `421` before it sends its body. Host certificates cover every name in these runs, so no installation root exists, and a client that asks for another listener's host fails the handshake with an unknown issuer.

The [CLI guide](../cli.md#test-the-cli) describes the tests of the certificate commands, including the container-only trust-store tests.

[`tests/https.rs`](../../crates/azure-double-provider-example/tests/https.rs) runs `azure-double start` with HTTPS origins and connects with rustls clients. One client trusts only the root that `azure-double certificate export` writes. It checks that the reported endpoints name the bound ports, that a provider sees the same endpoints, and that each HTTPS listener serves its own service, including at two names under `vault.localhost`. It also checks that the portal stays on plain HTTP and that an HTTPS listener doesn't answer plain HTTP. Another client trusts only a test root that issued host certificates for `login.microsoftonline.com` and `graph.microsoft.com`. It checks that the authority listener presents the certificate for `login.microsoftonline.com` on its own port and still presents the authority leaf for `localhost`, and that the Microsoft Graph listener answers at `graph.microsoft.com`. A run whose host certificates for `localhost`, `*.vault.localhost`, and `login.microsoftonline.com` cover every listener writes no installation root and serves a client that trusts only the test root at `https://localhost:<port>`. A run whose Key Vault origin isn't a wildcard creates the installation root even when a host certificate covers its origin. [`tests/start.rs`](../../crates/azure-double/tests/start.rs) in the `azure-double` crate checks that a start refused for a host certificate it can't read leaves no root file, and that an origin without a host certificate creates one.

Two tests check the name constraints in real verifiers. They sign a certificate for `graph.microsoft.com` with the root's key, bypassing the crate's own checks, and confirm that the verifier rejects it:

- A unit test in `src/root.rs` uses rustls-webpki, the verifier rustls clients use. It expects `NameConstraintViolation`.
- [`tests/name_constraint_openssl.rs`](../../crates/azure-double-tls/tests/name_constraint_openssl.rs) uses the `openssl verify` command. .NET on Linux [uses OpenSSL](https://learn.microsoft.com/en-us/dotnet/standard/security/cross-platform-cryptography) for its cryptography. The test expects `permitted subtree violation`. It also checks that OpenSSL accepts the authority leaf for `localhost`, `contoso.vault.localhost`, `127.0.0.1`, and `::1`, and rejects it for `a.contoso.vault.localhost` with `hostname mismatch`.

A third test signs a certificate for email protection with the root's key and confirms that OpenSSL refuses the root for S/MIME signing. It expects OpenSSL error 26, an unsuitable certificate purpose, at depth 1, the root.

The same OpenSSL test target prints the root and the authority leaf with `openssl x509 -text` and checks the other fields in both tables, except the key source, serial number, and key identifiers. It builds only with the crate's `engine` feature and needs `openssl` on `PATH`. [Build and check the Rust workspace](../../CONTRIBUTING.md#build-and-check-the-rust-workspace) has the command.

The tests pass with OpenSSL 3.0. No test checks the constraints with the verifiers on Windows or macOS.
