//! The `shad` rebuild (`h1_convert::shad`) against both discs. Nothing is
//! written.
//!
//! ```sh
//! H1_ISO=disc/halo1.iso H2_DISC=disc/halo2.iso \
//!   cargo test --release -p h1_convert --test it shad_rebuild:: -- --ignored --nocapture
//! ```
//!
//! - **Halo 2 side** (`every_layout_matches_its_stems_retail_instances`):
//!   for every retail `shad` of each layout's stem on the Halo 2 disc,
//!   the parameter counts are the layout's, and each constant the layout
//!   writes (default bitmaps, constant vectors) is what the retail
//!   instances hold; each retail bitmap's LOD offset is checked against
//!   `shad::lod_offset` of its size.
//! - **Halo 1 side** (`every_halo1_shader_and_sky_shader_rebuilds`): every
//!   shader of the eight surface types and every sky model's shader on
//!   the ten campaign levels and the multiplayer maps is read, rebuilt
//!   from the definition against Coagulation's stems, read back, and
//!   checked: its template is the layout's stem, every datum in it is the
//!   stem, a default bitmap of the base, or a Halo 1 map's (so nothing of
//!   a Halo 2 shader instance is in it), and its tiling is Halo 1's.
//!   Every `swat`, and nothing else, lands on a water template
//!   (`h1_contract::shader::is_water_template`), the lake mirror's.
//! - **Ammunition counters** (`ammunition_counter_instances_share_one_tree`):
//!   retail's counter digits (the battle rifle's `ones` and `tens`) are
//!   `illum_detail` with `shad::COUNTER_TREE` and the properties
//!   `shad::counter_properties` writes.
//! - **Texture kinds** (`every_rebuilt_bitmap_is_its_slots_retail_kind`):
//!   each slot of each layout's stem is one kind (2D, cube, volume) on
//!   every retail instance; the base's default bitmaps and every Halo 1
//!   map a rebuilt shader binds are that kind.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Cursor};

use h1_convert::shad::{self, Bm, Bound, Layout, Role, Vector};
use h1_map::H1Map;
use map::build::{Block, FixupKind};
use map::{FourCC, Map, TagId};
use tags::defs::{self, Target, Val};
use tags_material::ShaderLibrary;
use tags::shader::SHAD;
use tags::{DecodedTag, TagData, TextureKind};

fn h2_maps(disc: &str) -> Vec<(String, u64, u64)> {
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(disc).unwrap())).unwrap();
    let mut out = Vec::new();
    for e in iso.entries().unwrap() {
        let f = e.path.rsplit(['/', '\\']).next().unwrap_or("").to_owned();
        if let Some(s) = f.strip_suffix(".map")
            && !e.is_dir
        {
            out.push((
                s.to_owned(),
                iso.partition_offset() + u64::from(e.sector) * xiso::SECTOR,
                u64::from(e.size),
            ));
        }
    }
    out
}

fn open(disc: &str, base: u64, size: u64) -> Map<BufReader<File>> {
    Map::from_region(BufReader::new(File::open(disc).unwrap()), base, size).unwrap()
}

#[derive(Default)]
struct Tally {
    instances: usize,
    shape_ok: usize,
    /// (what, agree, total)
    constants: BTreeMap<String, (usize, usize)>,
    lod_ok: usize,
    lod_total: usize,
}

