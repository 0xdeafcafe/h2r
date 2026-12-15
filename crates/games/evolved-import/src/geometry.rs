//! Plain geometry shared by the stand-in and the decoder.

use structure_import::{Material, Mesh, Picture, Scene, Triangle, Up};

use crate::{scenario, source::SourceScenario};

/// The BSPs of a level in scenario order. BSP 0 is the opening.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelGeometry {
    pub bsps: Vec<BspGeometry>,
}

/// A named structure BSP and the triangles it draws and collides with.
#[derive(Clone, Debug, PartialEq)]
pub struct BspGeometry {
    pub name: String,
    pub materials: Vec<MaterialGeometry>,
}

/// Triangles sharing a source material. Points use Halo 2 world units and
/// axes (+X forward, +Y left, +Z up). Winding is counterclockwise from the
/// front of a surface. No UE texture data is required.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialGeometry {
    pub name: String,
    pub triangles: Vec<[[f32; 3]; 3]>,
}

/// A floor with three walls, authored for the E10 import smoke check.
pub fn e10_stand_in() -> LevelGeometry {
    let [a, b, c, d] = [
        [-12.0, -8.0, 0.0],
        [12.0, -8.0, 0.0],
        [12.0, 8.0, 0.0],
        [-12.0, 8.0, 0.0],
    ];
    let up = |[x, y, _]: [f32; 3]| [x, y, 4.0];
    let floor = vec![[a, b, c], [a, c, d]];
    let mut walls = Vec::new();
    for [from, to] in [[a, b], [c, d], [d, a]] {
        walls.extend([[from, up(to), to], [from, up(from), up(to)]]);
    }
    LevelGeometry {
        bsps: vec![BspGeometry {
            name: "stand_in".into(),
            materials: vec![
                MaterialGeometry {
                    name: "floor".into(),
                    triangles: floor,
                },
                MaterialGeometry {
                    name: "walls".into(),
                    triangles: walls,
                },
            ],
        }],
    }
}

/// One diagnostic floor per BSP, in source coordinates. A BSP with starts
/// takes its first start's elevation so the opening start has a floor.
pub fn e10_scenario_preview(source: &SourceScenario) -> LevelGeometry {
    let starts = scenario::starts(source);
    let bsps = source
        .bsps
        .iter()
        .enumerate()
        .map(|(i, bsp)| {
            let [[x0, x1], [y0, y1], [bottom, _]] = bsp.bounds;
            let z = starts
                .iter()
                .find(|start| scenario::bsp_at(source, start.position) == Some(i))
                .map_or(bottom, |start| start.position[2] - 0.125);
            let [a, b, c, d] = [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]];
            BspGeometry {
                name: scenario::bsp_name(&bsp.structure).to_owned(),
                materials: vec![MaterialGeometry {
                    name: "preview floor".to_owned(),
                    triangles: vec![[a, b, c], [a, c, d]],
                }],
            }
        })
        .collect();
    LevelGeometry { bsps }
}

/// A safe leaf for source data in a store key or a mesh name. The ordinal
/// at the call site distinguishes source names that normalize the same way.
pub(super) fn slug(name: &str) -> String {
    name.chars()
        .take(40)
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

const SWATCHES: [[u8; 4]; 4] = [
    [157, 168, 174, 255],
    [95, 119, 124, 255],
    [166, 145, 112, 255],
    [142, 128, 147, 255],
];

impl BspGeometry {
    pub(super) fn scene(&self) -> Result<Scene, String> {
        if self.materials.len() > i16::MAX as usize {
            return Err(format!("{}: too many material soups", self.name));
        }
        let mut scene = Scene {
            up: Up::Z,
            metres: None,
            materials: Vec::new(),
            meshes: Vec::new(),
            notes: Vec::new(),
        };
        for (i, material) in self.materials.iter().enumerate() {
            if material.triangles.is_empty() {
                continue;
            }
            let name = format!("material_{i}_{}", slug(&material.name));
            let swatch = SWATCHES[i % SWATCHES.len()];
            let mut mesh = Mesh {
                name: name.clone(),
                positions: Vec::new(),
                normals: Vec::new(),
                uvs: Vec::new(),
                triangles: Vec::new(),
            };
            for triangle in &material.triangles {
                if !triangle.iter().flatten().all(|v| v.is_finite()) {
                    return Err(format!(
                        "{} / {}: non-finite vertex",
                        self.name, material.name
                    ));
                }
                let base = u32::try_from(mesh.positions.len())
                    .ok()
                    .filter(|&n| n <= u32::MAX - 2)
                    .ok_or_else(|| {
                        format!("{} / {}: too many vertices", self.name, material.name)
                    })?;
                mesh.positions.extend(triangle);
                mesh.triangles.push(Triangle {
                    vertices: [base, base + 1, base + 2],
                    material: Some(scene.materials.len() as u32),
                });
            }
            scene.materials.push(Material {
                name: name.clone(),
                colour: [1.0; 4],
                picture: Some(Picture {
                    name,
                    width: 4,
                    height: 4,
                    rgba: swatch.repeat(16),
                }),
                two_sided: false,
            });
            scene.meshes.push(mesh);
        }
        Ok(scene)
    }

    /// Temporary opening placement until the decoded scenario supplies a start.
    pub(super) fn spawn(&self) -> Result<[f32; 3], String> {
        let support = self
            .materials
            .iter()
            .flat_map(|m| &m.triangles)
            .filter_map(|&[a, b, c]| {
                let [ux, uy, uz] = std::array::from_fn(|i| b[i] - a[i]);
                let [vx, vy, vz] = std::array::from_fn(|i| c[i] - a[i]);
                let n = [uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx];
                let area = n[0].hypot(n[1]).hypot(n[2]);
                (area.is_finite() && area > 0.0 && n[2] >= 0.9 * area)
                    .then(|| (area, std::array::from_fn(|i| (a[i] + b[i] + c[i]) / 3.0)))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let (_, [x, y, z]) = support.ok_or_else(|| {
            format!(
                "{}: no upward-facing floor for the opening start",
                self.name
            )
        })?;
        Ok([x, y, z + 0.125])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stand_in_compiles_to_render_and_collision_with_an_opening_start() {
        let level = e10_stand_in();
        let bsp = &level.bsps[0];
        let scene = bsp.scene().unwrap();
        let options = structure_import::Options {
            scale: Some(1.0),
            ..Default::default()
        };
        let built = structure_import::build(&scene, &options, &|_| None).unwrap();

        assert_eq!(built.report.drawn_triangles, 8);
        assert!(built.report.collision_surfaces >= 4);
        assert_eq!(built.brushed.materials.len(), 2);
        let [x, y, z] = bsp.spawn().unwrap();
        assert!(x.abs() < 12.0 && y.abs() < 8.0 && z == 0.125);
    }
}
