//! A crimson finish on the CE plasma pistol. The new weapon keeps the
//! original simulation, animation graphs, HUD, gauge, effects and sounds.
//! Only the model, its two render models and their paint are private.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, bail, ensure};
use h1_store::{Built, LevelKind, Outcome, Source, SourceKind, Store, View, key};
use map::FourCC;
use tags::PixelFormat;
use tags::records::BitmapImage;
use tags::repo::{Body, Origin, TagKey, TagSource, Tree, Value, sha256};
use tags::wire::BinaryRecord;

use super::{Counts, LEVEL_CONVERTER};

const BASE: &str = r"halo1\weapons\plasma pistol\";
const BRUTE: &str = r"halo1\weapons\brute plasma pistol\";
const WEAP: FourCC = FourCC(*b"weap");
const MODE: FourCC = FourCC(*b"mode");
const BITM: FourCC = FourCC(*b"bitm");

// The finish depends on all three conversion stages. Each version only
// increases, so a change in any stage supersedes the generated main file.
const VERSION: u32 =
    LEVEL_CONVERTER + h1_assets::store::CONVERTER + h1_objects::to_store::CONVERTER;

fn original(group: FourCC, leaf: &str) -> TagKey {
    TagKey::new(group, format!("{BASE}{leaf}"))
}

// Match by group as well as path. The collision and animation tags share
// names with the models. Both the shader and the object's predictions
// can name reflection-masked copies of the shell and its low-detail card.
fn destination(k: &TagKey) -> Option<TagKey> {
    let leaf = k.path.strip_prefix(BASE)?;
    let name = match (&k.group.0, leaf) {
        (b"weap" | b"hlmt" | b"mode", "plasma pistol") => "brute plasma pistol",
        (b"mode", r"fp\fp") => leaf,
        (
            b"shad",
            r"shaders\pp dull" | r"shaders\pp shiney" | r"shaders\pp luminous" | r"shaders\pp lod",
        ) => leaf,
        (b"bitm", _)
            if [r"bitmaps\plasma pistol", r"bitmaps\plasma pistol_card"]
                .iter()
                .any(|base| {
                    leaf.strip_prefix(*base).is_some_and(|tail| {
                        tail.is_empty()
                            || tail.starts_with(r"\reflection_")
                            || tail.starts_with("_reflection_")
                    })
                }) =>
        {
            leaf
        }
        _ => return None,
    };
    Some(TagKey::new(k.group, format!("{BRUTE}{name}")))
}

// The authored shell is blue-violet. Use its blue excess to saturate the
// crimson lacquer while retaining neutral highlights, grips and warm trim.
fn crimson(rgb: u16) -> u16 {
    let (r, g, b) = (rgb >> 11, (rgb >> 5) & 63, rgb & 31);
    let paint = b.saturating_sub(r.max(g >> 1));
    if paint < 2 {
        return rgb;
    }
    let red = (b + paint).min(31);
    let green = g.saturating_sub(paint);
    (red << 11) | (green << 5) | (r + paint / 8)
}

// Transform the two RGB565 endpoints directly, across the entire mip
// chain. DXT3/5 retain the original alpha bytes (including reflection
// masks). DXT1 encodes transparency by the order of those endpoints.
fn finish(format: PixelFormat, bytes: &mut [u8]) -> Result<()> {
    let stride = match format {
        PixelFormat::Dxt1 => 8,
        PixelFormat::Dxt3 | PixelFormat::Dxt5 => 16,
        _ => bail!("unsupported CE plasma pistol finish format {format:?}"),
    };
    ensure!(
        !bytes.is_empty() && bytes.len().is_multiple_of(stride),
        "truncated pistol texture"
    );
    for block in bytes.chunks_exact_mut(stride) {
        let rgb = &mut block[stride - 8..];
        let a = u16::from_le_bytes([rgb[0], rgb[1]]);
        let b = u16::from_le_bytes([rgb[2], rgb[3]]);
        let (mut x, mut y) = (crimson(a), crimson(b));
        if format == PixelFormat::Dxt1 && (a > b) != (x > y) {
            if x == y {
                // An opaque four-colour block became one colour. No texel
                // may use selector 3, transparent in the equal-endpoint mode.
                rgb[4..].fill(0);
            } else {
                std::mem::swap(&mut x, &mut y);
                for codes in &mut rgb[4..] {
                    // Exchange 0 and 1. Only four-colour blocks exchange
                    // 2 and 3 too. In cutouts these are midpoint and clear.
                    *codes ^= if a > b { 0x55 } else { !(*codes >> 1) & 0x55 };
                }
            }
        }
        rgb[..2].copy_from_slice(&x.to_le_bytes());
        rgb[2..4].copy_from_slice(&y.to_le_bytes());
    }
    Ok(())
}

