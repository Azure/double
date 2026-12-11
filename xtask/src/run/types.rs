use std::num::NonZeroU16;

use super::Result;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Runtime {
    Podman,
}

impl Runtime {
    pub fn parse(name: &str) -> Result<Self> {
        match name {
            "podman" => Ok(Self::Podman),
            _ => Err(format!("unsupported runtime {name}: expected --runtime podman").into()),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Podman => "podman",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Container,
    Directory,
    Image,
    Network,
    Volume,
}

impl Kind {
    pub fn parse(name: &str) -> Result<Self> {
        match name {
            "container" => Ok(Self::Container),
            "directory" => Ok(Self::Directory),
            "image" => Ok(Self::Image),
            "network" => Ok(Self::Network),
            "volume" => Ok(Self::Volume),
            _ => Err("unknown resource kind".into()),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Container => "container",
            Self::Directory => "directory",
            Self::Image => "image",
            Self::Network => "network",
            Self::Volume => "volume",
        }
    }
}

/// A resource is pending from the moment it is recorded until the run has
/// created it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    Pending,
    Created,
}

impl State {
    pub fn parse(name: &str) -> Result<Self> {
        match name {
            "pending" => Ok(Self::Pending),
            "created" => Ok(Self::Created),
            _ => Err("unknown resource state".into()),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Created => "created",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Port {
    pub container: NonZeroU16,
    pub host: NonZeroU16,
}
