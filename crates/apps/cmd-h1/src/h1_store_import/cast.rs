//! Original CE bodies on the stock gameplay rigs. The shared tag index
//! provides the skeleton and simulation, independent of the level being
//! imported. See docs/games/h1/ai/ai-conversion.md.

use std::collections::BTreeSet;

use anyhow::{Context, Result, bail, ensure};
use h1_assets::models::{SELF_ID, cast, h1};
use h1_store::{Built, Outcome, Refs, Source, Store, key};
use map::FourCC;
use tags::bytes::f32_at;
use tags::repo::{Body, LooseTag, Node, TagFormat, TagKey, TagSource, Tree, Value};

use super::{Counts, LEVEL_CONVERTER};

const MODE: FourCC = FourCC(*b"mode");
const HLMT: FourCC = FourCC(*b"hlmt");
const BIPD: FourCC = FourCC(*b"bipd");
const BITM: FourCC = FourCC(*b"bitm");
const PREDICTIONS: u32 = 0xb4;

fn read(repo: &mut dyn TagSource, key: &TagKey) -> Result<LooseTag> {
    let tag = repo
        .read(key)?
        .with_context(|| format!("missing gameplay tag {key}"))?;
    ensure!(
        tag.format() == TagFormat::Halo2,
        "expected a native Halo 2 tag at {key}"
    );
    Ok(tag)
}

fn tree_mut(tag: &mut LooseTag) -> Result<&mut Tree> {
    let Body::Tree(t) = &mut tag.body else {
        bail!("{} is an alias", tag.key)
    };
    Ok(t)
}

fn field(n: &Node, offset: u32) -> Result<&Value> {
    n.fields
        .iter()
        .find(|(at, _)| *at == offset)
        .map(|(_, v)| v)
        .with_context(|| format!("missing field at {offset:#x}"))
}

fn block(t: &Tree, parent: usize, at: u32, size: u32) -> Result<usize> {
    let n = t.nodes.get(parent).context("missing parent block")?;
    let Value::Block(index) = field(n, at)? else {
        bail!("expected block at {at:#x}")
    };
    let index = *index as usize;
    let child = t.nodes.get(index).context("missing child block")?;
    ensure!(
        child.count > 0
            && child.size == size
            && child.bytes.len() == child.count as usize * size as usize,
        "invalid {size:#x}-byte block at {at:#x}"
    );
    Ok(index)
}

fn name(n: &Node, i: u32) -> Result<&str> {
    match field(n, i * n.size)? {
        Value::String(s) if !s.is_empty() => Ok(s),
        _ => bail!("missing name in record {i}"),
    }
}

// Variant and damage records in the model index these arrays by position.
// Only the render sections are supplied by the new mesh.
fn regions(t: &Tree) -> Result<Vec<h1::Region>> {
    let index = block(t, 0, 0x1c, 0x10)?;
    let groups = &t.nodes[index];
    let mut out = Vec::new();
    for i in 0..groups.count {
        let perms = &t.nodes[block(t, index, i * groups.size + 8, 0x10)?];
        let mut permutations = Vec::new();
        for j in 0..perms.count {
            permutations.push(h1::Permutation {
                name: name(perms, j)?.into(),
                flags: 0,
                lods: [-1; 5],
            });
        }
        out.push(h1::Region {
            name: name(groups, i)?.into(),
            permutations,
        });
    }
    Ok(out)
}

fn markers(t: &Tree) -> Result<Vec<h1::Marker>> {
    let index = block(t, 0, 0x58, 0xc)?;
    let groups = &t.nodes[index];
    let mut out = Vec::new();
    for i in 0..groups.count {
        let leaf = &t.nodes[block(t, index, i * groups.size + 4, 0x24)?];
        let instances = leaf
            .bytes
            .chunks_exact(0x24)
            .map(|b| h1::MarkerInstance {
                region: b[0] as i8,
                permutation: b[1] as i8,
                node: b[2] as i8,
                translation: std::array::from_fn(|k| f32_at(b, 4 + k * 4)),
                rotation: std::array::from_fn(|k| f32_at(b, 0x10 + k * 4)),
            })
            .collect();
        out.push(h1::Marker {
            name: name(groups, i)?.into(),
            instances,
        });
    }
    Ok(out)
}

