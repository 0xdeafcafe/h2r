//! Contact effects in the private range. The grid and boards are both
//! pictures, so stage::kit writes Facts::material at +8 of each BSP
//! collision material. Their shaders need no changes.

use anyhow::{Context, Result, ensure};
use content_kit::stage::kit::Facts;
use content_kit::stage::map::{child, set_block};
use tags::repo::{Body, LooseTag, Node, TagKey, TagSource, Tree, Value};
use workspace::sandbox_globals::{prune, ref_at, set_ref};

use super::{Layer, Pulse, pulse};

// tag-defs-data/defs/{matg,foot}.txt. A foot kind has separate blocks
// for sounds (+8) and effects (+0x10). Only the latter gets a grid row.
const GRID: &str = "ick_preview_grid";
const MATERIALS: u32 = 0x150;
const MATERIAL: usize = 0xb4;
const KIND: u32 = 0x18;
const EFFECTS: u32 = 0x10;
const EFFECT: usize = 0x18;

pub(super) fn install(layer: &mut Layer<'_>, globals: &TagKey, facts: &mut Facts) -> Result<()> {
    let mut tag = layer.read(globals)?.context("Missing range globals")?;
    let Body::Tree(tree) = &mut tag.body else { anyhow::bail!("The range globals are an alias") };
    let grid = material(tree, facts)?;
    if let Some(foot) = root_contacts(tree)? {
        ensure!(layer.read(&foot.key)?.is_none(), "The level already uses {}", foot.key);
        layer.put(foot);
    }
    layer.put(tag);

    // 1883e0 can reach a foot through either the object or the contacting
    // material. In particular sim_vehicle::contact_start passes no object
    // foot for a tyre. 1882d0 walks the tyre's parents for matg +0xb0.
    // Keep those links intact. Only tables reached by the build enter the
    // range, and aliases of a foot share their owner's edits.
    for key in layer.keys().into_iter().filter(|k| &k.group.0 == b"foot") {
        let mut tag = layer.read(&key)?.with_context(|| format!("Missing {key}"))?;
        let Body::Tree(tree) = &mut tag.body else { continue };
        grid.contacts(tree).with_context(|| format!("Grid contacts in {key}"))?;
        layer.put(tag);
    }
    Ok(())
}

/// Tyres with no table of their own walk up to the root material. Supply
/// a table there only if that whole chain otherwise ends without one.
/// The loop in install fills its empty kinds with grid entries alone.
fn root_contacts(tree: &mut Tree) -> Result<Option<LooseTag>> {
    let list = child(tree, 0, MATERIALS).context("No global materials")?;
    let rows = &mut tree.nodes[list as usize];
    let key = TagKey::new(map::FourCC(*b"foot"), r"ick_range\contacts\fallback");
    let mut needed = false;
    for i in 0..rows.count as usize {
        let at = i * MATERIAL;
        if word(&rows.bytes, at + 8) == u16::MAX && ref_at(rows, at + 0xac).is_none() {
            set_ref(rows, at + 0xac, Some(&key));
            needed = true;
        }
    }
    if !needed {
        return Ok(None);
    }
    let block = |size: u32, count: u32| Node {
        size, count, bytes: vec![0; (size * count) as usize], align: 4, ..Node::default()
    };
    let mut table = Tree { nodes: vec![block(8, 1)], ..Tree::default() };
    set_block(&mut table, 0, 0, block(KIND, 21));
    Ok(Some(LooseTag { key, body: Body::Tree(table) }))
}

struct Grid {
    index: u16,
    /// The original floor first, then its parents and the unnamed default.
    fallback: Vec<u16>,
}

