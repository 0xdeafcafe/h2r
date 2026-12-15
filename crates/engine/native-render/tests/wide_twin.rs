//! The render twin of docs/engine/wide-geometry.md ("Verification"): every
//! structure section of every map on the retail disc (`H2_DISC`; run with
//! `cargo xtask test -p native-render --disc -E 'test(every_disc_section_survives_the_wide_block)'`),
//! widened (`level_geo::WideSection::from_retail`), written as a `wgeo`
//! render block and read back under `GeoLimits::RETAIL`, gives the world
//! builder the same input (`load::section_input_wide`) as the retail
//! section (`load::section_input`), and still fits retail's limits.
//! `every_disc_map_twin_builds_its_source_world` writes each map's render
//! twin (`level_geo::twin::write` with no collision writer: the collision
//! twin's checks are `sim_collision_differential`'s `disc/wide_twin.rs`),
//! loads both through the loader, and holds each section's opaque-vertex
//! count to its source owner's.
#![cfg(feature = "gpu")]

use std::io::{BufReader, Cursor};
use std::sync::Arc;

use level_geo::{GeoLimits, WideSection, wgeo};
use map::ResourceFile;
use native_render::load::{section_input, section_input_wide, scenario_bsps};
use native_render::world::SectionInput;
use tags::structure::StructureRender;

/// The map's raw blocks from the disc's map files, held in memory.
struct Raw(assets::ResourceFiles);

impl tags::geometry::RawSource for Raw {
    fn read_raw(&mut self, pointer: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        self.0.read(pointer.file, pointer.offset, size).map_err(|_| tags::Error::MissingResource(pointer.file))
    }
}

fn bits<const N: usize>(v: &[[f32; N]]) -> Vec<[u32; N]> {
    v.iter().map(|a| a.map(f32::to_bits)).collect()
}

/// The first field where the two builder inputs differ (floats compared
/// bit for bit), or `None` when they are the same.
fn difference(a: &SectionInput, b: &SectionInput) -> Option<String> {
    let fields: [(&str, bool); 9] = [
        ("positions", bits(&a.positions) == bits(&b.positions)),
        ("uvs", bits(&a.uvs) == bits(&b.uvs)),
        ("lightmap_uvs", bits(&a.lightmap_uvs) == bits(&b.lightmap_uvs)),
        ("normals", bits(&a.normals) == bits(&b.normals)),
        ("binormals", bits(&a.binormals) == bits(&b.binormals)),
        ("tangents", bits(&a.tangents) == bits(&b.tangents)),
        ("lighting", bits(&a.lighting) == bits(&b.lighting)),
        ("baked_colors", a.baked_colors == b.baked_colors),
        ("bucket_colors", a.bucket_colors == b.bucket_colors),
    ];
    if let Some((name, _)) = fields.iter().find(|(_, same)| !same) {
        return Some(format!("{name} differ"));
    }
    if a.source.is_some() != b.source.is_some() {
        return Some("source differs".into());
    }
    if a.parts.len() != b.parts.len() {
        return Some(format!("{} parts against {}", a.parts.len(), b.parts.len()));
    }
    for (i, (p, q)) in a.parts.iter().zip(&b.parts).enumerate() {
        if (p.material, p.transparent) != (q.material, q.transparent) || p.triangles != q.triangles {
            return Some(format!(
                "part {i}: material {} transparent {} {} triangles against material {} transparent {} {} triangles",
                p.material, p.transparent, p.triangles.len(), q.material, q.transparent, q.triangles.len()
            ));
        }
    }
    None
}

