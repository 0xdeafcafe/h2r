//! The structure queries the Halo 1 step asks (docs/games/h1/physics.md,
//! "Collision queries"): the trait the game implements over `sim-collision`
//! and the oracle and the unit tests implement over an analytic world.
//!
//! Every query is of the structure alone: object contacts are Havok's.

/// A surface a query found: the plane `normal . x = d` and the Halo 1
/// material type of the surface, `None` for one with none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub normal: [f32; 3],
    pub d: f32,
    pub material: Option<u16>,
}

/// A ray's first crossing ([`World::ray`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Where along the displacement, in `[0, 1]`.
    pub t: f32,
    pub point: [f32; 3],
    pub surface: Surface,
}

/// A point tested against the gathered features ([`World::test`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// How far a sphere of the gathered radius at the point sinks into the
    /// surface; positive when it overlaps.
    pub depth: f32,
    pub surface: Surface,
    /// The feature's flag byte (`0x86720`'s answer `+0x28`); bit 3 makes
    /// the surface count as an object's (`0x82380`).
    pub flags: u8,
}

/// The structure, as the Halo 1 routines see it.
pub trait World {
    /// Halo 1's ray with material (`0x1721b0`): the first front-to-back
    /// crossing of a structure surface by `origin + t * delta`, `t` in
    /// `[0, 1]`.
    fn ray(&self, origin: [f32; 3], delta: [f32; 3]) -> Option<Hit>;
    /// Collision features in a sphere (`0x171f10`): gathers the structure
    /// surfaces within `radius` of `point` for [`World::test`]; whether
    /// there are any.
    fn gather(&mut self, point: [f32; 3], radius: f32) -> bool;
    /// A point against the gathered features (`0x86720`).
    fn test(&self, point: [f32; 3]) -> Option<Contact>;
    /// The sphere of the gathered radius moved from `origin` by `delta`
    /// against the gathered features (`0x864c0`): the first surface it
    /// meets moving into it, `t` in `[0, 1]`, the centre then and the
    /// surface's plane pushed out by the radius; `None` when it meets none
    /// (`0x864c0` then answers `t` 1 at `origin + delta`).
    fn sweep(&self, origin: [f32; 3], delta: [f32; 3]) -> Option<Hit>;
    /// How far `point` is below the water plane of its cluster
    /// (`0x58020`), `None` where there is no water.
    fn water_depth(&self, point: [f32; 3]) -> Option<f32>;
    /// The structure BSP leaf at `point` and its cluster (`0x17a8b0`, then
    /// the leaf's cluster word), which `0x83970` records for each mass
    /// point; `(u32::MAX, -1)` outside the structure.
    fn location(&self, point: [f32; 3]) -> (u32, i16);
    /// The structure's world bounds, lower then upper corner.
    fn bounds(&self) -> ([f32; 3], [f32; 3]);
    /// The structure's vehicle floor and ceiling (Halo 1's `sbsp +0x10`
    /// and `+0x14`, which the vehicle update reads through the cell
    /// `0x39be58` for the two flying types, `0x39a7a`); 0 for none.
    fn vehicle_limits(&self) -> (f32, f32) {
        (0.0, 0.0)
    }
}

/// An analytic world: one ground plane, and a water plane above it or
/// none. The oracle's answers (`tests/oracle/world.rs`) are this world's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub normal: [f32; 3],
    pub d: f32,
    /// The water surface's height, if there is water.
    pub water: Option<f32>,
    /// The radius of the last gather.
    radius: f32,
}

impl Plane {
    /// The ground at height `z`, with no water.
    pub fn ground(z: f32) -> Self {
        Plane { normal: [0.0, 0.0, 1.0], d: z, water: None, radius: 0.0 }
    }

    fn height(&self, p: [f32; 3]) -> f32 {
        self.normal[0] * p[0] + self.normal[1] * p[1] + self.normal[2] * p[2] - self.d
    }

    fn surface(&self) -> Surface {
        Surface { normal: self.normal, d: self.d, material: None }
    }
}

impl World for Plane {
    fn ray(&self, origin: [f32; 3], delta: [f32; 3]) -> Option<Hit> {
        let h0 = self.height(origin);
        let far = [origin[0] + delta[0], origin[1] + delta[1], origin[2] + delta[2]];
        let h1 = self.height(far);
        if !(h0 >= 0.0 && h1 < 0.0) {
            return None;
        }
        let t = h0 / (h0 - h1);
        let point = [origin[0] + delta[0] * t, origin[1] + delta[1] * t, origin[2] + delta[2] * t];
        Some(Hit { t, point, surface: self.surface() })
    }

    fn gather(&mut self, point: [f32; 3], radius: f32) -> bool {
        self.radius = radius;
        radius - self.height(point) > 0.0
    }

    fn test(&self, point: [f32; 3]) -> Option<Contact> {
        Some(Contact { depth: self.radius - self.height(point), surface: self.surface(), flags: 0 })
    }

    /// The slab of the gathered radius over the plane, as `0x85720` sweeps
    /// a prism with no edges, and `0x864c0`'s facing test.
    fn sweep(&self, origin: [f32; 3], delta: [f32; 3]) -> Option<Hit> {
        let plane = [self.normal[0], self.normal[1], self.normal[2], self.d];
        let (t, ..) = crate::features::sweep_slab(plane, self.radius, origin, delta)?;
        let out = [plane[0], plane[1], plane[2], (f64::from(self.d) + f64::from(self.radius)) as f32];
        if !crate::features::facing(out, delta) {
            return None;
        }
        let tt = f64::from(t);
        let point = std::array::from_fn(|i| (tt * f64::from(delta[i]) + f64::from(origin[i])) as f32);
        Some(Hit { t, point, surface: Surface { normal: self.normal, d: out[3], material: None } })
    }

    fn water_depth(&self, point: [f32; 3]) -> Option<f32> {
        self.water.map(|w| w - point[2])
    }

    fn location(&self, _point: [f32; 3]) -> (u32, i16) {
        // No structure BSP: the oracle answers the leaf routine with -1.
        (u32::MAX, -1)
    }

    fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        ([f32::MIN; 3], [f32::MAX; 3])
    }
}
