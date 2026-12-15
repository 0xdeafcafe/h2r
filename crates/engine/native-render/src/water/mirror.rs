//! Screen coverage of the dedicated water shader's filtered mirror reads.
//! A sloped reach of river can sample the lake at its end. The flat
//! triangles used to choose a mirror alone cannot bound those reads.

use frame_scene::RenderCamera;
use gfx::ScissorRect;
use level_packs::water_pack::{Look, Pack, param};
use shaders::psh::ssr::{LAKE_DISTORTION, View};

use crate::frame_graph::{GUEST, guest_rect, reflections};
use crate::world::Aabb;

/// Bound the three displacements of `water.wgsl::vs_main` along unit
/// vectors. Both arrays are UNORM and shape only attenuates a wave.
fn reach(look: &Look, amplitude: f32) -> f32 {
    let p = &look.params;
    let t = param::DISPLACEMENT_XFORM;
    let area = (p[t] * p[t + 1]).abs();
    let ripple = super::ripple::DISPLACEMENT;
    if look.paired_normals() || area == 0.0 {
        return ripple;
    }
    let r = param::DISPLACEMENT_RANGE;
    let c = param::CHOPPINESS;
    let forward = p[r + 1].abs() * p[c].abs().max(p[c + 1].abs());
    let across = p[r].abs() * p[c + 2].abs();
    let waves = p[param::WAVE_HEIGHT].abs() + p[param::WAVE_HEIGHT_AUX].abs();
    ripple + (forward + across + p[r + 2].abs()) * 0.5 * waves * amplitude / area.sqrt()
}

/// Group neighbouring triangles once at load. Tessellation interpolates
/// the source positions and amplitudes, so the same boxes cover every LOD.
pub(super) fn bounds(pack: &Pack) -> Vec<Aabb> {
    let mut result = Vec::new();
    for surface in &pack.surfaces {
        let look = &pack.looks[usize::from(surface.look)];
        if look.options.cube_reflection {
            continue;
        }
        for triangles in surface.triangles.chunks(16) {
            let mut b = Aabb::EMPTY;
            let mut amplitude = 0.0_f32;
            for &index in triangles.iter().flatten() {
                let v = &surface.vertices[index as usize];
                b.add(v.position);
                amplitude = amplitude.max(v.water[0].abs());
            }
            let radius = reach(look, amplitude);
            b.min = b.min.map(|x| x - radius);
            b.max = b.max.map(|x| x + radius);
            result.push(b);
        }
    }
    result
}

/// The extrema of a homogeneous clip row over a world box.
fn span(vp: &frame_scene::Mat4, b: &Aabb, row: usize) -> [f32; 2] {
    let mut lo = vp[3][row];
    let mut hi = lo;
    for k in 0..3 {
        let a = vp[k][row] * b.min[k];
        let z = vp[k][row] * b.max[k];
        lo += a.min(z);
        hi += a.max(z);
    }
    [lo, hi]
}

/// In NDC the lookup is x + gain * (reflected.x - flat.x). The reflected
/// component lies in [-1,1]. The flat ray is a reflection of the normalized
/// view ray (u,v,1), so its derivative in x is bounded by tangent.x.
/// For ordinary lenses the lookup's envelope therefore grows monotonically
/// in x. Bound the flat component at the outer edge, allowing every angle
/// on the other axis. Wide lenses use the full two-unit difference.
fn outer(view: &View, axis: usize, sign: f32, edge: f32) -> f32 {
    // xps_ssr_water_mirror scales by 0.5 to 0.85 of the viewport.
    let gain = 2.0 * 0.85 * LAKE_DISTORTION;
    if gain * view.tangent[axis].abs() >= 1.0 {
        return edge + sign * gain * 2.0;
    }
    let n = view.basis.map(|row| row[2]);
    let other = 1 - axis;
    let u = (edge + view.centre[axis]) * view.tangent[axis];
    let v = (1.0 + view.centre[other].abs()) * view.tangent[other].abs();
    // Lower bound on sign * flat[axis] before and after normalization.
    let num = sign * (u - 2.0 * n[axis] * (u * n[axis] + n[2])) - 2.0 * (n[axis] * n[other]).abs() * v;
    let length = (1.0 + u * u + if num < 0.0 { 0.0 } else { v * v }).sqrt();
    edge + sign * gain * (1.0 - (num / length).clamp(-1.0, 1.0))
}

