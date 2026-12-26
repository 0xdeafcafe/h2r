//! Entry I's callbacks in Rust, chosen by the address each vtable slot
//! resolves to (docs/engine/sim-collision/collision-queries-entries.md, "Entry I").
//! [`call`] runs one [`GuestCall`] that [`super::CollectorCast::next`]
//! returns, with the registers and stack words it names, and gives back
//! the callee's EAX. No callback runs in the guest. A target with no port
//! is a named gap (`logging::gap!`, docs/runtime/switches.md `H2_GAPS`):
//! a child ray, convex cast or collector with no port is skipped as a miss
//! for that shape; any other slot is a `data` bail, which entry I's hook
//! logs as a gap and answers with no hit.
//!
//! | Slot | Target | Port |
//! |---|---|---|
//! | filter `vt[0]` | `0x002df8f0`, the group filter's ray interface | [`group_filter`] |
//! | collection `vt[+0x38]` (from the filter) | `0x0011ca70`, filter info 0 | [`group_filter`] |
//! | collection `vt[+0x38]` (from the filter) | `0x002fc1e0`, a list collection's element info | [`group_filter`] |
//! | collection `vt[+0x34]` | `0x002fc1d0`, a list collection's element (vtables `0x00455e00`, `0x00455fc0`) | [`list_child`] |
//! | collection `vt[+0x34]` | `0x001ef950`, the level (vtable `0x004560f8`) | [`level_child`]: key types 1, 2, 5 and filtered keys; 3 and 4 through `0x001ef070` ([`object_child`]); 6, a live hull's face (not retail); 7 on a wide map, a collidable's polygon ([`crate::mopp::wide_keys`]), every other type the empty shape |
//! | collection `vt[+0x34]` | `0x001ee4d0`, an object BSP (vtable `0x00456194`) | [`bsp_child`] |
//! | collection `vt[+0x34]` | `0x00244bb0`, instanced geometry (vtable `0x00459e0c`) | [`instance_child`] |
//! | child `vt[+0x24]` | `0x002df110`, the convex ray with a collector | [`convex_ray`] |
//! | child `vt[+0x24]` | `0x002dae30`, the empty shape (vtable `0x00456134`) | returns |
//! | child `vt[+0x24]` | `0x00244be0`, an instance key's shape (vtable `0x00459de4`) | [`instance_ray`] |
//! | child `vt[+0x24]` | `0x002deb20`, the transform shape (vtable `0x004553f0`) | [`transform_ray`] |
//! | child `vt[+0x24]` | `0x002fc0a0`, a shape wrapping one child | [`wrapper_ray`] |
//! | child `vt[+0x24]` | `0x002fe1c0`, the same wrapper with its child at `+0x10` (vtable `0x00455f30`) | [`wrapper_ray`] |
//! | child `vt[+0x24]` | `0x002df720`, a MOPP tree shape: entry I again | [`tree_ray`] |
//! | child `vt[+0x24]` | `0x002fbe90`, a shape collection's ray over every key (the list `0x00455e00`/`0x00455fc0`, the object BSP, the level) | [`collection_ray`] |
//! | child `vt[+0x24]` | `0x002fc980`, the 0xb0-byte `phmo` shape (type 5, vtables `0x00455e44`, `0x00456088`; in no retail map) | gap: skipped |
//! | collection `vt[+0x28]`, `vt[+0x2c]`, `vt[+0x30]` | the list's `0x002fc1a0`, `0x00099810`, `0x002fc1b0`; the object BSP's `0x001ee470`, `0x001ee490`, `0x001ee4a0` (the level's first key `0x001edf40` is an `int3`) | [`collection_ray`] |
//! | convex `vt[+0x20]` | `0x001edf50`, the structure polygon | [`polygon_cast`] |
//! | convex `vt[+0x20]` | `0x002fd5c0`, the convex vertices shape (vtables `0x00455d48`, `0x00456008`: a `phmo` polyhedron) | [`vertices_cast`] |
//! | convex `vt[+0x20]` | `0x002deda0`, the sphere (`0x00455418`, `0x004554c0`: a `phmo` sphere) | [`sphere_cast`] |
//! | convex `vt[+0x20]` | `0x002de1b0`, the capsule (`0x00455458`, `0x00455500`: a `phmo` pill) | [`capsule_cast`] |
//! | convex `vt[+0x20]` | `0x002fe550`, the box (`0x00455d88`, `0x00455ef0`: a `phmo` box) | [`box_cast`] |
//! | convex `vt[+0x20]` | `0x002fcc80`, the triangle (`0x00455e78`, `0x00456048`: a `phmo` triangle) | [`triangle_cast`] |
//! | convex `vt[+0x20]` | `0x002dbe90`, `hkConvexSweepShape` (`0x004122f0`) | its child's (`+0x30`), in [`convex_cast`] |
//! | convex `vt[+0x20]` | `0x0032131e`, `_purecall` of the abstract `hkConvexShape` (`0x00455388`) | refused (`data`) |
//! | collector `vt[0]` | `0x001829b0`, Halo's phantom ray collector (vtable `0x00453b88`) | [`phantom_collector`] |
//! | collector `vt[0]` | `0x00244c10`, entry E's instance collector (vtable `0x00459e48`) | [`instance_collector`] |
//!
//! SSE runs through [`Fp::guest`] under the guest's MXCSR, which gains the
//! flags it raises. The polygon's x87 length runs in the guest's precision
//! and declines (`float`) on an operand or result off the normal range;
//! its x87 status word is not modelled, as for the walk. The other convex
//! casts' x87 runs on [`X87`] under the guest's control word for any
//! operand, and its exception flags go to the status word. Stack scratch the
//! callees keep below the entry ESP (hit records, the polygon's projected
//! ring, the capsule's end sphere) is dead at I's return and stays in Rust; the shapes the children
//! build go into the buffer the walk passes, as retail's do. The shapes
//! that nest (the transform, the wrapper, the tree) keep their locals in
//! guest memory at retail's stack addresses below the callee's ESP
//! ([`GuestCall::esp`]), because the nested walk and its callbacks read
//! them there.
use super::CollectorCast;
use crate::glue::Memory;
use sim_collision::mopp::ray::Precision;
use crate::preflight::CollisionMemory;
use crate::queries::instance::{self, Query};
use sim_collision::{Bail, CollisionWorld, LiveEvent, data_bail, layout};
use sim_collision::wide_level::StructureGeo;
use guest_layout::entry::GuestCall;
use runtime::CpuAbi;
use sim_core::det::{Fp, St, X87};
use sim_core::math::{NodeMatrix, Vec3};
use sim_havok::mem::{Journal, Words};
use sim_havok::structure::{self, Args, Refusal};
use std::cmp::Ordering;

mod capsule;
mod shapes;
pub use capsule::{capsule_cast, capsule_cast_keyed, sphere_key};
pub use shapes::{box_cast, sphere_cast, sphere_ray, triangle_cast};

/// The addresses the slots resolve to, and the data they read.
pub mod target {
    pub const GROUP_FILTER: u32 = 0x002d_f8f0;
    pub const NO_FILTER_INFO: u32 = 0x0011_ca70;
    pub const LEVEL_CHILD: u32 = 0x001e_f950;
    pub const BSP_CHILD: u32 = 0x001e_e4d0;
    pub const INSTANCE_CHILD: u32 = 0x0024_4bb0;
    pub const CONVEX_RAY: u32 = 0x002d_f110;
    pub const EMPTY_RAY: u32 = 0x002d_ae30;
    pub const INSTANCE_RAY: u32 = 0x0024_4be0;
    pub const POLYGON_CAST: u32 = 0x001e_df50;
    /// The convex vertices shape's cast (vtables `0x00455d48`, `0x00456008`).
    pub const VERTICES_CAST: u32 = 0x002f_d5c0;
    /// The sphere's cast (Havok's vtable `0x00455418`, Halo's `0x004554c0`).
    pub const SPHERE_CAST: u32 = 0x002d_eda0;
    /// The capsule's cast (Havok's vtable `0x00455458`, Halo's pill `0x00455500`).
    pub const CAPSULE_CAST: u32 = 0x002d_e1b0;
    /// The box's cast (Havok's vtable `0x00455d88`, Halo's `0x00455ef0`).
    pub const BOX_CAST: u32 = 0x002f_e550;
    /// The triangle's cast (Havok's vtable `0x00455e78`, Halo's `0x00456048`).
    pub const TRIANGLE_CAST: u32 = 0x002f_cc80;
    /// `hkConvexSweepShape`'s cast (vtable `0x004122f0`): its child's.
    pub const SWEEP_CAST: u32 = 0x002d_be90;
    /// `_purecall`, `vt[+0x20]` of the abstract `hkConvexShape` (vtable
    /// `0x00455388`). Never a cast: retail ends the game with R6025.
    pub const PURE_CALL: u32 = 0x0032_131e;
    pub const PHANTOM_COLLECTOR: u32 = 0x0018_29b0;
    pub const TRANSFORM_RAY: u32 = 0x002d_eb20;
    pub const WRAPPER_RAY: u32 = 0x002f_c0a0;
    /// The wrapper's twin: its child is at `+0x10`, not `+0x0c`.
    pub const WRAPPER_RAY_AT_10: u32 = 0x002f_e1c0;
    /// A list collection's `vt[+0x34]` and `vt[+0x38]`: the hkArray at
    /// `+0x0c`, eight bytes an element (shape, filter info).
    pub const LIST_CHILD: u32 = 0x002f_c1d0;
    pub const LIST_INFO: u32 = 0x002f_c1e0;
    pub const TREE_RAY: u32 = 0x002d_f720;
    pub const INSTANCE_COLLECTOR: u32 = 0x0024_4c10;
    /// `hkShapeCollection`'s ray over every key (`vt[+0x24]` of the list,
    /// object BSP and level collections).
    pub const COLLECTION_RAY: u32 = 0x002f_be90;
    /// The list collection's key count, first key and next key.
    pub const LIST_COUNT: u32 = 0x002f_c1a0;
    pub const FIRST_KEY_ZERO: u32 = 0x0009_9810;
    pub const LIST_NEXT_KEY: u32 = 0x002f_c1b0;
    /// The object BSP collection's key count, first key and next key.
    pub const BSP_COUNT: u32 = 0x001e_e470;
    pub const BSP_FIRST_KEY: u32 = 0x001e_e490;
    pub const BSP_NEXT_KEY: u32 = 0x001e_e4a0;
}