// Preserve the original inverse bind matrices and marker filters, including
// the native (0,0) filter that CE conversion would turn into a wildcard.
// Only copy leaves. Parent indices belong to their respective loose trees.
fn preserve_rig(source: &Tree, target: &mut Tree) -> Result<()> {
    let src = block(source, 0, 0x48, 0x60)?;
    let dst = block(target, 0, 0x48, 0x60)?;
    ensure!(
        source.nodes[src].count == target.nodes[dst].count,
        "changed skeleton size"
    );
    target.nodes[dst] = source.nodes[src].clone();
    let a = block(source, 0, 0x58, 0xc)?;
    let b = block(target, 0, 0x58, 0xc)?;
    ensure!(
        source.nodes[a].count == target.nodes[b].count,
        "changed marker group count"
    );
    for i in 0..source.nodes[a].count {
        ensure!(
            name(&source.nodes[a], i)? == name(&target.nodes[b], i)?,
            "changed marker group {i}"
        );
        let src = block(source, a, i * 0xc + 4, 0x24)?;
        let dst = block(target, b, i * 0xc + 4, 0x24)?;
        ensure!(
            source.nodes[src].count == target.nodes[dst].count,
            "changed marker count in group {i}"
        );
        target.nodes[dst] = source.nodes[src].clone();
    }
    Ok(())
}

fn render_model(role: &str, source: &LooseTag, key: TagKey) -> Result<Built> {
    let tree = source.tree().context("missing render model tree")?;
    let rig = h1::Model {
        flags: 0,
        node_list_checksum: 0,
        lod_cutoffs: [0.; 5],
        base_map_scale: [1.; 2],
        markers: markers(tree)?,
        nodes: h1_convert::elite_arms::target::read(source).map_err(anyhow::Error::msg)?,
        regions: regions(tree)?,
        geometries: vec![],
        shaders: vec![],
    };
    let mut refs = Refs::new();
    let shaders = cast::shader_paths(role).map(|s| refs.id(&TagKey::new(FourCC(*b"shad"), s)));
    let mesh = cast::build(role, &key.path, &rig, shaders)?;
    let mut built = Built::new(key, &mesh.root, &mesh.raw, Some(SELF_ID), &refs, None)?;
    let target = tree_mut(&mut built.tag)?;
    ensure!(
        regions(target)? == rig.regions,
        "changed variant region or permutation order"
    );
    preserve_rig(tree, target)?;
    Ok(built)
}

fn redirect(tag: &mut LooseTag, at: u32, from: &TagKey, to: &TagKey) -> Result<()> {
    let t = tree_mut(tag)?;
    ensure!(
        t.raws.is_empty(),
        "unexpected resources on gameplay model or biped"
    );
    let root = t.nodes.first_mut().context("missing root")?;
    let (_, Value::Ref(key)) = root
        .fields
        .iter_mut()
        .find(|(offset, _)| *offset == at)
        .context("missing model link")?
    else {
        bail!("expected model link at {at:#x}")
    };
    ensure!(key == from, "expected {from} at {at:#x}, found {key}");
    *key = to.clone();
    Ok(())
}

// The object allocates matrices by hlmt node count, but the renderer
// indexes them in mode node order. A mismatched installation is unsafe.
fn check_skeleton(model: &Tree, render: &Tree) -> Result<()> {
    let a = &model.nodes[block(model, 0, 0x78, 0x5c)?];
    let b = &render.nodes[block(render, 0, 0x48, 0x60)?];
    ensure!(a.count == b.count, "different model and render node counts");
    for i in 0..a.count {
        ensure!(
            name(a, i)? == name(b, i)?,
            "different model and render node at {i}"
        );
    }
    Ok(())
}

// The authored Brute has no arm or leg guard surface for honor_off.
// A named permutation with six -1 sections is invalid for a live pick.
// Use the same absent-region pair as the minor's flag and shoulder armor.
// Keep the model's permutation tables intact for damage and state indices.
fn hide_bare_guards(model: &mut Tree, render: &Tree) -> Result<()> {
    let groups = block(render, 0, 0x1c, 0x10)?;
    let mut bare = BTreeSet::new();
    for i in 0..render.nodes[groups].count {
        let region = name(&render.nodes[groups], i)?;
        if !matches!(region, "hg_arm" | "hg_legs") {
            continue;
        }
        let perms = &render.nodes[block(render, groups, i * 0x10 + 8, 0x10)?];
        for (j, bytes) in perms.bytes.chunks_exact(0x10).enumerate() {
            if name(perms, j as u32)? == "honor_off" && bytes[4..] == [0xff; 12] {
                bare.insert(region);
            }
        }
    }
    let variants = block(model, 0, 0x50, 0x38)?;
    for i in 0..model.nodes[variants].count {
        let regions = block(model, variants, i * 0x38 + 0x14, 0x14)?;
        for j in 0..model.nodes[regions].count {
            if !bare.contains(name(&model.nodes[regions], j)?) {
                continue;
            }
            let picks = block(model, regions, j * 0x14 + 8, 0x20)?;
            // The two guards can share the same pick array.
            let node = &mut model.nodes[picks];
            for k in 0..node.count {
                let at = k * node.size;
                if matches!(field(node, at), Ok(Value::String(s)) if s == "honor_off") {
                    node.fields.retain(|(offset, _)| *offset != at);
                    node.bytes[at as usize..][..5].copy_from_slice(&[0, 0, 0, 0, 0xff]);
                }
            }
        }
    }
    Ok(())
}

