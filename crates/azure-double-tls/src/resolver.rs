//! The server certificate resolver: it picks the certificate for each TLS handshake from the
//! server name the client sends.

use std::sync::Arc;

use rustls::ServerConfig;
use rustls::crypto::CryptoProvider;
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;

use crate::host_certificate::{HostCertificate, HostCertificateError};
use crate::host_name::host_matches;

/// Picks the certificate for each TLS handshake from the client's server name indication (SNI).
///
/// A resolver presents a named host's certificate only for a server name it serves: any name a
/// certificate covers, for a resolver from [`HostResolver::new`], or the names given to
/// [`HostResolver::for_names`]. For such a name, an exact match on a named host's name, ignoring
/// case, picks that host's certificate. Otherwise a wildcard host such as `*.vault.azure.net`
/// picks its certificate for a name one label under it. An operator's certificate for `localhost`
/// therefore wins over the root's leaf for `localhost`. Every other handshake, including one
/// for an IP address, one without a server name, and one for a name the resolver doesn't serve,
/// gets the root's leaf. A client that asked for another name then rejects the root's leaf
/// through its own name check.
#[derive(Debug)]
pub struct HostResolver {
    leaf: Arc<CertifiedKey>,
    hosts: Arc<[HostCertificate]>,
    /// The names, each possibly a wildcard, that the resolver presents a named host's certificate
    /// for.
    served: Vec<String>,
}

impl HostResolver {
    /// Creates a resolver from the root's leaf and the named hosts' certificates.
    ///
    /// # Errors
    ///
    /// Returns [`HostCertificateError::Duplicate`] when two certificates name the same host.
    pub fn new(
        leaf: CertifiedKey,
        hosts: Vec<HostCertificate>,
    ) -> Result<Self, HostCertificateError> {
        Self::check_distinct(&hosts)?;
        let served = hosts.iter().map(|host| host.name().to_owned()).collect();
        Ok(Self {
            leaf: Arc::new(leaf),
            hosts: hosts.into(),
            served,
        })
    }

    /// Checks that no two of `hosts` name the same host, the check [`HostResolver::new`] makes. A
    /// caller can make it before it has the root's leaf, so that a refused start changes
    /// nothing on disk.
    ///
    /// # Errors
    ///
    /// Returns [`HostCertificateError::Duplicate`] when two certificates name the same host.
    pub fn check_distinct(hosts: &[HostCertificate]) -> Result<(), HostCertificateError> {
        for (index, host) in hosts.iter().enumerate() {
            if hosts[..index]
                .iter()
                .any(|other| other.name() == host.name())
            {
                return Err(HostCertificateError::Duplicate {
                    name: host.name().to_owned(),
                });
            }
        }
        Ok(())
    }

