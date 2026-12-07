//! The game's [`World`]: Halo 1's structure queries answered from the
//! structure `sim-collision` holds (docs/games/h1/physics.md,
//! "Collision queries").
//!
//! | Query | Halo 1 | Here |
//! |---|---|---|
//! | ray | `0x1721b0` | the BSP vector test (`Bsp::vector_test`, front-facing surfaces only) |
//! | gather | `0x171f10` | `queries::features::in_sphere` at radius `+ 0.0625`, then [`features::build`] |
//! | test | `0x86720` | [`features::test`] |
//! | sweep | `0x864c0` | [`features::sweep`] |
//! | water depth | `0x58020` | `queries::liquid::depth` in the point's cluster |
//! | location | `0x17a8b0` and the leaf's cluster | `Bsp::point_to_leaf`, then the leaf's cluster |
//! | bounds | the scenario structure's bounds | given at construction |
//! | vehicle floor and ceiling | `sbsp +0x10`, `+0x14` through `0x39be58` | given after construction ([`Structure::vehicle_limits`]) |
//!
//! Every query is of the structure alone; objects are Havok's. A query
//! the collision data cannot answer records a named [`Error`] the caller
//! takes with [`Structure::take_error`] and logs as a gap; the query
//! answers as if nothing were there.
use crate::features::{self, Error, Features};
use crate::world::{Contact, Hit, Surface, World};
use sim_collision::bsp::NONE;
use sim_collision::queries::features::{Geometry, in_sphere};
use sim_collision::queries::liquid;
use sim_collision::{Bsp, GuestRead, Segment};
use std::cell::Cell;

/// `0x1f0f38`: what `0x171f10` adds to the radius for the BSP walk.
pub const GATHER_EPSILON: f32 = 0.0625;
/// Segment query bit 0: front-facing surfaces only.
const FRONT_FACING: u32 = 1;

/// The structure, as the Halo 1 step sees it.
pub struct Structure<'a, G> {
    pub bsp: &'a Bsp,
    pub g: &'a G,
    /// The structure tag's guest address (its clusters and water rows).
    pub structure: u32,
    /// Each BSP leaf's cluster (the structure's leaves block, `-1` none).
    pub leaf_clusters: &'a [i16],
    /// Each structure material index's Halo 1 type
    /// (`h1_contract::physics::h2_materials`), `None` unmapped.
    pub materials: &'a [Option<u16>],
    /// The breakable mask (bit set: the surface stands), `None` for a
    /// structure with no broken surfaces.
    pub intact: Option<&'a [u32]>,
    pub world_bounds: ([f32; 3], [f32; 3]),
    /// The vehicle floor and ceiling, 0 for none ([`World::vehicle_limits`]).
    pub vehicle_limits: (f32, f32),
    features: Features,
    error: Cell<Option<Error>>,
}

impl<'a, G: GuestRead> Structure<'a, G> {
    pub fn new(
        bsp: &'a Bsp,
        g: &'a G,
        structure: u32,
        leaf_clusters: &'a [i16],
        materials: &'a [Option<u16>],
        world_bounds: ([f32; 3], [f32; 3]),
    ) -> Self {
        Structure {
            bsp,
            g,
            structure,
            leaf_clusters,
            materials,
            intact: None,
            world_bounds,
            vehicle_limits: (0.0, 0.0),
            features: Features::default(),
            error: Cell::new(None),
        }
    }

