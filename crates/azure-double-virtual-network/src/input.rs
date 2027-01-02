//! Reads the bodies of the requests that write a network or a subnet, and refuses by name what the
//! service can't honor.

use std::ops::RangeInclusive;

use azure_double_provider::Response;
use azure_double_provider::namespaces::{invalid_content, not_implemented};
use azure_double_provider::serde_json::{self, Map, Value};

use crate::networks::Subnet;
use crate::prefixes::Range;

const PUT_NETWORK: &str = "VirtualNetworks_CreateOrUpdate";
const PUT_SUBNET: &str = "Subnets_CreateOrUpdate";
const UPDATE_TAGS: &str = "VirtualNetworks_UpdateTags";

/// The fields of a resource that a client sends back after it read them.
const RESOURCE: [&str; 5] = ["name", "properties", "id", "type", "etag"];

/// What a create or update of a network asks for.
#[derive(Debug)]
pub(crate) struct NetworkInput {
    /// The region in the form Azure returns: `West US` is `westus`.
    pub(crate) location: String,
    pub(crate) tags: Option<Map<String, Value>>,
    pub(crate) space: Vec<Range>,
    /// The subnets the network has afterward, or `None` when the body leaves `subnets` out, which
    /// keeps an existing network's subnets. `null` and an empty list both ask for no subnets
    /// (<https://techcommunity.microsoft.com/blog/azurenetworkingblog/azure-virtual-network-now-supports-updates-without-subnet-property/4067952>).
    pub(crate) subnets: Option<Vec<Subnet>>,
}

/// Reads a `VirtualNetworks_CreateOrUpdate` body for the network that the path names `name`.
pub(crate) fn network(name: &str, body: &[u8]) -> Result<NetworkInput, Response> {
    named(PUT_NETWORK, "virtual network", name, 2..=64)?;
    let body = object(body)?;
    same_name(PUT_NETWORK, name, &body)?;
    honored(
        PUT_NETWORK,
        &body,
        &[&RESOURCE[..], &["location", "tags"]].concat(),
        "",
    )?;
    let location = region(text(&body, "location")?.unwrap_or_default())?;
    let properties = member(&body, "properties")?;
    honored(
        PUT_NETWORK,
        &properties,
        &[
            "addressSpace",
            "subnets",
            "provisioningState",
            "resourceGuid",
        ],
        "properties.",
    )?;
    Ok(NetworkInput {
        location,
        tags: tags(&body)?,
        space: space(&member(&properties, "addressSpace")?)?,
        subnets: properties.get("subnets").map(subnets).transpose()?,
    })
}

/// Reads a `Subnets_CreateOrUpdate` body for the subnet that the path names `name`.
pub(crate) fn subnet(name: &str, body: &[u8]) -> Result<Subnet, Response> {
    subnet_named(PUT_SUBNET, name)?;
    let body = object(body)?;
    same_name(PUT_SUBNET, name, &body)?;
    Ok(Subnet {
        name: name.to_owned(),
        range: range(PUT_SUBNET, &body, "")?,
    })
}

/// Reads the tags of a `VirtualNetworks_UpdateTags` body.
pub(crate) fn updated_tags(body: &[u8]) -> Result<Map<String, Value>, Response> {
    let body = object(body)?;
    honored(UPDATE_TAGS, &body, &["tags"], "")?;
    tags(&body)?.ok_or_else(|| unsupported(UPDATE_TAGS, "without tags"))
}

/// The region `location` in the form Azure returns: `West US` is `westus`.
fn region(location: &str) -> Result<String, Response> {
    let region = location
        .split_whitespace()
        .collect::<String>()
        .to_ascii_lowercase();
    if region.is_empty() {
        Err(unsupported(PUT_NETWORK, "without a location"))
    } else if region.chars().all(|c| c.is_ascii_alphanumeric()) {
        Ok(region)
    } else {
        Err(unsupported(
            PUT_NETWORK,
            &format!("with the location '{location}', which isn't a region name"),
        ))
    }
}

