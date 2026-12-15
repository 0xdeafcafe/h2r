//! A sandbox's global sounds in a build (docs/games/h1/assets/global-sounds.md).
//!
//! The globals, multiplayer globals and HUD globals of a Halo 1 level's
//! build are Halo 2's (the `shared` map's). A sandbox that names a globals
//! sheet and unit HUD sheets (`h1_objects::globals_sheet`) has their fields
//! copied over Halo 2's as the build reads those tags
//! ([`crate::sandbox_source`]):
//!
//! | Build tag | Fields | From the sheet |
//! |---|---|---|
//! | globals (`matg`) | global sounds `+0xe0` | entering and leaving water |
//! | | each grenade row of `+0x100`: maximum, throwing effect, equipment, projectile | Halo 1's grenade rows, element for element |
//! | | falling damage `+0x140`: harmful and maximum distance, the six damage effects, the fall speeds | Halo 1's distances and effects; the speeds worked out again under the build's own gravity ([`fall_speeds`](h1_convert::globals::sounds::fall_speeds)) |
//! | multiplayer globals (`mulg`) | every event response's nine sounds (runtime `+0x98`..`+0xe8`) | Halo 1's line for the event ([`EVENTS`](h1_convert::globals::sounds::EVENTS)) in every language; none where Halo 1 has no line |
//! | HUD globals (`hudg`) | the sound cues `+0x418` | the player unit HUD's warning sounds, in place of Halo 2's whole list |
//!
//! Every function works on the loose trees and leaves no node that the
//! root does not reach ([`prune`]). A Halo 1 key the sheet names that the
//! store lacks leaves its slot null and is listed in [`Copied::missing`];
//! the caller logs it once. No slot keeps a Halo 2 sound in its place.

use h1_convert::globals::sounds as s;
use h1_convert::globals::{GRENADE_EQUIPMENT, GRENADE_MAXIMUM, GRENADE_PROJECTILE, GRENADE_SIZE, GRENADES};
use tags::repo::{Node, TagKey, Tree, Value};

/// What a copy did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Copied {
    /// Fields and event responses given Halo 1's value.
    pub fields: usize,
    /// Event responses left with no sound: Halo 1 has no line for them.
    pub silenced: usize,
    /// Halo 1 tags a sheet names that the store lacks (each slot left
    /// null), in the order met.
    pub missing: Vec<TagKey>,
    /// Fields left as they were, and why.
    pub notes: Vec<String>,
}

/// Whether the store has a key.
pub type Has<'a> = dyn FnMut(&TagKey) -> bool + 'a;

/// The node of the block field at `at` of node `node`.
pub fn child(tree: &Tree, node: usize, at: u32) -> Option<usize> {
    tree.nodes.get(node)?.fields.iter().find_map(|(o, v)| match v {
        Value::Block(c) if *o == at => Some(*c as usize),
        _ => None,
    })
}

/// The key of the 8-byte reference at `at` of `node` (`None`: null).
pub fn ref_at(node: &Node, at: usize) -> Option<TagKey> {
    node.fields.iter().find_map(|(o, v)| match v {
        Value::Ref(k) if *o as usize == at + 4 => Some(k.clone()),
        _ => None,
    })
}

/// Sets the 8-byte reference at `at` of `node`: the key's group and the
/// key, or, for none, the group word kept and the datum `0xffffffff` (the
/// retail form of an empty sound slot).
pub fn set_ref(node: &mut Node, at: usize, key: Option<&TagKey>) {
    let datum = at as u32 + 4;
    node.fields.retain(|(o, _)| *o != datum);
    match key {
        Some(k) => {
            node.bytes[at..at + 4].copy_from_slice(&k.group.as_u32().to_le_bytes());
            node.bytes[at + 4..at + 8].fill(0);
            let i = node.fields.partition_point(|(o, _)| *o < datum);
            node.fields.insert(i, (datum, Value::Ref(k.clone())));
        }
        None => node.bytes[at + 4..at + 8].fill(0xff),
    }
}

/// The scoreboard reference of the multiplayer globals' universal element
/// (`+0x540`, `nhdt`; V: beavercreek's names `ui\hud\scoreboard`, which
/// Halo 2's HUD walk draws as each multiplayer game's score rows,
/// `hud_kit_core::walk`).
pub const SCOREBOARD: usize = 0x540;

/// Names `key` as the scoreboard of multiplayer globals `mulg`. False when
/// the tree has no universal element; an error when the element is too
/// short to hold the reference.
pub fn set_scoreboard(mulg: &mut Tree, key: &TagKey) -> Result<bool, String> {
    let Some(universal) = child(mulg, 0, 0x8) else {
        return Ok(false);
    };
    let node = &mut mulg.nodes[universal];
    if node.bytes.len() < SCOREBOARD + 8 {
        return Err(format!("the universal element is {:#x} bytes, too short for the scoreboard", node.bytes.len()));
    }
    set_ref(node, SCOREBOARD, Some(key));
    Ok(true)
}

