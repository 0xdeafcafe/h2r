//! The object shadow's caster mesh of retail bipeds on the disc (`H2_DISC`;
//! run with `cargo xtask test -p native-render --disc -E
//! 'test(caster_skin_disc)'`). On `05a_deltaapproach` the game reported the
//! Master Chief's caster with 762 triangles and an Elite's with 1037 beyond
//! 1.5 radii of its sphere (`sun_casters::report_skin`). Each definition's
//! caster model is built as the game builds it (`model_load::load_object_model`,
//! the default variant at the highest detail level) and skinned in its rest
//! pose a long way from the world origin, where a body in a level stands:
//! every vertex lands at its rest position moved there, so no triangle is
//! left out of the mesh as far.
#![cfg(feature = "gpu")]

use std::io::{BufReader, Cursor};

use native_render::bodies::inverse;
use native_render::model::{Model, NodeMatrix};
use native_render::model_load::load_object_model;
use native_render::sun_casters::{FAR_RADII, skin_within};

/// The map's own bytes and the two shared maps its raw pointers name.
struct Disc {
    local: Vec<u8>,
    shared: Vec<u8>,
    sp_shared: Vec<u8>,
}

impl tags::geometry::RawSource for Disc {
    fn read_raw(&mut self, p: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        let bytes = match p.file {
            map::ResourceFile::Local => &self.local,
            map::ResourceFile::Shared => &self.shared,
            map::ResourceFile::SinglePlayerShared => &self.sp_shared,
            map::ResourceFile::MainMenu => return Err(tags::Error::Invalid("mainmenu")),
        };
        let at = p.offset as usize;
        bytes
            .get(at..at + size as usize)
            .map(<[u8]>::to_vec)
            .ok_or(tags::Error::Invalid("raw range"))
    }
}

fn disc(stem: &str) -> Disc {
    let path = std::env::var_os("H2_DISC").expect("set H2_DISC");
    let mut iso = xiso::Xiso::open(BufReader::new(std::fs::File::open(path).unwrap())).unwrap();
    let entries = iso.entries().unwrap();
    let mut get = |name: &str| {
        let e = entries
            .iter()
            .find(|e| !e.is_dir && e.path.rsplit(['/', '\\']).next() == Some(&format!("{name}.map")[..]))
            .unwrap_or_else(|| panic!("{name}.map on the disc"));
        iso.read(e).unwrap()
    };
    Disc { local: get(stem), shared: get("shared"), sp_shared: get("single_player_shared") }
}

/// Where the rest pose stands: as far from the origin as a body in a
/// campaign level can be.
const AT: [f32; 3] = [60.0, -45.0, 20.0];

/// The model's nodes in its rest frames, moved to [`AT`].
fn rest_nodes(model: &Model) -> Vec<NodeMatrix> {
    let at = NodeMatrix { position: AT, ..NodeMatrix::IDENTITY };
    model
        .inverse_binds
        .iter()
        .map(|bind| at.compose(&inverse(bind).expect("an inverse rest frame inverts")))
        .collect()
}

#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn caster_skin_disc_bipeds_in_their_rest_pose_keep_every_triangle() {
    let mut raw = disc("05a_deltaapproach");
    let mut m = map::Map::from_reader(Cursor::new(raw.local.clone())).unwrap();
    let ctx = tags::object::Context::read(&mut m).unwrap();
    for name in ["objects\\characters\\masterchief\\masterchief", "objects\\characters\\elite\\elite"] {
        let id = m
            .tags()
            .iter()
            .find(|t| t.group.0 == *b"bipd" && t.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("the biped {name} on 05a"))
            .id;
        let loaded = load_object_model(&mut m, &ctx, &mut raw, id).unwrap_or_else(|e| panic!("{name}: {e}"));
        let model = &loaded.model;
        let nodes = rest_nodes(model);
        // The sphere of the rest-space box, moved with the body.
        let bounds = model.bounds.expect("the model has vertices");
        let centre: [f32; 3] = std::array::from_fn(|k| 0.5 * (bounds.min[k] + bounds.max[k]) + AT[k]);
        let radius = (0..3).map(|k| (0.5 * (bounds.max[k] - bounds.min[k])).powi(2)).sum::<f32>().sqrt();
        let skinned = skin_within(model, &nodes, Some((centre, radius)));
        let triangles = model.draws.iter().map(|d| d.index_count / 3).sum::<u32>();
        // Every vertex of a drawn triangle lands at its rest position moved.
        let mut worst = 0f32;
        for d in &model.draws {
            for &i in &model.indices[d.first_index as usize..(d.first_index + d.index_count) as usize] {
                let v = &model.vertices[i as usize];
                let p = model.skin(v, &nodes);
                let want: [f32; 3] = std::array::from_fn(|k| v.position[k] + AT[k]);
                worst = worst.max((0..3).map(|k| (p[k] - want[k]).powi(2)).sum::<f32>().sqrt());
            }
        }
        eprintln!(
            "{name}: {triangles} triangles, {} far (beyond {FAR_RADII} of radius {radius}), {} unplaced; worst vertex {worst} from its rest position",
            skinned.far, skinned.unplaced
        );
        assert_eq!(skinned.far, 0, "{name}: triangles beyond {FAR_RADII} radii in the rest pose");
        assert_eq!(skinned.unplaced, 0, "{name}");
        assert_eq!(skinned.mesh.indices.len() as u32, 3 * triangles, "{name}: every triangle in the mesh");
        assert!(worst < 1e-3 * radius.max(1.0), "{name}: a vertex lands {worst} from its rest position");
    }
}