/// Refuses a `body` that names another resource than `name`, the one in the path.
fn same_name(operation: &str, name: &str, body: &Map<String, Value>) -> Result<(), Response> {
    match text(body, "name")? {
        Some(other) if !other.eq_ignore_ascii_case(name) => Err(unsupported(
            operation,
            &format!("with the name '{other}' in the body of a request for '{name}'"),
        )),
        _ => Ok(()),
    }
}

fn subnet_named(operation: &str, name: &str) -> Result<(), Response> {
    named(operation, "subnet", name, 1..=80)
}

/// Refuses a `name` that Azure doesn't allow for a `kind` of resource, whose length is in `length`
/// (<https://learn.microsoft.com/azure/azure-resource-manager/management/resource-name-rules#microsoftnetwork>).
fn named(
    operation: &str,
    kind: &str,
    name: &str,
    length: RangeInclusive<usize>,
) -> Result<(), Response> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
    if length.contains(&name.len())
        && name.chars().all(allowed)
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
    {
        return Ok(());
    }
    Err(unsupported(
        operation,
        &format!(
            "with a {kind} named '{name}'; Azure's names have {} to {} letters, digits, '_', '.' and '-', start with a letter or digit, and end with a letter, digit or '_'",
            length.start(),
            length.end()
        ),
    ))
}

/// A network's address space: one or more ranges that don't overlap each other or a range Azure
/// keeps for itself
/// (<https://learn.microsoft.com/azure/virtual-network/manage-virtual-network#add-or-remove-an-address-range>).
fn space(space: &Map<String, Value>) -> Result<Vec<Range>, Response> {
    honored(
        PUT_NETWORK,
        space,
        &["addressPrefixes"],
        "properties.addressSpace.",
    )?;
    let mut ranges: Vec<Range> = Vec::new();
    for prefix in strings(space, "addressPrefixes")? {
        let range = parse(PUT_NETWORK, prefix)?;
        if range.prefix.is_reserved() {
            return Err(unsupported(
                PUT_NETWORK,
                &format!(
                    "with the address prefix '{prefix}', which includes addresses Azure reserves"
                ),
            ));
        }
        if let Some(other) = ranges
            .iter()
            .find(|other| other.prefix.overlaps(range.prefix))
        {
            return Err(unsupported(
                PUT_NETWORK,
                &format!(
                    "with the address prefixes '{}' and '{prefix}', which overlap",
                    other.text
                ),
            ));
        }
        ranges.push(range);
    }
    if ranges.is_empty() {
        return Err(unsupported(
            PUT_NETWORK,
            "without properties.addressSpace.addressPrefixes",
        ));
    }
    Ok(ranges)
}

/// The subnets in the body of a network.
fn subnets(listed: &Value) -> Result<Vec<Subnet>, Response> {
    let entries = match listed {
        Value::Null => return Ok(Vec::new()),
        Value::Array(entries) => entries,
        _ => return Err(invalid_content("The subnets must be an array.")),
    };
    let mut subnets: Vec<Subnet> = Vec::new();
    for entry in entries {
        let Value::Object(entry) = entry else {
            return Err(invalid_content("Each subnet must be an object."));
        };
        let Some(name) = text(entry, "name")? else {
            return Err(unsupported(PUT_NETWORK, "with a subnet without a name"));
        };
        subnet_named(PUT_NETWORK, name)?;
        if subnets.iter().any(|other| other.is_named(name)) {
            return Err(unsupported(
                PUT_NETWORK,
                &format!("with two subnets named '{name}'"),
            ));
        }
        subnets.push(Subnet {
            name: name.to_owned(),
            range: range(PUT_NETWORK, entry, "properties.subnets[].")?,
        });
    }
    Ok(subnets)
}