/// Makes `node` the block at `at` of node `parent` (its count written
/// there); a block of no elements leaves the field empty.
fn set_child(tree: &mut Tree, parent: usize, at: u32, node: Node) {
    let a = at as usize;
    tree.nodes[parent].bytes[a..a + 4].copy_from_slice(&node.count.to_le_bytes());
    tree.nodes[parent].bytes[a + 4..a + 8].fill(0);
    tree.nodes[parent].fields.retain(|(o, _)| *o != at);
    if node.count == 0 {
        return;
    }
    let c = tree.nodes.len() as u32;
    tree.nodes.push(node);
    let fields = &mut tree.nodes[parent].fields;
    let i = fields.partition_point(|(o, _)| *o < at);
    fields.insert(i, (at, Value::Block(c)));
}

/// Drops every node the root does not reach and numbers the rest again,
/// so a replaced block's old node leaves no reference behind.
pub fn prune(tree: &mut Tree) {
    let n = tree.nodes.len();
    if n == 0 {
        return;
    }
    let mut keep = vec![false; n];
    let mut stack = vec![0usize];
    while let Some(i) = stack.pop() {
        if keep[i] {
            continue;
        }
        keep[i] = true;
        for (_, v) in &tree.nodes[i].fields {
            if let Value::Block(c) | Value::Data(c) = v {
                stack.push(*c as usize);
            }
        }
    }
    if keep.iter().all(|k| *k) {
        return;
    }
    let mut to = vec![u32::MAX; n];
    let mut next = 0u32;
    for (i, k) in keep.iter().enumerate() {
        if *k {
            to[i] = next;
            next += 1;
        }
    }
    let nodes = std::mem::take(&mut tree.nodes);
    tree.nodes = nodes
        .into_iter()
        .enumerate()
        .filter(|(i, _)| keep[*i])
        .map(|(_, mut node)| {
            for (_, v) in &mut node.fields {
                if let Value::Block(c) | Value::Data(c) = v {
                    *c = to[*c as usize];
                }
            }
            node
        })
        .collect();
}

/// `k` when the store has it; else recorded as missing and `None`.
fn wanted(k: Option<TagKey>, has: &mut Has<'_>, out: &mut Copied) -> Option<TagKey> {
    let k = k?;
    if has(&k) {
        return Some(k);
    }
    if !out.missing.contains(&k) {
        out.missing.push(k);
    }
    None
}

fn f32_at(node: &Node, at: usize) -> f32 {
    f32::from_le_bytes(node.bytes[at..at + 4].try_into().expect("4"))
}