fn paint(repo: &mut dyn TagSource, t: &mut Tree) -> Result<Vec<u8>> {
    // Each CE pistol bitmap has one image, one local resource holding
    // every mip (h1_assets::bitmaps::convert::convert_with).
    let [raw] = t.raws.as_mut_slice() else {
        bail!("expected one pistol texture resource")
    };
    ensure!(raw.origin == Origin::Local, "expected local pistol texture");
    let image = t
        .nodes
        .iter()
        .find(|n| {
            n.count == 1
                && n.size as usize == BitmapImage::SIZE
                && n.fields.contains(&(0x1c, Value::Raw(0)))
        })
        .context("missing pistol bitmap image")?;
    let wire = BitmapImage::decode(&image.bytes)?;
    let mut pixels = repo.raw(raw)?;
    ensure!(
        wire.lod_sizes[0] == raw.len && raw.len as usize == pixels.len(),
        "wrong pistol texture size"
    );
    finish(wire.format.0.into(), &mut pixels)?;
    raw.hash = sha256(&pixels);
    Ok(pixels)
}

fn build(repo: &mut dyn TagSource) -> Result<Vec<Built>> {
    let mut todo = vec![original(WEAP, "plasma pistol")];
    let mut seen = BTreeSet::new();
    let mut built = Vec::new();
    while let Some(k) = todo.pop() {
        if !seen.insert(k.clone()) {
            continue;
        }
        let mut tag = repo.read(&k)?.with_context(|| format!("missing {k}"))?;
        let Body::Tree(t) = &mut tag.body else {
            bail!("unexpected alias {k}")
        };
        tag.key = destination(&k).context("unexpected pistol dependency")?;
        let mut changed = false;
        // Includes mode and bitm self datums, predicted resources and
        // every first-person representation. No gameplay field is rebuilt.
        for (_, field) in t.nodes.iter_mut().flat_map(|n| &mut n.fields) {
            if let Value::Ref(link) = field
                && let Some(new) = destination(link)
            {
                changed |= *link != k;
                todo.push(std::mem::replace(link, new));
            }
        }
        let raws = if k.group == BITM {
            vec![paint(repo, t).with_context(|| format!("painting {k}"))?]
        } else {
            ensure!(changed, "no finish link on {k}");
            // Vertex and index buffers keep the same content hashes.
            t.raws
                .iter()
                .map(|r| repo.raw(r))
                .collect::<tags::repo::Result<Vec<_>>>()?
        };
        let templates = tag
            .references()
            .into_iter()
            .filter(|r| !key::is_halo1(r))
            .collect();
        built.push(Built {
            tag,
            raws,
            templates,
        });
    }
    for model in ["plasma pistol", r"fp\fp"] {
        ensure!(
            seen.contains(&original(MODE, model)),
            "missing CE {model} render model"
        );
    }
    // Publish the weapon last, once the complete appearance is available.
    built.reverse();
    Ok(built)
}

fn pistol_copies(store: &Store) -> BTreeMap<TagKey, String> {
    // A converted disc tag can be a variant beside an older main file.
    store
        .keys()
        .filter(|k| destination(k).is_some())
        .filter_map(|k| {
            let preferred = store.disc_copy(k, LevelKind::Campaign);
            // An older campaign can still outvote a partial re-import.
            // Prefer the disc's newest converter, breaking ties by usage.
            let entry = store
                .entries(k)
                .iter()
                .filter(|e| e.source.official())
                .max_by_key(|e| {
                    (
                        e.source == SourceKind::Disc,
                        e.converter,
                        e.variant == preferred,
                    )
                })?;
            Some((k.clone(), entry.variant.clone()?))
        })
        .collect()
}

/// Whether the store has the weapon, of whatever version.
pub(super) fn installed(store: &Store) -> bool {
    destination(&original(WEAP, "plasma pistol")).is_some_and(|k| !store.entries(&k).is_empty())
}

pub(super) fn install(store: &mut Store, source: &Source) -> Result<Counts> {
    let mut counts = Counts::default();
    if !store
        .entries(&original(WEAP, "plasma pistol"))
        .iter()
        .any(|e| e.source.official())
    {
        // A partial import or a custom-only collection need not supply it.
        return Ok(counts);
    }
    // The weapon is published last. Reuse the complete finish for both
    // modes for this converter version, even if a later partial import
    // changes which source map supplies the ordinary pistol.
    let weapon = destination(&original(WEAP, "plasma pistol")).unwrap();
    let current = |k: &TagKey| {
        store
            .entries(k)
            .iter()
            .any(|entry| entry.variant.is_none() && entry.converter == VERSION)
    };
    if current(&weapon) {
        counts.reused = store
            .keys()
            .filter(|k| k.path.starts_with(BRUTE) && current(k))
            .count();
        return Ok(counts);
    }
    let copies = pistol_copies(store);
    let built = build(&mut View::new(store.repo(), &copies))?;
    for b in &built {
        let out = store.put_generated_built(source, VERSION, b)?;
        ensure!(
            matches!(out, Outcome::New | Outcome::Reused { variant: None }),
            "generated {} is not the main file",
            b.tag.key
        );
        counts.add(&out);
    }
    Ok(counts)
}

#[cfg(test)]
mod tests;