/// Shapes and globals the ports read or write.
pub mod data {
    /// The empty shape `0x001ef950` builds for a key its filter rejects.
    pub const EMPTY_SHAPE: u32 = 0x0045_6134;
    /// Entry E's instance mark epoch; the marks are
    /// [`instance::MARK_BASE`].
    pub const INSTANCE_EPOCH: u32 = 0x004e_7c1c;
    /// The shape `0x00244bb0` builds for an instanced-geometry key.
    pub const INSTANCE_SHAPE: u32 = 0x0045_9de4;
    /// The transform shape `0x002de890` builds for a level key of type 2.
    pub const TRANSFORM_SHAPE: u32 = 0x0045_53f0;
    /// `0x00279740`: the tag cache starts at `TAG_BASE`; when the byte at
    /// `TAG_LOADED` is set it spans `[TAG_SIZE]` bytes.
    pub const TAG_BASE: u32 = 0x8006_1000;
    pub const TAG_LOADED: u32 = 0x0054_76f8;
    pub const TAG_SIZE: u32 = 0x0054_771c;
    /// The instance definitions' collision collection: `+0xb4` of a
    /// definition (stride `0xc8` at structure `+0x13c`), its child tree at
    /// `+0x40`.
    pub const DEFINITION_COLLECTION: u32 = 0xb4;
    pub const COLLECTION_TREE: u32 = 0x40;
    /// The active structure's collision BSP.
    pub const STRUCTURE_BSP: u32 = 0x004e_0340;
    /// The active structure.
    pub const STRUCTURE: u32 = 0x004e_0348;
    /// The breakable-surface bits and the active structure's index into them.
    pub const BREAKABLE_BITS: u32 = 0x004e_d280;
    pub const BREAKABLE_INDEX: u32 = 0x0046_86c4;
    /// Key types 3 and 4: the per-index object table and the object array.
    pub const KEY_OBJECTS: u32 = 0x0051_e9cc;
    pub const OBJECT_ARRAY: u32 = 0x004e_0300;
    /// The Havok monitor stream's head and end: a routine that times
    /// itself writes an entry while the head is below the end.
    pub const MONITOR_HEAD: u32 = sim_havok::penetration::MONITOR_HEAD;
    pub const MONITOR_END: u32 = sim_havok::penetration::MONITOR_END;
    /// The tag instance table: 16 bytes an entry, the tag's address at `+8`.
    pub const TAG_INSTANCES: u32 = 0x004e_3b44;
    /// `1.0`, `-1.0` and the length below which the normal stays unscaled.
    pub const ONE: u32 = 0x0045_dbc0;
    pub const NEG_ONE: u32 = 0x0045_dbcc;
    pub const MIN_LENGTH: u32 = 0x0045_dbdc;
    /// The projection rows, `(2 * axis + flip) * 6` bytes in: `u`, `v` as
    /// `i16`.
    pub const PROJECTION: u32 = 0x0044_0b94;
    /// `[1, 1, 1, 1]`, `100.0` and `[-0.0; 4]` (the sign mask), as the
    /// convex casts read them.
    pub const ONES: u32 = 0x0041_2420;
    pub const HUNDRED: u32 = 0x0041_2430;
    pub const SIGNS: u32 = 0x0041_24a0;
    /// The triangle cast's edge tolerance, `-1e-4`, times `|n|^2`.
    pub const EDGE_TOLERANCE: u32 = 0x0045_ddfc;
    /// The polygon cast's projected ring sits `0x40` below its entry ESP,
    /// eight bytes a vertex: a ninth would overwrite its return address.
    /// The port casts longer rings whole, up to `structure::MAX_RING`.
    pub const MAX_CAST_RING: u32 = 8;
}

/// The hit record a ray method fills (`+0` normal, `+0x10` key, `+0x14`
/// fraction), kept in Rust.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub normal: [u32; 4],
    pub key: u32,
    pub fraction: u32,
}

fn rd(g: &impl Memory, at: u32) -> Result<u32, Bail> {
    g.u32(at).map_err(|_| Bail::Fault)
}

fn rd_i16(g: &impl Memory, at: u32) -> Result<i32, Bail> {
    Ok(i32::from(g.u16(at).map_err(|_| Bail::Fault)? as i16))
}

fn rd3(g: &impl Memory, at: u32) -> Result<[u32; 3], Bail> {
    Ok([rd(g, at)?, rd(g, at.wrapping_add(4))?, rd(g, at.wrapping_add(8))?])
}

fn rd_u8(g: &impl Memory, at: u32) -> Result<u8, Bail> {
    g.u8(at).map_err(|_| Bail::Fault)
}

fn wr(g: &mut impl CollisionMemory, at: u32, v: &[u8]) -> Result<(), Bail> {
    if !g.writable(at, v.len() as u32) {
        return Err(Bail::Fault);
    }
    g.write_bytes(at, v, 1).map_err(|_| Bail::Fault)
}

fn wr32(g: &mut impl CollisionMemory, at: u32, v: u32) -> Result<(), Bail> {
    wr(g, at, &v.to_le_bytes())
}

/// The target of `this`'s vtable slot.
fn method(g: &impl Memory, this: u32, slot: u32) -> Result<u32, Bail> {
    rd(g, rd(g, this)?.wrapping_add(slot))
}

/// Run one callback. `cpu` brings the MXCSR, the x87 control word and
/// I's entry ESP and takes back the MXCSR and the x87 flags raised; the
/// return is the callee's EAX.
pub fn call(
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    cpu: &mut CpuAbi,
    c: &GuestCall,
) -> Result<u32, Bail> {
    let this = c.ecx.ok_or_else(|| data_bail("callback", format_args!("target {:#010x} has no ecx", c.target)))?;
    let arg = |k: usize| {
        c.args.get(k).copied().ok_or_else(|| data_bail("callback", format_args!("target {:#010x} has no argument {k} ({} given)", c.target, c.args.len())))
    };
    let mut fp = Fp::guest(cpu.mxcsr);
    let eax = match c.target {
        target::GROUP_FILTER => group_filter(g, this, arg(0)?, arg(1)?, arg(2)?, arg(3)?)?,
        target::LEVEL_CHILD => level_child_counted(g, world, &mut fp, arg(0)?, arg(1)?)?,
        target::BSP_CHILD => bsp_child(g, this, arg(0)?, arg(1)?, cpu.mxcsr)?,
        target::INSTANCE_CHILD => instance_child(g, this, arg(0)?, arg(1)?)?,
        target::LIST_CHILD => list_element(g, this, arg(0)?, 0)?,
        target::EMPTY_RAY
        | target::CONVEX_RAY
        | target::INSTANCE_RAY
        | target::TRANSFORM_RAY
        | target::WRAPPER_RAY
        | target::WRAPPER_RAY_AT_10
        | target::TREE_RAY
        | target::COLLECTION_RAY => {
            let call = RayCall {
                target: c.target,
                shape: this,
                eax: c.eax,
                input: arg(0)?,
                body: arg(1)?,
                collector: arg(2)?,
                esp: c.esp(cpu.esp),
            };
            shape_ray(g, world, cpu, &mut fp, &call)?
        }
        // A child ray has three arguments (input, body, collector): one
        // with no port is skipped by `shape_ray`'s gap.
        other if c.args.len() == 3 => {
            let call = RayCall {
                target: other,
                shape: this,
                eax: c.eax,
                input: arg(0)?,
                body: arg(1)?,
                collector: arg(2)?,
                esp: c.esp(cpu.esp),
            };
            shape_ray(g, world, cpu, &mut fp, &call)?
        }
        other => return Err(data_bail("callback", format_args!("target {other:#010x} has no port"))),
    };
    settle(cpu, &fp)?;
    Ok(eax)
}

/// The SSE flags `fp` raised into the CPU, or `float` when it met an
/// operation it does not model.
fn settle(cpu: &mut CpuAbi, fp: &Fp) -> Result<(), Bail> {
    if !fp.exact() {
        return Err(Bail::Float);
    }
    if let Some(m) = fp.mxcsr() {
        cpu.mxcsr = m;
    }
    Ok(())
}

/// A child's ray method (`vt[+0x24]`, `ret 0xc`): `shape` in ECX, the
/// input, body and collector on the stack, `esp` the callee's ESP at its
/// first instruction, `eax` the caller's EAX.
#[derive(Clone, Copy, Debug)]
pub struct RayCall {
    pub target: u32,
    pub shape: u32,
    pub eax: Option<u32>,
    pub input: u32,
    pub body: u32,
    pub collector: u32,
    pub esp: u32,
}

/// One child ray method by its address; the return is its EAX.
pub fn shape_ray(
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    cpu: &mut CpuAbi,
    fp: &mut Fp,
    c: &RayCall,
) -> Result<u32, Bail> {
    Ok(match c.target {
        // `ret 0xc`: EAX is what the caller left there.
        target::EMPTY_RAY => c.eax.unwrap_or(c.shape),
        target::CONVEX_RAY => {
            let precision = Precision::from_control(cpu.x87.control)?;
            convex_ray(g, world, cpu, fp, precision, c.shape, c.input, c.body, c.collector, c.esp)?
        }
        target::INSTANCE_RAY => instance_ray(g, world, cpu, fp, c.body, c.collector)?,
        target::TRANSFORM_RAY => transform_ray(g, world, cpu, fp, c)?,
        target::WRAPPER_RAY => wrapper_ray(g, world, cpu, fp, c, 0x0c)?,
        target::WRAPPER_RAY_AT_10 => wrapper_ray(g, world, cpu, fp, c, 0x10)?,
        target::TREE_RAY => tree_ray(g, world, cpu, fp, c)?,
        target::COLLECTION_RAY => collection_ray(g, world, cpu, fp, c)?,
        // A shape whose ray has no port is a miss: EAX as the empty
        // shape's ray leaves it.
        other => logging::gap!(c.eax.unwrap_or(c.shape), "collision: mopp_ray: child ray {other:#010x} has no port; its shapes are skipped"),
    })
}

/// Call `shape`'s `vt[+0x24]` from a nesting ray: the callee's ESP is
/// `esp`, below the three arguments and the return address.
#[allow(clippy::too_many_arguments)]
fn child_ray(
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    cpu: &mut CpuAbi,
    fp: &mut Fp,
    shape: u32,
    eax: u32,
    [input, body, collector]: [u32; 3],
    esp: u32,
) -> Result<u32, Bail> {
    let target = method(g, shape, 0x24)?;
    for (k, v) in [input, body, collector].into_iter().enumerate() {
        wr32(g, esp.wrapping_add(4 + 4 * k as u32), v)?;
    }
    let call = RayCall { target, shape, eax: Some(eax), input, body, collector, esp };
    shape_ray(g, world, cpu, fp, &call)
}

/// The transform `0x002deb20` reads: three columns, then the translation.
fn transform(g: &impl Memory, at: u32) -> Result<[[u32; 4]; 4], Bail> {
    Ok([vec4(g, at)?, vec4(g, at.wrapping_add(0x10))?, vec4(g, at.wrapping_add(0x20))?, vec4(g, at.wrapping_add(0x30))?])
}

/// `0x002deb20`'s packed inverse of `p`: `d = p - t`, then lane `j` of
/// `(r0 * d.x + r1 * d.y) + r2 * d.z` with row `j` the column `j` (lane 3
/// repeats column 2).
fn untransform(fp: &mut Fp, t: &[[u32; 4]; 4], p: [u32; 4]) -> [u32; 4] {
    let d: [u32; 4] = std::array::from_fn(|k| fp.sub(p[k], t[3][k]));
    std::array::from_fn(|j| {
        let row = t[j.min(2)];
        let y = fp.mul(row[1], d[1]);
        let x = fp.mul(row[0], d[0]);
        let z = fp.mul(row[2], d[2]);
        let xy = fp.add(x, y);
        fp.add(xy, z)
    })
}

/// `0x002da450` (ecx out, `a`, `b`): `out[k] = (a0 * b[k].x + a1 * b[k].y)
/// + a2 * b[k].z` for the three columns and the translation of `b`, then
/// the translation gains `a`'s.
fn compose(fp: &mut Fp, a: &[[u32; 4]; 4], b: &[[u32; 4]; 4]) -> [[u32; 4]; 4] {
    let mut out = [[0; 4]; 4];
    for (k, o) in out.iter_mut().enumerate() {
        *o = std::array::from_fn(|l| {
            let z = fp.mul(a[2][l], b[k][2]);
            let y = fp.mul(a[1][l], b[k][1]);
            let x = fp.mul(a[0][l], b[k][0]);
            let xy = fp.add(x, y);
            fp.add(xy, z)
        });
    }
    out[3] = std::array::from_fn(|l| fp.add(out[3][l], a[3][l]));
    out
}

