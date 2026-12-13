//! A ported item keeps its own model and clips. Give it a private graph
//! bound to the weapons axis's hands without editing other graph users.

use super::{Body, FourCC, LooseTag, Result, SandboxSource, TagKey, TagSource, facets, sheets};
use crate::sandbox::Row;
use tags::repo::{Node, Value};

const FIRST_PERSON: u32 = 0x2a8;
const SLOT: usize = 0x10;

/// The campaign can strip either representation. Keep complete pairs
/// together, including when only the second one survives.
fn slots(rows: &Node) -> std::result::Result<[(TagKey, TagKey); 2], String> {
    if !(1..=2).contains(&rows.count)
        || rows.size != SLOT as u32
        || rows.bytes.len() != rows.count as usize * SLOT
    {
        return Err("invalid first-person slots".into());
    }
    let mut pairs = [None, None];
    for (i, slot) in pairs.iter_mut().enumerate().take(rows.count as usize) {
        match (
            sheets::ref_at(rows, i * SLOT),
            sheets::ref_at(rows, i * SLOT + 8),
        ) {
            (Some(model), Some(graph))
                if model.group == FourCC(*b"mode") && graph.group == FourCC(*b"jmad") =>
            {
                *slot = Some((model, graph));
            }
            (None, None) => {}
            _ => return Err(format!("first-person slot {i} needs a model and graph")),
        }
    }
    match pairs {
        [Some(a), Some(b)] => Ok([a, b]),
        [Some(a), None] | [None, Some(a)] => Ok([a.clone(), a]),
        _ => Err("missing first-person model and graph".into()),
    }
}

impl<S: TagSource> SandboxSource<S> {
    pub(super) fn ported_weapon(&self, key: &TagKey) -> bool {
        let target = self.resolved.get(&self.target).expect("checked in new");
        target
            .weapon_sources
            .keys()
            .any(|role| matches!(target.roles.get(role), Some(Row::Tag(p)) if p.key == *key))
            && facets::axis_sandbox(&self.resolved, target, "weapons").store_game()
                == Some(level_store::key::Game::Halo1)
    }

    pub(super) fn bind_ported_weapon(&mut self, mut tag: LooseTag) -> Result<LooseTag> {
        let key = &tag.key;
        let target = self.resolved.get(&self.target).expect("checked in new");
        let hands = target
            .player_arms
            .as_ref()
            .ok_or_else(|| self.fail(key, "no player arms"))?;
        let model = self
            .inner
            .read(hands)?
            .ok_or_else(|| self.fail(key, format!("missing {hands}")))?;
        let nodes = model
            .tree()
            .and_then(|t| t.nodes.get(sheets::child(t, 0, 0x48)?))
            .ok_or_else(|| self.fail(key, format!("no hand nodes in {hands}")))?;
        let Body::Tree(tree) = &mut tag.body else {
            return Err(self.fail(key, "a ported item needs its own first-person slots"));
        };
        let fp = sheets::child(tree, 0, FIRST_PERSON)
            .filter(|&i| i > 0 && i < tree.nodes.len())
            .ok_or_else(|| self.fail(key, "missing first-person block"))?;
        let pairs = slots(&tree.nodes[fp]).map_err(|e| self.fail(key, e))?;
        let count = tree.nodes[0]
            .bytes
            .get_mut(FIRST_PERSON as usize..FIRST_PERSON as usize + 4)
            .ok_or_else(|| self.fail(key, "short weapon root"))?;
        count.copy_from_slice(&2u32.to_le_bytes());
        let rows = &mut tree.nodes[fp];
        rows.count = 2;
        rows.bytes.resize(2 * SLOT, 0);
        let mut copies = Vec::new();
        let private_key =
            |index| TagKey::new(FourCC(*b"jmad"), format!("{}_fp_hands_{index}", key.path));
        for (i, (item, graph)) in pairs.iter().enumerate() {
            let index = if graph == &pairs[0].1 { 0 } else { i };
            let private = private_key(index);
            if index == i {
                if self.inner.read(&private)?.is_some() {
                    return Err(self.fail(key, format!("generated graph would replace {private}")));
                }
                let mut copy = self
                    .inner
                    .read(graph)?
                    .ok_or_else(|| self.fail(key, format!("missing {graph}")))?;
                let Body::Tree(t) = &mut copy.body else {
                    return Err(self.fail(key, format!("{graph} has no skeleton of its own")));
                };
                let bones = sheets::child(t, 0, 0xc)
                    .and_then(|n| t.nodes.get_mut(n))
                    .ok_or_else(|| self.fail(key, format!("{graph} has no skeleton")))?;
                h1_convert::first_person::bind_hands(nodes, bones)
                    .map_err(|e| self.fail(key, format!("{graph}: {e}")))?;
                // Resource owners (jmad +0xac) name the graph itself.
                // A second slot can also inherit clips from the first.
                for field in t.nodes.iter_mut().flat_map(|n| &mut n.fields) {
                    if let Value::Ref(k) = &mut field.1
                        && let Some(slot) = pairs.iter().position(|(_, g)| g == &*k)
                    {
                        *k = private_key(slot);
                    }
                }
                copy.key = private.clone();
                copies.push((private.clone(), copy));
            }
            sheets::set_ref(rows, i * SLOT, Some(item));
            sheets::set_ref(rows, i * SLOT + 8, Some(&private));
        }
        self.port_graphs.extend(copies);
        Ok(tag)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ported_first_person_slots_preserve_complete_pairs_in_either_position() {
        let pair = |name: &str| {
            (
                TagKey::new(FourCC(*b"mode"), name),
                TagKey::new(FourCC(*b"jmad"), name),
            )
        };
        let chief = pair("chief");
        let elite = pair("elite");
        let mut rows = Node {
            size: SLOT as u32,
            count: 2,
            bytes: vec![0; 2 * SLOT],
            ..Default::default()
        };
        assert!(slots(&rows).is_err());
        sheets::set_ref(&mut rows, SLOT, Some(&elite.0));
        assert!(slots(&rows).is_err());
        sheets::set_ref(&mut rows, SLOT + 8, Some(&elite.1));
        assert_eq!(slots(&rows).unwrap(), [elite.clone(), elite.clone()]);
        sheets::set_ref(&mut rows, 0, Some(&chief.0));
        sheets::set_ref(&mut rows, 8, Some(&chief.1));
        assert_eq!(slots(&rows).unwrap(), [chief.clone(), elite]);
        rows.fields.retain(|(at, _)| *at < SLOT as u32);
        rows.bytes.truncate(SLOT);
        rows.count = 1;
        assert_eq!(slots(&rows).unwrap(), [chief.clone(), chief]);
    }
}
