//! Which render fields of a structure BSP's clusters, parts and sections
//! retail fills, and the visibility layout of retail sections.
//!
//! Reads the owner's Halo 2 disc (`$H2_DISC`). Only which 16-bit words are
//! nonzero is counted; no retail bytes are kept or written.

use std::fs::File;
use std::io::{BufReader, Cursor};

use map::{CacheType, FourCC, Map};
use tags::structure::StructureRender;

struct Mem(Vec<u8>);
impl tags::geometry::RawSource for Mem {
    fn read_raw(&mut self, p: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        let s = p.offset as usize;
        self.0
            .get(s..s + size as usize)
            .map(<[u8]>::to_vec)
            .ok_or(tags::Error::Invalid("raw range"))
    }
}

/// A record kind whose 16-bit words are counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Record {
    Cluster,
    Part,
    Section,
}

/// Per 16-bit word of a record: how often it was nonzero, of how many.
#[derive(Default, Debug)]
struct Words {
    nonzero: Vec<usize>,
    seen: usize,
}
impl Words {
    fn add(&mut self, b: &[u8]) {
        if self.nonzero.len() < b.len() / 2 {
            self.nonzero.resize(b.len() / 2, 0);
        }
        for (i, w) in b.as_chunks::<2>().0.iter().enumerate() {
            if *w != [0, 0] {
                self.nonzero[i] += 1;
            }
        }
        self.seen += 1;
    }
}

#[derive(Default, Debug)]
struct Survey {
    cluster: Words,
    part: Words,
    section: Words,
    /// Stream types and how many sections carry each.
    streams: std::collections::BTreeMap<u8, usize>,
    sections: usize,
    /// Parts whose centre and box are all zero.
    empty_spheres: usize,
    /// Per 32-bit word of a bitmap image (0x74 bytes): how often it is
    /// `0xffffffff` ("none": no LOD, not in the texture cache), and of how
    /// many images.
    image_none: Vec<usize>,
    images: usize,
    /// Sections whose visibility code and reorder table the engine's
    /// volume pass would misread, and why.
    visibility: Vec<String>,
}

/// Bitmap image size.
const IMAGE: usize = 0x74;

/// Counts which words of every image of every bitmap in `m` are none.
fn survey_images(m: &mut Map<Cursor<Vec<u8>>>, s: &mut Survey) {
    s.image_none.resize(IMAGE / 4, 0);
    let ids: Vec<_> = m
        .tags()
        .iter()
        .filter(|t| t.group == FourCC(*b"bitm"))
        .filter_map(|t| Some((t.id, t.location?.address)))
        .collect();
    for (id, at) in ids {
        let b = m.read_tag_bytes(id).unwrap();
        let word = |o: usize| {
            b.get(o..o + 4)
                .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
        };
        let (Some(n), Some(p)) = (word(0x44), word(0x48)) else {
            continue;
        };
        let Some(p) = p.checked_sub(at).map(|p| p as usize) else {
            continue;
        };
        for i in 0..n as usize {
            let o = p + IMAGE * i;
            if o + IMAGE > b.len() {
                break;
            }
            for k in 0..IMAGE / 4 {
                if word(o + 4 * k) == Some(u32::MAX) {
                    s.image_none[k] += 1;
                }
            }
            s.images += 1;
        }
    }
}
impl Survey {
    fn words(&self, r: Record) -> &Words {
        match r {
            Record::Cluster => &self.cluster,
            Record::Part => &self.part,
            Record::Section => &self.section,
        }
    }
}

/// Every drawn cluster's records of one structure BSP in `m`.
fn survey_bsp(m: &mut Map<Cursor<Vec<u8>>>, file: &[u8], id: map::TagId, s: &mut Survey) {
    let render = StructureRender::read(m, id).unwrap();
    let mut raw = Mem(file.to_vec());
    for c in &render.clusters {
        let Some(sec) = c
            .geometry
            .load(&mut raw, Some(render.material_count as usize))
            .unwrap()
        else {
            continue;
        };
        if sec.parts.is_empty() {
            continue;
        }
        s.cluster.add(&c.raw);
        for p in &sec.parts {
            s.part.add(&p.raw);
            if p.raw[0x10..0x1c]
                .iter()
                .chain(&p.raw[0x30..0x48])
                .all(|&b| b == 0)
            {
                s.empty_spheres += 1;
            }
        }
        let block = tags::geometry::load_block(&c.geometry.block, &mut raw)
            .unwrap()
            .unwrap();
        s.section.add(block.section());
        if let Err(e) = visibility_layout(&block) {
            s.visibility.push(e);
        }
        for v in &sec.vertex_buffers {
            *s.streams.entry(v.type_id).or_default() += 1;
        }
        s.sections += 1;
    }
}

