//! The object sample `0x000d1850` and every function under it but the
//! sampler, in Rust (docs/engine/sim-bridge/sim-render-split.md, "6. Render scratch
//! and stamps", the tick's record).
//!
//! | Guest | Here | Does |
//! |---|---|---|
//! | `0x000d1850` | [`sample`] | the object's lighting at its centre: the directions' samples, then the sky's for the kinds that take it; AL true when one succeeded |
//! | `0x000d2a50` | [`Run::directions`] | one or five rays from the centre, the first that hits sampled by `0x000d1e10` ([`super::sample`]) |
//! | `0x0014af40` | [`ray`] | a ray through entry J (`0x001697c0`) with up to three restarts, its hit resolved to a lightmap triangle |
//! | `0x0014ac60` | [`ray`] (`structure_hit`) | a structure or instance hit: the triangle under the hit and its barycentric weights |
//! | `0x0014a8e0` | `model_hit` | an object hit on a render model with lighting blocks: the section of the hit's region and permutation, the triangle under the hit in the node's space and its weights |
//! | `0x001efb40`, `0x001efd80`, `0x0023ac30` | `model_hit` (`parts`, `collision_bsp`, `vertex`) | an object's model, collision model, permutations and nodes; a hit's collision BSP; a vertex's position and node by its block's kind |
//! | `0x000d1a30` | [`sky`] | the sky's lights blended into a colour and a direction, the colour the fallback when the sky is occluded |
//! | `0x000e5670`, `0x000bf9a0` | [`Run::unit_kind`], [`Run::model_lighting`] | a biped's byte `+0x3dc`; a model's render model with lighting blocks |
//!
//! The guest's frames sit at the addresses the guest's calls give them,
//! below the caller's ESP: entry J reads and writes its start, delta and
//! record through pointers, and `0x0014ac60` reads a flag and three
//! vertices its frame may not have set, so they are guest memory here
//! too; so are `0x0014a8e0`'s locals, which the same caller's later
//! `0x0014ac60` frame overlaps. Everything else is Rust state. SSE
//! operations run under the caller's MXCSR ([`Sse`]) and x87 ones under
//! its control word ([`X87`]).
use super::store::Store;
use super::view::{View, is_token};
use crate::light_constants::{Error, Fpu, Sse, X87};
use crate::sim_native::Memory;
use runtime::{CpuAbi, GuestFault};

mod footprint;
mod model_hit;
mod ray;
mod sky;
#[cfg(test)]
mod tests;
pub mod trace;

pub use ray::ray;
pub use sky::sky;

pub(crate) const OBJECTS: u32 = 0x004e_0300;
pub(crate) const TAGS: u32 = 0x004e_3b44;
const LIGHTMAP: u32 = 0x004e_0344;
pub(crate) const BSP: u32 = 0x004e_0348;
/// `[0x0045dc70]`: how far below the centre each direction's ray starts.
const PROBE: u32 = 0x0045_dc70;
/// Five directions of 12 bytes (`0x000d2a62`), and the one (`0x000d2a79`).
const FIVE: u32 = 0x0044_06f0;
const ONE_DIRECTION: u32 = 0x0044_06e4;
pub(crate) const NONE: u32 = u32::MAX;

/// Return addresses the guest's calls push, written where they would be.
pub(crate) mod ret {
    pub const DIRECTIONS: u32 = 0x000d_1915;
    pub const SKY: u32 = 0x000d_19f8;
    pub const RAY: u32 = 0x000d_2b55;
    pub const QUERY: u32 = 0x0014_afeb;
    pub const STRUCTURE_QUERY: u32 = 0x0014_b07d;
    pub const STRUCTURE_HIT: u32 = 0x0014_b08c;
    pub const MODEL_HIT: u32 = 0x0014_b100;
    pub const SKY_QUERY: u32 = 0x000d_1c57;
}

/// Entry J with its six arguments at `esp + 4` and a return address at
/// `esp`: AL, the hit. [`collide`] is the simulation's.
pub trait Collide<M> {
    fn query(&mut self, g: &mut M, esp: u32) -> Result<bool, GuestFault>;
}

impl<M, F: FnMut(&mut M, u32) -> Result<bool, GuestFault>> Collide<M> for F {
    fn query(&mut self, g: &mut M, esp: u32) -> Result<bool, GuestFault> {
        self(g, esp)
    }
}

