//! Halo 1 particles (`part`, `pctl`) and contrails (`cont`) as Halo 2
//! `prt3` and `cont`: surveys of the Halo 1 layouts and the proofs of the
//! conversion, from the owner's discs (`$H1_ISO`, `$H2_DISC`).
use tags::bytes::u32_at;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Cursor};

use h1_map::{Block, Group, H1Map, TagRef};

fn disc(var: &str, name: &str) -> String {
    std::env::var(var)
        .unwrap_or_else(|_| format!("{}/../../../disc/{name}", env!("CARGO_MANIFEST_DIR")))
}

/// Every Halo 1 map on the disc (`H1_LEVELS` for some), by stem.
fn h1_maps() -> Vec<(String, H1Map)> {
    let mut iso = xiso::Xiso::open(BufReader::new(
        File::open(disc("H1_ISO", "halo1.iso")).unwrap(),
    ))
    .unwrap();
    let bump = h1_map::disc::Disc::open(&mut iso).unwrap().bump_palette.ok();
    let entries = iso.entries().unwrap();
    let mut out = Vec::new();
    for e in h1_map::disc::maps(&entries) {
        let stem = h1_map::disc::map_stem(&e).to_ascii_lowercase();
        if let Ok(only) = std::env::var("H1_LEVELS")
            && !only.split(',').any(|l| l == stem)
        {
            continue;
        }
        let bytes = iso.read(&e).unwrap();
        if let Ok(m) = H1Map::from_reader(Cursor::new(bytes)) {
            out.push((stem, m.with_bump_palette(bump.clone())));
        }
    }
    out
}

/// Survey (`H1_GROUP`, default `part`; `H1_SPAN` bytes, default 0x180):
/// per 4-byte offset of every distinct tag of the group, the references
/// by group, the block fields (count range), and the words: nonzero
/// count, float range, distinct values when few.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn halo1_layout_survey() {
    let g = std::env::var("H1_GROUP").unwrap_or_else(|_| "part".into());
    let group = Group::new(g.as_bytes().try_into().unwrap());
    let span = std::env::var("H1_SPAN")
        .ok()
        .and_then(|s| usize::from_str_radix(s.trim_start_matches("0x"), 16).ok())
        .unwrap_or(0x180);
    let mut seen = std::collections::BTreeSet::new();
    let mut tags = 0;
    let mut refs: BTreeMap<usize, BTreeMap<String, usize>> = BTreeMap::new();
    let mut words: BTreeMap<usize, BTreeMap<u32, usize>> = BTreeMap::new();
    let mut lens: BTreeMap<usize, usize> = BTreeMap::new();
    for (_, m) in h1_maps() {
        for t in m.tags().iter().filter(|t| t.group == group) {
            if !seen.insert(t.name.clone()) {
                continue;
            }
            let b = m.tag_data(t).unwrap();
            tags += 1;
            *lens.entry(b.len()).or_default() += 1;
            for at in (0..span.min(b.len().saturating_sub(4))).step_by(4) {
                *words.entry(at).or_default().entry(u32_at(b, at)).or_default() += 1;
                if at + 16 <= b.len()
                    && let Some(r) = TagRef::read(b, at)
                    && !r.id.is_none()
                    && let Ok(x) = m.tag(r.id)
                    && x.group == r.group
                {
                    let tail = x.name.rsplit('\\').next().unwrap_or("").to_owned();
                    *refs.entry(at).or_default().entry(format!("{} {tail}", r.group)).or_default() += 1;
                }
                if let Some(k) = Block::read(b, at)
                    && k.count > 0
                    && k.count < 0x400
                    && k.address >> 28 == 8
                {
                    *refs.entry(at).or_default().entry(format!("block? count {}", k.count)).or_default() += 1;
                }
            }
        }
    }
    println!("{g}: {tags} distinct tags, lengths {:?}", lens.iter().take(8).collect::<Vec<_>>());
    for (at, w) in &words {
        let nz: usize = w.iter().filter(|(v, _)| **v != 0).map(|(_, c)| c).sum();
        if nz == 0 {
            continue;
        }
        let floats: Vec<f32> = w
            .keys()
            .map(|v| f32::from_bits(*v))
            .filter(|f| f.is_finite() && f.abs() < 1e7 && (f.abs() > 1e-6 || *f == 0.0))
            .collect();
        let (lo, hi) = floats
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), f| (a.min(*f), b.max(*f)));
        let few: Vec<String> = if w.len() <= 6 {
            w.iter().map(|(v, c)| format!("{v:#x}x{c}")).collect()
        } else {
            vec![format!("{} distinct", w.len())]
        };
        let r = refs.get(at).map(|r| {
            let mut v: Vec<_> = r.iter().collect();
            v.sort_by_key(|(_, c)| std::cmp::Reverse(**c));
            format!("{:?}", &v[..v.len().min(3)])
        });
        println!(
            "{at:#05x}: nonzero {nz}, floats {}/{} {lo} ..= {hi}, {few:?} {}",
            floats.len(),
            w.len(),
            r.unwrap_or_default()
        );
    }
}

fn h2_map(want: &str) -> map::Map<Cursor<Vec<u8>>> {
    let mut iso = xiso::Xiso::open(BufReader::new(
        File::open(disc("H2_DISC", "halo2.iso")).unwrap(),
    ))
    .unwrap();
    let e = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.path.to_ascii_lowercase().ends_with(&format!("{want}.map")))
        .unwrap();
    map::Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap()
}

