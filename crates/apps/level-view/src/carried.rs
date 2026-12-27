//! The objects a model's variant attaches to it: a Warthog's gun is a
//! vehicle of its own on the hull's `turret` marker
//! (docs/apps/studio/level-view.md, "The sky and the objects").

use std::collections::HashMap;

use frame_scene::NodeMatrix;
use map::TagId;
use scenario_edit::native_view::{invert, preview};
use scenario_edit::object_collision;
use tags::object::{Context, VariantObject};

/// How far down a carried object may carry one.
const DEPTH: usize = 4;

/// What each object definition carries, and where in its own space.
#[derive(Default)]
pub struct Carried(HashMap<TagId, Vec<(TagId, NodeMatrix)>>);

/// Each definition's own list, as its tags name it.
pub type Named = Vec<(TagId, Vec<(TagId, VariantObject)>)>;

/// What the default variants of `wanted` carry, and what that carries. Each
/// definition found is added to `wanted`.
pub fn named(catalog: &Context, wanted: &mut Vec<TagId>) -> Named {
    let mut named = Named::new();
    let mut next = 0;
    while let Some(&carrier) = wanted.get(next) {
        next += 1;
        let Ok((_, Some(model))) = object_collision::resolve(catalog, carrier) else {
            continue;
        };
        let mut carried = Vec::new();
        for object in model.objects {
            let Ok((definition, _)) = object_collision::resolve(catalog, object.object) else {
                continue;
            };
            if !wanted.contains(&definition) {
                wanted.push(definition);
            }
            carried.push((definition, object));
        }
        if !carried.is_empty() {
            named.push((carrier, carried));
        }
    }
    named
}

impl Carried {
    /// `named`, each on its marker. `skeleton` gives a definition's render
    /// model and its nodes at rest. The second list says what is left out.
    pub fn on_markers(
        catalog: &Context,
        named: &Named,
        skeleton: impl Fn(TagId) -> Option<(TagId, Vec<NodeMatrix>)>,
    ) -> (Self, Vec<String>) {
        let marker = |definition: TagId, name: &str| -> Result<NodeMatrix, String> {
            if name.is_empty() {
                return Ok(NodeMatrix::IDENTITY);
            }
            let (model, nodes) = skeleton(definition).ok_or("its model did not load")?;
            let markers = preview::markers(catalog, model)?;
            let found = markers.iter().find(|m| m.name == name);
            let found = found.ok_or_else(|| format!("no marker {name:?}"))?;
            let node = nodes.get(found.node).unwrap_or(&NodeMatrix::IDENTITY);
            Ok(preview::marker_at(node, found))
        };
        let (mut carried, mut gaps) = (HashMap::new(), Vec::new());
        for (carrier, objects) in named {
            let mut on = Vec::new();
            for (definition, object) in objects {
                let at = marker(*carrier, &object.parent_marker)
                    .and_then(|at| Ok(seat(&at, &marker(*definition, &object.child_marker)?)));
                match at {
                    Ok(at) => on.push((*definition, at)),
                    Err(why) => gaps.push(format!(
                        "object {:#010x} on {:#010x}: {why}",
                        definition.0, carrier.0
                    )),
                }
            }
            carried.insert(*carrier, on);
        }
        (Self(carried), gaps)
    }

    /// Every object `definition` carries when it stands at `at`, and those
    /// they carry.
    pub fn of(&self, definition: TagId, at: &NodeMatrix) -> Vec<(TagId, NodeMatrix)> {
        let mut found = vec![(definition, *at)];
        let mut level = 0..1;
        for _ in 0..DEPTH {
            for n in level.clone() {
                let (carrier, at) = found[n];
                let on = self.0.get(&carrier).into_iter().flatten();
                let placed: Vec<_> = on.map(|(child, seat)| (*child, at.compose(seat))).collect();
                found.extend(placed);
            }
            level = level.end..found.len();
        }
        found.remove(0);
        found
    }
}

/// Where an object stands so that its own marker is on its carrier's.
fn seat(carrier: &NodeMatrix, own: &NodeMatrix) -> NodeMatrix {
    carrier.compose(&invert(own))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(z: f32) -> NodeMatrix {
        NodeMatrix {
            position: [0.0, 0.0, z],
            ..NodeMatrix::IDENTITY
        }
    }

    /// A gun stands on its hull's marker by its own, moves with the hull,
    /// and carries what is on it. A model that carries itself ends.
    #[test]
    fn a_carried_object_follows_its_carrier() {
        let (hull, gun, shield, loops) = (TagId(1), TagId(2), TagId(3), TagId(4));
        let carried = Carried(HashMap::from([
            (hull, vec![(gun, seat(&up(2.0), &up(0.5)))]),
            (gun, vec![(shield, up(1.0))]),
            (loops, vec![(loops, up(1.0))]),
        ]));
        let at = NodeMatrix {
            position: [5.0, 0.0, 0.0],
            ..NodeMatrix::IDENTITY
        };
        let on = carried.of(hull, &at);
        let places: Vec<_> = on.iter().map(|(tag, m)| (*tag, m.position)).collect();
        let want = [(gun, [5.0, 0.0, 1.5]), (shield, [5.0, 0.0, 2.5])];
        assert_eq!(places, want);
        assert!(carried.of(shield, &at).is_empty());
        assert_eq!(carried.of(loops, &at).len(), DEPTH);
    }
}