#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn every_layout_matches_its_stems_retail_instances() {
    let disc = std::env::var("H2_DISC").expect("set H2_DISC");
    let mut tallies: BTreeMap<&str, Tally> = BTreeMap::new();
    let mut seen = HashSet::new();
    for (name, base, size) in h2_maps(&disc) {
        let mut map = open(&disc, base, size);
        let Ok(lib) = ShaderLibrary::read(&mut map) else {
            continue;
        };
        let shaders: Vec<(TagId, String)> = map
            .tags()
            .iter()
            .filter(|t| t.group == SHAD && t.location.is_some())
            .map(|t| (t.id, t.name.clone().unwrap_or_default()))
            .collect();
        let tag_name = |map: &Map<_>, id: TagId| {
            map.tag(id)
                .ok()
                .and_then(|t| t.name.clone())
                .unwrap_or_default()
        };
        for (id, sname) in shaders {
            let Ok(sh) = lib.shader(id) else { continue };
            let stem = tag_name(&map, sh.template.id);
            let Some(layout) = shad::LAYOUTS.iter().find(|l| l.stem == stem) else {
                continue;
            };
            if !seen.insert(sname.clone()) {
                continue;
            }
            let Ok(p) = sh.compiled() else { continue };
            let t = tallies.entry(layout.stem).or_default();
            t.instances += 1;
            if p.bitmaps.len() == layout.bitmaps.len()
                && p.colors.len() == layout.colors.len()
                && p.vectors.len() == layout.vectors.len()
            {
                t.shape_ok += 1;
            } else {
                continue;
            }
            for (k, b) in layout.bitmaps.iter().enumerate() {
                if let Bm::Fixed(f) = b {
                    let e = t.constants.entry(format!("bitmap {k}")).or_default();
                    e.1 += 1;
                    if tag_name(&map, p.bitmaps[k].bitmap) == f.path() {
                        e.0 += 1;
                    }
                }
                if let Bm::Null = b {
                    let e = t.constants.entry(format!("bitmap {k} null")).or_default();
                    e.1 += 1;
                    if p.bitmaps[k].bitmap == TagId::NULL {
                        e.0 += 1;
                    }
                }
            }
            for (k, v) in layout.vectors.iter().enumerate() {
                if let Vector::Const(c) = v {
                    let e = t.constants.entry(format!("vector {k}")).or_default();
                    e.1 += 1;
                    let got = p.vectors[k];
                    if (0..4).all(|i| (got[i] - c[i]).abs() < 1e-4) {
                        e.0 += 1;
                    }
                }
            }
            for b in &p.bitmaps {
                if b.bitmap == TagId::NULL {
                    continue;
                }
                if let Ok(TagData::Bitmap(bm)) = DecodedTag::read(&mut map, b.bitmap).map(|d| d.data)
                    && let Some(i) = bm.images.first()
                {
                    t.lod_total += 1;
                    let want = shad::lod_offset(i.dimensions[0], i.dimensions[1]);
                    if (want - b.lod_offset).abs() < 1e-3 {
                        t.lod_ok += 1;
                    }
                }
            }
        }
        eprintln!("{name}: read");
    }
    let mut bad = Vec::new();
    for l in shad::LAYOUTS {
        let Some(t) = tallies.get(l.stem) else {
            bad.push(format!("{}: no retail instance", l.stem));
            continue;
        };
        eprintln!(
            "{}: {} instances, {} of the layout's shape; LOD offset from size {}/{}",
            l.stem, t.instances, t.shape_ok, t.lod_ok, t.lod_total
        );
        for (what, (agree, total)) in &t.constants {
            eprintln!("    {what}: {agree}/{total}");
            // Every value the layout writes is one retail instances of
            // the stem hold: all of them for a stem constant, some for a
            // per-instance parameter the layout leaves at its neutral
            // value (no reflection cube, no specular mask). A null slot
            // is reported only. The additive sky layer's second stage is
            // the template path's white (with colour 0 half grey, the
            // picture comes back; `sky_shaders`), which no retail
            // instance uses; its tiling rows are those of a uniform map.
            let kept = l.stem == shad::SKY_ADDITIVE.stem
                && matches!(what.as_str(), "bitmap 1" | "vector 2" | "vector 3");
            if *agree == 0 && !what.ends_with("null") && !kept {
                bad.push(format!("{} {what}: {agree}/{total}", l.stem));
            }
        }
        if t.shape_ok != t.instances {
            bad.push(format!(
                "{}: {} of {} instances have the layout's shape",
                l.stem, t.shape_ok, t.instances
            ));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

const CAMPAIGN: [&str; 10] = [
    "a10", "a30", "a50", "b30", "b40", "c10", "c20", "c40", "d20", "d40",
];

/// Every datum fixup in the tree, depth first.
fn datums(b: &Block, out: &mut Vec<TagId>) {
    for f in &b.fixups {
        match &f.kind {
            FixupKind::TagId(id) | FixupKind::TagRef(id) => out.push(*id),
            FixupKind::Block { child, .. } => datums(child, out),
            _ => {}
        }
    }
}

fn floats(r: &defs::Record, path: &str) -> Vec<f32> {
    match r.at(path) {
        Some(Val::List(v)) => v
            .iter()
            .map(|x| match x {
                Val::Float(f) => *f,
                _ => f32::NAN,
            })
            .collect(),
        other => panic!("{path}: {other:?}"),
    }
}

/// Rebuilds one shader with a made-up datum per Halo 1 map and checks
/// it; returns an error text.
fn check_rebuilt(
    lib: &shad::Library,
    layout: &'static Layout,
    maps: &HashMap<Role, Bound>,
    extras: &shad::Extras,
) -> Result<(), String> {
    // A rebuilt stem gets a new datum when installed. Give it a local
    // slot for the same instance checks we apply to the native stems.
    let authored;
    let lib = if layout.stem == shad::program::glass::CLEAR.stem
        || shad::program::waves::handles(layout)
    {
        let white = Bound { id: TagId(0xe000_0002), scale: [1.0; 2], lod_offset: 0.0 };
        authored = shad::Library::new(&[(layout.stem, TagId(0xe000_0001))], &[(shad::Fixed::ColorWhite, white)]);
        &authored
    } else { lib };
    let tree = lib.build_with(layout, maps, extras).map_err(|e| e.to_string())?;
    let rec = defs::from_built(shad::shad_def(), &tree).map_err(|e| e.to_string())?;
    let stem = lib.stem(layout).unwrap();
    if rec.at("postprocess[0].template") != Some(&Val::Datum(Target::Id(stem))) {
        return Err("postprocess template".into());
    }
    // Every datum: the stem, a default bitmap, or a Halo 1 map's.
    let mut all = Vec::new();
    datums(&tree, &mut all);
    let empty = HashMap::new();
    let defaults = lib.build(layout, &empty).map_err(|e| e.to_string())?;
    let mut allowed = Vec::new();
    datums(&defaults, &mut allowed);
    allowed.extend(maps.values().map(|m| m.id));
    if let Some(x) = all.iter().find(|d| !allowed.contains(d)) {
        return Err(format!("a datum of nothing ours: {x:?}"));
    }
    // Each role the layout draws holds Halo 1's map, at Halo 1's tiling.
    for (k, b) in layout.bitmaps.iter().enumerate() {
        if let Bm::Role(r, _) = b
            && let Some(m) = maps.get(r)
            && rec.at(&format!("postprocess[0].bitmaps[{k}].bitmap"))
                != Some(&Val::Datum(Target::Id(m.id)))
        {
            return Err(format!("bitmap {k} isn't Halo 1's {r:?}"));
        }
    }
    // The legacy image list indexes the rebuilt shader's own bitmap
    // datums, with a distinct image entry for each repetition.
    let Some(Val::Block(images)) = rec.at("bitmap_images") else {
        return Err("missing shad +0x2c image list".into());
    };
    let mut counts = HashMap::<TagId, i64>::new();
    let mut entries = 0;
    for k in 0..layout.bitmaps.len() {
        let path = format!("postprocess[0].bitmaps[{k}].bitmap");
        let Some(Val::Datum(Target::Id(id))) = rec.at(&path) else { continue };
        let image_index = counts.entry(*id).or_insert(0);
        let entry = images.get(entries).ok_or("short shad +0x2c image list")?;
        if entry.at("bitmap") != Some(&Val::Datum(Target::Id(*id)))
            || entry.at("image") != Some(&Val::Int(*image_index))
        {
            return Err(format!("shad +0x2c entry {entries} disagrees with bitmap {k}"));
        }
        *image_index += 1;
        entries += 1;
    }
    if entries != images.len() {
        return Err("extra shad +0x2c image entries".into());
    }
    // The colours: the layout's, with the shader's over them.
    for (k, c) in extras.colors_of(layout).iter().enumerate() {
        let got = rec.at(&format!("postprocess[0].colors[{k}].color"));
        if got != Some(&Val::Int(i64::from(*c))) {
            return Err(format!("colour {k} {got:?}, want {c:08x}"));
        }
    }
    for (k, v) in layout.vectors.iter().enumerate() {
        let got = floats(&rec, &format!("postprocess[0].vectors[{k}].vector"));
        let scale = |r: &Role| maps.get(r).map_or([1.0, 1.0], |m| m.scale);
        let (at, want): (usize, Option<[f32; 2]>) = match v {
            Vector::Tile(r) => (0, Some(scale(r))),
            Vector::URow(r) => (0, Some([scale(r)[0], 0.0])),
            Vector::VRow(r) => (0, Some([0.0, scale(r)[1]])),
            Vector::Zw(r) => (2, Some(scale(r))),
            _ => (0, None),
        };
        if let Some(w) = want
            && got[at..at + 2] != w
        {
            return Err(format!("vector {k} {got:?}, want {w:?}"));
        }
    }
    Ok(())
}

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn every_halo1_shader_and_sky_shader_rebuilds() {
    let h1_iso = std::env::var("H1_ISO").expect("set H1_ISO");
    let h2_disc = std::env::var("H2_DISC").expect("set H2_DISC");
    let (_, b, s) = h2_maps(&h2_disc)
        .into_iter()
        .find(|m| m.0 == "coagulation")
        .unwrap();
    let mut base = open(&h2_disc, b, s);
    let lib = shad::Library::read(&mut base);
    for l in shad::LAYOUTS {
        assert!(lib.has(l), "coagulation lacks {}", l.stem);
    }
    let sky = h1_convert::sky_shaders::sky_templates(&mut base);

    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&h1_iso).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let names: Vec<&str> = CAMPAIGN
        .iter()
        .copied()
        .chain(h1_convert::convert::MAPS.iter().map(|m| m.0))
        .collect();
    // (group, layout or why not) -> count
    let mut counts: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut failures = Vec::new();
    let mut maps_read = 0;
    let mut campaign_read = 0;
    let mut sky_shaders = 0;
    let mut swat_water = 0;
    for name in names {
        let Some(e) = disc.map(name).cloned() else {
            eprintln!("{name}: not on the disc");
            continue;
        };
        maps_read += 1;
        campaign_read += usize::from(CAMPAIGN.contains(&name));
        let h1 = H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap().with_bump_palette(disc.bump_palette.clone().ok());
        let mut fake = 0u32;
        let mut bound = |scale: [f32; 2], lod: f32| {
            fake += 1;
            Bound {
                id: TagId(0xe500_0000 + fake),
                scale,
                lod_offset: lod,
            }
        };
        for tag in h1.tags() {
            let group = tag.group.to_string();
            if !shad::H1_GROUPS.contains(&group.as_str()) {
                continue;
            }
            let Some(s) = shad::read_h1(&h1, tag) else {
                *counts.entry((group, "no map read".into())).or_default() += 1;
                continue;
            };
            *counts
                .entry((group.clone(), s.layout.stem.rsplit('\\').next().unwrap().into()))
                .or_default() += 1;
            // Every `swat` (each has a ripple map) lands on the stem the
            // renderer mirrors as water, and nothing else does
            // (docs/engine/native-render/h1-live-reflections.md, slice 1).
            let water = h1_contract::shader::is_water_template(s.layout.stem);
            if water != (group == "swat") {
                failures.push(format!("{name}: {}: {group} on {}: water template {water}", tag.name, s.layout.stem));
            }
            swat_water += usize::from(water);
            // The first choice, and the fallback a base without its
            // stem draws with.
            for c in s.chain() {
                let maps: HashMap<Role, Bound> = c
                    .maps
                    .iter()
                    .map(|(r, m)| (*r, bound(m.scale, shad::h1_lod_offset(&h1, m.bitmap))))
                    .collect();
                if let Err(e) = check_rebuilt(&lib, c.layout, &maps, &c.extras) {
                    failures.push(format!("{name}: {}: {}: {e}", tag.name, c.layout.stem));
                }
            }
        }
        // The sky models' shaders.
        let refs = h1.multiplayer().map(|m| m.skies).unwrap_or_default();
        for r in refs {
            let Ok(t) = h1.tag(r.id) else { continue };
            let Ok(f) = h1_assets::sky::convert::sky_from_map(&h1, t) else {
                failures.push(format!("{name}: sky {} doesn't read", t.name));
                continue;
            };
            for id in f.shaders {
                let Some(s) = h1_convert::sky_shaders::read_h1(&h1, id) else {
                    continue;
                };
                let Some(recipe) = h1_convert::sky_shaders::recipe(&s) else {
                    continue;
                };
                sky_shaders += 1;
                let maps: Vec<_> = s
                    .maps
                    .iter()
                    .map(|m| {
                        let b = bound(m.scale, m.lod_offset);
                        Some((b.id, m.scale, m.lod_offset))
                    })
                    .collect();
                let layout = sky.layout(recipe).unwrap();
                *counts
                    .entry((
                        "sky".into(),
                        layout.stem.rsplit('\\').next().unwrap().into(),
                    ))
                    .or_default() += 1;
                let Some(tree) = sky.copy(recipe, &maps, recipe.scroll(&s)) else {
                    failures.push(format!("{name}: sky shader {} doesn't build", s.name));
                    continue;
                };
                let rec = defs::from_built(shad::shad_def(), &tree).unwrap();
                let picture = match recipe {
                    h1_convert::sky_shaders::Recipe::Picture(k)
                    | h1_convert::sky_shaders::Recipe::Additive(k) => k,
                    h1_convert::sky_shaders::Recipe::Clouds { tile, .. } => tile,
                };
                let want = maps[picture].unwrap();
                let has = (0..layout.bitmaps.len()).any(|k| {
                    rec.at(&format!("postprocess[0].bitmaps[{k}].bitmap"))
                        == Some(&Val::Datum(Target::Id(want.0)))
                });
                let tiled = (0..layout.vectors.len()).any(|k| {
                    let v = floats(&rec, &format!("postprocess[0].vectors[{k}].vector"));
                    v[0] == want.1[0] || v[1] == want.1[1]
                });
                if !has || !tiled {
                    failures.push(format!("{name}: sky shader {}: picture {has} tiled {tiled}", s.name));
                }
            }
        }
        eprintln!("{name}: read");
    }
    for ((g, l), n) in &counts {
        eprintln!("  {g} -> {l}: {n}");
    }
    eprintln!("{maps_read} maps, {sky_shaders} sky shaders, {} failures", failures.len());
    assert_eq!(campaign_read, CAMPAIGN.len(), "every campaign level");
    assert!(swat_water > 0, "a swat on a water template");
    assert!(maps_read > campaign_read, "multiplayer maps");
    assert!(failures.is_empty(), "{failures:#?}");
    let _ = FourCC(*b"shad");
}

/// Halo 1's `senv` detail blend for one texel (E `0x77480`, the diffuse
/// pass): the base map's alpha blends the detail shown where it is 0
/// (`clear`; on a blended `senv` the secondary detail) into the one shown
/// where it is 1 (`opaque`; the primary), the blend is multiplied into the
/// base's colour and the micro detail into that, each a biased multiply
/// (`2 × a × b`, saturated; detail function 0, the "double biased
/// multiply" of 394 of 395 retail `senv`).
fn halo1_blend(base: [f32; 4], clear: [f32; 4], opaque: [f32; 4], micro: [f32; 4]) -> [f32; 3] {
    let a = base[3];
    std::array::from_fn(|i| {
        let detail = clear[i] * (1.0 - a) + opaque[i] * a;
        let c = (2.0 * detail * base[i]).clamp(0.0, 1.0);
        (2.0 * c * micro[i]).clamp(0.0, 1.0)
    })
}

struct Texels([[f32; 4]; 4]);

impl shaders::psh::interp::Sampler for Texels {
    fn sample(&self, stage: usize, _: shaders::psh::TextureDim, _: [f32; 3]) -> [f32; 4] {
        self.0[stage]
    }
}

/// `tex_bump_detail_blend_detail`'s colour pass, run on the CPU
/// (`shaders::psh::interp`) for every retail instance on Coagulation
/// with the texels our layout puts in each stage, is Halo 1's blend: the
/// layout's roles are bound where the program reads them, and the final
/// combiner's colours (which the layout writes) are the retail ones the
/// program is run with.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn detail_blend_is_halo1s_rule() {
    let disc = std::env::var("H2_DISC").expect("set H2_DISC");
    let (_, b, s) = h2_maps(&disc).into_iter().find(|m| m.0 == "coagulation").unwrap();
    let mut map = open(&disc, b, s);
    let mut lib = ShaderLibrary::read(&mut map).unwrap();
    let layout = &shad::TEX_BUMP_DETAIL_BLEND_DETAIL;
    let ids: Vec<(TagId, String)> = map
        .tags()
        .iter()
        .filter(|t| t.group == SHAD && t.location.is_some())
        .map(|t| (t.id, t.name.clone().unwrap_or_default()))
        .collect();
    let mut checked = 0;
    let mut texels_run = 0;
    for (id, name) in ids {
        let Ok(sh) = lib.shader(id) else { continue };
        let stem = map.tag(sh.template.id).ok().and_then(|t| t.name.clone()).unwrap_or_default();
        if stem != layout.stem {
            continue;
        }
        let p = sh.compiled().unwrap().clone();
        assert_eq!(p.colors[..2], layout.colors[..2], "{name}: final combiner colours");
        let m = lib.material(id, None).unwrap();
        let l = m
            .layers
            .iter()
            .find(|l| l.lod == 0 && l.layer == 1)
            .expect("the colour layer");
        let imp = &l.passes[0].implementations[0];
        // The role each stage samples.
        let mut roles = [None; 4];
        for (stage, t) in imp.textures.iter().enumerate() {
            let Some(tags_material::TextureSource::Bitmap { bitmap, .. }) = t.map(|t| t.source) else {
                panic!("{name}: stage {stage} isn't a bitmap");
            };
            let ks: Vec<usize> = (0..p.bitmaps.len()).filter(|&k| p.bitmaps[k].bitmap == bitmap).collect();
            let roles_of: HashSet<Role> = ks
                .iter()
                .filter_map(|&k| match layout.bitmaps[k] {
                    Bm::Role(r, _) => Some(r),
                    _ => None,
                })
                .collect();
            assert_eq!(roles_of.len(), 1, "{name}: stage {stage} reads bitmaps {ks:?}");
            roles[stage] = roles_of.into_iter().next();
        }
        let def = shaders::psh::PixelShaderDef::from_bytes(&imp.pixel_shader).unwrap();
        let (c0, c1) = def.embedded_constants();
        let u = shaders::psh::interp::Uniforms {
            c0,
            c1,
            ..Default::default()
        };
        let mut seed = 0x1234_5678u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        for _ in 0..2000 {
            let mut texel = || [rnd(), rnd(), rnd(), rnd()];
            let (base, clear, opaque, micro) = (texel(), texel(), texel(), texel());
            let of = |r: Role| match r {
                Role::Base => base,
                Role::Detail => clear,
                Role::OpaqueDetail => opaque,
                Role::Micro => micro,
                other => panic!("{name}: {other:?} in the colour pass"),
            };
            let t = Texels(std::array::from_fn(|k| of(roles[k].unwrap())));
            let got = shaders::psh::interp::run(
                &def,
                &shaders::psh::PixelOptions::default(),
                &shaders::psh::interp::Inputs::default(),
                &u,
                &t,
            )
            .unwrap();
            let want = halo1_blend(base, clear, opaque, micro);
            for i in 0..3 {
                assert!(
                    (got[i] - want[i]).abs() < 2e-3,
                    "{name}: base {base:?} clear {clear:?} opaque {opaque:?} micro {micro:?}: {got:?} want {want:?}"
                );
            }
            texels_run += 1;
        }
        checked += 1;
    }
    eprintln!("{checked} retail instances, {texels_run} texels");
    assert!(checked > 0, "coagulation has the stem's instances");
}

