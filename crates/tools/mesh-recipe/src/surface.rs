//! Weld within each solid, keeping moving parts separate even when they
//! touch. Unwrap all parts together so they share a single texture density.
use crate::{Face, Mesh, Part, Triangle, Vertex};
use mesh_edit::{
    MeshOp, Poly, SelectMode, VertId,
    math::{Vec3, cross, dot, length, normalize, sub},
};
use std::collections::{BTreeMap, HashMap};

#[derive(Default)]
pub(super) struct Builder {
    pub parts: Vec<asset_flow::Part>,
    mesh: mesh_edit::Mesh,
    faces: Vec<(usize, String)>,
    by_angle: BTreeMap<u32, Vec<u32>>,
}

impl Builder {
    pub fn add(&mut self, part: usize, angle: f32, faces: Vec<Face>) -> Result<(), String> {
        let mut ids = HashMap::new();
        let mut edges = HashMap::new();
        for f in faces {
            let verts = f.points.map(|p| {
                let key = p.map(|x| if x == 0. { 0 } else { x.to_bits() });
                *ids.entry(key)
                    .or_insert_with(|| self.mesh.add_vert(p, None))
            });
            for i in 0..3 {
                let [a, b] = [verts[i], verts[(i + 1) % 3]];
                if edges.insert((a, b), ()).is_some() {
                    return Err("two faces run the same way along an edge. Check for an inside out or overlapping face".into());
                }
            }
            let id = self
                .mesh
                .add_face(&Poly::new(verts.to_vec()))
                .map_err(|e| e.to_string())?;
            self.by_angle.entry(angle.to_bits()).or_default().push(id.0);
            self.faces.push((part, f.material));
        }
        if edges
            .keys()
            .any(|&(a, b): &(VertId, VertId)| !edges.contains_key(&(b, a)))
        {
            return Err("an edge has a hole. Check the outline and cuts".into());
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<Mesh, (usize, String)> {
        let mut apply = |op| {
            self.mesh
                .apply(&op)
                .map(drop)
                .map_err(|e| (0, e.to_string()))
        };
        apply(MeshOp::Mode {
            mode: SelectMode::Face,
        })?;
        for (angle, ids) in self.by_angle {
            apply(MeshOp::Select {
                ids,
                how: Default::default(),
            })?;
            apply(MeshOp::SmoothNormals {
                angle: f32::from_bits(angle),
            })?;
        }
        apply(MeshOp::SelectAll)?;
        apply(MeshOp::UvUnwrap {
            angle: 55.,
            margin: 0.003,
        })?;
        let out = self.mesh.export();
        let mut parts: Vec<_> = self
            .parts
            .into_iter()
            .map(|info| Part {
                info,
                triangles: vec![],
            })
            .collect();
        for ((part, material), tri) in self.faces.into_iter().zip(out.triangles) {
            let vertices = tri.map(|i| {
                let c = out.corners[i as usize];
                let [x, y, z] = c.tangent;
                let sign = if dot(cross(c.normal, c.tangent), c.binormal) < 0. {
                    -1.
                } else {
                    1.
                };
                Vertex {
                    position: out.positions[i as usize],
                    normal: c.normal,
                    tangent: [x, y, z, sign],
                    uv: c.uv,
                }
            });
            for v in vertices {
                let [x, y, z, _] = v.tangent;
                if !v.uv.iter().all(|u| (0.0..=1.0).contains(u))
                    || !(0.999..=1.001).contains(&length(v.normal))
                    || !(0.999..=1.001).contains(&length([x, y, z]))
                {
                    return Err((part,"a face has no usable normal or texture direction. Widen thin faces or lower the smooth angle".into()));
                }
            }
            parts[part].triangles.push(Triangle { vertices, material });
        }
        connected(&parts)?;
        Ok(Mesh { parts })
    }
}

// A bounding box only rules out contact. A part can float in a hole
// entirely inside the bounds of another one.
#[derive(Clone, Copy)]
struct Bounds {
    low: Vec3,
    high: Vec3,
}

impl Bounds {
    fn of(points: impl Iterator<Item = Vec3>) -> Self {
        let mut b = Self {
            low: [f32::INFINITY; 3],
            high: [f32::NEG_INFINITY; 3],
        };
        for p in points {
            for k in 0..3 {
                b.low[k] = b.low[k].min(p[k]);
                b.high[k] = b.high[k].max(p[k]);
            }
        }
        b
    }
    fn meets(self, b: Self, epsilon: f32) -> bool {
        (0..3).all(|k| self.low[k] <= b.high[k] + epsilon && b.low[k] <= self.high[k] + epsilon)
    }
}

type Tri = [Vec3; 3];
fn edges(t: Tri) -> Tri {
    [sub(t[1], t[0]), sub(t[2], t[1]), sub(t[0], t[2])]
}

// Separating axes of two triangles, including the coplanar case.
fn touches(a: Tri, b: Tri, epsilon: f32) -> bool {
    let (u, v) = (edges(a), edges(b));
    let n = cross(u[0], u[1]);
    let m = cross(v[0], v[1]);
    let separated = |axis: Vec3| {
        let axis = normalize(axis);
        let interval = |t: Tri| {
            let p = t.map(|x| dot(x, axis));
            (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]))
        };
        let ((lo, hi), (x, y)) = (interval(a), interval(b));
        lo > y + epsilon || x > hi + epsilon
    };
    !(separated(n)
        || separated(m)
        || u.iter()
            .any(|&e| separated(cross(n, e)) || v.iter().any(|&f| separated(cross(e, f))))
        || v.iter().any(|&e| separated(cross(m, e))))
}

fn connected(parts: &[Part]) -> Result<(), (usize, String)> {
    if parts.len() == 1 {
        return Ok(());
    }
    let triangles: Vec<Vec<_>> = parts
        .iter()
        .map(|part| {
            part.triangles
                .iter()
                .map(|f| {
                    let p = f.vertices.map(|v| v.position);
                    (Bounds::of(p.into_iter()), p)
                })
                .collect()
        })
        .collect();
    let bounds: Vec<_> = triangles
        .iter()
        .map(|ts| Bounds::of(ts.iter().flat_map(|(_, p)| *p)))
        .collect();
    let root = parts
        .iter()
        .position(|p| p.info.role == asset_flow::Role::Body)
        .unwrap_or(0);
    let epsilon = length(sub(bounds[root].high, bounds[root].low)) * 0.001;
    let mut found = vec![false; parts.len()];
    found[root] = true;
    let mut todo = vec![root];
    while let Some(i) = todo.pop() {
        for j in 0..parts.len() {
            if found[j] || !bounds[i].meets(bounds[j], epsilon) {
                continue;
            }
            if triangles[i].iter().any(|&(a, p)| {
                a.meets(bounds[j], epsilon)
                    && triangles[j]
                        .iter()
                        .any(|&(b, q)| a.meets(b, epsilon) && touches(p, q, epsilon))
            }) {
                found[j] = true;
                todo.push(j);
            }
        }
    }
    if let Some(i) = found.iter().position(|&x| !x) {
        return Err((
            i,
            "floating part. Join it to the body or to a part touching the body".into(),
        ));
    }
    Ok(())
}