fn put_f32(node: &mut Node, at: usize, v: f32) {
    node.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// Copy only the three floats read by the Xbox first-person idle timer
/// (0x1674cb..0x167566). All other player data stays with the level.
pub fn copy_first_person_timing(build: &mut Tree, sheet: &Tree) -> Result<(), String> {
    const PLAYER: u32 = 0x130;
    const TIMING: std::ops::Range<usize> = 0x94..0xa0;
    let row = |tree: &Tree, owner: &str| {
        child(tree, 0, PLAYER)
            .filter(|&i| tree.nodes.get(i).is_some_and(|n| {
                n.count == 1 && n.size == 0x11c && n.bytes.len() == 0x11c
            }))
            .ok_or_else(|| format!("{owner} lacks a complete player information row for first-person timing"))
    };
    let src = row(sheet, "the player globals sheet")?;
    let dst = row(build, "the level globals")?;
    let from = &sheet.nodes[src];
    let [low, high, skip] = [0x94, 0x98, 0x9c].map(|at| f32_at(from, at));
    if !low.is_finite() || !high.is_finite() || low < 0.0 || high < low || !(0.0..=1.0).contains(&skip) {
        return Err(format!("invalid first-person idle range {low}..{high} or skip fraction {skip}"));
    }
    build.nodes[dst].bytes[TIMING].copy_from_slice(&from.bytes[TIMING]);
    Ok(())
}

/// Copies the globals sheet's sounds, grenades and falling damage over the
/// build's globals `build` (module docs).
pub fn copy_globals(build: &mut Tree, sheet: &Tree, has: &mut Has<'_>, out: &mut Copied) {
    copy_globals_from(build, [Some(sheet); 3], has, out);
}

/// As [`copy_globals`], each part from its own sheet: the water sounds,
/// the grenades and the falling damage, in that order. A part with no
/// sheet stays the build's own.
pub fn copy_globals_from(build: &mut Tree, sheets: [Option<&Tree>; 3], has: &mut Has<'_>, out: &mut Copied) {
    let [water, grenades, falling] = sheets;
    // Entering and leaving water.
    if let Some((sheet, c)) = water.and_then(|t| Some((t, child(t, 0, s::SOUNDS as u32)?))) {
        let mut node = sheet.nodes[c].clone();
        for i in 0..node.count as usize {
            let at = i * s::SOUND_SIZE;
            let k = wanted(ref_at(&node, at), has, out);
            set_ref(&mut node, at, k.as_ref());
            out.fields += 1;
        }
        set_child(build, 0, s::SOUNDS as u32, node);
    }
    // The grenade rows, element for element.
    if let (Some(b), Some((sheet, c))) = (
        child(build, 0, GRENADES as u32),
        grenades.and_then(|t| Some((t, child(t, 0, GRENADES as u32)?))),
    ) {
        let mut node = build.nodes[b].clone();
        let from = &sheet.nodes[c];
        let n = node.count.min(from.count) as usize;
        if node.count != from.count {
            out.notes.push(format!(
                "grenades: the globals have {} types and Halo 1's {}; {n} copied",
                node.count, from.count
            ));
        }
        for i in 0..n {
            let e = i * GRENADE_SIZE;
            node.bytes[e + GRENADE_MAXIMUM..e + GRENADE_MAXIMUM + 2]
                .copy_from_slice(&from.bytes[e + GRENADE_MAXIMUM..e + GRENADE_MAXIMUM + 2]);
            for at in [s::GRENADE_THROWING_EFFECT, GRENADE_EQUIPMENT, GRENADE_PROJECTILE] {
                let k = wanted(ref_at(from, e + at), has, out);
                set_ref(&mut node, e + at, k.as_ref());
            }
            out.fields += 1;
        }
        set_child(build, 0, GRENADES as u32, node);
    }
    // Falling damage.
    if let (Some(b), Some((sheet, c))) = (
        child(build, 0, s::FALLING as u32),
        falling.and_then(|t| Some((t, child(t, 0, s::FALLING as u32)?))),
    ) {
        let mut node = build.nodes[b].clone();
        let from = &sheet.nodes[c];
        for at in s::FALLING_DAMAGE {
            let k = wanted(ref_at(from, at), has, out);
            set_ref(&mut node, at, k.as_ref());
        }
        let speeds = [0, 4, 8].map(|d| f32_at(&node, s::FALL_SPEEDS + d));
        let harmful = [f32_at(from, s::HARMFUL_FALL), f32_at(from, s::HARMFUL_FALL + 4)];
        let maximum = f32_at(from, s::MAXIMUM_FALL);
        match s::fall_speeds(speeds, f32_at(&node, s::MAXIMUM_FALL), harmful, maximum) {
            Some(new) => {
                put_f32(&mut node, s::HARMFUL_FALL, harmful[0]);
                put_f32(&mut node, s::HARMFUL_FALL + 4, harmful[1]);
                put_f32(&mut node, s::MAXIMUM_FALL, maximum);
                for (d, v) in new.into_iter().enumerate() {
                    put_f32(&mut node, s::FALL_SPEEDS + 4 * d, v);
                }
            }
            None => out.notes.push(
                "falling damage: the globals' maximum distance and speed give no gravity; \
                 their distances are kept"
                    .into(),
            ),
        }
        out.fields += 1;
        set_child(build, 0, s::FALLING as u32, node);
    }
    prune(build);
}

/// Halo 1's multiplayer sounds the globals sheet holds, in Halo 1's order;
/// empty when it holds none.
pub fn halo1_lines(sheet: &Tree) -> Vec<Option<TagKey>> {
    let Some(mp) = child(sheet, 0, s::MULTIPLAYER as u32) else {
        return Vec::new();
    };
    let Some(c) = child(sheet, mp, s::MULTIPLAYER_SOUNDS as u32) else {
        return Vec::new();
    };
    let node = &sheet.nodes[c];
    (0..node.count as usize)
        .map(|i| ref_at(node, i * s::SOUND_SIZE))
        .collect()
}

/// Gives every event response of the multiplayer globals `mulg` Halo 1's
/// line for its event (`lines`, from [`halo1_lines`]) in all nine sound
/// slots, or no sound where Halo 1 has no line.
pub fn copy_events(mulg: &mut Tree, lines: &[Option<TagKey>], has: &mut Has<'_>, out: &mut Copied) {
    if lines.is_empty() {
        return;
    }
    let Some(runtime) = child(mulg, 0, s::MULG_RUNTIME) else {
        return;
    };
    for block in s::EVENT_BLOCKS {
        let Some(c) = child(mulg, runtime, block) else {
            continue;
        };
        let mut node = mulg.nodes[c].clone();
        for e in 0..node.count as usize {
            let at = e * s::EVENT_SIZE;
            let event = u16::from_le_bytes([node.bytes[at + s::EVENT_TYPE], node.bytes[at + s::EVENT_TYPE + 1]]);
            let line = s::line_for(block, event);
            let key = line.and_then(|l| lines.get(l).cloned().flatten());
            let key = wanted(key, has, out);
            for j in 0..s::EVENT_SOUND_COUNT {
                set_ref(&mut node, at + s::EVENT_SOUNDS + 8 * j, key.as_ref());
            }
            if line.is_some() {
                out.fields += 1;
            } else {
                out.silenced += 1;
            }
        }
        set_child(mulg, runtime, block, node);
    }
    prune(mulg);
}

/// Puts the unit HUD sheet's sound cues in place of the HUD globals'
/// `hudg` whole list.
pub fn copy_cues(hudg: &mut Tree, sheet: &Tree, has: &mut Has<'_>, out: &mut Copied) {
    let mut node = match child(sheet, 0, s::SOUND_CUES as u32) {
        Some(c) => sheet.nodes[c].clone(),
        // A unit HUD with no warning sounds: Halo 1 plays none.
        None => Node {
            size: s::SOUND_CUE_SIZE as u32,
            align: 4,
            ..Node::default()
        },
    };
    for i in 0..node.count as usize {
        let e = i * s::SOUND_CUE_SIZE;
        for at in [s::CUE_SPARTAN, s::CUE_ELITE] {
            let k = wanted(ref_at(&node, e + at), has, out);
            set_ref(&mut node, e + at, k.as_ref());
        }
        out.fields += 1;
    }
    set_child(hudg, 0, s::SOUND_CUES as u32, node);
    prune(hudg);
}

/// The string ID field at `at` of `node`.
fn string_at(node: &Node, at: usize) -> Option<String> {
    node.fields.iter().find_map(|(o, v)| match v {
        Value::String(s) if *o as usize == at => Some(s.clone()),
        _ => None,
    })
}

/// The field at `at` of `node`.
fn field_at(node: &Node, at: usize) -> Option<Value> {
    node.fields.iter().find(|(o, _)| *o as usize == at).map(|(_, v)| v.clone())
}

/// Halo 3 loose tags index their own materials after the exported
/// multiplayer globals. Map Pack levels add materials after that prefix.
/// Keep all native indices, and move only the Halo 3 suffix in the build.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MaterialRemap {
    exported: usize,
    native: usize,
}

