//! The contact block sweep (0x2469b0). The public hook and the three
//! probes inside the query share one Rust call. Keep register residues
//! and stack writes here, outside the geometry in sim_collision.
use super::apart::Path;
use super::*;
use sim_collision::queries::contact::{self, Interval, Plane, Ray, Vector};
use std::cmp::Ordering::Equal;

const APPROACH: u32 = 0x0045_ddfc;

enum RoundedFeature {
    Vertex,
    Edge,
}

/// Volume block arrays in tie order, (offset, stride).
const ARRAYS: [(u32, u32); 3] = [(8, 0x20), (0x2008, 0x2c), (0x4c08, 0x6c)];

pub fn sweep(c: &mut CpuAbi, g: &mut impl Memory, _pc: u32) -> Result {
    let fp = regs::begin(c, WHO);
    let mut x = X { c, g, fp };
    x.sweep_block()?;
    regs::end(x.c, &x.fp, WHO);
    ret(&*x.g, x.c, 16)
}

impl<M: Memory> X<'_, M> {
    pub(super) fn probe_block(&mut self, site: u32) -> Fault<()> {
        self.push(site)?;
        self.sweep_block()?;
        self.c.esp = self.sp(20);
        Ok(())
    }

    pub(super) fn vector(&self, a: u32) -> Fault<Vector> {
        Ok([self.rd(a)?, self.rd(w(a, 4))?, self.rd(w(a, 8))?])
    }

    fn store_vector(&mut self, a: u32, v: Vector) -> Fault<()> {
        for (i, value) in v.into_iter().enumerate() {
            self.wr(w(a, i as u32 * 4), value)?;
        }
        Ok(())
    }

    fn lanes(&mut self, values: &[u32]) {
        for (i, value) in values.iter().enumerate() {
            load(self.c, i, *value);
        }
    }

    fn sweep_block(&mut self) -> Fault<()> {
        let (block, start, delta, out) = (
            self.rd(self.sp(4))?,
            self.rd(self.sp(8))?,
            self.rd(self.sp(12))?,
            self.rd(self.sp(16))?,
        );
        let frame = self.c.esp.wrapping_sub(0x44);
        self.wr(w(frame, 12), self.c.ebx)?;
        self.wr(w(frame, 8), self.c.ebp)?;
        self.wr(w(frame, 4), self.c.esi)?;
        self.wr(frame, self.c.edi)?;
        let mut best = self.rd(FAR)?;
        self.wr(w(frame, 0x18), u32::MAX)?;
        self.wr(w(frame, 0x1c), u32::MAX)?;
        self.wr(w(frame, 0x14), best)?;
        self.wr(self.sp(16), 0)?;
        let ray = Ray {
            start: self.vector(start)?,
            delta: self.vector(delta)?,
        };
        let path = Path::of(ray);
        let mut winner = None;
        for (kind, (base, stride)) in ARRAYS.into_iter().enumerate() {
            let count = w(block, kind as u32 * 2);
            self.wr(w(frame, 0x20), count)?;
            for index in 0..self.g.u16(count)? as i16 {
                let record = w(block, base + stride * index as u32);
                if let Some(path) = &path
                    && self.is_apart(path, kind, record)?
                {
                    continue;
                }
                let hit = match kind {
                    0 => self.vertex(frame, index as u32, record, ray, out)?,
                    1 => self.edge_cylinder(frame, record, ray)?,
                    _ => self.face(frame, record, ray, out, delta)?,
                };
                let Some((fraction, plane)) = hit else {
                    continue;
                };
                self.lanes(&[fraction, best]);
                if !replay::above(self.fp.comiss(best, fraction)) {
                    continue;
                }
                let approach = ray.approach(&mut self.fp, plane.normal);
                let threshold = self.rd(APPROACH)?;
                self.lanes(&[fraction, approach, threshold]);
                if !replay::above(self.fp.comiss(threshold, approach)) {
                    continue;
                }
                best = fraction;
                winner = Some((record, plane));
                self.wr(w(frame, 0x34), plane.normal[0])?;
                self.wr(w(frame, 0x14), best)?;
                self.wr(w(frame, 0x18), kind as u32)?;
                self.wr(w(frame, 0x1c), index as u32)?;
                self.wr(w(frame, 0x38), plane.normal[1])?;
                self.wr(w(frame, 0x3c), plane.normal[2])?;
                self.wr(w(frame, 0x40), plane.distance)?;
            }
            self.wr(self.sp(16), kind as u32 + 1)?;
        }
        self.c.edx = block;
        self.c.ecx = start;
        self.c.eax = low8(delta, 0);
        // The result may overlap a vector. Read each coordinate after
        // writing the preceding one, including the fraction at +16.
        let hit = winner.is_some();
        let fraction = if hit { best } else { self.rd(ONE)? };
        self.wr(w(out, 16), fraction)?;
        load(self.c, 0, fraction);
        for offset in [0, 4, 8] {
            let origin = self.rd(w(start, offset))?;
            let movement = self.rd(w(delta, offset))?;
            let point = if hit {
                let step = self.fp.mul(movement, best);
                self.fp.add(step, origin)
            } else {
                self.fp.add(origin, movement)
            };
            self.wr(w(out, 20 + offset), point)?;
            if offset == 8 {
                load(self.c, usize::from(hit), point);
            }
        }
        if let Some((record, plane)) = winner {
            self.store_vector(w(out, 32), plane.normal)?;
            self.wr(w(out, 44), plane.distance)?;
            self.wr(out, self.rd(record)?)?;
            let y = self.rd(w(record, 4))?;
            self.wr(w(out, 4), y)?;
            let z = self.rd(w(record, 8))?;
            self.wr(w(out, 8), z)?;
            let a = self.g.u8(w(record, 12))?;
            self.g.set_u8(w(out, 12), a)?;
            let b = self.g.u8(w(record, 13))?;
            self.g.set_u8(w(out, 13), b)?;
            let tail = self.g.u16(w(record, 14))?;
            self.g.set_u16(w(out, 14), tail)?;
            self.c.ecx = low8(y, a);
            self.c.edx = low8(z, b);
            self.c.eax = low8(low16(record, tail), 1);
        }
        add_flags(self.c, w(frame, 16), 0x34);
        Ok(())
    }

    /// 0x2461a0. Test the unrounded numerator against |delta|² on the
    /// x87 stack, but divide its rounded spill on SSE.
    fn vertex(
        &mut self,
        frame: u32,
        index: u32,
        record: u32,
        ray: Ray,
        out: u32,
    ) -> Fault<Option<(u32, Plane)>> {
        self.wr(frame.wrapping_sub(4), w(frame, 16))?;
        self.wr(frame.wrapping_sub(8), 0x0024_6a25)?;
        self.wr(frame.wrapping_sub(20), index)?;
        self.wr(frame.wrapping_sub(24), out)?;
        let center = self.vector(w(record, 16))?;
        let radius = self.rd(w(record, 28))?;
        let (offset, squared, gap) = ray.sphere_gap(&mut self.fp, center, radius);
        let [x, y, z] = offset;
        self.lanes(&[0, gap, squared, x, y, z]);
        let fraction = if replay::below(self.fp.comiss(0, gap)) {
            let (projection, last) = ray.sphere_projection(&mut self.fp, offset);
            self.wr(frame.wrapping_sub(16), projection)?;
            load(self.c, 2, projection);
            load(self.c, 6, last);
            if replay::below_equal(self.fp.comiss(projection, 0)) {
                return Ok(None);
            }
            let roots = ray.sphere_roots(&mut self.fp, projection, gap);
            let threshold = self.rd(RADIUS_MIN)?;
            self.wr(frame.wrapping_sub(12), roots.length)?;
            self.wr(frame.wrapping_sub(4), roots.discriminant)?;
            self.lanes(&[
                roots.length,
                gap,
                roots.discriminant,
                x,
                y,
                z,
                roots.scaled_gap,
                roots.x_squared,
            ]);
            if replay::below(self.fp.comiss(roots.discriminant, threshold)) {
                return Ok(None);
            }
            let mut f = self.fpu();
            f.fld32(roots.discriminant);
            f.unary(unary_op::SQRT);
            f.arith(arith_op::SUBR, 0, src_kind::F32, projection.into());
            let numerator = f.fst32_store();
            self.wr(frame.wrapping_sub(4), numerator)?;
            f.fld32(roots.length);
            let (_, _, below) = f.fcomip_flags();
            f.pop_st0();
            f.commit(self.c);
            if below {
                return Ok(None);
            }
            self.fp.div(numerator, roots.length)
        } else {
            0
        };
        self.wr(w(frame, 16), fraction)?;
        let radial: Vector = std::array::from_fn(|i| {
            let step = self.fp.mul(ray.delta[i], fraction);
            self.fp.sub(step, offset[i])
        });
        load(self.c, 6, fraction);
        load(self.c, 2, radial[2]);
        let plane = self.tangent(frame, center, radial, radius, RoundedFeature::Vertex)?;
        Ok(Some((fraction, plane)))
    }

    /// Shared 0x30bf0 normalisation. The original keeps all three
    /// coordinates under the running sum, then replaces the third one
    /// with its length. Empty stack registers retain these values.
    fn tangent(
        &mut self,
        frame: u32,
        base: Vector,
        radial: Vector,
        radius: u32,
        feature: RoundedFeature,
    ) -> Fault<Plane> {
        let (site, saved_ecx) = match feature {
            RoundedFeature::Vertex => (0x0024_62f3, self.sp(8)),
            RoundedFeature::Edge => (0x0024_664f, self.sp(12)),
        };
        let plane = w(frame, 0x24);
        self.store_vector(plane, radial)?;
        self.wr(frame.wrapping_sub(28), site)?;
        self.wr(frame.wrapping_sub(32), self.rd(saved_ecx)?)?;
        let mut f = Fpu::new(self.c, WHO, 5);
        for v in radial.into_iter().rev() {
            f.fld32(v);
        }
        for i in [0, 2, 3] {
            let code = xfp::ld_st(&mut f.0, i);
            assert_eq!(code >> 24, 0, "contact: x87 duplicate");
            f.arith(arith_op::MUL, 0, src_kind::ST, (i + 1).into());
            if i != 0 {
                f.arith(arith_op::ADD | replay::POP, 1, src_kind::ST, 0);
            }
        }
        f.unary(unary_op::SQRT);
        let code = xfp::st_st(&mut f.0, 3, true);
        assert_eq!(code >> 24, 0, "contact: x87 length");
        f.pop_st0();
        f.pop_st0();
        let length = f.fst32_store();
        self.wr(frame.wrapping_sub(32), length)?;
        f.unary(unary_op::ABS);
        f.fld32(self.rd(FLAT)?);
        let tiny = !jbe(f.fcomip());
        f.pop_st0();
        f.commit(self.c);
        let mut normal = radial;
        let one = self.rd(ONE)?;
        if !tiny {
            let scale = self.fp.div(one, length);
            normal = [
                self.fp.mul(radial[0], scale),
                self.fp.mul(scale, radial[1]),
                self.fp.mul(scale, radial[2]),
            ];
            self.store_vector(plane, normal)?;
            load(self.c, 2, normal[1]);
        }
        if self.fp.ucomiss(if tiny { 0 } else { length }, 0) == Some(Equal) {
            normal = match feature {
                RoundedFeature::Vertex => [0, 0, one],
                RoundedFeature::Edge => [one, 0, 0],
            };
            self.store_vector(plane, normal)?;
        }
        let dot = contact::dot_zyx(&mut self.fp, base, normal);
        let distance = self.fp.add(dot, radius);
        self.wr(w(plane, 12), distance)?;
        Ok(Plane { normal, distance })
    }
}