/// Entry J natively (`sim_collision::query::query`), under `cpu`'s float
/// state with ESP at `esp`. A declined plan is a named gap: the ray
/// answers no hit.
pub fn collide(cpu: &CpuAbi, g: &mut runtime::Guest, esp: u32) -> Result<bool, GuestFault> {
    use sim_collision::{WORLD, take_bail};
    use sim_collision_bridge::queries::query;
    let world: &sim_collision::CollisionWorld = &WORLD;
    let mut c = *cpu;
    c.esp = esp;
    world.observe_environment(sim_collision::Entry::Query, c.mxcsr, c.x87.control);
    let _ = take_bail();
    match query::query(&mut c, g, world)? {
        Some(_) => Ok(c.eax as u8 != 0),
        None => {
            let why = take_bail().map_or("declined", |(_, why)| why.name());
            // A named gap: the ray hits nothing.
            logging::gap!(Ok(false), "lightmap: the object sample's ray: collision query: {why}")
        }
    }
}

/// A float operation the port stops on, or the memory fault it hit.
pub(crate) fn fp<T>(r: Result<T, Error>) -> Result<T, GuestFault> {
    r.map_err(|e| match e {
        Error::Memory(f) => GuestFault {
            addr: f.addr,
            len: f.len as usize,
            access: if f.write {
                runtime::guest::Access::Write
            } else {
                runtime::guest::Access::Read
            },
            reason: runtime::guest::FaultReason::Unmapped,
        },
        e => unimplemented!("lightmap: the object sample's float operation stopped: {e:?}"),
    })
}

/// One call tree's state: guest memory, the store over it for reads, the
/// float state and entry J.
pub struct Run<'a, M: Memory, J: Collide<M>> {
    pub g: &'a mut M,
    pub store: &'a Store,
    pub(crate) sse: Sse,
    pub(crate) control: u16,
    pub j: J,
}

impl<'a, M: Memory, J: Collide<M>> Run<'a, M, J> {
    pub fn new(g: &'a mut M, store: &'a Store, fpu: Fpu, j: J) -> Self {
        Self {
            g,
            store,
            sse: Sse { mxcsr: fpu.mxcsr },
            control: fpu.x87_control,
            j,
        }
    }

