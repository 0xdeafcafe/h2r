//! Keep the UV atlases and material indices of the gameplay mesh. Emit the
//! same single-chain bitmaps and shader layouts as a CE model conversion.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{Context, Result, bail, ensure};
use h1_assets::{
    bitmaps::{convert, mask},
    models::SELF_ID,
};
use h1_convert::shad::{self, Bound, Library, Role, StoreTemplates};
use h1_map::bitmap::{self, Bitmap, Image, ImageKind, PixelFormat};
use h1_store::{Built, Refs, key};
use map::FourCC;
use tags::{
    records::BitmapImage,
    repo::{LooseTag, Node, TagKey, TagSource, Value},
    wire::BinaryRecord,
};

use super::{BITM, SHAD, block, field, read};

fn reference(n: &Node, at: u32, group: FourCC) -> Result<&TagKey> {
    match field(n, at)? {
        Value::Ref(k) if k.group == group => Ok(k),
        _ => bail!("expected {group:?} reference at {at:#x}"),
    }
}

// The source template defines the postprocess bitmap order. Slot zero is
// often a normal map or reflection cube. The wing film needs its own alpha,
// and the spikes use the body alpha in the CE cutout pass.
fn pass(stem: &str) -> Result<(&'static shad::Layout, &'static [(Role, u32)])> {
    use Role::{Base, Bump, ChangeColour};
    Ok(match stem.rsplit('\\').next().unwrap_or_default() {
        "tex_bump_one_change_color" => (
            &shad::TEX_BUMP_ENV_FOUR_CHANGE_COLOR,
            &[(Base, 1), (ChangeColour, 2)],
        ),
        "tex_bump" | "tex_bump_shiny" => (&shad::TEX_BUMP, &[(Base, 2)]),
        "tex_bump_env_illum_detail_honor_guard" => (&shad::TEX_BUMP, &[(Base, 1)]),
        "transparent_lit_alpha_blend_two_change_color" => (&shad::ONE_ALPHA_ENV, &[(Base, 0)]),
        "one_alpha_env_illum_specular_mask" => (&shad::ONE_ALPHA_ENV, &[(Base, 1)]),
        "one_alpha_env" | "two_alpha_env_illum" => (&shad::ONE_ALPHA_ENV, &[(Base, 2)]),
        "illum" => (&shad::ILLUM, &[(Base, 0)]),
        "one_add_illum" => (&shad::ONE_ADD_ILLUM, &[(Base, 0)]),
        "tex_bump_alpha_test" => (&shad::TEX_BUMP_ALPHA_TEST, &[(Base, 3), (Bump, 3)]),
        _ => bail!("unsupported cast shader template {stem}"),
    })
}

// Each Xbox LOD resource contains the entire mip tail starting there.
// Choose the largest authored chain that fits a 256-pixel CE atlas.
fn image(wire: &BitmapImage) -> Result<(usize, Image)> {
    let format = PixelFormat::from_raw(wire.format.0);
    ensure!(
        wire.kind.0 == 0
            && wire.depth == 1
            && format.is_dxt()
            && wire.width.is_power_of_two()
            && wire.height.is_power_of_two(),
        "expected a 2D power-of-two DXT atlas"
    );
    let lod = (0..3)
        .find(|&i| wire.width.max(wire.height) >> i <= 256)
        .context("cast bitmap exceeds the CE atlas limit")?;
    ensure!(wire.lod_sizes[lod] != 0, "missing cast bitmap LOD {lod}");
    Ok((
        lod,
        Image {
            width: (wire.width >> lod).max(1),
            height: (wire.height >> lod).max(1),
            depth: 1,
            kind: ImageKind::D2,
            format,
            flags: bitmap::FLAG_POWER_OF_TWO | bitmap::FLAG_COMPRESSED,
            registration: [0; 2],
            mip_count: wire
                .mip_count
                .checked_sub(lod as u16)
                .context("missing mip chain")?,
            pixel_offset: 0,
            pixel_size: wire.lod_sizes[lod],
            raw: [0; bitmap::IMAGE_LEN],
        },
    ))
}

