//! A prop that looks like a vehicle, a weapon or another thing of play
//! (docs/games/h3/objects.md, "Props of vehicles").
//!
//! Halo 3's scenery Warthog names the same model as the Warthog that is
//! driven. In Halo 2 the two differ: the prop's model has no physics model
//! and its collision carries the solid shapes instead. So the prop's are
//! stored under names of their own, and the vehicle keeps its.

use std::collections::BTreeSet;
use std::io::{Read, Seek};

use h1_store::Built;
use h1_store::key::Game;
use h3_convert::objects::{Header, ModelRefs};
use h3_convert::structure::key;
use h3_map::resource::MapSet;
use map::FourCC;
use tags::repo::{Body, TagKey, Value};

/// What a prop's own model and collision end in.
const SUFFIX: &str = "_as_prop";
/// The Halo 3 groups whose objects are driven, carried, thrown or walk.
const OF_PLAY: [&str; 5] = ["vehi", "weap", "eqip", "bipd", "proj"];

/// The models, collision and physics of every such object of the map, as
/// their converted keys.
pub(crate) fn of_play<R: Read + Seek>(set: &mut MapSet<R>) -> BTreeSet<TagKey> {
    let prefix = Game::Halo3.prefix();
    let mut out = BTreeSet::new();
    for group in OF_PLAY {
        for id in set.main.tags_of_group(h3_map::FourCc::new(group).expect("object group")) {
            let model = set.main.read_tag(id).ok().and_then(|b| Header::read(&b, group).ok()).and_then(|h| h.model);
            let Some(model) = model else { continue };
            let Some(refs) = set.main.read_tag(model).ok().and_then(|b| ModelRefs::read(&b, group).ok()) else { continue };
            // A collision built of a physics model is kept at the physics
            // model's path, and the other way round.
            let parts = [Some(model), refs.collision, refs.physics];
            for (i, part) in parts.into_iter().enumerate() {
                let Some(path) = part.and_then(|id| set.main.tag_name(id)) else { continue };
                let groups: &[&[u8; 4]] = if i == 0 { &[b"hlmt"] } else { &[b"coll", b"phmo"] };
                out.extend(groups.iter().map(|g| key(prefix, FourCC(**g), path)));
            }
        }
    }
    out
}

/// Gives a prop's tag the prop's own name, and names so what it refers to,
/// where the map has the thing itself.
pub(crate) fn own_names(built: &mut Built, of_play: &BTreeSet<TagKey>) {
    let rename = |k: &mut TagKey| {
        if of_play.contains(k) {
            *k = TagKey::new(k.group, format!("{}{SUFFIX}", k.path));
        }
    };
    rename(&mut built.tag.key);
    if let Body::Tree(tree) = &mut built.tag.body {
        for (_, value) in tree.nodes.iter_mut().flat_map(|n| &mut n.fields) {
            if let Value::Ref(k) = value {
                rename(k);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::repo::{LooseTag, Node, Region, Tree};

    fn tag(group: &[u8; 4], path: &str) -> TagKey {
        TagKey::new(FourCC(*group), path)
    }

    fn built(k: TagKey, names: &[TagKey]) -> Built {
        let fields = names.iter().enumerate().map(|(i, n)| (4 + 8 * i as u32, Value::Ref(n.clone()))).collect();
        let bytes = vec![0; 8 * names.len()];
        let node = Node { size: bytes.len() as u32, bytes, count: 1, align: 4, fields };
        let tree = Tree { region: Region::Metadata, nodes: vec![node], raws: Vec::new(), losses: Vec::new(), format: Default::default() };
        Built { tag: LooseTag { key: k, body: Body::Tree(tree) }, raws: Vec::new(), templates: Vec::new() }
    }

    #[test]
    fn a_prop_of_a_vehicle_leaves_the_vehicles_model_alone() {
        let (model, solid, look) = (tag(b"hlmt", "halo3\\v\\car"), tag(b"coll", "halo3\\v\\car"), tag(b"mode", "halo3\\v\\car"));
        let of_play = BTreeSet::from([model.clone(), solid.clone()]);
        let mut b = built(model.clone(), &[look.clone(), solid]);
        own_names(&mut b, &of_play);
        assert_eq!(b.tag.key.path, "halo3\\v\\car_as_prop");
        let named: Vec<_> = b.tag.tree().unwrap().nodes[0].fields.iter().map(|(_, v)| v.clone()).collect();
        assert_eq!(named, [Value::Ref(look), Value::Ref(tag(b"coll", "halo3\\v\\car_as_prop"))]);

        // The scenery itself keeps its name and follows the model's.
        let scenery = tag(b"scen", "halo3\\v\\car");
        let mut b = built(scenery.clone(), &[model]);
        own_names(&mut b, &of_play);
        assert_eq!(b.tag.key, scenery);
        assert_eq!(b.tag.tree().unwrap().nodes[0].fields[0].1, Value::Ref(tag(b"hlmt", "halo3\\v\\car_as_prop")));
    }
}