/// `tex_bump_env`'s lighting pass, run on the CPU for every retail
/// instance on Coagulation, draws Halo 1's reflection rule: the cube
/// map's colour times a tint and a brightness that are the facing
/// (perpendicular) values where the bump normal faces the eye and the
/// grazing (parallel) ones where it is edge-on. The instance's colours 1
/// to 4 are where the layout says (colours 1 and 2 the stage 2
/// constants, 3 and 4 the stage 3 alphas), so Halo 1's perpendicular
/// colour and brightness go in 1 and 3, the parallel in 2 and 4.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn env_reflection_is_halo1s_rule() {
    let disc = std::env::var("H2_DISC").expect("set H2_DISC");
    let (_, b, s) = h2_maps(&disc).into_iter().find(|m| m.0 == "coagulation").unwrap();
    let mut map = open(&disc, b, s);
    let mut lib = ShaderLibrary::read(&mut map).unwrap();
    let layout = &shad::TEX_BUMP_ENV;
    let ids: Vec<(TagId, String)> = map
        .tags()
        .iter()
        .filter(|t| t.group == SHAD && t.location.is_some())
        .map(|t| (t.id, t.name.clone().unwrap_or_default()))
        .collect();
    let argb = |c: u32| {
        let ch = |s: u32| ((c >> s) & 0xff) as f32 / 255.0;
        [ch(16), ch(8), ch(0), ch(24)]
    };
    let mut checked = 0;
    for (id, name) in ids {
        let Ok(sh) = lib.shader(id) else { continue };
        let stem = map.tag(sh.template.id).ok().and_then(|t| t.name.clone()).unwrap_or_default();
        if stem != layout.stem {
            continue;
        }
        let p = sh.compiled().unwrap().clone();
        let m = lib.material(id, None).unwrap();
        let l = m.layers.iter().find(|l| l.lod == 0 && l.layer == 3).expect("the lighting layer");
        let imp = &l.passes[0].implementations[0];
        // Stage 1 the cube map, stage 2 the bump: the layout's roles.
        for (stage, role) in [(1, Role::Cube), (2, Role::Bump)] {
            let Some(tags_material::TextureSource::Bitmap { bitmap, .. }) = imp.textures[stage].map(|t| t.source)
            else {
                panic!("{name}: stage {stage} isn't a bitmap");
            };
            assert!(
                (0..p.bitmaps.len())
                    .any(|k| p.bitmaps[k].bitmap == bitmap && matches!(layout.bitmaps[k], Bm::Role(r, _) if r == role)),
                "{name}: stage {stage} isn't {role:?}"
            );
        }
        let def = shaders::psh::PixelShaderDef::from_bytes(&imp.pixel_shader).unwrap();
        let (mut c0, c1) = def.embedded_constants();
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let (c_1, c_2, c_3, c_4) = (argb(p.colors[1]), argb(p.colors[2]), argb(p.colors[3]), argb(p.colors[4]));
        assert!((0..3).all(|i| near(c0[2][i], c_1[i]) && near(c1[2][i], c_2[i])), "{name}: colours 1 and 2");
        assert!(near(c0[3][3], c_3[3]) && near(c1[3][3], c_4[3]), "{name}: colours 3 and 4");
        // Our values: colour 5 (the highlight) black.
        c0[5] = [0.0; 4];
        let run = |c0: &[[f32; 4]; 9], c1: &[[f32; 4]; 9], eye: [f32; 4], cube: [f32; 4]| {
            let u = shaders::psh::interp::Uniforms {
                c0: *c0,
                c1: *c1,
                ..Default::default()
            };
            let t = Texels([[0.5, 0.5, 0.5, 1.0], cube, [0.5, 0.5, 1.0, 1.0], [0.5, 0.5, 0.5, 1.0]]);
            let inputs = shaders::psh::interp::Inputs {
                d0: eye,
                d1: [0.5, 0.5, 1.0, 1.0],
                front: true,
                ..Default::default()
            };
            shaders::psh::interp::run(&def, &shaders::psh::PixelOptions::default(), &inputs, &u, &t).unwrap()
        };
        // The reflection: the colour with the cube map less without it.
        let cube = [0.6, 0.4, 0.2, 0.5];
        let reflection = |tints: [[f32; 3]; 2], bright: [f32; 2], eye: [f32; 4]| {
            let (mut a, mut b) = (c0, c1);
            a[2][..3].copy_from_slice(&tints[0]);
            b[2][..3].copy_from_slice(&tints[1]);
            a[3][3] = bright[0];
            b[3][3] = bright[1];
            let with = run(&a, &b, eye, cube);
            let without = run(&a, &b, eye, [0.0, 0.0, 0.0, cube[3]]);
            [with[0] - without[0], with[1] - without[1], with[2] - without[2]]
        };
        let facing = [0.5, 0.5, 1.0, 1.0];
        let grazing = [1.0, 0.5, 0.5, 1.0];
        let (p1, p2) = ([0.8, 0.4, 0.2], [0.2, 0.4, 0.8]);
        for (eye, own) in [(facing, 0usize), (grazing, 1usize)] {
            let base = {
                let mut t = [p2, p2];
                t[own] = p1;
                let mut b = [0.25, 0.25];
                b[own] = 0.5;
                reflection(t, b, eye)
            };
            assert!(base.iter().all(|c| *c > 1e-3), "{name}: no reflection {base:?}");
            // The other angle's tint and brightness don't show.
            let mut t = [p1, p1];
            t[1 - own] = [1.0, 1.0, 1.0];
            let mut b = [0.5, 0.5];
            b[1 - own] = 1.0;
            let other = reflection(t, b, eye);
            assert!((0..3).all(|i| near(other[i], base[i])), "{name}: {own}: {other:?} vs {base:?}");
            // Proportional to tint × cube per channel, and to brightness.
            let k = base[0] / (p1[0] * cube[0]);
            assert!((0..3).all(|i| (base[i] - k * p1[i] * cube[i]).abs() < 4e-3), "{name}: {base:?} not tint × cube");
            let mut b = [0.25, 0.25];
            b[own] = 0.25;
            let mut t = [p2, p2];
            t[own] = p1;
            let half = reflection(t, b, eye);
            assert!((0..3).all(|i| (half[i] * 2.0 - base[i]).abs() < 4e-3), "{name}: brightness {half:?} vs {base:?}");
        }
        checked += 1;
    }
    eprintln!("{checked} retail instances");
    assert!(checked > 0);
}

/// Every animated retail `two_alpha_clouds` instance on the disc, and
/// every `two_add_clouds` and `plasma_alpha` one animating only one map
/// (`cr_stream`, `needler_ammo_glow`), has [`shad::CLOUDS_TREE`]'s tree, and its ten transform components mean
/// what [`shad::TextureScroll`] writes: 1 and 2 the tile's u and v scale
/// (its rows' values), 0 and 3 one, 6 to 9 zero, the time-driven ones
/// among 4 and 5 (the offsets). Evaluated with the engine's evaluator
/// port (`tags::effects::function`) at time 0.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn cloud_scroll_matches_retail_animated_instances() {
    let disc = std::env::var("H2_DISC").expect("set H2_DISC");
    let tree = &shad::CLOUDS_TREE;
    let mut seen = HashSet::new();
    let mut checked = 0;
    let mut additive = 0;
    let mut plasma_second = 0;
    for (name, base, size) in h2_maps(&disc) {
        let mut map = open(&disc, base, size);
        let Ok(lib) = ShaderLibrary::read(&mut map) else { continue };
        let ids: Vec<(TagId, String)> = map
            .tags()
            .iter()
            .filter(|t| t.group == SHAD && t.location.is_some())
            .map(|t| (t.id, t.name.clone().unwrap_or_default()))
            .collect();
        for (id, sname) in ids {
            let Ok(sh) = lib.shader(id) else { continue };
            let stem = map.tag(sh.template.id).ok().and_then(|t| t.name.clone()).unwrap_or_default();
            let plasma = stem == shad::PLASMA_ALPHA.stem;
            let add = stem == shad::TWO_ADD_CLOUDS.stem || plasma;
            if (stem != shad::SKY_CLOUDS.stem && !add) || !seen.insert(sname.clone()) {
                continue;
            }
            let p = sh.compiled().unwrap();
            if p.properties.is_empty() || (add && p.animations.len() != tree.bindings.len()) {
                continue;
            }
            additive += usize::from(add);
            let at = format!("{name}: {sname}");
            assert_eq!(p.lods.len(), 1, "{at}");
            assert_eq!(p.lods[0].layer_mask, 1 << tree.animated_layer, "{at}");
            assert_eq!((p.lods[0].layers.start, u16::from(p.lods[0].layers.count)), (0, tree.layers), "{at}");
            for (k, l) in p.layers.iter().enumerate() {
                let want = match (k as u16).cmp(&tree.animated_layer) {
                    std::cmp::Ordering::Less => (0, 0),
                    std::cmp::Ordering::Equal => (0, 1),
                    std::cmp::Ordering::Greater => (1, 0),
                };
                assert_eq!((l.start, u16::from(l.count)), want, "{at}: layer {k}");
            }
            let a = &p.implementations[0];
            let got = [a.bitmaps, a.render_states, a.stage_states, a.pixel_constants, a.vertex_constants]
                .map(|r| (r.start, u16::from(r.count)));
            assert_eq!(got, tree.implementation, "{at}");
            let binds: Vec<[u8; 4]> = p.animations.iter().map(|b| [b.target, b.b1, b.b2, b.properties]).collect();
            // A plasma_alpha may scroll its first noise instead
            // (`glass_gravunit_glow`): bitmap target 0 and binding words
            // 0x01d2 and 0x01f3, `c[20]` and `c[21]` (register 2 and 3 of
            // bank 1), bitmap 0's rows. The tree the converter writes
            // scrolls the second (`needler_ammo_glow`).
            let first = binds == PLASMA_FIRST_NOISE;
            if !(plasma && first) {
                assert_eq!(binds, tree.bindings, "{at}");
            }
            plasma_second += usize::from(plasma && !first);
            assert_eq!(p.property_refs.len(), 10, "{at}");
            // Component -> value at time 0, and whether time drives it.
            let mut comp = [(f32::NAN, false); 10];
            for r in &p.property_refs {
                let prop = &p.properties[r.property as usize];
                let f = tags::effects::function::Function::parse(&prop.function).unwrap();
                let v = f.evaluate(0.0, 0.0).clamp(0.0, 1.0);
                let v = if f.is_raw_output() { v } else { (f.range[1] - f.range[0]) * v + f.range[0] };
                let timed = f.kind != tags::effects::function::FunctionType::Constant;
                comp[r.component as usize] = (v, timed);
            }
            // The scrolled pair: vectors 0 and 1, plasma_alpha's 2 and 3
            // (0 and 1 when it scrolls its first noise).
            let row = if plasma && !first { 2 } else { 0 };
            assert_eq!(comp[1].0, p.vectors[row][0], "{at}: u scale");
            assert_eq!(comp[2].0, p.vectors[row + 1][1], "{at}: v scale");
            assert!(comp[0] == (1.0, false) && comp[3] == (1.0, false), "{at}: {comp:?}");
            assert!(comp[6..].iter().all(|c| *c == (0.0, false)), "{at}: {comp:?}");
            assert!(comp[4].1 || comp[5].1, "{at}: an offset scrolls");
            assert!(!comp[1].1 && !comp[2].1, "{at}");
            checked += 1;
        }
    }
    eprintln!(
        "{checked} animated cloud layers, {additive} of them two_add_clouds or plasma_alpha, \
         {plasma_second} plasma_alpha scrolling its second noise"
    );
    assert!(checked > additive && additive > 0 && plasma_second > 0);
}

/// A retail `plasma_alpha` scrolling its first noise (bitmap 0) rather
/// than [`shad::CLOUDS_TREE`]'s second.
const PLASMA_FIRST_NOISE: [[u8; 4]; 3] = [[210, 1, 0, 0], [243, 1, 0, 0], [0, 0, 0, 0]];

