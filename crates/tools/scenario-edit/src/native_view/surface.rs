//! What of a level wears a material, with where its corners lie on the
//! material's pictures (docs/apps/studio/design/picture.md, "Wrap").

use super::*;

/// The faces of one BSP that wear some of its materials, placed as the game
/// places them: an instanced piece is there once for each place it stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub normals: Vec<[f32; 3]>,
    /// Three corners, and the BSP's material they wear.
    pub triangles: Vec<([u32; 3], u16)>,
}

impl Surface {
    /// What of `world` wears one of `materials`, the see-through parts too.
    pub fn of(world: &World, materials: &[u16]) -> Self {
        let mut out = Self::default();
        let mut taken: HashMap<u32, u32> = HashMap::new();
        let solid = world.draws.iter().map(|d| (d.material, d.first_index, d.index_count));
        let clear = world.transparents.iter().map(|d| (d.material, d.first_index, d.index_count));
        for (material, first, count) in solid.chain(clear).filter(|(m, ..)| materials.contains(m)) {
            let range = first as usize..first as usize + count as usize;
            for corners in world.indices.get(range).unwrap_or_default().chunks_exact(3) {
                if corners.iter().any(|&i| i as usize >= world.vertices.len()) {
                    continue;
                }
                let corner = |i: u32| {
                    *taken.entry(i).or_insert_with(|| {
                        let v = &world.vertices[i as usize];
                        out.positions.push(v.position);
                        out.uvs.push(v.uv);
                        out.normals.push(v.normal);
                        out.positions.len() as u32 - 1
                    })
                };
                let at: Vec<u32> = corners.iter().copied().map(corner).collect();
                out.triangles.push(([at[0], at[1], at[2]], material));
            }
        }
        out
    }
}

/// What of BSP `index` of the scenario wears one of `materials`.
pub fn read<R: Read + Seek>(map: &mut Map<R>, files: &mut ResourceFiles, index: usize, materials: &[u16]) -> Result<Surface, String> {
    let loaded = load::load_world(map, &mut Files(files), index, None).map_err(|e| e.to_string())?;
    let surface = Surface::of(&loaded.world, materials);
    if surface.triangles.is_empty() {
        return Err("nothing drawn in the level wears it".to_owned());
    }
    Ok(surface)
}

/// Each BSP of the scenario with its materials' shaders, both in their
/// order. One whose materials do not read has none.
pub fn shaders<R: Read + Seek>(map: &mut Map<R>) -> Vec<(TagId, Vec<TagId>)> {
    let bsps = load::scenario_bsps(map).unwrap_or_default();
    let each = bsps.into_iter().map(|(bsp, _)| (bsp, load::bsp_shaders(map, bsp).unwrap_or_default()));
    each.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;
    use native_render::world::{PartInput, Placement, SectionInput, WorldBuilder};

    /// A square of `material` at height `z`.
    fn square(material: u16, transparent: bool, z: f32) -> SectionInput {
        SectionInput {
            positions: vec![[0.0, 0.0, z], [1.0, 0.0, z], [0.0, 1.0, z], [1.0, 1.0, z]],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            parts: vec![PartInput { material, transparent, triangles: vec![[0, 1, 2], [1, 3, 2]] }],
            ..Default::default()
        }
    }

    #[test]
    fn only_what_wears_it_is_taken_the_see_through_parts_too() {
        let mut b = WorldBuilder::new();
        for (n, input) in [square(0, false, 0.0), square(1, false, 1.0), square(2, true, 2.0)].iter().enumerate() {
            b.add_section(Owner::Cluster(n as u32), input, &Placement::IDENTITY, None);
        }
        let world = b.finish();
        let s = Surface::of(&world, &[0, 2]);
        assert_eq!(s.triangles.iter().map(|t| t.1).collect::<Vec<_>>(), [0, 0, 2, 2]);
        assert_eq!((s.positions.len(), s.uvs.len(), s.normals.len()), (8, 8, 8), "a shared corner is there once");
        assert!(s.positions.iter().all(|p| p[2] != 1.0));
        assert_eq!(Surface::of(&world, &[7]), Surface::default());
    }

    #[test]
    fn a_levels_floor_is_read_with_where_its_corners_lie() {
        let bytes = fixture::fixture_with_textured_bsp();
        let mut files = ResourceFiles::new();
        files.set_bytes(map::ResourceFile::Local, bytes.clone().into());
        let mut map = Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
        let bsps = shaders(&mut map);
        assert_eq!((bsps.len(), bsps[0].1.len()), (1, 1));
        let floor = read(&mut map, &mut files, 0, &[0]).unwrap();
        assert_eq!(floor.triangles.len(), 2);
        let far = floor.positions.iter().position(|p| *p == [fixture::TEX_FLOOR, fixture::TEX_FLOOR, 0.0]).unwrap();
        assert_eq!(floor.uvs[far], [1.0, 1.0]);
        assert!(read(&mut map, &mut files, 0, &[3]).is_err());
    }
}
