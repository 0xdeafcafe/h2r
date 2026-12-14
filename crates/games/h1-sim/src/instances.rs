//! Static structure placements. The BSP walk runs in definition space,
//! but the biped's vertical extent, contact planes and edge rings all
//! belong in world space. A surface id retains its placement across ticks.
use crate::structure::QUERY_MXCSR;
use sim_collision::{Bail, Bsp, Consts, GuestRead, queries::PlacementMatrix};
use sim_core::det::Fp;
use std::{cell::OnceCell, rc::Rc};

#[derive(Clone, Copy)]
pub(crate) struct Placement {
    matrix: PlacementMatrix,
    pub(crate) scale: f32,
    // A structure surface fits in a halfword. Zero in the upper half is
    // the main BSP, 1..=32768 identify placement rows, MAX stays NONE.
    prefix: u32,
}

impl Placement {
    pub(crate) fn surface(self, local: u32) -> u32 {
        self.prefix | local
    }

    pub(crate) fn local_ray(self, start: [f32; 3], delta: [f32; 3]) -> Result<([f32; 3], [f32; 3]), Bail> {
        let mut fp = Fp::guest(QUERY_MXCSR);
        let (p, d) =
            self.matrix.local_ray_with(&mut fp, 1f32.to_bits(), start.map(f32::to_bits), delta.map(f32::to_bits));
        let (p, d) = (p.map(f32::from_bits), d.map(f32::from_bits));
        if !fp.exact() || !p.into_iter().chain(d).all(f32::is_finite) {
            return Err(Bail::Float);
        }
        Ok((p, d))
    }

    pub(crate) fn point(self, p: [f32; 3]) -> [f32; 3] {
        let w = self.matrix.words().map(f32::from_bits);
        std::array::from_fn(|i| w[10 + i] + self.scale * (p[0] * w[1 + i] + p[1] * w[4 + i] + p[2] * w[7 + i]))
    }

    pub(crate) fn plane(self, p: [f32; 4]) -> Result<[f32; 4], Bail> {
        let mut fp = Fp::guest(QUERY_MXCSR);
        let plane = self.matrix.plane_with(&mut fp, p.map(f32::to_bits), false).map(f32::from_bits);
        if !fp.exact() || !plane.into_iter().all(f32::is_finite) {
            return Err(Bail::Float);
        }
        Ok(plane)
    }
}

struct Instance {
    placement: Placement,
    center: [f32; 3],
    radius: f32,
    definition: usize,
}

struct Definition {
    addr: u32,
    bsp: OnceCell<Result<Option<Bsp>, Bail>>,
}

#[derive(Default)]
pub(crate) struct Instances {
    entries: Vec<Instance>,
    definitions: Vec<Definition>,
}

impl Instances {
    fn read(g: &impl GuestRead, structure: u32) -> Result<Self, Bail> {
        if structure == 0 {
            return Ok(Self::default());
        }
        let rows = |offset: u32, stride: u32| -> Result<_, Bail> {
            let at = structure.checked_add(offset).ok_or(Bail::Data)?;
            let count = g.u32(at)?;
            if count > 32768 {
                return Err(Bail::Data);
            }
            let base = g.u32(at + 4)?;
            if count > 0 && (base == 0 || base.checked_add(count * stride).is_none()) {
                return Err(Bail::Data);
            }
            Ok((0..count).map(move |i| base + i * stride))
        };
        let definitions: Vec<_> = rows(0x138, 0xc8)?
            .map(|addr| Definition {
                addr: addr + 0x70,
                bsp: OnceCell::new(),
            })
            .collect();
        let mut entries = Vec::new();
        for (i, at) in rows(0x140, 0x58)?.enumerate() {
            let definition = usize::from(g.u16(at + 0x34)?);
            if definition >= definitions.len() {
                return Err(Bail::Data);
            }
            let matrix = PlacementMatrix::read(g, at)?;
            let scale = f32::from_bits(matrix.words()[0]);
            let center = g.vec3(at + 0x3c)?.map(f32::from_bits);
            let radius = f32::from_bits(g.u32(at + 0x48)?);
            if !scale.is_finite()
                || scale <= 0.0
                || !radius.is_finite()
                || radius < 0.0
                || !center.iter().all(|v| v.is_finite())
            {
                return Err(Bail::Data);
            }
            entries.push(Instance {
                placement: Placement {
                    matrix,
                    scale,
                    prefix: ((i + 1) as u32) << 16,
                },
                center,
                radius,
                definition,
            });
        }
        Ok(Self { entries, definitions })
    }