fn wr_vec4(g: &mut impl CollisionMemory, at: u32, v: [u32; 4]) -> Result<(), Bail> {
    for (k, w) in v.into_iter().enumerate() {
        wr32(g, at.wrapping_add(4 * k as u32), w)?;
    }
    Ok(())
}

/// `0x002deb20`, `ret 0xc`: the transform shape's ray. `this+0x10` is the
/// child's transform, `this+0x0c` the child. Its frame (`S`, ESP after the
/// aligned 0xa8 bytes and ESI): the ray in the child's space at `S+0x1c`
/// (both ends inverse-transformed, the input's `+0x20` and `+0x24` kept),
/// a body at `S+0x0c` (the child, the body's key, the motion at `S+0x4c`,
/// the body) whose motion copies the body's first 0x20 bytes and composes
/// its transform (`[body+8] + 0x20`) with the shape's (`0x002da450`). The
/// child's ray runs with them and the same collector.
pub fn transform_ray(
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    cpu: &mut CpuAbi,
    fp: &mut Fp,
    c: &RayCall,
) -> Result<u32, Bail> {
    let aligned = c.esp.wrapping_sub(4) & !15;
    let s = aligned.wrapping_sub(0xac);
    let local = transform(g, c.shape.wrapping_add(0x10))?;
    let from = untransform(fp, &local, vec4(g, c.input)?);
    let to = untransform(fp, &local, vec4(g, c.input.wrapping_add(0x10))?);
    let info = rd(g, c.input.wrapping_add(0x20))?;
    let filter = rd(g, c.input.wrapping_add(0x24))?;
    let motion = rd(g, c.body.wrapping_add(8))?;
    let head = [vec4(g, motion)?, vec4(g, motion.wrapping_add(0x10))?];
    let composed = compose(fp, &transform(g, motion.wrapping_add(0x20))?, &local);
    let input = s.wrapping_add(0x1c);
    wr_vec4(g, input, from)?;
    wr_vec4(g, input.wrapping_add(0x10), to)?;
    wr32(g, input.wrapping_add(0x20), info)?;
    wr32(g, input.wrapping_add(0x24), filter)?;
    let moved = s.wrapping_add(0x4c);
    for (k, v) in head.into_iter().chain(composed).enumerate() {
        wr_vec4(g, moved.wrapping_add(0x10 * k as u32), v)?;
    }
    let child = rd(g, c.shape.wrapping_add(0x0c))?;
    let key = rd(g, c.body.wrapping_add(4))?;
    let body = s.wrapping_add(0x0c);
    for (k, v) in [child, key, moved, c.body].into_iter().enumerate() {
        wr32(g, body.wrapping_add(4 * k as u32), v)?;
    }
    child_ray(g, world, cpu, fp, child, input, [input, body, c.collector], s.wrapping_sub(0x14))
}

/// `0x002fc0a0` (child at `this+0x0c`) and `0x002fe1c0` (at `this+0x10`),
/// `ret 0xc`: a shape that hands the ray to its child with a body 0x10 below its ESP: the child, the body's key
/// and `+8`, the body.
pub fn wrapper_ray(
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    cpu: &mut CpuAbi,
    fp: &mut Fp,
    c: &RayCall,
    child_at: u32,
) -> Result<u32, Bail> {
    let frame = c.esp.wrapping_sub(0x10);
    let child = rd(g, c.shape.wrapping_add(child_at))?;
    let info = rd(g, c.body.wrapping_add(8))?;
    let key = rd(g, c.body.wrapping_add(4))?;
    for (k, v) in [child, key, info, c.body].into_iter().enumerate() {
        wr32(g, frame.wrapping_add(4 * k as u32), v)?;
    }
    // `mov eax, [ecx]; call [eax+0x24]`: EAX is the child's vtable.
    let table = rd(g, child)?;
    child_ray(g, world, cpu, fp, child, table, [c.input, frame, c.collector], frame.wrapping_sub(0x10))
}

/// `0x002df720`, `ret 0xc`: a MOPP tree shape's ray. It builds the VM
/// 0x70 below its aligned frame with no filter (`0x002df670`, `+0x44`
/// zero) and calls entry I with the shape's collection (`+0x0c`) and code
/// (`+0x10`) and its own three arguments: I runs again in Rust
/// ([`CollectorCast`]), below this frame. The return is I's EAX.
pub fn tree_ray(
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    cpu: &mut CpuAbi,
    fp: &mut Fp,
    c: &RayCall,
) -> Result<u32, Bail> {
    let aligned = c.esp.wrapping_sub(4) & !15;
    let vm = aligned.wrapping_sub(0x70);
    wr32(g, vm.wrapping_add(0x44), 0)?;
    let collection = rd(g, c.shape.wrapping_add(0x0c))?;
    let code = rd(g, c.shape.wrapping_add(0x10))?;
    let esp = aligned.wrapping_sub(0x98);
    for (k, v) in [collection, code, c.input, c.body, c.collector].into_iter().enumerate() {
        wr32(g, esp.wrapping_add(4 + 4 * k as u32), v)?;
    }
    // The nested walk starts from the flags raised so far.
    settle(cpu, fp)?;
    let mut nested = *cpu;
    (nested.esp, nested.ecx, nested.eax) = (esp, vm, code);
    let mut cast = CollectorCast::begin(&nested, g, world)?;
    cast.run(g, &mut nested)?;
    cpu.mxcsr = nested.mxcsr;
    cpu.x87.status = nested.x87.status;
    *fp = Fp::guest(cpu.mxcsr);
    Ok(nested.eax)
}

/// The `mxcsr` the structure polygon builder runs under: `fp`'s guest MXCSR.
fn guest_mxcsr(fp: &Fp) -> Result<u32, Bail> {
    fp.mxcsr().ok_or_else(|| data_bail("callback", format_args!("no guest MXCSR")))
}

/// A collection's child (`vt[+0x34]`, key and buffer, `ret 8`) by its
/// address; the return is the child's shape.
fn collection_child(g: &mut impl CollisionMemory, fp: &mut Fp, this: u32, key: u32, buffer: u32) -> Result<u32, Bail> {
    match method(g, this, 0x34)? {
        target::LEVEL_CHILD => level_child(g, fp, key, buffer),
        target::BSP_CHILD => bsp_child(g, this, key, buffer, guest_mxcsr(fp)?),
        target::INSTANCE_CHILD => instance_child(g, this, key, buffer),
        target::LIST_CHILD => list_element(g, this, key, 0),
        other => Err(data_bail("collection child", format_args!("collection {this:#010x}'s vt[+0x34] {other:#010x} has no port"))),
    }
}

/// A collection's key count (`vt[+0x28]`, `ret`): `0x002fc1a0` a list's
/// `+0x10`; `0x001ee470` an object BSP's surface count (`[bsp+0x28]`,
/// BSP at `+0x0c`), less one when the last surface's flags byte (`+4`
/// of eight bytes at `[bsp+0x2c]`) has bit 4.
fn key_count(g: &impl Memory, this: u32) -> Result<u32, Bail> {
    match method(g, this, 0x28)? {
        target::LIST_COUNT => rd(g, this.wrapping_add(0x10)),
        target::BSP_COUNT => {
            let bsp = rd(g, this.wrapping_add(0x0c))?;
            let count = rd(g, bsp.wrapping_add(0x28))?;
            if (count as i32) <= 0 {
                return Ok(count);
            }
            let flags = rd(g, bsp.wrapping_add(0x2c))?.wrapping_add(count.wrapping_mul(8)).wrapping_sub(4);
            Ok(if rd_u8(g, flags)? & 0x10 != 0 { count.wrapping_sub(1) } else { count })
        }
        other => Err(data_bail("collection key count", format_args!("collection {this:#010x}'s vt[+0x28] {other:#010x} has no port"))),
    }
}

/// A collection's first key (`vt[+0x2c]`, `ret`): `0x00099810` 0 (a
/// list, whatever its count); `0x001ee490` an object BSP's 0, or -1 when
/// [`key_count`] is not positive. The level's slot is `0x001edf40`, an
/// `int3`: retail traps there.
fn first_key(g: &impl Memory, this: u32) -> Result<u32, Bail> {
    match method(g, this, 0x2c)? {
        target::FIRST_KEY_ZERO => Ok(0),
        target::BSP_FIRST_KEY => Ok(if (key_count(g, this)? as i32) > 0 { 0 } else { u32::MAX }),
        other => Err(data_bail("collection first key", format_args!("collection {this:#010x}'s vt[+0x2c] {other:#010x} has no port"))),
    }
}

/// A collection's key after `key` (`vt[+0x30]`, `ret 4`), -1 past the
/// last: `0x002fc1b0` a list's `key + 1` while below `+0x10` (signed);
/// `0x001ee4a0` an object BSP's `key + 1` while `key` is below
/// [`key_count`] less one (unsigned), -1 after -1.
fn next_key(g: &impl Memory, this: u32, key: u32) -> Result<u32, Bail> {
    match method(g, this, 0x30)? {
        target::LIST_NEXT_KEY => {
            let next = key.wrapping_add(1);
            Ok(if (next as i32) < (rd(g, this.wrapping_add(0x10))? as i32) { next } else { u32::MAX })
        }
        target::BSP_NEXT_KEY => {
            if key == u32::MAX {
                return Ok(u32::MAX);
            }
            let last = key_count(g, this)?.wrapping_sub(1);
            Ok(if key >= last { u32::MAX } else { key.wrapping_add(1) })
        }
        other => Err(data_bail("collection next key", format_args!("collection {this:#010x}'s vt[+0x30] {other:#010x} has no port"))),
    }
}

/// `0x002fbe90`, `ret 0xc`: a shape collection's own ray, every key in
/// turn (the list `0x455e00`/`0x455fc0`, the object BSP `0x456194`, the
/// level `0x4560f8`). Its frame `S` is ESP after the aligned 0x124 bytes
/// and three registers. For each key from `vt[+0x2c]` by `vt[+0x30]`:
/// when the input's filter (`+0x24`) is set, its `vt[0]` (the group
/// filter) writes a verdict byte at `S+0x1f` and a zero skips the key;
/// the child (`vt[+0x34]`) is built in `S+0x30`; a body at `S+0x20` (the
/// child, the key, the body's `+8`, the body) carries the child's ray
/// with the same input and collector. EAX is the last key, -1.
///
/// The monitor stream (`[0x480154]` below `[0x480158]`) gets a timed
/// entry on the way in and out; that needs `rdtsc`, so a live stream is
/// a data bail. Nothing the port runs writes the stream, so the exit
/// check matches the entry's.
pub fn collection_ray(
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    cpu: &mut CpuAbi,
    fp: &mut Fp,
    c: &RayCall,
) -> Result<u32, Bail> {
    let (head, end) = (rd(g, data::MONITOR_HEAD)?, rd(g, data::MONITOR_END)?);
    if head < end {
        return Err(data_bail(
            "collection ray 0x002fbe90",
            format_args!("the monitor stream is on ({head:#010x} below {end:#010x}): retail writes an rdtsc entry"),
        ));
    }
    let aligned = c.esp.wrapping_sub(4) & !15;
    let s = aligned.wrapping_sub(0x130);
    let filtered = rd(g, c.input.wrapping_add(0x24))? != 0;
    let mut key = first_key(&*g, c.shape)?;
    while key != u32::MAX {
        let pass = if filtered {
            let filter = rd(g, c.input.wrapping_add(0x24))?;
            let out = s.wrapping_add(0x1f);
            match method(g, filter, 0)? {
                target::GROUP_FILTER => group_filter(g, filter, out, c.input, c.shape, key)?,
                other => return Err(data_bail("collection ray 0x002fbe90", format_args!("filter {filter:#010x}'s vt[0] {other:#010x} has no port"))),
            };
            rd_u8(g, out)? != 0
        } else {
            true
        };
        if pass {
            let child = collection_child(g, fp, c.shape, key, s.wrapping_add(0x30))?;
            let motion = rd(g, c.body.wrapping_add(8))?;
            let body = s.wrapping_add(0x20);
            for (k, v) in [child, key, motion, c.body].into_iter().enumerate() {
                wr32(g, body.wrapping_add(4 * k as u32), v)?;
            }
            // `mov ecx, eax; call [edx+0x24]`: EAX is the child.
            child_ray(g, world, cpu, fp, child, child, [c.input, body, c.collector], s.wrapping_sub(0x10))?;
        }
        key = next_key(&*g, c.shape, key)?;
    }
    Ok(u32::MAX)
}

