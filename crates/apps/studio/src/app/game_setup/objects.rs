//! Objects in Game content. A datum identifies a tag only within its own
//! map. In particular, a second map browsed in Tags has no placements
//! from the level that is open behind it.

use std::collections::{HashMap, HashSet};

use map::{FourCC, TagId};
use scenario_edit::{BlockKind, Scenario, geometry::Marker};

use crate::app::{App, model_view, tag_api, tag_doc::TagDoc};
use crate::fields::row::words;

#[derive(Clone, Debug)]
pub(crate) struct Object {
    pub id: TagId,
    pub model: Option<TagId>,
    pub name: String,
    pub group: &'static str,
    pub path: String,
    pub places: Vec<Place>,
}

#[derive(Clone, Debug)]
pub(crate) struct Place {
    pub kind: BlockKind,
    pub index: usize,
    pub position: [f32; 3],
    /// Heading in degrees, measured from the level's positive X axis.
    pub facing: f32,
    pub name: String,
}

/// Selection and camera moves leave this unchanged. A new source,
/// placement edits (including undo) and changes to a model or collection
/// all require another look.
pub(crate) fn revision(app: &App) -> String {
    format!(
        "{:?}:{}:{}:{}:{}:{}",
        app.shown_map_name(),
        app.browsing().is_some(),
        app.session.world_rev(),
        app.session.placement_rev(),
        app.session.art_rev(),
        app.shown_tags().rev(),
    )
}

pub(crate) fn catalogue(app: &App) -> Vec<Object> {
    let level = match app.browsing() {
        Some(_) => None,
        None => app.session.scenario().map(|s| (s, app.session.markers())),
    };
    read(app.shown_tags(), level)
}

pub(crate) fn level_kind(app: &App) -> &'static str {
    match app.session.source().and_then(|source| source.open().ok()).map(|map| map.header().cache_type) {
        Some(map::CacheType::Campaign) => "Campaign",
        Some(map::CacheType::Multiplayer) => "Multiplayer",
        _ => "",
    }
}

pub(crate) fn level_picture(app: &App, map: &str) -> Option<std::sync::Arc<crate::app::map_pack::Picture>> {
    #[cfg(feature = "native")]
    if let Some(picture) = app.level_card().and_then(|card| card.picture.clone()) {
        return Some(picture);
    }
    app.test_level_picture(map).or_else(|| app.campaign_level_picture("halo2", map))
}

#[cfg(feature = "native")]
pub(crate) fn select_in_forge(app: &mut App, place: &Place) -> Result<(), String> {
    use crate::app::forge_variants::{ForgeAction, target_text};
    use crate::app::Action;

    // Applying a variant can move entries between display indices. Use
    // the endpoint of the placement originally picked in Game content.
    let target = app.forge_target_at(place.kind, place.index).ok_or("The placement is gone")?;
    app.forge_mode_set(true)?;
    app.open_forge();
    app.dispatch(Action::Forge(ForgeAction::Select(Some(target_text(target)))));
    if app.session.selected().is_none() {
        return Err("The variant removes this placement".to_owned());
    }
    app.dispatch(Action::FocusSelected);
    Ok(())
}

#[cfg(not(feature = "native"))]
pub(crate) fn select_in_forge(_app: &mut App, _place: &Place) -> Result<(), String> {
    Err("Forge needs desktop Studio".to_owned())
}

fn group(class: FourCC) -> Option<&'static str> {
    match &class.0 {
        b"vehi" => Some("Vehicles"),
        b"weap" => Some("Weapons"),
        b"bipd" | b"crea" => Some("Characters"),
        b"eqip" => Some("Equipment"),
        b"scen" | b"bloc" | b"mach" | b"ctrl" | b"lifi" | b"ssce" => Some("Scenery"),
        _ => None,
    }
}

fn read(doc: &TagDoc, level: Option<(&Scenario, &[Marker])>) -> Vec<Object> {
    let mut objects: Vec<Object> = doc
        .tags()
        .iter()
        .filter_map(|tag| {
            let group = group(tag.group)?;
            // A shared tag can have a name here but no payload. Only read
            // a complete root and only link to an actual model tag.
            let model = doc
                .layout(tag.id)
                .filter(|root| root.size <= tag.size && tag.address.checked_add(root.size).is_some())
                .and_then(|_| model_view::named(doc, tag.id, "model"))
                .filter(|id| doc.tag(*id).is_some_and(|t| t.group.0 == *b"hlmt"));
            Some(Object {
                id: tag.id,
                model,
                name: words(&tag_api::display_name(doc, tag.id)),
                group,
                path: tag.name.clone(),
                places: Vec::new(),
            })
        })
        .collect();
    if let Some((scenario, markers)) = level {
        add_places(doc, scenario, markers, &mut objects);
    }
    const ORDER: [&str; 5] = ["Vehicles", "Weapons", "Characters", "Equipment", "Scenery"];
    objects.sort_by_cached_key(|o| (ORDER.iter().position(|g| *g == o.group), o.name.to_lowercase(), o.id.0));
    objects
}