impl MaterialRemap {
    /// Cinematic globals can contain just the default material. Keep that
    /// row (including the level's own effects) and supply the remaining
    /// rows in export order before validating the full material prefix.
    pub(crate) fn prepare(export: &Tree, level: &mut Tree) -> Result<Option<Self>, String> {
        use h1_convert::materials::{GLOBAL_MATERIAL_SIZE as SIZE, GLOBAL_MATERIALS};
        let (base, target) = (Self::block(export)?, Self::block(level)?);
        if target.count == 1 && base.count > 1 && string_at(target, 0).as_deref() == Some("default_material") {
            let mut node = target.clone();
            node.bytes.extend_from_slice(&base.bytes[SIZE..]);
            for (at, field) in &base.fields {
                if (*at as usize) < SIZE {
                    continue;
                }
                // Node and resource indices belong to the export tree.
                if *at as usize >= base.bytes.len() || !matches!(field, Value::String(_) | Value::Ref(_)) {
                    return Err(format!("invalid exported material field at {at:#x}"));
                }
                node.fields.push((*at, field.clone()));
            }
            node.count = base.count;
            set_child(level, 0, GLOBAL_MATERIALS as u32, node);
            prune(level);
        }
        Self::between(export, level)
    }

    fn block(t: &Tree) -> Result<&Node, String> {
        use h1_convert::materials::{GLOBAL_MATERIAL_SIZE as SIZE, GLOBAL_MATERIALS};
        let node = child(t, 0, GLOBAL_MATERIALS as u32)
            .and_then(|i| t.nodes.get(i))
            .ok_or("the globals have no materials block")?;
        if node.size as usize != SIZE || node.bytes.len() != node.count as usize * SIZE {
            return Err("invalid globals materials block".into());
        }
        Ok(node)
    }

    fn between(export: &Tree, level: &Tree) -> Result<Option<Self>, String> {
        use h1_convert::materials::GLOBAL_MATERIAL_SIZE as SIZE;
        let (base, target) = (Self::block(export)?, Self::block(level)?);
        let (exported, native) = (base.count as usize, target.count as usize);
        if exported == 0 || native < exported {
            return Err(format!("expected {exported} exported materials at the start of {native} level materials"));
        }
        for i in 0..exported {
            let name = string_at(base, i * SIZE);
            if name.is_none() || name != string_at(target, i * SIZE) {
                return Err(format!("level material {i} differs from the exported multiplayer globals"));
            }
        }
        Ok((exported != native).then_some(Self { exported, native }))
    }

