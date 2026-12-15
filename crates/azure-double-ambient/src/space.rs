//! Space: the location, Azure region, and network address of an environment and its callers.

use std::net::IpAddr;

/// The name of a location that an environment reports, such as a city.
///
/// Azure Double doesn't interpret or validate the name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Location(String);

impl Location {
    /// Creates a location with `name`.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    /// Returns the location's name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The name of an Azure region that an environment reports, such as `westus2`.
///
/// Azure Double doesn't interpret or validate the name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Region(String);

impl Region {
    /// Creates a region with `name`.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    /// Returns the region's name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One environment's location, Azure region, and caller network address.
///
/// The location follows the host's location and the network address follows the caller's
/// connection, until a test overrides them for this environment. The region is the environment's
/// own value. Each read takes the host or connection value as an argument, so `Space` reads
/// nothing from the host and makes no external lookup.
///
/// ```
/// use std::net::{IpAddr, Ipv4Addr};
///
/// use azure_double_ambient::{Location, Space};
///
/// let host = Location::new("Seattle");
/// let mut space = Space::default();
/// assert_eq!(space.location(Some(&host)), Some(&host));
///
/// let tokyo = Location::new("Tokyo");
/// space.set_location(tokyo.clone());
/// assert_eq!(space.location(Some(&host)), Some(&tokyo));
///
/// let connection = IpAddr::V4(Ipv4Addr::LOCALHOST);
/// assert_eq!(space.network_address(connection, None), connection);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Space {
    location: Option<Location>,
    region: Option<Region>,
    network_address: Option<IpAddr>,
}

impl Space {
    /// Returns the environment's location override, or else `host`, the host's location.
    ///
    /// Returns `None` when the environment has no override and the host has no location.
    #[must_use]
    pub fn location<'a>(&'a self, host: Option<&'a Location>) -> Option<&'a Location> {
        self.location.as_ref().or(host)
    }

    /// Overrides the location for this environment.
    pub fn set_location(&mut self, location: Location) {
        self.location = Some(location);
    }

    /// Follows the host's location again.
    pub fn use_system_location(&mut self) {
        self.location = None;
    }

    /// Returns the environment's region, or `None` before a test sets one.
    #[must_use]
    pub fn region(&self) -> Option<&Region> {
        self.region.as_ref()
    }

    /// Sets the environment's region.
    pub fn set_region(&mut self, region: Region) {
        self.region = Some(region);
    }

    /// Returns the caller's network address for one request, such as the address a token
    /// reports in its `ipaddr` claim.
    ///
    /// A `request` setting applies to this request only and wins over the environment's
    /// override. Without either, the address is `connection`, the source address of the caller's
    /// connection.
    #[must_use]
    pub fn network_address(&self, connection: IpAddr, request: Option<IpAddr>) -> IpAddr {
        request.or(self.network_address).unwrap_or(connection)
    }

    /// Overrides the caller's network address for this environment.
    pub fn set_network_address(&mut self, address: IpAddr) {
        self.network_address = Some(address);
    }

    /// Uses the source address of each caller's connection again.
    pub fn use_connection_address(&mut self) {
        self.network_address = None;
    }
}