    pub(crate) fn cached(g: &impl GuestRead, structure: u32, generation: u64) -> Result<Rc<Self>, Bail> {
        thread_local! {
            static LAST: std::cell::RefCell<Option<(u64,u32,Rc<Instances>)>> = const { std::cell::RefCell::new(None) };
        }
        LAST.with(|last| {
            if generation != 0 {
                if let Some((rev, addr, set)) = &*last.borrow() {
                    if *rev == generation && *addr == structure {
                        return Ok(set.clone());
                    }
                }
            }
            let set = Rc::new(Self::read(g, structure)?);
            if generation != 0 {
                *last.borrow_mut() = Some((generation, structure, set.clone()));
            }
            Ok(set)
        })
    }

    pub(crate) fn nearby(&self, center: [f32; 3], radius: f32) -> impl Iterator<Item = usize> + '_ {
        self.entries.iter().enumerate().filter_map(move |(i, e)| {
            let d2 = (0..3).map(|a| (center[a] - e.center[a]).powi(2)).sum::<f32>();
            (d2 <= (radius + e.radius).powi(2)).then_some(i)
        })
    }

    pub(crate) fn get(&self, i: usize, g: &impl GuestRead, main: &Bsp) -> Result<Option<(Placement, &Bsp)>, Bail> {
        let e = self.entries.get(i).ok_or(Bail::Data)?;
        let def = &self.definitions[e.definition];
        let bsp = def
            .bsp
            .get_or_init(|| {
                let header = Bsp::read_header(g, def.addr)?;
                let n = header[10];
                if n == 0 {
                    return Ok(None);
                }
                // Same rejection as the structure's instance ray test.
                if n > 65536 {
                    return Err(Bail::Data);
                }
                let last = header[11].checked_add((n - 1) * 8 + 4).ok_or(Bail::Data)?;
                if g.u8(last)? & 0x10 != 0 {
                    return Ok(None);
                }
                let consts = Consts {
                    zero: 0,
                    projection: main.projection.map(|[x, y]| [i16::from(x), i16::from(y), 0]),
                };
                Bsp::decode(g, def.addr, header, &consts).map(Some)
            })
            .as_ref()
            .map_err(|e| *e)?;
        Ok(bsp.as_ref().map(|b| (e.placement, b)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiny_basis_and_plane_components_survive_instance_queries() {
        let eps = 8.4703295e-22;
        let matrix =
            PlacementMatrix::from_words([1., 1., eps, 0., -eps, 1., 0., 0., 0., 1., 0., 0., 0.].map(f32::to_bits));
        let p = Placement { matrix, scale: 1., prefix: 1 << 16 };
        let (local, dir) = p.local_ray([1., 0., 0.], [0., 0., -1.]).unwrap();
        assert_eq!(local, [1., -eps, 0.]);
        assert_eq!(dir, [0., 0., -1.]);
        assert_eq!(p.plane([1., eps, 0., 2.]).unwrap(), [1., 2. * eps, 0., 2.]);
        assert_eq!(p.plane([1., f32::NAN, 0., 2.]), Err(Bail::Float));
    }

    #[test]
    fn rotated_scaled_floor_and_ray_agree_in_world_space() {
        let matrix =
            PlacementMatrix::from_words([2., 0., 1., 0., 0., 0., 1., 1., 0., 0., 3., 4., 5.].map(f32::to_bits));
        let p = Placement {
            matrix,
            scale: 2.,
            prefix: 2 << 16,
        };
        assert_eq!(p.point([1., 2., 3.]), [9., 6., 9.]);
        assert_eq!(p.plane([0., 1., 0., 2.]).unwrap(), [0., 0., 1., 9.]);
        assert_eq!(
            p.local_ray([9., 6., 11.], [0., 0., -4.]).unwrap(),
            ([1., 3., 3.], [0., -2., 0.])
        );
        assert_eq!(p.surface(7), 0x20007);
    }
}