/// The same collection may name an object more than once, with different
/// weights or variants. The level still has just one spawn point there.
/// Only follow actual entry fields, never incidental tag references.
fn spawn_choices(doc: &TagDoc, id: TagId) -> HashSet<TagId> {
    doc.tag_refs(id, None)
        .links
        .into_iter()
        .filter(|link| link.via.starts_with("entries[") && link.via.ends_with("].object"))
        .map(|link| link.tag)
        .collect()
}

fn add_places(doc: &TagDoc, scenario: &Scenario, markers: &[Marker], objects: &mut [Object]) {
    let rows: HashMap<TagId, usize> = objects.iter().enumerate().map(|(i, o)| (o.id, i)).collect();
    let mut collections = HashMap::new();
    for marker in markers {
        let Some(id) = marker.object else { continue };
        let kind = marker.block;
        let index = marker.index;
        let [x, y, _] = marker.axes[0];
        let place = |name| Place {
            kind,
            index,
            position: marker.position,
            facing: y.atan2(x).to_degrees().rem_euclid(360.0),
            name,
        };
        if let Some(&row) = rows.get(&id) {
            let name = tag_api::placement_name(scenario, kind, index)
                .map(words)
                .unwrap_or_else(|| format!("Placement {}", index + 1));
            objects[row].places.push(place(name));
        } else if doc.tag(id).is_some_and(|tag| matches!(&tag.group.0, b"itmc" | b"vehc")) {
            let choices = collections.entry(id).or_insert_with(|| spawn_choices(doc, id));
            for target in choices.iter() {
                if let Some(&row) = rows.get(target) {
                    objects[row].places.push(place(format!("Spawn point {}", index + 1)));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenario_edit::{fixture, geometry};
    use std::io::Cursor;
    use tags::registry::Registry;

    fn fixture_level(bytes: Vec<u8>) -> (TagDoc, Scenario) {
        let mut map = map::Map::from_reader(Cursor::new(bytes)).unwrap();
        let scenario = Scenario::read(&mut map).unwrap();
        let mut doc = TagDoc::new(Registry::builtin());
        doc.load(&mut map).unwrap();
        (doc, scenario)
    }

    #[test]
    fn places_keep_the_level_indices_and_never_leak_into_a_tag_only_view() {
        let (doc, scenario) = fixture_level(fixture::fixture());
        let markers = geometry::markers(&scenario);
        let rows = read(&doc, Some((&scenario, &markers)));
        assert_eq!(rows.len(), 1);
        let weapon = &rows[0];
        assert_eq!(weapon.name, "Blaster");
        assert_eq!(weapon.group, "Weapons");
        assert_eq!(weapon.path, r"objects\test\blaster");
        assert_eq!(weapon.places.len(), 2);
        let second = &weapon.places[1];
        assert_eq!((second.kind, second.index), (BlockKind::Weapons, 1));
        assert_eq!(second.position, [10.0, 11.0, 12.0]);
        assert_eq!(second.facing, 0.0);
        assert!(read(&doc, None)[0].places.is_empty());
    }

    #[test]
    fn two_collection_entries_for_one_weapon_are_one_spawn_point() {
        use fixture::{META, META_FILE, id, put, putf};
        let mut bytes = fixture::fixture();
        let item = META_FILE + fixture::PAYLOADS[3].0;
        put(&mut bytes, item, 2);
        put(&mut bytes, item + 4, META + 0x1300);
        for at in [META_FILE + 0x1300, META_FILE + 0x1310] {
            putf(&mut bytes, at, 1.0);
            put(&mut bytes, at + 4, FourCC(*b"weap").as_u32());
            put(&mut bytes, at + 8, id(2).0);
        }
        let (doc, scenario) = fixture_level(bytes);
        let markers = geometry::markers(&scenario);
        let rows = read(&doc, Some((&scenario, &markers)));
        let places = &rows[0].places;
        assert_eq!(places.len(), 3);
        let spawn = places.iter().find(|p| p.kind == BlockKind::NetgameEquipment).unwrap();
        assert_eq!(spawn.name, "Spawn point 1");
        assert_eq!(spawn.position, [1.0; 3]);
    }
}
