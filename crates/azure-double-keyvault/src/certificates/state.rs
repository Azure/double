//! The vault's certificates and every change to them, each one compare-and-swap.
//!
//! A certificate's name is also the name of its key and its secret. While the vault holds the
//! certificate, live or deleted, the stores of keys and secrets hold a marker under that name, so a
//! key or a secret can't take it, and each store still decides a name by itself.

use std::collections::BTreeMap;

use azure_double_state::Precondition;

use super::{ContentType, Policy};
use crate::keys::{KeyState, Material};
use crate::vaults::RETENTION_DAYS;
use crate::{KeyVault, SecretState};

/// One version of a certificate.
#[derive(Debug, Clone)]
pub(crate) struct CertificateVersion {
    pub(super) version: String,
    pub(super) material: Material,
    /// The certificate and then its chain, each as DER, or nothing while it isn't issued.
    pub(super) certificates: Vec<Vec<u8>>,
    pub(super) enabled: bool,
    pub(super) not_before: i64,
    pub(super) expires: i64,
    pub(super) created: i64,
    pub(super) updated: i64,
    pub(super) tags: BTreeMap<String, String>,
    /// Whether the secret holds the private key, from the policy the version was made with.
    pub(super) exportable: bool,
    pub(super) content_type: ContentType,
    /// What the version's key may do.
    pub(super) operations: Vec<String>,
}

impl CertificateVersion {
    pub(super) fn leaf(&self) -> Option<&[u8]> {
        self.certificates.first().map(Vec::as_slice)
    }

    pub(super) fn issued(&self) -> bool {
        self.leaf().is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Status {
    InProgress,
    Completed,
    Cancelled,
}

impl Status {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::InProgress => "inProgress",
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
        }
    }
}

/// The operation that issues a certificate's newest version.
#[derive(Debug, Clone)]
pub(super) struct Operation {
    pub(super) request_id: String,
    pub(super) issuer: String,
    /// The certificate request, as DER.
    pub(super) csr: Vec<u8>,
    /// The version the operation issues.
    pub(super) version: String,
    pub(super) status: Status,
    pub(super) cancellation_requested: bool,
    pub(super) preserve_order: Option<bool>,
    /// The certificate that the vault issues itself, as DER.
    pub(super) issued: Option<Vec<u8>>,
}

/// A certificate and its versions, oldest first. It always has a version.
#[derive(Debug, Clone)]
pub(crate) struct Certificate {
    pub(super) name: String,
    first: CertificateVersion,
    rest: Vec<CertificateVersion>,
    pub(super) policy: Policy,
    pub(super) pending: Option<Operation>,
}

impl Certificate {
    pub(super) fn new(name: &str, version: CertificateVersion, policy: Policy) -> Self {
        Self {
            name: name.to_owned(),
            first: version,
            rest: Vec::new(),
            policy,
            pending: None,
        }
    }

    pub(super) fn add(&mut self, version: CertificateVersion) {
        self.rest.push(version);
    }

    /// Every version, oldest first.
    pub(super) fn versions(&self) -> impl DoubleEndedIterator<Item = &CertificateVersion> {
        std::iter::once(&self.first).chain(&self.rest)
    }

    fn versions_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut CertificateVersion> {
        std::iter::once(&mut self.first).chain(&mut self.rest)
    }

    /// The newest issued version.
    pub(super) fn issued(&self) -> Option<&CertificateVersion> {
        self.versions().rev().find(|item| item.issued())
    }

    /// The newest issued version, or the newest one before any is issued.
    pub(super) fn latest(&self) -> &CertificateVersion {
        self.issued()
            .unwrap_or_else(|| self.rest.last().unwrap_or(&self.first))
    }

    /// The version `version`, or the latest one without a version or with the empty one that a
    /// client sends.
    pub(super) fn find(&self, version: Option<&str>) -> Option<&CertificateVersion> {
        match version.filter(|version| !version.is_empty()) {
            Some(version) => self
                .versions()
                .find(|item| item.version.eq_ignore_ascii_case(version)),
            None => Some(self.latest()),
        }
    }