/// The address range of `subnet`, a subnet's JSON object, whose fields `path` names in a refusal.
/// A client may send the one range as `addressPrefix`, in `addressPrefixes`, or as both.
fn range(operation: &str, subnet: &Map<String, Value>, path: &str) -> Result<Range, Response> {
    honored(operation, subnet, &RESOURCE, path)?;
    let properties = member(subnet, "properties")?;
    let path = format!("{path}properties.");
    honored(
        operation,
        &properties,
        &["addressPrefix", "addressPrefixes", "provisioningState"],
        &path,
    )?;
    let single = text(&properties, "addressPrefix")?;
    let prefix = match (single, strings(&properties, "addressPrefixes")?.as_slice()) {
        (None, [prefix]) => *prefix,
        (Some(prefix), []) => prefix,
        (Some(prefix), [listed]) if prefix == *listed => prefix,
        (None, []) => {
            return Err(unsupported(
                operation,
                &format!("without {path}addressPrefix"),
            ));
        }
        _ => {
            return Err(unsupported(
                operation,
                &format!("with more than one range in {path}addressPrefixes"),
            ));
        }
    };
    let range = parse(operation, prefix)?;
    if range.prefix.fits_a_subnet() {
        Ok(range)
    } else {
        Err(unsupported(
            operation,
            &format!(
                "with a subnet at {prefix}; Azure's IPv4 subnets are /2 to /29, and its IPv6 subnets are /64"
            ),
        ))
    }
}

fn parse(operation: &str, prefix: &str) -> Result<Range, Response> {
    Range::parse(prefix).ok_or_else(|| {
        unsupported(
            operation,
            &format!(
                "with the address prefix '{prefix}', which isn't an IPv4 or IPv6 prefix in CIDR notation with no bit set after its length"
            ),
        )
    })
}

/// Refuses the first field of `object` that isn't in `names` and asks for something, named after
/// `path`.
fn honored(
    operation: &str,
    object: &Map<String, Value>,
    names: &[&str],
    path: &str,
) -> Result<(), Response> {
    object
        .iter()
        .find(|(name, value)| !names.contains(&name.as_str()) && !is_default(name, value))
        .map_or(Ok(()), |(name, _)| {
            Err(unsupported(operation, &format!("with {path}{name}")))
        })
}

/// Whether `value` asks for nothing beyond what every network and subnet here has: a value with
/// nothing in it, or the specification's default, which Azure's clients send.
fn is_default(name: &str, value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.iter().all(|(name, value)| is_default(name, value)),
        Value::Bool(on) => !on && matches!(name, "enableDdosProtection" | "enableVmProtection"),
        Value::String(text) => match name {
            "privateEndpointNetworkPolicies" | "privateEndpointVNetPolicies" => text == "Disabled",
            "privateLinkServiceNetworkPolicies" => text == "Enabled",
            _ => false,
        },
        Value::Number(_) => false,
    }
}

/// The request body as a JSON object.
fn object(body: &[u8]) -> Result<Map<String, Value>, Response> {
    match serde_json::from_slice(body) {
        Ok(Value::Object(body)) => Ok(body),
        _ => Err(invalid_content("The request body must be a JSON object.")),
    }
}

/// The object `name` of `parent`, empty when it's missing or `null`.
fn member(parent: &Map<String, Value>, name: &str) -> Result<Map<String, Value>, Response> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(member)) => Ok(member.clone()),
        Some(_) => Err(invalid_content(&format!("The {name} must be an object."))),
    }
}

/// The strings in the array `name` of `parent`, none when it's missing or `null`.
fn strings<'a>(parent: &'a Map<String, Value>, name: &str) -> Result<Vec<&'a str>, Response> {
    let refused = || invalid_content(&format!("The {name} must be an array of strings."));
    match parent.get(name) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().ok_or_else(refused))
            .collect(),
        Some(_) => Err(refused()),
    }
}

