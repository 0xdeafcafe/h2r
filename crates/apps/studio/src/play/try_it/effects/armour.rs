//! Dress only the player in the temporary range. A vehicle or weapon may
//! name the same model, render model or shader. Give the player private
//! references down that chain and keep the original geometry resources.

use std::collections::HashMap;

use anyhow::{Context, Result, bail, ensure};
use content_kit::stage::kit::{BIPD, BITM, MODE, SHAD};
use content_kit::stage::map::child;
use content_kit::stage::texture::Image;
use h1_convert::shad::{self, Bound, Library, Role, TEX_BUMP};
use map::FourCC;
use tags::repo::{Body, LooseTag, Node, TagFormat, TagKey, TagSource, Tree, Value};

use super::Layer;

mod edges;
mod finish;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) use tests::add_player;

// Loose references sit at the datum word, four bytes into a tag reference.
// See app/in_hands.rs and tag-defs-data/defs/{matg,obje,hlmt,mode}.txt.
const PLAYERS: u32 = 0x138;
const UNIT: u32 = 0xb4;
const HANDS: u32 = 4;
const MODEL: u32 = 0x38;
const HLMT: FourCC = FourCC(*b"hlmt");
const RENDER: u32 = 4;
const MATERIALS: u32 = 0x60;
const SHADER: u32 = 0xc;

pub(super) fn install(
    layer: &mut Layer<'_>,
    globals: &TagKey,
    biped: &str,
    subject: &TagKey,
) -> Result<()> {
    let player = TagKey::new(BIPD, biped);
    let mut matg = read(layer, globals)?;
    let Some(rows) = block(&mut matg, PLAYERS, 0xbc)? else { return Ok(()) };
    let mut shaders = HashMap::new();
    let mut hands = HashMap::<TagKey, TagKey>::new();
    let mut matched = false;
    for i in 0..rows.count {
        let start = i * rows.size;
        if reference(rows, start + UNIT) != Some(&player) {
            continue;
        }
        matched = true;
        // Never follow first_person_body, a weapon's first_person block,
        // or the arms of a different representation sharing this model.
        let Some(arms) = reference_mut(rows, start + HANDS, MODE) else { continue };
        if let Some(copy) = hands.get(arms) {
            arms.clone_from(copy);
        } else {
            let copy = dress(layer, arms, &format!("hands_{i}"), &mut shaders)?;
            hands.insert(arms.clone(), copy.clone());
            *arms = copy;
        }
    }
    if !hands.is_empty() {
        layer.put(LooseTag { key: globals.clone(), body: Body::Tree(matg) });
    }
    // A damage trial may place this exact biped as the target. Its live
    // writes address the original tag, so leave that tag alone.
    if matched && &player != subject {
        let mut unit = read(layer, &player)?;
        let model = reference_mut(&mut unit.nodes[0], MODEL, HLMT).context("The player has no model")?;
        let mut object = read(layer, model)?;
        let render = reference_mut(&mut object.nodes[0], RENDER, MODE).context("The player has no render model")?;
        *render = dress(layer, render, "body", &mut shaders)?;
        *model = private(layer, HLMT, "body")?;
        layer.put(LooseTag { key: model.clone(), body: Body::Tree(object) });
        layer.put(LooseTag { key: player, body: Body::Tree(unit) });
    }
    // Both models can use the same atlas. Compress it once with the
    // edges of every part that uses it.
    for (target, picture) in shaders.into_values() {
        let bitmap = TagKey::new(BITM, target.path.clone());
        ensure!(layer.read(&bitmap)?.is_none(), "The level already uses {bitmap}");
        layer.bitmap(bitmap.clone(), &picture)?;
        layer.put(shader(target, &bitmap, &picture)?);
    }
    Ok(())
}

fn read(src: &mut dyn TagSource, key: &TagKey) -> Result<Tree> {
    let mut at = key.clone();
    for _ in 0..8 {
        match src.read(&at)?.with_context(|| format!("Missing {at}"))?.body {
            Body::Tree(tree) if !tree.nodes.is_empty() => return Ok(tree),
            Body::Alias { owner, offset: 0 } if owner.group == key.group => at = owner,
            _ => bail!("Cannot read {at} as a whole tag"),
        }
    }
    bail!("Circular alias for {key}")
}