#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn every_disc_section_survives_the_wide_block() {
    let disc = std::env::var_os("H2_DISC").expect("set H2_DISC");
    let mut iso = xiso::Xiso::open(BufReader::new(std::fs::File::open(&disc).unwrap())).unwrap();
    let entries = iso.entries().unwrap();
    let file_name = |e: &xiso::Entry| e.path.rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
    let mut shared = Vec::new();
    for (sel, name) in [
        (ResourceFile::MainMenu, "mainmenu.map"),
        (ResourceFile::Shared, "shared.map"),
        (ResourceFile::SinglePlayerShared, "single_player_shared.map"),
    ] {
        if let Some(e) = entries.iter().find(|e| file_name(e) == name) {
            let bytes: Arc<[u8]> = iso.read(e).unwrap().into();
            shared.push((sel, bytes));
        }
    }
    let mut maps: Vec<_> = entries.iter().filter(|e| file_name(e).ends_with(".map")).collect();
    maps.sort_by_key(|e| file_name(e));
    assert!(!maps.is_empty(), "maps on the disc");
    let mut compared_maps = 0;
    for entry in maps {
        let name = file_name(entry);
        let local: Arc<[u8]> = iso.read(entry).unwrap().into();
        let mut m = map::Map::from_reader(Cursor::new(local.to_vec())).unwrap();
        let mut files = assets::ResourceFiles::new();
        for (sel, bytes) in &shared {
            files.set_bytes(*sel, bytes.clone());
        }
        files.set_bytes(ResourceFile::Local, local);
        let mut raw = Raw(files);
        let bsps = match scenario_bsps(&mut m) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{name}: no structure ({e})");
                continue;
            }
        };
        let (mut sections, mut vertices, mut indices, mut block_bytes, mut undecoded) = (0usize, 0usize, 0usize, 0usize, 0usize);
        for (bi, &(bsp_id, _)) in bsps.iter().enumerate() {
            let bsp = StructureRender::read(&mut m, bsp_id).unwrap_or_else(|e| panic!("{name} structure {bi}: {e}"));
            let materials = Some(bsp.material_count as usize);
            // Every cluster's section, then every instanced definition's,
            // decoded as `load_world` decodes them.
            let headers = bsp
                .clusters
                .iter()
                .enumerate()
                .map(|(i, c)| (format!("cluster {i}"), &c.geometry))
                .chain(bsp.instance_definitions.iter().enumerate().map(|(i, d)| (format!("instanced definition {i}"), &d.geometry)));
            let mut retail = Vec::new();
            for (owner, header) in headers {
                match header.load(&mut raw, materials) {
                    Ok(Some(s)) => retail.push((owner, s)),
                    Ok(None) => {}
                    Err(_) => undecoded += 1,
                }
            }
            let wide: Vec<WideSection> = retail.iter().map(|(_, s)| WideSection::from_retail(s)).collect();
            let block = wgeo::encode_render(&wide);
            let decoded = wgeo::decode_render(&block, &GeoLimits::RETAIL).unwrap_or_else(|e| panic!("{name} structure {bi}: the render block reads back: {e}"));
            assert_eq!(decoded.len(), retail.len(), "{name} structure {bi}: sections read back");
            for (si, ((owner, s), d)) in retail.iter().zip(&decoded).enumerate() {
                let at = format!("{name} structure {bi} section {si} ({owner})");
                if let Err(e) = d.fits(&GeoLimits::RETAIL) {
                    panic!("{at}: the read-back section does not fit retail: {e:?}");
                }
                match (section_input(s), section_input_wide(d)) {
                    (None, None) => {}
                    (Some(_), None) => panic!("{at}: the retail section is builder input, the wide one is not"),
                    (None, Some(_)) => panic!("{at}: the wide section is builder input, the retail one is not"),
                    (Some(a), Some(b)) => {
                        if let Some(diff) = difference(&a, &b) {
                            panic!("{at}: {diff}");
                        }
                    }
                }
                sections += 1;
                vertices += s.vertex_count();
                indices += s.indices.len();
            }
            block_bytes += block.len();
        }
        eprintln!(
            "{name}: {} structures, {sections} sections compared, {vertices} vertices, {indices} indices, {block_bytes} block bytes, {undecoded} not decoded",
            bsps.len()
        );
        compared_maps += 1;
    }
    assert!(compared_maps > 0, "a map with structure on the disc");
}

/// The map file `bytes` with the disc's shared maps, as the loader reads
/// its raw blocks.
fn raw_of(shared: &[(ResourceFile, Arc<[u8]>)], bytes: Arc<[u8]>) -> Raw {
    let mut files = assets::ResourceFiles::new();
    for (sel, b) in shared {
        files.set_bytes(*sel, b.clone());
    }
    files.set_bytes(ResourceFile::Local, bytes);
    Raw(files)
}

/// What one structure's world builds into, every float as its bits: the
/// section streams the builder gathered and the draw lists.
fn world_streams_and_draws(w: &native_render::world::World) -> (Vec<u8>, Vec<u8>, Vec<u32>, String, String, String) {
    (
        bytemuck::cast_slice(&w.vertices).to_vec(),
        bytemuck::cast_slice(&w.program_vertices).to_vec(),
        w.indices.clone(),
        format!("{:?}", w.draws),
        format!("{:?}", w.transparents),
        format!("{:?}", w.sections),
    )
}