fn words(b: &[u8], from: usize, to: usize) -> String {
    (from..to.min(b.len()))
        .step_by(4)
        .map(|o| {
            let w = u32_at(b, o);
            let f = f32::from_bits(w);
            if w == 0 {
                "0".to_owned()
            } else if f.is_finite() && f.abs() > 1e-4 && f.abs() < 1e6 {
                format!("{f}")
            } else {
                format!("{w:#x}")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Survey: contrails side by side, every distinct Halo 1 `cont` (root
/// `+0..+0x40`, `+0xa8..+0xe0`, its first point) and every Halo 2 `cont`
/// on `H2_BASE` (root `+0..+0x40`, `+0x40..+0xe8`, its first point).
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn contrail_survey() {
    let mut seen = std::collections::BTreeSet::new();
    for (_, m) in h1_maps() {
        for t in m.tags().iter().filter(|t| t.group == Group::new(b"cont")) {
            if !seen.insert(t.name.clone()) {
                continue;
            }
            let b = m.tag_data(t).unwrap();
            println!("h1 {}\n  {}\n  a8: {}\n  pt: {}", t.name, words(b, 0, 0x40), words(b, 0xa8, 0xe0), words(b, 0x144, 0x144 + 0x68));
        }
    }
    let mut m = h2_map(&std::env::var("H2_BASE").unwrap_or_else(|_| "05a_deltaapproach".into()));
    let ids: Vec<_> = m
        .tags()
        .iter()
        .filter(|t| t.group == map::FourCC(*b"cont"))
        .map(|t| (t.id, t.name.clone()))
        .collect();
    for (id, name) in ids {
        let Ok(b) = m.read_tag_bytes(id) else { continue };
        println!("h2 {name:?}\n  {}\n  40: {}\n  pt: {}", words(&b, 0, 0x40), words(&b, 0x40, 0xe8), words(&b, 0xf0, 0x130));
    }
}

fn h1_level(name: &str) -> Option<H1Map> {
    let mut iso = xiso::Xiso::open(BufReader::new(
        File::open(disc("H1_ISO", "halo1.iso")).unwrap(),
    ))
    .unwrap();
    let d = h1_map::disc::Disc::open(&mut iso).unwrap();
    let e = d.map(name)?.clone();
    Some(H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap().with_bump_palette(d.bump_palette.clone().ok()))
}

/// The ten campaign levels on 05a, the multiplayer maps on their bases.
fn level_sets() -> Vec<(&'static str, Vec<String>)> {
    let mut sets: Vec<(&str, Vec<String>)> = vec![(
        "05a_deltaapproach",
        h1_map::disc::CAMPAIGN_LEVELS.iter().map(|s| s.to_string()).collect(),
    )];
    for mp in ["coagulation", "beavercreek"] {
        sets.push((
            mp,
            h1_convert::convert::MAPS
                .iter()
                .filter(|m| m.2 == mp)
                .map(|m| m.0.to_string())
                .collect(),
        ));
    }
    sets
}

/// Every Halo 1 contrail of the campaign and multiplayer maps converts
/// from the `cont` definition: it reads back with Halo 1's spans at Halo
/// 2's offsets, its bitmap a converted one, no pinned bytes; and every
/// rebuilt projectile and vehicle whose Halo 1 attachments name a
/// contrail names the converted one.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn every_contrail_converts() {
    use h1_objects::base::Base;
    use h1_objects::convert::Converter;
    use h1_objects::particles::{CONT_POINT_SPANS, CONT_SPANS, H1Contrail};
    use tags::defs::{self, Defs, Target, Val};
    let d = Defs::builtin().group(map::FourCC(*b"cont")).unwrap();
    let (mut conts, mut attached) = (0usize, 0usize);
    for (base_name, levels) in level_sets() {
        let mut base_map = h2_map(base_name);
        let base = Base::read(&mut base_map).unwrap();
        for level in levels {
            let Some(m) = h1_level(&level) else { continue };
            let mut c = Converter::new(&m, &base);
            let mut got = Vec::new();
            for t in m.tags().iter().filter(|t| t.group == Group::new(b"cont")) {
                let id = c.contrail(t).unwrap_or_else(|e| panic!("{level} {}: {e}", t.name));
                got.push((t, id));
            }
            let mut owners = Vec::new();
            for t in m.tags().iter().filter(|t| {
                t.group == Group::new(b"proj") || t.group == Group::new(b"vehi")
            }) {
                let b = m.tag_data(t).unwrap();
                let names: Vec<_> = h1_objects::h1::attachments(&m, b)
                    .unwrap()
                    .into_iter()
                    .filter(|a| a.group == Group::new(b"cont"))
                    .filter_map(|a| a.tag)
                    .collect();
                if names.is_empty() {
                    continue;
                }
                if let Ok(id) = c.object(t) {
                    owners.push((t, id, names));
                }
            }
            let tree = &c.tree;
            for (t, id) in &got {
                let name = format!("{level} {}", t.name);
                let h = H1Contrail::read(&m, t).unwrap();
                let built = &tree.tags[id.0 as usize & 0xffff].1;
                assert_eq!(built.group, map::FourCC(*b"cont"), "{name}");
                assert!(built.raw.is_empty());
                let r = defs::from_built(d, &built.root).unwrap_or_else(|e| panic!("{name}: {e}"));
                for (f, at, len) in CONT_SPANS {
                    assert_eq!(r.bytes(f, *len).unwrap(), h.root[*at..at + len], "{name} {f}");
                }
                let Some(Val::Block(pts)) = r.at("points") else { panic!() };
                assert_eq!(pts.len(), h.points.len(), "{name}");
                for (x, p) in pts.iter().zip(&h.points) {
                    for (f, at, len) in CONT_POINT_SPANS {
                        assert_eq!(x.bytes(f, *len).unwrap(), p[*at..at + len], "{name} point {f}");
                    }
                }
                if h.bitmap.is_some() {
                    assert!(
                        matches!(r.at("bitmap"), Some(Val::Ref { target: Target::Id(_), .. })),
                        "{name}: bitmap"
                    );
                }
                conts += 1;
            }
            for (t, id, names) in &owners {
                let b = &tree.tags[id.0 as usize & 0xffff].1;
                let od = Defs::builtin().group(b.group).unwrap();
                let r = defs::from_built(od, &b.root).unwrap();
                let path = if b.group == map::FourCC(*b"proj") { "object.attachments" } else { "unit.obje.attachments" };
                let Some(Val::Block(att)) = r.at(path) else { panic!("{level} {}: {path}", t.name) };
                for n in names {
                    let want = got.iter().find(|g| g.0.id == *n).map(|g| g.1).unwrap();
                    assert!(
                        att.iter().any(|a| matches!(a.at("type"), Some(Val::Ref { target: Target::Id(x), .. }) if *x == want)),
                        "{level} {}: contrail attachment",
                        t.name
                    );
                    attached += 1;
                }
            }
        }
    }
    println!("{conts} contrails converted, {attached} contrail attachments on rebuilt projectiles and vehicles");
    assert!(conts > 0 && attached > 0);
}

/// Survey: every retail `prt3` on `H2_BASE` by its shader template: the
/// stem's compiled counts (lods, layers, passes, implementations,
/// bindings and their sources), the particle's parameter names, and its
/// postprocess block counts and bitmap datums against its parameters.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn particle_shader_survey() {
    let mut m = h2_map(&std::env::var("H2_BASE").unwrap_or_else(|_| "05a_deltaapproach".into()));
    let meta = tags::shader::Metadata::read(&mut m).unwrap();
    let strings: Vec<String> = m.strings().iter().map(|s| s.clone().unwrap_or_default()).collect();
    let name_of = |w: u32| strings.get((w & 0xffff) as usize).cloned().unwrap_or_else(|| format!("{w:#x}"));
    let tags: Vec<_> = m.tags().iter().map(|t| (t.id, t.group, t.name.clone().unwrap_or_default(), t.location.map(|l| l.address))).collect();
    let by_id = |id: u32| tags.iter().find(|t| t.0.0 == id).map(|t| t.2.clone()).unwrap_or_else(|| format!("{id:#x}"));
    let blk = |b: &[u8], o: usize, size: usize| -> Vec<Vec<u8>> {
        let (n, a) = (u32_at(b, o) as usize, u32_at(b, o + 4));
        (0..n).map(|k| meta.bytes(a + (k * size) as u32, size).unwrap().to_vec()).collect()
    };
    let mut sigs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (_, g, name, addr) in &tags {
        if *g != map::FourCC(*b"prt3") { continue }
        let Some(addr) = addr else { continue };
        let r = meta.bytes(*addr, 0xbc).unwrap().to_vec();
        let stem = u32_at(&r, 0x10);
        let params: Vec<String> = blk(&r, 0x14, 0x28).iter().map(|p| {
            let bm = u32_at(p, 0xc);
            format!("{}{}={} {}", name_of(u32_at(p, 0)), if u32_at(p, 4) != 0 { "*" } else { "" }, if bm == u32::MAX { "-".into() } else { by_id(bm).rsplit('\\').next().unwrap().to_string() }, words(p, 0x10, 0x20))
        }).collect();
        let pp = blk(&r, 0x8c, 0x7c);
        let p = &pp[0];
        let counts: Vec<usize> = (0..15).map(|k| u32_at(p, 4 + k * 8) as usize).collect();
        let bitmaps: Vec<String> = blk(p, 0x4, 0xc).iter().map(|b| {
            let d = u32_at(b, 0);
            let dims = tags.iter().find(|t| t.0.0 == d).and_then(|t| t.3).map(|a| {
                let root = meta.bytes(a, 0x4c).unwrap().to_vec();
                blk(&root, 0x44, 0x74).iter().map(|i| format!("{}x{}", u16::from_le_bytes([i[4], i[5]]), u16::from_le_bytes([i[6], i[7]]))).collect::<Vec<_>>().join(",")
            }).unwrap_or_default();
            let n = f32::from_bits(u32_at(b, 8)) / (std::f32::consts::LN_2 * std::f32::consts::LN_2);
            format!("{}:{}:{}:n={n:.3}:{dims}", if d == u32::MAX { "-".into() } else { by_id(d).rsplit('\\').next().unwrap().to_string() }, u32_at(b, 4) as i32, f32::from_bits(u32_at(b, 8)))
        }).collect();
        let colors: Vec<String> = blk(p, 0xc, 4).iter().map(|c| format!("{:#x}", u32_at(c, 0))).collect();
        let vectors: Vec<String> = blk(p, 0x14, 0x10).iter().map(|v| words(v, 0, 0x10)).collect();
        let lods: Vec<String> = blk(p, 0x1c, 8).iter().map(|v| words(v, 0, 8)).collect();
        let pbm: Vec<String> = blk(p, 0x5c, 4).iter().map(|v| format!("{}/{}", i16::from_le_bytes([v[0], v[1]]), i16::from_le_bytes([v[2], v[3]]))).collect();
        let u16s = |o: usize, size: usize| -> String {
            blk(p, o, size).iter().map(|v| v.chunks(2).map(|c| format!("{:x}", u16::from_le_bytes([c[0], c[1]]))).collect::<Vec<_>>().join(".")).collect::<Vec<_>>().join(" ")
        };
        let detail = format!(
            "layers [{}] passes [{}] impls [{}] pcol [{}] pscal [{}]",
            u16s(0x24, 2), u16s(0x2c, 4), u16s(0x34, 0xa),
            blk(p, 0x64, 0xc).iter().map(|v| words(v, 0, 0xc)).collect::<Vec<_>>().join(" | "),
            blk(p, 0x6c, 4).iter().map(|v| words(v, 0, 4)).collect::<Vec<_>>().join(" ")
        );
        let st = by_id(stem);
        let key = format!("stem {st}");
        sigs.entry(key).or_default().push(format!(
            "  {name}\n    flags {:#x} vs {} params [{}]\n    counts {counts:?}\n    bitmaps [{}] colors [{}] vectors [{}] lods [{}] pbm [{}]\n    {detail}",
            u32_at(&r, 0), u16::from_le_bytes([r[4], r[5]]), params.join("; "), bitmaps.join(" "), colors.join(" "), vectors.join(" | "), lods.join(" | "), pbm.join(" ")
        ));
    }
    for (stem, list) in &sigs {
        println!("{stem}: {} particles", list.len());
        let st_addr = tags.iter().find(|t| format!("stem {}", t.2) == *stem).and_then(|t| t.3);
        if let Some(a) = st_addr {
            let t = tags::shader::ShaderTemplate::decode(&meta, a).unwrap();
            let c = t.compiled().unwrap();
            println!("  template: lods {:?}\n  layers {:?}\n  passes {:?}\n  impls {:?}\n  bindings {:?}", c.lods, c.layers, c.passes.iter().map(|p| (by_id(p.pass.id.0), p.implementations)).collect::<Vec<_>>(), c.implementations, c.bindings);
        }
        for l in list.iter().take(std::env::var("N").ok().and_then(|n| n.parse().ok()).unwrap_or(4)) {
            println!("{l}");
        }
    }
}

/// The compiled particle shader rule (`h1_objects::particles`, "particle
/// shader") against every retail `prt3` with no animated parameter on the
/// bases (`H2_MAPS`, default the three the converter builds on): rebuilt
/// from its stem, its bitmap and the stem's role, the postprocess equals
/// retail's but for the two words nothing reads; the colour and vector
/// values are compared where the particle's only parameter is its bitmap.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn retail_particle_shaders_compile_from_their_stems() {
    use h1_objects::base::Base;
    use h1_objects::particles::{particle_postprocess, particle_shaders};
    use tags::defs::{Defs, Record, Target, Val};
    let maps = std::env::var("H2_MAPS")
        .unwrap_or_else(|_| "05a_deltaapproach,coagulation,beavercreek".into());
    let d = Defs::builtin().group(map::FourCC(*b"prt3")).unwrap();
    let bitm = Defs::builtin().group(map::FourCC(*b"bitm")).unwrap();
    let blk = |r: &Record, p: &str| -> Vec<Record> {
        match r.at(p) {
            Some(Val::Block(b)) => b.clone(),
            _ => Vec::new(),
        }
    };
    let (mut same, mut animated, mut values_checked) = (0usize, 0usize, 0usize);
    for name in maps.split(',') {
        let mut m = h2_map(name);
        let base = Base::read(&mut m).unwrap();
        let shaders = particle_shaders(&base).unwrap();
        for t in base.tags.iter().filter(|t| t.1 == map::FourCC(*b"prt3")) {
            let r = base.record(d, t.0).unwrap();
            let pp = blk(&r, "postprocess").remove(0);
            if !blk(&pp, "animations").is_empty() || !blk(&pp, "properties").is_empty() {
                animated += 1;
                continue;
            }
            let Some(Val::Ref { target: Target::Id(stem), .. }) = r.at("shader_template") else {
                panic!("{}: stem", t.2)
            };
            let Some(s) = shaders.iter().find(|s| s.stem == *stem) else { continue };
            let bitmap = blk(&pp, "bitmaps").first().and_then(|b| match b.at("bitmap") {
                Some(Val::Datum(Target::Id(id))) => {
                    let br = base.record(bitm, *id).unwrap();
                    let i = &blk(&br, "images")[0];
                    let wh = |f: &str| match i.at(f) {
                        Some(Val::Int(v)) => *v as u16,
                        x => panic!("{f}: {x:?}"),
                    };
                    Some((*id, wh("width"), wh("height")))
                }
                _ => None,
            });
            let mut got = particle_postprocess(s, bitmap).unwrap();
            if blk(&r, "parameters").len() == 1 {
                values_checked += 1;
            } else {
                for f in ["colors", "vectors"] {
                    got.set(f, pp.at(f).unwrap().clone()).unwrap();
                }
            }
            if got != pp {
                for (k, ((n, a), (_, b))) in got.fields.iter().zip(&pp.fields).enumerate() {
                    if a != b {
                        println!("{name} {}: field {k} {n}:\n  built  {a:?}\n  retail {b:?}", t.2);
                    }
                }
                panic!("{name} {}: postprocess differs", t.2);
            }
            same += 1;
        }
    }
    println!("{same} retail particles compile from their stems ({values_checked} with their values), {animated} with animated parameters not compared");
    assert!(same > 0);
}

/// Survey: retail `prt3` root words and properties on `H2_BASE`, tallied:
/// per property slot its input words and function header; the flags,
/// vertex shader, input mask, quad and UV window. And every Halo 1 `part`
/// (by name): its flags, sequence and blend words and its floats.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn particle_root_survey() {
    use h1_objects::base::Base;
    use tags::defs::{Defs, Val};
    let mut m = h2_map(&std::env::var("H2_BASE").unwrap_or_else(|_| "05a_deltaapproach".into()));
    let base = Base::read(&mut m).unwrap();
    let d = Defs::builtin().group(map::FourCC(*b"prt3")).unwrap();
    let mut tally: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for t in base.tags.iter().filter(|t| t.1 == map::FourCC(*b"prt3")) {
        let r = base.record(d, t.0).unwrap();
        for f in ["flags", "flags_2", "vertex_shader", "first_sequence", "sequence_count", "input_mask", "quad", "uv_window"] {
            *tally.entry(f.into()).or_default().entry(format!("{:?}", r.at(f).unwrap())).or_default() += 1;
        }
        for p in ["color", "alpha", "size", "rotation", "frame"] {
            let ins: Vec<String> = ["input", "range_input", "output_modifier", "modifier_input"]
                .iter()
                .map(|k| format!("{:?}", r.at(&format!("{p}.{k}")).unwrap()))
                .collect();
            let f = match r.at(&format!("{p}.function")) {
                Some(Val::Data(b)) => {
                    match tags::effects::function::Function::parse(b) {
                        Ok(h) => format!("{:?} f{:#x} {:?} len {}", h.kind, h.flags, h.range, b.len()),
                        Err(_) => format!("{} bytes", b.len()),
                    }
                }
                x => format!("{x:?}"),
            };
            *tally.entry(format!("{p} inputs")).or_default().entry(ins.join(" ")).or_default() += 1;
            *tally.entry(format!("{p} function")).or_default().entry(f).or_default() += 1;
        }
    }
    for (k, v) in &tally {
        let mut v: Vec<_> = v.iter().collect();
        v.sort_by_key(|x| std::cmp::Reverse(*x.1));
        println!("{k}:");
        for (val, n) in v.iter().take(8) {
            println!("  {n:4} {val}");
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    for (_, m) in h1_maps() {
        for t in m.tags().iter().filter(|t| t.group == Group::new(b"part")) {
            if !seen.insert(t.name.clone()) {
                continue;
            }
            let b = m.tag_data(t).unwrap();
            let h = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
            println!(
                "part {}: flags {:#x} seq {} {} {} {} orient {} d4 {:#x} blend {} {} dc {:#x} | {}",
                t.name, u32_at(b, 0), h(0x98), h(0x9a), h(0x9c), h(0x9e), h(0xac), u32_at(b, 0xd4), h(0xd8), h(0xda), u32_at(b, 0xdc),
                words(b, 0x38, 0x48) + " | " + &words(b, 0x68, 0x94) + " | " + &words(b, 0xa8, 0xac)
            );
        }
    }
}

/// Every Halo 1 particle of the campaign and multiplayer maps converts to
/// a `prt3` from the definition: it reads back and writes the same, pins
/// nothing, names the stem its blend function pairs with (where the base
/// has it), its converted bitmap as the shader's bitmap parameter and
/// compiled bitmap, Halo 1's sequences, and converted effects.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn every_particle_converts() {
    use h1_objects::base::Base;
    use h1_objects::convert::Converter;
    use h1_objects::particles::{H1Particle, particle_stem};
    use tags::defs::{self, Defs, Target, Val};
    let d = Defs::builtin().group(map::FourCC(*b"prt3")).unwrap();
    let (mut parts, mut stems_named) = (0usize, BTreeMap::<String, usize>::new());
    for (base_name, levels) in level_sets() {
        let mut base_map = h2_map(base_name);
        let base = Base::read(&mut base_map).unwrap();
        for level in levels {
            let Some(m) = h1_level(&level) else { continue };
            let mut c = Converter::new(&m, &base);
            let mut got = Vec::new();
            for t in m.tags().iter().filter(|t| t.group == Group::new(b"part")) {
                let id = c
                    .particle(t)
                    .unwrap_or_else(|e| panic!("{level} {}: {e}", t.name))
                    .unwrap_or_else(|| panic!("{base_name}: no particle role"));
                got.push((t, id));
            }
            for (t, id) in &got {
                let name = format!("{level} {}", t.name);
                let p = H1Particle::read(&m, t).unwrap();
                let built = &c.tree.tags[id.0 as usize & 0xffff].1;
                assert_eq!(built.group, map::FourCC(*b"prt3"), "{name}");
                assert!(built.raw.is_empty());
                let r = defs::from_built(d, &built.root).unwrap_or_else(|e| panic!("{name}: {e}"));
                let again = defs::to_built(d, &r, &mut |_| None).unwrap();
                assert_eq!(defs::from_built(d, &again).unwrap(), r, "{name}: writes the same");
                let Some(Val::Ref { target: Target::Id(stem), .. }) = r.at("shader_template") else {
                    panic!("{name}: stem")
                };
                let stem_name = if matches!(p.blend, 6 | 7) {
                    c.tree.tags[stem.index()].0.clone()
                } else {
                    base.name(*stem).unwrap().1.to_owned()
                };
                let want = particle_stem(p.blend).0;
                if base.find(b"stem", want).is_some() {
                    assert_eq!(stem_name, want, "{name}");
                }
                *stems_named.entry(stem_name).or_default() += 1;
                let (first, count) = if t.name == r"scenery\captain_implant\glowingdrip goo" {
                    (0,1) // H1 clamps both sequence phases to its sole sprite.
                } else { p.sequence_range() };
                assert_eq!(r.at("first_sequence"), Some(&Val::Int(first.into())), "{name}");
                assert_eq!(r.at("sequence_count"), Some(&Val::Int(count.into())), "{name}");
                // The sprite path evaluates `frame` with no null check
                // (0x00246cfc): it must hold a function.
                let Some(Val::Data(frame)) = r.at("frame.function") else { panic!("{name}: frame") };
                assert!(tags::effects::function::Function::parse(frame).is_ok(), "{name}: frame function");
                let Some(Val::Block(params)) = r.at("parameters") else { panic!() };
                let Some(Val::Block(pp)) = r.at("postprocess") else { panic!() };
                let Some(Val::Block(bitmaps)) = pp[0].at("bitmaps") else { panic!() };
                let param = match params[0].at("bitmap") {
                    Some(Val::Ref { target: Target::Id(b), .. }) => Some(*b),
                    _ => None,
                };
                let compiled = match bitmaps[0].at("bitmap") {
                    Some(Val::Datum(Target::Id(b))) => Some(*b),
                    _ => None,
                };
                assert_eq!(param, compiled, "{name}: bitmap parameter and compiled bitmap");
                assert_eq!(param.is_some(), p.bitmap.is_some(), "{name}: bitmap");
                if let Some(b) = param {
                    assert_eq!(c.tree.tags[b.0 as usize & 0xffff].1.group, map::FourCC(*b"bitm"), "{name}");
                }
                for f in ["collision_effect", "death_effect"] {
                    if let Some(Val::Ref { target: Target::Id(e), .. }) = r.at(f) {
                        assert!(e.0 & 0xffff_0000 != 0 || base.name(*e).is_some(), "{name}: {f}");
                    }
                }
                parts += 1;
            }
        }
    }
    println!("{parts} particles converted; stems {stems_named:?}");
    assert!(parts > 0);
}

/// Survey: Halo 1 effect particles (event `+0x38`, `0xe8` each): per
/// 4-byte word the value range over every distinct record, then sample
/// records with their event's duration bounds (`N` of them).
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn halo1_effect_particle_survey() {
    let mut seen = std::collections::BTreeSet::new();
    let mut words_at: BTreeMap<usize, BTreeMap<u32, usize>> = BTreeMap::new();
    let mut samples = Vec::new();
    let mut durations: BTreeMap<String, usize> = BTreeMap::new();
    for (_, m) in h1_maps() {
        for t in m.tags().iter().filter(|t| t.group == Group::new(b"effe")) {
            if !seen.insert(t.name.clone()) {
                continue;
            }
            let b = m.tag_data(t).unwrap();
            let Some(ev) = Block::read(b, 0x34) else { continue };
            let evs = m.block(ev, 0x44).unwrap().to_vec();
            for e in evs.chunks_exact(0x44) {
                let Some(pb) = Block::read(e, 0x38) else { continue };
                if pb.count == 0 {
                    continue;
                }
                *durations.entry(words(e, 0x8, 0x18)).or_default() += 1;
                let ps = m.block(pb, 0xe8).unwrap().to_vec();
                for p in ps.chunks_exact(0xe8) {
                    for o in (0..0xe8).step_by(4) {
                        *words_at.entry(o).or_default().entry(u32_at(p, o)).or_default() += 1;
                    }
                    if samples.len() < 400 {
                        let name = TagRef::read(p, 0x54).and_then(|r| m.tag(r.id).ok()).map(|x| x.name.clone()).unwrap_or_default();
                        samples.push(format!("{} [{}] {name}\n   {}\n   {}\n   {}\n   {}", t.name, words(e, 0x8, 0x18), words(p, 0, 0x3c), words(p, 0x3c, 0x78), words(p, 0x78, 0xb4), words(p, 0xb4, 0xe8)));
                    }
                }
            }
        }
    }
    for (o, v) in &words_at {
        let n: usize = v.values().sum();
        let nz: usize = v.iter().filter(|(w, _)| **w != 0).map(|(_, c)| c).sum();
        let mut top: Vec<_> = v.iter().collect();
        top.sort_by_key(|x| std::cmp::Reverse(*x.1));
        let show: Vec<String> = top.iter().take(6).map(|(w, c)| {
            let f = f32::from_bits(**w);
            if f.is_finite() && f.abs() > 1e-4 && f.abs() < 1e6 { format!("{f}x{c}") } else { format!("{w:#x}x{c}") }
        }).collect();
        println!("{o:#05x}: nonzero {nz}/{n}, {} distinct: {}", v.len(), show.join(" "));
    }
    let mut d: Vec<_> = durations.into_iter().collect();
    d.sort_by_key(|x| std::cmp::Reverse(x.1));
    println!("event delay/duration bounds: {:?}", &d[..d.len().min(12)]);
    let n = std::env::var("N").ok().and_then(|n| n.parse().ok()).unwrap_or(30);
    for s in samples.iter().step_by((samples.len() / n).max(1)) {
        println!("{s}");
    }
}

/// Whether Halo 1 draws particle `pt` at all: a sprite in its sequences.
fn draws(c: &mut h1_objects::convert::Converter<'_>, pt: &h1_map::Tag) -> bool {
    let p = h1_objects::particles::H1Particle::read(c.h1, pt).unwrap();
    c.particle_sprite_pixels(&p).unwrap().is_some()
}

fn view_count(on_markers: bool, camera: u16) -> usize {
    if on_markers && !matches!(camera, 1 | 2) { 2 } else { 1 }
}

/// Every Halo 1 effect particle of the campaign and multiplayer maps whose
/// `part` converts and draws a sprite becomes a particle system of its event in the converted
/// effect: one emitter on the converted `prt3`, at Halo 1's location, its
/// spawn rate times 30 times the event's duration Halo 1's count (the
/// event lasting at least a tick), its cone, size (its radius), direction
/// and offset Halo 1's, its lifespan the life Halo 1 shows it
/// (`Converter::particle_life`), its speed Halo 1's (`AXIS_SPEED` for
/// one that is not screen facing and has none), and its movement the
/// `part`'s point physics (`pphy`, `part +0x14`) at `H1PartPhysics::radius`.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn every_effect_particle_becomes_a_particle_system() {
    use h1_objects::base::Base;
    use h1_objects::convert::Converter;
    use h1_objects::particles::{AXIS_SPEED, H1PartPhysics, H1Particle, TICK, effect_for_conversion};
    use tags::defs::{self, Defs, Record, Target, Val};
    let d = Defs::builtin().group(map::FourCC(*b"effe")).unwrap();
    let blk = |r: &Record, p: &str| -> Vec<Record> {
        match r.at(p) {
            Some(Val::Block(b)) => b.clone(),
            x => panic!("{p}: {x:?}"),
        }
    };
    let constant = |r: &Record, p: &str| -> f32 {
        match r.at(&format!("{p}.function")) {
            Some(Val::Data(b)) => f32::from_le_bytes(b[4..8].try_into().unwrap()),
            x => panic!("{p}: {x:?}"),
        }
    };
    let close = |a: f32, b: f32| (a - b).abs() <= 1e-3 * (1.0 + b.abs());
    let (mut systems, mut effects, mut moving, mut smoke) = (0usize, 0usize, 0usize, 0usize);
    for (base_name, levels) in level_sets() {
        let mut base_map = h2_map(base_name);
        let base = Base::read(&mut base_map).unwrap();
        for level in levels {
            let Some(m) = h1_level(&level) else { continue };
            let mut c = Converter::new(&m, &base);
            let mut got = Vec::new();
            for t in m.tags().iter().filter(|t| t.group == Group::new(b"effe")) {
                let id = c.effect(t).unwrap_or_else(|e| panic!("{level} {}: {e}", t.name));
                got.push((t, id));
            }
            for (t, id) in &got {
                let name = format!("{level} {}", t.name);
                let (effect, h1) = effect_for_conversion(&m, t).unwrap();
                let on_markers = h1_objects::rebuild::effect_place(&effect.locations)
                    == h1_objects::rebuild::EffectPlace::Object;
                // The converted ones, in order, per event.
                let converted: Vec<Vec<_>> = h1
                    .iter()
                    .map(|(_, list)| {
                        list.iter()
                            .filter(|p| {
                                p.particle.and_then(|i| m.tag(i).ok()).is_some_and(|pt| {
                                    draws(&mut c, pt) && c.particle(pt).ok().flatten().is_some()
                                })
                            })
                            .flat_map(|p| std::iter::repeat_n(p, view_count(on_markers, p.camera)))
                            .collect()
                    })
                    .collect();
                let built = &c.tree.tags[id.0 as usize & 0xffff].1;
                let r = defs::from_built(d, &built.root).unwrap_or_else(|e| panic!("{name}: {e}"));
                let events = blk(&r, "events");
                assert_eq!(events.len(), h1.len(), "{name}");
                let mut any = false;
                for ((ev, (dur, _)), list) in events.iter().zip(&h1).zip(&converted) {
                    let ps = blk(ev, "particle_systems");
                    if ps.is_empty() {
                        continue;
                    }
                    any = true;
                    let Some(Val::List(db)) = ev.at("duration_bounds") else { panic!() };
                    let Val::Float(dmax) = db[1] else { panic!() };
                    assert!(dmax >= TICK - 1e-6, "{name}: event shorter than a tick");
                    let dm = ((dur[0] + dur[1]) * 0.5).max(TICK);
                    // Halo 1's particles first; particle systems' states follow.
                    assert!(ps.len() >= list.len(), "{name}: one system per converted particle");
                    let mut h = list.iter();
                    for s in &ps[..list.len()] {
                        let p = h.next().unwrap_or_else(|| panic!("{name}: more systems than particles"));
                        let Some(Val::Ref { target: Target::Id(pid), .. }) = s.at("particle") else { panic!() };
                        assert_eq!(c.tree.tags[pid.0 as usize & 0xffff].1.group, map::FourCC(*b"prt3"), "{name}");
                        assert_eq!(s.at("location"), Some(&Val::Int(p.location.into())), "{name}");
                        let e = &blk(s, "emitters")[0];
                        let count = (f32::from(p.count[0].max(0)) + f32::from(p.count[1].max(p.count[0]).max(0))) * 0.5;
                        assert!(close(constant(e, "spawn_rate") * 30.0 * dm, count), "{name}: count");
                        let part = H1Particle::read(&m, m.tag(p.particle.unwrap()).unwrap()).unwrap();
                        let mut speed = (p.velocity[0] + p.velocity[1]) * 0.5;
                        if part.orientation != 0 && speed == 0.0 {
                            speed = AXIS_SPEED;
                        }
                        assert!(close(constant(e, "initial_speed"), speed), "{name}: speed");
                        let life = c.particle_life(&part).unwrap();
                        assert!(close(constant(e, "lifespan"), life), "{name}: life");
                        assert_eq!(e.at("relative_direction"), Some(&Val::floats(&p.direction)), "{name}: direction");
                        assert_eq!(e.at("translational_offset"), Some(&Val::floats(&p.offset)), "{name}: offset");
                        assert!(close(constant(e, "velocity_input"), p.velocity_cone.to_degrees()), "{name}: cone");
                        assert!(close(constant(e, "particle_size"), (p.radius[0] + p.radius[1]) * 0.5), "{name}: size");
                        // Point physics: the part's `pphy` in the pmov's
                        // collision curves, at the drag radius.
                        let pt = m.tag(p.particle.unwrap()).unwrap();
                        let physics = H1PartPhysics::read(&m, pt).unwrap();
                        if let Some(pphy) = physics.physics {
                            let Some(Val::Ref { target: Target::Id(mv), .. }) = e.at("movement") else {
                                panic!("{name}: {} has point physics and no movement", pt.name)
                            };
                            let (_, mv) = &c.tree.tags[mv.0 as usize & 0xffff];
                            assert_eq!(mv.group, map::FourCC(*b"pmov"), "{name}");
                            let got = point_physics_of(&mv.root);
                            let src = m.tag_data(m.tag(pphy).unwrap()).unwrap();
                            let f32_at = |i: usize| f32::from_le_bytes(src[i..i + 4].try_into().unwrap());
                            assert_eq!(got.flags, u32_at(src, 0) & 0xffff, "{name}");
                            assert_eq!(got.particle_type_flags, physics.type_flags(), "{name}");
                            assert_eq!(got.mass, f32_at(4), "{name}");
                            assert_eq!(got.drag, [f32_at(0x24), f32_at(0x28)], "{name}");
                            // The drag radius at birth; its end, when the
                            // radius animation moves it, in a third curve.
                            let radius = physics.radius(p.radius, life, part.lifespan);
                            assert_eq!(got.radius, radius[0], "{name}");
                            assert_eq!(end_radius_of(&mv.root), (radius[1] != radius[0]).then_some(radius[1]), "{name}");
                            if t.name == "weapons\\plasma grenade\\effects\\detonation start"
                                && pt.name == "effects\\particles\\energy\\smoke c generic"
                            {
                                // `cold smoke puff`; radius 0.3..0.35, animation 1..1.
                                assert!(close(got.radius, 0.325), "{name}: {}", got.radius);
                                assert_eq!(got.drag[0], 350.0, "{name}");
                                assert!(close(got.mass, 118.613_35), "{name}");
                                smoke += 1;
                            }
                            moving += 1;
                        }
                        systems += 1;
                    }
                }
                effects += usize::from(any);
            }
        }
    }
    println!("{systems} particle systems on {effects} effects, {moving} with point physics ({smoke} plasma grenade smoke)");
    assert!(systems > 0);
    assert!(moving > 0);
}

/// The drag radius at the end of the life a converted `pmov` carries in
/// a third collision curve (`h1_tags::attachment::end_radius_words`), if
/// any.
fn end_radius_of(root: &map::build::Block) -> Option<f32> {
    use tags::defs::{self, Defs, Val};
    let d = Defs::builtin().group(map::FourCC(*b"pmov")).unwrap();
    let r = defs::from_built(d, root).unwrap();
    let Some(Val::Data(curve)) = r.at("movements[0].parameters[2].function") else {
        return None;
    };
    let mut words = [0u32; 4];
    for (word, b) in words.iter_mut().zip(curve[12..].chunks_exact(4)) {
        *word = u32::from_le_bytes(b.try_into().unwrap());
    }
    Some(h1_tags::attachment::end_radius_from_words(words).expect("a third curve is the end radius"))
}

/// The Halo 1 point physics a converted `pmov` carries in its two
/// collision curves' spare words (`h1_tags::attachment::PointPhysics`).
fn point_physics_of(root: &map::build::Block) -> h1_tags::attachment::PointPhysics {
    use tags::defs::{self, Defs, Val};
    let d = Defs::builtin().group(map::FourCC(*b"pmov")).unwrap();
    let r = defs::from_built(d, root).unwrap();
    assert_eq!(r.at("movements[0].kind"), Some(&Val::Int(1)));
    let mut words = [[0u32; 4]; 2];
    for (i, w) in words.iter_mut().enumerate() {
        let Some(Val::Data(curve)) = r.at(&format!("movements[0].parameters[{i}].function")) else {
            panic!("missing collision curve {i}");
        };
        for (word, b) in w.iter_mut().zip(curve[12..].chunks_exact(4)) {
            *word = u32::from_le_bytes(b.try_into().unwrap());
        }
    }
    h1_tags::attachment::PointPhysics::from_words(words).unwrap()
}

/// Survey: the block structure of every distinct Halo 1 `pctl`: each word
/// that reads as a block descriptor (a small count and an address inside
/// the tag's data), as tag-relative offsets, so the element sizes follow
/// from the addresses. Then each tag's words from the offsets in `PCTL_AT`
/// (`off:len` pairs, tag-relative).
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn halo1_pctl_structure_survey() {
    let mut seen = std::collections::BTreeSet::new();
    let spans: Vec<(usize, usize)> = std::env::var("PCTL_AT")
        .unwrap_or_default()
        .split(',')
        .filter_map(|s| {
            let (a, b) = s.split_once(':')?;
            Some((usize::from_str_radix(a.trim_start_matches("0x"), 16).ok()?, usize::from_str_radix(b.trim_start_matches("0x"), 16).ok()?))
        })
        .collect();
    for (_, m) in h1_maps() {
        for t in m.tags().iter().filter(|t| t.group == Group::new(b"pctl")) {
            if !seen.insert(t.name.clone()) {
                continue;
            }
            let b = m.tag_data(t).unwrap();
            let base = t.data_address;
            let mut blocks = Vec::new();
            for o in (0..b.len().saturating_sub(8)).step_by(4) {
                let n = u32_at(b, o);
                let a = u32_at(b, o + 4);
                if (1..=64).contains(&n) && a > base && ((a - base) as usize) < b.len() && (a - base) % 4 == 0 {
                    blocks.push(format!("{o:#x}:{n}@{:#x}", a - base));
                }
            }
            println!("pctl {} len {:#x}: {}", t.name, b.len(), blocks.join(" "));
            for (at, len) in &spans {
                println!("  {at:#x}: {}", words(b, *at, at + len));
            }
        }
    }
}

/// Every Halo 1 particle system (`pctl`) an effect event names as a part
/// becomes, after the event's particles, one particle system per lasting
/// particle state of each type that draws a sprite: on that state's converted `prt3`, at the
/// part's location, its type's initial count over the event, the state's
/// window's end in its type's state sequence as lifespan, half its scale times its longest
/// sprite side as size, its type's creation physics in the initial speed;
/// the part itself is no longer left out.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn every_pctl_part_becomes_particle_systems() {
    use h1_objects::base::Base;
    use h1_objects::convert::Converter;
    use h1_objects::particles::{TICK, effect_for_conversion, particle_system_types};
    use tags::defs::{self, Defs, Record, Target, Val};
    let d = Defs::builtin().group(map::FourCC(*b"effe")).unwrap();
    let blk = |r: &Record, p: &str| -> Vec<Record> {
        match r.at(p) {
            Some(Val::Block(b)) => b.clone(),
            x => panic!("{p}: {x:?}"),
        }
    };
    let constant = |r: &Record, p: &str| -> f32 {
        match r.at(&format!("{p}.function")) {
            Some(Val::Data(b)) => f32::from_le_bytes(b[4..8].try_into().unwrap()),
            x => panic!("{p}: {x:?}"),
        }
    };
    let close = |a: f32, b: f32| (a - b).abs() <= 1e-3 * (1.0 + b.abs());
    let mid = |b: [f32; 2]| (b[0] + b[1]) * 0.5;
    let (mut systems, mut parts, mut blends) = (0usize, 0usize, BTreeMap::<u16, usize>::new());
    for (base_name, levels) in level_sets() {
        let mut base_map = h2_map(base_name);
        let base = Base::read(&mut base_map).unwrap();
        for level in levels {
            let Some(m) = h1_level(&level) else { continue };
            let mut c = Converter::new(&m, &base);
            for t in m.tags().iter().filter(|t| t.group == Group::new(b"effe")) {
                let name = format!("{level} {}", t.name);
                let id = c.effect(t).unwrap_or_else(|e| panic!("{name}: {e}"));
                let (e, h1p) = effect_for_conversion(&m, t).unwrap();
                let on_markers = h1_objects::rebuild::effect_place(&e.locations)
                    == h1_objects::rebuild::EffectPlace::Object;
                // What each event should hold: its converted particles' count,
                // then per pctl part its lasting states.
                let mut want = Vec::new();
                for (ev, (dur, list)) in e.events.iter().zip(&h1p) {
                    let first = list
                        .iter()
                        .filter(|p| p.particle.and_then(|i| m.tag(i).ok()).is_some_and(|pt| draws(&mut c, pt) && c.particle(pt).ok().flatten().is_some()))
                        .map(|p| view_count(on_markers, p.camera))
                        .sum::<usize>();
                    let mut states = Vec::new();
                    for p in ev.parts.iter().filter(|p| p.group == Group::new(b"pctl")) {
                        let Some(pt) = p.reference.and_then(|i| m.tag(i).ok()) else { continue };
                        parts += 1;
                        let types = particle_system_types(&m, pt).unwrap();
                        let conv = c.particle_system_states(pt).unwrap();
                        // Each state's size scale: its type's first system
                        // state's multiplier ("Particle systems' scale").
                        let scales: Vec<_> = types
                            .iter()
                            .flat_map(|t| t.states.iter().filter(|s| s.lasts() && s.draws()).map(move |_| (t.size_scale(), t.initial_birth)))
                            .collect();
                        assert_eq!(conv.len(), scales.len(), "{name}: {}", pt.name);
                        for ((prt3, st, n), (scale, birth)) in conv.into_iter().zip(scales) {
                            *blends.entry(st.blend).or_default() += 1;
                            states.push((prt3, st, n, p.location, scale, p.create_in, birth));
                        }
                    }
                    want.push((*dur, first, states));
                }
                let built = &c.tree.tags[id.0 as usize & 0xffff].1;
                let r = defs::from_built(d, &built.root).unwrap_or_else(|e| panic!("{name}: {e}"));
                for (ev, (dur, first, states)) in blk(&r, "events").iter().zip(&want) {
                    let ps = blk(ev, "particle_systems");
                    // Only pctl states always use both views on markers.
                    let copies = view_count(on_markers, 0);
                    assert_eq!(ps.len(), first + copies * states.len(), "{name}: systems");
                    let dm = mid(*dur).max(TICK);
                    for (s, (prt3, st, n, loc, scale, create_in, birth)) in ps[*first..].iter().step_by(copies).zip(states) {
                        let Some(Val::Ref { target: Target::Id(pid), .. }) = s.at("particle") else { panic!() };
                        assert_eq!(pid, prt3, "{name}");
                        assert_eq!(c.tree.tags[pid.0 as usize & 0xffff].1.group, map::FourCC(*b"prt3"));
                        assert_eq!(s.at("location"), Some(&Val::Int((*loc).into())), "{name}");
                        let em = &blk(s, "emitters")[0];
                        assert!(close(constant(em, "spawn_rate") * 30.0 * dm, f32::from(*n)), "{name}: count");
                        // To the end of its window in the state sequence.
                        let life = st.window.map_or(mid(st.duration) + mid(st.transition), |w| w.fade_out[1]);
                        assert!(close(constant(em, "lifespan"), life), "{name}: lifespan");
                        assert!(close(constant(em, "particle_size"), mid(st.radius()) * scale.scale), "{name}: size");
                        assert_eq!(s.at("environment"), Some(&Val::Int((*create_in).into())), "{name}: environment");
                        // The type's creation physics as the birth hook's
                        // words ("Particle creation physics"); still with 0.
                        let Some(Val::Data(b)) = em.at("initial_speed.function") else { panic!("{name}: speed") };
                        let word = |k: usize| u32::from_le_bytes(b[12 + 4 * k..16 + 4 * k].try_into().unwrap());
                        match birth.kind {
                            1 | 2 => {
                                let magic = if birth.kind == 1 {
                                    h1_tags::attachment::RADIAL_BIRTH
                                } else {
                                    h1_tags::attachment::DIRECTIONAL_BIRTH
                                };
                                assert_eq!(word(0), magic, "{name}: creation physics");
                                assert_eq!([word(1), word(2), word(3)], birth.constants.map(f32::to_bits), "{name}: constants");
                            }
                            _ => assert_eq!(constant(em, "initial_speed"), 0.0, "{name}: still"),
                        }
                        systems += 1;
                    }
                }
            }
        }
    }
    println!("{parts} pctl parts as {systems} particle systems; state blend functions {blends:?}");
    assert!(systems > 0);
}

