//! Disc tests of the structure's render geometry against independent
//! sources: each instance mesh against its definition's collision, a known
//! Guardian part's triangles and bounds, and the written sections read back
//! through the game's section reader (docs/games/h3/geometry.md,
//! "Checking the render geometry").

use crate::geometry::{self, Buffers, Compression, MeshDef};
use crate::readback::{cluster_section, collision_triangles, point_triangle};
use crate::structure::{self, Converted};
use crate::tests::{disc_halo2_globals, iso_path};

/// Guardian converted, with the lighting tag's buffers, meshes and
/// compression bounds read again apart from the conversion.
struct Source {
    c: Converted,
    buffers: Buffers,
    meshes: Vec<MeshDef>,
    compression: Vec<Compression>,
}

fn guardian() -> Option<Source> {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return None;
    };
    let mut set =
        h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    let c = structure::convert(&mut set, 0, "halo3\\").unwrap();
    let light_id = set.main.singleton(h3_map::FourCc::new("sLdT").unwrap()).unwrap();
    let light = set.main.read_typed(light_id).unwrap();
    let lit = &light.root.block("lightmap_bsp_s").unwrap()[0];
    let zone = set.main.zone().unwrap();
    let play = set.main.play().unwrap();
    let index = (lit.int("zone_asset_datum").unwrap() as u32 & 0xffff) as usize;
    let geo = set.read_resource(&zone, &play, index).unwrap();
    let buffers = geometry::read_buffers(&geo).unwrap();
    let meshes = lit.block("meshes").unwrap().iter().map(|m| MeshDef::from_tag(m).unwrap()).collect();
    let compression =
        lit.block("compression_info").unwrap().iter().map(|k| Compression::from_tag(k).unwrap()).collect();
    Some(Source { c, buffers, meshes, compression })
}

impl Source {
    /// Definition `d`'s render mesh, in definition space.
    fn definition_mesh(&self, d: usize) -> Option<geometry::Mesh> {
        let def = &self.c.definitions[d];
        if def.mesh < 0 {
            return None;
        }
        let k = &self.compression[def.compression as usize];
        Some(geometry::decode_mesh(&self.buffers, &self.meshes[def.mesh as usize], Some(k), None).unwrap())
    }
}

/// Guardian's rigid buffers store their positions unsigned: the bounds'
/// ends, 0 and 0xffff, are thousands of the values (5,738 and 2,716 of
/// 171,078), while a signed encoding's ends, 0x8001 and 0x7fff, are 5 and
/// 581.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_rigid_positions_are_unsigned() {
    let Some(s) = guardian() else { return };
    let mut count = std::collections::HashMap::<u16, usize>::new();
    let mut total = 0;
    for b in s.buffers.vertex.iter().filter(|b| b.declaration == geometry::DECL_RIGID) {
        for row in b.data.chunks_exact(usize::from(b.stride)) {
            for a in 0..3 {
                *count.entry(u16::from_be_bytes([row[2 * a], row[2 * a + 1]])).or_default() += 1;
                total += 1;
            }
        }
    }
    let n = |v: u16| count.get(&v).copied().unwrap_or(0);
    eprintln!("{total} values: 0x0000 {}, 0xffff {}, 0x7fff {}, 0x8001 {}", n(0), n(0xffff), n(0x7fff), n(0x8001));
    assert!(n(0) > 1000 && n(0xffff) > 1000);
    assert!(n(0x8001) < 100 && n(0x7fff) < n(0xffff) / 2);
}

/// Every instance definition's render vertices lie on its own collision
/// surfaces (sampled, 40 per definition). Read signed, a rigid value past
/// 0x7fff lands on the far side of the bounds: Guardian's definitions then
/// sit 0.87 units off their collision on average, and 2.4 at the 90th
/// percentile; read unsigned, 0.002 and 0.001.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_instance_meshes_lie_on_their_collision() {
    let Some(s) = guardian() else { return };
    // The scaled copies of collidable placements come last and are not
    // in their mesh's space.
    let sources = s.c.definitions.len() - s.c.scaled_definitions;
    let mut means = Vec::new();
    for d in 0..sources {
        let def = &s.c.definitions[d];
        let Some(m) = s.definition_mesh(d) else { continue };
        if m.vertices.is_empty() || def.collision.surfaces.is_empty() {
            continue;
        }
        let coll = collision_triangles(&def.collision);
        let step = (m.vertices.len() / 40).max(1);
        let sample: Vec<f32> = m
            .vertices
            .iter()
            .step_by(step)
            .map(|v| coll.iter().map(|t| point_triangle(v.position, t)).fold(f32::MAX, f32::min))
            .collect();
        means.push((d, sample.iter().sum::<f32>() / sample.len() as f32));
    }
    means.sort_by(|a, b| b.1.total_cmp(&a.1));
    eprintln!("{} definitions; worst {:?}", means.len(), &means[..means.len().min(8)]);
    assert!(means.len() > 150, "{} definitions with a mesh and collision", means.len());
    let overall = means.iter().map(|m| m.1).sum::<f32>() / means.len() as f32;
    assert!(overall < 0.01, "render vertices sit {overall} off their collision on average");
    let off: Vec<_> = means.iter().filter(|m| m.1 > 0.25).collect();
    assert!(off.is_empty(), "definitions whose render mesh is off its collision: {off:?}");
}