/// `0x002df8f0`, `ret 0x10`: the group filter's ray-collection test.
/// `this` is the filter's ray interface (filter `+0x10`), whose bit table
/// starts at `+0x0c`. The key's filter info comes from the collection's
/// `vt[+0x38]`, the ray's from input `+0x20`. Writes the verdict byte at
/// `out` and returns `out`.
pub fn group_filter(
    g: &mut impl CollisionMemory,
    this: u32,
    out: u32,
    input: u32,
    collection: u32,
    key: u32,
) -> Result<u32, Bail> {
    let info = match method(g, collection, 0x38)? {
        // `xor eax, eax; ret 4`.
        target::NO_FILTER_INFO => 0,
        target::LIST_INFO => list_element(g, collection, key, 4)?,
        other => {
            logging::gap!((), "collision: mopp_ray: filter info {other:#010x} has no port; its keys are rejected");
            wr(g, out, &[0])?;
            return Ok(out);
        }
    };
    let ray = rd(g, input.wrapping_add(0x20))?;
    let pass = if (info ^ ray) & 0xffff_0000 == 0 && ray & 0xffff_0000 != 0 {
        false
    } else {
        let bits = rd(g, this.wrapping_add(0x0c + 4 * (ray & 31)))?;
        bits & (1 << (info & 31)) != 0
    };
    wr(g, out, &[u8::from(pass)])?;
    Ok(out)
}

/// `0x002fc1d0` (`+0`, `ret 8`) and `0x002fc1e0` (`+4`, `ret 4`): word
/// `off` of element `key` of the list collection `this`, eight bytes an
/// element in the array at `this+0x0c`: `[[this+0xc] + key * 8 + off]`.
pub fn list_element(g: &impl Memory, this: u32, key: u32, off: u32) -> Result<u32, Bail> {
    rd(g, rd(g, this.wrapping_add(0x0c))?.wrapping_add(key.wrapping_mul(8)).wrapping_add(off))
}

/// `0x00184000`: whether breakable surface `index` of instance `instance`
/// (`-1` the structure) is intact.
pub(crate) fn breakable_intact(g: &impl Memory, index: u32, instance: u32) -> Result<bool, Bail> {
    if index == u32::MAX {
        return Ok(true);
    }
    let structure = rd_i16(g, data::BREAKABLE_INDEX)? as u32;
    let table = rd(g, data::BREAKABLE_BITS)?;
    let base = if instance == u32::MAX {
        (structure << 5).wrapping_add(table).wrapping_add(1)
    } else {
        (structure << 10)
            .wrapping_add(table)
            .wrapping_add(instance)
            .wrapping_add(0x201)
    };
    let word = rd(g, base.wrapping_add(((index as i32 >> 5) as u32).wrapping_mul(4)))?;
    Ok(word & (1 << (index & 31)) != 0)
}

/// `0x001ef3e0` (edx the key): whether the level's key names something
/// still there. Type 1 a structure surface, intact unless breakable and
/// broken; 2 always; 3 and 4 an object key; 5 an instance surface; 6 (not
/// retail) a face of a live hull that is still published. On a wide map
/// every key is answered from its collidables ([`level_key_in`]).
pub fn level_key(g: &impl Memory, key: u32) -> Result<bool, Bail> {
    level_key_in(g, crate::mopp::wide_keys::active().as_deref(), key)
}

/// [`level_key`] on the map whose collidables are `wide` (none on a retail
/// map). On a wide map a type 7 key that names a collidable with a polygon
/// (no pane, or a pane whose bit in the guest's mask is set) and a live
/// face still published are kept, and every other key is
/// dropped ([`crate::mopp::wide_keys::keeps`]): nothing of the guest's
/// empty collision BSP is read.
pub fn level_key_in(g: &impl Memory, wide: Option<&StructureGeo>, key: u32) -> Result<bool, Bail> {
    if let Some(geo) = wide {
        return Ok(crate::mopp::wide_keys::keeps(g, geo, key));
    }
    let index = key & 0xffff;
    let part = (key >> 16) & 0x1fff;
    match key >> 29 {
        1 => {
            let bsp = rd(g, data::STRUCTURE_BSP)?;
            let surface = rd(g, bsp.wrapping_add(0x2c))?.wrapping_add(index.wrapping_mul(8));
            if rd_u8(g, surface.wrapping_add(4))? & 8 == 0 {
                return Ok(true);
            }
            let breakable = u32::from(rd_u8(g, surface.wrapping_add(5))?);
            breakable_intact(g, breakable, u32::MAX)
        }
        2 => Ok(true),
        3 | 4 => {
            let object = rd(g, rd(g, data::KEY_OBJECTS)?.wrapping_add(index.wrapping_mul(4)))?;
            if object == u32::MAX {
                return Ok(false);
            }
            let array = rd(g, rd(g, data::OBJECT_ARRAY)?.wrapping_add(0x44))?;
            let entry = array.wrapping_add((object & 0xffff).wrapping_mul(12));
            if rd_u8(g, entry.wrapping_add(2))? & 0x10 != 0 {
                return Ok(false);
            }
            let datum = rd(g, entry.wrapping_add(8))?;
            let offset = rd_i16(g, datum.wrapping_add(0x11a))? as u32;
            let region = g
                .u8(offset.wrapping_add(datum).wrapping_add(part & 31))
                .map_err(|_| Bail::Fault)? as i8;
            Ok(i32::from(region) == ((part >> 5) & 0xff) as i32)
        }
        5 => {
            let structure = rd(g, data::STRUCTURE)?;
            let instances = rd(g, structure.wrapping_add(0x144))?;
            let definition = rd_i16(g, instances.wrapping_add(index.wrapping_mul(0x58)).wrapping_add(0x34))?;
            let definitions = rd(g, structure.wrapping_add(0x13c))?;
            let bsp = (definition as u32).wrapping_mul(0xc8).wrapping_add(definitions);
            let surfaces = rd(g, bsp.wrapping_add(0x9c))?;
            let surface = surfaces.wrapping_add(part.wrapping_mul(8));
            if rd_u8(g, surface.wrapping_add(4))? & 8 == 0 {
                return Ok(true);
            }
            let breakable = u32::from(rd_u8(g, surface.wrapping_add(5))?);
            breakable_intact(g, breakable, index)
        }
        // A live hull's face ([`sim_collision::live_faces`]), not retail's: only
        // the ray collector's live keys have this type.
        6 => Ok(sim_collision::live_faces::is_live(key)),
        // Types 0 and 7 index past retail's jump table.
        // Retail jumps through garbage for these (table[-1], table[6]).
        kind => Err(data_bail("level_key", format_args!("key {key:#010x} has type {kind}, retail's jump table covers 1..=5"))),
    }
}

/// The empty shape a rejected key gets: references 1, then the vtable.
pub(crate) fn empty_shape(g: &mut impl CollisionMemory, buffer: u32) -> Result<u32, Bail> {
    if buffer == 0 {
        return Ok(0);
    }
    wr(g, buffer.wrapping_add(6), &1u16.to_le_bytes())?;
    wr32(g, buffer.wrapping_add(8), 0)?;
    wr32(g, buffer, data::EMPTY_SHAPE)?;
    Ok(buffer)
}

struct View<'a, M>(&'a M);

impl<M: Memory> Words for View<'_, M> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// The structure polygon builder `0x001edd00` into `a.shape`
/// (`sim_havok::structure::build`).
fn polygon(g: &mut impl CollisionMemory, a: &Args, mxcsr: u32) -> Result<u32, Bail> {
    let writes = {
        let view = View(&*g);
        let mut j = Journal::new(&view);
        structure::build(&mut j, a, mxcsr).map_err(|f| match f {
            Refusal::Fault | Refusal::Unwritable | Refusal::Frame => Bail::Fault,
            Refusal::Ring => data_bail("polygon builder 0x001edd00", format_args!("surface {} of bsp {:#010x} has a ring over {} vertices", a.surface, a.bsp, structure::MAX_RING)),
            Refusal::Float => Bail::Float,
        })?;
        j.finish()
    };
    for (at, v) in writes {
        wr32(g, at, v)?;
    }
    Ok(a.shape)
}

/// `0x00279740`: whether `at` is in the tag cache (signed compares, as
/// retail's).
fn in_tags(g: &impl Memory, at: u32) -> Result<bool, Bail> {
    let base = data::TAG_BASE as i32;
    if (at as i32) < base {
        return Ok(at == data::TAG_BASE);
    }
    let size = if rd_u8(g, data::TAG_LOADED)? != 0 { rd(g, data::TAG_SIZE)? } else { 0 };
    let end = size.wrapping_add(data::TAG_BASE) as i32;
    Ok(at as i32 <= end)
}

/// `0x00181f80` (ecx the instance, eax `out`): the instance's placement as
/// a transform, three columns from `+4`, `+0x10`, `+0x1c` and the position
/// at `+0x28`, each with a zero fourth lane.
fn instance_transform(g: &mut impl CollisionMemory, instance: u32, out: u32) -> Result<(), Bail> {
    for (k, from) in [4u32, 0x10, 0x1c, 0x28].into_iter().enumerate() {
        let at = out.wrapping_add(0x10 * k as u32);
        for l in 0..3 {
            wr32(g, at.wrapping_add(4 * l), rd(g, instance.wrapping_add(from + 4 * l))?)?;
        }
        wr32(g, at.wrapping_add(12), 0)?;
    }
    Ok(())
}

/// The instance `index` of the active structure and its definition's
/// collision collection.
fn instance_collection(g: &impl Memory, index: u32) -> Result<(u32, u32), Bail> {
    let structure = rd(g, data::STRUCTURE)?;
    let instance = index.wrapping_mul(0x58).wrapping_add(rd(g, structure.wrapping_add(0x144))?);
    let definition = rd_i16(g, instance.wrapping_add(0x34))? as u32;
    let definitions = rd(g, structure.wrapping_add(0x13c))?;
    let collection = rd(
        g,
        definition
            .wrapping_mul(0xc8)
            .wrapping_add(definitions)
            .wrapping_add(data::DEFINITION_COLLECTION),
    )?;
    Ok((instance, collection))
}

