//! CE rank pieces use the original permutation slots and pole skinning.
use super::{h1, invalid};
use std::io::Result;

pub(super) fn apply(model: &mut h1::Model) -> Result<()> {
    for region in &mut model.regions {
        if region.name == "helmet" {
            let compact = region
                .permutations
                .iter()
                .find(|p| p.name == "default")
                .map(|p| p.lods);
            if let Some(guard) = region
                .permutations
                .iter_mut()
                .find(|p| p.name == "honor_on")
            {
                guard.lods = compact.ok_or_else(|| invalid("missing compact guard helmet"))?;
            }
        }
    }
    let Some(flag) = model
        .regions
        .iter()
        .find(|r| r.name == "flag")
        .and_then(|r| r.permutations.iter().find(|p| p.name == "captain"))
    else {
        return Ok(());
    };
    let shader = i16::try_from(model.shaders.len()).map_err(|_| invalid("too many materials"))?;
    model.shaders.push(h1::ShaderRef {
        group: h1_map::Group::new(b"soso"),
        tag: h1_map::TagId::NONE,
        permutation: 0,
    });
    // A single pole section can serve all five distances.
    for (i, &id) in flag.lods.iter().enumerate() {
        if id == -1 || flag.lods[..i].contains(&id) {
            continue;
        }
        let geo = model
            .geometries
            .get_mut(id as usize)
            .ok_or_else(|| invalid("invalid flag section"))?;
        let tip = geo
            .parts
            .iter()
            .flat_map(|p| &p.vertices)
            .max_by(|a, b| a.position[2].total_cmp(&b.position[2]))
            .ok_or_else(|| invalid("empty Captain pole"))?;
        geo.parts.push(pennant(tip, shader));
    }
    Ok(())
}

// Two folded panels with a tapered fly. Separate back faces keep the
// fabric visible with an ordinary opaque CE shader from either side.
fn pennant(tip: &h1::Vertex, shader: i16) -> h1::Part {
    let [x, y, z] = tip.position;
    let folds = [
        (0., 0., 0., 0.089),
        (-0.037, 0.072, 0.008, 0.080),
        (-0.098, 0.116, 0.025, 0.041),
    ];
    let mut vertices = Vec::new();
    let mut faces = Vec::new();
    let mut centroid = [0.; 3];
    for (i, pair) in folds.windows(2).enumerate() {
        let dx: f32 = pair[1].0 - pair[0].0;
        let dy: f32 = pair[1].1 - pair[0].1;
        let d = dx.hypot(dy);
        for side in [1., -1.] {
            let start = vertices.len() as u16;
            for (j, &(a, b, c, h)) in pair.iter().enumerate() {
                for v in [0., 1.] {
                    let drop = c + h * v;
                    let position = [
                        x + a - 0.23 * drop,
                        y + b + 0.006 - 0.1 * drop,
                        z - 0.006 - drop,
                    ];
                    for k in 0..3 {
                        centroid[k] += position[k] / 16.;
                    }
                    vertices.push(h1::Vertex {
                        position,
                        normal: [-side * dy / d, side * dx / d, 0.],
                        tangent: [dx / d, dy / d, 0.],
                        binormal: [0., 0., -1.],
                        texcoord: [(i + j) as f32 / 2., v],
                        nodes: tip.nodes,
                        weights: tip.weights,
                    });
                }
            }
            let [a, b, c, d] = [start, start + 1, start + 2, start + 3];
            if side > 0. {
                faces.extend([[a, c, b], [c, d, b]])
            } else {
                faces.extend([[a, b, c], [c, b, d]])
            }
        }
    }
    h1::Part {
        flags: 0,
        shader,
        centroid_nodes: tip.nodes,
        centroid_weights: tip.weights,
        centroid,
        vertices,
        strip: h1::triangles_strip(&faces),
    }
}