#[test]
#[ignore = "reads the Halo 1 and Halo 2 discs"]
fn retail_maximum_and_premultiplied_particles_keep_their_mask_and_motion() {
    use h1_convert::shad::program::glass::{ParticleBlend, ParticleCoordinates};
    use h1_objects::{
        base::Base,
        convert::Converter,
        particles::{H1Particle, particle_system_types},
    };
    use tags::{
        defs::{self, Defs, Target, Val},
        effects::function::{Function, FunctionType},
    };
    let (mut maps, mut maximum, mut ice) = (0, 0, 0);
    let mut states = 0;
    for (base_name, levels) in level_sets() {
        let base = Base::read(&mut h2_map(base_name)).unwrap();
        for level in levels {
            let Some(h1) = h1_level(&level) else { continue };
            maps += 1;
            for system in h1.tags().iter().filter(|t| t.group == Group::new(b"pctl")) {
                for ty in particle_system_types(&h1, system).unwrap() {
                    for state in ty.states {
                        assert!(
                            ParticleBlend::from_source(state.blend).is_none(),
                            "{level} {}: state {} needs a rebuilt particle shader",
                            system.name, state.name
                        );
                        states += 1;
                    }
                }
            }
            let mut c = Converter::new(&h1, &base);
            for t in h1.tags().iter().filter(|t| t.group == Group::new(b"part")) {
                let source = H1Particle::read(&h1, t).unwrap();
                let Some(blend) = ParticleBlend::from_source(source.blend) else {
                    continue;
                };
                let mode = match t.name.rsplit('\\').next().unwrap() {
                    "glass breakable" => ParticleCoordinates::Sprite,
                    "glass death" => ParticleCoordinates::Screen,
                    "ice" => {
                        assert_eq!(blend, ParticleBlend::Premultiplied, "{level}");
                        ParticleCoordinates::Screen
                    }
                    "glowingdrip goo" => ParticleCoordinates::Primary,
                    other => panic!("unexpected rebuilt particle {level}/{other}"),
                };
                let id = c.particle(t).unwrap().unwrap();
                let read = |id: map::TagId| {
                    let built = &c.tree.tags[id.index()].1;
                    defs::from_built(Defs::builtin().group(built.group).unwrap(), &built.root)
                        .unwrap()
                };
                let p = read(id);
                let Some(Val::Ref {
                    target: Target::Id(stem),
                    ..
                }) = p.at("shader_template")
                else {
                    panic!()
                };
                assert_eq!(c.tree.tags[stem.index()].0, blend.stem(mode));
                assert_eq!(
                    p.at("vertex_shader"),
                    Some(&Val::Int(if mode == ParticleCoordinates::Sprite {
                        1
                    } else {
                        0
                    }))
                );
                assert_eq!(
                    p.at("flags"),
                    Some(&Val::Int(
                        if mode == ParticleCoordinates::Primary { 0x34 } else { 0x36 }
                            // `part` flag 0x10, dies at rest.
                            | if source.flags & 0x10 != 0 { 0x200 } else { 0 }
                    ))
                );
                let Some(Val::Block(b)) = p.at("postprocess[0].bitmaps") else {
                    panic!()
                };
                if mode == ParticleCoordinates::Primary {
                    assert_eq!(b.len(), 1);
                    assert_eq!(p.at("sequence_count"), Some(&Val::Int(1)));
                } else {
                    assert_eq!(p.at("first_sequence"), Some(&Val::Int(0)));
                    assert_eq!(p.at("sequence_count"), Some(&Val::Int(4)));
                    let Some(Val::Datum(Target::Id(mask))) = b[1].at("bitmap") else {
                        panic!()
                    };
                    let bytes = h1.tag_data(t).unwrap();
                    let source = h1_map::TagRef::read(bytes, 0xfc).unwrap();
                    assert_eq!(c.tree.tags[mask.index()].0, h1.tag(source.id).unwrap().name);
                    assert_eq!(
                        p.at("postprocess[0].animations[0].target"),
                        Some(&Val::Int(0xb1))
                    );
                    for (index, at) in [(4, 0x110), (5, 0x120)] {
                        let path = format!("postprocess[0].properties[{index}]");
                        let Some(Val::Data(data)) = p.at(&format!("{path}.function")) else {
                            panic!()
                        };
                        let fun = Function::parse(data).unwrap();
                        assert_eq!(fun.kind, FunctionType::Periodic);
                        assert_eq!(fun.sub_types[0], bytes[at + 2]);
                        let period = f32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap());
                        assert_eq!(p.at(&format!("{path}.input_b")), Some(&Val::Float(period)));
                    }
                }
                match blend {
                    ParticleBlend::Maximum => maximum += 1,
                    ParticleBlend::Premultiplied => ice += 1,
                }
            }
        }
    }
    assert_eq!((maps, states, maximum, ice), (23, 629, 47, 23));
}