/// The string `name` of `parent`, `None` when it's missing, `null` or empty.
fn text<'a>(parent: &'a Map<String, Value>, name: &str) -> Result<Option<&'a str>, Response> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.as_str()).filter(|text| !text.is_empty())),
        Some(_) => Err(invalid_content(&format!("The {name} must be a string."))),
    }
}

/// The tags of a request: an object with a string for each name. `null` means no tags.
fn tags(body: &Map<String, Value>) -> Result<Option<Map<String, Value>>, Response> {
    match body.get("tags") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(tags)) if tags.values().all(Value::is_string) => Ok(Some(tags.clone())),
        Some(_) => Err(invalid_content(
            "The tags must be an object of string values.",
        )),
    }
}

/// The `501` for a request that Azure Double doesn't implement: `operation`, in the case that
/// `case` describes.
pub(crate) fn unsupported(operation: &str, case: &str) -> Response {
    not_implemented(&format!(
        "Azure Double doesn't implement {operation} {case}."
    ))
}

#[cfg(test)]
mod tests {
    use super::{network, subnet, updated_tags};
    use azure_double_provider::http::StatusCode;
    use azure_double_provider::serde_json::{Value, json};

    /// The status and message of the refusal of a network with `properties`.
    fn refusal(properties: &Value) -> (StatusCode, String) {
        let body = json!({"location": "westus", "properties": properties}).to_string();
        let refused = network("vnet-1", body.as_bytes()).expect_err("a refusal");
        (
            refused.status(),
            String::from_utf8_lossy(refused.body()).into_owned(),
        )
    }

    fn with_subnet(subnet: &Value) -> Value {
        json!({"addressSpace": {"addressPrefixes": ["10.0.0.0/16"]},
            "subnets": [{"name": "a", "properties": subnet}]})
    }

    #[test]
    fn a_create_reads_the_region_the_address_space_and_the_subnets() {
        let body = json!({"location": "West US", "tags": {"env": "test"}, "properties": {
            "addressSpace": {"addressPrefixes": ["10.0.0.0/16", "fd00::/48"]},
            "subnets": [
                {"name": "a", "properties": {"addressPrefix": "10.0.0.0/24"}},
                {"name": "b", "properties": {"addressPrefixes": ["fd00::/64"]}}]}});
        let input = network("vnet-1", body.to_string().as_bytes()).expect("a create body");
        assert_eq!(input.location, "westus");
        let space: Vec<&str> = input.space.iter().map(|range| &*range.text).collect();
        assert_eq!(space, ["10.0.0.0/16", "fd00::/48"]);
        let subnets = input.subnets.expect("subnets");
        let subnets: Vec<(&str, &str)> = subnets
            .iter()
            .map(|subnet| (&*subnet.name, &*subnet.range.text))
            .collect();
        assert_eq!(subnets, [("a", "10.0.0.0/24"), ("b", "fd00::/64")]);
    }

    #[test]
    fn a_range_azure_does_not_allow_is_not_implemented() {
        for (prefixes, named) in [
            (json!([]), "addressPrefixes"),
            (json!(["10.0.0.1/16"]), "10.0.0.1/16"),
            (json!(["224.0.0.0/8"]), "reserves"),
            (json!(["127.0.0.0/8"]), "reserves"),
            (json!(["169.254.1.0/24"]), "reserves"),
            (json!(["168.63.0.0/16"]), "reserves"),
            (json!(["255.255.255.255/32"]), "reserves"),
            (json!(["10.0.0.0/8", "10.1.0.0/16"]), "overlap"),
        ] {
            let (status, body) = refusal(&json!({"addressSpace": {"addressPrefixes": prefixes}}));
            assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{body}");
            assert!(body.contains(named), "{body}");
        }
        for prefix in ["10.0.0.0/30", "fd00::/63", "fd00::/65", "10.0.0.0/1"] {
            let (status, body) = refusal(&with_subnet(&json!({"addressPrefix": prefix})));
            assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{body}");
            assert!(body.contains(prefix), "{body}");
        }
    }