/// `0x002de890` into `buffer` (when not null) over `child`: references 1,
/// the child, the identity (`movaps`), the child's reference taken. Then
/// the caller's local reference is dropped again, as `0x001ef950` and
/// `0x001ef070` do; a child that reaches zero outside the tag cache is
/// freed by its destructor, which has no port.
fn transform_shape(g: &mut impl CollisionMemory, buffer: u32, child: u32) -> Result<(), Bail> {
    if buffer != 0 {
        if buffer & 15 != 0 {
            return Err(Bail::Fault);
        }
        wr32(g, buffer.wrapping_add(0x0c), child)?;
        wr(g, buffer.wrapping_add(6), &1u16.to_le_bytes())?;
        wr32(g, buffer.wrapping_add(8), 0)?;
        wr32(g, buffer, data::TRANSFORM_SHAPE)?;
        let one = 1f32.to_bits();
        for k in 0..4 {
            let column: [u32; 4] = std::array::from_fn(|l| if l == k && k < 3 { one } else { 0 });
            wr_vec4(g, buffer.wrapping_add(0x10 + 0x10 * k as u32), column)?;
        }
        let refs = g.u16(child.wrapping_add(6)).map_err(|_| Bail::Fault)?;
        wr(g, child.wrapping_add(6), &refs.wrapping_add(1).to_le_bytes())?;
    }
    let refs = g.u16(child.wrapping_add(6)).map_err(|_| Bail::Fault)?.wrapping_sub(1);
    wr(g, child.wrapping_add(6), &refs.to_le_bytes())?;
    if refs == 0 {
        if !in_tags(&*g, child)? {
            // Retail frees it through its destructor (`vt[0]`, 1): not
            // ported, so the shape stays, unreferenced.
            logging::gap!((), "collision: mopp_ray: level child 0x001ef950 frees shape {child:#010x} (vt[0]), which has no port; the shape is kept");
            return Ok(());
        }
        wr(g, child.wrapping_add(6), &1u16.to_le_bytes())?;
    }
    Ok(())
}

/// [`level_child`] for the ray collector's callback, counting a live key's
/// answer for `collision.stats` ([`LiveEvent`]): a live face's child, the
/// empty shape a stale key gets, or a bail.
fn level_child_counted(
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    fp: &mut Fp,
    key: u32,
    buffer: u32,
) -> Result<u32, Bail> {
    if key >> 29 != sim_collision::live_faces::KEY_TYPE {
        return level_child(g, fp, key, buffer);
    }
    let stale = !sim_collision::live_faces::is_live(key);
    let child = level_child(g, fp, key, buffer);
    world.count_live(match (&child, stale) {
        (Err(_), _) => LiveEvent::Bail,
        (Ok(_), true) => LiveEvent::Stale,
        (Ok(_), false) => LiveEvent::Child,
    });
    child
}

/// `0x001ef950`, `ret 8`: the level collection's child for `key` in
/// `buffer`. A rejected key gets the empty shape; type 1 the surface's
/// polygon (flag 1, owner -1, tail the key); type 2 a transform shape
/// (`0x002de890`) over the instance definition's tree with the instance's
/// placement (`0x00181f80`); type 5 (`0x001ee500`) the definition
/// surface's polygon under the instance's transform (flag 0, the
/// collection's owner, tail the key); type 6 (not retail) the polygon of a
/// live hull's face (no tail); type 7 (a wide map's collidable) the
/// polygon [`crate::mopp::wide_keys::write_child`] writes; any other type
/// `0x001ef070` ([`object_child`]), after [`level_key`] has refused 0, a
/// stale 6 and on a retail map 7 (so that is 3 and 4). The type 6 polygon is the one
/// [`crate::mopp::live_child::write_face`] writes for a box query's live key.
/// `fp` carries the guest's MXCSR in and the flags raised out.
pub fn level_child(g: &mut impl CollisionMemory, fp: &mut Fp, key: u32, buffer: u32) -> Result<u32, Bail> {
    let wide = crate::mopp::wide_keys::active();
    level_child_in(g, fp, wide.as_deref(), key, buffer)
}

/// [`level_child`] on the map whose collidables are `wide` (none on a
/// retail map). On a wide map [`level_key_in`] keeps only type 7 keys that
/// name a collidable and live faces still published, so every other key
/// gets the empty shape; a type 7 key gets its collidable's polygon
/// ([`crate::mopp::wide_keys::write_child`]).
pub fn level_child_in(
    g: &mut impl CollisionMemory,
    fp: &mut Fp,
    wide: Option<&StructureGeo>,
    key: u32,
    buffer: u32,
) -> Result<u32, Bail> {
    if !level_key_in(&*g, wide, key)? {
        return empty_shape(g, buffer);
    }
    let index = key & 0xffff;
    let part = (key >> 16) & 0x1fff;
    let mxcsr = fp.mxcsr().ok_or_else(|| data_bail("level child 0x001ef950", format_args!("no guest MXCSR")));
    match key >> 29 {
        1 if buffer == 0 => Ok(0),
        1 => {
            let a = Args {
                shape: buffer,
                transform: 0,
                bsp: rd(g, data::STRUCTURE_BSP)?,
                flag: 1,
                owner: u32::MAX,
                surface: key & 0xffff,
                tail: key,
            };
            polygon(g, &a, mxcsr?)
        }
        2 => {
            let (instance, collection) = instance_collection(&*g, index)?;
            transform_shape(g, buffer, collection.wrapping_add(data::COLLECTION_TREE))?;
            instance_transform(g, instance, buffer.wrapping_add(0x10))?;
            Ok(buffer)
        }
        5 if buffer == 0 => Ok(0),
        6 if buffer == 0 => Ok(0),
        7 if buffer == 0 => Ok(0),
        7 => match wide {
            Some(geo) => match crate::mopp::wide_keys::write_child(g, geo, key, buffer) {
                Ok(()) => Ok(buffer),
                Err(_) => Err(Bail::Fault),
            },
            None => Err(data_bail("level child 0x001ef950", format_args!("wide key {key:#010x} with no wide level"))),
        },
        6 => match crate::mopp::live_child::write_face(g, key, buffer) {
            Ok(true) => Ok(buffer),
            Ok(false) => Err(data_bail("level child 0x001ef950", format_args!("live key {key:#010x}: its polygon could not be written to {buffer:#010x}"))),
            Err(_) => Err(Bail::Fault),
        },
        5 => {
            let (instance, collection) = instance_collection(&*g, index)?;
            let a = Args {
                shape: buffer,
                transform: instance,
                bsp: rd(g, collection.wrapping_add(0x0c))?,
                flag: 0,
                owner: rd(g, collection.wrapping_add(0x30))?,
                surface: part,
                tail: key,
            };
            polygon(g, &a, mxcsr?)
        }
        _ => object_child(g, fp, key, buffer),
    }
}

/// A `movsx` byte.
fn rd_i8(g: &impl Memory, at: u32) -> Result<u32, Bail> {
    Ok(rd_u8(g, at)? as i8 as i32 as u32)
}

/// The tag `index` names (`[0x4e3b44]`, 16 bytes an entry, the address
/// at `+8`), by its low half, as retail masks it.
fn tag(g: &impl Memory, index: u32) -> Result<u32, Bail> {
    let table = rd(g, data::TAG_INSTANCES)?;
    rd(g, ((index & 0xffff) << 4).wrapping_add(table).wrapping_add(8))
}

/// The object datum `handle` names (`[[0x4e0300] + 0x44]`, 12 bytes an
/// entry, the datum at `+8`).
fn object_datum(g: &impl Memory, handle: u32) -> Result<u32, Bail> {
    let array = rd(g, rd(g, data::OBJECT_ARRAY)?.wrapping_add(0x44))?;
    rd(g, array.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8))
}

/// The `real_matrix4x3` at `at`.
fn node_matrix(g: &impl Memory, at: u32) -> Result<NodeMatrix, Bail> {
    Ok(NodeMatrix {
        scale: rd(g, at)?,
        forward: Vec3(rd3(g, at.wrapping_add(4))?),
        left: Vec3(rd3(g, at.wrapping_add(0x10))?),
        up: Vec3(rd3(g, at.wrapping_add(0x1c))?),
        position: Vec3(rd3(g, at.wrapping_add(0x28))?),
    })
}

/// `0x001ef070`'s placement of `m` in the transform shape at `out`
/// (`movaps`): forward, left, up and position, each with a zero fourth
/// lane, the scale left out, as `0x00181f80` places an instance.
fn place(g: &mut impl CollisionMemory, m: &NodeMatrix, out: u32) -> Result<(), Bail> {
    for (k, v) in [m.forward, m.left, m.up, m.position].into_iter().enumerate() {
        wr_vec4(g, out.wrapping_add(0x10 * k as u32), [v.0[0], v.0[1], v.0[2], 0])?;
    }
    Ok(())
}

/// `0x000ba160` (eax the object): its world matrix. `0x001420f0` builds it
/// from the position `+0x64`, forward `+0x70` and up `+0x7c` with scale
/// `[0x45dbc0]` and left `forward x up`; an object with a parent (`+0x14`)
/// then has it composed (`0x00142a60`) under the parent's node `+0x18`.
fn object_matrix(g: &impl Memory, fp: &mut Fp, handle: u32) -> Result<NodeMatrix, Bail> {
    let datum = object_datum(g, handle)?;
    let position = rd3(g, datum.wrapping_add(0x64))?;
    let [f0, f1, f2] = rd3(g, datum.wrapping_add(0x70))?;
    let [u0, u1, u2] = rd3(g, datum.wrapping_add(0x7c))?;
    // `0x001420f0`'s scalar SSE, in its order.
    let x0 = fp.mul(f1, u0);
    let x1 = fp.mul(f0, u1);
    let x2 = fp.mul(f2, u0);
    let x3 = fp.mul(u2, f1);
    let left2 = fp.sub(x0, x1);
    let x1 = fp.mul(u2, f0);
    let left1 = fp.sub(x1, x2);
    let x2 = fp.mul(f2, u1);
    let left0 = fp.sub(x2, x3);
    let local = NodeMatrix {
        scale: rd(g, data::ONE)?,
        forward: Vec3([f0, f1, f2]),
        left: Vec3([left0, left1, left2]),
        up: Vec3([u0, u1, u2]),
        position: Vec3(position),
    };
    let parent = rd(g, datum.wrapping_add(0x14))?;
    if parent == u32::MAX {
        return Ok(local);
    }
    let node = rd_i8(g, datum.wrapping_add(0x18))?;
    let parent = object_datum(g, parent)?;
    let nodes = (rd_i16(g, parent.wrapping_add(0x116))? as u32).wrapping_add(parent);
    let a = node_matrix(g, node.wrapping_mul(0x34).wrapping_add(nodes))?;
    Ok(sim_anim::skeleton::compose(fp, &a, &local).0)
}

