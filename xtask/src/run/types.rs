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
    Directory,
}

impl Kind {
    pub fn parse(name: &str) -> Result<Self> {
        match name {
            "directory" => Ok(Self::Directory),
            _ => Err("unknown resource kind".into()),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Directory => "directory",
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
