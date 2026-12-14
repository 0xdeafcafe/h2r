//! Contact sweep geometry (docs/engine/sim-collision/collision-queries.md).
//! The volume query expands vertices to spheres, edges to finite cylinders
//! and faces to polygonal slabs. Parameters run from zero to one. Values
//! are binary32 bits. Keep each dot product's reduction order, including
//! which operand goes first for NaNs. Square roots and the face's parallel
//! test use the caller's x87 stack, outside these SSE calculations.

use sim_core::det::Fp;
use std::cmp::Ordering::{Equal, Greater};

pub type Vector = [u32; 3];

#[derive(Clone, Copy)]
pub struct Ray {
    pub start: Vector,
    pub delta: Vector,
}

#[derive(Clone, Copy)]
pub struct Plane {
    pub normal: Vector,
    pub distance: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interval {
    pub enter: u32,
    pub leave: u32,
}

fn sum(fp: &mut Fp, a: u32, b: u32, c: u32) -> u32 {
    let ab = fp.add(a, b);
    fp.add(ab, c)
}

pub fn dot_zyx(fp: &mut Fp, a: Vector, b: Vector) -> u32 {
    let [x, y, z] = std::array::from_fn(|i| fp.mul(a[i], b[i]));
    sum(fp, z, y, x)
}

pub fn advance(fp: &mut Fp, start: Vector, delta: Vector, t: u32) -> Vector {
    std::array::from_fn(|i| {
        let step = fp.mul(delta[i], t);
        fp.add(step, start[i])
    })
}

impl Ray {
    /// Reject a tie before testing the direction. An accepted face must
    /// oppose the sweep by more than the threshold at 0x45ddfc.
    pub fn approach(self, fp: &mut Fp, normal: Vector) -> u32 {
        let [x, y, z] = std::array::from_fn(|i| fp.mul(self.delta[i], normal[i]));
        sum(fp, y, z, x)
    }

    pub fn sphere_gap(self, fp: &mut Fp, center: Vector, radius: u32) -> (Vector, u32, u32) {
        let offset: Vector = std::array::from_fn(|i| fp.sub(center[i], self.start[i]));
        let [x, y, z] = offset.map(|v| fp.mul(v, v));
        let distance = sum(fp, z, x, y);
        let squared = fp.mul(radius, radius);
        (offset, squared, fp.sub(distance, squared))
    }

    pub fn sphere_projection(self, fp: &mut Fp, [x, y, z]: Vector) -> (u32, u32) {
        let x = fp.mul(self.delta[0], x);
        let z = fp.mul(z, self.delta[2]);
        let y = fp.mul(y, self.delta[1]);
        (sum(fp, x, z, y), y)
    }

    pub fn sphere_roots(self, fp: &mut Fp, projection: u32, gap: u32) -> SphereRoots {
        let [x, y, z] = self.delta.map(|v| fp.mul(v, v));
        let length = sum(fp, y, z, x);
        let squared = fp.mul(projection, projection);
        let scaled_gap = fp.mul(length, gap);
        SphereRoots {
            length,
            scaled_gap,
            x_squared: x,
            discriminant: fp.sub(squared, scaled_gap),
        }
    }

    /// The leading coefficient is |D|²|axis|² - (D·axis)². A parallel
    /// sweep is rejected before reading the cylinder's base or radius.
    pub fn cylinder_axis(self, fp: &mut Fp, axis: Vector) -> CylinderAxis {
        let [x, y, z] = axis.map(|v| fp.mul(v, v));
        let length = sum(fp, x, y, z);
        let along = dot_zyx(fp, axis, self.delta);
        let [dx, dy, dz] = self.delta.map(|v| fp.mul(v, v));
        let delta_squared = sum(fp, dx, dy, dz);
        let product = fp.mul(delta_squared, length);
        let along_squared = fp.mul(along, along);
        CylinderAxis {
            axis,
            length,
            along,
            along_squared,
            dy,
            dz,
            leading: fp.sub(product, along_squared),
        }
    }

    pub fn face_distance(self, fp: &mut Fp, plane: Plane) -> (u32, u32) {
        let [x, y, z] = plane.normal;
        let y = fp.mul(y, self.start[1]);
        let z = fp.mul(z, self.start[2]);
        let x = fp.mul(self.start[0], x);
        let position = sum(fp, y, z, x);
        (fp.sub(position, plane.distance), x)
    }