/// `0x001ef070`, `ret 8`: the child of an object key (types 3 and 4), a
/// transform shape (`0x002de890`) in `buffer` with the key at `+8`.
///
/// The key's low half indexes the object table `[0x51e9cc]`. Its part
/// (bits 16 to 28) names region `part & 31` of the object's model (the
/// definition's `hlmt` `+0x38`; 16 bytes an element at `+0x74`) and that
/// region's permutation `(part >> 5) & 0xff` (8 bytes at the region's
/// `+0x0c`).
///
/// Type 4 is collision geometry: the `coll` (`hlmt+0x0c`) region the
/// model region's byte `+4` names (12 bytes at `+0x20`), its permutation
/// the model permutation's byte `+5` names (20 bytes at the region's
/// `+8`), and that permutation's collection `+0x10`. The child is the
/// collection's tree `+0x40`, placed by the object's first node matrix
/// (`+0x116`).
///
/// Type 3 is physics: `0x0020a9a0` resolves the model's `phmo`
/// (`hlmt+0x24`) and the object's world matrix (`0x000ba160`). The `phmo`
/// region the model region's byte `+5` names (12 bytes at `+0xc4`), its
/// permutation the model permutation's byte `+6` names (12 bytes at the
/// region's `+8`), and that permutation's first rigid-body index (`i16`)
/// pick the rigid body (0x90 bytes at `+0x3c`). The child is the body's
/// shape `+0x38`, placed by the body's node matrix, or by the world matrix
/// when the node is -1. With no model or no `phmo`, `0x0020a9a0` fills
/// nothing and retail reads its own uninitialised frame: a data bail here.
fn object_child(g: &mut impl CollisionMemory, fp: &mut Fp, key: u32, buffer: u32) -> Result<u32, Bail> {
    let index = key & 0xffff;
    let part = (key >> 16) & 0x1fff;
    let object = rd(g, rd(g, data::KEY_OBJECTS)?.wrapping_add(index.wrapping_mul(4)))?;
    let datum = object_datum(&*g, object)?;
    let definition = tag(&*g, rd(g, datum)?)?;
    let model = tag(&*g, rd(g, definition.wrapping_add(0x38))?)?;
    let region = ((part & 31) << 4).wrapping_add(rd(g, model.wrapping_add(0x74))?);
    let permutation = rd(g, region.wrapping_add(0x0c))?.wrapping_add(((part >> 5) & 0xff) * 8);
    if key & 0xe000_0000 == 0x8000_0000 {
        let collision = tag(&*g, rd(g, model.wrapping_add(0x0c))?)?;
        let regions = rd(g, collision.wrapping_add(0x20))?;
        let r = rd_i8(g, region.wrapping_add(4))?;
        let p = rd_i8(g, permutation.wrapping_add(5))?;
        let permutations = rd(g, r.wrapping_mul(12).wrapping_add(regions).wrapping_add(8))?;
        let collection = rd(g, p.wrapping_mul(20).wrapping_add(permutations).wrapping_add(0x10))?;
        transform_shape(g, buffer, collection.wrapping_add(data::COLLECTION_TREE))?;
        // The datum is read again after the shape is built.
        let datum = object_datum(&*g, object)?;
        let nodes = (rd_i16(g, datum.wrapping_add(0x116))? as u32).wrapping_add(datum);
        let m = node_matrix(&*g, nodes)?;
        place(g, &m, buffer.wrapping_add(0x10))?;
        wr32(g, buffer.wrapping_add(8), key)?;
        return Ok(buffer);
    }
    // `0x0020a9a0`.
    let physics = match rd(g, definition.wrapping_add(0x38))? {
        u32::MAX => u32::MAX,
        _ => rd(g, model.wrapping_add(0x24))?,
    };
    if physics == u32::MAX {
        return Err(data_bail(
            "level child 0x001ef070",
            format_args!("key {key:#010x}: object {object:#010x} has no model or no physics model; retail reads 0x0020a9a0's unfilled frame"),
        ));
    }
    let physics = tag(&*g, physics)?;
    let nodes = (rd_i16(g, datum.wrapping_add(0x116))? as u32).wrapping_add(datum);
    let world = object_matrix(&*g, fp, object)?;
    let regions = rd(g, physics.wrapping_add(0xc4))?;
    let r = rd_i8(g, region.wrapping_add(5))?;
    let permutations = rd(g, r.wrapping_mul(12).wrapping_add(regions).wrapping_add(8))?;
    let p = rd_i8(g, permutation.wrapping_add(6))?;
    let bodies = rd(g, p.wrapping_mul(12).wrapping_add(permutations).wrapping_add(8))?;
    let body = (rd_i16(g, bodies)? as u32)
        .wrapping_mul(0x90)
        .wrapping_add(rd(g, physics.wrapping_add(0x3c))?);
    transform_shape(g, buffer, rd(g, body.wrapping_add(0x38))?)?;
    let node = rd_i16(g, body)?;
    let m = if node == -1 { world } else { node_matrix(&*g, (node as u32).wrapping_mul(0x34).wrapping_add(nodes))? };
    place(g, &m, buffer.wrapping_add(0x10))?;
    wr32(g, buffer.wrapping_add(8), key)?;
    Ok(buffer)
}

/// `0x001ee4d0`, `ret 8`: an object BSP collection's child, the polygon of
/// surface `key` of the BSP at `this+0x0c`, owner `this+0x30`.
pub fn bsp_child(g: &mut impl CollisionMemory, this: u32, key: u32, buffer: u32, mxcsr: u32) -> Result<u32, Bail> {
    if buffer == 0 {
        return Ok(0);
    }
    let a = Args {
        shape: buffer,
        transform: 0,
        bsp: rd(g, this.wrapping_add(0x0c))?,
        flag: 0,
        owner: rd(g, this.wrapping_add(0x30))?,
        surface: key,
        tail: 0,
    };
    polygon(g, &a, mxcsr)
}

/// `0x00244bb0`, `ret 8`: the instanced-geometry collection's child, a
/// shape naming the collection's `+0x0c` and the key.
pub fn instance_child(g: &mut impl CollisionMemory, this: u32, key: u32, buffer: u32) -> Result<u32, Bail> {
    use sim_collision::instance_child::{self, ChildBuffer, InstanceChild};

    struct RayBuffer<'a, G> {
        memory: &'a mut G,
        collection: u32,
        buffer: u32,
        key: u32,
    }

    impl<G: CollisionMemory> ChildBuffer for RayBuffer<'_, G> {
        type Error = Bail;

        fn collection_owner(&mut self) -> Result<u32, Bail> {
            rd(self.memory, self.collection.wrapping_add(0x0c))
        }

        fn set_owner(&mut self, owner: u32) -> Result<(), Bail> {
            wr32(self.memory, self.buffer.wrapping_add(0x0c), owner)
        }

        fn key(&mut self) -> Result<u32, Bail> {
            Ok(self.key)
        }

        fn finish(&mut self, child: InstanceChild) -> Result<(), Bail> {
            wr(self.memory, self.buffer.wrapping_add(6), &child.references.to_le_bytes())?;
            wr32(self.memory, self.buffer.wrapping_add(8), child.user_data)?;
            wr32(self.memory, self.buffer, data::INSTANCE_SHAPE)?;
            wr32(self.memory, self.buffer.wrapping_add(0x10), child.key)
        }
    }

    instance_child::build((buffer != 0).then_some(RayBuffer { memory: g, collection: this, buffer, key }))?;
    Ok(buffer)
}

/// `0x00244be0`, `ret 0xc`: an instance key's ray hands the collector a
/// hit at fraction one; the collector tests the instance.
pub fn instance_ray(
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    cpu: &mut CpuAbi,
    fp: &mut Fp,
    body: u32,
    collector: u32,
) -> Result<u32, Bail> {
    let hit = Hit { normal: [0; 4], key: 0, fraction: rd(g, data::ONE)? };
    collect(g, world, cpu, fp, collector, body, &hit)
}

/// A collector's `vt[0]` (`addRayHit`: body, hit; `ret 8`).
fn collect(
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    cpu: &mut CpuAbi,
    fp: &mut Fp,
    collector: u32,
    body: u32,
    hit: &Hit,
) -> Result<u32, Bail> {
    match method(g, collector, 0)? {
        target::PHANTOM_COLLECTOR => phantom_collector(g, fp, collector, body, hit),
        target::INSTANCE_COLLECTOR => instance_collector(g, world, cpu, fp, collector, body),
        other => logging::gap!(Ok(0), "collision: mopp_ray: ray collector {other:#010x} has no port; its hits are dropped"),
    }
}

/// `0x00244c10`, `ret 8`: entry E's collector. `this+4` the early-out
/// fraction, `+8` the query flags, `+0x0c` the BSP filter, `+0x10` and
/// `+0x14` the start and delta, `+0x18` the hit byte, `+0x1c` the result.
/// The mark `[0x4e7c20 + 4 * i]`, `i` the key's signed low half, equal to
/// the epoch `[0x4e7c1c]` skips the key; otherwise it takes the epoch
/// before `0x001691a0` tests the placement the full key names at the
/// result's `+4` ([`instance::placement`]). A hit writes the result, sets
/// the hit byte and lowers the fraction: to zero under flag `0x10000000`,
/// else to the result's when that is strictly lower. EAX is the key for a
/// marked key, the result after a lowered fraction and otherwise
/// `0x001691a0`'s AL (its upper bytes are not modelled; no caller of a
/// collector reads EAX).
pub fn instance_collector(
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    cpu: &mut CpuAbi,
    fp: &mut Fp,
    this: u32,
    body: u32,
) -> Result<u32, Bail> {
    let key = rd(g, body.wrapping_add(4))?;
    let epoch = rd(g, data::INSTANCE_EPOCH)?;
    let mark = instance::MARK_BASE.wrapping_add((key as u16 as i16 as i32 as u32).wrapping_mul(4));
    if rd(g, mark)? == epoch {
        return Ok(key);
    }
    let result = rd(g, this.wrapping_add(0x1c))?;
    wr32(g, mark, epoch)?;
    let flags = rd(g, this.wrapping_add(8))?;
    let (start, delta) = (rd(g, this.wrapping_add(0x10))?, rd(g, this.wrapping_add(0x14))?);
    let q = Query {
        cluster: 0,
        start: rd3(&*g, start)?,
        delta: rd3(&*g, delta)?,
        flags,
        filter: rd(g, this.wrapping_add(0x0c))?,
        limit: rd(g, result.wrapping_add(4))?,
    };
    let structure = rd(g, layout::ACTIVE_STRUCTURE)?;
    let one = rd(g, layout::ONE)?;
    let mut x87 = 0u16;
    let hit = instance::placement(g, world, &q, structure, key, q.limit, one, cpu.x87.control, fp, &mut x87)?;
    cpu.x87.status |= x87 & 0x3f;
    let Some(hit) = hit else {
        return Ok(0);
    };
    let mut writes = Vec::new();
    hit.writes(|at, v| writes.push((result.wrapping_add(at), v.to_vec())));
    for (at, v) in writes {
        wr(g, at, &v)?;
    }
    if flags & 0x1000_0000 != 0 {
        wr32(g, this.wrapping_add(4), 0)?;
        wr(g, this.wrapping_add(0x18), &[1])?;
        return Ok(1);
    } else {
        let fraction = rd(g, result.wrapping_add(4))?;
        if gt(fp, rd(g, this.wrapping_add(4))?, fraction) {
            wr32(g, this.wrapping_add(4), fraction)?;
        }
    }
    wr(g, this.wrapping_add(0x18), &[1])?;
    Ok(result)
}

fn vec4(g: &impl Memory, at: u32) -> Result<[u32; 4], Bail> {
    // `movaps`.
    if at & 15 != 0 {
        return Err(Bail::Fault);
    }
    let mut out = [0; 4];
    for (k, o) in out.iter_mut().enumerate() {
        *o = rd(g, at.wrapping_add(4 * k as u32))?;
    }
    Ok(out)
}