    #[test]
    fn a_setting_the_service_does_not_honor_is_named() {
        for (setting, value) in [
            ("defaultOutboundAccess", json!(false)),
            ("defaultOutboundAccess", json!(true)),
            ("privateEndpointNetworkPolicies", json!("Enabled")),
            ("privateLinkServiceNetworkPolicies", json!("Disabled")),
            ("networkSecurityGroup", json!({"id": "/nsg"})),
            ("delegations", json!([{"name": "d"}])),
        ] {
            let mut subnet = json!({"addressPrefix": "10.0.0.0/24"});
            subnet[setting] = value;
            let (status, body) = refusal(&with_subnet(&subnet));
            assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{body}");
            assert!(
                body.contains(&format!("properties.subnets[].properties.{setting}")),
                "{body}"
            );
        }
        for (setting, value) in [
            ("dhcpOptions", json!({"dnsServers": ["10.0.0.4"]})),
            ("enableDdosProtection", json!(true)),
            ("flowTimeoutInMinutes", json!(10)),
        ] {
            let mut properties = json!({"addressSpace": {"addressPrefixes": ["10.0.0.0/16"]}});
            properties[setting] = value;
            let (status, body) = refusal(&properties);
            assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{body}");
            assert!(body.contains(&format!("properties.{setting}")), "{body}");
        }
    }