/// Exercise the public owner entry point. Count duplicate references on an
/// owner independently and require each target to be a locally rebuilt tag.
#[test]
#[ignore = "reads the original Xbox Halo 1 and Halo 2 discs"]
fn every_retail_widget_reaches_its_owner() {
    use h1_objects::base::Base;
    use h1_objects::convert::{Converter, local_index};
    use h1_objects::h1::{OBJECT_TYPES, elements};
    use map::build::FixupKind;

    let mut failures = Vec::new();
    let mut counts = BTreeMap::new();
    for (base_name, levels) in level_sets() {
        let base = Base::read(&mut h2_map(base_name)).unwrap();
        for level in levels {
            // Some multiplayer maps belonged to the later PC release.
            let Some(map) = h1_level(&level) else { continue };
            let mut converter = Converter::new(&map, &base);
            for owner in map.tags().iter().filter(|t| {
                OBJECT_TYPES.iter().any(|g| t.group == Group::new(g))
            }) {
                let bytes = map.tag_data(owner).unwrap();
                let mut expected = Vec::new();
                for (src_offset, stride) in [(0x14c, 0x20), (0x140, 0x48)] {
                    for row in elements(&map, bytes, src_offset, stride).unwrap() {
                        let source = TagRef::read(row, 0).unwrap();
                        if src_offset == 0x140 && source.group != Group::new(b"mgs2") {
                            continue;
                        }
                        let tag = map.tag(source.id).unwrap();
                        let group = tag.group.0.to_be_bytes();
                        let (dst_offset, dst_group) = match &group {
                            b"mgs2" => (0x94, *b"MGS2"),
                            b"elec" => (0x9c, *b"tdtl"),
                            b"flag" => (0x9c, *b"clwd"),
                            b"ant!" => (0x9c, *b"ant!"),
                            b"glw!" => (0x94, *b"MGS2"),
                            _ => panic!("{level} {} has unexpected widget {}", owner.name, tag.group),
                        };
                        let marker = (dst_offset == 0x94).then(|| {
                            let name = if src_offset == 0x140 { &row[0x10..0x30] }
                                else { &map.tag_data(tag).unwrap()[..32] };
                            let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
                            String::from_utf8(name[..end].to_vec()).unwrap()
                        });
                        expected.push((dst_offset, map::FourCC(dst_group), tag.name.clone(), marker));
                        if &group == b"flag" {
                            expected.push((0x9c, map::FourCC(dst_group), format!("{}\\upper", tag.name), None));
                        }
                        if &group == b"elec" {
                            for end in elements(&map, map.tag_data(tag).unwrap(), 0x98, 0xe4).unwrap() {
                                let n = end[..32].iter().position(|&c| c == 0).unwrap_or(32);
                                let name = std::str::from_utf8(&end[..n]).unwrap().to_ascii_lowercase();
                                expected.push((0x94, map::FourCC(dst_group), tag.name.clone(), Some(name)));
                            }
                        }
                        *counts.entry((src_offset, group)).or_insert(0usize) += 1;
                    }
                }
                if expected.is_empty() { continue }
                let owner_id = match converter.object(owner) {
                    Ok(id) => id,
                    Err(e) => {
                        failures.push(format!("{level} {}: {e}", owner.name));
                        continue;
                    }
                };
                let tree = &converter.tree.tags;
                let root = &tree[local_index(owner_id).unwrap()].1.root;
                let mut matched = std::collections::BTreeSet::new();
                for (offset, group, path, marker) in expected {
                    let found = root.fixups.iter().find(|f| f.offset == offset).and_then(|f| {
                        let FixupKind::Block { count, child } = &f.kind else { return None };
                        (0..*count).find(|&i| {
                            let at = i * if offset == 0x94 { 0x18 } else { 8 };
                            if matched.contains(&(offset, i)) { return false }
                            let Some(f) = child.fixups.iter().find(|f| f.offset == at) else { return false };
                            let FixupKind::TagRef(target) = &f.kind else { return false };
                            let Some((name, built)) = local_index(*target).and_then(|i| tree.get(i)) else { return false };
                            *name == path && built.group == group && marker.as_ref().is_none_or(|want| {
                                child.fixups.iter().any(|f| f.offset == at + 8
                                    && matches!(&f.kind, FixupKind::StringId(s) if s == want))
                                    || (want.is_empty() && child.bytes[at as usize + 8..at as usize + 12] == [0; 4])
                            })
                        })
                    });
                    if let Some(i) = found {
                        matched.insert((offset, i));
                    } else {
                        failures.push(format!("{level} {}: missing {group} {path} at {marker:?}", owner.name));
                    }
                }
            }
        }
    }
    assert_eq!(counts, BTreeMap::from([
        ((0x14c, *b"ant!"), 51), ((0x14c, *b"mgs2"), 175),
        ((0x14c, *b"elec"), 15), ((0x14c, *b"flag"), 13),
        ((0x14c, *b"glw!"), 8), ((0x140, *b"mgs2"), 1),
    ]));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