impl<M: Memory> X<'_, M> {
    /// 0x246360. Intersect the infinite cylinder, the segment and the
    /// interval bounded by its two caps, in that order.
    fn edge_cylinder(&mut self, frame: u32, record: u32, ray: Ray) -> Fault<Option<(u32, Plane)>> {
        self.wr(frame.wrapping_sub(4), w(frame, 16))?;
        self.wr(frame.wrapping_sub(8), 0x0024_6a5b)?;
        let direction = self.vector(w(record, 28))?;
        let axis = ray.cylinder_axis(&mut self.fp, direction);
        self.lanes(&[
            axis.along,
            axis.along_squared,
            axis.leading,
            axis.length,
            axis.dz,
            axis.dy,
        ]);
        let epsilon = self.rd(RADIUS_MIN)?;
        if self.fp.ucomiss(axis.leading, epsilon) == Some(Equal) {
            return Ok(None);
        }
        let base = self.vector(w(record, 16))?;
        let radius = self.rd(w(record, 40))?;
        let roots = axis.roots(&mut self.fp, ray, base, radius);
        let scratch = frame.wrapping_sub(24);
        self.wr(w(scratch, 8), roots.offset[1])?;
        self.wr(w(scratch, 12), roots.offset[2])?;
        self.wr(w(scratch, 4), roots.offset[0])?;
        self.wr(scratch, roots.squared)?;
        self.wr(scratch, roots.discriminant)?;
        self.lanes(&[
            axis.along,
            roots.height,
            axis.leading,
            axis.length,
            roots.projection,
            roots.discriminant,
            roots.scaled_gap,
            0,
        ]);
        if replay::above(self.fp.comiss(0, roots.discriminant)) {
            return Ok(None);
        }
        let mut f = self.fpu();
        f.fld32(roots.discriminant);
        f.unary(unary_op::SQRT);
        let root = f.fstp32_store();
        f.commit(self.c);
        self.wr(scratch, root)?;
        let one = self.rd(ONE)?;
        let inverse = self.fp.div(one, axis.leading);
        let near = self.fp.sub(roots.projection, root);
        let far = self.fp.add(root, roots.projection);
        let mut times = Interval {
            enter: self.fp.mul(near, inverse),
            leave: self.fp.mul(far, inverse),
        };
        let mut residual = times.leave;
        self.wr(scratch, times.leave)?;
        self.lanes(&[
            axis.along,
            roots.height,
            times.enter,
            axis.length,
            one,
            inverse,
            residual,
            0,
        ]);
        if replay::above(self.fp.comiss(times.enter, one))
            || replay::above(self.fp.comiss(0, times.leave))
        {
            return Ok(None);
        }
        if replay::above(self.fp.comiss(0, times.enter)) {
            times.enter = 0;
            load(self.c, 2, 0);
        }
        if replay::above(self.fp.comiss(times.leave, one)) {
            times.leave = one;
            self.wr(scratch, one)?;
        }
        if let Some([first, last, reciprocal]) = times.caps(&mut self.fp, &axis, roots.height, one)
        {
            residual = first;
            self.lanes(&[
                times.leave,
                roots.height,
                times.enter,
                axis.length,
                reciprocal,
                last,
                first,
                0,
            ]);
            if replay::above(self.fp.comiss(times.enter, times.leave)) {
                return Ok(None);
            }
        } else if replay::above(self.fp.comiss(0, roots.height))
            || replay::above(self.fp.comiss(roots.height, axis.length))
        {
            return Ok(None);
        }
        self.wr(w(frame, 16), times.enter)?;
        let relative = contact::advance(&mut self.fp, roots.offset, ray.delta, times.enter);
        let (radial, scale, inverse) = axis.radial(&mut self.fp, relative);
        self.lanes(&[
            radial[2],
            relative[1],
            inverse,
            radial[0],
            relative[2],
            scale,
            residual,
            0,
        ]);
        let plane = self.tangent(frame, base, radial, radius, RoundedFeature::Edge)?;
        Ok(Some((times.enter, plane)))
    }

    /// 0x2466b0. Compare the full x87 dot product with the parallel
    /// tolerance. The projected coordinates use its binary32 spill.
    fn face_speed(&mut self, normal: Vector, delta: Vector) -> Fault<(u32, bool)> {
        let mut f = self.fpu();
        for (a, b, accumulate) in [
            (normal[2], delta[2], false),
            (normal[1], delta[1], true),
            (delta[0], normal[0], true),
        ] {
            f.fld32(a);
            f.arith(arith_op::MUL, 0, src_kind::F32, b.into());
            if accumulate {
                f.arith(arith_op::ADD | replay::POP, 1, src_kind::ST, 0);
            }
        }
        let speed = f.fst32_store();
        f.unary(unary_op::ABS);
        f.fld32(self.rd(FLAT)?);
        let parallel = !jbe(f.fcomip());
        f.pop_st0();
        f.commit(self.c);
        Ok((speed, parallel))
    }

    fn face(
        &mut self,
        frame: u32,
        record: u32,
        ray: Ray,
        out: u32,
        delta: u32,
    ) -> Fault<Option<(u32, Plane)>> {
        // From the innermost frame, after saving ESI and EDI.
        let scratch = frame.wrapping_sub(64);
        let lower = w(scratch, 0x3c);
        let upper = w(scratch, 0x0c);
        self.wr(lower, w(frame, 0x24))?;
        self.wr(w(scratch, 0x38), w(frame, 0x10))?;
        self.wr(w(scratch, 0x34), 0x0024_6a98)?;
        self.wr(w(scratch, 8), out)?;
        let normal = self.vector(w(record, 16))?;
        let plane = Plane {
            normal,
            distance: self.rd(w(record, 28))?,
        };
        let one = self.rd(ONE)?;
        let flat = self.rd(FLAT)?;
        let (distance, product) = ray.face_distance(&mut self.fp, plane);
        let (speed, parallel) = self.face_speed(normal, ray.delta)?;
        let mut times = Interval {
            enter: 0,
            leave: one,
        };
        self.wr(lower, 0)?;
        self.wr(w(scratch, 16), speed)?;
        self.wr(upper, one)?;
        let thickness = self.rd(w(record, 32))?;
        load(self.c, 1, product);
        load(self.c, 3, one);
        load(self.c, 4, speed);
        load(self.c, 5, 0);
        if parallel {
            if replay::above(self.fp.comiss(0, distance))
                || replay::above_equal(self.fp.comiss(distance, thickness))
            {
                return Ok(None);
            }
        } else {
            let (front, back) = times.slab(&mut self.fp, distance, speed, thickness);
            if times.enter != 0 {
                self.wr(lower, times.enter)?;
            }
            if times.leave != one {
                self.wr(upper, times.leave)?;
            }
            self.lanes(&[distance, times.enter, front, times.leave, speed, 0, back]);
            if replay::above(self.fp.comiss(times.enter, times.leave)) {
                return Ok(None);
            }
        }

        let projected = ray.project(&mut self.fp, normal, distance, speed);
        self.store_vector(w(scratch, 0x1c), projected.start)?;
        self.wr(w(scratch, 0x28), projected.delta[0])?;
        self.wr(w(scratch, 0x2c), projected.delta[1])?;
        self.wr(w(scratch, 4), 2)?;
        self.wr(scratch, delta)?;
        let axis = movsx16(self.g.u16(w(record, 36))?);
        let side = u32::from(self.g.u8(w(record, 38))?);
        let row = w(TABLE, w(axis.wrapping_mul(2), side).wrapping_mul(6));
        let i = movsx16(self.g.u16(row)?).wrapping_mul(4);
        let j = movsx16(self.g.u16(w(row, 2))?).wrapping_mul(4);
        let point = w(scratch, 0x1c);
        let slope = w(scratch, 0x28);
        let start = [self.rd(w(point, i))?, self.rd(w(point, j))?];
        self.wr(w(scratch, 0x30), projected.delta[2])?;
        self.wr(w(scratch, 0x20), start[1])?;
        let direction = [self.rd(w(slope, i))?, self.rd(w(slope, j))?];
        self.wr(w(scratch, 0x14), direction[0])?;
        self.wr(w(scratch, 0x18), direction[1])?;
        load(self.c, 1, projected.delta[2]);
        load(self.c, 6, start[0]);
        let count = self.rd(w(record, 40))? as i32;
        let vertices = w(record, 44);
        for index in 0..count {
            let next = if index + 1 == count { 0 } else { index + 1 };
            let a = w(vertices, (index as u32).wrapping_mul(8));
            let b = w(vertices, (next as u32).wrapping_mul(8));
            let from = [self.rd(a)?, self.rd(w(a, 4))?];
            let to = [self.rd(b)?, self.rd(w(b, 4))?];
            let edge = contact::crossing(&mut self.fp, start, direction, from, to);
            self.wr(w(scratch, 16), edge.slope)?;
            let (first, second, reject) = if !jbe(self.abs_vs(edge.slope, flat)) {
                (
                    edge.dy_x,
                    edge.offset,
                    replay::above(self.fp.comiss(0, edge.offset)),
                )
            } else {
                let previous = times;
                let time = edge.clip(&mut self.fp, &mut times);
                if times.enter != previous.enter {
                    self.wr(lower, times.enter)?;
                }
                if times.leave != previous.leave {
                    self.wr(upper, times.leave)?;
                }
                (
                    times.enter,
                    time,
                    replay::above(self.fp.comiss(times.enter, times.leave)),
                )
            };
            self.lanes(&[
                first,
                second,
                edge.dx,
                edge.slope,
                edge.start_x,
                0,
                start[0],
                edge.product,
            ]);
            if reject {
                return Ok(None);
            }
        }
        self.wr(w(frame, 16), times.enter)?;
        self.store_vector(w(frame, 0x24), normal)?;
        let distance = self.fp.add(plane.distance, thickness);
        self.wr(w(frame, 0x30), distance)?;
        Ok(Some((times.enter, Plane { normal, distance })))
    }
}