    #[test]
    fn a_body_of_the_wrong_shape_is_a_bad_request() {
        for properties in [
            json!(7),
            json!({"addressSpace": "10.0.0.0/16"}),
            json!({"addressSpace": {"addressPrefixes": ["10.0.0.0/16", 7]}}),
            json!({"addressSpace": {"addressPrefixes": ["10.0.0.0/16"]}, "subnets": {}}),
            json!({"addressSpace": {"addressPrefixes": ["10.0.0.0/16"]}, "subnets": [7]}),
            with_subnet(&json!("10.0.0.0/24")),
            with_subnet(&json!({"addressPrefix": 7})),
            with_subnet(&json!({"addressPrefix": 7, "addressPrefixes": ["10.0.0.0/24"]})),
            json!({"addressSpace": {"addressPrefixes": ["10.0.0.0/16"]},
                "subnets": [{"name": 7, "properties": {"addressPrefix": "10.0.0.0/24"}}]}),
        ] {
            let (status, body) = refusal(&properties);
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        }
        for body in [&b""[..], b"not json", b"[]"] {
            for refused in [
                network("vnet-1", body).map(|_| ()),
                subnet("a", body).map(|_| ()),
                updated_tags(body).map(|_| ()),
            ] {
                let refused = refused.expect_err("a refusal");
                assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
            }
        }
        for refused in [
            updated_tags(br#"{"tags": {"env": 7}}"#).map(|_| ()),
            network("vnet-1", br#"{"location": 7}"#).map(|_| ()),
            network("vnet-1", br#"{"name": 7}"#).map(|_| ()),
            subnet("a", br#"{"name": 7}"#).map(|_| ()),
        ] {
            let refused = refused.expect_err("a refusal");
            assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
        }
    }

    #[test]
    fn a_region_is_letters_and_digits_once_its_spaces_are_gone() {
        for (location, named) in [
            (json!(""), "without a location"),
            (json!("  "), "without a location"),
            (Value::Null, "without a location"),
            (json!("west/us?x=1"), "west/us?x=1"),
            (json!("west\nus-é"), "isn't a region name"),
        ] {
            let body = json!({"location": location, "properties": {
                "addressSpace": {"addressPrefixes": ["10.0.0.0/16"]}}});
            let refused = network("vnet-1", body.to_string().as_bytes()).expect_err("a refusal");
            let message = String::from_utf8_lossy(refused.body());
            assert_eq!(refused.status(), StatusCode::NOT_IMPLEMENTED, "{message}");
            assert!(message.contains(named), "{message}");
        }
    }

    #[test]
    fn a_name_azure_does_not_allow_is_not_implemented() {
        let space = json!({"addressSpace": {"addressPrefixes": ["10.0.0.0/16"]}});
        let create = json!({"location": "westus", "properties": space}).to_string();
        let range = json!({"properties": {"addressPrefix": "10.0.0.0/24"}}).to_string();
        for name in ["v1", "1a", "a.b-c_", &"a".repeat(64)] {
            assert!(network(name, create.as_bytes()).is_ok(), "{name}");
            assert!(subnet(name, range.as_bytes()).is_ok(), "{name}");
        }
        for name in ["a", &"a".repeat(80)] {
            assert!(network(name, create.as_bytes()).is_err(), "{name}");
            assert!(subnet(name, range.as_bytes()).is_ok(), "{name}");
        }
        for name in ["", "a/b", "_a", "a-", "a.", "a b", "é1", &"a".repeat(81)] {
            for refused in [
                network(name, create.as_bytes()).map(|_| ()),
                subnet(name, range.as_bytes()).map(|_| ()),
            ] {
                let refused = refused.expect_err("a refusal");
                assert_eq!(refused.status(), StatusCode::NOT_IMPLEMENTED, "{name}");
            }
        }
        let (status, body) = refusal(&json!({"addressSpace": space["addressSpace"],
            "subnets": [{"name": "a/b", "properties": {"addressPrefix": "10.0.0.0/24"}}]}));
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{body}");
        assert!(body.contains("a/b"), "{body}");
    }

    #[test]
    fn a_body_that_names_another_resource_is_not_implemented() {
        let body = |name: &str| {
            json!({"name": name, "properties": {"addressPrefix": "10.0.0.0/24"}}).to_string()
        };
        let input = subnet("subnet-a", body("Subnet-A").as_bytes()).expect("the same name");
        assert_eq!(input.name, "subnet-a");
        let refused = subnet("subnet-a", body("subnet-b").as_bytes()).expect_err("a refusal");
        assert_eq!(refused.status(), StatusCode::NOT_IMPLEMENTED);
        let create = |name: &str| {
            json!({"name": name, "location": "westus", "properties": {
                "addressSpace": {"addressPrefixes": ["10.0.0.0/16"]}}})
            .to_string()
        };
        network("vnet-1", create("VNet-1").as_bytes()).expect("the same name");
        let refused = network("vnet-1", create("vnet-2").as_bytes()).expect_err("a refusal");
        assert_eq!(refused.status(), StatusCode::NOT_IMPLEMENTED);
    }

    #[test]
    fn a_request_without_a_required_value_is_not_implemented() {
        let space = json!({"addressSpace": {"addressPrefixes": ["10.0.0.0/16"]}});
        for refused in [
            network(
                "vnet-1",
                json!({"properties": space}).to_string().as_bytes(),
            )
            .map(|_| ()),
            subnet("a", br#"{"properties": {}}"#).map(|_| ()),
            updated_tags(b"{}").map(|_| ()),
            updated_tags(br#"{"tags": null}"#).map(|_| ()),
        ] {
            let refused = refused.expect_err("a refusal");
            assert_eq!(refused.status(), StatusCode::NOT_IMPLEMENTED);
        }
        for subnets in [
            json!([{"properties": {"addressPrefix": "10.0.0.0/24"}}]),
            json!([{"name": "a", "properties": {"addressPrefix": "10.0.0.0/24"}},
                {"name": "A", "properties": {"addressPrefix": "10.0.1.0/24"}}]),
        ] {
            let mut properties = space.clone();
            properties["subnets"] = subnets;
            let (status, body) = refusal(&properties);
            assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{body}");
        }
    }
}
