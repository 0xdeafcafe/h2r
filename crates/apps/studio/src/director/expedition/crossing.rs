//! Solid edges and removable gates for the roads between Falls Road's places.
//! The terrain supplies the floor. Each section shares its end cross-section
//! with the next, including the roof on the island approach.

use super::layout::Connector;
use crate::director::site::{self, Instance, Part};

pub(super) fn center(exit: &Connector, x: f32) -> f32 {
    let t = ((x - exit.from[0]) / (exit.to[0] - exit.from[0])).clamp(0., 1.);
    let eased = t * t * (3. - 2. * t);
    let bend = match exit.kind.as_str() {
        "tunnel" => 6.,
        "descent" => -5.,
        _ => 0.,
    };
    // Both the offset and its slope vanish at each port.
    exit.from[1] + (exit.to[1] - exit.from[1]) * eased + bend * 4. * eased * (1. - eased)
}

fn section(
    prefix: &str,
    parts: Vec<Part>,
    origin: [f32; 3],
    slope: [f32; 2],
    material: &str,
) -> Result<Vec<Instance>, String> {
    let spec = site::Spec {
        parts,
        sink: 0.5,
        materials: site::Materials {
            wall: material.into(),
            floor: "starter/forerunner_trim".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut instances = site::build(&spec, prefix, None)?.instances;
    place_on_chord(&mut instances, origin, slope);
    Ok(instances)
}

/// Place a straight site on a chord of the road. The shear keeps both ends
/// in planes of constant x, so a bend leaves no wedge between wall panels.
/// Apply the inverse transpose to the collision normals and keep them unit.
pub(in crate::director) fn place_on_chord(
    instances: &mut [Instance],
    origin: [f32; 3],
    slope: [f32; 2],
) {
    let [x, y, z] = origin;
    let [dy, dz] = slope;
    for hull in instances.iter_mut().flat_map(|i| &mut i.hulls) {
        for p in hull.faces.iter_mut().flat_map(|f| &mut f.ring) {
            p[1] += y + dy * p[0];
            p[2] += z + dz * p[0];
            p[0] += x;
        }
        for plane in &mut hull.planes {
            let [a, b, c, d] = *plane;
            let a = a - dy * b - dz * c;
            let d = d + a * x + b * y + c * z;
            let len = a.hypot(b).hypot(c);
            *plane = [a, b, c, d].map(|v| v / len);
        }
    }
}

pub(super) fn build(
    index: usize,
    exit: &Connector,
) -> Result<(Vec<Instance>, Vec<Instance>), String> {
    let span = exit.to[0] - exit.from[0];
    if span <= 6. {
        return Err(format!("{}: no room for an approach gate", exit.id));
    }
    let grade = (exit.to[2] - exit.from[2]) / span;
    let ground = |x: f32| exit.from[2] + grade * (x - exit.from[0]);
    let tunnel = exit.kind == "tunnel";
    // The road shoulders blend back to the lower ground on the coast.
    let foundation = if tunnel { 4. } else { 10. };
    let mut permanent = Vec::new();
    let count = (span / 8.).ceil() as usize;
    let length = span / count as f32;
    for i in 0..count {
        let x = exit.from[0] + i as f32 * length;
        let y = center(exit, x);
        let mut parts = Vec::new();
        for side in [-8., 8.] {
            parts.push(Part::Wall {
                from: [0., side],
                to: [length, side],
                height: foundation + if tunnel { 8. } else { 1.25 },
                thick: 1.4,
            });
        }
        if tunnel {
            parts.push(Part::Slab {
                at: [length / 2., 0.],
                size: [length, 18.],
                z: foundation + 9.,
                thick: 1.,
            });
        }
        permanent.extend(section(
            &format!("falls.cross.{index}.{i}"),
            parts,
            [x, y, ground(x) - foundation],
            [(center(exit, x + length) - y) / length, grade],
            if tunnel {
                "starter/forerunner_wall"
            } else {
                "starter/human_concrete"
            },
        )?);
    }
    // Seal both rows of 32-wu cells, from below the low coastal shoulder
    // to above the canyon rim. Each band includes a half-unit of sink.
    let x = exit.from[0] + 6.;
    let mut gate = Vec::new();
    for (band, dz) in [-12., 0., 12.].into_iter().enumerate() {
        gate.extend(section(
            &format!("falls.gate.{index}.{band}"),
            vec![Part::Wall {
                from: [0., -32.],
                to: [0., 32.],
                height: 11.5,
                thick: 1.5,
            }],
            [x, 0., ground(x) + dz],
            [0., grade],
            "starter/human_metal",
        )?);
    }
    Ok((permanent, gate))
}

/// A missed canyon time closes alternating halves of the freight approach.
pub(super) fn chicane() -> Result<Vec<Instance>, String> {
    section(
        "falls.chicane",
        [(0., 8.), (12., -8.)]
            .map(|(x, y)| Part::Wall {
                from: [x, 0.],
                to: [x, y],
                height: 1.5,
                thick: 1.,
            })
            .into(),
        [270., 0., 7.],
        [0., 0.],
        "starter/human_trim",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn solid(instances: &[Instance], [x, y, z]: [f32; 3]) -> bool {
        instances.iter().flat_map(|i| &i.hulls).any(|h| {
            h.planes
                .iter()
                .all(|&[a, b, c, d]| a * x + b * y + c * z <= d + 0.0002)
        })
    }

    #[test]
    fn gates_seal_both_cells_then_leave_a_continuous_drive() {
        let mut ids = BTreeSet::new();
        for (index, place) in super::super::layout::load()
            .unwrap()
            .into_iter()
            .enumerate()
        {
            let Some(e) = place.exit else { continue };
            let (walls, gate) = build(index, &e).unwrap();
            for i in walls.iter().chain(&gate) {
                assert!(i.id.starts_with("falls.") && ids.insert(i.id.clone()));
                for hull in &i.hulls {
                    for &[a, b, c, d] in &hull.planes {
                        assert!((a.hypot(b).hypot(c) - 1.).abs() < 1e-5);
                        let mut nearest = f32::NEG_INFINITY;
                        for &[x, y, z] in hull.faces.iter().flat_map(|f| &f.ring) {
                            nearest = nearest.max(a * x + b * y + c * z - d);
                        }
                        assert!(nearest.abs() < 0.0002);
                    }
                }
            }
            assert_eq!(center(&e, e.from[0]), e.from[1]);
            assert_eq!(center(&e, e.to[0]), e.to[1]);
            for y in -32..=32 {
                for z in [-1., 8., 24.] {
                    assert!(solid(&gate, [e.from[0] + 6., y as f32, z]));
                }
            }
            let span = e.to[0] - e.from[0];
            for step in 0..=(span * 2.) as usize {
                let dx = step as f32 / 2.;
                let x = e.from[0] + dx;
                let y = center(&e, x);
                let z = e.from[2] + dx / span * (e.to[2] - e.from[2]);
                for dir in [-1., 1.] {
                    assert!(solid(&walls, [x, y + dir * 8., z + 0.5]));
                    assert!(!solid(&walls, [x, y + dir * 7., z + 0.5]));
                }
                assert!(!solid(&walls, [x, y, z + 7.9]));
                assert_eq!(solid(&walls, [x, y, z + 8.5]), e.kind == "tunnel");
            }
        }
    }

    #[test]
    fn chicane_leaves_the_two_steering_points_clear() {
        let barriers = chicane().unwrap();
        assert_eq!(barriers.len(), 2);
        for (x, y) in [(270., -2.), (282., 2.)] {
            for offset in [-1.5, 0., 1.5] {
                assert!(!solid(&barriers, [x, y + offset, 7.5]));
                assert!(solid(&barriers, [x, -y + offset, 7.5]));
            }
        }
    }
}