    /// As [`Self::find`], to change the version.
    pub(super) fn find_mut(&mut self, version: Option<&str>) -> Option<&mut CertificateVersion> {
        let version = self.find(version)?.version.clone();
        self.versions_mut().find(|item| item.version == version)
    }

    pub(super) fn in_progress(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|operation| operation.status == Status::InProgress)
    }

    /// Ends an operation that was asked to cancel, or whose certificate the vault issues itself.
    /// Returns whether it ended one.
    fn settle(&mut self) -> bool {
        let Some(operation) = self
            .pending
            .as_mut()
            .filter(|operation| operation.status == Status::InProgress)
        else {
            return false;
        };
        if operation.cancellation_requested {
            operation.status = Status::Cancelled;
            return true;
        }
        let Some(issued) = operation.issued.take() else {
            return false;
        };
        operation.status = Status::Completed;
        let version = operation.version.clone();
        if let Some(item) = self.find_mut(Some(&version)) {
            item.certificates = vec![issued];
        }
        true
    }
}

/// What the vault holds under a certificate's name.
#[derive(Debug, Clone)]
pub(crate) enum CertificateState {
    Live(Certificate),
    /// A deleted certificate, which the vault can recover or purge.
    Deleted {
        certificate: Certificate,
        deleted_date: i64,
        scheduled_purge_date: i64,
    },
}

/// Why a name can't take a new certificate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Occupied {
    /// Its certificate is deleted but recoverable.
    Deleted,
    /// A key or a secret has it.
    Taken,
}

/// The live certificate `name` and the store's version of it after its operation settled, or
/// nothing when the name is free.
pub(super) fn reserve(
    vault: &KeyVault,
    name: &str,
) -> Result<Option<(Certificate, Precondition)>, Occupied> {
    let stored = KeyVault::stored(name);
    match vault.certificates.get(&stored) {
        Some(entry) => match &*entry.value {
            CertificateState::Live(certificate) => {
                let mut certificate = certificate.clone();
                certificate.settle();
                Ok(Some((certificate, Precondition::Matches(entry.version))))
            }
            CertificateState::Deleted { .. } => Err(Occupied::Deleted),
        },
        None if vault.keys.get(&stored).is_some() || vault.secrets.get(&stored).is_some() => {
            Err(Occupied::Taken)
        }
        None => Ok(None),
    }
}

/// Stores `certificate` unless another request changed its name since `reserve`, whose
/// precondition is `reserved`. A new certificate takes its name among the keys and the secrets
/// first.
pub(super) fn store(
    vault: &KeyVault,
    certificate: &Certificate,
    reserved: Option<Precondition>,
) -> bool {
    let stored = KeyVault::stored(&certificate.name);
    if reserved.is_none() {
        if vault
            .keys
            .put(&stored, KeyState::Certificate, Precondition::Absent)
            .is_err()
        {
            return false;
        }
        if vault
            .secrets
            .put(&stored, SecretState::Certificate, Precondition::Absent)
            .is_err()
        {
            release_key(vault, &stored);
            return false;
        }
    }
    vault
        .certificates
        .put(
            &stored,
            CertificateState::Live(certificate.clone()),
            reserved.unwrap_or(Precondition::Absent),
        )
        .is_ok()
}

/// Gives the name `stored` back to the keys.
fn release_key(vault: &KeyVault, stored: &str) {
    if let Some(entry) = vault.keys.get(stored)
        && matches!(&*entry.value, KeyState::Certificate)
    {
        // Only the request that holds the marker removes it, so the version still matches.
        let _ = vault
            .keys
            .delete(stored, Precondition::Matches(entry.version));
    }
}

/// Gives the name `stored` back to the secrets.
fn release_secret(vault: &KeyVault, stored: &str) {
    if let Some(entry) = vault.secrets.get(stored)
        && matches!(&*entry.value, SecretState::Certificate)
    {
        let _ = vault
            .secrets
            .delete(stored, Precondition::Matches(entry.version));
    }
}

