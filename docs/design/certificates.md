# Certificates

The `azure-double-tls` crate creates the certificates that Azure Double uses for HTTPS and selects one for each TLS handshake. Some clients, such as the .NET identity libraries, accept only HTTPS for metadata, keys, tokens, and Microsoft Graph. [Clients that refuse HTTP](values.md#clients-that-refuse-http) explains how Azure Double serves them. The crate creates a certificate authority for each installation, issues the server certificate for `localhost`, loads certificates that an operator supplies for other host names, and builds the [rustls](https://github.com/rustls/rustls) server configuration that selects among them. [rcgen](https://github.com/rustls/rcgen) builds the certificates, and [ring](https://github.com/briansmith/ring) provides the cryptography. The crate changes no trust store.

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

`InstallationRoot::load_or_create` in [src/root.rs](../../crates/azure-double-tls/src/root.rs) stores the root in `installation-root.pem` in the directory the caller names. When the directory doesn't exist, `load_or_create` creates it and any missing parents. On Unix systems, only the owner can open the directories it creates (mode `0700`). A directory that already exists keeps its permissions.

The file holds the PKCS #8 private key, then the certificate, both in PEM form with LF line endings. On Linux and other Unix systems, the file has mode `0600`, so only its owner can read or write it. On Windows, the file inherits its directory's access control list.

The following sequence shows how `InstallationRoot::load_or_create` reads or creates the root when two processes start at once.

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

Each process writes its root to a new temporary file, flushes it to disk, and then creates `installation-root.pem` as a hard link to that file. Creating a link fails when the name already exists, so the first link wins, and every process uses the same root. A reader never sees a partly written file. The temporary file is removed in either case. On Unix systems, the process then flushes the directory to disk, so the new name survives a crash. The code holds no locks ([No locks](principles.md#p9-no-locks)).

An existing file is used only when it holds an ECDSA P-256 key and the certificate that `InstallationRoot::generate` makes for that key. Each field of the certificate must equal the field of a root rebuilt from the key, except the serial number and validity, and the key must have signed it. A file that another program writes therefore can't widen what the root certifies, for example by leaving out the name constraints. Any other file is reported as `RootError::Malformed`. Azure Double never replaces it, because a replaced root would no longer match the copy that a person added to a trust store. A version of Azure Double that changes the root's fields reports older roots as `Malformed` too, so such a change needs a way to replace the root.

Root storage has these limits. In each case, a client that trusts the root accepts the certificates that someone else issues for local names.

- The file's owner and mode aren't checked when it's read. A program that runs as the same user can read the key and issue certificates.
- Another user who can write to the directory can replace the file with a root whose key they know, or replace the temporary file before it's linked.
- Symbolic links are followed, and the file is read whole, with no size limit.
- On Windows, the directory and the file inherit their parent's access list. A directory in a shared location, such as `C:\ProgramData`, lets other users read the key, so use a directory in the user's profile.
- The root is valid for 10 years, and the crate has no way to replace it.

A command that trusts or serves the root needs owner and mode checks on Unix, owner and access-list checks on Windows, and a refusal to follow symbolic links before it ships. This crate doesn't make those checks.

## Authority leaf

`InstallationRoot::issue_authority_leaf` in [src/root.rs](../../crates/azure-double-tls/src/root.rs) issues the server certificate for the authority host. Each call creates a new ECDSA P-256 key.

| Field | Value |
|---|---|
| Subject | `CN = localhost` |
| Subject alternative names | DNS `localhost`, IP `127.0.0.1`, and IP `::1` |
| Basic constraints | Critical, the certificate can't sign other certificates |
| Key usage | Critical, digital signature |
| Extended key usage | TLS server authentication |
| Authority key identifier | The root's key identifier |
| Validity | From 1 hour before issue until 397 days after it |

397 days is under the 825-day limit that [Apple platforms set](https://support.apple.com/en-us/103769) for every TLS server certificate, including certificates from roots that a person adds. The leaf's chain holds only the leaf, because the client must already have the root.

## Host certificates

Some clients call a fixed Microsoft host name, such as `graph.microsoft.com`, and accept no other name. Azure Double never creates a certificate for a name outside the root's constraints. An operator supplies the certificate and key, and `HostCertificate::load` in [src/host_certificate.rs](../../crates/azure-double-tls/src/host_certificate.rs) checks them. The checks run in the following order, and the first failure returns its error.

| Check | Error |
|---|---|
| The name is a DNS name. [RFC 6066](https://www.rfc-editor.org/rfc/rfc6066#section-3) doesn't permit IP addresses as TLS server names. | `NotADnsName` |
| The root's constraints don't cover the name. Only the installation root certifies those names, and today it issues only the authority leaf. | `LocalName` |
| The certificate file can be read and holds valid PEM. | `Unreadable` |
| The certificate file holds at least one certificate. | `NoCertificate` |
| The key file can be read and holds valid PEM. | `Unreadable` |
| The key file holds a private key. | `NoKey` |
| The key is an RSA, ECDSA, or Ed25519 key that rustls supports. | `UnsupportedKey` |
| The first certificate parses. | `InvalidCertificate` |
| The key belongs to the first certificate. | `KeyMismatch` |
| The certificate's subject alternative names cover the name. | `NameNotCovered` |

Names are compared in lowercase, without a trailing dot. The certificate file can hold a chain, leaf first, and the resolver returns the whole chain. Loading a certificate doesn't check who issued it or when it expires. The client decides whether to accept the issuer and the validity period. Both files are read whole, with no size limit.

## Certificate selection

`HostResolver` in [src/resolver.rs](../../crates/azure-double-tls/src/resolver.rs) selects the certificate for each TLS handshake from the server name indication (SNI) that the client sends. Two host certificates with the same name return the `Duplicate` error. The following diagram shows the selection.

```mermaid
flowchart TD
    A["Client hello"] --> B{"Does the SNI equal a host certificate's name, ignoring case?"}
    B -->|"Yes"| C["That host's certificate"]
    B -->|"No, or no SNI"| D["Authority leaf"]
```

A handshake for `localhost`, for an IP address, or without a server name gets the authority leaf. A handshake for any other name also gets the authority leaf. The client then rejects it, because the leaf doesn't certify that name.

`server_config` builds the rustls server configuration around the resolver. It uses the ring cryptography provider, the TLS 1.2 and 1.3 protocol versions that rustls enables by default, and no client certificates. The caller sets the ALPN protocols.

## Cryptography provider

The crate uses [ring](https://github.com/briansmith/ring) for all of its cryptography. [src/key.rs](../../crates/azure-double-tls/src/key.rs) and [src/root.rs](../../crates/azure-double-tls/src/root.rs) call ring directly to generate keys, hash public keys, and check the stored root's signature, and rustls's ring provider runs the handshakes. rcgen is built without its default features, so it signs through the crate's ring key and brings no second library.

rustls 0.23.48 marks its ring provider deprecated, with the note `no support for post-quantum algorithms`. A post-quantum key exchange protects recorded traffic from a future quantum computer. Azure Double's HTTPS traffic stays on the machine, between a local client and a loopback listener, so it doesn't need one. [src/resolver.rs](../../crates/azure-double-tls/src/resolver.rs) records this reason where it uses the provider.

rustls's default provider is [aws-lc-rs](https://github.com/aws/aws-lc-rs). It aims to keep the ring API, and with rustls 0.23.48 its licenses pass the [dependency policy](../dependency-policy.md) once this crate's ISC and BSD-3-Clause allowances are in place. The crate moves to aws-lc-rs when a rustls release removes the ring provider, or when ring stops receiving security fixes. That change replaces the `ring::` calls in `key.rs` and `root.rs` with their aws-lc-rs equivalents, switches the provider in `resolver.rs`, and removes the `windows-sys` 0.52 entry that only ring needs from the [allowed duplicate versions](../dependency-policy.md#allowed-duplicate-versions).

## Tests

`cargo test --workspace --locked` runs the crate's unit tests and [`tests/root_storage.rs`](../../crates/azure-double-tls/tests/root_storage.rs). They control the clock and every file they read ([Tests control every input](principles.md#p7-tests-control-every-input)). They cover root uniqueness, the key identifier, the authority leaf's names, every host-certificate check, the selection rules in real handshakes, storage and its file format, directory permissions on Unix, malformed and mismatched root files, root files whose certificate isn't the installation root, and a creator that loses the race to link the file. No test checks the directory flush, because a test can't observe it without a crash.

Two tests check the name constraints in real verifiers. They sign a certificate for `graph.microsoft.com` with the root's key, bypassing the crate's own checks, and confirm that the verifier rejects it:

- A unit test in `src/root.rs` uses rustls-webpki, the verifier rustls clients use. It expects `NameConstraintViolation`.
- [`tests/name_constraint_openssl.rs`](../../crates/azure-double-tls/tests/name_constraint_openssl.rs) uses the `openssl verify` command. .NET on Linux [uses OpenSSL](https://learn.microsoft.com/en-us/dotnet/standard/security/cross-platform-cryptography) for its cryptography. The test expects `permitted subtree violation`, and it also checks that OpenSSL accepts the authority leaf for `localhost`, `127.0.0.1`, and `::1`.

A third test signs a certificate for email protection with the root's key and confirms that OpenSSL refuses the root for S/MIME signing. It expects OpenSSL error 26, an unsuitable certificate purpose, at depth 1, the root.

The same OpenSSL test target prints the root and the authority leaf with `openssl x509 -text` and checks the other fields in both tables, except the key source, serial number, and key identifiers. It builds only with the crate's `engine` feature and needs `openssl` on `PATH`. [Build and check the Rust workspace](../../CONTRIBUTING.md#build-and-check-the-rust-workspace) has the command.

The tests pass with OpenSSL 3.0. No test checks the constraints with the verifiers on Windows or macOS.