    fn geometry(&self) -> Geometry<'_, G> {
        Geometry { bsp: self.bsp, g: self.g }
    }

    /// The last query's error, once.
    pub fn take_error(&self) -> Option<Error> {
        self.error.take()
    }

    /// The features the last [`World::gather`] built.
    pub fn features(&self) -> &Features {
        &self.features
    }

    fn fail<T>(&self, e: impl Into<Error>) -> Option<T> {
        self.error.set(Some(e.into()));
        None
    }

    /// The Halo 1 type of a structure material index; an unmapped one is a
    /// named gap and answers no type.
    fn material(&self, index: u16) -> Option<u16> {
        match self.materials.get(usize::from(index)).copied().flatten() {
            Some(t) => Some(t),
            None => self.fail(Error::Gap("a structure material with no Halo 1 type")),
        }
    }

    /// Gather and build without the trait's error swallowing.
    pub fn try_gather(&mut self, point: [f32; 3], radius: f32) -> Result<bool, Error> {
        let walk = (f64::from(radius) + f64::from(GATHER_EPSILON)) as f32;
        let geo = self.geometry();
        let gathered = in_sphere(&geo, point, walk, self.intact)?;
        let built = features::build(&geo, &gathered, radius, 0.0)?;
        self.features = built;
        let f = &self.features;
        Ok(!(f.spheres.is_empty() && f.cylinders.is_empty() && f.prisms.is_empty()))
    }

    /// The leaf and cluster at `point`, or an error.
    pub fn try_location(&self, point: [f32; 3]) -> Result<(u32, i16), Error> {
        if self.bsp.nodes.is_empty() {
            return Ok((u32::MAX, -1));
        }
        let leaf = self.bsp.point_to_leaf(0, point.map(f32::to_bits))?;
        if leaf == NONE {
            return Ok((u32::MAX, -1));
        }
        let cluster = self.leaf_clusters.get(leaf as usize).copied().ok_or(Error::Gap(
            "a structure leaf past the leaf cluster table",
        ))?;
        Ok((leaf, cluster))
    }
}

impl<G: GuestRead> World for Structure<'_, G> {
    fn ray(&self, origin: [f32; 3], delta: [f32; 3]) -> Option<Hit> {
        if self.bsp.nodes.is_empty() {
            return None;
        }
        let q = Segment {
            flags: FRONT_FACING,
            breakable_count: 0,
            mask: 0,
            start: origin.map(f32::to_bits),
            delta: delta.map(f32::to_bits),
            fraction: 1f32.to_bits(),
            listed: 0,
            prev_leaf: NONE,
            prev_kind: 0,
            plane: NONE,
        };
        let out = match self.bsp.vector_test(self.g, &q, 0, 0, 1f32.to_bits()) {
            Ok(o) => o,
            Err(b) => return self.fail(b),
        };
        let hit = out.hit?;
        let plane = match self.geometry().signed_plane(hit.plane as u16) {
            Ok(p) => p,
            Err(b) => return self.fail(b),
        };
        let t = f32::from_bits(hit.fraction);
        let point = std::array::from_fn(|i| (f64::from(origin[i]) + f64::from(delta[i]) * f64::from(t)) as f32);
        Some(Hit {
            t,
            point,
            surface: Surface {
                normal: [plane[0], plane[1], plane[2]],
                d: plane[3],
                material: self.material(hit.material),
            },
        })
    }

    fn gather(&mut self, point: [f32; 3], radius: f32) -> bool {
        match self.try_gather(point, radius) {
            Ok(any) => any,
            Err(e) => {
                self.features = Features::default();
                self.fail::<()>(e);
                false
            }
        }
    }

    fn test(&self, point: [f32; 3]) -> Option<Contact> {
        let c = features::test(&self.features, point)?;
        Some(Contact {
            depth: c.depth,
            surface: Surface {
                normal: [c.plane[0], c.plane[1], c.plane[2]],
                d: c.plane[3],
                material: self.material(c.header.material),
            },
            flags: c.header.flags,
        })
    }

    fn sweep(&self, origin: [f32; 3], delta: [f32; 3]) -> Option<Hit> {
        let s = features::sweep(&self.features, origin, delta);
        let (plane, header) = s.hit?;
        Some(Hit {
            t: s.t,
            point: s.point,
            surface: Surface {
                normal: [plane[0], plane[1], plane[2]],
                d: plane[3],
                material: self.material(header.material),
            },
        })
    }

    fn water_depth(&self, point: [f32; 3]) -> Option<f32> {
        let (_, cluster) = match self.try_location(point) {
            Ok(l) => l,
            Err(e) => return self.fail(e),
        };
        if cluster < 0 {
            return None;
        }
        match liquid::depth(self.g, self.structure, cluster as u32, point) {
            Ok(d) => d,
            Err(b) => self.fail(b),
        }
    }

    /// Halo 1 records the mass point's BSP leaf (`0x17a8b0`) and that
    /// leaf's cluster; here the Halo 2 structure's leaf and its cluster.
    fn location(&self, point: [f32; 3]) -> (u32, i16) {
        match self.try_location(point) {
            Ok(l) => l,
            Err(e) => {
                self.fail::<()>(e);
                (u32::MAX, -1)
            }
        }
    }

    fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        self.world_bounds
    }

    fn vehicle_limits(&self) -> (f32, f32) {
        self.vehicle_limits
    }
}