/// The render twin's map half: every disc map written as its wide twin
/// (`level_geo::twin::write`, `h2 maps widen`) to a temporary directory,
/// read back, and both the source and the twin loaded through the loader
/// (`load::wide_geometry`, `load::load_world`): the twin's structures are
/// wide, and each builds the same section streams and draw lists as its
/// source. Run with `cargo xtask test -p native-render --disc -E
/// 'test(every_disc_map_twin_builds_its_source_world)'`.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn every_disc_map_twin_builds_its_source_world() {
    use native_render::load::{load_world, wide_geometry};
    let disc = std::env::var_os("H2_DISC").expect("set H2_DISC");
    let mut iso = xiso::Xiso::open(BufReader::new(std::fs::File::open(&disc).unwrap())).unwrap();
    let entries = iso.entries().unwrap();
    let file_name = |e: &xiso::Entry| e.path.rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
    let mut shared = Vec::new();
    for (sel, name) in [
        (ResourceFile::MainMenu, "mainmenu.map"),
        (ResourceFile::Shared, "shared.map"),
        (ResourceFile::SinglePlayerShared, "single_player_shared.map"),
    ] {
        if let Some(e) = entries.iter().find(|e| file_name(e) == name) {
            let bytes: Arc<[u8]> = iso.read(e).unwrap().into();
            shared.push((sel, bytes));
        }
    }
    let dir = std::env::temp_dir().join(format!("h2-wide-twin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut maps: Vec<_> = entries.iter().filter(|e| file_name(e).ends_with(".map")).collect();
    maps.sort_by_key(|e| file_name(e));
    let mut twinned = 0;
    for entry in maps {
        let name = file_name(entry);
        let local: Arc<[u8]> = iso.read(entry).unwrap().into();
        let mut source = map::Map::from_reader(Cursor::new(local.to_vec())).unwrap();
        let bsps = match scenario_bsps(&mut source) {
            Ok(b) if !b.is_empty() => b,
            _ => {
                eprintln!("{name}: no structure");
                continue;
            }
        };
        let twin = level_geo::twin::write(&mut source, None).unwrap_or_else(|e| panic!("{name}: the twin: {e}"));
        let path = dir.join(&name);
        std::fs::write(&path, &twin.bytes).unwrap();
        let twin_bytes: Arc<[u8]> = std::fs::read(&path).unwrap().into();
        std::fs::remove_file(&path).unwrap();
        let mut wide = map::Map::from_reader(Cursor::new(twin_bytes.to_vec())).unwrap();
        wide.validate_checksum().unwrap_or_else(|e| panic!("{name}: the twin's checksum: {e}"));
        let mut source_raw = raw_of(&shared, local.clone());
        let mut twin_raw = raw_of(&shared, twin_bytes);
        for (index, &(bsp, _)) in bsps.iter().enumerate() {
            let at = format!("{name} structure {index}");
            assert!(
                wide_geometry(&mut source, &mut source_raw, bsp).unwrap().is_none(),
                "{at}: the source is not wide"
            );
            let geo = wide_geometry(&mut wide, &mut twin_raw, bsp)
                .unwrap_or_else(|e| panic!("{at}: the twin's wide geometry: {e}"))
                .unwrap_or_else(|| panic!("{at}: the twin has no wgeo tag for the structure"));
            // Each section with geometry carries its owner's opaque-vertex
            // count, which the twin zeroes in the sbsp.
            let structure = StructureRender::read(&mut source, bsp).unwrap_or_else(|e| panic!("{at}: {e}"));
            let headers = structure
                .clusters
                .iter()
                .map(|c| &c.geometry)
                .chain(structure.instance_definitions.iter().map(|d| &d.geometry));
            for (si, (s, header)) in geo.sections.iter().zip(headers).enumerate() {
                if !s.is_empty() {
                    assert_eq!(s.opaque_vertices, u32::from(header.info.unknown_0c), "{at} section {si}: opaque vertices");
                }
            }
            let a = load_world(&mut source, &mut source_raw, index, None).unwrap_or_else(|e| panic!("{at}: source: {e}"));
            let b = load_world(&mut wide, &mut twin_raw, index, Some(&geo)).unwrap_or_else(|e| panic!("{at}: twin: {e}"));
            let (a, b) = (world_streams_and_draws(&a.world), world_streams_and_draws(&b.world));
            for (field, same) in [
                ("vertices", a.0 == b.0),
                ("program vertices", a.1 == b.1),
                ("indices", a.2 == b.2),
                ("draws", a.3 == b.3),
                ("transparents", a.4 == b.4),
                ("sections", a.5 == b.5),
            ] {
                assert!(same, "{at}: the twin's {field} differ from the source's");
            }
        }
        let s: Vec<String> = twin
            .structures
            .iter()
            .map(|s| format!("{} sections, {} undecoded, {} block bytes", s.sections, s.undecoded.len(), s.render_bytes))
            .collect();
        eprintln!("{name}: twin {} bytes; {}", twin.bytes.len(), s.join("; "));
        twinned += 1;
    }
    let _ = std::fs::remove_dir(&dir);
    assert!(twinned > 0, "a map with structure on the disc");
}