/// A texture's kind as the slot needs it: Halo 1's "white" placeholder
/// is a 2D texture.
fn h1_kind(h1: &H1Map, id: h1_map::TagId) -> Option<TextureKind> {
    let t = h1.tag(id).ok()?;
    let b = h1_map::bitmap::Bitmap::read(h1, t).ok()?;
    Some(match b.images.first()?.kind {
        h1_map::bitmap::ImageKind::D2 | h1_map::bitmap::ImageKind::White => TextureKind::D2,
        h1_map::bitmap::ImageKind::D3 => TextureKind::D3,
        h1_map::bitmap::ImageKind::Cube => TextureKind::Cube,
        h1_map::bitmap::ImageKind::Other(v) => TextureKind::Unknown(v),
    })
}

fn h2_kind<R: std::io::Read + std::io::Seek>(map: &mut Map<R>, id: TagId) -> Option<TextureKind> {
    match DecodedTag::read(map, id).ok()?.data {
        TagData::Bitmap(b) => Some(b.images.first()?.kind),
        _ => None,
    }
}

/// Every texture a rebuilt shader binds is a kind (2D, cube, volume)
/// its stem samples at that slot: a kind retail instances of the stem
/// bind there (Halo 2 disc; one kind per slot, except `water_pool`'s
/// reflection, a cube on 5 and 2D on 9), for the base's default bitmaps
/// the layout names and every Halo 1 map each Halo 1 shader (and each
/// fallback) puts in a slot. A cube in a slot the stem samples as 2D
/// stops the draw (`bumpenvmap needs a D2 texture, bound Cube`).
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn every_rebuilt_bitmap_is_its_slots_retail_kind() {
    let h1_iso = std::env::var("H1_ISO").expect("set H1_ISO");
    let disc = std::env::var("H2_DISC").expect("set H2_DISC");
    // Stem -> slot -> kinds seen on retail instances.
    let mut retail: HashMap<&str, BTreeMap<usize, Vec<TextureKind>>> = HashMap::new();
    let mut seen = HashSet::new();
    let mut coag = None;
    for (name, base, size) in h2_maps(&disc) {
        if name == "coagulation" {
            coag = Some((base, size));
        }
        let mut map = open(&disc, base, size);
        let Ok(lib) = ShaderLibrary::read(&mut map) else { continue };
        let ids: Vec<(TagId, String)> = map
            .tags()
            .iter()
            .filter(|t| t.group == SHAD && t.location.is_some())
            .map(|t| (t.id, t.name.clone().unwrap_or_default()))
            .collect();
        for (id, sname) in ids {
            let Ok(sh) = lib.shader(id) else { continue };
            let stem = map.tag(sh.template.id).ok().and_then(|t| t.name.clone()).unwrap_or_default();
            let Some(layout) = shad::LAYOUTS.iter().find(|l| l.stem == stem) else { continue };
            if !seen.insert(sname) {
                continue;
            }
            let Ok(p) = sh.compiled() else { continue };
            let bitmaps: Vec<TagId> = p.bitmaps.iter().map(|b| b.bitmap).collect();
            for (k, b) in bitmaps.into_iter().enumerate() {
                if b == TagId::NULL || b.0 == u32::MAX {
                    continue;
                }
                if let Some(kind) = h2_kind(&mut map, b) {
                    let v = retail.entry(layout.stem).or_default().entry(k).or_default();
                    if !v.contains(&kind) {
                        v.push(kind);
                    }
                }
            }
        }
    }
    let mut failures = Vec::new();
    let slot_kinds = |stem: &str, k: usize| -> Option<Vec<TextureKind>> {
        retail.get(stem)?.get(&k).cloned()
    };
    for l in shad::LAYOUTS {
        let Some(slots) = retail.get(l.stem) else {
            failures.push(format!("{}: no retail instance", l.stem));
            continue;
        };
        for (k, kinds) in slots {
            let mixed = l.stem == shad::WATER_POOL.stem && *k == 1;
            if kinds.len() != 1 && !mixed {
                failures.push(format!("{} slot {k}: retail kinds {kinds:?}", l.stem));
            }
        }
        eprintln!(
            "{}: {:?}",
            l.stem.rsplit('\\').next().unwrap(),
            (0..l.bitmaps.len()).map(|k| slot_kinds(l.stem, k)).collect::<Vec<_>>()
        );
    }
    // The base's default bitmaps.
    let (b, s) = coag.expect("coagulation");
    let mut base = open(&disc, b, s);
    let find = |base: &Map<_>, path: &str| {
        base.tags()
            .iter()
            .find(|t| t.group == FourCC(*b"bitm") && t.name.as_deref() == Some(path))
            .map(|t| t.id)
    };
    for l in shad::LAYOUTS {
        for (k, bm) in l.bitmaps.iter().enumerate() {
            let f = match bm {
                Bm::Role(_, f) | Bm::Fixed(f) => *f,
                Bm::Null => continue,
            };
            let id = find(&base, f.path()).unwrap_or_else(|| panic!("coagulation lacks {}", f.path()));
            let got = h2_kind(&mut base, id);
            if let Some(want) = slot_kinds(l.stem, k)
                && !got.is_some_and(|g| want.contains(&g))
            {
                failures.push(format!("{} slot {k}: default {} is {got:?}, retail {want:?}", l.stem, f.path()));
            }
        }
    }
    // Every Halo 1 shader's maps, in every link of its chain.
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&h1_iso).unwrap())).unwrap();
    let h1disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let names: Vec<&str> = CAMPAIGN
        .iter()
        .copied()
        .chain(h1_convert::convert::MAPS.iter().map(|m| m.0))
        .collect();
    let mut checked = 0;
    for name in names {
        let Some(e) = h1disc.map(name).cloned() else { continue };
        let h1 = H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap().with_bump_palette(h1disc.bump_palette.clone().ok());
        for tag in h1.tags() {
            if !shad::H1_GROUPS.contains(&tag.group.to_string().as_str()) {
                continue;
            }
            let Some(s) = shad::read_h1(&h1, tag) else { continue };
            for c in s.chain() {
                for (role, m) in &c.maps {
                    let Some(k) = c
                        .layout
                        .bitmaps
                        .iter()
                        .position(|b| matches!(b, Bm::Role(r, _) if r == role))
                    else {
                        failures.push(format!("{name}: {}: {role:?} has no slot", tag.name));
                        continue;
                    };
                    let (Some(want), got) = (slot_kinds(c.layout.stem, k), h1_kind(&h1, m.bitmap)) else {
                        continue;
                    };
                    checked += 1;
                    if !got.is_some_and(|g| want.contains(&g)) {
                        let bname = h1.tag(m.bitmap).map(|t| t.name.clone()).unwrap_or_default();
                        failures.push(format!(
                            "{name}: {} on {}: {role:?} slot {k} wants {want:?}, {bname} is {got:?}",
                            tag.name,
                            c.layout.stem.rsplit('\\').next().unwrap()
                        ));
                    }
                }
            }
        }
    }
    eprintln!("{checked} Halo 1 maps checked, {} failures", failures.len());
    for f in failures.iter().take(60) {
        eprintln!("  {f}");
    }
    assert!(checked > 0);
    assert!(failures.is_empty(), "{} failures", failures.len());
}

/// Every retail `water_pool` instance has [`shad::WATER_TREE`] and the
/// component values its doc gives: the frame (time-driven identity over
/// 0..17), vector 0's x and y in components 1 and 2 (when constant), one
/// in 3, vector 0's z and w in 4 and 5, zeros after; bitmaps 0, 3 and 4
/// 2D. Evaluated at time 0 with `tags::effects::function`.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn water_pool_instances_share_one_tree() {
    use tags::effects::function::{Function, FunctionType};
    let disc = std::env::var("H2_DISC").expect("set H2_DISC");
    let tree = &shad::WATER_TREE;
    let mut seen = HashSet::new();
    let mut checked = 0;
    let mut reflections: BTreeMap<String, usize> = BTreeMap::new();
    for (name, base, size) in h2_maps(&disc) {
        let mut map = open(&disc, base, size);
        let Ok(lib) = ShaderLibrary::read(&mut map) else { continue };
        let ids: Vec<(TagId, String)> = map
            .tags()
            .iter()
            .filter(|t| t.group == SHAD && t.location.is_some())
            .map(|t| (t.id, t.name.clone().unwrap_or_default()))
            .collect();
        for (id, sname) in ids {
            let Ok(sh) = lib.shader(id) else { continue };
            let stem = map.tag(sh.template.id).ok().and_then(|t| t.name.clone()).unwrap_or_default();
            if !stem.ends_with("\\water_pool") || !seen.insert(sname.clone()) {
                continue;
            }
            let p = sh.compiled().unwrap().clone();
            let at = format!("{name}: {sname}");
            assert_eq!(p.lods.len(), 1, "{at}");
            assert_eq!(p.lods[0].layer_mask, 1 << tree.animated_layer, "{at}");
            assert_eq!(p.layers.len(), usize::from(tree.layers), "{at}");
            let a = &p.implementations[0];
            let got = [a.bitmaps, a.render_states, a.stage_states, a.pixel_constants, a.vertex_constants]
                .map(|r| (r.start, u16::from(r.count)));
            assert_eq!(got, tree.implementation, "{at}");
            let binds: Vec<[u8; 4]> = p.animations.iter().map(|b| [b.target, b.b1, b.b2, b.properties]).collect();
            assert_eq!(binds, tree.bindings, "{at}");
            assert_eq!(p.property_refs.len(), 10, "{at}");
            let mut comp = [(f32::NAN, FunctionType::Constant, [0.0f32; 2]); 10];
            for r in &p.property_refs {
                let prop = &p.properties[r.property as usize];
                let f = Function::parse(&prop.function).unwrap();
                let v = f.evaluate(0.0, 0.0).clamp(0.0, 1.0);
                let v = if f.is_raw_output() { v } else { (f.range[1] - f.range[0]) * v + f.range[0] };
                comp[r.component as usize] = (v, f.kind, f.range);
            }
            let v0 = p.vectors[0];
            assert!(comp[0].1 == FunctionType::Identity && comp[0].2 == [0.0, 17.0], "{at}: frame {:?}", comp[0]);
            for (c, want) in [(1, v0[0]), (2, v0[1]), (3, 1.0), (4, v0[2]), (5, v0[3])] {
                if comp[c].1 == FunctionType::Constant {
                    assert_eq!(comp[c].0, want, "{at}: component {c}");
                }
            }
            assert!(comp[6..].iter().all(|c| c.0 == 0.0 && c.1 == FunctionType::Constant), "{at}");
            for k in [0, 3, 4] {
                assert_eq!(h2_kind(&mut map, p.bitmaps[k].bitmap), Some(TextureKind::D2), "{at}: bitmap {k}");
            }
            let r = format!("{:?}", h2_kind(&mut map, p.bitmaps[1].bitmap));
            *reflections.entry(r).or_default() += 1;
            checked += 1;
        }
    }
    eprintln!("{checked} retail water_pool instances; reflection kinds {reflections:?}");
    assert_eq!(checked, 14);
}