    fn view(&self) -> View<'_, M> {
        View::new(&*self.g, self.store)
    }
    pub(crate) fn u8(&self, a: u32) -> Result<u8, GuestFault> {
        self.view().u8(a)
    }
    pub(crate) fn u16(&self, a: u32) -> Result<u16, GuestFault> {
        self.view().u16(a)
    }
    /// `movsx r32, word`.
    pub(crate) fn i16(&self, a: u32) -> Result<u32, GuestFault> {
        Ok(self.u16(a)? as i16 as i32 as u32)
    }
    pub(crate) fn u32(&self, a: u32) -> Result<u32, GuestFault> {
        self.view().u32(a)
    }
    pub(crate) fn vec3(&self, a: u32) -> Result<[u32; 3], GuestFault> {
        Ok([self.u32(a)?, self.u32(a.wrapping_add(4))?, self.u32(a.wrapping_add(8))?])
    }
    pub(crate) fn set_u8(&mut self, a: u32, v: u8) -> Result<(), GuestFault> {
        self.g.set_u8(a, v)
    }
    pub(crate) fn set_u16(&mut self, a: u32, v: u16) -> Result<(), GuestFault> {
        self.g.set_u16(a, v)
    }
    pub(crate) fn set_u32(&mut self, a: u32, v: u32) -> Result<(), GuestFault> {
        self.g.set_u32(a, v)
    }
    pub(crate) fn set_vec3(&mut self, a: u32, v: [u32; 3]) -> Result<(), GuestFault> {
        for (i, w) in v.into_iter().enumerate() {
            self.set_u32(a.wrapping_add(4 * i as u32), w)?;
        }
        Ok(())
    }
    pub(crate) fn mul(&mut self, a: u32, b: u32) -> Result<u32, GuestFault> {
        fp(self.sse.mul(a, b))
    }
    pub(crate) fn add(&mut self, a: u32, b: u32) -> Result<u32, GuestFault> {
        fp(self.sse.add(a, b))
    }
    pub(crate) fn sub(&mut self, a: u32, b: u32) -> Result<u32, GuestFault> {
        fp(self.sse.sub(a, b))
    }
    pub(crate) fn div(&mut self, a: u32, b: u32) -> Result<u32, GuestFault> {
        fp(self.sse.div(a, b))
    }
    /// `comiss a, b; ja`.
    pub(crate) fn above(&mut self, a: u32, b: u32) -> Result<bool, GuestFault> {
        fp(self.sse.above(a, b))
    }
    /// `comiss a, b; jb`.
    pub(crate) fn below(&mut self, a: u32, b: u32) -> Result<bool, GuestFault> {
        fp(self.sse.below(a, b))
    }
    pub(crate) fn x87(&self) -> X87 {
        X87::new(self.control)
    }

    /// The object's body: `[[OBJECTS] + 0x44] + (handle & 0xffff) * 12 + 8`.
    pub(crate) fn body(&self, object: u32) -> Result<u32, GuestFault> {
        let headers = self.u32(self.u32(OBJECTS)?.wrapping_add(0x44))?;
        self.u32(headers.wrapping_add((object & 0xffff) * 12 + 8))
    }

    /// A tag's address from its datum.
    pub(crate) fn tag(&self, datum: u32) -> Result<u32, GuestFault> {
        self.u32(self.u32(TAGS)?.wrapping_add(((datum & 0xffff) << 4) + 8))
    }

    /// The guard `0x000d1853`, `0x000d2a86` and `0x0014af6e` open with: a
    /// lightmap with groups, a structure, and the first group's bitmap
    /// set and built for this structure (its `+4` the structure's `+8`).
    pub(crate) fn lit(&self) -> Result<bool, GuestFault> {
        Ok(self.unlit()?.is_none())
    }

    /// Why [`Self::lit`] is false, `None` when it is true.
    pub(crate) fn unlit(&self) -> Result<Option<&'static str>, GuestFault> {
        let lightmap = self.u32(LIGHTMAP)?;
        if lightmap == 0 || (self.u32(lightmap.wrapping_add(0x80))? as i32) <= 0 {
            return Ok(Some("no lightmap, or one with no groups"));
        }
        let bsp = self.u32(BSP)?;
        if bsp == 0 {
            return Ok(Some("no structure"));
        }
        let group = self.u32(lightmap.wrapping_add(0x84))?;
        if self.u32(group.wrapping_add(0x1c))? == NONE {
            return Ok(Some("the lightmap group has no bitmap"));
        }
        if self.u32(group.wrapping_add(4))? != self.u32(bsp.wrapping_add(8))? {
            return Ok(Some("the lightmap group's checksum is not the structure's"));
        }
        Ok(None)
    }

    /// `0x000e5670(eax = object)`: the body's byte `+0x3dc`.
    pub fn unit_kind(&self, object: u32) -> Result<u8, GuestFault> {
        self.u8(self.body(object)?.wrapping_add(0x3dc))
    }

    /// `0x000bf9a0(ecx = object, render, collision)`: the object's model
    /// (definition `+0x38`); when it has a render model (`+4`) and a
    /// collision model (`+0xc`), both are stored and AL is whether the
    /// render model has lighting blocks (`+0x74` and `+0x7c` counts above
    /// 0). With no model or either -1 nothing is stored.
    pub fn model_lighting(&mut self, object: u32, render: u32, collision: u32) -> Result<bool, GuestFault> {
        let definition = self.tag(self.u32(self.body(object)?)?)?;
        let model = self.u32(definition.wrapping_add(0x38))?;
        if model == NONE {
            return Ok(false);
        }
        let model = self.tag(model)?;
        let render_model = self.u32(model.wrapping_add(4))?;
        if render_model == NONE || self.u32(model.wrapping_add(0xc))? == NONE {
            return Ok(false);
        }
        let blocks = self.tag(render_model)?;
        let lit = (self.u32(blocks.wrapping_add(0x74))? as i32) > 0 && (self.u32(blocks.wrapping_add(0x7c))? as i32) > 0;
        self.set_u32(render, render_model)?;
        let collision_model = self.u32(model.wrapping_add(0xc))?;
        self.set_u32(collision, collision_model)?;
        Ok(lit)
    }

    /// `0x000d1e10(args)` by the port, its stores outside its frame
    /// committed as the hook commits them ([`super::answer`]).
    fn sampler(&mut self, args: [u32; 4]) -> Result<u32, GuestFault> {
        let sampled = super::sample::sample(&self.view(), args)?;
        for (addr, bytes) in sampled.writes.iter().filter(|(a, _)| !is_token(*a)) {
            self.g.write_bytes(*addr, bytes, 1)?;
        }
        let out = args[1];
        let (light, albedo) = (self.u32(out.wrapping_add(0x10)).ok(), self.u32(out.wrapping_add(0xc)).ok());
        trace::ray(|r| {
            r.sampler = Some(sampled.eax);
            r.light = light;
            r.albedo = albedo;
        });
        Ok(sampled.eax)
    }

    /// `0x000d2a50` called at `entry` (its return address there), EBX
    /// `centre`; arguments the texture cache flags, the object, the ray's
    /// byte, the output and the direction table. EAX: 2 when no ray hit,
    /// else the last hit's `0x000d1e10` result; the loop stops at the
    /// first that is not 2.
    pub fn directions(
        &mut self,
        entry: u32,
        centre: u32,
        args: [u32; 5],
    ) -> Result<u32, GuestFault> {
        self.directions_at(entry, centre, args, None)
    }

    fn directions_at(
        &mut self,
        entry: u32,
        centre: u32,
        args: [u32; 5],
        point_override: Option<[u32; 3]>,
    ) -> Result<u32, GuestFault> {
        let [flags, object, byte, out, table] = args;
        let mut result = 2;
        let (mut direction, count) = if flags & 1 != 0 {
            (FIVE, 5)
        } else if flags & 4 != 0 {
            (table, 1)
        } else {
            (ONE_DIRECTION, 1)
        };
        if !self.lit()? {
            return Ok(result);
        }
        // The frame: the ray's start at -0x50, the J start at -0x44, the
        // hit at -0x38; the ray's call pushes four words below -0x60.
        let point = entry.wrapping_sub(0x50);
        let start = entry.wrapping_sub(0x44);
        let hit = entry.wrapping_sub(0x38);
        let ray_entry = entry.wrapping_sub(0x74);
        for _ in 0..count {
            if result != 2 {
                break;
            }
            let probe = self.u32(PROBE)?;
            let c = match point_override {
                Some(point) => point,
                None => self.vec3(centre)?,
            };
            let d = self.vec3(direction)?;
            let mut p = [0; 3];
            for i in 0..3 {
                let along = self.mul(d[i], probe)?;
                p[i] = self.sub(c[i], along)?;
            }
            self.set_vec3(point, p)?;
            for (i, w) in [ret::RAY, direction, object, 1, hit].into_iter().enumerate() {
                self.set_u32(ray_entry.wrapping_add(4 * i as u32), w)?;
            }
            trace::with(|t| t.rays.push(trace::Ray::default()));
            let resolved = ray(self, ray_entry, byte as u8, point, start, [direction, object, 1, hit])?;
            trace::ray(|r| r.resolved = resolved);
            if resolved {
                // The render's light may be taken at the object's centre
                // (`bundle::note_point`: Dynamic's sky visibility).
                super::bundle::note_point(Some(c.map(f32::from_bits)));
                let sampled = self.sampler([hit, out, flags, byte]);
                super::bundle::note_point(None);
                result = sampled?;
            }
            direction = direction.wrapping_add(12);
        }
        Ok(result)
    }
}

