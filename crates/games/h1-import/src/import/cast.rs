//! CE-detail versions of the installed Halo 2 Brute and Drone.
//! Both keep the source skeleton, region order and authored UV layouts.
//! See docs/games/h1/ai/ai-conversion.md.

mod surfaces;

use std::collections::BTreeSet;

use anyhow::{Context, Result, bail, ensure};
use h1_assets::models::{SELF_ID, cast};
use h1_convert::model_rig::{block, field, name, preserve_rig, regions};
use h1_store::{Built, Outcome, Refs, Source, Store, key};
use map::FourCC;
#[cfg(test)]
use tags::repo::Node;
use tags::repo::{Body, LooseTag, TagFormat, TagKey, TagSource, Tree, Value};

use super::{Counts, LEVEL_CONVERTER};

const MODE: FourCC = FourCC(*b"mode");
const HLMT: FourCC = FourCC(*b"hlmt");
const BIPD: FourCC = FourCC(*b"bipd");
const SHAD: FourCC = FourCC(*b"shad");
const BITM: FourCC = FourCC(*b"bitm");
const PREDICTIONS: u32 = 0xb4;

// Missing inputs are expected in a partial extraction. A malformed
// resource or a store write failure still stops the import.
#[derive(Debug)]
struct MissingTag(TagKey);

impl std::fmt::Display for MissingTag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "missing gameplay tag {}", self.0)
    }
}

fn read(repo: &mut dyn TagSource, key: &TagKey) -> Result<LooseTag> {
    let tag = repo.read(key)?.with_context(|| MissingTag(key.clone()))?;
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

fn render_model(
    repo: &mut dyn TagSource,
    role: &str,
    source: &LooseTag,
    key: TagKey,
    slots: &[TagKey],
) -> Result<Built> {
    let tree = source.tree().context("missing render model tree")?;
    let rig = h1_convert::model_rig::read(source)?;
    let mut refs = Refs::new();
    let shaders = slots.iter().map(|s| refs.id(s)).collect();
    let mesh = cast::build(repo, source, role, &key.path, &rig, shaders)?;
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

fn build(
    repo: &mut dyn TagSource,
    role: &str,
    plate_cube: Option<&TagKey>,
) -> Result<(Vec<Built>, LooseTag)> {
    let src = |group| TagKey::new(group, format!(r"objects\characters\{role}\{role}"));
    let dst = |group| key::key(group, &format!(r"characters\{role}\{role}"));
    let original = read(repo, &src(MODE))?;
    let (mut assets, shaders) = surfaces::materials(repo, role, &original, plate_cube)?;
    let mode = render_model(repo, role, &original, dst(MODE)?, &shaders)?;
    // mode.templates only lists *external* keys, so take predictions
    // from the actual CE shaders, including their fixed sampler maps.
    let bitmaps = assets
        .iter()
        .filter(|asset| asset.tag.key.group == SHAD)
        .flat_map(|asset| asset.tag.references())
        .filter(|k| k.group == BITM)
        .collect();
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
    assets.push(mode);
    assets.push(Built {
        tag: model,
        templates,
        raws: vec![],
    });
    // Verify shader inputs before publishing anything for this role.
    let templates: BTreeSet<_> = assets
        .iter()
        .filter(|asset| asset.tag.key.group == SHAD)
        .flat_map(|asset| &asset.templates)
        .collect();
    for key in templates {
        read(repo, key)?;
    }
    Ok((assets, biped))
}

/// What [`install`] did: the keys, and which of the two are new or changed,
/// by the name a person reads.
#[derive(Debug, Default)]
pub(super) struct Installed {
    pub(super) counts: Counts,
    pub(super) added: Vec<&'static str>,
    pub(super) updated: Vec<&'static str>,
}

pub(super) fn install(
    repo: &mut dyn TagSource,
    store: &mut Store,
    source: &Source,
    say: &mut dyn FnMut(String),
) -> Result<Installed> {
    let mut done = Installed::default();
    // A partial import without Elite assets uses matte plates.
    let cube = key::key(BITM, r"characters\elite\bitmaps\cubemap dark gray")?;
    let plate_cube = store.keys().any(|k| k == &cube).then_some(&cube);
    for (role, name) in [("brute", "the Brute"), ("bugger", "the Drone")] {
        // A later level can supply the Elite cube without changing the
        // importer version. Promote the reflective shader to the main
        // file in that case, even if a matte copy is already installed.
        let version = LEVEL_CONVERTER * 2 + u32::from(role == "brute" && plate_cube.is_some());
        let (assets, biped) = match build(repo, role, plate_cube) {
            Ok(pair) => pair,
            Err(e) if e.is::<MissingTag>() => {
                say(format!("CE {role} not generated: {e:#}"));
                continue;
            }
            Err(e) => return Err(e.context(format!("building CE {role}"))),
        };
        let first = store.entries(&biped.key).is_empty();
        let mut counts = Counts::default();
        // The sandbox selects these by key without a level's variants file.
        let mut record = |key: &TagKey, out: Outcome| -> Result<()> {
            ensure!(
                matches!(out, Outcome::New | Outcome::Reused { variant: None }),
                "generated {key} is not the main file"
            );
            counts.add(&out);
            Ok(())
        };
        for built in &assets {
            record(
                &built.tag.key,
                store.put_generated_built(source, version, built)?,
            )?;
        }
        record(
            &biped.key,
            store.put_generated_halo2_biped(source, version, &biped)?,
        )?;
        if counts.new > 0 {
            if first { &mut done.added } else { &mut done.updated }.push(name);
        }
        done.counts.plus(&counts);
    }
    Ok(done)
}

#[cfg(test)]
#[path = "cast_tests.rs"]
mod tests;