/// Retail's ammunition counters: every `shad` whose animated property
/// reads `primary_ammunition_ones` or `_tens` is on `illum_detail` with
/// [`shad::COUNTER_TREE`], its digits (ten images) in bitmap 0, and the
/// ten properties [`shad::counter_properties`] writes for its input: the
/// battle rifle's `ones` and `tens`, what `h1_objects` draws Halo 1's
/// assault rifle counter with.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn ammunition_counter_instances_share_one_tree() {
    use tags::effects::function::{Function, FunctionType};
    let disc = std::env::var("H2_DISC").expect("set H2_DISC");
    let tree = &shad::COUNTER_TREE;
    let mut seen = HashSet::new();
    let mut inputs: BTreeMap<String, usize> = BTreeMap::new();
    for (name, base, size) in h2_maps(&disc) {
        let mut map = open(&disc, base, size);
        let Ok(lib) = ShaderLibrary::read(&mut map) else {
            continue;
        };
        let strings = map.strings().to_vec();
        // String ID 0 is no string (a time-driven property).
        let sid = |id: u32| match id {
            0 => String::new(),
            _ => strings
                .get((id & 0x00ff_ffff) as usize)
                .cloned()
                .flatten()
                .unwrap_or_default(),
        };
        let ids: Vec<(TagId, String)> = map
            .tags()
            .iter()
            .filter(|t| t.group == SHAD && t.location.is_some())
            .map(|t| (t.id, t.name.clone().unwrap_or_default()))
            .collect();
        for (id, sname) in ids {
            let Ok(sh) = lib.shader(id) else { continue };
            let Ok(p) = sh.compiled() else { continue };
            let p = p.clone();
            let Some(input) = p
                .properties
                .iter()
                .map(|q| sid(q.input))
                .find(|s| shad::AMMUNITION_DIGITS.contains(&s.as_str()))
            else {
                continue;
            };
            if !seen.insert(sname.clone()) {
                continue;
            }
            let at = format!("{name}: {sname}");
            let stem = map
                .tag(sh.template.id)
                .ok()
                .and_then(|t| t.name.clone())
                .unwrap_or_default();
            assert_eq!(stem, shad::ILLUM_DETAIL.stem, "{at}");
            assert_eq!(p.lods.len(), 1, "{at}");
            assert_eq!(p.lods[0].layer_mask, 1 << tree.animated_layer, "{at}");
            assert_eq!(p.layers.len(), usize::from(tree.layers), "{at}");
            let a = &p.implementations[0];
            let got = [
                a.bitmaps,
                a.render_states,
                a.stage_states,
                a.pixel_constants,
                a.vertex_constants,
            ]
            .map(|r| (r.start, u16::from(r.count)));
            assert_eq!(got, tree.implementation, "{at}");
            let binds: Vec<[u8; 4]> = p
                .animations
                .iter()
                .map(|b| [b.target, b.b1, b.b2, b.properties])
                .collect();
            assert_eq!(binds, tree.bindings, "{at}");
            let want = shad::counter_properties(
                shad::AMMUNITION_DIGITS
                    .iter()
                    .copied()
                    .find(|d| *d == input)
                    .unwrap(),
            );
            assert_eq!(p.property_refs.len(), want.len(), "{at}");
            for r in &p.property_refs {
                let (k, c) = (r.property as usize, r.component as usize);
                assert_eq!(k, c, "{at}: property {k} drives component {c}");
                let (got, w) = (&p.properties[k], &want[k]);
                assert_eq!(
                    sid(got.input),
                    w.input.unwrap_or(""),
                    "{at}: property {k}'s input"
                );
                let (g, f) = (
                    Function::parse(&got.function).unwrap(),
                    Function::parse(&w.function).unwrap(),
                );
                assert_eq!(g.kind, f.kind, "{at}: property {k}");
                match g.kind {
                    FunctionType::Identity => assert_eq!(g.range, f.range, "{at}: property {k}"),
                    _ => assert_eq!(g.range[0], f.range[0], "{at}: property {k}"),
                }
            }
            assert_eq!(
                p.properties[0].function.len(),
                0x14,
                "{at}: an identity, no payload"
            );
            assert!(matches!(
                Function::parse(&p.properties[0].function).map(|f| f.kind),
                Ok(FunctionType::Identity)
            ));
            let digits = p.bitmaps[0].bitmap;
            if let Ok(TagData::Bitmap(bm)) = DecodedTag::read(&mut map, digits).map(|d| d.data) {
                assert_eq!(bm.images.len(), 10, "{at}: ten digits");
            }
            *inputs.entry(input).or_default() += 1;
        }
    }
    eprintln!("retail ammunition counters by input: {inputs:?}");
    for d in shad::AMMUNITION_DIGITS {
        assert!(inputs.get(d).is_some_and(|n| *n > 0), "no retail {d}");
    }
}

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn command_display_multiplies_the_atlas_by_the_noise() {
    let path = std::env::var("H1_ISO").expect("set H1_ISO");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(path).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let h1 = disc.read_map(&mut iso, "a10").unwrap();
    let read = |name: &str| {
        let path = format!(r"levels\a10\devices\command display\shaders\{name}");
        let tag = h1.tags().iter().find(|t| t.name == path).unwrap();
        shad::read_h1(&h1, tag).unwrap()
    };
    for name in [
        "indicators",
        "trajectory a",
        "trajectory b",
        "trajectory c",
        "trajectory d",
        "trajectory e",
    ] {
        let s = read(name);
        assert_eq!(s.layout, &shad::TWO_ADD_CLOUDS, "{name}");
        let role = |r: Role| s.maps.iter().find(|(x, _)| *x == r).unwrap().1;
        let (mask, tile) = (role(Role::Mask), role(Role::Tile));
        assert_eq!(mask.scale, [1.0; 2]);
        assert_eq!(tile.scale, [0.1; 2]);
        let atlas = &h1.tag(mask.bitmap).unwrap().name;
        let noise = &h1.tag(tile.bitmap).unwrap().name;
        assert!(atlas.ends_with(r"\bitmaps\command display"));
        assert!(noise.ends_with(r"\bitmaps\static blue-v"));
        assert_eq!(s.fallback.unwrap().maps, [(Role::Base, mask)]);
    }
    assert_eq!(read("poa peremeter grid").layout, &shad::ONE_ALPHA_ENV);
    assert_eq!(read("poa").layout, &shad::ONE_ADD_ILLUM);
}

/// Halo 1's additive chicago multiply chains: every one drawn by a model
/// on the disc (D: seven, all fade when parallel) draws on
/// `two_add_clouds`, two maps multiplied, scrolling and faded, the rest
/// folded into the tint. Blood Gulch's teleporter cone in detail: the
/// first dust scrolls on the tile (u 6 s, v −20 s), the green ramp
/// `teleporter_dust` is the still map at 1×1.05, the second dust's mean
/// grey (halved for the stem's doubling) is the tint; opaque facing the
/// eye, gone at a grazing angle. Without the stem: the ramp alone on
/// `one_add_illum`, both dusts' means folded in.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn additive_chicago_chains_draw_two_maps_scrolling_and_faded() {
    let h1_iso = std::env::var("H1_ISO").expect("set H1_ISO");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&h1_iso).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let mut read = |name: &str| {
        let e = disc.map(name).cloned().unwrap();
        H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap().with_bump_palette(disc.bump_palette.clone().ok())
    };
    let chains = [
        (
            "bloodgulch",
            r"scenery\teleporter_base\shaders\teleporter_cone",
        ),
        (
            "a50",
            r"levels\a50\devices\light_ceiling\shaders\volumetric light cone small",
        ),
        (
            "a50",
            r"levels\a50\devices\light_ground\shaders\volumetric light cone ground",
        ),
        ("b40", r"levels\b40\shaders\b40_foglamp"),
        ("a10", r"vehicles\fighterbomber\shaders\afterburners"),
        ("a10", r"vehicles\pelican\shaders\hover thrusters"),
        ("a10", r"vehicles\pelican\shaders\jet thrusters"),
    ];
    let mut maps: HashMap<&str, H1Map> = HashMap::new();
    for (map, shader) in chains {
        let h1 = maps.entry(map).or_insert_with(|| read(map));
        let tag = h1.tags().iter().find(|t| t.name == shader).unwrap();
        let s = shad::read_h1(h1, tag).unwrap();
        assert_eq!(s.layout.stem, shad::TWO_ADD_CLOUDS.stem, "{shader}");
        let t = s.extras.tint.unwrap();
        assert_eq!(
            (t.perpendicular, t.parallel),
            (1.0, 0.0),
            "{shader}: fades when parallel"
        );
        assert!(
            t.color.iter().all(|c| (0.0..=1.0).contains(c)),
            "{shader}: {t:?}"
        );
        let f = s.fallback.as_deref().unwrap();
        assert_eq!(f.layout.stem, shad::ONE_ADD_ILLUM.stem, "{shader}");
        eprintln!(
            "{map}: {shader}: tint {:?}, scroll {:?}",
            t.color, s.extras.scroll
        );
    }

    let h1 = &maps["bloodgulch"];
    let name = |id: h1_map::TagId| h1.tag(id).unwrap().name.clone();
    let tag = h1.tags().iter().find(|t| t.name == chains[0].1).unwrap();
    let s = shad::read_h1(h1, tag).unwrap();
    let role = |r: Role| s.maps.iter().find(|(x, _)| *x == r).unwrap().1;
    let dust = r"scenery\teleporter_base\bitmaps\base volumetric dust";
    let ramp = r"scenery\teleporter_base\bitmaps\teleporter_dust";
    assert_eq!(name(role(Role::Tile).bitmap), dust);
    assert_eq!(name(role(Role::Mask).bitmap), ramp);
    assert_eq!(role(Role::Mask).scale, [1.0, 1.05]);
    let [u, v] = s.extras.scroll.unwrap();
    let (u, v) = (u.unwrap(), v.unwrap());
    assert_eq!((u.period, u.from, u.to), (6.0, 0.0, 1.0));
    assert_eq!(
        (v.period, v.from, v.to),
        (20.0, 1.0, 0.0),
        "negative period: backwards"
    );
    let grey = shad::h1_mean_color(h1, role(Role::Tile).bitmap).unwrap();
    let green = shad::h1_mean_color(h1, role(Role::Mask).bitmap).unwrap();
    assert!(
        green[1] > 2.0 * green[0] && green[1] > 2.0 * green[2],
        "the ramp is green: {green:?}"
    );
    assert!(
        (grey[0] - grey[1]).abs() < 0.05 && (grey[1] - grey[2]).abs() < 0.05,
        "{grey:?}"
    );
    let t = s.extras.tint.unwrap();
    for c in 0..3 {
        assert!((t.color[c] - grey[c] * 0.5).abs() < 1e-5, "{t:?} {grey:?}");
    }
    let f = s.fallback.as_deref().unwrap();
    assert_eq!(f.maps.len(), 1);
    assert_eq!(name(f.maps[0].1.bitmap), ramp);
    let t = f.extras.tint.unwrap();
    for c in 0..3 {
        assert!(
            (t.color[c] - grey[c] * grey[c]).abs() < 1e-5,
            "{t:?} {grey:?}"
        );
    }
}

