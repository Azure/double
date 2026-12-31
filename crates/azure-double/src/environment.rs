//! The declared configuration that the command line reads from its process environment.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};

/// A process environment variable that the command line reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Variable {
    /// Turns off color in the help banner.
    NoColor,
    /// Set by sudo to the ID of the user who ran it.
    SudoUid,
    /// The base of the state directory.
    XdgStateHome,
    /// The base of the configuration directory, where browsers keep everyday profiles.
    XdgConfigHome,
    /// The user's home directory.
    Home,
    /// The base of the state directory on Windows.
    LocalAppData,
    /// The directories of trusted certificates that OpenSSL reads.
    SslCertDir,
    /// The extra trusted certificate file that Node.js reads.
    NodeExtraCaCerts,
    /// The tenant documents to import when no `--seed` names any.
    Seed,
    /// The Azure CLI's configuration directory, when it isn't the default.
    AzureConfigDir,
    /// The services to start when no `--service` names any.
    Services,
    /// The address that services report as each caller's, when it isn't the connection's.
    NetworkAddress,
    /// Whether errors show secrets, which are otherwise redacted.
    ShowSecrets,
    /// The seed of the environment's generated identifiers and random draws.
    RandomSeed,
    /// The Windows directory, which holds the hosts file `status` reads.
    SystemRoot,
}

impl Variable {
    const ALL: [Self; 15] = [
        Self::NoColor,
        Self::SudoUid,
        Self::XdgStateHome,
        Self::XdgConfigHome,
        Self::Home,
        Self::LocalAppData,
        Self::SslCertDir,
        Self::NodeExtraCaCerts,
        Self::Seed,
        Self::AzureConfigDir,
        Self::Services,
        Self::NetworkAddress,
        Self::ShowSecrets,
        Self::RandomSeed,
        Self::SystemRoot,
    ];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::NoColor => "NO_COLOR",
            Self::SudoUid => "SUDO_UID",
            Self::XdgStateHome => "XDG_STATE_HOME",
            Self::XdgConfigHome => "XDG_CONFIG_HOME",
            Self::Home => "HOME",
            Self::LocalAppData => "LOCALAPPDATA",
            Self::SslCertDir => "SSL_CERT_DIR",
            Self::NodeExtraCaCerts => "NODE_EXTRA_CA_CERTS",
            Self::Seed => "AZURE_DOUBLE_SEED",
            Self::AzureConfigDir => "AZURE_CONFIG_DIR",
            Self::Services => "AZURE_DOUBLE_SERVICES",
            Self::NetworkAddress => "AZURE_DOUBLE_NETWORK_ADDRESS",
            Self::ShowSecrets => "AZURE_DOUBLE_SHOW_SECRETS",
            Self::RandomSeed => "AZURE_DOUBLE_RANDOM_SEED",
            Self::SystemRoot => "SystemRoot",
        }
    }
}

/// The values of the declared variables. The command line reads them once, when it starts, and
/// passes them to the code that needs them, so a unit test supplies its own values instead of
/// changing the process environment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Environment {
    values: BTreeMap<Variable, OsString>,
}

impl Environment {
    /// Reads each declared variable from the process environment.
    #[expect(
        clippy::disallowed_methods,
        reason = "the command line reads its declared configuration from the process environment \
                  once, when it starts"
    )]
    pub(crate) fn from_process() -> Self {
        Self::from_values(
            Variable::ALL
                .into_iter()
                .filter_map(|variable| Some((variable, std::env::var_os(variable.name())?))),
        )
    }

    /// An environment that holds only `values`.
    pub(crate) fn from_values(values: impl IntoIterator<Item = (Variable, OsString)>) -> Self {
        Self {
            values: values.into_iter().collect(),
        }
    }

    /// The value of `variable`, or `None` when it's unset.
    pub(crate) fn get(&self, variable: Variable) -> Option<&OsStr> {
        self.values.get(&variable).map(OsString::as_os_str)
    }
}