/// Definition 169 (mesh 169, a three-armed ring 1 unit across): its parts
/// draw a third of their index counts, 1,340 triangles, and its render
/// mesh's bounds are its collision's.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_definition_169_matches_its_collision() {
    let Some(s) = guardian() else { return };
    let def = &s.c.definitions[169];
    assert_eq!((def.mesh, def.compression), (169, 169));
    let m = s.definition_mesh(169).unwrap();
    let tag = &s.meshes[169];
    assert_eq!(m.parts.len(), tag.parts.len());
    for (p, t) in m.parts.iter().zip(&tag.parts) {
        assert_eq!(p.triangles.len() * 3, t.index_count as usize);
    }
    assert_eq!(m.triangle_count(), 1340);
    let render = h1_convert::structure::bounds(m.vertices.iter().map(|v| v.position));
    let coll = h1_convert::structure::bounds(def.collision.vertices.iter().map(|v| v.point));
    for i in 0..6 {
        assert!((render[i] - coll[i]).abs() < 0.002, "render {render:?} against collision {coll:?}");
    }
    let tris = collision_triangles(&def.collision);
    let mean = m
        .vertices
        .iter()
        .map(|v| tris.iter().map(|t| point_triangle(v.position, t)).fold(f32::MAX, f32::min))
        .sum::<f32>()
        / m.vertices.len() as f32;
    assert!(mean < 0.001, "mean distance from the collision {mean}");
}

/// Every mesh's parts (the clusters' and the definitions') decode to a third
/// of their index counts: Guardian's index buffers are lists.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_every_part_draws_a_third_of_its_indices() {
    let Some(s) = guardian() else { return };
    let mut parts = 0;
    for (i, mesh) in s.meshes.iter().enumerate() {
        let k = s.c.definitions.iter().find(|d| d.mesh as usize == i).map(|d| &s.compression[d.compression as usize]);
        let Ok(m) = geometry::decode_mesh(&s.buffers, mesh, k, None) else { continue };
        if m.vertices.is_empty() {
            continue;
        }
        assert_eq!(mesh.primitive, geometry::TRIANGLE_LIST, "mesh {i}");
        for (p, t) in m.parts.iter().zip(&mesh.parts) {
            assert_eq!(p.triangles.len() * 3, t.index_count as usize, "mesh {i}");
            parts += 1;
        }
    }
    // Guardian's decoded meshes hold 596 parts (measured on the retail disc).
    assert_eq!(parts, 596);
}

/// Each written cluster section, read back through the game's section
/// reader, draws the converted section's triangles in order, every part a
/// triangle list.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_written_sections_read_back_as_converted() {
    let Some(s) = guardian() else { return };
    let w = s.c.written(&disc_halo2_globals()).unwrap();
    let mut total = 0;
    for i in 0..s.c.sections.len() {
        let read = cluster_section(&w, i).unwrap();
        assert!(read.iter().all(|p| p.flags & tags::geometry::PART_FLAG_TRIANGLE_LIST != 0));
        let got: Vec<_> = read.iter().flat_map(|p| p.triangles.iter().copied()).collect();
        // Every section of the cluster, in order: one on a retail level,
        // joined into its wide section on a wide one.
        let want: Vec<_> = s
            .c
            .cluster_sections(i)
            .into_iter()
            .flat_map(|section| {
                section
                    .indices
                    .chunks_exact(3)
                    .filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2])
                    .map(|t| [0, 1, 2].map(|k| section.vertices[usize::from(t[k])].position))
            })
            .collect();
        assert_eq!(got.len(), want.len(), "cluster {i}");
        assert!(got == want, "cluster {i}: the read-back triangles differ");
        total += got.len();
    }
    assert!(total > 100_000, "{total} triangles");
}