fn texture(repo: &mut dyn TagSource, src: &TagKey, role: Role) -> Result<(Image, Vec<u8>)> {
    let tag = read(repo, src)?;
    let t = tag.tree().context("missing bitmap tree")?;
    let images = &t.nodes[block(t, 0, 0x44, BitmapImage::SIZE as u32)?];
    ensure!(images.count == 1, "expected a single cast atlas");
    let (lod, img) = image(&BitmapImage::decode(&images.bytes)?)?;
    let Value::Raw(i) = field(images, 0x1c + 4 * lod as u32)? else {
        bail!("missing bitmap resource for LOD {lod}")
    };
    let raw = t.raws.get(*i as usize).context("invalid bitmap resource")?;
    let px = repo.raw(raw)?;
    ensure!(
        img.pixel_size == raw.len && raw.len as usize == px.len(),
        "wrong LOD {lod} size"
    );
    Ok(match role {
        Role::Base => (img, px),
        // One grayscale rank mask is one tint. Passing the DXT1 mask
        // straight through also enables green, blue and opaque alpha.
        Role::ChangeColour => mask::channel_into(&img, &px, 0, 0)?,
        Role::Bump => mask::cutout_bump(&img, &px)?,
        _ => bail!("unexpected cast bitmap role {role:?}"),
    })
}

// Brute fur and metal share a UV sheet. Repaint the two RGB565 endpoints
// of each colour block on every mip. The original selectors retain shading
// and the separate DXT3/DXT5 alpha still cuts out hair and eyelids.
fn pigment(rgb: u16) -> u16 {
    let r = (rgb >> 11) as i32;
    let g = ((rgb >> 5) & 63) as i32;
    let b = (rgb & 31) as i32;
    let [r, g, b] = if b > r + 2 && 2 * b > g + 2 {
        // Keep the armour blue even in shadow, with cool rim highlights.
        [r * 7 / 8, g * 9 / 8, b * 5 / 4]
    } else if (r - b).abs() <= 4 && (g - r * 2).abs() <= 8 {
        // Broad warm midtones, with the lightest bone highlights intact.
        let shade = r.min(31 - r);
        [r - shade / 4, g - shade * 4 / 5, b - shade / 2]
    } else {
        [r, g, b]
    };
    ((r.clamp(0, 31) as u16) << 11) | ((g.clamp(0, 63) as u16) << 5) | b.clamp(0, 31) as u16
}

fn paint(img: &Image, px: &mut [u8]) -> Result<()> {
    ensure!(
        matches!(img.format, PixelFormat::Dxt3 | PixelFormat::Dxt5),
        "expected explicit Brute alpha"
    );
    for block in px.chunks_exact_mut(16) {
        for word in block[8..12].chunks_exact_mut(2) {
            let colour = u16::from_le_bytes([word[0], word[1]]);
            word.copy_from_slice(&pigment(colour).to_le_bytes());
        }
    }
    Ok(())
}

fn bitmap(dst: TagKey, img: Image, mut px: Vec<u8>, refs: &Refs) -> Result<Built> {
    let bm = Bitmap {
        kind: 0,
        encoding: img.format.raw() - PixelFormat::Dxt1.raw(),
        usage: 0,
        flags: 0,
        detail_fade: 0.,
        sharpen: 0.,
        bump_height: 0.,
        sprite_budget: [0; 2],
        color_plate: [0; 2],
        blur: 0.,
        alpha_bias: 0.,
        mipmap_count: img.mip_count,
        sprite_usage: 0,
        sprite_spacing: 0,
        sequences: vec![],
        images: vec![img],
    };
    let (texture, _) = convert::convert_with(&bm, |_| Ok(std::mem::take(&mut px)))?;
    Ok(Built::new(
        dst,
        &texture.root,
        &texture.raw,
        Some(SELF_ID),
        refs,
        None,
    )?)
}