/// What the vault holds under `name`, after its operation settled.
pub(super) fn settled(vault: &KeyVault, name: &str) -> Option<CertificateState> {
    let stored = KeyVault::stored(name);
    loop {
        let entry = vault.certificates.get(&stored)?;
        let mut state = (*entry.value).clone();
        let changed = match &mut state {
            CertificateState::Live(certificate) => certificate.settle(),
            CertificateState::Deleted { .. } => false,
        };
        if !changed
            || vault
                .certificates
                .put(&stored, state.clone(), Precondition::Matches(entry.version))
                .is_ok()
        {
            return Some(state);
        }
    }
}

/// Every certificate the vault holds, live and deleted, by name.
pub(super) fn all(vault: &KeyVault) -> impl Iterator<Item = CertificateState> {
    let names: Vec<String> = vault
        .certificates
        .snapshot()
        .iter()
        .map(|(name, _)| name.to_owned())
        .collect();
    names.into_iter().filter_map(|name| settled(vault, &name))
}

/// Applies `change` to the live certificate `name`, which settles first when `settle` says so, and
/// returns the changed certificate and what `change` returned. Returns nothing when the vault holds
/// no live certificate of that name.
pub(super) fn change<T, E>(
    vault: &KeyVault,
    name: &str,
    settle: bool,
    mut change: impl FnMut(&mut Certificate) -> Result<T, E>,
) -> Option<Result<(Certificate, T), E>> {
    let stored = KeyVault::stored(name);
    loop {
        let entry = vault.certificates.get(&stored)?;
        let CertificateState::Live(certificate) = &*entry.value else {
            return None;
        };
        let mut certificate = certificate.clone();
        if settle {
            certificate.settle();
        }
        let changed = match change(&mut certificate) {
            Ok(changed) => changed,
            Err(refused) => return Some(Err(refused)),
        };
        if vault
            .certificates
            .put(
                &stored,
                CertificateState::Live(certificate.clone()),
                Precondition::Matches(entry.version),
            )
            .is_ok()
        {
            return Some(Ok((certificate, changed)));
        }
    }
}

/// Deletes the live certificate `name`, which the vault can then recover until the returned
/// scheduled purge date, the last of the two dates.
pub(super) fn delete(vault: &KeyVault, name: &str) -> Option<(Certificate, i64, i64)> {
    let stored = KeyVault::stored(name);
    loop {
        let entry = vault.certificates.get(&stored)?;
        let CertificateState::Live(certificate) = &*entry.value else {
            return None;
        };
        let mut certificate = certificate.clone();
        certificate.settle();
        let deleted_date = vault.now();
        let scheduled_purge_date = deleted_date.saturating_add_unsigned(RETENTION_DAYS * 86_400);
        let state = CertificateState::Deleted {
            certificate: certificate.clone(),
            deleted_date,
            scheduled_purge_date,
        };
        if vault
            .certificates
            .put(&stored, state, Precondition::Matches(entry.version))
            .is_ok()
        {
            return Some((certificate, deleted_date, scheduled_purge_date));
        }
    }
}

/// Brings back the deleted certificate `name`.
pub(super) fn recover(vault: &KeyVault, name: &str) -> Option<Certificate> {
    let stored = KeyVault::stored(name);
    loop {
        let entry = vault.certificates.get(&stored)?;
        let CertificateState::Deleted { certificate, .. } = &*entry.value else {
            return None;
        };
        if vault
            .certificates
            .put(
                &stored,
                CertificateState::Live(certificate.clone()),
                Precondition::Matches(entry.version),
            )
            .is_ok()
        {
            return Some(certificate.clone());
        }
    }
}

/// Removes the deleted certificate `name` and then gives its name back to the keys and the
/// secrets. Returns whether the vault held it.
pub(super) fn purge(vault: &KeyVault, name: &str) -> bool {
    let stored = KeyVault::stored(name);
    loop {
        let Some(entry) = vault.certificates.get(&stored) else {
            return false;
        };
        if !matches!(&*entry.value, CertificateState::Deleted { .. }) {
            return false;
        }
        if vault
            .certificates
            .delete(&stored, Precondition::Matches(entry.version))
            .is_ok()
        {
            release_secret(vault, &stored);
            release_key(vault, &stored);
            return true;
        }
    }
}