/// Halo 1's plasma `sotr` (`shad::is_plasma`) over the whole disc: the
/// shaders that match are exactly the twelve plasma programs (and b40's
/// structure `b40_shaftenergy`), each on `plasma_alpha`; every other
/// `sotr` uses a different program. Blood Gulch's teleporter shield in
/// detail: `energy plasma` on bitmaps 0 and 1, the second scrolling as
/// Halo 1's map 1 does (u 11 s, v 7 s backwards), the shield picture as
/// the mask, faded when parallel. Every `sotr` is listed by what it
/// becomes (`--nocapture`).
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn plasma_sotrs_draw_on_plasma_alpha_and_no_other_sotr_does() {
    let h1_iso = std::env::var("H1_ISO").expect("set H1_ISO");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&h1_iso).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let names: Vec<&str> = CAMPAIGN
        .iter()
        .copied()
        .chain(h1_convert::convert::MAPS.iter().map(|m| m.0))
        .collect();
    let want: HashSet<&str> = [
        r"characters\jackal\shaders\jackal shield",
        r"scenery\c_field_generator\shaders\generator shield",
        r"powerups\active camoflage\shaders\active camoflage",
        r"vehicles\c_dropship\shaders\dropshield tractor beam",
        r"weapons\needler\shaders\needler core",
        r"powerups\needler ammo\shaders\needler ammo glow",
        r"vehicles\c gun turret\shaders\beam tendril",
        r"levels\c20\devices\index platform\shaders\beam tendril",
        r"powerups\over shield\shaders\over shield",
        r"levels\a50\devices\prison door\shaders\prison energy door",
        r"levels\a50\devices\shuttle bay doors\shaders\shuttle bay doors",
        r"scenery\teleporter_shield\shaders\teleporter_shield",
        r"levels\b40\shaders\b40_shaftenergy",
    ]
    .into_iter()
    .collect();
    let mut got: BTreeMap<String, String> = BTreeMap::new();
    let mut shield = None;
    for name in names {
        let Some(e) = disc.map(name).cloned() else {
            continue;
        };
        let h1 = H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap().with_bump_palette(disc.bump_palette.clone().ok());
        for tag in h1.tags() {
            if tag.group.to_string() != "sotr" || got.contains_key(&tag.name) {
                continue;
            }
            let Some(s) = shad::read_h1(&h1, tag) else {
                got.insert(tag.name.clone(), "no map read".into());
                continue;
            };
            got.insert(
                tag.name.clone(),
                s.layout.stem.rsplit('\\').next().unwrap().into(),
            );
            if tag.name == r"scenery\teleporter_shield\shaders\teleporter_shield"
                && shield.is_none()
            {
                let n = |id: h1_map::TagId| h1.tag(id).unwrap().name.clone();
                let maps: Vec<(Role, String, [f32; 2])> = s
                    .maps
                    .iter()
                    .map(|(r, m)| (*r, n(m.bitmap), m.scale))
                    .collect();
                shield = Some((maps, s.extras.clone()));
            }
        }
    }
    for (n, l) in &got {
        eprintln!("  {l:<14} {n}");
    }
    let plasma: HashSet<&str> = got
        .iter()
        .filter(|(_, l)| l.as_str() == "plasma_alpha")
        .map(|(n, _)| n.as_str())
        .collect();
    assert_eq!(plasma, want);

    let (maps, extras) = shield.unwrap();
    let plasma_map = r"levels\a50\devices\prison door\bitmaps\energy plasma".to_owned();
    assert_eq!(
        maps,
        vec![
            (Role::Base, plasma_map.clone(), [1.0, 1.0]),
            (Role::Tile, plasma_map, [1.0, 1.0]),
            (
                Role::Mask,
                r"scenery\teleporter_shield\bitmaps\teleporter_shield".to_owned(),
                [1.0, 1.0]
            ),
        ]
    );
    let [u, v] = extras.scroll.unwrap();
    let (u, v) = (u.unwrap(), v.unwrap());
    assert_eq!((u.period, u.from, u.to), (11.0, 0.0, 1.0));
    assert_eq!((v.period, v.from, v.to), (7.0, 0.0, -1.0));
    let t = extras.tint.unwrap();
    assert_eq!((t.perpendicular, t.parallel), (1.0, 0.0));
    // Colours 0 and 1 the glow, 2 and 3 the lit band, each pair equal
    // (`teleporter_receiver_brightness_against_halo1` checks the values).
    assert_eq!(extras.colors.iter().map(|c| c.0).collect::<Vec<_>>(), [0, 1, 2, 3]);
    assert_eq!(extras.colors[0].1, extras.colors[1].1);
    assert_eq!(extras.colors[2].1, extras.colors[3].1);
    assert!(extras.brightest_mask.is_some_and(|g| (g - 1.329).abs() < 1e-3));
}

/// A Halo 1 bitmap's first image as RGBA8 texels, 0 to 1.
fn h1_texels(h1: &H1Map, id: h1_map::TagId) -> Vec<[f32; 4]> {
    use h1_assets::bitmaps::BitmapExt;
    let b = h1_map::bitmap::Bitmap::read(h1, h1.tag(id).unwrap()).unwrap();
    let img = b.decode(h1, 0, 0).unwrap();
    img.rgba
        .as_chunks::<4>().0.iter()
        .map(|p| [0, 1, 2, 3].map(|k| f32::from(p[k]) / 255.0))
        .collect()
}

/// Per channel: the largest, and the mean, of `f` over `texels`.
fn peak_and_mean(texels: &[[f32; 4]], f: impl Fn(&[f32; 4]) -> [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let mut peak = [0.0f32; 3];
    let mut sum = [0.0f64; 3];
    for t in texels {
        let v = f(t);
        for k in 0..3 {
            peak[k] = peak[k].max(v[k]);
            sum[k] += f64::from(v[k]);
        }
    }
    (peak, sum.map(|s| (s / texels.len() as f64) as f32))
}

/// Blood Gulch's teleporter receiver, how bright the conversion draws it
/// against Halo 1, face on (both fade alphas 1), per channel.
///
/// The cone: Halo 1 adds `factor × dust × dust × ramp` (the chain's
/// product, `factor` 2 per double multiply); the conversion adds
/// `tile × ramp × 2 × tint` (`two_add_clouds`). The dusts scroll apart, so
/// over time Halo 1's mean is the product of the maps' means and its peak
/// at most the product of their peaks. The conversion's mean must equal
/// Halo 1's; its peak is lower, the dropped dust drawn as its mean.
///
/// The shield: Halo 1's last stage adds `picture.rgb × (band + c0)`, the
/// band 1 but for thin dark lines and `c0` (the glow) stage 6's lower
/// bound, the object having no A output; the conversion
/// (`plasma_alpha`, `shad::PlasmaLight`) adds `mask.a × (colour 2 × q +
/// colour 0 × s)`, the mask the picture with its brightness as alpha.
/// Compared per texel of the picture, lit (Halo 1's band and the stem's
/// `q` 1, `s` 0) and on a dark line (band and `q` 0, `s` at most 1):
/// peaks and means within the tolerances the asserts give.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn teleporter_receiver_brightness_against_halo1() {
    let h1_iso = std::env::var("H1_ISO").expect("set H1_ISO");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&h1_iso).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let e = disc.map("bloodgulch").cloned().unwrap();
    let h1 = H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap().with_bump_palette(disc.bump_palette.clone().ok());
    let find = |n: &str| h1.tags().iter().find(|t| t.name == n).unwrap();
    let near = |a: [f32; 3], b: [f32; 3], eps: f32| (0..3).all(|k| (a[k] - b[k]).abs() <= eps);
    let below = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| a[k] <= b[k] + 1e-3);

    // The cone.
    let tag = find(r"scenery\teleporter_base\shaders\teleporter_cone");
    let d = h1.tag_data(tag).unwrap();
    let (size, bitmap, _) = h1_convert::sky_shaders::SCHI_MAP;
    let elems = h1
        .block(
            h1_map::Block::read(d, h1_convert::sky_shaders::MAPS).unwrap(),
            size,
        )
        .unwrap();
    let mut factor = 1.0f32;
    let mut h1_peak = [1.0f32; 3];
    let mut h1_mean = [1.0f32; 3];
    let n = elems.len() / size;
    for (k, e) in elems.chunks_exact(size).enumerate() {
        if k + 1 < n {
            let f = u16::from_le_bytes([
                e[shad::CHICAGO_MAP_FUNCTION],
                e[shad::CHICAGO_MAP_FUNCTION + 1],
            ]);
            factor *= if f == shad::CHICAGO_DOUBLE_MULTIPLY {
                2.0
            } else {
                1.0
            };
        }
        let id = h1_map::TagRef::read(e, bitmap).unwrap().id;
        let (p, m) = peak_and_mean(&h1_texels(&h1, id), |t| [t[0], t[1], t[2]]);
        for c in 0..3 {
            h1_peak[c] *= p[c];
            h1_mean[c] *= m[c];
        }
    }
    let h1_peak = h1_peak.map(|x| (x * factor).min(1.0));
    let h1_mean = h1_mean.map(|x| (x * factor).min(1.0));
    let s = shad::read_h1(&h1, tag).unwrap();
    assert_eq!(s.layout.stem, shad::TWO_ADD_CLOUDS.stem);
    let role = |r: Role| s.maps.iter().find(|(x, _)| *x == r).unwrap().1.bitmap;
    let tint = s.extras.tint.unwrap().color;
    let (tp, tm) = peak_and_mean(&h1_texels(&h1, role(Role::Tile)), |t| [t[0], t[1], t[2]]);
    let (mp, mm) = peak_and_mean(&h1_texels(&h1, role(Role::Mask)), |t| [t[0], t[1], t[2]]);
    let conv_peak: [f32; 3] = std::array::from_fn(|c| (tp[c] * mp[c] * 2.0 * tint[c]).min(1.0));
    let conv_mean: [f32; 3] = std::array::from_fn(|c| (tm[c] * mm[c] * 2.0 * tint[c]).min(1.0));
    eprintln!(
        "cone: factor {factor}; Halo 1 peak {h1_peak:?} mean {h1_mean:?}; converted peak {conv_peak:?} mean {conv_mean:?}"
    );
    assert!(
        near(conv_mean, h1_mean, 0.01),
        "cone mean {conv_mean:?} vs Halo 1 {h1_mean:?}"
    );
    assert!(
        below(conv_peak, h1_peak),
        "cone peak {conv_peak:?} vs Halo 1 {h1_peak:?}"
    );

    // The shield.
    let tag = find(r"scenery\teleporter_shield\shaders\teleporter_shield");
    let d = h1.tag_data(tag).unwrap();
    let stages = h1
        .block(h1_map::Block::read(d, shad::SOTR_STAGES).unwrap(), 0x70)
        .unwrap();
    let last = &stages[6 * 0x70..7 * 0x70];
    let argb = |at: usize| -> [f32; 4] {
        std::array::from_fn(|k| {
            f32::from_le_bytes(last[at + 4 * k..at + 4 * k + 4].try_into().unwrap())
        })
    };
    // The object's A output drives colour 0 (flag bit 2) and the
    // teleporter exports none: the lower bound, (0, 0.329, 0.424).
    assert_ne!(
        u16::from_le_bytes([last[0], last[1]]) & shad::STAGE_A_OUT_COLOR0,
        0
    );
    let lo = argb(0x0c);
    let glow = [lo[1], lo[2], lo[3]];
    assert_eq!(shad::plasma_glow(&h1, d), Some(glow));
    let s = shad::read_h1(&h1, tag).unwrap();
    assert_eq!(s.layout.stem, shad::PLASMA_ALPHA.stem);
    let gain = s.extras.brightest_mask.unwrap();
    let picture_id = s
        .maps
        .iter()
        .find(|(r, _)| *r == Role::Mask)
        .unwrap()
        .1
        .bitmap;
    let picture = h1_texels(&h1, picture_id);
    // The derived mask as the converter writes it (DXT5), decoded.
    let alpha: Vec<f32> = {
        use h1_assets::bitmaps::decode_image;
        let b = h1_map::bitmap::Bitmap::read(&h1, h1.tag(picture_id).unwrap()).unwrap();
        let (img, px) =
            h1_assets::bitmaps::mask::brightest_into_alpha(&b.images[0], b.pixels(&h1, 0).unwrap(), gain)
                .unwrap();
        let levels = decode_image(&img, &px).unwrap();
        let l0 = levels.iter().find(|l| l.face == 0 && l.level == 0).unwrap();
        l0.rgba
            .as_chunks::<4>().0.iter()
            .map(|t| f32::from(t[3]) / 255.0)
            .collect()
    };
    assert_eq!(alpha.len(), picture.len());
    let colour = |k: usize| {
        let c = s.extras.colors.iter().find(|c| c.0 == k).unwrap().1;
        [16, 8, 0].map(|sh| ((c >> sh) & 0xff) as f32 / 255.0)
    };
    let (glow_colour, band_colour) = (colour(0), colour(2));
    assert_eq!((colour(1), colour(3)), (glow_colour, band_colour));
    // Lit (band 1): Halo 1 `min(1, picture × (1 + glow))`; the stem where
    // the noises agree (`s` 0, `q` 1): `mask.a × colour 2`.
    let k: Vec<usize> = (0..picture.len()).collect();
    let (h1_lit_peak, h1_lit_mean) = peak_and_mean(&picture, |t| {
        std::array::from_fn(|c| (t[c] * (1.0 + glow[c])).min(1.0))
    });
    let ours = |f: &dyn Fn(usize) -> [f32; 3]| {
        let rows: Vec<[f32; 4]> = k
            .iter()
            .map(|&i| {
                let v = f(i);
                [v[0], v[1], v[2], 0.0]
            })
            .collect();
        peak_and_mean(&rows, |t| [t[0], t[1], t[2]])
    };
    let (lit_peak, lit_mean) = ours(&|i| band_colour.map(|c| alpha[i] * c));
    // A dark line (Halo 1's band 0): Halo 1 `picture × glow`; the stem
    // there `mask.a × colour 0 × s`, at most `s` 1.
    let (h1_glow_peak, h1_glow_mean) =
        peak_and_mean(&picture, |t| std::array::from_fn(|c| t[c] * glow[c]));
    let (glow_peak, glow_mean) = ours(&|i| glow_colour.map(|c| alpha[i] * c));
    eprintln!(
        "shield: gain {gain}, colours 0/1 {glow_colour:?}, 2/3 {band_colour:?}\n\
         lit:  Halo 1 peak {h1_lit_peak:?} mean {h1_lit_mean:?}; converted peak {lit_peak:?} mean {lit_mean:?}\n\
         glow: Halo 1 peak {h1_glow_peak:?} mean {h1_glow_mean:?}; converted peak {glow_peak:?} mean {glow_mean:?}"
    );
    // The hue's brightest channel (green) peaks where both saturate: the
    // derived alpha is 255 there, a DXT5 endpoint, exact; 0.02 is the
    // 8-bit colours' and the gain's rounding with room.
    assert!(
        (lit_peak[1] - h1_lit_peak[1]).abs() <= 0.02,
        "lit green peak"
    );
    // Means over the picture: DXT5's alpha error is half a step either
    // way and averages out; 0.01 per channel.
    assert!(near(lit_mean, h1_lit_mean, 0.01), "lit mean");
    assert!(near(glow_mean, h1_glow_mean, 0.01), "glow mean");
    // Peaks of the other channels and of the glow: the stem has one hue
    // where Halo 1 colours each texel its own, so a texel greener or
    // bluer than the average differs; within 0.05.
    assert!(near(lit_peak, h1_lit_peak, 0.05), "lit peak");
    assert!(near(glow_peak, h1_glow_peak, 0.05), "glow peak");
}

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn terrain_detail_modes_are_read_and_installed() {
    use h1_convert::structure::{PART_KIND, Templates};
    use map::build::TagSet;

    let h1_iso = std::env::var("H1_ISO").expect("set H1_ISO");
    let h2_disc = std::env::var("H2_DISC").expect("set H2_DISC");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&h1_iso).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let b30 = disc.map("b30").unwrap().clone();
    let h1 = H1Map::from_bytes(&iso.read(&b30).unwrap()).unwrap().with_bump_palette(disc.bump_palette.clone().ok());
    // The one non-default pair on the disc is on Silent Cartographer.
    let source = h1
        .tags()
        .iter()
        .find(|t| t.group == h1_map::Group::new(b"senv") && t.name.ends_with("\\shaft cover"))
        .unwrap();
    let s = shad::read_h1(&h1, source).unwrap();
    assert_eq!(s.extras.detail_blend, [shad::DetailBlend::Multiply; 2]);

    let (_, b, s) = h2_maps(&h2_disc)
        .into_iter()
        .find(|m| m.0 == "coagulation")
        .unwrap();
    let mut base = open(&h2_disc, b, s);
    let source_materials = [(0, source.name.clone())];
    let templates = Templates {
        collision_materials: Vec::new(),
        material_heads: vec![[0; 16]],
        part_kinds: vec![PART_KIND],
    };
    let plan = h1_convert::textures::plan(&h1, &mut base, &templates, &source_materials).unwrap();
    let mut set = TagSet::from_map(&mut base).unwrap();
    let (materials, indices) = plan
        .install(&mut set, &templates, &source_materials)
        .unwrap();
    let shader = materials.shader(indices[0]);
    let (bytes, _) = set.build().unwrap();
    let mut built = Map::from_reader(Cursor::new(bytes)).unwrap();
    let mut lib = ShaderLibrary::read(&mut built).unwrap();
    let tree = lib.material(shader, None).unwrap();
    let color = tree
        .layers
        .iter()
        .find(|l| l.lod == 0 && l.layer == 1)
        .unwrap();
    let def =
        shaders::psh::PixelShaderDef::from_bytes(&color.passes[0].implementations[0].pixel_shader)
            .unwrap();
    let (c0, c1) = def.embedded_constants();
    // This material names neither detail map, so the generated program
    // shows the base colour without multiplying it by a stand-in bitmap.
    let texel = [0.2, 0.4, 0.8, 1.0];
    let colors = shaders::psh::interp::run(
        &def,
        &shaders::psh::PixelOptions::default(),
        &shaders::psh::interp::Inputs::default(),
        &shaders::psh::interp::Uniforms {
            c0,
            c1,
            ..Default::default()
        },
        &Texels([texel, [0.0; 4], [0.0; 4], [0.0; 4]]),
    )
    .unwrap();
    for i in 0..3 {
        assert!((colors[i] - texel[i]).abs() < 0.002, "{colors:?}");
    }
}

