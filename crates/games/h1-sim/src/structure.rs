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
//! | water depth | `0x58020` | the level's bodies of water under their waves ([`Structure::water`]), else `queries::liquid::depth` in the point's cluster |
//! | location | `0x17a8b0` and the leaf's cluster | `Bsp::point_to_leaf`, then the leaf's cluster |
//! | bounds | the scenario structure's bounds | given at construction |
//! | vehicle floor and ceiling | `sbsp +0x10`, `+0x14` through `0x39be58` | given after construction ([`Structure::vehicle_limits`]) |
//!
//! Every query is of the structure alone, but for the object under a biped's
//! feet ([`Structure::footing`]); other objects are Havok's. A query
//! the collision data cannot answer records a named [`Error`] the caller
//! takes with [`Structure::take_error`] and logs as a gap; the query
//! answers as if nothing were there.
use crate::features::{self, Error, Features};
use crate::instances::{Instances, Placement};
use crate::world::{Contact, Feature, Hit, ObjectInfo, RingEdge, Surface, World};
use sim_collision::bsp::NONE;
use sim_collision::queries::features::{Geometry, in_sphere};
use sim_collision::queries::liquid;
use sim_collision::{Bail, Bsp, GuestRead, Segment};
use sim_core::det::Fp;
use sim_objects::steps::Footing;
use std::cell::Cell;

/// `0x1f0f38`: what `0x171f10` adds to the radius for the BSP walk.
pub const GATHER_EPSILON: f32 = 0.0625;
/// Segment query bit 0: front-facing surfaces only.
const FRONT_FACING: u32 = 1;