    /// Orthogonal projection of both endpoints, expressed as a ray.
    pub fn project(self, fp: &mut Fp, normal: Vector, distance: u32, speed: u32) -> Ray {
        let offset = fp.sub(0, distance);
        let start = advance(fp, self.start, normal, offset);
        let slope = fp.sub(0, speed);
        let dx = fp.mul(slope, normal[0]);
        let dy = fp.mul(normal[1], slope);
        let dz = fp.mul(normal[2], slope);
        let delta = std::array::from_fn(|i| fp.add([dx, dy, dz][i], self.delta[i]));
        Ray { start, delta }
    }
}

/// Include intermediate products needed to reproduce the SIMD exit state.
pub struct SphereRoots {
    pub length: u32,
    pub scaled_gap: u32,
    pub x_squared: u32,
    pub discriminant: u32,
}

pub struct CylinderAxis {
    pub axis: Vector,
    pub length: u32,
    pub along: u32,
    pub along_squared: u32,
    pub dy: u32,
    pub dz: u32,
    pub leading: u32,
}

pub struct CylinderRoots {
    pub offset: Vector,
    pub height: u32,
    pub projection: u32,
    pub squared: u32,
    pub scaled_gap: u32,
    pub discriminant: u32,
}

impl CylinderAxis {
    pub fn roots(&self, fp: &mut Fp, ray: Ray, base: Vector, radius: u32) -> CylinderRoots {
        let offset: Vector = std::array::from_fn(|i| fp.sub(ray.start[i], base[i]));
        let [x, y, z] = std::array::from_fn(|i| fp.mul(ray.delta[i], offset[i]));
        let dot = sum(fp, y, x, z);
        let scaled = fp.mul(dot, self.length);
        let height = dot_zyx(fp, self.axis, offset);
        let product = fp.mul(height, self.along);
        let projection = fp.sub(product, scaled);
        let squared = fp.mul(projection, projection);
        let distance = dot_zyx(fp, offset, offset);
        let radius_squared = fp.mul(radius, radius);
        let gap = fp.sub(distance, radius_squared);
        let gap = fp.mul(gap, self.length);
        let height_squared = fp.mul(height, height);
        let gap = fp.sub(gap, height_squared);
        let scaled_gap = fp.mul(gap, self.leading);
        CylinderRoots {
            offset,
            height,
            projection,
            squared,
            scaled_gap,
            discriminant: fp.sub(squared, scaled_gap),
        }
    }

    /// Remove the component along the cylinder axis from the contact
    /// point. Return the scale and its negative for the ABI write-back.
    pub fn radial(&self, fp: &mut Fp, relative: Vector) -> (Vector, u32, u32) {
        let x = fp.mul(relative[0], self.axis[0]);
        let y = fp.mul(self.axis[1], relative[1]);
        let z = fp.mul(self.axis[2], relative[2]);
        let dot = sum(fp, z, y, x);
        let scale = fp.div(dot, self.length);
        let inverse = fp.sub(0, scale);
        (advance(fp, relative, self.axis, inverse), scale, inverse)
    }
}

impl Interval {
    /// Clip against the end planes of an edge cylinder. The parallel
    /// case has two inclusive ends. An unordered comparison follows
    /// the guest's branch, so float min/max would be incorrect here.
    pub fn caps(
        &mut self,
        fp: &mut Fp,
        axis: &CylinderAxis,
        height: u32,
        one: u32,
    ) -> Option<[u32; 3]> {
        if fp.ucomiss(axis.along, 0) == Some(Equal) {
            return None;
        }
        let forward = fp.comiss(axis.along, 0) == Some(Greater);
        let reciprocal = fp.div(one, axis.along);
        let t = fp.mul(reciprocal, height);
        let base = fp.sub(0, t);
        let end = fp.sub(axis.length, height);
        let end = fp.mul(end, reciprocal);
        let (near, far) = if forward { (base, end) } else { (end, base) };
        if fp.comiss(near, self.enter) == Some(Greater) {
            self.enter = near;
        }
        if fp.comiss(self.leave, far) == Some(Greater) {
            self.leave = far;
        }
        Some([base, end, reciprocal])
    }