pub(super) fn scissor(bounds: &[Aabb], camera: &RenderCamera, height: f32, size: (u32, u32)) -> Option<ScissorRect> {
    if guest_rect(camera)? != (0, 0, GUEST.0, GUEST.1) {
        return None;
    }
    let vp = camera.view_projection();
    let view = reflections::view_of(camera, [0.0; 4], reflections::march());
    let mut lo = [1.0_f32; 2];
    let mut hi = [-1.0_f32; 2];
    // The half-pixel centre, grid snapping and sample shift move each
    // coordinate by less than a guest pixel. Also allow for the choice
    // between mirrors by reconstructed z: the winning plane can be up
    // to twice that height error farther from the fragment.
    let margin = [2.0 / GUEST.0 as f32, 2.0 / GUEST.1 as f32];
    let dz = (view.tangent[0] * view.basis[0][2]).abs() * margin[0] + (view.tangent[1] * view.basis[1][2]).abs() * margin[1];
    for b in bounds {
        let [near, far] = span(&vp, b, 3);
        let reach = super::MIRROR_REACH + 2.0 * dz * far + 0.01;
        if far <= 0.0 || b.max[2] < height - reach || b.min[2] > height + reach {
            continue;
        }
        let near = near.max(camera.near * 0.5);
        let mut min = [0.0_f32; 2];
        let mut max = [0.0_f32; 2];
        for k in 0..2 {
            let [a, z] = span(&vp, b, k);
            min[k] = (a / if a < 0.0 { near } else { far } - margin[k]).max(-1.0);
            max[k] = (z / if z > 0.0 { near } else { far } + margin[k]).min(1.0);
        }
        if min[0] <= max[0] && min[1] <= max[1] {
            for k in 0..2 {
                lo[k] = lo[k].min(min[k]);
                hi[k] = hi[k].max(max[k]);
            }
        }
    }
    if lo[0] > hi[0] {
        // The rectangle used to rank planes can cover dry terrain
        // between bodies of water. No displaced patch samples this slot.
        return Some(ScissorRect::default());
    }
    // The farthest rotated-grid tap is 1.5 texels from the displaced
    // centre on either axis. Include both bilinear neighbours and round out.
    let pixel = |x: f32, n: u32| (x + 1.0) * 0.5 * n as f32;
    let rect = ScissorRect::from_edges(
        (pixel(outer(&view, 0, -1.0, lo[0]), size.0) - 3.0).floor() as i64,
        (pixel(-outer(&view, 1, 1.0, hi[1]), size.1) - 3.0).floor() as i64,
        (pixel(outer(&view, 0, 1.0, hi[0]), size.0) + 3.0).ceil() as i64,
        (pixel(-outer(&view, 1, -1.0, lo[1]), size.1) + 3.0).ceil() as i64,
    );
    let rect = rect.intersect(ScissorRect::full(size.0, size.1));
    (!rect.is_empty() && !rect.covers(size.0, size.1)).then_some(rect)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [0.0, 0.0, 2.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 1000.0,
        }
    }

    #[test]
    fn lake_reads_only_a_band_even_with_a_river_and_a_second_lake() {
        let lake = Aabb {
            min: [15.0, -4.0, -0.1],
            max: [20.0, 4.0, 0.1],
        };
        let river = Aabb {
            min: [5.0, -1.0, 0.3],
            max: [10.0, 1.0, 0.6],
        };
        let other = Aabb {
            min: [1.0, -20.0, -5.0],
            max: [20.0, 20.0, -4.9],
        };
        let mut cam = camera();
        let rect = |boxes: &[Aabb], cam: &RenderCamera| scissor(boxes, cam, 0.0, (640, 360));
        let alone = rect(&[lake], &cam).unwrap();
        assert!(rect(&[other], &cam).unwrap().is_empty());
        let behind = Aabb {
            min: [-20.0, -4.0, -0.1],
            max: [-15.0, 4.0, 0.1],
        };
        assert!(rect(&[behind], &cam).unwrap().is_empty());
        assert_eq!(rect(&[lake, other], &cam), Some(alone));
        assert!(alone.width * alone.height < 640 * 360 / 2, "{alone:?}");
        let both = rect(&[lake, river], &cam).unwrap();
        assert!(both.y + both.height > alone.y + alone.height);
        assert_eq!(alone.intersect(both), alone);
        cam.viewport = [0, 0, 240, 640];
        assert_eq!(rect(&[lake], &cam), None);
    }

    #[test]
    fn distorted_reads_and_bilinear_taps_stay_within_the_scissor() {
        let b = Aabb {
            min: [10.0, -1.0, -0.2],
            max: [18.0, 2.0, 0.2],
        };
        for (roll, projection) in [(0.0, None), (0.3, Some([1.3, 1.7, 0.15, -0.2]))] {
            let cam = RenderCamera {
                up: [0.0, roll, 1.0],
                projection_xy: projection,
                ..camera()
            };
            let view = reflections::view_of(&cam, [0.0; 4], reflections::march());
            let vp = cam.view_projection();
            let rect = scissor(&[b], &cam, 0.0, (641, 365)).unwrap();
            for x in [10.0, 14.0, 18.0] {
                for y in [-1.0, 0.0, 2.0] {
                    for z in [-0.2, 0.0, 0.2] {
                        let clip = frame_scene::transform(&vp, [x, y, z, 1.0]);
                        let p = [clip[0] / clip[3], clip[1] / clip[3]];
                        let ray = [
                            (p[0] + view.centre[0]) * view.tangent[0],
                            (p[1] + view.centre[1]) * view.tangent[1],
                            1.0,
                        ];
                        let length = ray.iter().map(|v| v * v).sum::<f32>().sqrt();
                        let up = view.basis.map(|v| v[2]);
                        let dot: f32 = (0..3).map(|i| ray[i] * up[i]).sum();
                        for (i, n, start, len) in [(0, 641.0, rect.x, rect.width), (1, 365.0, rect.y, rect.height)] {
                            let flat = (ray[i] - 2.0 * dot * up[i]) / length;
                            for d in [-1.0, 1.0] {
                                for rough in [0.0, 1.0] {
                                    let gain = (0.5 + 0.35 * rough) * LAKE_DISTORTION;
                                    let centre = 0.5 + [1.0, -1.0][i] * (0.5 * p[i] + (d - flat) * gain);
                                    for offset in [-1.5, 1.5] {
                                        let tap = (n * centre + offset * rough).clamp(0.5, n - 0.5);
                                        assert!(tap >= start as f32 + 0.5 && tap <= (start + len) as f32 - 0.5);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