    /// A resolver with the same certificates that serves only `names`, each a host name or a
    /// wildcard that [`host_matches`] compares with the server name. A listener that uses one for
    /// the names of its own hosts presents no other host's certificate, so a client that reaches
    /// it by another listener's host name rejects the handshake instead of reaching the wrong
    /// service.
    #[must_use]
    pub fn for_names<I>(&self, names: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<String>,
    {
        Self {
            leaf: Arc::clone(&self.leaf),
            hosts: Arc::clone(&self.hosts),
            served: names.into_iter().map(Into::into).collect(),
        }
    }

    /// [`HostResolver::for_names`] with `leaf` as the leaf for every handshake that no named
    /// host's certificate answers. A listener that uses one with a leaf that names only its own
    /// hosts presents no certificate for another listener's host.
    #[must_use]
    pub fn for_listener<I>(&self, names: I, leaf: CertifiedKey) -> Self
    where
        I: IntoIterator,
        I::Item: Into<String>,
    {
        Self {
            leaf: Arc::new(leaf),
            ..self.for_names(names)
        }
    }

    /// The names of the hosts that have a certificate.
    pub fn host_names(&self) -> impl Iterator<Item = &str> {
        self.hosts.iter().map(HostCertificate::name)
    }

    /// The certificate for a server name the resolver serves: the named host's certificate for an
    /// exact match, else the first wildcard host's certificate that matches. The root's leaf
    /// for any other server name.
    fn select(&self, server_name: Option<&str>) -> &Arc<CertifiedKey> {
        server_name
            .filter(|server_name| {
                self.served
                    .iter()
                    .any(|served| host_matches(served, server_name))
            })
            .and_then(|server_name| {
                self.hosts
                    .iter()
                    .find(|host| host.name().eq_ignore_ascii_case(server_name))
                    .or_else(|| {
                        self.hosts
                            .iter()
                            .find(|host| host_matches(host.name(), server_name))
                    })
            })
            .map_or(&self.leaf, HostCertificate::certified_key)
    }
}

impl ResolvesServerCert for HostResolver {
    fn resolve(&self, client_hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(Arc::clone(self.select(client_hello.server_name())))
    }
}

/// Builds the rustls server configuration for the HTTPS listener.
///
/// The configuration uses the ring crypto provider, rustls's default protocol versions, no client
/// certificates, and the resolver. The caller sets the ALPN protocols.
///
/// # Errors
///
/// Returns the rustls error when the provider does not support the default protocol versions.
pub fn server_config(resolver: Arc<HostResolver>) -> Result<ServerConfig, rustls::Error> {
    Ok(
        ServerConfig::builder_with_provider(Arc::new(ring_provider()))
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_cert_resolver(resolver),
    )
}

/// rustls's ring crypto provider.
pub(crate) fn ring_provider() -> CryptoProvider {
    #[expect(
        deprecated,
        reason = "rustls 0.23.48 deprecates the ring provider because ring has no post-quantum key \
                  exchange; listeners on local addresses do not need it"
    )]
    rustls::crypto::ring::default_provider()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rustls::{CertificateError, Error as TlsError};

    use super::{HostResolver, server_config};
    use crate::host_certificate::{HostCertificate, HostCertificateError};
    use crate::root::InstallationRoot;
    use crate::test_support::{OperatorAuthority, ScratchDirectory, client_config, handshake, now};

    const GRAPH: &str = "graph.microsoft.com";
    const VAULTS: &str = "*.vault.azure.net";

    struct Fixture {
        root: InstallationRoot,
        operator: OperatorAuthority,
        resolver: Arc<HostResolver>,
    }

    fn fixture(test: &str) -> Fixture {
        let directory = ScratchDirectory::new(test);
        let root = InstallationRoot::generate(now()).unwrap();
        let operator = OperatorAuthority::new();
        let issued = operator.issue(&[GRAPH]);
        let host = HostCertificate::load(
            GRAPH,
            &directory.write("graph.pem", &issued.certificate),
            &directory.write("graph-key.pem", &issued.key),
        )
        .unwrap();
        let leaf = root.issue_leaf(std::iter::empty(), now()).unwrap();
        let resolver = Arc::new(HostResolver::new(leaf, vec![host]).unwrap());
        Fixture {
            root,
            operator,
            resolver,
        }
    }

    impl Fixture {
        fn connect(
            &self,
            name: &str,
        ) -> Result<rustls::pki_types::CertificateDer<'static>, TlsError> {
            let server = Arc::new(server_config(Arc::clone(&self.resolver)).unwrap());
            let client = client_config(&[self.root.certificate_der(), self.operator.certificate()]);
            handshake(server, client, name)
        }

        fn root_leaf(&self) -> &rustls::pki_types::CertificateDer<'static> {
            &self.resolver.leaf.cert[0]
        }
    }

    #[test]
    fn localhost_gets_the_root_leaf() {
        let fixture = fixture("resolver-localhost");
        let presented = fixture.connect("localhost").unwrap();
        assert_eq!(&presented, fixture.root_leaf());
    }

    /// With an operator's certificate for `localhost`, a client that trusts only the operator's
    /// certificate leaf completes a handshake for `localhost`. A handshake for an IP address
    /// sends no server name, so it still gets the root's leaf.
    #[test]
    fn an_operator_certificate_for_localhost_is_presented_for_localhost() {
        let directory = ScratchDirectory::new("resolver-operator-localhost");
        let root = InstallationRoot::generate(now()).unwrap();
        let operator = OperatorAuthority::new();
        let issued = operator.issue(&["localhost"]);
        let host = HostCertificate::load_local(
            "localhost",
            "azure-double.localhost",
            &directory.write("localhost.pem", &issued.certificate),
            &directory.write("localhost-key.pem", &issued.key),
        )
        .unwrap();
        let leaf = root.issue_leaf(std::iter::empty(), now()).unwrap();
        let resolver = Arc::new(HostResolver::new(leaf, vec![host]).unwrap());
        let server = Arc::new(server_config(Arc::clone(&resolver)).unwrap());

        let trusts_operator = client_config(&[operator.certificate()]);
        let presented = handshake(Arc::clone(&server), trusts_operator, "localhost").unwrap();
        assert_eq!(presented, issued.der);

        let trusts_root = client_config(&[root.certificate_der()]);
        let presented = handshake(server, trusts_root, "127.0.0.1").unwrap();
        assert_eq!(presented, resolver.leaf.cert[0]);
    }

    #[test]
    fn a_handshake_without_a_server_name_gets_the_root_leaf() {
        // A client connecting to an IP address sends no server name.
        let fixture = fixture("resolver-no-sni");
        let presented = fixture.connect("127.0.0.1").unwrap();
        assert_eq!(&presented, fixture.root_leaf());
    }

    #[test]
    fn a_named_host_gets_its_certificate() {
        let fixture = fixture("resolver-named");
        let presented = fixture.connect(GRAPH).unwrap();
        assert_eq!(presented, fixture.resolver.hosts[0].certified_key().cert[0]);
    }

    #[test]
    fn host_names_match_without_regard_to_case() {
        let fixture = fixture("resolver-case");
        let selected = fixture.resolver.select(Some("GRAPH.Microsoft.COM"));
        assert!(Arc::ptr_eq(
            selected,
            fixture.resolver.hosts[0].certified_key()
        ));
    }

    #[test]
    fn an_unknown_name_gets_the_root_leaf_and_the_client_rejects_it() {
        let fixture = fixture("resolver-unknown");
        let refused = fixture.connect("management.azure.com");
        assert!(
            matches!(
                refused,
                Err(TlsError::InvalidCertificate(
                    CertificateError::NotValidForName
                        | CertificateError::NotValidForNameContext { .. }
                ))
            ),
            "{refused:?}"
        );
    }

    /// Loads an operator's certificate for each name, in order.
    fn resolver_for(test: &str, root: &InstallationRoot, names: &[&str]) -> HostResolver {
        let directory = ScratchDirectory::new(test);
        let operator = OperatorAuthority::new();
        let hosts = names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let issued = operator.issue(&[name]);
                HostCertificate::load(
                    name,
                    &directory.write(&format!("{index}.pem"), &issued.certificate),
                    &directory.write(&format!("{index}-key.pem"), &issued.key),
                )
                .unwrap()
            })
            .collect();
        HostResolver::new(root.issue_leaf(std::iter::empty(), now()).unwrap(), hosts).unwrap()
    }

    #[test]
    fn a_wildcard_host_gets_its_certificate_for_one_label_only() {
        let root = InstallationRoot::generate(now()).unwrap();
        let resolver = resolver_for("resolver-wildcard", &root, &[VAULTS]);
        let wildcard = resolver.hosts[0].certified_key();
        for name in ["contoso-kv.vault.azure.net", "Fabrikam.Vault.Azure.Net"] {
            assert!(Arc::ptr_eq(resolver.select(Some(name)), wildcard), "{name}");
        }
        for name in ["vault.azure.net", "a.b.vault.azure.net"] {
            assert!(
                Arc::ptr_eq(resolver.select(Some(name)), &resolver.leaf),
                "{name}"
            );
        }
    }

    #[test]
    fn an_exact_name_wins_over_a_wildcard() {
        let root = InstallationRoot::generate(now()).unwrap();
        let exact = "special.vault.azure.net";
        let resolver = resolver_for("resolver-exact-wins", &root, &[VAULTS, exact]);
        assert!(Arc::ptr_eq(
            resolver.select(Some(exact)),
            resolver.hosts[1].certified_key()
        ));
        assert!(Arc::ptr_eq(
            resolver.select(Some("other.vault.azure.net")),
            resolver.hosts[0].certified_key()
        ));
    }

    /// A listener presents only its own hosts' certificates, so a client that reaches it by
    /// another listener's host name rejects the root's leaf instead of reaching the wrong
    /// service.
    #[test]
    fn a_resolver_for_some_names_presents_only_their_certificates() {
        let root = InstallationRoot::generate(now()).unwrap();
        let every = resolver_for("resolver-for-names", &root, &[VAULTS, GRAPH]);
        let (vaults, graph) = (
            every.hosts[0].certified_key(),
            every.hosts[1].certified_key(),
        );
        let picks = |resolver: &HostResolver, name: &str, expected: &Arc<_>| {
            assert!(
                Arc::ptr_eq(resolver.select(Some(name)), expected),
                "{:?} for {name}",
                resolver.served
            );
        };

        let resolver = every.for_names([VAULTS]);
        picks(&resolver, "contoso.vault.azure.net", vaults);
        picks(&resolver, GRAPH, &every.leaf);

        let resolver = every.for_names(["contoso.vault.azure.net"]);
        picks(&resolver, "Contoso.Vault.Azure.Net", vaults);
        picks(&resolver, "fabrikam.vault.azure.net", &every.leaf);

        let resolver = every.for_names(["localhost", GRAPH]);
        picks(&resolver, GRAPH, graph);
        picks(&resolver, "localhost", &every.leaf);
        picks(&resolver, "contoso.vault.azure.net", &every.leaf);

        // A resolver from `new` serves every certificate's names.
        picks(&every, GRAPH, graph);
        picks(&every, "contoso.vault.azure.net", vaults);
    }

    #[test]
    fn host_names_lists_the_named_hosts() {
        let fixture = fixture("resolver-names");
        assert_eq!(fixture.resolver.host_names().collect::<Vec<_>>(), [GRAPH]);
    }

    #[test]
    fn refuses_two_certificates_for_one_host() {
        let directory = ScratchDirectory::new("resolver-duplicate");
        let root = InstallationRoot::generate(now()).unwrap();
        let operator = OperatorAuthority::new();
        for second in [GRAPH, "Graph.Microsoft.com."] {
            let hosts = [GRAPH, second]
                .into_iter()
                .enumerate()
                .map(|(index, name)| {
                    let issued = operator.issue(&[GRAPH]);
                    HostCertificate::load(
                        name,
                        &directory.write(&format!("graph-{index}.pem"), &issued.certificate),
                        &directory.write(&format!("graph-{index}-key.pem"), &issued.key),
                    )
                    .unwrap()
                })
                .collect();
            let refused =
                HostResolver::new(root.issue_leaf(std::iter::empty(), now()).unwrap(), hosts);
            assert!(
                matches!(refused, Err(HostCertificateError::Duplicate { .. })),
                "{second}: {refused:?}"
            );
            assert_eq!(
                refused.unwrap_err().to_string(),
                format!("host certificate for {GRAPH}: the name is given more than once")
            );
        }
    }
}
