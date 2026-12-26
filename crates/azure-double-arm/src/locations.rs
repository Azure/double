//! The regions that `GET /subscriptions/{subscriptionId}/locations` lists, and the order in which a
//! subscription numbers a region's availability zones.
//!
//! Every subscription gets the same regions, from `public-locations.json`, which records what Azure
//! answered. Only the subscription ID in the paths and the zone order depend on the subscription.

use azure_double_guid::Guid;
use serde_json::{Value, json};

/// The recorded regions. Each entry is a `Location` of the 2022-12-01 model without `id`, with
/// region names in `pairedRegion`, and with `physicalZones` when the region has zones.
const RECORDED: &str = include_str!("public-locations.json");

/// The orders in which logical zones 1, 2 and 3 can name a region's first three physical zones.
const ZONE_ORDERS: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

/// The regions every subscription lists.
#[derive(Debug)]
pub(crate) struct Locations(Vec<Value>);

impl Locations {
    /// Reads the recorded regions.
    pub(crate) fn recorded() -> Self {
        let mut document: Value =
            serde_json::from_str(RECORDED).expect("the recorded regions are JSON");
        let Value::Array(regions) = document["locations"].take() else {
            unreachable!("the recorded regions are an array");
        };
        Self(regions)
    }

    /// The `LocationListResult` of `subscription`: every region in one page with no `nextLink`.
    ///
    /// A region with availability zones has `availabilityZoneMappings`, in the zone order of the
    /// subscription, and a region without them leaves the property out.
    pub(crate) fn list(&self, subscription: &str) -> Value {
        let order = zone_order(subscription);
        let path = |name: &Value| {
            let name = name.as_str().unwrap_or_default();
            format!("/subscriptions/{subscription}/locations/{name}")
        };
        let locations: Vec<Value> = self
            .0
            .iter()
            .map(|region| {
                let mut location = region.clone();
                location["id"] = Value::from(path(&region["name"]));
                location["metadata"]["pairedRegion"] = region["metadata"]["pairedRegion"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|name| json!({"name": name, "id": path(name)}))
                    .collect();
                let zones = location
                    .as_object_mut()
                    .and_then(|location| location.remove("physicalZones"));
                if let Some(Value::Array(zones)) = zones {
                    location["availabilityZoneMappings"] = zone_mappings(&zones, order);
                }
                location
            })
            .collect();
        json!({ "value": locations })
    }
}

/// The order in which `subscription` numbers physical zones, the same in every region.
///
/// Azure assigns the order when it creates a subscription and publishes no rule for it. Azure
/// Double takes the ID's remainder modulo six as an index into [`ZONE_ORDERS`], so the order
/// depends on the ID alone and survives a restart, and subscriptions can share one.
fn zone_order(subscription: &str) -> [usize; 3] {
    let id = subscription.parse::<Guid>().map_or(0, Guid::as_u128);
    let index = usize::try_from(id % 6).expect("a remainder below six fits");
    ZONE_ORDERS[index]
}

/// One mapping for each of a region's physical zones, by logical zone. `order` places the first
/// three zones, and a later zone keeps its place, as the fourth zone of `eastus2` does in the
/// recording.
fn zone_mappings(zones: &[Value], order: [usize; 3]) -> Value {
    (0..zones.len())
        .map(|logical| {
            let physical = order.get(logical).copied().unwrap_or(logical);
            json!({
                "logicalZone": (logical + 1).to_string(),
                "physicalZone": zones.get(physical),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Locations, zone_order};
    use serde_json::{Value, json};

    /// Each remainder selects the order that the Resource Manager page gives for it, and the letter
    /// case of an ID doesn't matter.
    #[test]
    fn the_subscription_id_alone_selects_the_zone_order() {
        let documented = [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ];
        for (last, order) in documented.into_iter().enumerate() {
            let id = format!("00000000-0000-0000-0000-{last:012}");
            assert_eq!(zone_order(&id), order, "{id}");
        }
        assert_eq!(
            zone_order("abcdefab-0000-4000-8000-000000000001"),
            zone_order("ABCDEFAB-0000-4000-8000-000000000001")
        );
    }

    /// Every recorded pair is a listed region, and the mappings use every physical zone of a
    /// region once. The fourth zone of `eastus2`, `eastus2-az5`, stays fourth in every order.
    #[test]
    fn pairs_and_zones_stay_inside_the_recorded_regions() {
        let locations = Locations::recorded();
        for last in 1..=6 {
            let answer = locations.list(&format!("aaaaaaaa-0000-4000-8000-{last:012}"));
            let listed = answer["value"].as_array().expect("a value array");
            for (location, recorded) in listed.iter().zip(&locations.0) {
                for pair in location["metadata"]["pairedRegion"]
                    .as_array()
                    .expect("a pair array")
                {
                    assert!(
                        listed.iter().any(|other| other["id"] == pair["id"]),
                        "{pair}"
                    );
                }
                let mut physical: Vec<&str> = location["availabilityZoneMappings"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|mapping| mapping["physicalZone"].as_str())
                    .collect();
                physical.sort_unstable();
                let zones: Vec<&str> = recorded["physicalZones"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                assert_eq!(physical, zones, "{location}");
            }
            let east = listed
                .iter()
                .find(|location| location["name"] == "eastus2")
                .expect("eastus2");
            assert_eq!(
                east["availabilityZoneMappings"][3],
                json!({"logicalZone": "4", "physicalZone": "eastus2-az5"})
            );
        }
    }
}