pub(super) fn materials(
    repo: &mut dyn TagSource,
    role: &str,
    source: &LooseTag,
    plate_cube: Option<&TagKey>,
) -> Result<(Vec<Built>, Vec<TagKey>)> {
    let tree = source.tree().context("missing render model tree")?;
    let slots = &tree.nodes[block(tree, 0, 0x60, 0x20)?];
    let mut refs = Refs::new();
    let library = Library::for_store(&mut refs, &StoreTemplates::default());
    let mut shaders = BTreeSet::new();
    let mut bitmaps = BTreeMap::new();
    let mut assets = Vec::new();
    let mut keys = Vec::new();
    for i in 0..slots.count {
        let src = reference(slots, i * slots.size + 0xc, SHAD)?;
        let dst = key::key(
            SHAD,
            src.path
                .strip_prefix(r"objects\")
                .context("unexpected cast shader path")?,
        )?;
        // Preserve every original index, including repeated guard plates.
        keys.push(dst.clone());
        if !shaders.insert(dst.clone()) {
            continue;
        }
        let shader = read(repo, src)?;
        let t = shader.tree().context("missing shader tree")?;
        let pp = block(t, 0, 0x20, 0x7c)?;
        let maps = &t.nodes[block(t, pp, 4, 12)?];
        let stem = reference(&t.nodes[0], 4, FourCC(*b"stem"))?;
        let (layout, inputs) = pass(&stem.path)?;
        let mut bound = HashMap::new();
        for &(usage, slot) in inputs {
            let atlas = reference(maps, slot * maps.size, BITM)?;
            let name = atlas
                .path
                .rsplit('\\')
                .next()
                .context("missing atlas name")?;
            let suffix = match usage {
                Role::Bump => "_cutout",
                Role::ChangeColour => "_rank",
                _ => "",
            };
            // The guard light reads an Elite atlas. Keep that copy private
            // to this character, even when a CE Elite is installed too.
            let key = key::key(BITM, &format!(r"characters\{role}\bitmaps\{name}{suffix}"))?;
            let map = if let Some(&map) = bitmaps.get(&key) {
                map
            } else {
                let (img, mut px) = texture(repo, atlas, usage)
                    .with_context(|| format!("reading {atlas} for {src}"))?;
                if role == "brute"
                    && usage == Role::Base
                    && matches!(name, "brute" | "brute_head" | "brute_hair")
                {
                    paint(&img, &mut px)?;
                }
                let map = Bound {
                    id: refs.id(&key),
                    scale: [1.; 2],
                    lod_offset: shad::lod_offset(img.width, img.height),
                };
                assets.push(bitmap(key.clone(), img, px, &refs)?);
                bitmaps.insert(key, map);
                map
            };
            bound.insert(usage, map);
        }
        // Only the dedicated plates reflect. The same bitmap also covers
        // the torso, where a cube would put metal highlights on the fur.
        let layout = if role == "brute"
            && matches!(
                src.path.rsplit('\\').next(),
                Some("brute_shoulder_armor" | "brute_honor_armor" | "tartarus_shoulder_armor")
            )
            && let Some(cube) = plate_cube
        {
            bound.insert(
                Role::Cube,
                Bound {
                    id: refs.id(cube),
                    scale: [1.; 2],
                    lod_offset: 0.,
                },
            );
            &shad::TEX_BUMP_ENV
        } else {
            layout
        };
        let root = library.build(layout, &bound)?;
        assets.push(Built::new(dst, &root, &[], None, &refs, None)?);
    }
    if role == "brute" {
        let atlas = key::key(BITM, r"characters\brute\bitmaps\pennant")?;
        let dst = key::key(SHAD, r"characters\brute\shaders\pennant")?;
        let (img, px) = pennant();
        let base = Bound {
            id: refs.id(&atlas),
            scale: [1.; 2],
            lod_offset: shad::lod_offset(img.width, img.height),
        };
        assets.push(bitmap(atlas, img, px, &refs)?);
        let root = library.build(&shad::TEX_BUMP, &HashMap::from([(Role::Base, base)]))?;
        assets.push(Built::new(dst.clone(), &root, &[], None, &refs, None)?);
        keys.push(dst);
    }
    Ok((assets, keys))
}

// Rust cloth with a single pale chevron. Mips below the stripe width
// resolve to the field colour to avoid sparkle at distance.
fn pennant() -> (Image, Vec<u8>) {
    let mut px = Vec::new();
    for n in [16u32, 8, 4, 2, 1] {
        let mut rgba = Vec::new();
        for y in 0..n {
            for x in 0..n {
                let ridge = n * 3 / 4 - y.abs_diff(n / 2);
                let rgb = if n >= 8 && x.abs_diff(ridge) <= n / 12 {
                    [238, 191, 123, 255]
                } else if n >= 8 && (x == 0 || y == 0 || y == n - 1) {
                    [72, 31, 27, 255]
                } else {
                    [174, 51, 29, 255]
                };
                rgba.extend(rgb);
            }
        }
        px.extend(mask::encode_dxt5(n, n, &rgba, &vec![255; (n * n) as usize]));
    }
    (
        Image {
            width: 16,
            height: 16,
            depth: 1,
            kind: ImageKind::D2,
            format: PixelFormat::Dxt5,
            flags: bitmap::FLAG_POWER_OF_TWO | bitmap::FLAG_COMPRESSED,
            registration: [0; 2],
            mip_count: 4,
            pixel_offset: 0,
            pixel_size: px.len() as u32,
            raw: [0; bitmap::IMAGE_LEN],
        },
        px,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fur_and_plate_colours_preserve_coverage_and_texel_selectors() -> Result<()> {
        let mut wire = BitmapImage::decode(&[0; BitmapImage::SIZE])?;
        wire.depth = 1;
        wire.width = 4;
        wire.height = 4;
        wire.lod_sizes = [16, 0, 0];
        for format in [PixelFormat::Dxt3, PixelFormat::Dxt5] {
            wire.format.0 = format.raw();
            let (_, img) = image(&wire)?;
            let mut block = [
                0x36, 1, 2, 3, 4, 5, 6, 7, 0x10, 0x84, 0x10, 0x22, 12, 13, 14, 15,
            ];
            let before = block;
            paint(&img, &mut block)?;
            assert_eq!(block[..8], before[..8]);
            assert_eq!(block[12..], before[12..]);
            let fur = u16::from_le_bytes([block[8], block[9]]);
            assert!(fur >> 11 > fur & 31);
            assert!(block[10] & 31 > before[10] & 31);
        }
        Ok(())
    }

    #[test]
    fn select_a_complete_mip_tail_and_preserve_aspect_ratio() -> Result<()> {
        let mut wire = BitmapImage::decode(&[0; BitmapImage::SIZE])?;
        wire.depth = 1;
        wire.format.0 = PixelFormat::Dxt5.raw();
        wire.width = 512;
        wire.height = 512;
        wire.mip_count = 9;
        wire.lod_sizes = [349568, 87424, 21888];
        let (level, img) = image(&wire)?;
        assert_eq!(
            (level, img.width, img.height, img.mip_count, img.pixel_size),
            (1, 256, 256, 8, 87424)
        );
        wire.lod_sizes[1] = 0;
        assert!(image(&wire).is_err());
        wire.width = 256;
        wire.height = 64;
        wire.mip_count = 8;
        wire.lod_sizes[0] = 21888;
        let (level, img) = image(&wire)?;
        assert_eq!(
            (level, img.width, img.height, img.mip_count),
            (0, 256, 64, 8)
        );
        Ok(())
    }

    #[test]
    fn rank_film_and_cutout_use_the_authored_sampler_slots() -> Result<()> {
        let (layout, inputs) = pass(r"opaque\tex_bump_one_change_color")?;
        assert_eq!(layout.stem, shad::TEX_BUMP_ENV_FOUR_CHANGE_COLOR.stem);
        assert_eq!(inputs, &[(Role::Base, 1), (Role::ChangeColour, 2)]);
        let (layout, inputs) = pass("one_alpha_env_illum_specular_mask")?;
        assert_eq!(layout.stem, shad::ONE_ALPHA_ENV.stem);
        assert_eq!(inputs, &[(Role::Base, 1)]);
        let (layout, inputs) = pass("tex_bump_alpha_test")?;
        assert_eq!(layout.stem, shad::TEX_BUMP_ALPHA_TEST.stem);
        assert_eq!(inputs, &[(Role::Base, 3), (Role::Bump, 3)]);
        assert!(pass("unknown").is_err());
        Ok(())
    }

    #[test]
    #[ignore = "reads the supplied gameplay tags from H2_DATA"]
    fn gameplay_cast_preserves_material_indices_and_mip_sizes() -> Result<()> {
        use tags::repo::{TagFormat, TagRepo};
        let data = std::path::PathBuf::from(std::env::var_os("H2_DATA").context("set H2_DATA")?);
        let mut repo =
            TagRepo::gameplay(content::store::tags_root(&data), map::CacheType::Campaign)?;
        for (role, count, unique, textures) in [("brute", 15, 11, 10), ("bugger", 5, 5, 3)] {
            let src = TagKey::new(
                FourCC(*b"mode"),
                format!(r"objects\characters\{role}\{role}"),
            );
            let mode = read(&mut repo, &src)?;
            let (assets, keys) = materials(&mut repo, role, &mode, None)?;
            assert_eq!(keys.len(), count);
            assert_eq!(keys.iter().collect::<BTreeSet<_>>().len(), unique);
            assert_eq!(assets.len(), unique + textures);
            let installed: BTreeSet<_> = assets.iter().map(|a| &a.tag.key).collect();
            assert_eq!(installed.len(), assets.len());
            assert!(keys.iter().all(|k| installed.contains(k)));
            for asset in &assets {
                assert_eq!(asset.tag.format(), TagFormat::Halo1);
                for k in asset.tag.references().iter().filter(|k| key::is_halo1(k)) {
                    assert!(installed.contains(k), "missing private dependency {k}");
                }
            }
            if role == "brute" {
                assert_eq!(keys[2], keys[5]);
                assert_eq!(keys[3], keys[11]);
                assert_eq!(keys[6], keys[7]);
                assert_eq!(keys[6], keys[10]);
                let cube = key::key(BITM, r"characters\elite\bitmaps\cubemap dark gray")?;
                let (reflective, _) = materials(&mut repo, role, &mode, Some(&cube))?;
                let plates: BTreeSet<_> = reflective
                    .iter()
                    .filter(|asset| asset.tag.references().contains(&cube))
                    .map(|asset| asset.tag.key.path.rsplit('\\').next().unwrap())
                    .collect();
                assert_eq!(
                    plates,
                    BTreeSet::from([
                        "brute_shoulder_armor",
                        "brute_honor_armor",
                        "tartarus_shoulder_armor",
                    ])
                );
            }
            let path = format!(r"characters\{role}\bitmaps\{role}");
            let src = read(&mut repo, &TagKey::new(BITM, format!(r"objects\{path}")))?;
            let tree = src.tree().unwrap();
            let images = &tree.nodes[block(tree, 0, 0x44, BitmapImage::SIZE as u32)?];
            let Value::Raw(index) = field(images, 0x20)? else {
                bail!("missing source body LOD1")
            };
            let dst = key::key(BITM, &path)?;
            let body = assets
                .iter()
                .find(|a| a.tag.key == dst)
                .context("missing body")?;
            let raw = &body.tag.tree().unwrap().raws;
            assert_eq!(raw.len(), 1);
            let original = &tree.raws[*index as usize];
            assert_eq!(raw[0].len, original.len);
            assert_eq!(raw[0].hash == original.hash, role == "bugger");
        }
        Ok(())
    }
}