    /// Clip a sweep against [0, thickness] along the face normal.
    pub fn slab(&mut self, fp: &mut Fp, distance: u32, speed: u32, thickness: u32) -> (u32, u32) {
        let forward = fp.comiss(speed, 0) == Some(Greater);
        let reciprocal = fp.div(self.leave, speed);
        let t = fp.mul(reciprocal, distance);
        let front = fp.sub(0, t);
        let t = fp.sub(distance, thickness);
        let t = fp.mul(t, reciprocal);
        let back = fp.sub(0, t);
        let (near, far) = if forward {
            (front, back)
        } else {
            (back, front)
        };
        if fp.comiss(near, self.enter) == Some(Greater) {
            self.enter = near;
        }
        if fp.comiss(self.leave, far) == Some(Greater) {
            self.leave = far;
        }
        (front, t)
    }
}

pub struct Crossing {
    pub slope: u32,
    pub offset: u32,
    pub dx: u32,
    pub start_x: u32,
    pub product: u32,
    pub dy_x: u32,
}

/// The signed distance and its rate of change against one oriented
/// polygon edge, scaled by edge length.
pub fn crossing(
    fp: &mut Fp,
    start: [u32; 2],
    delta: [u32; 2],
    a: [u32; 2],
    b: [u32; 2],
) -> Crossing {
    let start_x = fp.sub(start[0], a[0]);
    let start_y = fp.sub(start[1], a[1]);
    let dx = fp.sub(b[0], a[0]);
    let dy = fp.sub(b[1], a[1]);
    let product = fp.mul(delta[1], dx);
    let dy_delta = fp.mul(dy, delta[0]);
    let slope = fp.sub(dy_delta, product);
    let dy_x = fp.mul(dy, start_x);
    let dx_y = fp.mul(start_y, dx);
    Crossing {
        slope,
        offset: fp.sub(dx_y, dy_x),
        dx,
        start_x,
        product,
        dy_x,
    }
}

impl Crossing {
    /// Tighten the appropriate end for a non-parallel edge. The caller
    /// handles a parallel edge by checking the sign of its offset.
    pub fn clip(&self, fp: &mut Fp, interval: &mut Interval) -> u32 {
        let entering = fp.comiss(0, self.slope) == Some(Greater);
        let time = fp.div(self.offset, self.slope);
        if entering {
            if fp.comiss(time, interval.enter) == Some(Greater) {
                interval.enter = time;
            }
        } else if fp.comiss(interval.leave, time) == Some(Greater) {
            interval.leave = time;
        }
        time
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sphere_projection_and_approach_have_different_reduction_orders() {
        let mut fp = Fp::guest(0x1f80);
        let ray = Ray {
            start: [0; 3],
            delta: [1., 4096., 4096.].map(f32::to_bits),
        };
        let offset = [1., 4096., -4096.].map(f32::to_bits);
        // 1 - 2^24 is exact, but 1 + 2^24 rounds to 2^24.
        assert_eq!(ray.sphere_projection(&mut fp, offset).0, 1f32.to_bits());
        let offset = [1., -4096., 4096.].map(f32::to_bits);
        assert_eq!(ray.sphere_projection(&mut fp, offset).0, 0);
        assert_eq!(ray.approach(&mut fp, offset), 1f32.to_bits());
    }

    #[test]
    fn cylinder_caps_clip_in_both_directions() {
        let mut fp = Fp::guest(0x1f80);
        for (start, delta) in [(-1., 4.), (3., -4.)] {
            let ray = Ray {
                start: [start, 0., 1.].map(f32::to_bits),
                delta: [delta, 0., -2.].map(f32::to_bits),
            };
            let axis = ray.cylinder_axis(&mut fp, [2., 0., 0.].map(f32::to_bits));
            let roots = axis.roots(&mut fp, ray, [0; 3], 1f32.to_bits());
            let mut times = Interval {
                enter: 0,
                leave: 1f32.to_bits(),
            };
            times
                .caps(&mut fp, &axis, roots.height, 1f32.to_bits())
                .unwrap();
            assert_eq!(
                times,
                Interval {
                    enter: 0.25f32.to_bits(),
                    leave: 0.75f32.to_bits()
                }
            );
        }
    }

    #[test]
    fn face_slab_and_edge_can_meet_at_one_point() {
        let mut fp = Fp::guest(0x1f80);
        let mut times = Interval {
            enter: 0,
            leave: 1f32.to_bits(),
        };
        times.slab(&mut fp, 2f32.to_bits(), (-4f32).to_bits(), 1f32.to_bits());
        assert_eq!(
            times,
            Interval {
                enter: 0.25f32.to_bits(),
                leave: 0.5f32.to_bits()
            }
        );
        // A vertical edge through x=0 with its interior to the right.
        let edge = crossing(
            &mut fp,
            [(-1f32).to_bits(), 0],
            [2f32.to_bits(), 0],
            [0, 1f32.to_bits()],
            [0, 0],
        );
        edge.clip(&mut fp, &mut times);
        assert_eq!(times.enter, times.leave);
    }
}
