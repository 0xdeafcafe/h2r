//! `maps.list` and `maps.rescan` (docs/extensions/agent/agent-api-checks.md,
//! "The map list"): the multiplayer map list by category as the next Select
//! Map shows it, and a refresh of it from `<data>/maps` at once.

use std::path::Path;

use agent::{Access, Agent};
use agent_proto::{RpcError, code, method};
use serde_json::{Value, json};

use super::{Catalogue, Category};

/// The category's wire name (`custom`, `mods`, ...).
pub fn wire(c: Category) -> &'static str {
    super::slug(c)
}

/// The catalogue as `maps.list` answers it: `generation` (bumped by each
/// refresh), then each category with maps, in the screen's order, its maps
/// in the list's order. A package's map carries its full `map_id`
/// (`maps.load`'s), a disc map none.
pub fn listing(cat: &Catalogue, generation: u64) -> Value {
    let ids: std::collections::BTreeMap<u32, String> = cat
        .package_slots
        .iter()
        .map(|(id, slot)| (*slot, id.to_string()))
        .collect();
    let categories: Vec<Value> = cat
        .categories()
        .into_iter()
        .map(|c| {
            let maps: Vec<Value> = cat
                .maps(c)
                .iter()
                .map(|m| {
                    json!({
                        "id": m.id,
                        "name": m.name,
                        "map": m.short_name(),
                        "path": m.path,
                        "map_id": ids.get(&m.id),
                    })
                })
                .collect();
            json!({"category": wire(c), "label": c.label(), "maps": maps})
        })
        .collect();
    json!({"generation": generation, "categories": categories})
}

fn current() -> Result<Value, RpcError> {
    let sel = super::PREPARED
        .get()
        .ok_or_else(|| RpcError::new(code::UNAVAILABLE, "the map list was not read at boot"))?;
    Ok(listing(&sel.catalogue(), sel.generation()))
}

/// Registers `maps.list` (read) and `maps.rescan` (act) on `agent`.
/// `disc` is the game's disc, what the install reads the list's slots from.
pub fn install_agent(agent: &Agent, disc: &Path) {
    agent.add_method(method::MAPS_LIST, Access::Read, |_| current());
    let disc = disc.to_path_buf();
    agent.add_method(method::MAPS_RESCAN, Access::Act, move |_| {
        if !super::publish_ready() {
            return Err(RpcError::new(
                code::UNAVAILABLE,
                "the map list or the VFS was not prepared at boot",
            ));
        }
        super::publish_packages(&disc);
        current()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_select::Map;

    #[test]
    fn the_listing_names_each_category_and_a_package_s_map_id() {
        let package = |id: u32, name: &str, map: &str, custom: bool| Map {
            id,
            name: name.into(),
            sort: 1000,
            path: format!(
                "t:\\$C\\4d530064{:08x}\\{map}",
                content::map_list::offer_content(id)
            ),
            custom,
            community: false,
        };
        let mut cat = Catalogue::new([
            Map {
                id: 0x0a,
                name: "Lockout".into(),
                sort: 10,
                path: "scenarios\\multi\\lockout\\lockout".into(),
                custom: false,
                community: false,
            },
            package(0x2_0001, "Yard", "yard", true),
            package(0x2_0002, "Snow", "snow", false),
        ]);
        let yard: content::MapId = "11".repeat(32).parse().unwrap();
        cat.package_slots.insert(yard, 0x2_0001);
        assert_eq!(cat.package_map(yard).unwrap().short_name(), "yard");
        assert!(cat.package_map(content::MapId([9; 32])).is_none());
        let v = listing(&cat, 7);
        assert_eq!(v["generation"], 7);
        let names: Vec<&str> = v["categories"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["category"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["halo2", "mods", "custom"]);
        let custom = &v["categories"][2];
        assert_eq!(custom["label"], "Custom Maps");
        assert_eq!(custom["maps"][0]["map"], "yard");
        assert_eq!(custom["maps"][0]["map_id"], yard.to_string());
        assert_eq!(v["categories"][1]["maps"][0]["map_id"], Value::Null);
        assert_eq!(v["categories"][0]["maps"][0]["name"], "Lockout");
    }
}