/// `0x002df110`, `ret 0xc`: a convex shape's ray with a collector. The
/// shape's `vt[+0x20]` casts with the collector's fraction (`+4`); on a hit
/// the normal is rotated by the body's transform (`[body+8] + 0x20`, three
/// columns) and the hit, with the body's key, goes to the collector.
#[allow(clippy::too_many_arguments)]
pub fn convex_ray(
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
    cpu: &mut CpuAbi,
    fp: &mut Fp,
    precision: Precision,
    shape: u32,
    input: u32,
    body: u32,
    collector: u32,
    esp: u32,
) -> Result<u32, Bail> {
    let fraction = rd(g, collector.wrapping_add(4))?;
    let fpu = X87::new(cpu.x87.control);
    // `0x002df110`'s frame: `push ebp`, aligned down, `0x2c` and `esi`, the
    // three arguments and the return address.
    let cast_esp = (esp.wrapping_sub(4) & !0xf).wrapping_sub(0x40);
    let hit = convex_cast(&*g, fp, &fpu, precision, shape, input, fraction, cast_esp)?;
    count_cast(&*g, world, shape)?;
    cpu.x87.status |= fpu.flags() & 0x3f;
    let Some(mut hit) = hit else { return Ok(0) };
    hit.key = rd(g, body.wrapping_add(4))?;
    let basis = rd(g, body.wrapping_add(8))?.wrapping_add(0x20);
    let cols = [vec4(g, basis)?, vec4(g, basis.wrapping_add(0x10))?, vec4(g, basis.wrapping_add(0x20))?];
    let n = hit.normal;
    let mut out = [0; 4];
    for (lane, o) in out.iter_mut().enumerate() {
        let z = fp.mul(cols[2][lane], n[2]);
        let y = fp.mul(cols[1][lane], n[1]);
        let x = fp.mul(cols[0][lane], n[0]);
        let xy = fp.add(x, y);
        *o = fp.add(xy, z);
    }
    hit.normal = out;
    collect(g, world, cpu, fp, collector, body, &hit)
}

/// How many `hkConvexSweepShape`s a cast passes through before it refuses:
/// retail would follow a cycle until its stack ran out.
const MAX_SWEEP_DEPTH: u32 = 16;

/// A convex shape's `vt[+0x20]` (out, input, hit; `ret 0xc`) by its
/// address: `fraction` is the hit's `+0x14` as the caller left it, `esp`
/// the cast's ESP at its first instruction (the capsule's destructor reads
/// its stack sphere's address). The x87 casts run on `fpu`.
#[allow(clippy::too_many_arguments)]
pub fn convex_cast(
    g: &impl Memory,
    fp: &mut Fp,
    fpu: &X87,
    precision: Precision,
    shape: u32,
    input: u32,
    fraction: u32,
    esp: u32,
) -> Result<Option<Hit>, Bail> {
    let (mut shape, mut esp) = (shape, esp);
    for _ in 0..=MAX_SWEEP_DEPTH {
        return match method(g, shape, 0x20)? {
            target::POLYGON_CAST => polygon_cast(g, fp, precision, shape, input, fraction),
            target::VERTICES_CAST => vertices_cast(g, fp, fpu, shape, input, fraction),
            target::SPHERE_CAST => sphere_cast(g, fp, fpu, shape, input),
            target::CAPSULE_CAST => capsule_cast_keyed(g, fp, fpu, shape, input, Some(sphere_key(esp))),
            target::BOX_CAST => box_cast(g, fp, fpu, shape, input, fraction),
            target::TRIANGLE_CAST => triangle_cast(g, fp, fpu, shape, input, fraction),
            // `0x002dbe90`: the child's cast at `+0x30`, same arguments,
            // below `esi`, the three arguments and the return address.
            target::SWEEP_CAST => {
                shape = rd(g, shape.wrapping_add(0x30))?;
                esp = esp.wrapping_sub(0x14);
                continue;
            }
            target::PURE_CALL => Err(data_bail(
                "convex_ray 0x002df110",
                format_args!(
                    "shape {shape:#010x} has the abstract hkConvexShape's vtable {:#010x}: its cast is _purecall 0x0032131e, which ends retail with R6025",
                    rd(g, shape)?
                ),
            )),
            other => logging::gap!(Ok(None), "collision: mopp_ray: convex ray cast {other:#010x} has no port; its shapes are skipped"),
        };
    }
    Err(data_bail("convex_ray 0x002df110", format_args!("more than {MAX_SWEEP_DEPTH} nested sweep shapes at {shape:#010x}")))
}

/// Count the cast `shape` ran for `collision.stats` (`CONVEX_CASTS`).
fn count_cast(g: &impl Memory, world: &CollisionWorld, shape: u32) -> Result<(), Bail> {
    let (mut shape, mut swept) = (shape, false);
    for _ in 0..=MAX_SWEEP_DEPTH {
        let kind = match method(g, shape, 0x20)? {
            target::SWEEP_CAST => {
                (shape, swept) = (rd(g, shape.wrapping_add(0x30))?, true);
                continue;
            }
            target::POLYGON_CAST => 0,
            target::VERTICES_CAST => 1,
            target::SPHERE_CAST => 2,
            target::CAPSULE_CAST => 3,
            target::BOX_CAST => 4,
            target::TRIANGLE_CAST => 5,
            _ => return Ok(()),
        };
        world.count_convex_cast(kind);
        if swept {
            world.count_convex_cast(6);
        }
        break;
    }
    Ok(())
}

/// `ucomiss`: a NaN operand declines rather than modelling which raise IE.
fn ucomiss(fp: &mut Fp, a: u32, b: u32) -> Result<Ordering, Bail> {
    let nan = |x: u32| x & 0x7fff_ffff > 0x7f80_0000;
    if nan(a) || nan(b) {
        return Err(Bail::Float);
    }
    fp.comiss(a, b).ok_or(Bail::Float)
}

fn gt(fp: &mut Fp, a: u32, b: u32) -> bool {
    fp.comiss(a, b) == Some(Ordering::Greater)
}

/// A binary32 value the x87 sequence may take: zero or normal.
fn plain32(bits: u32) -> bool {
    let e = (bits >> 23) & 0xff;
    bits & 0x7fff_ffff == 0 || (e != 0 && e != 0xff)
}

/// `fld; fmul` the three squares, `faddp` them as `(z² + y²) + x²`,
/// `fsqrt`, then `fst m32`: the stored length and `|st0|`. Declines a
/// result the host formats would not round as the x87 does.
fn x87_length(precision: Precision, [x, y, z]: [u32; 3]) -> Result<(u32, Magnitude), Bail> {
    if ![x, y, z].iter().all(|&b| plain32(b)) {
        return Err(Bail::Float);
    }
    match precision {
        Precision::Single => {
            let f = f32::from_bits;
            let ok = |r: f32, nonzero: bool| plain32(r.to_bits()) && (r != 0.0 || !nonzero);
            let (sz, sy, sx) = (f(z) * f(z), f(y) * f(y), f(x) * f(x));
            for (s, v) in [(sz, z), (sy, y), (sx, x)] {
                if !ok(s, f(v) != 0.0) {
                    return Err(Bail::Float);
                }
            }
            let sum = (sz + sy) + sx;
            if !plain32(sum.to_bits()) {
                return Err(Bail::Float);
            }
            let r = sum.sqrt();
            Ok((r.to_bits(), Magnitude::Host(f64::from(r.abs()))))
        }
        Precision::Double => {
            // Squares of binary32 values are exact and in range in binary64.
            let f = |b: u32| f64::from(f32::from_bits(b));
            let r = ((f(z) * f(z) + f(y) * f(y)) + f(x) * f(x)).sqrt();
            let stored = r as f32;
            if !plain32(stored.to_bits()) || (stored == 0.0 && r != 0.0) {
                return Err(Bail::Float);
            }
            Ok((stored.to_bits(), Magnitude::Host(r.abs())))
        }
        Precision::Extended => {
            // On the x87 model: the 64-bit sum can round where binary64's
            // would not.
            let fpu = X87::new(EXTENDED_CONTROL);
            let square = |b: u32| fpu.mul(fpu.load32(b), fpu.load32(b));
            let r = fpu.sqrt(fpu.add(fpu.add(square(z), square(y)), square(x)));
            let stored = fpu.store32(r);
            let nonzero = [x, y, z].iter().any(|&b| b & 0x7fff_ffff != 0);
            if !plain32(stored) || (stored & 0x7fff_ffff == 0 && nonzero) {
                return Err(Bail::Float);
            }
            Ok((stored, Magnitude::Wide(fpu.abs(r))))
        }
    }
}

/// The masked, round-to-nearest control word at 64-bit precision.
const EXTENDED_CONTROL: u16 = 0x037f;

/// `|st0|` after [`x87_length`], in the format its precision left it.
enum Magnitude {
    Host(f64),
    Wide(St),
}

impl Magnitude {
    /// `min <= |st0|` as the `fcom` that follows decides it.
    fn at_least(&self, min: u32) -> bool {
        match *self {
            Magnitude::Host(m) => f64::from(f32::from_bits(min)) <= m,
            Magnitude::Wide(m) => {
                let fpu = X87::new(EXTENDED_CONTROL);
                matches!(fpu.compare(fpu.load32(min), m, false), Some(Ordering::Less | Ordering::Equal))
            }
        }
    }
}

/// `0x00120850` (eax the vector): the axis of the largest magnitude, z
/// before y before x on ties.
fn major_axis(fp: &mut Fp, n: [u32; 3]) -> usize {
    let [x, y, z] = n.map(|v| v & 0x7fff_ffff);
    // `fcomip`: `jb` is taken on less or unordered.
    let at_least = |a: u32, b: u32| f32::from_bits(a) >= f32::from_bits(b);
    if at_least(z, y) && fp.comiss(z, x).is_some_and(|o| o != Ordering::Less) {
        2
    } else if fp.comiss(y, x).is_some_and(|o| o != Ordering::Less) {
        1
    } else {
        0
    }
}

/// `0x0023a220` (edx the ring, ebx the point; count, tolerance; `ret 8`)
/// with tolerance 0: no edge has the point strictly on its right.
/// The pane break's shatter (`sim_bridge::sim_glass`) tests each shard with it.
pub fn inside(fp: &mut Fp, ring: &[[u32; 2]], p: [u32; 2]) -> bool {
    let limit = fp.sub(0, 0);
    let n = ring.len();
    for i in 0..n {
        let a = ring[i];
        let b = ring[if i + 1 >= n { 0 } else { i + 1 }];
        let dv = fp.sub(p[1], a[1]);
        let du = fp.sub(p[0], a[0]);
        let eu = fp.sub(b[0], a[0]);
        let ev = fp.sub(b[1], a[1]);
        let l = fp.mul(dv, eu);
        let r = fp.mul(du, ev);
        let c = fp.sub(l, r);
        if gt(fp, limit, c) {
            return false;
        }
    }
    true
}