/// On a base without the sky cloud stem, every authored mask/tile pair
/// still reaches the compiled sky colour layer at its own UV scale.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn every_cloud_layer_draws_on_a_base_without_the_retail_stem() {
    use h1_convert::sky_shaders::{Recipe, recipe, sky_templates};
    use map::build::TagSet;
    use tags_material::TextureSource;

    let h1_iso = std::env::var("H1_ISO").expect("set H1_ISO");
    let h2_disc = std::env::var("H2_DISC").expect("set H2_DISC");
    let (_, offset, size) = h2_maps(&h2_disc)
        .into_iter()
        .find(|m| m.0 == "05a_deltaapproach")
        .unwrap();
    let mut base = open(&h2_disc, offset, size);
    let templates = sky_templates(&mut base);
    assert!(templates.library.stem(&shad::SKY_CLOUDS).is_none());
    let initial = TagSet::from_map(&mut base).unwrap();

    let mut iso = xiso::Xiso::open(BufReader::new(File::open(h1_iso).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let mut count = 0;
    let mut maps = 0;
    for name in CAMPAIGN.iter().copied().chain(h1_convert::convert::MAPS.iter().map(|m| m.0)) {
        let Some(entry) = disc.map(name) else { continue };
        let h1 = H1Map::from_bytes(&iso.read(entry).unwrap()).unwrap().with_bump_palette(disc.bump_palette.clone().ok());
        let mut skies = h1_convert::sky::read(&h1).unwrap();
        skies.templates = templates.clone();
        maps += 1;
        let clouds: Vec<_> = skies.skies.iter()
            .flat_map(|s| s.shaders.iter().flatten())
            .filter_map(|s| match recipe(s) {
                Some(Recipe::Clouds { mask, tile }) => Some((s, mask, tile)),
                _ => None,
            })
            .collect();
        if clouds.is_empty() {
            continue;
        }

        let mut set = initial.clone();
        skies.install(&mut set).unwrap_or_else(|e| panic!("{name}: {e}"));
        let (bytes, _) = set.build().unwrap();
        let mut built = Map::from_reader(Cursor::new(bytes)).unwrap();
        let mut lib = ShaderLibrary::read(&mut built).unwrap();
        for (shader, mask, tile) in clouds {
            let id = set.converted(SHAD, &shader.name).unwrap();
            let mat = lib.material(id, None).unwrap();
            let layer = mat.layers.iter().find(|l| l.lod == 0 && l.layer == 15).unwrap();
            let implementation = &layer.passes[0].implementations[0];
            for (map, stage, reg) in [(mask, 1, 20), (tile, 2, 22)] {
                let source = &shader.maps[map];
                let name = &h1.tag(source.bitmap).unwrap().name;
                let want = set.converted(FourCC(*b"bitm"), name).unwrap();
                assert!(matches!(
                    implementation.textures[stage].unwrap().source,
                    TextureSource::Bitmap { bitmap, .. } if bitmap == want
                ));
                let constants = &implementation.vertex_constants;
                let u = constants.iter().find(|c| c.index == reg).unwrap().value;
                let v = constants.iter().find(|c| c.index == reg + 1).unwrap().value;
                assert_eq!(u[0], source.scale[0], "{name}: u scale");
                assert_eq!(v[1], source.scale[1], "{name}: v scale");
            }
            if recipe(shader).unwrap().scroll(shader).iter().any(Option::is_some) {
                assert!(!implementation.animated.is_empty(), "{}: missing tile scroll", shader.name);
            }
            let def = shaders::psh::PixelShaderDef::from_bytes(&implementation.pixel_shader).unwrap();
            let c = shaders::psh::interp::run(
                &def,
                &shaders::psh::PixelOptions::default(),
                &shaders::psh::interp::Inputs::default(),
                &shaders::psh::interp::Uniforms::default(),
                &Texels([[0.0; 4], [1.0, 1.0, 1.0, 0.25], [0.25, 0.5, 0.75, 0.5], [0.0; 4]]),
            )
            .unwrap();
            assert_eq!(c, [0.25, 0.5, 0.75, 0.125], "{}", shader.name);
            count += 1;
        }
    }
    assert_eq!(maps, 23);
    assert!(count > 0, "the test disc has no cloud layers");
}

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn b30_waves_install_four_uvs_and_a_transparent_pass() {
    use h1_convert::structure::{PART_KIND, PART_KIND_TRANSPARENT, Templates};
    use map::build::TagSet;
    use tags_material::TextureSource;

    let h1_iso = std::env::var("H1_ISO").expect("set H1_ISO");
    let h2_disc = std::env::var("H2_DISC").expect("set H2_DISC");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(h1_iso).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let h1 = H1Map::from_bytes(&iso.read(disc.map("b30").unwrap()).unwrap()).unwrap();
    let source = h1.find(h1_map::Group::new(b"sotr"), r"levels\b30\shaders\waves").unwrap();
    let shader = shad::read_h1(&h1, source).unwrap();
    assert_eq!(shader.layout, &shad::program::waves::WAVES);

    // Neither a first import nor a memo hit may claim this shader for the
    // asset step. The level installs its generated program with the BSP.
    let dir = tempfile::tempdir().unwrap();
    let mut store = h1_store::Store::open(dir.path()).unwrap();
    store.start_import("waves", true);
    let src = h1_store::Source {
        kind: h1_store::SourceKind::Disc,
        stem: "b30".into(),
        level: h1_store::LevelKind::Campaign,
        file: None,
    };
    let mut ctx = h1_assets::store::Ctx { store: &mut store, source: &src, map: &h1 };
    let env = h1_convert::store::Env::new(&ctx, shad::StoreTemplates::default()).unwrap();
    ctx.store.trace_begin();
    assert!(h1_convert::store::to_store(&mut ctx, source, &env).unwrap().is_empty());
    let trace = ctx.store.trace_end();
    let fp = h1_store::Fingerprint([0x30; 32]);
    store.memo_put(h1_store::Converter::Assets, fp, Vec::new(), trace);
    let again = store.memo_apply(h1_store::Converter::Assets, &fp, &src, &mut |_| None);
    assert!(again.unwrap().unwrap().is_empty());

    let (_, offset, size) = h2_maps(&h2_disc).into_iter().find(|m| m.0 == "05a_deltaapproach").unwrap();
    let mut base = open(&h2_disc, offset, size);
    let source_materials = [(0, source.name.clone())];
    let templates = Templates {
        collision_materials: vec![],
        material_heads: vec![[0; 16]],
        part_kinds: vec![PART_KIND],
    };
    let plan = h1_convert::textures::plan(&h1, &mut base, &templates, &source_materials).unwrap();
    let mut set = TagSet::from_map(&mut base).unwrap();
    let (materials, indices) = plan.install(&mut set, &templates, &source_materials).unwrap();
    assert_eq!(materials.part_kinds[indices[0]], PART_KIND_TRANSPARENT);
    let id = materials.shader(indices[0]);
    let (bytes, _) = set.build().unwrap();
    let mut built = Map::from_reader(Cursor::new(bytes)).unwrap();
    let mut lib = ShaderLibrary::read(&mut built).unwrap();
    let mat = lib.material(id, None).unwrap();
    let layer = mat.layers.iter().find(|l| l.lod == 0 && l.layer == 15).unwrap();
    let imp = &layer.passes[0].implementations[0];
    for (stage, name) in ["waves mask", "waves", "waves", "waves water detail"].iter().enumerate() {
        let want = set.converted(FourCC(*b"bitm"), &format!(r"levels\b30\bitmaps\{name}")).unwrap();
        assert!(matches!(imp.textures[stage].unwrap().source,
            TextureSource::Bitmap { bitmap, image: 0, .. } if bitmap == want));
    }
    for (state, value) in [(59, 1), (62, 0x302), (63, 0x303), (64, 0)] {
        assert!(imp.render_states.iter().any(|r| r.state == state && r.value == value));
    }
    assert_eq!(imp.animated.len(), 8);
    let sh = lib.shader(id).unwrap();
    let pp = sh.compiled().unwrap();
    assert_eq!(pp.vectors[5], [0.0, 1.0, 0.0, 0.5]);
    assert_eq!(pp.vectors[6], [18.0, 0.0, 0.0, 0.0]);
    assert_eq!(pp.vectors[7], [0.0, 18.0, 0.0, 0.0]);
    let periods: Vec<_> = pp.properties.iter().map(|p| f32::from_bits(p.input_b)).collect();
    assert_eq!(periods, [1.0, 1.0, 14.0, 200.0, 19.0, 200.0, 4.0, 1.0]);
    let end = |i: usize| f32::from_le_bytes(pp.properties[i].function[8..12].try_into().unwrap());
    assert_eq!([end(3), end(5)], [-1.0, 1.5]);
}

#[test]
#[ignore = "reads Timberland ($H1_CE_DIR)"]
fn timberland_perimeter_trees_use_the_normal_silhouette_in_both_passes() {
    use h1_convert::shad::Derive;
    use h1_map::bitmap::Bitmap;

    let dir = std::path::PathBuf::from(std::env::var_os("H1_CE_DIR").unwrap());
    let map = H1Map::open_ce(dir.join("timberland.map"), &dir).unwrap();
    for name in ["treesclump_filler", "trees_filler", "ladder"] {
        let path = format!(r"levels\test\timberland\shaders\timberland_{name}");
        let tag = map.find(h1_map::Group::new(b"senv"), &path).unwrap();
        let shader = shad::read_h1(&map, tag).unwrap();
        assert_eq!(shader.layout.stem, shad::TEX_BUMP_ALPHA_TEST.stem);
        let (bindings, _) = shad::bindings(&map, tag, &shader);
        let get = |role| bindings.iter().find(|b| b.role == role).unwrap();
        let (base, bump) = (get(Role::Base), get(Role::Bump));
        if name == "ladder" {
            assert_eq!(base.derive, Derive::Plain);
            assert_eq!(bump.derive, Derive::CutoutMask(base.map.bitmap));
            continue;
        }
        let mask = Derive::CutoutMask(bump.map.bitmap);
        assert_eq!((base.derive, bump.derive), (mask, mask));
        let coverage = |id| {
            let bitmap = Bitmap::read(&map, map.tag(id).unwrap()).unwrap();
            let pixels = bitmap.pixels(&map, 0).unwrap();
            let levels = h1_assets::bitmaps::decode_image(&bitmap.images[0], pixels).unwrap();
            levels[0].rgba.chunks_exact(4).filter(|p| p[3] < 128).count()
        };
        assert_eq!(coverage(base.map.bitmap), 0);
        assert!(coverage(bump.map.bitmap) > 40_000);
        for b in [base, bump] {
            let bitmap = map.tag(b.map.bitmap).unwrap();
            h1_convert::textures::bake_derived(&map, bitmap, b.derive).unwrap();
        }
    }
}

#[test]
#[ignore = "reads Timberland ($H1_CE_DIR) and the Halo 2 disc ($H2_DISC)"]
fn timberland_water_preserves_mask_scrolling_and_sorted_blend() {
    use h1_convert::structure::{PART_KIND, PART_KIND_TRANSPARENT, Templates};
    use map::build::TagSet;
    use tags_material::TextureSource;

    let dir = std::path::PathBuf::from(std::env::var_os("H1_CE_DIR").unwrap());
    let h1 = H1Map::open_ce(dir.join("timberland.map"), &dir).unwrap();
    let h2_disc = std::env::var("H2_DISC").unwrap();
    let (_, offset, size) = h2_maps(&h2_disc)
        .into_iter()
        .find(|m| m.0 == "05a_deltaapproach")
        .unwrap();
    let mut base = open(&h2_disc, offset, size);
    let source = ["stream", "waterfall"]
        .map(|n| (0, format!(r"levels\test\timberland\shaders\timberland_{n}")));
    let templates = Templates {
        collision_materials: vec![],
        material_heads: vec![[0; 16]],
        part_kinds: vec![PART_KIND],
    };
    let plan = h1_convert::textures::plan(&h1, &mut base, &templates, &source).unwrap();
    let mut set = TagSet::from_map(&mut base).unwrap();
    let (materials, indices) = plan.install(&mut set, &templates, &source).unwrap();
    let (bytes, _) = set.build().unwrap();
    let mut built = Map::from_reader(Cursor::new(bytes)).unwrap();
    let mut lib = ShaderLibrary::read(&mut built).unwrap();
    for (i, &part) in indices.iter().enumerate() {
        assert_eq!(materials.part_kinds[part], PART_KIND_TRANSPARENT);
        let id = materials.shader(part);
        let mat = lib.material(id, None).unwrap();
        let layer = mat
            .layers
            .iter()
            .find(|l| l.lod == 0 && l.layer == 15)
            .unwrap();
        let imp = &layer.passes[0].implementations[0];
        let names: &[&str] = if i == 0 {
            &[
                r"levels\test\timberland\bitmaps\timberland_stream",
                r"levels\a30\bitmaps\waterfall_color",
            ]
        } else {
            const TILE: &str = r"levels\test\timberland\bitmaps\timberland_waterfall";
            &[
                r"levels\test\timberland\bitmaps\timberland_waterfall_mask",
                TILE,
                TILE,
            ]
        };
        for (stage, name) in names.iter().enumerate() {
            let want = set.converted(FourCC(*b"bitm"), name).unwrap();
            assert!(matches!(imp.textures[stage].unwrap().source,
                TextureSource::Bitmap { bitmap, image: 0, .. } if bitmap == want));
        }
        for (state, value) in [
            (57, 0x203),
            (59, 1),
            (60, 0),
            (62, 0x302),
            (63, 0x303),
            (64, 0),
        ] {
            assert!(
                imp.render_states
                    .iter()
                    .any(|r| r.state == state && r.value == value)
            );
        }
        assert_eq!(
            imp.render_states
                .iter()
                .any(|r| r.state == 147 && r.value == 0),
            i == 1
        );
        assert_eq!(imp.animated.len(), 8);
        let sh = lib.shader(id).unwrap();
        let pp = sh.compiled().unwrap();
        let period = |k: usize| f32::from_bits(pp.properties[k].input_b);
        let end =
            |k: usize| f32::from_le_bytes(pp.properties[k].function[8..12].try_into().unwrap());
        if i == 0 {
            assert_eq!(pp.vectors[3], [0.0, 4.0, 0.0, 0.0]);
            assert_eq!((period(3), end(3)), (6.0, -1.0));
        } else {
            for k in [3, 5] {
                assert_eq!(pp.vectors[k], [0.0, 2.0, 0.0, 0.5]);
                assert_eq!(end(k), -0.5);
            }
            assert_eq!((period(3), period(5)), (4.0, 8.0));
        }
    }
}

/// Hang 'Em High's one emitter (`cargo xtask probe h1-emitters
/// hangemhigh`): `hangemhigh blue light`, a `sotr` with radiosity power
/// 100. Its converted `shad`, through the store's route (`read_h1`,
/// `bindings`, `Library::build_with`), carries the emission in its
/// parameter element (h1-shaders.md, "Radiosity emitters").
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn hangemhighs_blue_light_carries_its_radiosity_emission() {
    let h1_iso = std::env::var("H1_ISO").expect("set H1_ISO");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&h1_iso).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let e = disc.map("hangemhigh").cloned().unwrap();
    let h1 = H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap().with_bump_palette(disc.bump_palette.clone().ok());
    let tag = h1.tags().iter().find(|t| t.name == r"levels\test\hangemhigh\shaders\hangemhigh blue light").unwrap();
    assert!(!h1_convert::sky_shaders::draws_nothing(&h1, tag));
    let s = shad::read_h1(&h1, tag).unwrap();
    let (_, extras) = shad::bindings(&h1, tag, &s);
    eprintln!("layout {} emission {:?}", s.layout.stem, extras.emission);
    let emission = extras.emission.expect("power 100 emits");
    assert!((emission.power - 50.0).abs() < 1e-4);
    let stems: Vec<(&'static str, TagId)> =
        shad::LAYOUTS.iter().enumerate().map(|(k, l)| (l.stem, TagId(0xe100_0000 + k as u32))).collect();
    let fixed: Vec<(shad::Fixed, Bound)> = shad::Fixed::ALL
        .iter()
        .enumerate()
        .map(|(k, &f)| (f, Bound { id: TagId(0xe200_0000 + k as u32), scale: [1.0; 2], lod_offset: 0.0 }))
        .collect();
    let lib = shad::Library::new(&stems, &fixed);
    let maps: HashMap<Role, Bound> = s
        .maps
        .iter()
        .enumerate()
        .map(|(k, (r, m))| (*r, Bound { id: TagId(0xe300_0000 + k as u32), scale: m.scale, lod_offset: 0.0 }))
        .collect();
    let rec = lib.record_with(s.layout, &maps, &extras).unwrap();
    assert_eq!(rec.at("parameters[0].lightmap_emission"), Some(&Val::Float(emission.power)));
    assert_eq!(rec.at("parameters[0].self_illum_color"), Some(&Val::floats(&emission.colour)));
}

/// Hang 'Em High's glowing floor panels: `metal panels generator`, a
/// `senv` with radiosity power 0 drawing its own self-illumination map
/// (`metal panels generator glow`, plasma on 0.776 1 0.973). Through the
/// store's route it draws with the illumination program and its `shad`
/// emits the on colour at the map's lit texels' brightness on the page's
/// scale (h1-shaders.md, "Radiosity emitters").
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn hangemhighs_generator_panels_glow_as_they_draw() {
    let h1_iso = std::env::var("H1_ISO").expect("set H1_ISO");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&h1_iso).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let e = disc.map("hangemhigh").cloned().unwrap();
    let h1 = H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap().with_bump_palette(disc.bump_palette.clone().ok());
    let tag = h1.tags().iter().find(|t| t.name == r"levels\b30\shaders\metal panels generator").unwrap();
    let s = shad::read_h1(&h1, tag).unwrap();
    let (_, extras) = shad::bindings(&h1, tag, &s);
    eprintln!("layout {} emission {:?} self-illumination {:?}", s.layout.stem, extras.emission, extras.self_illumination);
    assert_eq!(extras.emission, None, "power 0");
    assert!(extras.illumination.is_some(), "drawn with the illumination program");
    let glow = extras.self_illumination.expect("it glows");
    assert!(glow.colour[1] == 1.0 && (glow.colour[0] - 0.776).abs() < 1e-3 && (glow.colour[2] - 0.973).abs() < 1e-3, "{glow:?}");
    assert!(glow.power > 0.25 && glow.power < 0.5, "the lit texels' brightness on the page's scale: {glow:?}");
    let stems: Vec<(&'static str, TagId)> =
        shad::LAYOUTS.iter().enumerate().map(|(k, l)| (l.stem, TagId(0xe100_0000 + k as u32))).collect();
    let fixed: Vec<(shad::Fixed, Bound)> = shad::Fixed::ALL
        .iter()
        .enumerate()
        .map(|(k, &f)| (f, Bound { id: TagId(0xe200_0000 + k as u32), scale: [1.0; 2], lod_offset: 0.0 }))
        .collect();
    let lib = shad::Library::new(&stems, &fixed);
    let maps: HashMap<Role, Bound> = s
        .maps
        .iter()
        .enumerate()
        .map(|(k, (r, m))| (*r, Bound { id: TagId(0xe300_0000 + k as u32), scale: m.scale, lod_offset: 0.0 }))
        .collect();
    let rec = lib.record_with(s.layout, &maps, &extras).unwrap();
    assert_eq!(rec.at("parameters[0].lightmap_emission"), Some(&Val::Float(glow.power)));
    assert_eq!(rec.at("parameters[0].self_illum_color"), Some(&Val::floats(&glow.colour)));
}