fn retail_survey(disc: &str) -> Survey {
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(disc).unwrap())).unwrap();
    let mut s = Survey::default();
    for e in iso.entries().unwrap() {
        if !e.path.ends_with(".map") {
            continue;
        }
        let bytes = iso.read(&e).unwrap();
        let Ok(mut m) = Map::from_reader(Cursor::new(bytes.clone())) else {
            continue;
        };
        if m.header().cache_type != CacheType::Multiplayer {
            continue;
        }
        let ids: Vec<_> = m
            .tags()
            .iter()
            .filter(|t| t.group == FourCC(*b"sbsp") && t.location.is_some())
            .map(|t| t.id)
            .collect();
        for id in ids {
            survey_bsp(&mut m, &bytes, id, &mut s);
        }
        survey_images(&mut m, &mut s);
    }
    s
}

#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn retail_render_fields() {
    let disc = std::env::var("H2_DISC").expect("set H2_DISC");
    let s = retail_survey(&disc);
    for r in [Record::Cluster, Record::Part, Record::Section] {
        let w = s.words(r);
        eprintln!("{r:?}: {} records", w.seen);
        for (i, n) in w.nonzero.iter().enumerate() {
            if *n > 0 {
                eprintln!("  +{:#04x}: {n}", 2 * i);
            }
        }
    }
    eprintln!("streams over {} sections: {:?}", s.sections, s.streams);
    assert!(s.cluster.seen > 0);
}

/// Section `block`'s visibility code and reorder table, checked as the
/// engine's volume pass reads them (`h1_convert::structure::check_visibility`).
fn visibility_layout(block: &tags::geometry::LoadedBlock) -> Result<(), String> {
    let sec = block.section();
    let n = u32::from_le_bytes(sec[8..12].try_into().unwrap()) as usize;
    let res = |field: u16| {
        block
            .resources()
            .iter()
            .find(|r| {
                r.field_offset == field && r.kind != tags::geometry::ResourceKind::VertexBuffer
            })
            .and_then(|r| block.resource(r))
    };
    let code = res(0x28).ok_or("no visibility code")?;
    let table = res(0x30).ok_or("no reorder table")?;
    h1_convert::structure::check_visibility(n, code, table)
}

#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn retail_visibility_layout() {
    let disc = std::env::var("H2_DISC").expect("set H2_DISC");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(disc).unwrap())).unwrap();
    let mut ok = 0;
    let mut bad = std::collections::BTreeMap::<String, usize>::new();
    for e in iso.entries().unwrap() {
        if !e.path.ends_with(".map") {
            continue;
        }
        let bytes = iso.read(&e).unwrap();
        let Ok(mut m) = Map::from_reader(Cursor::new(bytes.clone())) else {
            continue;
        };
        let ids: Vec<_> = m
            .tags()
            .iter()
            .filter(|t| t.group == FourCC(*b"sbsp") && t.location.is_some())
            .map(|t| t.id)
            .collect();
        for id in ids {
            let render = StructureRender::read(&mut m, id).unwrap();
            let mut raw = Mem(bytes.clone());
            for c in &render.clusters {
                let Ok(Some(block)) = tags::geometry::load_block(&c.geometry.block, &mut raw)
                else {
                    continue;
                };
                match visibility_layout(&block) {
                    Ok(()) => ok += 1,
                    Err(e) => {
                        let e = e
                            .split(|c: char| c.is_ascii_digit())
                            .next()
                            .unwrap()
                            .to_owned();
                        *bad.entry(e).or_default() += 1;
                    }
                }
            }
        }
    }
    eprintln!("retail: {ok} sections as the normal path reads them; otherwise {bad:#?}");
    assert!(ok > 0);
}