/// `0x001edf50` (out, input, hit; `ret 0xc`): the structure polygon's ray.
/// The plane comes from the first three vertices (`(v1 - v0) x (v2 - v0)`),
/// normalised unless its x87 length is below `[0x0045dbdc]`. A ray
/// parallel to it has fraction 0. The fraction must be below the hit's and
/// within `[0, 1]`, and the hit point, projected by the normal's major
/// axis and sign (`0x00440b94`), inside the ring. A hit has the normal and
/// the fraction.
pub fn polygon_cast(
    g: &impl Memory,
    fp: &mut Fp,
    precision: Precision,
    shape: u32,
    input: u32,
    fraction: u32,
) -> Result<Option<Hit>, Bail> {
    let w = |off: u32| rd(g, input.wrapping_add(off));
    let (from, to) = ([w(0)?, w(4)?, w(8)?], [w(0x10)?, w(0x14)?, w(0x18)?]);
    let vertex = |i: u32| -> Result<[u32; 4], Bail> {
        let at = shape.wrapping_add(0x20 + 16 * i);
        Ok([rd(g, at)?, rd(g, at.wrapping_add(4))?, rd(g, at.wrapping_add(8))?, 0])
    };
    let (v0, v1, v2) = (vertex(0)?, vertex(1)?, vertex(2)?);
    let dz = fp.sub(to[2], from[2]);
    let dx = fp.sub(to[0], from[0]);
    let dy = fp.sub(to[1], from[1]);
    let e1x = fp.sub(v1[0], v0[0]);
    let e1z = fp.sub(v1[2], v0[2]);
    let e2x = fp.sub(v2[0], v0[0]);
    let e2z = fp.sub(v2[2], v0[2]);
    let e2y = fp.sub(v2[1], v0[1]);
    let a = fp.mul(e2y, e1z);
    let b = fp.mul(e1z, e2x);
    let e1y = fp.sub(v1[1], v0[1]);
    let c = fp.mul(e2z, e1y);
    let d = fp.mul(e1y, e2x);
    let mut nx = fp.sub(c, a);
    let e = fp.mul(e2y, e1x);
    let mut nz = fp.sub(e, d);
    let f = fp.mul(e2z, e1x);
    let mut ny = fp.sub(b, f);
    let (length, magnitude) = x87_length(precision, [nx, ny, nz])?;
    let min = rd(g, data::MIN_LENGTH)?;
    if !plain32(min) {
        return Err(Bail::Float);
    }
    if magnitude.at_least(min) {
        let inverse = fp.div(rd(g, data::ONE)?, length);
        nx = fp.mul(inverse, nx);
        ny = fp.mul(ny, inverse);
        nz = fp.mul(nz, inverse);
    }
    let px = fp.sub(from[0], v0[0]);
    let py = fp.sub(from[1], v0[1]);
    let pz = fp.sub(from[2], v0[2]);
    let sz = fp.mul(nz, dz);
    let sy = fp.mul(ny, dy);
    let s = fp.add(sz, sy);
    let sx = fp.mul(nx, dx);
    let denominator = fp.add(s, sx);
    let t = if ucomiss(fp, denominator, 0)? == Ordering::Equal {
        0
    } else {
        let qz = fp.mul(nz, pz);
        let qy = fp.mul(ny, py);
        let q = fp.add(qz, qy);
        let neg_one = rd(g, data::NEG_ONE)?;
        let qx = fp.mul(nx, px);
        let q = fp.add(q, qx);
        let scale = fp.div(neg_one, denominator);
        fp.mul(q, scale)
    };
    if !gt(fp, fraction, t) {
        return Ok(None);
    }
    let one = rd(g, data::ONE)?;
    let clamped = if gt(fp, 0, t) {
        0
    } else if gt(fp, t, one) {
        one
    } else {
        t
    };
    if ucomiss(fp, clamped, t)? != Ordering::Equal {
        return Ok(None);
    }
    let n = [nx, ny, nz];
    let axis = major_axis(fp, n);
    let flip = u32::from(gt(fp, n[axis], 0));
    let row = data::PROJECTION.wrapping_add((flip + 2 * axis as u32) * 6);
    let (u, v) = (rd_i16(g, row)?, rd_i16(g, row.wrapping_add(2))?);
    if !(0..3).contains(&u) || !(0..3).contains(&v) {
        return Err(data_bail(
            "polygon_cast 0x001edf50",
            format_args!("projection row {row:#010x} (axis {axis}, flip {flip}) has u {u}, v {v}, outside 0..3"),
        ));
    }
    let hx = fp.mul(t, dx);
    let hx = fp.add(hx, from[0]);
    let hy = fp.mul(dy, t);
    let hy = fp.add(hy, from[1]);
    let hz = fp.mul(dz, t);
    let hz = fp.add(hz, from[2]);
    let point = [hx, hy, hz];
    let count = rd(g, shape.wrapping_add(0x14))?;
    // Retail's projected ring is eight vertices on the stack and a ninth
    // smashes its return address, so no retail run has more. The ring here
    // is a Vec: a longer one is cast whole, up to the builder's own limit.
    if count > structure::MAX_RING {
        return Err(data_bail(
            "polygon_cast 0x001edf50",
            format_args!("shape {shape:#010x} has {count} ring vertices, over {}", structure::MAX_RING),
        ));
    }
    let mut ring = Vec::with_capacity(count as usize);
    for i in 0..count {
        let at = shape.wrapping_add(0x20 + 16 * i);
        ring.push([rd(g, at.wrapping_add(4 * u as u32))?, rd(g, at.wrapping_add(4 * v as u32))?]);
    }
    if !inside(fp, &ring, [point[u as usize], point[v as usize]]) {
        return Ok(None);
    }
    Ok(Some(Hit { normal: [nx, ny, nz, 0], key: 0, fraction: t }))
}

/// A plane's signed distance to a point, as `0x002fd5c0` sums it: `mulps`
/// the plane by the point, then `(y + x) + (z + d)` with `addss` in lane 0
/// and `addps` over the shuffled lanes (whose flags count too).
fn plane_distance(fp: &mut Fp, plane: [u32; 4], p: [u32; 4]) -> u32 {
    let m = fp.mul4(plane, p);
    let yx = fp.add(m[1], m[0]);
    let zd = fp.add(m[2], plane[3]);
    fp.add4([yx, m[1], m[1], m[1]], [zd, m[2], m[2], m[2]])[0]
}

/// `0x002fd5c0` (out, input, hit; `ret 0xc`): the convex vertices shape's
/// ray (Havok's vtable `0x00455d48`; Halo's `0x00456008` is a physics
/// model's polyhedron, `phmo` shape type 4). It clips the ray against each
/// plane `(n, d)` of the array at `+0xd4` (count `+0xd8`), last first:
/// both ends' distances in SSE ([`plane_distance`]), each tested against
/// `[0x0045dbd8]` (zero) by the x87. Both ends outside a plane miss; both
/// inside go on. Otherwise `t = start / (start - end)` in the x87's
/// precision: an entering plane at or past the entry fraction (from `-1`)
/// takes it and gives the normal; a leaving one not below the exit
/// fraction (from the hit's) takes that. An exit below the entry misses.
/// A hit is an entry at or past zero: the whole plane as the normal (its
/// `d` in lane 3), key `-1` and the entry fraction. The x87 runs on
/// `fpu`, which gathers the flags it raises; NaN operands run as the x87
/// orders them (unordered).
pub fn vertices_cast(
    g: &impl Memory,
    fp: &mut Fp,
    fpu: &X87,
    shape: u32,
    input: u32,
    fraction: u32,
) -> Result<Option<Hit>, Bail> {
    use Ordering::{Equal, Greater, Less};
    // `dec edx; js`: the count as signed.
    let last = (rd(g, shape.wrapping_add(0xd8))? as i32).wrapping_sub(1);
    if last < 0 {
        return Ok(None);
    }
    let planes = rd(g, shape.wrapping_add(0xd4))?;
    let (from, to) = (vec4(g, input)?, vec4(g, input.wrapping_add(0x10))?);
    let zero = rd(g, layout::ZERO)?;
    // `fld m32; fcomp m32`: C0 is set below and unordered.
    let below = |v: u32| !matches!(fpu.compare(fpu.load32(v), fpu.load32(zero), false), Some(Greater | Equal));
    // `fld start; fsub end; fdivr start`.
    let crossing = |start: u32, end: u32| fpu.div(fpu.load32(start), fpu.sub(fpu.load32(start), fpu.load32(end)));
    let (mut enter, mut exit) = (0xbf80_0000u32, fraction);
    // `xmm5`, from an unwritten stack slot until an entering plane.
    let mut normal = None;
    for i in (0..=last as u32).rev() {
        let plane = vec4(g, planes.wrapping_add(16 * i))?;
        let start = plane_distance(fp, plane, from);
        let end = plane_distance(fp, plane, to);
        match (below(start), below(end)) {
            (false, false) => return Ok(None),
            (true, true) => continue,
            (false, true) => {
                let t = crossing(start, end);
                // `fld enter; fcomp st(1); test ah, 0x41; jp`.
                if matches!(fpu.compare(fpu.load32(enter), t, false), Some(Less | Equal)) {
                    enter = fpu.store32(t);
                    normal = Some(plane);
                }
            }
            (true, false) => {
                let t = crossing(start, end);
                // `fld exit; fcomp st(1); test ah, 5; jnp`.
                if fpu.compare(fpu.load32(exit), t, false) != Some(Less) {
                    exit = fpu.store32(t);
                }
            }
        }
        if fpu.compare(fpu.load32(exit), fpu.load32(enter), false) == Some(Less) {
            return Ok(None);
        }
    }
    if fpu.compare(fpu.load32(enter), fpu.load32(zero), false) == Some(Less) {
        return Ok(None);
    }
    // An entry at or past `[0x0045dbd8]` came from a plane unless that
    // constant is below -1: retail would return its stack garbage.
    let normal = normal.ok_or_else(|| {
        data_bail("vertices_cast 0x002fd5c0", format_args!("a hit at {enter:#010x} from no plane (zero {zero:#010x})"))
    })?;
    Ok(Some(Hit { normal, key: u32::MAX, fraction: enter }))
}

/// `0x001829b0`, `ret 8`: Halo's phantom ray collector. `this+8` is the
/// result (`+0x0c` the ray's direction, `+0x18` fraction, `+0x1c` normal),
/// `this+0x0c` an object to ignore (`-1` none). A hit below one and the
/// result's fraction, not on the ignored object (the root body's owner at
/// `+0x20` when `+0x18` is 1, `0x001cf280`), and facing the ray is kept:
/// the hit byte `+0x10`, the result and the early-out fraction `+4`.
pub fn phantom_collector(
    g: &mut impl CollisionMemory,
    fp: &mut Fp,
    this: u32,
    body: u32,
    hit: &Hit,
) -> Result<u32, Bail> {
    let one = rd(g, data::ONE)?;
    if !gt(fp, one, hit.fraction) {
        return Ok(this);
    }
    let f = hit.fraction;
    let out = rd(g, this.wrapping_add(8))?;
    if !gt(fp, rd(g, out.wrapping_add(0x18))?, f) {
        return Ok(this);
    }
    let ignored = rd(g, this.wrapping_add(0x0c))?;
    if ignored != u32::MAX {
        // `0x00183da0`: up the parents at `+0x0c`.
        let mut root = body;
        loop {
            let parent = rd(g, root.wrapping_add(0x0c))?;
            if parent == 0 {
                break;
            }
            root = parent;
        }
        let owner = if rd(g, root.wrapping_add(0x18))? == 1 {
            rd(g, root.wrapping_add(0x20))?
        } else {
            0
        };
        if owner != 0 && object_of(g, owner)? == ignored {
            return Ok(this);
        }
    }
    let n = hit.normal;
    let z = fp.mul(rd(g, out.wrapping_add(0x14))?, n[2]);
    let y = fp.mul(rd(g, out.wrapping_add(0x10))?, n[1]);
    let x = fp.mul(rd(g, out.wrapping_add(0x0c))?, n[0]);
    let zy = fp.add(z, y);
    let facing = fp.add(zy, x);
    if !gt(fp, 0, facing) {
        return Ok(this);
    }
    wr(g, this.wrapping_add(0x10), &[1])?;
    wr32(g, out.wrapping_add(0x18), f)?;
    let out = rd(g, this.wrapping_add(8))?;
    for (k, &c) in n[..3].iter().enumerate() {
        wr32(g, out.wrapping_add(0x1c + 4 * k as u32), c)?;
    }
    wr32(g, this.wrapping_add(4), f)?;
    Ok(this)
}

/// `0x001cf280` (ecx the owner): the word after the first `0x2001` tag in
/// the owner's `{+0x30 address, +0x34 count}` pairs, else 0.
fn object_of(g: &impl Memory, owner: u32) -> Result<u32, Bail> {
    let count = rd(g, owner.wrapping_add(0x34))? as i32;
    let pairs = rd(g, owner.wrapping_add(0x30))?;
    for i in 0..count.max(0) as u32 {
        let at = pairs.wrapping_add(8 * i);
        if rd(g, at)? == 0x2001 {
            return rd(g, at.wrapping_add(4));
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests;