fn word(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

/// Copy the floor's physics, armour, sound sweeteners and references.
/// Give the copy the floor itself as parent so projectile responses and
/// sound lookups can still find the floor's exact rows.
fn material(tree: &mut Tree, facts: &mut Facts) -> Result<Grid> {
    let list = child(tree, 0, MATERIALS).context("No global materials")?;
    let rows = tree.nodes.get_mut(list as usize).context("Missing global materials block")?;
    // step_structure::global_material_index reads at most 4096 materials.
    ensure!(rows.count < 4096, "No room for the grid in the global material table");
    let index = rows.count as u16;
    ensure!(
        rows.size as usize == MATERIAL && rows.bytes.len() == usize::from(index) * MATERIAL
            && facts.material < index && facts.material_names.len() <= usize::from(index),
        "Invalid global material table"
    );
    ensure!(facts.material_named(GRID).is_none(), "The range base already uses material {GRID}");
    let floor = facts.material;
    let name = facts.material_names.get(usize::from(floor)).context("Unnamed range floor")?;
    let mut fallback = Vec::new();
    let mut parent = floor;
    while parent != u16::MAX {
        ensure!(parent < index && !fallback.contains(&parent), "Invalid floor material ancestry");
        fallback.push(parent);
        if parent == 0 {
            break;
        }
        parent = word(&rows.bytes, usize::from(parent) * MATERIAL + 8);
    }
    fallback.push(u16::MAX);

    let src = usize::from(floor) * MATERIAL;
    let dst = rows.bytes.len();
    let depth = word(&rows.bytes, src + 0xe).checked_add(1).context("Invalid floor material depth")?;
    rows.bytes.extend_from_within(src..src + MATERIAL);
    rows.bytes[dst..dst + 8].fill(0);
    rows.bytes[dst + 8..dst + 10].copy_from_slice(&floor.to_le_bytes());
    rows.bytes[dst + 0xe..dst + 0x10].copy_from_slice(&depth.to_le_bytes());
    let inherited: Vec<_> = rows.fields.iter()
        .filter(|(at, _)| (src + 8..src + MATERIAL).contains(&(*at as usize)))
        .map(|(at, value)| (*at + (dst - src) as u32, value.clone()))
        .collect();
    rows.fields.push((dst as u32, Value::String(GRID.into())));
    rows.fields.push((dst as u32 + 4, Value::String(name.clone())));
    rows.fields.extend(inherited);
    rows.count += 1;
    let count = rows.count.to_le_bytes();
    let at = MATERIALS as usize;
    tree.nodes[0].bytes[at..at + 4].copy_from_slice(&count);

    facts.material_names.resize(usize::from(index), String::new());
    facts.material_names.push(GRID.into());
    facts.material = index;
    Ok(Grid { index, fallback })
}

impl Grid {
    fn contacts(&self, tree: &mut Tree) -> Result<()> {
        let Some(kinds) = child(tree, 0, 0) else { return Ok(()) };
        let table = tree.nodes.get(kinds as usize).context("Missing contact kinds")?;
        ensure!(
            table.size == KIND && table.bytes.len() == table.count as usize * KIND as usize,
            "Invalid contact kinds"
        );
        for kind in 0..table.count.min(21) {
            let pulse = match kind {
                // Walk, run, settle, shuffle, jump and landing. A settle
                // (biped::state::fall_update) can repeat over several ticks.
                0..=4 => Pulse::Touch,
                5 => Pulse::Land, // biped::walk::walk_move
                // Body impact by size, then the friction point's holds
                // (sim_vehicle::sort_point). The loop sound is separate.
                10 => Pulse::Touch,
                11 | 12 => Pulse::Land,
                13 => Pulse::Skid,
                14 => Pulse::Roll,
                // projectile_hit::impact::arms, 15 + min(response, 5).
                15..=20 => Pulse::Touch,
                _ => continue,
            };
            let at = kind * KIND + EFFECTS;
            // The cache can share one array between kinds or with sounds.
            // Replace just this descriptor, even when adding to an array.
            let mut rows = match child(tree, kinds, at) {
                Some(id) => tree.nodes.get(id as usize).context("Missing contact effects")?.clone(),
                None => Node { size: EFFECT as u32, align: 4, ..Node::default() },
            };
            if self.add(&mut rows, pulse)? {
                set_block(tree, kinds, at, rows);
            }
        }
        prune(tree);
        Ok(())
    }

    /// Keep both the inherited effect and its slot. When both slots are
    /// taken, leave the original lookup alone. An effect can carry damage.
    fn add(&self, rows: &mut Node, kind: Pulse) -> Result<bool> {
        ensure!(
            rows.size as usize == EFFECT && rows.bytes.len() == rows.count as usize * EFFECT,
            "Invalid contact effect rows"
        );
        let inherited = self.fallback.iter().find_map(|&material| {
            rows.bytes.chunks_exact(EFFECT).position(|r| word(r, 0x14) == material)
        });
        let mut slots = [None, None];
        let mut sweetener = 1; // enabled, as on authored effect rows
        if let Some(i) = inherited {
            let at = i * EFFECT;
            slots = [ref_at(rows, at), ref_at(rows, at + 8)];
            sweetener = rows.bytes[at + 0x16];
        }
        let Some(free) = slots.iter_mut().find(|slot| slot.is_none()) else { return Ok(false) };
        *free = Some(pulse::key(kind));

        let at = rows.bytes.len();
        rows.bytes.resize(at + EFFECT, 0);
        rows.bytes[at..at + 16].fill(0xff);
        set_ref(rows, at, slots[0].as_ref());
        set_ref(rows, at + 8, slots[1].as_ref());
        rows.fields.push((at as u32 + 0x10, Value::String(GRID.into())));
        rows.bytes[at + 0x14..at + 0x16].copy_from_slice(&self.index.to_le_bytes());
        rows.bytes[at + 0x16] = sweetener;
        rows.count += 1;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use content_kit::stage::{fixture, kit};
    use map::FourCC;
    use tags::defs::{self, Defs, Target, Val};

    fn block(size: u32, count: u32) -> Node {
        Node { bytes: vec![0; (size * count) as usize], count, size, align: 4, fields: Vec::new() }
    }

    #[test]
    fn the_grid_is_a_private_child_of_the_floor() {
        let (mut src, base) = fixture::make();
        let mut facts = Facts::read(&mut src, &base.globals).unwrap();
        let original = src.read(&base.globals).unwrap().unwrap();
        let mut globals = original.clone();
        let Body::Tree(tree) = &mut globals.body else { unreachable!() };
        let rows = &mut tree.nodes[1];
        let floor = MATERIAL;
        rows.bytes[floor + 0x1c..floor + 0x20].copy_from_slice(&0.75f32.to_le_bytes());
        let sound = TagKey::new(FourCC(*b"snd!"), "rolling");
        set_ref(rows, floor + 0x50, Some(&sound));

        let mut layer = Layer::new(&mut src);
        layer.put(globals.clone());
        install(&mut layer, &base.globals, &mut facts).unwrap();
        assert_eq!(facts.material, 2);
        assert_eq!(facts.material_named(GRID), Some(2));
        let copy = layer.read(&base.globals).unwrap().unwrap();
        let tree = copy.tree().unwrap();
        assert_eq!(&tree.nodes[0].bytes[0x150..0x154], &3u32.to_le_bytes());
        let rows = &tree.nodes[child(tree, 0, MATERIALS).unwrap() as usize];
        let grid = 2 * MATERIAL;
        assert_eq!(rows.count, 3);
        assert_eq!(&rows.bytes[..grid], globals.tree().unwrap().nodes[1].bytes.as_slice());
        assert!(rows.fields.contains(&(grid as u32, Value::String(GRID.into()))));
        assert!(rows.fields.contains(&(grid as u32 + 4, Value::String(kit::floor_material().into()))));
        assert_eq!(word(&rows.bytes, grid + 8), 1);
        assert_eq!(word(&rows.bytes, grid + 0xe), 1);
        assert_eq!(&rows.bytes[grid + 0x1c..grid + 0x20], &0.75f32.to_le_bytes());
        assert_eq!(ref_at(rows, grid + 0x50), Some(sound));
        assert_eq!(src.read(&base.globals).unwrap(), Some(original));
    }

    #[test]
    fn shared_rows_split_for_tyres_and_keep_sounds_and_full_impacts() {
        let (mut src, base) = fixture::make();
        let mut facts = Facts::read(&mut src, &base.globals).unwrap();
        let key = TagKey::new(FourCC(*b"foot"), "contacts");
        let mut tree = Tree { nodes: vec![block(8, 1)], ..Tree::default() };
        let kinds = set_block(&mut tree, 0, 0, block(KIND, 21));
        let mut sounds = block(0x18, 1);
        set_ref(&mut sounds, 0, Some(&TagKey::new(FourCC(*b"lsnd"), "loop")));
        set_block(&mut tree, kinds, 14 * KIND + 8, sounds.clone());

        let mut effects = block(0x18, 1);
        let dust = TagKey::new(FourCC(*b"effe"), "dust");
        set_ref(&mut effects, 0, Some(&dust));
        set_ref(&mut effects, 8, None);
        effects.fields.push((0x10, Value::String(kit::floor_material().into())));
        effects.bytes[0x14] = 1;
        let shared = set_block(&mut tree, kinds, 13 * KIND + EFFECTS, effects.clone());
        let at = 14 * KIND + EFFECTS;
        let table = &mut tree.nodes[kinds as usize];
        table.bytes[at as usize] = 1;
        table.fields.push((at, Value::Block(shared)));
        set_ref(&mut effects, 8, Some(&TagKey::new(FourCC(*b"effe"), "sparks")));
        set_block(&mut tree, kinds, 15 * KIND + EFFECTS, effects.clone());
        let original = LooseTag { key: key.clone(), body: Body::Tree(tree) };
        src.tags.push(original.clone());

        let mut layer = Layer::new(&mut src);
        install(&mut layer, &base.globals, &mut facts).unwrap();
        let tag = layer.read(&key).unwrap().unwrap();
        let record = defs::decode(Defs::builtin().group(key.group).unwrap(), &tag).unwrap();
        assert_eq!(record.at("effects[14].effects[1].material"), Some(&Val::text(GRID)));
        assert_eq!(record.at("effects[14].effects[1].material_index"), Some(&Val::Int(2)));
        let roll = pulse::key(Pulse::Roll);
        assert_eq!(
            record.at("effects[14].effects[1].secondary_effect"),
            Some(&Val::Ref { group: roll.group.as_u32(), target: Target::Key(roll) })
        );
        let tree = tag.tree().unwrap();
        let kinds = child(tree, 0, 0).unwrap();
        let rows = |at| &tree.nodes[child(tree, kinds, at).unwrap() as usize];
        assert_eq!(rows(14 * KIND + 8), &sounds);
        assert_eq!(rows(15 * KIND + EFFECTS), &effects);
        assert_eq!(child(tree, kinds, 6 * KIND + EFFECTS), None);
        for (kind, expected) in [(13, Pulse::Skid), (14, Pulse::Roll)] {
            let r = rows(kind * KIND + EFFECTS);
            assert_eq!(r.count, 2);
            assert_eq!(ref_at(r, 0), Some(dust.clone()));
            assert_eq!(ref_at(r, EFFECT), Some(dust.clone()));
            assert_eq!(ref_at(r, EFFECT + 8), Some(pulse::key(expected)));
            assert_eq!(word(&r.bytes, EFFECT + 0x14), facts.material);
        }
        for (kind, expected) in [(0, Pulse::Touch), (5, Pulse::Land), (12, Pulse::Land), (20, Pulse::Touch)] {
            let r = rows(kind * KIND + EFFECTS);
            assert_eq!(ref_at(r, 0), Some(pulse::key(expected)));
            assert_eq!(&r.bytes[12..16], &[0xff; 4]);
            assert_eq!(word(&r.bytes, 0x14), facts.material);
            assert!(r.fields.contains(&(0x10, Value::String(GRID.into()))));
        }
        assert_eq!(src.read(&key).unwrap(), Some(original));
    }
}