    /// Only fields containing global material numbers. Shape, surface
    /// and render material indices address local palettes.
    pub(crate) fn apply(self, tag: &mut tags::repo::LooseTag, count: usize) -> Result<(), String> {
        if !level_store::key::Game::Halo3.owns(&tag.key) {
            return Ok(());
        }
        let tags::repo::Body::Tree(t) = &mut tag.body else { return Ok(()) };
        let patch = |t: &mut Tree, node: usize, stride: Option<usize>, fields: &[usize]| -> Result<(), String> {
            let n = t.nodes.get_mut(node).ok_or("missing material reference block")?;
            let size = n.size as usize;
            if size == 0 || stride.is_some_and(|s| size != s) || n.bytes.len() != size * n.count as usize {
                return Err("invalid material reference block".into());
            }
            for row in n.bytes.chunks_exact_mut(size) {
                for &at in fields {
                    let v = row.get_mut(at..at + 2).ok_or("truncated global material index")?;
                    let index = i16::from_le_bytes([v[0], v[1]]);
                    if index == -1 || (index >= 0 && (index as usize) < self.exported) {
                        continue;
                    }
                    if index < 0 || index as usize >= self.exported + count {
                        return Err(format!("global material index {index} is outside the exported materials"));
                    }
                    let new = i16::try_from(self.native + index as usize - self.exported)
                        .map_err(|_| "global material index exceeds i16")?;
                    v.copy_from_slice(&new.to_le_bytes());
                }
            }
            Ok(())
        };
        let block = |t: &mut Tree, at, size, fields: &[usize]| {
            if let Some(i) = child(t, 0, at) {
                patch(t, i, Some(size), fields)?;
            }
            Ok::<_, String>(())
        };
        match &tag.key.group.0 {
            b"sbsp" => block(t, 0xc, 0x14, &[0x8])?,
            b"hlmt" => {
                block(t, 0x58, 0x14, &[0x10])?;
                block(t, 0x60, 0xf8, &[0xcc, 0xce])?;
            }
            b"vehi" => block(t, 0x2f0, 0x4c, &[0x40])?,
            b"bipd" => patch(t, 0, None, &[0x280, 0x282])?,
            b"crea" => patch(t, 0, None, &[0xf0, 0xf2])?,
            b"proj" => block(t, 0x19c, 0x58, &[0x10])?,
            b"foot" => {
                if let Some(i) = child(t, 0, 0) {
                    let effects = t.nodes.get(i).ok_or("missing material effects block")?;
                    if effects.size != 0x18 || effects.bytes.len() != effects.count as usize * 0x18 {
                        return Err("invalid material effects block".into());
                    }
                    let rows: std::collections::BTreeSet<_> = effects.fields.iter().filter_map(|(at, field)| {
                        match field {
                            Value::Block(n) if matches!(at % 0x18, 8 | 0x10) => Some(*n as usize),
                            _ => None,
                        }
                    }).collect();
                    for row in rows {
                        patch(t, row, Some(0x18), &[0x14])?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// The global material names of `globals` (`matg +0x150`), in order: the
/// table every converted `proj` response and `foot` effect is resolved
/// against ([`resolve_material_names`]).
pub(crate) fn material_names(globals: &Tree) -> Result<Vec<String>, String> {
    use h1_convert::materials::GLOBAL_MATERIAL_SIZE as SIZE;
    let node = MaterialRemap::block(globals)?;
    (0..node.count as usize)
        .map(|i| string_at(node, i * SIZE).ok_or_else(|| format!("global material {i} has no name")))
        .collect()
}

/// Gives every material response of a `proj` and every material effect and
/// sound of a `foot` the index of its named material among `names`, the
/// built globals' materials. A converted tag holds the name and an index
/// made against the table its conversion read (a campaign or a multiplayer
/// gameplay template, a Halo 3 map's own tail); the name is the identity,
/// so the index is made again for the table the level carries, whatever the
/// gameplay axis. A Halo 3 tag takes the last element of a name (its own
/// ported material), any other the first. Rows with no name keep their
/// index (`-1`, the default row). A name the table lacks is an error.
/// Returns how many indices changed.
pub(crate) fn resolve_material_names(tag: &mut tags::repo::LooseTag, names: &[String]) -> Result<usize, String> {
    let group = tag.key.group.0;
    if group != *b"proj" && group != *b"foot" {
        return Ok(0);
    }
    // Tags authored in the native format already use the native table.
    if level_store::key::Game::of_key(&tag.key)
        .is_none_or(|game| game.format() == tags::repo::TagFormat::Halo2)
    {
        return Ok(0);
    }
    let last = level_store::key::Game::Halo3.owns(&tag.key);
    let key = tag.key.clone();
    let tags::repo::Body::Tree(t) = &mut tag.body else { return Ok(0) };
    let mut changed = 0;
    let mut fix = |t: &mut Tree, node: usize, size: usize, name_at: usize, index_at: usize| -> Result<(), String> {
        let n = t.nodes.get_mut(node).ok_or("missing material reference block")?;
        if size == 0 || n.size as usize != size || n.bytes.len() != size * n.count as usize {
            return Err("invalid material reference block".into());
        }
        for row in 0..n.count as usize {
            let Some(name) = string_at(n, row * size + name_at).filter(|s| !s.is_empty()) else { continue };
            let found = if last { names.iter().rposition(|g| *g == name) } else { names.iter().position(|g| *g == name) };
            let index = found
                .and_then(|i| i16::try_from(i).ok())
                .ok_or_else(|| format!("{key}: material {name:?} is not one of the level's {} global materials", names.len()))?;
            let at = row * size + index_at;
            let v = n.bytes.get_mut(at..at + 2).ok_or("truncated global material index")?;
            if v != index.to_le_bytes() {
                v.copy_from_slice(&index.to_le_bytes());
                changed += 1;
            }
        }
        Ok(())
    };
    if group == *b"proj" {
        if let Some(i) = child(t, 0, 0x19c) {
            fix(t, i, 0x58, 0xc, 0x10)?;
        }
    } else if let Some(i) = child(t, 0, 0) {
        let effects = t.nodes.get(i).ok_or("missing material effects block")?;
        let rows: std::collections::BTreeSet<usize> = effects
            .fields
            .iter()
            .filter_map(|(at, field)| match field {
                Value::Block(n) if matches!(at % 0x18, 8 | 0x10) => Some(*n as usize),
                _ => None,
            })
            .collect();
        for row in rows {
            fix(t, row, 0x18, 0x10, 0x14)?;
        }
    }
    Ok(changed)
}

/// Appends a global materials sheet's elements (`h1_convert::materials::sheet`;
/// docs/games/h3/geometry.md, "Global materials") to the globals' materials
/// block (`matg +0x150`, `0xb4` each). Sheet element `k` becomes element
/// `N + k`, `N` the globals' count. The sheet records the export index.
/// Each new element is a copy of the globals' element its alias
/// names, under the sheet's name; with `port`, the sheet's parent, armor
/// names, friction, restitution, density, sweeteners and inheritance flags
/// replace the copy's (Halo 3's own values). The extension stays in the
/// sheet: the engine strides the block by `0xb4`. Returns how many were
/// appended.
pub fn append_materials(matg: &mut Tree, sheet: &Tree, port: bool) -> Result<usize, String> {
    append_for_level(matg, sheet, port, None)
}

pub(crate) fn append_for_level(
    matg: &mut Tree,
    sheet: &Tree,
    port: bool,
    remap: Option<MaterialRemap>,
) -> Result<usize, String> {
    use h1_convert::materials::{GLOBAL_MATERIAL_SIZE as SIZE, GLOBAL_MATERIALS, sheet as x};
    let at = GLOBAL_MATERIALS as u32;
    let Some(sn) = child(sheet, 0, at) else {
        return Ok(0);
    };
    let src = sheet.nodes.get(sn).ok_or("missing materials sheet block")?;
    if src.size as usize != x::ELEMENT {
        return Err(format!("the materials sheet's elements are {:#x} bytes, not {:#x}", src.size, x::ELEMENT));
    }
    let Some(m) = child(matg, 0, at) else {
        return Err("the globals have no materials block".into());
    };
    let mut node = matg.nodes.get(m).ok_or("missing globals materials block")?.clone();
    if node.size as usize != SIZE {
        return Err(format!("the globals' materials are {:#x} bytes each, not {SIZE:#x}", node.size));
    }
    let n = node.count as usize;
    let exported = remap.map_or(n, |r| r.exported);
    if remap.is_some_and(|r| r.native != n) || n + src.count as usize > i16::MAX as usize {
        return Err(format!("invalid number of materials: {n} native and {} imported", src.count));
    }
    if src.bytes.len() != src.count as usize * x::ELEMENT || node.bytes.len() != n * SIZE {
        return Err("invalid materials block length".into());
    }
    let names: Vec<Option<String>> = (0..exported).map(|i| string_at(&node, i * SIZE + x::NAME)).collect();
    for k in 0..src.count as usize {
        let e = k * x::ELEMENT;
        let name = string_at(src, e + x::NAME).unwrap_or_default();
        let index = i16::from_le_bytes([src.bytes[e + x::INDEX], src.bytes[e + x::INDEX + 1]]);
        let original = i16::from_le_bytes([src.bytes[e + x::HALO3_INDEX], src.bytes[e + x::HALO3_INDEX + 1]]);
        if original < 0 || original as usize != k {
            return Err(format!("materials sheet element {k} ({name}) has Halo 3 index {original}"));
        }
        if index < 0 || index as usize != exported + k {
            return Err(format!(
                "materials sheet element {k} ({name}) is for element {index}, and the export expects {exported} materials before the sheet"
            ));
        }
        let alias = string_at(src, e + x::ALIAS).ok_or_else(|| format!("materials sheet element {k} ({name}) names no alias"))?;
        let from = names
            .iter()
            .position(|g| g.as_deref() == Some(alias.as_str()))
            .ok_or_else(|| format!("{name}: its alias {alias} is not one of the globals' materials"))?;
        let (lo, hi) = (from * SIZE, (from + 1) * SIZE);
        let mut bytes = node.bytes[lo..hi].to_vec();
        let mut fields: Vec<(u32, Value)> = node
            .fields
            .iter()
            .filter(|(o, _)| (lo..hi).contains(&(*o as usize)))
            .map(|(o, v)| (*o - lo as u32, v.clone()))
            .collect();
        let set_field = |fields: &mut Vec<(u32, Value)>, off: usize, v: Option<Value>| {
            fields.retain(|(o, _)| *o as usize != off);
            if let Some(v) = v {
                fields.push((off as u32, v));
            }
        };
        set_field(&mut fields, x::NAME, (!name.is_empty()).then(|| Value::String(name.clone())));
        if port {
            for off in [x::PARENT_NAME, x::GENERAL_ARMOR, x::SPECIFIC_ARMOR] {
                bytes[off..off + 4].fill(0);
                set_field(&mut fields, off, field_at(src, e + off));
            }
            bytes[x::FRICTION..x::DENSITY + 4].copy_from_slice(&src.bytes[e + x::FRICTION..e + x::DENSITY + 4]);
            for i in 0..x::SWEETENER_COUNT {
                let o = x::SWEETENERS + 8 * i;
                bytes[o..o + 8].copy_from_slice(&src.bytes[e + o..e + o + 8]);
                set_field(&mut fields, o + 4, field_at(src, e + o + 4));
            }
            bytes[x::INHERITANCE..x::INHERITANCE + 4].copy_from_slice(&src.bytes[e + x::INHERITANCE..e + x::INHERITANCE + 4]);
        }
        fields.sort_by_key(|(o, _)| *o);
        let base = (n + k) * SIZE;
        node.bytes.extend_from_slice(&bytes);
        node.fields.extend(fields.into_iter().map(|(o, v)| (o + base as u32, v)));
        node.count += 1;
    }
    let appended = node.count as usize - n;
    set_child(matg, 0, at, node);
    prune(matg);
    Ok(appended)
}

/// The globals' damage table (`matg +0xd0`, `0x8` an element): each
/// element's damage groups (`+0x0`, `0xc` apiece: a name and its armour
/// modifiers at `+0x4`, `0x8` apiece: a name and a multiplier at `+0x4`).
pub const DAMAGE_TABLE: u32 = 0xd0;
const DAMAGE_GROUP_SIZE: usize = 0xc;
const ARMOR_MODIFIER_SIZE: usize = 0x8;

/// One damage group: its name and each armour name's multiplier.
type Group = (String, Vec<(String, f32)>);

/// The damage groups of element 0 of the damage table of `tree`; none when
/// the table or its first element's list is empty.
fn damage_groups(tree: &Tree) -> Option<(usize, Vec<Group>)> {
    let table = child(tree, 0, DAMAGE_TABLE)?;
    let Some(g) = child(tree, table, 0) else {
        return Some((table, Vec::new()));
    };
    let node = &tree.nodes[g];
    let mut out = Vec::new();
    for i in 0..node.count as usize {
        let at = i * DAMAGE_GROUP_SIZE;
        let name = string_at(node, at).unwrap_or_default();
        let mut modifiers = Vec::new();
        if let Some(m) = child(tree, g, (at + 4) as u32) {
            let m = &tree.nodes[m];
            for k in 0..m.count as usize {
                let e = k * ARMOR_MODIFIER_SIZE;
                modifiers.push((string_at(m, e).unwrap_or_default(), f32_at(m, e + 4)));
            }
        }
        out.push((name, modifiers));
    }
    Some((table, out))
}

/// Merges the damage table of a Halo 3 globals sheet
/// (`h3_convert::player_globals`, its `damage_table` in Halo 2's layout)
/// into the build's globals `matg`, element 0 with element 0: a group the
/// build lacks is added, and a group of a name both hold takes the
/// sheet's multiplier for each armour name the sheet lists, keeping the
/// build's others. Halo 2's own damage (`d9110`, `d8cb0`, the lookup
/// `d5bc0`) then reads Halo 3's modifiers for Halo 3's damage and armour
/// names (docs/games/h3/bipeds.md, "Shields and damage"). The build lays
/// both lists out in string-ID order (`tag_repo_build::build`,
/// `sort_damage_table`). Returns how many groups the sheet gave; an error
/// when the build's globals have no damage table.
pub fn merge_damage_table(matg: &mut Tree, sheet: &Tree) -> Result<usize, String> {
    let Some((_, from)) = damage_groups(sheet) else {
        return Ok(0);
    };
    if from.is_empty() {
        return Ok(0);
    }
    let Some((table, mut groups)) = damage_groups(matg) else {
        return Err("the globals have no damage table".into());
    };
    if tree_count(matg, table) == 0 {
        return Err("the globals' damage table has no element".into());
    }
    for (name, modifiers) in &from {
        match groups.iter_mut().find(|(g, _)| g == name) {
            Some((_, have)) => {
                for (armor, k) in modifiers {
                    match have.iter_mut().find(|(a, _)| a == armor) {
                        Some(m) => m.1 = *k,
                        None => have.push((armor.clone(), *k)),
                    }
                }
            }
            None => groups.push((name.clone(), modifiers.clone())),
        }
    }

    // The new lists: each group's modifiers first, then the groups.
    let mut node = Node {
        bytes: vec![0; groups.len() * DAMAGE_GROUP_SIZE],
        count: groups.len() as u32,
        size: DAMAGE_GROUP_SIZE as u32,
        align: 4,
        fields: Vec::new(),
    };
    for (i, (name, modifiers)) in groups.iter().enumerate() {
        let at = i * DAMAGE_GROUP_SIZE;
        if !name.is_empty() {
            node.fields.push((at as u32, Value::String(name.clone())));
        }
        if modifiers.is_empty() {
            continue;
        }
        let mut m = Node {
            bytes: vec![0; modifiers.len() * ARMOR_MODIFIER_SIZE],
            count: modifiers.len() as u32,
            size: ARMOR_MODIFIER_SIZE as u32,
            align: 16,
            fields: Vec::new(),
        };
        for (k, (armor, multiplier)) in modifiers.iter().enumerate() {
            let e = k * ARMOR_MODIFIER_SIZE;
            if !armor.is_empty() {
                m.fields.push((e as u32, Value::String(armor.clone())));
            }
            put_f32(&mut m, e + 4, *multiplier);
        }
        node.bytes[at + 4..at + 8].copy_from_slice(&m.count.to_le_bytes());
        let c = matg.nodes.len() as u32;
        matg.nodes.push(m);
        node.fields.push(((at + 4) as u32, Value::Block(c)));
    }
    set_child(matg, table, 0, node);
    prune(matg);
    Ok(from.len())
}

/// The extension's grenade block (`h3_grenades`, slots 2 and 3), its
/// element size and the offsets of an element's three references (the
/// throwing effect, the pickup equipment, the projectile).
pub const H3_GRENADES: u32 = 0x2f4;
/// The extension's biped movement table block (`h3_biped_movement`).
pub const H3_MOVEMENT: usize = 0x2fc;
pub const H3_GRENADE_SIZE: usize = 0x1c;
pub const H3_GRENADE_REFS: [usize; 3] = [0x4, 0xc, 0x14];

/// Where the globals' engine extension starts (`matg.txt`: a retail `matg`
/// ends here; the signature word is the first word of the extension).
pub const EXTENSION: usize = 0x284;

/// Copies the extension area of the player globals sheet (`sheet`,
/// `h3_convert::player_globals`) into the build's globals `matg`, and gives
/// the globals the sheet's format: the player information, the falling
/// damage effects, the grenade slots past Halo 2's and the biped movement
/// table a registered movement step reads from the match's globals
/// (docs/games/h3/bipeds.md, "The engine host"). The sheet's own blocks
/// come with it. Returns the bytes of extension copied; an error when the
/// sheet has no extension, is in Halo 2's format, or holds a field this
/// copy does not move.
pub fn copy_extension(matg: &mut Tree, sheet: &Tree) -> Result<usize, String> {
    let nodes = matg.nodes.len();
    let done = copy_extension_in(matg, sheet);
    if done.is_err() {
        // Nothing of a refused copy stays: its blocks are the last nodes.
        matg.nodes.truncate(nodes);
    }
    done
}

fn copy_extension_in(matg: &mut Tree, sheet: &Tree) -> Result<usize, String> {
    let from = sheet.nodes.first().ok_or("the sheet has no root")?;
    let end = from.bytes.len();
    if end <= EXTENSION + 4 || from.bytes[EXTENSION..EXTENSION + 4] != tags::defs::EXTENSION_SIGNATURE.to_le_bytes() {
        return Err(format!("the sheet has no extension area (its root is {end:#x} bytes, no signature at {EXTENSION:#x})"));
    }
    // The movement table is the last of the extension (`0x2fc`, 8 bytes): a
    // sheet whose root ends before it, or holds no element, is of an older
    // conversion, and the game would read the table past the globals' end.
    let table = from.fields.iter().find_map(|(at, v)| match v {
        Value::Block(c) if *at as usize == H3_MOVEMENT => Some(*c as usize),
        _ => None,
    });
    if end < H3_MOVEMENT + 8 || table.is_none_or(|c| sheet.nodes.get(c).is_none_or(|n| n.count == 0)) {
        return Err(format!(
            "the sheet has no biped movement table (its root is {end:#x} bytes; the table is a block at {H3_MOVEMENT:#x}): \
             it is of an older conversion than the engine reads, so import Halo 3 again"
        ));
    }
    if sheet.format == tags::repo::TagFormat::Halo2 {
        return Err("the sheet is in Halo 2's format: it has no other game's numbers to give".into());
    }
    if matg.nodes.is_empty() {
        return Err("the globals have no root".into());
    }
    // The sheet's blocks of the extension, onto the build's nodes.
    let mut mapped: Vec<(u32, Value)> = Vec::new();
    let mut seen = std::collections::BTreeMap::new();
    for (at, v) in from.fields.iter().filter(|(at, _)| *at as usize >= EXTENSION) {
        let value = match v {
            Value::Ref(k) => Value::Ref(k.clone()),
            Value::Block(c) => Value::Block(import(matg, sheet, *c as usize, &mut seen)? as u32),
            other => return Err(format!("the extension holds {other:?} at {at:#x}, which is not copied")),
        };
        mapped.push((*at, value));
    }
    let root = &mut matg.nodes[0];
    if root.bytes.len() < end {
        root.bytes.resize(end, 0);
        root.size = end as u32;
    }
    root.bytes[EXTENSION..end].copy_from_slice(&from.bytes[EXTENSION..end]);
    root.fields.retain(|(at, _)| (*at as usize) < EXTENSION);
    root.fields.extend(mapped);
    root.fields.sort_by_key(|f| f.0);
    matg.format = sheet.format;
    Ok(end - EXTENSION)
}

/// Node `at` of `sheet` and the blocks below it, appended to `into`; the
/// new node's index. A raw resource or data a node names is an error: the
/// copy moves none.
fn import(
    into: &mut Tree,
    sheet: &Tree,
    at: usize,
    seen: &mut std::collections::BTreeMap<usize, usize>,
) -> Result<usize, String> {
    if let Some(n) = seen.get(&at) {
        return Ok(*n);
    }
    let mut node = sheet.nodes.get(at).ok_or_else(|| format!("the sheet's node {at} is missing"))?.clone();
    for (off, v) in &mut node.fields {
        match v {
            Value::Ref(_) => {}
            Value::Block(c) => *c = import(into, sheet, *c as usize, seen)? as u32,
            other => return Err(format!("a node of the extension holds {other:?} at {off:#x}, which is not copied")),
        }
    }
    let n = into.nodes.len();
    into.nodes.push(node);
    seen.insert(at, n);
    Ok(n)
}

fn tree_count(tree: &Tree, node: usize) -> u32 {
    tree.nodes.get(node).map_or(0, |n| n.count)
}

#[cfg(test)]
#[path = "sandbox_globals_tests.rs"]
mod tests;