/// `0x000d1850` called at `entry` (its return address there), EDI
/// `object`, the arguments the ray's byte and the 0x14-byte output: AL,
/// true unless every sample it took failed (`0x000d1a13`: the failure
/// byte clear). With no lit structure it takes none and gives true.
pub fn sample<M: Memory, J: Collide<M>>(
    r: &mut Run<'_, M, J>,
    entry: u32,
    object: u32,
    args: [u32; 2],
) -> Result<bool, GuestFault> {
    sample_with_offsets(r, entry, object, args, &[])
}

pub(crate) fn sample_with_offsets<M: Memory, J: Collide<M>>(
    r: &mut Run<'_, M, J>,
    entry: u32,
    object: u32,
    args: [u32; 2],
    offsets: &[[f32; 3]],
) -> Result<bool, GuestFault> {
    trace::begin();
    let sampled = sample_traced(r, entry, object, args, offsets);
    trace::end(object, matches!(sampled, Ok(true)));
    sampled
}

fn sample_traced<M: Memory, J: Collide<M>>(
    r: &mut Run<'_, M, J>,
    entry: u32,
    object: u32,
    [byte, out]: [u32; 2],
    offsets: &[[f32; 3]],
) -> Result<bool, GuestFault> {
    let mut failed = false;
    let unlit = r.unlit()?;
    trace::with(|t| t.unlit = unlit);
    if unlit.is_some() {
        return Ok(!failed);
    }
    let body = r.body(object)?;
    let definition = r.tag(r.u32(body)?)?;
    let mut flags = 0;
    if r.u32(body.wrapping_add(4))? >> 13 & 1 != 0 {
        flags = 1;
    }
    if r.u8(definition.wrapping_add(2))? >> 1 & 1 != 0 {
        flags |= 1;
    }
    let centre = body.wrapping_add(0x30);
    // `sub esp, 8` and three pushes, then five arguments and the call.
    let frame = entry.wrapping_sub(8);
    let directions = frame.wrapping_sub(0x24);
    let args = |flags| [flags, object, byte, out, 0];
    push_args(r, directions, ret::DIRECTIONS, &args(flags))?;
    let first = r.directions(directions, centre, args(flags))?;
    if flags == 0 && !offsets.is_empty() {
        let radius = f32::from_bits(r.u32(body.wrapping_add(0x3c))?);
        if radius.is_finite() && radius > 0.0 {
            return footprint::sample(r, directions, centre, args(flags), first, radius, offsets);
        }
    }
    if !matches!(first, 1..=3) {
        return Ok(!failed);
    }
    failed = true;
    let mut last = first;
    if flags & 1 != 0 {
        // `0x000d1943`: again without bit 0; the failure byte stays set.
        push_args(r, directions, ret::DIRECTIONS, &args(flags & !1))?;
        last = r.directions(directions, centre, args(flags & !1))?;
    }
    if last == 3 {
        return Ok(!failed);
    }
    let kind = r.u16(definition)?;
    let takes_sky = match kind {
        1 => {
            let definition = r.tag(r.u32(r.body(object)?)?)?;
            let shift = r.u8(definition.wrapping_add(0x1f0))?;
            (1u32 << (shift & 31)) as u8 & 0x28 != 0
        }
        0 => r.unit_kind(object)? == 2,
        0xc => {
            let definition = r.tag(r.u32(r.body(object)?)?)?;
            r.u32(definition.wrapping_add(0xd4))? >> 4 & 1 != 0
        }
        _ => false,
    };
    if !takes_sky {
        return Ok(!failed);
    }
    let sky_entry = frame.wrapping_sub(0x1c);
    push_args(r, sky_entry, ret::SKY, &[object, centre, out])?;
    let lit_by_sky = sky(r, sky_entry, [object, centre, out])?;
    trace::with(|t| t.sky = Some(lit_by_sky));
    failed = matches!(lit_by_sky, 1..=3);
    Ok(!failed)
}