// A valid imported plane or basis can have a nonzero component below
// 2^-63. Use the guest's masked, nearest-even SSE arithmetic for these
// operands. This World consumes values only, so PE can start sticky and
// ordinary operations still run on the host (sim_core::det::fast_env).
pub(crate) const QUERY_MXCSR: u32 = 0x1fa0;
const QUERY_CONTROL: u16 = 0x027f;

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
    /// The level's bodies of water and the game tick, as the host lends them
    /// ([`sim_objects::steps::StructureView::water`]).
    pub water: Option<(&'a sim_core::water::Bodies, u32)>,
    /// The object under the biped's feet, as the host found it
    /// ([`sim_objects::steps::StepHost::footing`]): one more surface for
    /// the biped's move to meet.
    pub footing: Option<Footing>,
    /// The radius of the last [`World::gather_move`].
    move_radius: f32,
    instances: std::rc::Rc<Instances>,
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
            water: None,
            footing: None,
            move_radius: 0.0,
            instances: Default::default(),
            features: Features::default(),
            error: Cell::new(None),
        }
    }

    pub(crate) fn include_instances(&mut self, generation: u64) {
        match Instances::cached(self.g, self.structure, generation) {
            Ok(set) => self.instances = set,
            Err(e) => self.error.set(Some(e.into())),
        }
    }

    /// The [`Structure::footing`]'s surface, met as a structure prism with
    /// no edges is (`0x85720`, `0x864c0`'s facing test).
    fn sweep_footing(&self, origin: [f32; 3], delta: [f32; 3]) -> Option<(Hit, Feature)> {
        let Footing { object, point: at, normal: n } = self.footing?;
        let d = n[0] * at[0] + n[1] * at[1] + n[2] * at[2];
        let (t, ..) = features::sweep_slab([n[0], n[1], n[2], d], self.move_radius, origin, delta)?;
        let out = d + self.move_radius;
        if !features::facing([n[0], n[1], n[2], out], delta) {
            return None;
        }
        let point = std::array::from_fn(|i| origin[i] + delta[i] * t);
        let hit = Hit { t, point, surface: Surface { normal: n, d: out, material: None } };
        Some((hit, Feature { owner: object, ..Feature::STRUCTURE }))
    }

    fn surface_geometry(&self, id: u32) -> Option<(Geometry<'_, G>, u32, Option<Placement>)> {
        let row = id >> 16;
        if row == 0 {
            return Some((self.geometry(), id, None));
        }
        if id == NONE {
            return None;
        }
        match self.instances.get(row as usize - 1, self.g, self.bsp) {
            Ok(Some((p, bsp))) => Some((Geometry { bsp, g: self.g }, id & 0xffff, Some(p))),
            Ok(None) => None,
            Err(e) => self.fail(e),
        }
    }

    fn geometry(&self) -> Geometry<'_, G> {
        Geometry {
            bsp: self.bsp,
            g: self.g,
        }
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

    /// A surface can explicitly have no material (e.g. the sky boundary
    /// in c10). Only a reference to a missing or unmapped row is a gap.
    fn material(&self, index: u16) -> Option<u16> {
        if index == u16::MAX {
            return None;
        }
        match self.materials.get(usize::from(index)).copied().flatten() {
            Some(t) => Some(t),
            None => self.fail(Error::Gap("a structure material with no Halo 1 type")),
        }
    }

    /// Gather and build without the trait's error swallowing.
    pub fn try_gather(&mut self, point: [f32; 3], radius: f32) -> Result<bool, Error> {
        self.gather_at(point, radius, radius, 0.)
    }

    fn gather_at(&mut self, point: [f32; 3], query: f32, radius: f32, height: f32) -> Result<bool, Error> {
        let walk = query + GATHER_EPSILON;
        let geo = self.geometry();
        let gathered = in_sphere(&geo, point, walk, self.intact)?;
        let mut built = features::build(&geo, &gathered, radius, height)?;
        for index in self.instances.nearby(point, walk) {
            let Some((p, bsp)) = self.instances.get(index, self.g, self.bsp)? else {
                continue;
            };
            let geo = Geometry { bsp, g: self.g };
            let (local, _) = p.local_ray(point, [0.; 3])?;
            let gathered = in_sphere(&geo, local, walk / p.scale, None)?;
            features::append(&geo, &gathered, radius, height, &mut built, Some(p))?;
        }
        self.features = built;
        let f = &self.features;
        Ok(!(f.spheres.is_empty() && f.cylinders.is_empty() && f.prisms.is_empty()))
    }

    /// The leaf and cluster at `point`, or an error.
    pub fn try_location(&self, point: [f32; 3]) -> Result<(u32, i16), Error> {
        if self.bsp.nodes.is_empty() {
            return Ok((u32::MAX, -1));
        }
        if !point.into_iter().all(f32::is_finite) {
            return Err(Bail::Float.into());
        }
        let point = point.map(f32::to_bits);
        let leaf = match self.bsp.point_to_leaf(0, point) {
            Err(Bail::Float) => self.bsp.point_result_with(&mut Fp::guest(QUERY_MXCSR), 0, point)?.leaf,
            result => result?,
        };
        if leaf == NONE {
            return Ok((u32::MAX, -1));
        }
        let cluster = self
            .leaf_clusters
            .get(leaf as usize)
            .copied()
            .ok_or(Error::Gap("a structure leaf past the leaf cluster table"))?;
        Ok((leaf, cluster))
    }
    fn ray_in(&self, bsp: &Bsp, placement: Option<Placement>, origin: [f32; 3], delta: [f32; 3]) -> Option<Hit> {
        if bsp.nodes.is_empty() {
            return None;
        }
        let (local, dir) = match placement {
            None => (origin, delta),
            Some(p) => match p.local_ray(origin, delta) {
                Ok(ray) => ray,
                Err(e) => return self.fail(e),
            },
        };
        let q = Segment {
            flags: FRONT_FACING,
            breakable_count: 0,
            mask: 0,
            start: local.map(f32::to_bits),
            delta: dir.map(f32::to_bits),
            fraction: 1f32.to_bits(),
            listed: 0,
            prev_leaf: NONE,
            prev_kind: 0,
            plane: NONE,
        };
        if !local.into_iter().chain(dir).all(f32::is_finite) {
            return self.fail(Bail::Float);
        }
        let result = match bsp.vector_test(self.g, &q, 0, 0, 1f32.to_bits()) {
            Err(Bail::Float) => bsp.vector_test_under(QUERY_MXCSR, QUERY_CONTROL, self.g, &q, 0, 0, 1f32.to_bits()),
            result => result,
        };
        let out = match result {
            Ok(o) => o,
            Err(b) => return self.fail(b),
        };
        let hit = out.hit?;
        let plane = match (Geometry { bsp, g: self.g }).signed_plane(hit.plane as u16) {
            Ok(p) => p,
            Err(b) => return self.fail(b),
        };
        let plane = if let Some(p) = placement {
            match p.plane(plane) {
                Ok(world) => world,
                Err(e) => return self.fail(e),
            }
        } else {
            plane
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
}

impl<G: GuestRead> World for Structure<'_, G> {
    fn ray(&self, origin: [f32; 3], delta: [f32; 3]) -> Option<Hit> {
        let mut best = self.ray_in(self.bsp, None, origin, delta);
        let center = std::array::from_fn(|i| origin[i] + delta[i] * 0.5);
        let radius = delta.iter().map(|d| d * d).sum::<f32>().sqrt() * 0.5;
        for index in self.instances.nearby(center, radius) {
            match self.instances.get(index, self.g, self.bsp) {
                Ok(Some((p, bsp))) => {
                    if let Some(hit) = self.ray_in(bsp, Some(p), origin, delta) {
                        if best.as_ref().is_none_or(|h| hit.t < h.t) {
                            best = Some(hit);
                        }
                    }
                }
                Ok(None) => (),
                Err(e) => self.error.set(Some(e.into())),
            }
        }
        best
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

    /// `0x171f10` with its own radii: the walk reaches `query` (plus the
    /// gather's epsilon), the features take `radius` and `height`. The
    /// `flags` pick object kinds too; objects are Havok's, so beside the
    /// structure's features there is only the [`Structure::footing`].
    fn gather_move(&mut self, _flags: u32, center: [f32; 3], query: f32, radius: f32, height: f32) -> bool {
        self.move_radius = radius;
        match self.gather_at(center, query, radius, height) {
            Ok(any) => any || self.footing.is_some(),
            Err(e) => {
                self.features = Features::default();
                self.fail::<()>(e);
                false
            }
        }
    }

    fn sweep_feature(&self, origin: [f32; 3], delta: [f32; 3]) -> Option<(Hit, Feature)> {
        let s = features::sweep(&self.features, origin, delta);
        if let Some(found) = self.sweep_footing(origin, delta) {
            if s.hit.is_none() || found.0.t < s.t {
                return Some(found);
            }
        }
        let (plane, header) = s.hit?;
        let hit = Hit {
            t: s.t,
            point: s.point,
            surface: Surface {
                normal: [plane[0], plane[1], plane[2]],
                d: plane[3],
                material: self.material(header.material),
            },
        };
        let feature = Feature {
            owner: header.owner,
            surface: header.surface,
            flags: header.flags,
            breakable: header.breakable,
            material: header.material,
        };
        Some((hit, feature))
    }

    fn surface_plane(&self, surface: u32) -> Option<[f32; 4]> {
        let (geo, surface, placement) = self.surface_geometry(surface)?;
        let row = geo.surface(surface).ok()?;
        match geo
            .signed_plane(row.plane)
            .and_then(|plane| placement.map_or(Ok(plane), |p| p.plane(plane)))
        {
            Ok(p) => Some(p),
            Err(b) => self.fail(b),
        }
    }

    /// `0x49e90` to `0x4a0e0`'s walk: from the first edge, the side whose
    /// right surface is `surface` takes the reverse edge, else the forward.
    fn surface_ring(&self, surface: u32) -> Option<Vec<RingEdge>> {
        let (geo, surface, placement) = self.surface_geometry(surface)?;
        let first = geo.surface(surface).ok()?.first_edge;
        let none = |s: u16| if s == u16::MAX { u32::MAX } else { u32::from(s) };
        let mut out = Vec::new();
        let mut e = first;
        let mut read = || -> Result<Vec<RingEdge>, Error> {
            loop {
                let edge = geo.edge(e)?;
                let right = none(edge.surface[1]) == surface;
                let other = none(edge.surface[usize::from(!right)]);
                let (other_flags, other_plane) = if other == u32::MAX {
                    (0, [0.0; 4])
                } else {
                    let row = geo.surface(other)?;
                    (row.flags, geo.signed_plane(row.plane)?)
                };
                let v0 = geo.vertex(u32::from(edge.vertex[0]))?.point;
                let v1 = geo.vertex(u32::from(edge.vertex[1]))?.point;
                let mut row = RingEdge {
                    v0,
                    v1,
                    other,
                    other_flags,
                    other_plane,
                };
                if let Some(p) = placement {
                    row.v0 = p.point(v0);
                    row.v1 = p.point(v1);
                    if other != NONE {
                        row.other = p.surface(other);
                        row.other_plane = p.plane(other_plane)?;
                    }
                }
                out.push(row);
                e = u32::from(edge.next[usize::from(right)]);
                if e == first {
                    return Ok(std::mem::take(&mut out));
                }
                if out.len() > 4096 {
                    return Err(Error::Gap("a structure surface's edge ring does not close"));
                }
            }
        };
        match read() {
            Ok(ring) => Some(ring),
            Err(err) => self.fail(err),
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
        let waves = self.water.and_then(|(bodies, tick)| bodies.sample_under(point, tick));
        if let Some(surface) = waves {
            return Some(surface.height - point[2]);
        }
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

    /// The structure holds no objects (they are Havok's), so no record it
    /// answers names an owner but the [`Structure::footing`], which is ground
    /// and neither ridden nor bumped. Asked for another, the query is the gap
    /// [`NO_OBJECTS`] and answers none.
    fn object(&self, owner: u32) -> Option<ObjectInfo> {
        if owner == u32::MAX || self.footing.is_some_and(|f| f.object == owner) {
            return None;
        }
        self.fail(Error::Gap(NO_OBJECTS))
    }
}

/// The gap of an object owner asked of the structure-only world: the
/// biped's ride (`0x4a7dd`) and bump (`0x4b720`) on an object.
pub const NO_OBJECTS: &str = "an object under a Halo 1 biped (the structure world holds no objects)";

#[cfg(test)]
mod tests {
    use super::*;
    use sim_collision::synth::{Builder, CONSTS, Image, SOLID, leaf, surface};

    fn floor_with_material(material: u16) -> Builder {
        let mut floor = Builder::default();
        floor.planes.push([0., 0., 1., 0.]);
        floor.nodes.push((0, SOLID, leaf(0)));
        floor.leaves.push((0, 1, 0));
        floor.refs.push((0, 0));
        floor.nodes_2d.push(([0., 0., -1.], [surface(0); 2]));
        let points = [[-4., -4., 0.], [4., -4., 0.], [4., 4., 0.], [-4., 4., 0.]];
        let first = floor.ring(0, &points, false);
        floor.surfaces.push((0, first, 0, 0, material));
        floor
    }

    #[test]
    fn a_tiny_finite_plane_component_still_locates_and_stops_the_body() {
        let mut floor = floor_with_material(0);
        floor.planes[0][1] = -4.758947e-22;
        let mut g = Image::new(0x1000, 0x5000);
        floor.write(0x1000, |at, bytes| g.put(at, bytes));
        let bsp = Bsp::decode(&g, 0x1000, Bsp::read_header(&g, 0x1000).unwrap(), &CONSTS).unwrap();
        let world = Structure::new(&bsp, &g, 0, &[4], &[Some(7)], ([-10.; 3], [10.; 3]));
        let start = [0., 0., 0.25];
        assert_eq!(bsp.point_to_leaf(0, start.map(f32::to_bits)), Err(Bail::Float));
        assert_eq!(world.try_location(start).unwrap(), (0, 4));
        let hit = world.ray(start, [0., 0., -0.5]).unwrap();
        assert_eq!(hit.t, 0.5);
        assert_eq!(hit.surface.normal, [0., -4.758947e-22, 1.]);
        assert_eq!(world.take_error(), None);

        assert!(world.ray(start, [0., 0., f32::NAN]).is_none());
        assert_eq!(world.take_error(), Some(Error::Collision(Bail::Float)));
        assert_eq!(world.try_location([f32::INFINITY; 3]), Err(Error::Collision(Bail::Float)));
    }

    #[test]
    fn a_surface_without_a_material_still_blocks_rays_and_sweeps() {
        let floor = floor_with_material(u16::MAX);
        let mut g = Image::new(0x1000, 0x5000);
        floor.write(0x1000, |at, bytes| g.put(at, bytes));
        let bsp = Bsp::decode(&g, 0x1000, Bsp::read_header(&g, 0x1000).unwrap(), &CONSTS).unwrap();
        let mut world = Structure::new(&bsp, &g, 0, &[0], &[None], ([-10.; 3], [10.; 3]));
        let origin = [0., 0., 0.2];
        let down = [0., 0., -0.5];
        assert_eq!(world.ray(origin, down).unwrap().surface.material, None);
        assert!(world.gather_move(0, origin, 0.5, 0.1, 0.4));
        let (hit, feature) = world.sweep_feature(origin, down).unwrap();
        assert_eq!(hit.surface.material, None);
        assert_eq!(feature.material, u16::MAX);
        assert_eq!(world.take_error(), None);

        for index in [0, 1] {
            assert_eq!(world.material(index), None);
            assert_eq!(world.take_error(), Some(Error::Gap("a structure material with no Halo 1 type")));
        }
    }

    #[test]
    fn a_placed_floor_above_the_main_bsp_stops_a_falling_biped() {
        let floor = floor_with_material(0);
        let mut g = Image::new(0x1000, 0x5000);
        floor.write(0x1000, |at, bytes| g.put(at, bytes));
        let bsp = Bsp::decode(&g, 0x1000, Bsp::read_header(&g, 0x1000).unwrap(), &CONSTS).unwrap();
        let structure = 0x2000;
        g.word(structure + 0x138, 1);
        g.word(structure + 0x13c, 0x3000);
        floor.write(0x3070, |at, bytes| g.put(at, bytes));
        g.word(structure + 0x140, 1);
        g.word(structure + 0x144, 0x4000);
        for off in [0, 4, 20, 36] {
            g.float(0x4000 + off, 1.);
        }
        g.float(0x4030, 3.);
        g.float(0x4044, 3.);
        g.float(0x4048, 6.);
        struct Sea;
        impl sim_core::water::WaveSurfaces for Sea {
            fn sample(&self, _: [f32; 3], _: u32) -> Option<sim_core::water::Sample> {
                Some(sim_core::water::Sample { height: 2., normal: [0., 0., 1.], flow: [0.; 3] })
            }
        }
        let sea = sim_core::water::Bodies::default();
        sea.register(std::sync::Arc::new(Sea));
        let mut world = Structure::new(&bsp, &g, structure, &[0], &[Some(7)], ([-10.; 3], [10.; 3]));
        let origin = [0., 0., 3.2];
        let down = [0., 0., -0.5];
        assert!(world.ray(origin, down).is_none());
        world.include_instances(0);
        let hit = world.ray(origin, down).unwrap();
        assert_eq!(hit.point, [0., 0., 3.]);
        assert_eq!(hit.surface.material, Some(7));
        // The water the host lends is read at its height; over it and with
        // none lent, the structure's own answers (this one has none).
        world.water = Some((&sea, 0));
        assert_eq!(world.water_depth([0., 0., 0.5]), Some(1.5));
        world.water = None;
        assert!(world.gather_move(0, origin, 0.5, 0.1, 0.4));
        let (hit, feature) = world.sweep_feature(origin, down).unwrap();
        assert!((hit.point[2] - 3.1).abs() < 1e-5);
        assert_eq!(feature.surface, 1 << 16);
        assert_eq!(world.surface_plane(feature.surface).unwrap(), [0., 0., 1., 3.]);
        // A crate on that floor holds the biped first, and is ground it has
        // no structure surface for.
        world.footing = Some(Footing { object: 9, point: [0., 0., 3.05], normal: [0., 0., 1.] });
        assert!(world.gather_move(0, origin, 0.5, 0.1, 0.4));
        let (hit, crate_top) = world.sweep_feature(origin, down).unwrap();
        assert!((hit.point[2] - 3.15).abs() < 1e-5);
        assert_eq!((crate_top.owner, crate_top.surface), (9, u32::MAX));
        assert!(world.object(9).is_none() && world.take_error().is_none(), "standing on it is no gap");
        assert!(world.sweep_feature(origin, [0., 0., 0.5]).is_none(), "a jump leaves it");
        // With no structure near at all it still holds.
        let high = [0., 0., 9.];
        world.footing = Some(Footing { object: 9, point: [0., 0., 8.9], normal: [0., 0., 1.] });
        assert!(world.gather_move(0, high, 0.2, 0.1, 0.4));
        assert!(world.sweep_feature(high, [0., 0., -0.01]).is_some());
        world.footing = None;
        assert!(world.gather_move(0, origin, 0.5, 0.1, 0.4));
        let ring = world.surface_ring(feature.surface).unwrap();
        assert_eq!(ring.len(), 4);
        assert!(ring.iter().all(|e| e.v0[2] == 3. && e.v1[2] == 3.));
        assert_eq!(world.take_error(), None);
    }
}