fn private(src: &mut dyn TagSource, group: FourCC, name: &str) -> Result<TagKey> {
    let key = TagKey::new(group, format!(r"ick_range\armour\{name}"));
    ensure!(src.read(&key)?.is_none(), "The level already uses {key}");
    Ok(key)
}

fn block(tree: &mut Tree, offset: u32, stride: u32) -> Result<Option<&mut Node>> {
    let Some(index) = child(tree, 0, offset) else { return Ok(None) };
    let rows = tree.nodes.get_mut(index as usize).context("Missing tag block")?;
    ensure!(
        rows.size == stride && rows.count.checked_mul(stride).is_some_and(|n| n as usize == rows.bytes.len()),
        "Invalid block at {offset:#x}"
    );
    Ok(Some(rows))
}

fn reference(node: &Node, offset: u32) -> Option<&TagKey> {
    node.fields.iter().find_map(|(at, v)| match v {
        Value::Ref(k) if *at == offset => Some(k),
        _ => None,
    })
}

fn reference_mut(node: &mut Node, offset: u32, group: FourCC) -> Option<&mut TagKey> {
    node.fields.iter_mut().find_map(|(at, v)| match v {
        Value::Ref(k) if *at == offset && k.group == group => Some(k),
        _ => None,
    })
}

fn dress(
    layer: &mut Layer<'_>,
    mode: &TagKey,
    name: &str,
    shaders: &mut HashMap<TagKey, (TagKey, Image)>,
) -> Result<TagKey> {
    let tag = LooseTag { key: mode.clone(), body: Body::Tree(read(layer, mode)?) };
    let edges = edges::of(layer, &tag);
    let Body::Tree(mut tree) = tag.body else { unreachable!() };
    let Some(slots) = block(&mut tree, MATERIALS, 0x20)? else { return Ok(mode.clone()) };
    for i in 0..slots.count {
        // tags::model::material_shaders and native_first_person_load both
        // take material.shader. Leave old_shader and properties untouched.
        let Some(source) = reference_mut(slots, i * 0x20 + SHADER, SHAD) else { continue };
        if let Some((copy, picture)) = shaders.get_mut(source) {
            edges.draw(i, picture);
            source.clone_from(copy);
            continue;
        }
        let original = read(layer, source)?;
        // An emblem is an overlay on an extra set of faces. Making it
        // opaque would put a solid patch over the chest and shoulders.
        if reference(&original.nodes[0], 4).is_some_and(|k| k.path == shad::EMBLEM_STEM) {
            continue;
        }
        let name = format!("panel_{}", shaders.len());
        let target = private(layer, SHAD, &name)?;
        let mut picture = finish::paint(layer, &original, source);
        edges.draw(i, &mut picture);
        shaders.insert(source.clone(), (target.clone(), picture));
        *source = target;
    }
    let key = private(layer, MODE, name)?;
    own_geometry(&mut tree, &key);
    layer.put(LooseTag { key: key.clone(), body: Body::Tree(tree) });
    Ok(key)
}

/// Each section of a render model names the model it is of, and the game
/// stops on one that names another. No other field of it names a model
/// (tag-defs-data/defs/mode.txt).
fn own_geometry(tree: &mut Tree, key: &TagKey) {
    for (_, value) in tree.nodes.iter_mut().flat_map(|n| n.fields.iter_mut()) {
        if let Value::Ref(owner) = value && owner.group == MODE {
            owner.clone_from(key);
        }
    }
}

/// The opaque template and its neutral defaults are required by the range
/// itself (stage::kit::Facts). Its object passes keep the mesh normals and
/// avoid change colours, reflections and additive passes. Write both the
/// base parameter and the compiled table that tags_material actually binds.
fn shader(key: TagKey, bitmap: &TagKey, image: &Image) -> Result<LooseTag> {
    let mut refs = h1_store::Refs::new();
    let library = Library::for_store(&mut refs, &Default::default());
    let base = Bound {
        id: refs.id(bitmap),
        scale: [1.0; 2],
        lod_offset: shad::lod_offset(image.width as u16, image.height as u16),
    };
    let root = library.build(&TEX_BUMP, &HashMap::from([(Role::Base, base)]))?;
    let mut built = h1_store::Built::new(key, &root, &[], None, &refs, None)?;
    let Body::Tree(tree) = &mut built.tag.body else { bail!("Expected a shader tree") };
    tree.format = TagFormat::Halo2;
    Ok(built.tag)
}