/// How far below the last start [`point`] starts again, and how often:
/// the single direction's ray is 10 units long (`[0x004406e4]`), so three
/// starts reach 28.5 units below the point.
const POINT_DROP: f32 = 9.5;
const POINT_STARTS: usize = 3;

/// Not retail: the lightmap's sample of the level's surface under the
/// world point `at`, for ground the game draws itself
/// ([`crate::render::ground_light`]). `0x000d2a50`'s single direction
/// (straight down) from `at`, as a record never sampled casts it: no
/// object ignored, the first sample's byte, so an unlit mesh gives its
/// defaults. The centre handed to the port is `at` plus the probe's step
/// along the direction, which the port takes off again, so the ray starts
/// at `at`. A start whose ray resolves nothing is tried again
/// [`POINT_DROP`] lower, [`POINT_STARTS`] starts in all. The frame sits
/// below `entry`: the 0x14-byte output, then the directions' call and its
/// own frames. The sampler's five output words, or `None` when no start
/// found a texel (`0x000d1e10`'s EAX not 0 or 3) or the structure is
/// unlit.
pub fn point<M: Memory, J: Collide<M>>(
    r: &mut Run<'_, M, J>,
    entry: u32,
    at: [f32; 3],
) -> Result<Option<[u32; 5]>, GuestFault> {
    let out = entry.wrapping_sub(0x14);
    let directions = out.wrapping_sub(0x18);
    let probe = f32::from_bits(r.u32(PROBE)?);
    let d = r.vec3(ONE_DIRECTION)?.map(f32::from_bits);
    let args = [0, NONE, 1, out, 0];
    for start in 0..POINT_STARTS {
        let from = [at[0], at[1], at[2] - POINT_DROP * start as f32];
        let centre: [u32; 3] = std::array::from_fn(|i| (from[i] + d[i] * probe).to_bits());
        push_args(r, directions, ret::DIRECTIONS, &args)?;
        let result = r.directions_at(directions, 0, args, Some(centre))?;
        if matches!(result, 0 | 3) {
            let mut words = [0u32; 5];
            for (i, w) in words.iter_mut().enumerate() {
                *w = r.u32(out.wrapping_add(4 * i as u32))?;
            }
            return Ok(Some(words));
        }
    }
    Ok(None)
}

/// A call's return address at `entry` and its arguments above.
pub fn push_args<M: Memory, J: Collide<M>>(
    r: &mut Run<'_, M, J>,
    entry: u32,
    ret: u32,
    args: &[u32],
) -> Result<(), GuestFault> {
    r.set_u32(entry, ret)?;
    for (i, a) in args.iter().enumerate() {
        r.set_u32(entry.wrapping_add(4 + 4 * i as u32), *a)?;
    }
    Ok(())
}