// The biped's predicted_resources also names its model. Keeping the stock
// block would pull the old mesh into every level that loads this character.
fn predictions(t: &mut Tree, model: &TagKey, bitmaps: BTreeSet<TagKey>) -> Result<()> {
    let index = block(t, 0, PREDICTIONS, 8)?;
    let count = u32::try_from(bitmaps.len() + 1)?;
    let at = PREDICTIONS as usize;
    t.nodes[0]
        .bytes
        .get_mut(at..at + 4)
        .context("truncated biped")?
        .copy_from_slice(&count.to_le_bytes());
    let n = &mut t.nodes[index];
    n.count = count;
    n.bytes = vec![0; count as usize * 8];
    // Render model (2), all sections (-1), then bitmap (0), image 0.
    n.bytes[..4].copy_from_slice(&[2, 0, 0xff, 0xff]);
    n.fields = std::iter::once(model.clone())
        .chain(bitmaps)
        .enumerate()
        .map(|(i, k)| (i as u32 * 8 + 4, Value::Ref(k)))
        .collect();
    Ok(())
}

fn build(repo: &mut dyn TagSource, role: &str) -> Result<(Built, Built, LooseTag)> {
    let src = |group| TagKey::new(group, format!(r"objects\characters\{role}\{role}"));
    let dst = |group| key::key(group, &format!(r"characters\{role}\{role}"));
    let mode = render_model(role, &read(repo, &src(MODE))?, dst(MODE)?)?;
    let mut bitmaps = BTreeSet::new();
    for shader in &mode.templates {
        ensure!(
            shader.group == FourCC(*b"shad"),
            "unexpected model dependency {shader}"
        );
        bitmaps.extend(
            read(repo, shader)?
                .references()
                .into_iter()
                .filter(|k| k.group == BITM),
        );
    }
    let mut model = read(repo, &src(HLMT))?;
    let render = mode.tag.tree().context("missing render model tree")?;
    check_skeleton(model.tree().context("missing model tree")?, render)?;
    if role == "brute" {
        hide_bare_guards(tree_mut(&mut model)?, render)?;
    }
    model.key = dst(HLMT)?;
    redirect(&mut model, 4, &src(MODE), &mode.tag.key)?;
    let mut biped = read(repo, &src(BIPD))?;
    biped.key = dst(BIPD)?;
    redirect(&mut biped, 0x38, &src(HLMT), &model.key)?;
    predictions(tree_mut(&mut biped)?, &mode.tag.key, bitmaps)?;
    let templates = model
        .references()
        .into_iter()
        .filter(|k| !key::is_halo1(k))
        .collect();
    Ok((
        mode,
        Built {
            tag: model,
            templates,
            raws: vec![],
        },
        biped,
    ))
}

pub(super) fn install(
    repo: &mut dyn TagSource,
    store: &mut Store,
    source: &Source,
) -> Result<Counts> {
    let mut counts = Counts::default();
    for role in ["brute", "bugger"] {
        let (mode, model, biped) =
            build(repo, role).with_context(|| format!("building CE {role}"))?;
        // The sandbox selects these by key without a level's variants file.
        let mut record = |key: &TagKey, out: Outcome| -> Result<()> {
            ensure!(
                matches!(out, Outcome::New | Outcome::Reused { variant: None }),
                "generated {key} is not the main file"
            );
            counts.add(&out);
            Ok(())
        };
        for built in [&mode, &model] {
            record(
                &built.tag.key,
                store.put_generated_built(source, LEVEL_CONVERTER, built)?,
            )?;
        }
        record(
            &biped.key,
            store.put_generated_halo2_biped(source, LEVEL_CONVERTER, &biped)?,
        )?;
    }
    Ok(counts)
}

#[cfg(test)]
#[path = "cast_tests.rs"]
mod tests;
