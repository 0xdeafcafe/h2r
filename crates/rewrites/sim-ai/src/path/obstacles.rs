//! The discs round a way (lane 5): `2c0d60` (`RouteCut::build_discs`) and the four marker collectors it
//! calls, `26f8f0`, `26f930`, `26fbf0` and `26fe20` (docs/rewrites/sim-ai/ai-boundary.md, "Lanes for B", row 5).
//!
//! ```text
//! 2c0d60 build_discs: bb050 lists the objects near the start; per object
//!   1  hidden, the actor's own targets, the object's kind (biped, vehicle, 7, 11): skip, or note its rapport
//!   2  within reach of the point?  its definition not flagged?
//!   3  what the movement flags and the object's tag block say: F14 (kind bits), F30 (8), A10 (report)
//!   4  the markers (26f930, 26fbf0, 26fe20): facing the aim and near the point: F14 |= 0x40, 0x100, 0x80
//!   5  the actor's gaze at a biped or vehicle: F14 |= 0x200, extra radius 4
//!   6  the definition's spheres (the tag block at def.def.+0x24): each one, moved by the object's matrix or the
//!      node's, adds one disc (2c0d00) to the search set, or to the report set when A10
//! ```
//!
//! The guest's object table, actor array, definitions, prop references and unit table are read where they are
//! ([`super::gm`]'s way): [`Scene`] is the one place that reaches them and the callees outside the AI, so the
//! walk is a plain function over it and a test answers it from a map. `b9ce0` and `b8bd0` are reads of the object
//! table alone and are ported here ([`hidden`], [`node_matrix_at`]); `142570` is [`apply_matrix`].
//!
//! Every SSE step is an `f32` operation in retail's operand order; the x87 sequences (the cone test and the
//! marker alignment) run at 53-bit precision through [`fp`], as retail does.

// A comparison written `!(a > b)` is retail's `comiss; jbe`: a NaN takes the branch.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use std::cmp::Ordering;

use super::discs::add_disc;
use super::route::{BuildDiscs, DiscSet};
use crate::fp::{self, St, X87};
use crate::x::obj::Marker;

/// `[0x4e0300]`: the object array (`+0x44` the headers, 12 bytes each, `+8` the body).
const OBJECTS: u32 = 0x004e_0300;
/// `[0x4f55f0]`: the actor array (`+0x44` the records, `0x888` bytes each).
const ACTORS: u32 = 0x004f_55f0;
/// `[0x4e3b44]`: the definitions (16 bytes each, `+8` the body).
const DEFINITIONS: u32 = 0x004e_3b44;
/// `[0x502418]`: the prop references (`+0x44`, `0x3c` bytes each).
const PROP_REFS: u32 = 0x0050_2418;
/// `[0x51e9b8]`: the unit table (`+0x44`, `0xa0` bytes each).
const UNITS: u32 = 0x0051_e9b8;
/// The type mask `bb050` is asked for.
const OBJECT_TYPES: u32 = 0x8c3;
/// How many discs a set holds (`cmp cx, 0x40`).
const DISC_LIMIT: usize = 64;
/// How many markers a collector asks for (`mov eax, 0x20`).
const MARKERS: i16 = 0x20;
/// `[0x45ddac]`, `[0x45dfd8]`: the cosines the actor's aim is tested against.
const NEAR_AIM: f32 = 0.95;
const WIDE_AIM: f32 = 0.866_025_4;
/// `[0x45dc1c]`: the offset of the probe above the point, in the up vector's units.
const PROBE: f32 = 0.05;
/// `[0x45e22c]`: `sqrt(0.5)`.
const SQRT_HALF: f32 = 0.707_106_77;
/// `[0x45dc84]`: how well a marker's normal must line up with the aim.
const ALIGNED: f32 = 0.9;
/// `[0x45dc5c]` and `[0x45debc]`: `0.2` and `-0.2`.
const FIFTH: f32 = 0.2;

/// What the walk reaches: the guest's memory and the callees outside the AI.
#[allow(async_fn_in_trait)]
pub trait Scene {
    /// Reads guest memory.
    fn read(&mut self, at: u32, out: &mut [u8]);
    /// `bb050` (the list bits 1, the type mask, the location's two words, the centre, the radius): the objects.
    async fn visit(&mut self, location: [u32; 2], centre: [f32; 3], radius: f32) -> Vec<u32>;
    /// `11bed0`: the location of a point, as the two words (`leaf`, `cluster | bsp << 16`).
    async fn location(&mut self, point: [f32; 3]) -> [u32; 2];
    /// `b9dd0`: the object's position.
    async fn position(&mut self, object: u32) -> [f32; 3];
    /// `ba160`: the object's world matrix.
    async fn matrix(&mut self, object: u32) -> [u32; 13];
    /// `25d810` (flag clear): the actor's prop reference to the object, all ones for none.
    async fn prop_reference(&mut self, object: u32, actor: u32) -> u32;
    /// `1df560`: whether two teams stand apart.
    async fn apart(&mut self, a: i16, b: i16) -> bool;
    /// `b8d30`: the object's markers of a name, at most `capacity`.
    async fn markers(&mut self, object: u32, name: u32, capacity: u32) -> Vec<Marker>;

    fn r8(&mut self, at: u32) -> u8 {
        let mut b = [0u8; 1];
        self.read(at, &mut b);
        b[0]
    }
    fn r16(&mut self, at: u32) -> u16 {
        let mut b = [0u8; 2];
        self.read(at, &mut b);
        u16::from_le_bytes(b)
    }
    fn r32(&mut self, at: u32) -> u32 {
        let mut b = [0u8; 4];
        self.read(at, &mut b);
        u32::from_le_bytes(b)
    }
    fn rf(&mut self, at: u32) -> f32 {
        f32::from_bits(self.r32(at))
    }
    fn rv3(&mut self, at: u32) -> [f32; 3] {
        [self.rf(at), self.rf(at + 4), self.rf(at + 8)]
    }
}

/// The header of the object `handle` (the low word indexes, no salt compare): where it is in the array.
fn header_at<S: Scene>(s: &mut S, handle: u32) -> u32 {
    let array = s.r32(OBJECTS);
    let headers = s.r32(array + 0x44);
    headers.wrapping_add((handle & 0xffff).wrapping_mul(12))
}

/// The body of the object `handle`.
fn object_at<S: Scene>(s: &mut S, handle: u32) -> u32 {
    let h = header_at(s, handle);
    s.r32(h + 8)
}

/// The actor record `[[0x4f55f0] + 0x44] + (handle & 0xffff) * 0x888`.
fn actor_at<S: Scene>(s: &mut S, handle: u32) -> u32 {
    let array = s.r32(ACTORS);
    let records = s.r32(array + 0x44);
    records.wrapping_add((handle & 0xffff).wrapping_mul(0x888))
}

/// The definition `index` names: `[[0x4e3b44] + (index & 0xffff) * 16 + 8]`.
fn definition_at<S: Scene>(s: &mut S, index: u32) -> u32 {
    let table = s.r32(DEFINITIONS);
    s.r32(table.wrapping_add((index & 0xffff) << 4).wrapping_add(8))
}

/// `b9ce0` (`ecx` an object): whether the object or one of its parents is hidden: its header's flag `0x10`,
/// or bit 0 of the byte at `+4` of its body; the walk goes to the parent at `+0x14` until none.
pub fn hidden<S: Scene>(s: &mut S, object: u32) -> bool {
    let mut handle = object;
    loop {
        let h = header_at(s, handle);
        let body = s.r32(h + 8);
        if s.r8(h + 2) & 0x10 != 0 || s.r8(body + 4) & 1 != 0 {
            return true;
        }
        handle = s.r32(body + 0x14);
        if handle == u32::MAX {
            return false;
        }
    }
}

/// `b8bd0` (`eax` an object, stack 0 a node): the address of the node's 0x34-byte matrix, from the word at
/// `+0x116` of the object's body (a signed offset).
pub fn node_matrix_at<S: Scene>(s: &mut S, object: u32, node: i16) -> u32 {
    let body = object_at(s, object);
    let offset = i32::from(s.r16(body + 0x116) as i16);
    body.wrapping_add(offset as u32).wrapping_add((i32::from(node) * 0x34) as u32)
}

/// `142570` (`eax` a point, `edx` the out, stack 0 a matrix of 13 words: the scale, three rows, the translation):
/// the point scaled (unless the scale is exactly 1), rotated and moved. Each component is
/// `((m_z * z + m_y * y) + m_x * x) + t`.
pub fn apply_matrix(m: &[u32; 13], point: [f32; 3]) -> [f32; 3] {
    let f = |i: usize| f32::from_bits(m[i]);
    let [mut x, mut y, mut z] = point;
    if f(0) != 1.0 {
        let scale = f(0);
        x = scale * x;
        y = scale * y;
        z = scale * z;
    }
    [
        ((f(7) * z + f(4) * y) + f(1) * x) + f(10),
        ((f(8) * z + f(5) * y) + f(2) * x) + f(11),
        ((f(9) * z + f(6) * y) + f(3) * x) + f(12),
    ]
}

fn mf(m: &Marker, offset: usize) -> f32 {
    f32::from_bits(m[offset / 4])
}

/// `26f8f0` (`ecx` a marker): whether its vector at `+0x3c` points up (`[[0x4687b0]]`) with a cosine above 0.95.
pub fn faces_up(m: &Marker) -> bool {
    let up = fp::UP;
    let a = up[2] * mf(m, 0x44);
    let b = up[1] * mf(m, 0x40);
    let c = mf(m, 0x3c) * up[0];
    (a + b) + c > NEAR_AIM
}

/// What a collector appends: `name`'s markers, at most `room` of them.
async fn append<S: Scene>(s: &mut S, out: &mut Vec<Marker>, object: u32, name: u32) {
    let room = (MARKERS - out.len() as i16) as u32;
    let more = s.markers(object, name, room).await;
    out.extend(more);
}

/// `26f930` (`eax` 0x20, stack: an object, the records out, a mask): the markers of `0x0f000526` when the mask's
/// bit 0 is set, then (when fewer than 0x20) those of `0x11000527` when bit 1 is.
pub async fn collect_a<S: Scene>(s: &mut S, object: u32, mask: u32) -> Vec<Marker> {
    let mut out = Vec::new();
    if mask & 1 != 0 {
        append(s, &mut out, object, 0x0f00_0526).await;
    }
    if (out.len() as i16) < MARKERS && mask & 2 != 0 {
        append(s, &mut out, object, 0x1100_0527).await;
    }
    out
}

/// `26fbf0`: the markers of `0x0f00052a` (mask bit 5), `0x1100052b` (bit 6) and `0x1000052c` (bit 7), each
/// while fewer than 0x20 are held. The later two are asked for only after the first was (the room test comes
/// first).
pub async fn collect_b<S: Scene>(s: &mut S, object: u32, mask: u32) -> Vec<Marker> {
    let mut out = Vec::new();
    if mask & 0x20 != 0 {
        append(s, &mut out, object, 0x0f00_052a).await;
    }
    if (out.len() as i16) < MARKERS {
        if mask & 0x40 != 0 {
            append(s, &mut out, object, 0x1100_052b).await;
        }
        if (out.len() as i16) < MARKERS && mask as u8 & 0x80 != 0 {
            append(s, &mut out, object, 0x1000_052c).await;
        }
    }
    out
}

/// `26fe20`: the markers of `0x1100052f` (mask bit 11) and then `0x10000530` (bit 12).
pub async fn collect_c<S: Scene>(s: &mut S, object: u32, mask: u32) -> Vec<Marker> {
    let mut out = Vec::new();
    if mask & 0x800 != 0 {
        append(s, &mut out, object, 0x1100_052f).await;
    }
    if (out.len() as i16) < MARKERS && mask & 0x1000 != 0 {
        append(s, &mut out, object, 0x1000_0530).await;
    }
    out
}

/// `fcomip` then `jae`: the first is not below the second (an unordered compare is below).
fn at_least(x: &X87, a: St, b: St) -> bool {
    matches!(x.compare(a, b, false), Some(Ordering::Greater | Ordering::Equal))
}

/// The marker's normal (`+0x48`) against the aim: `((n_z * a_z + n_y * a_y) + n_x * a_x)` on the x87, and its
/// magnitude is at least 0.9.
fn aligned(m: &Marker, aim: [f32; 3]) -> bool {
    let x = fp::x87();
    let n = |o: usize| fp::ld(&x, mf(m, o));
    let dot = x.add(
        x.add(x.mul(n(0x50), fp::ld(&x, aim[2])), x.mul(n(0x4c), fp::ld(&x, aim[1]))),
        x.mul(n(0x48), fp::ld(&x, aim[0])),
    );
    at_least(&x, x.abs(dot), fp::ld(&x, ALIGNED))
}

/// The marker's distance along its own axis from the point: `((m5c * dz + m58 * dy) + m54 * dx)` with `d` the
/// point less the marker's position (`+0x60`).
fn along(m: &Marker, point: [f32; 3]) -> f32 {
    let dz = point[2] - mf(m, 0x68);
    let dy = point[1] - mf(m, 0x64);
    let dx = point[0] - mf(m, 0x60);
    let a = mf(m, 0x5c) * dz;
    let b = mf(m, 0x58) * dy;
    let c = mf(m, 0x54) * dx;
    (a + b) + c
}

/// The first marker `test` takes and its answer is true.
fn first(markers: &[Marker], mut test: impl FnMut(&Marker) -> bool) -> bool {
    markers.iter().any(|m| faces_up(m) && test(m))
}

/// Whether `v`, the other actor's facing, lies beyond the cone of `d`: `d . v` (stored as an `f32`) is above
/// `|v| * sqrt(0.5)`, on the x87 (`2c1130` to `2c1165`).
fn beyond_cone(d: [f32; 3], v: [f32; 3]) -> bool {
    let x = fp::x87();
    let l = |f: f32| fp::ld(&x, f);
    let dot = x.add(x.add(x.mul(l(d[2]), l(v[2])), x.mul(l(d[1]), l(v[1]))), x.mul(l(d[0]), l(v[0])));
    let dot = f32::from_bits(x.store32(dot));
    let length = fp::length3(&x, l(v[0]), l(v[1]), l(v[2]));
    let scaled = x.mul(length, l(SQRT_HALF));
    fp::above(&x, l(dot), scaled)
}

/// What an actor's rapport with an object adds: whether they are friends (not apart), and the radius the disc
/// is widened by (1 for a friend of an actor with a target, else 0.5 for an actor with `+0x223`, else none).
async fn rapport<S: Scene>(s: &mut S, actor: u32, apart: bool) -> (bool, f32) {
    let targeted = s.r32(actor + 0x26c) != u32::MAX;
    let tough = s.r8(actor + 0x223) != 0;
    let extra = if targeted {
        if !apart {
            1.0
        } else if tough {
            0.5
        } else {
            0.0
        }
    } else if apart && tough {
        0.5
    } else {
        0.0
    };
    (!apart, extra)
}

/// What the walk holds for every object.
struct Frame {
    /// The actor's handle, none for -1.
    handle: u32,
    flags: u32,
    /// The request's movement block.
    movement: u32,
    point: [f32; 3],
    reach: f32,
    aim: [f32; 3],
    /// The two objects to leave out (words 9 and 10).
    skip: [u32; 2],
    /// `[esp+24]`: the actor record, 0 for none.
    actor: u32,
    /// `[esp+44]`: the actor's unit body when its type byte is 0, else 0.
    body: u32,
    /// `[esp+13]`: the actor's vector is within 0.95 of the aim (true without one).
    near: bool,
    /// `[esp+11]`: the same within 0.866.
    wide: bool,
    /// `[esp+21]`: the actor has a target (`+0x26c`).
    targeted: bool,
    /// `[esp+60]`, `[esp+58]`, `[esp+40]`, `[esp+48]`: words of the movement block.
    levels: [i16; 4],
}

/// `2c0d60`: the discs for the objects round the point (`call.discs` the search set, `call.report` the report).
pub async fn build_discs<S: Scene>(s: &mut S, call: &mut BuildDiscs<'_>) {
    let mut f = Frame {
        handle: call.handle,
        flags: call.flags,
        movement: call.movement_at,
        point: call.point,
        reach: call.reach,
        aim: call.aim,
        skip: call.args,
        actor: 0,
        body: 0,
        near: true,
        wide: true,
        targeted: false,
        levels: [0; 4],
    };
    if f.handle != u32::MAX {
        let actor = actor_at(s, f.handle);
        f.actor = actor;
        let unit_handle = s.r32(actor + 0x18);
        let unit = object_at(s, unit_handle);
        if let Some(v) = call.actor {
            let a = f.aim;
            let dot = (a[2] * v[2] + a[1] * v[1]) + a[0] * v[0];
            f.near = dot > NEAR_AIM;
            f.wide = dot > WIDE_AIM;
        }
        f.targeted = s.r32(actor + 0x26c) != u32::MAX;
        if s.r8(unit + 0xaa) == 0 {
            f.body = unit;
        }
        let m = f.movement;
        if m != 0 {
            let w = f.flags as u8;
            if w & 1 != 0 {
                f.levels[0] = s.r16(m + 0xe) as i16;
            }
            if w & 4 != 0 {
                f.levels[1] = s.r16(m + 0x10) as i16;
            }
            if w & 2 != 0 {
                f.levels[2] = s.r16(m + 0x12) as i16;
                f.levels[3] = s.r16(m + 0x14) as i16;
            }
        }
    }
    let location = if f.skip[0] != u32::MAX {
        let body = object_at(s, f.skip[0]);
        [s.r32(body + 0x28), s.r32(body + 0x2c)]
    } else {
        let up = fp::UP;
        let p = f.point;
        let probe = [up[0] * PROBE + p[0], up[1] * PROBE + p[1], up[2] * PROBE + p[2]];
        s.location(probe).await
    };
    let objects = s.visit(location, f.point, f.reach).await;
    for object in objects {
        consider(s, &f, call, object).await;
    }
}

/// One object of the list (`2c0f68` to `2c1bd2`).
async fn consider<S: Scene>(s: &mut S, f: &Frame, call: &mut BuildDiscs<'_>, object: u32) {
    let body = object_at(s, object);
    // `[esp+28]`, `[esp+12]`, `[esp+22]`, `[esp+23]`.
    let mut extra = 0.0f32;
    let mut friend = false;
    let mut want_1 = false;
    let mut want_4 = false;
    if object == f.skip[0] || object == f.skip[1] {
        return;
    }
    let state = s.r32(body + 4);
    if (state >> 22) & 1 != 0 {
        want_4 = true;
    } else if (state >> 23) & 1 != 0 {
        return;
    }
    if hidden(s, object) {
        return;
    }
    if f.body != 0 && s.r8(f.body + 0x3dc) == 1 && object == s.r32(f.body + 0x448) {
        return;
    }
    let kind = i32::from(s.r8(body + 0xaa) as i8);
    match kind {
        0 => {
            if (s.r8(body + 0x10a) >> 2) & 1 != 0 {
                return;
            }
            if f.handle != u32::MAX {
                let reference = s.prop_reference(object, f.handle).await;
                if reference != u32::MAX {
                    let array = s.r32(PROP_REFS);
                    let records = s.r32(array + 0x44);
                    if (s.r16(records + (reference & 0xffff) * 0x3c + 0x24) as i16) < 1 {
                        return;
                    }
                }
            }
            let owner = s.r32(body + 0x12c);
            if owner != u32::MAX {
                let other = actor_at(s, owner);
                let apart = if f.actor != 0 {
                    let mine = s.r16(f.actor + 0x24) as i16;
                    let theirs = s.r16(other + 0x24) as i16;
                    s.apart(theirs, mine).await
                } else {
                    false
                };
                if s.r8(other + 0x5d0) != 0 && (f.actor == 0 || s.r32(f.actor + 0x26c) == u32::MAX) {
                    let at = s.position(object).await;
                    let mut d = [at[0] - f.point[0], at[1] - f.point[1], at[2] - f.point[2]];
                    if fp::normalise3(&mut d) > 0.0 {
                        let facing = s.rv3(other + 0x5ec);
                        if beyond_cone(d, facing) {
                            return;
                        }
                    }
                }
                if f.actor != 0 {
                    (friend, extra) = rapport(s, f.actor, apart).await;
                } else {
                    friend = true;
                }
            } else if f.actor != 0 && s.r32(body + 0x13c) != u32::MAX {
                let team = s.r16(f.actor + 0x24) as i16;
                let apart = s.apart(team, 1).await;
                (friend, extra) = rapport(s, f.actor, apart).await;
            }
        }
        1 => {
            if f.actor != 0 && s.r32(f.actor + 0x26c) == u32::MAX {
                let theirs = s.r16(body + 0x138) as i16;
                let mine = s.r16(f.actor + 0x24) as i16;
                if theirs == mine || !s.apart(theirs, mine).await {
                    friend = true;
                }
            }
        }
        7 => {
            let tag = s.r32(body);
            let definition = definition_at(s, tag);
            let word = s.r16(definition + 0x11e);
            if word & 1 == 0 {
                want_1 = true;
            } else if word & 2 != 0 {
                let scale = s.rf(body + 0x140);
                if scale == 1.0 || s.r8(body + 0x1cc) & 1 == 0 {
                    want_1 = true;
                }
            }
        }
        0xb => {
            let unit = s.r32(body + 0xb4);
            if unit != u32::MAX {
                let array = s.r32(UNITS);
                let units = s.r32(array + 0x44);
                if (s.r8(units + (unit & 0xffff) * 160 + 0x1c) as i8) <= 1 {
                    return;
                }
            }
        }
        _ => {}
    }

    // Within reach of the point?
    let c = [s.rf(body + 0x30), s.rf(body + 0x34), s.rf(body + 0x38)];
    let reach = s.rf(body + 0x3c) + f.reach;
    let (dx, dy, dz) = (c[0] - f.point[0], c[1] - f.point[1], c[2] - f.point[2]);
    let squared = (dz * dz + dy * dy) + dx * dx;
    if !(reach * reach >= squared) {
        return;
    }
    let tag = s.r32(body);
    let definition = definition_at(s, tag);
    if (s.r8(definition + 2) >> 3) & 1 != 0 {
        return;
    }

    let mut notes = 0u32; // [esp+14]
    let mut hidden_set = 0u32; // [esp+30]
    let mut to_report = false; // [esp+10]
    let mut gate = 0u32; // [esp+5c]
    let m = f.movement;
    let skipped = s.r32(m + 0x18) == object || friend;
    if !skipped {
        let count = s.r32(definition + 0x5c) as i32;
        let mut level: i16 = 0;
        let mut enabled = true;
        let mut level_known = false;
        if count > 0 {
            gate = s.r32(definition + 0x60);
            let gate_flags = s.r8(gate);
            let ready = s.rf(body + 0xec);
            if gate_flags & 2 != 0 && !(0.0 < ready) {
                enabled = false;
            } else {
                level = s.r16(gate + 0xc) as i16;
                level_known = level != 0;
            }
        }
        if !level_known {
            let unit = s.r32(body + 0xb4);
            if unit != u32::MAX {
                let array = s.r32(UNITS);
                let units = s.r32(array + 0x44);
                level = i16::from(s.r8(units + (unit & 0xffff) * 160 + 0x1c) as i8);
            }
            if !enabled {
                return;
            }
        }
        if level > 0 {
            if f.levels[0] >= level {
                return;
            }
            if f.levels[1] >= level && f.wide {
                notes = 0x10;
                to_report = true;
            } else if !(f.levels[2] > level) && !(f.levels[3] < level) && s.r8(body + 0xaa) != 0 {
                notes = 0x20;
                to_report = true;
            }
        }
        let mask = u32::from(s.r16(m + 4));
        if f.flags & 8 != 0 && f.near {
            let markers = collect_a(s, object, mask).await;
            let hit = first(&markers, |r| {
                let d = along(r, f.point);
                !(d < -FIFTH) && mf(r, 0x6c) + FIFTH > d && aligned(r, f.aim)
            });
            if hit {
                notes |= 0x40;
                to_report = true;
            }
        }
        if f.flags & 0x10 != 0 && f.wide {
            let markers = collect_b(s, object, mask).await;
            let hit = first(&markers, |r| {
                let d = along(r, f.point);
                !(d < 0.1) && mf(r, 0x6c) - 0.1 > d && aligned(r, f.aim)
            });
            if hit {
                notes |= 0x100;
                to_report = true;
            }
        }
        if f.flags & 0x20 != 0 && f.wide {
            let markers = collect_c(s, object, mask).await;
            if markers.iter().any(faces_up) {
                notes |= 0x80;
                to_report = true;
            }
        }
        // The actor's gaze at a biped or vehicle, when it has a target.
        if f.actor != 0 && s.r32(f.actor + 0x26c) != u32::MAX && (1u32 << (s.r8(body + 0xaa) & 31)) & 3 != 0 {
            let at = s.position(object).await;
            let a = f.aim;
            let toward = ((at[2] - f.point[2]) * a[2] + (at[0] - f.point[0]) * a[0]) + a[1] * (at[1] - f.point[1]);
            if toward > 0.0 && s.r32(body + 0x248) != u32::MAX {
                let theirs = s.r16(body + 0x138);
                let mine = s.r16(f.actor + 0x24);
                if theirs == mine || !s.apart(theirs as i16, mine as i16).await {
                    let mut seen = None;
                    let carried_handle = s.r32(body + 0x248);
                    let carried = object_at(s, carried_handle);
                    let carrier = s.r32(carried + 0x12c);
                    if carrier != u32::MAX {
                        let actor = actor_at(s, carrier);
                        if s.r8(actor + 0x5d0) != 0 {
                            let v = s.rv3(actor + 0x5ec);
                            seen = Some(((v[2] * a[2]) + (v[1] * a[1])) + a[0] * v[0] > 0.0);
                        }
                    }
                    let own = match seen {
                        Some(true) => true,
                        _ => {
                            let v = [s.rf(body + 0x88), s.rf(body + 0x8c), s.rf(body + 0x90)];
                            ((v[2] * a[2]) + (v[1] * a[1])) + a[0] * v[0] > 0.0
                        }
                    };
                    if own {
                        notes |= 0x200;
                        extra = 4.0;
                        to_report = true;
                    }
                }
            }
        }
        if gate != 0 && f.flags & 0x40 != 0 && s.r8(gate) & 2 != 0 {
            hidden_set = 8;
        }
    }

    // The spheres: `def.[+0x38].[+0xc].[+0x24]` of them, each a disc.
    let first_index = s.r32(definition + 0x38);
    if first_index == u32::MAX {
        return;
    }
    let second = definition_at(s, first_index);
    let third_index = s.r32(second + 0xc);
    if third_index == u32::MAX {
        return;
    }
    let spheres = definition_at(s, third_index);
    let count = s.r32(spheres + 0x24) as i32;
    if count <= 0 {
        return;
    }
    let world = s.matrix(object).await;
    let table = s.r32(spheres + 0x28);
    let mut k: i16 = 0;
    loop {
        let e = table.wrapping_add((k as u16 as u32) * 20);
        let sphere_flags = s.r8(e + 2);
        let wanted = (!want_1 || sphere_flags & 1 != 0) && (!want_4 || sphere_flags & 4 != 0) && (f.targeted || sphere_flags & 2 == 0);
        if wanted {
            let node = s.r16(e);
            let (matrix, scale) = if node != 0xffff {
                let at = node_matrix_at(s, object, node as i16);
                let mut w = [0u32; 13];
                for (i, v) in w.iter_mut().enumerate() {
                    *v = s.r32(at + 4 * i as u32);
                }
                (w, f32::from_bits(w[0]))
            } else {
                (world, f32::from_bits(world[0]))
            };
            let local = s.rv3(e + 4);
            let out = apply_matrix(&matrix, local);
            let radius = s.rf(e + 0x10) * scale;
            if let Some(near) = sphere_near(s, f, body, out, radius) {
                if to_report {
                    let radius = radius + extra;
                    add_disc(call.report, DISC_LIMIT, [out[0], out[1]], notes as u16, object, radius);
                } else {
                    let radius = radius + extra;
                    let flags = u32::from(near) | (notes | hidden_set);
                    add_disc(call.discs, DISC_LIMIT, [out[0], out[1]], flags as u16, object, radius);
                }
            }
        }
        k = k.wrapping_add(1);
        if i32::from(k) >= count {
            break;
        }
    }
}

/// `2c1a2d` to `2c1b4b`: whether a sphere at `out` of `radius` reaches the point's reach (`None` when it does
/// not); `Some(true)` when the object is a biped heading for the point (the aim leaves the object's vector at
/// `+0x88` above 2).
fn sphere_near<S: Scene>(s: &mut S, f: &Frame, body: u32, out: [f32; 3], radius: f32) -> Option<bool> {
    let (p, a) = (f.point, f.aim);
    let z = out[2];
    let one = 1.0f32;
    let top = (z + radius) + one;
    if p[2] > top && a[2] > -FIFTH {
        return None;
    }
    let bottom = (z - radius) - one;
    if bottom > p[2] && FIFTH > a[2] {
        return None;
    }
    let dz = z - p[2];
    let dy = out[1] - p[1];
    let dx = out[0] - p[0];
    let squared = ((dz * dz) * 4.0 + dy * dy) + dx * dx;
    let reach = radius + f.reach;
    if reach * reach < squared {
        return None;
    }
    let mut near = false;
    if s.r8(body + 0xaa) == 0 {
        let toward = (a[1] * dy + dz * a[2]) + a[0] * dx;
        if toward > 0.0 {
            let v = [s.rf(body + 0x88), s.rf(body + 0x8c), s.rf(body + 0x90)];
            if ((v[2] * a[2]) + (v[1] * a[1])) + a[0] * v[0] > 2.0 {
                near = true;
            }
        }
    }
    Some(near)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path::block_on;
    use crate::path::search::Disc;
    use std::collections::HashMap;

    const ARRAY: u32 = 0x1000;
    const HEADERS: u32 = 0x2000;
    const DEFS: u32 = 0x3000;
    const DEF_TABLE: u32 = 0x3800;
    const MOVEMENT: u32 = 0x4000;
    const OBJECT: u32 = 0x1_0003;

    /// Guest memory as a map, and the callees as fields.
    #[derive(Default)]
    struct Mock {
        mem: HashMap<u32, u8>,
        listed: Vec<u32>,
        markers: Vec<(u32, Vec<Marker>)>,
        asked: Vec<(u32, u32)>,
        located: Vec<[f32; 3]>,
        matrix: [u32; 13],
        position: [f32; 3],
        apart: bool,
    }

    impl Mock {
        fn put(&mut self, at: u32, bytes: &[u8]) {
            for (i, b) in bytes.iter().enumerate() {
                self.mem.insert(at + i as u32, *b);
            }
        }
        fn u8(&mut self, at: u32, v: u8) {
            self.put(at, &[v]);
        }
        fn u16(&mut self, at: u32, v: u16) {
            self.put(at, &v.to_le_bytes());
        }
        fn u32(&mut self, at: u32, v: u32) {
            self.put(at, &v.to_le_bytes());
        }
        fn f32(&mut self, at: u32, v: f32) {
            self.u32(at, v.to_bits());
        }
        fn vec3(&mut self, at: u32, v: [f32; 3]) {
            for (i, c) in v.into_iter().enumerate() {
                self.f32(at + 4 * i as u32, c);
            }
        }
    }

    impl Scene for Mock {
        fn read(&mut self, at: u32, out: &mut [u8]) {
            for (i, b) in out.iter_mut().enumerate() {
                *b = self.mem.get(&(at + i as u32)).copied().unwrap_or(0);
            }
        }
        async fn visit(&mut self, _: [u32; 2], _: [f32; 3], _: f32) -> Vec<u32> {
            self.listed.clone()
        }
        async fn location(&mut self, point: [f32; 3]) -> [u32; 2] {
            self.located.push(point);
            [1, 2]
        }
        async fn position(&mut self, _: u32) -> [f32; 3] {
            self.position
        }
        async fn matrix(&mut self, _: u32) -> [u32; 13] {
            self.matrix
        }
        async fn prop_reference(&mut self, _: u32, _: u32) -> u32 {
            u32::MAX
        }
        async fn apart(&mut self, _: i16, _: i16) -> bool {
            self.apart
        }
        async fn markers(&mut self, object: u32, name: u32, capacity: u32) -> Vec<Marker> {
            self.asked.push((name, capacity));
            let mut found = self.markers.iter().find(|(n, _)| *n == name).map(|(_, m)| m.clone()).unwrap_or_default();
            found.truncate(capacity as usize);
            let _ = object;
            found
        }
    }

    fn identity() -> [u32; 13] {
        let mut m = [0u32; 13];
        m[0] = 1.0f32.to_bits();
        m[1] = 1.0f32.to_bits();
        m[5] = 1.0f32.to_bits();
        m[9] = 1.0f32.to_bits();
        m
    }

    /// One object, handle `OBJECT`, a biped with one sphere of radius 1 at the object's origin, 3 east of the
    /// point; the object table, the definitions and the movement block laid as retail reads them.
    fn scene() -> Mock {
        let mut m = Mock::default();
        m.u32(OBJECTS, ARRAY);
        m.u32(ARRAY + 0x44, HEADERS);
        m.u32(DEFINITIONS, DEF_TABLE);
        // The object at slot 3: header at +36, body at 0x5000.
        let body = 0x5000;
        m.u32(HEADERS + 3 * 12 + 8, body);
        m.u32(body, 5); // the definition
        m.u32(body + 0x12c, u32::MAX);
        m.u32(body + 0x14, u32::MAX);
        m.u32(body + 0xb4, u32::MAX);
        m.vec3(body + 0x30, [3.0, 0.0, 0.0]);
        m.f32(body + 0x3c, 0.5);
        // Definition 5 -> 6 -> 7 (the spheres).
        for (i, at) in [(5u32, DEFS), (6, DEFS + 0x200), (7, DEFS + 0x400)] {
            m.u32(DEF_TABLE + i * 16 + 8, at);
        }
        m.u32(DEFS + 0x38, 6);
        m.u32(DEFS + 0x200 + 0xc, 7);
        m.u32(DEFS + 0x400 + 0x24, 1);
        m.u32(DEFS + 0x400 + 0x28, 0x6000);
        m.u16(0x6000, 0xffff);
        m.vec3(0x6000 + 4, [0.0; 3]);
        m.f32(0x6000 + 0x10, 1.0);
        m.matrix = identity();
        m.matrix[10] = 3.0f32.to_bits();
        m.listed = vec![OBJECT];
        m
    }

    fn call<'a>(discs: &'a mut DiscSet, report: &'a mut DiscSet) -> BuildDiscs<'a> {
        BuildDiscs {
            handle: u32::MAX,
            flags: 0,
            movement: [0; 2],
            movement_at: MOVEMENT,
            discs,
            report,
            point: [0.0; 3],
            reach: 4.0,
            aim: [1.0, 0.0, 0.0],
            args: [u32::MAX, u32::MAX],
            actor: None,
            actor_at: 0,
        }
    }

    fn run(m: &mut Mock, edit: impl FnOnce(&mut BuildDiscs<'_>)) -> (DiscSet, DiscSet) {
        let (mut d, mut r) = (DiscSet::default(), DiscSet::default());
        let mut c = call(&mut d, &mut r);
        edit(&mut c);
        block_on(build_discs(m, &mut c));
        (d, r)
    }

    #[test]
    fn an_object_in_reach_gets_a_disc_of_its_sphere() {
        let mut m = scene();
        let (d, r) = run(&mut m, |_| {});
        assert_eq!(d.items, vec![Disc { flags: 0, sector: -1, tag: OBJECT, x: 3.0, y: 0.0, radius: 1.0 }]);
        assert!(r.items.is_empty());
        // No `a9`: the probe is the point plus 0.05 of up, and its location asked for.
        assert_eq!(m.located, vec![[0.0, 0.0, 0.05f32 * 1.0 + 0.0]]);
    }

    #[test]
    fn nothing_listed_builds_nothing() {
        let mut m = scene();
        m.listed.clear();
        let (d, r) = run(&mut m, |_| {});
        assert!(d.items.is_empty() && r.items.is_empty());
    }

    #[test]
    fn the_skipped_objects_and_the_hidden_get_no_disc() {
        let mut m = scene();
        let (d, _) = run(&mut m, |c| c.args = [OBJECT, u32::MAX]);
        assert!(d.items.is_empty());
        let (d, _) = run(&mut m, |c| c.args = [u32::MAX, OBJECT]);
        assert!(d.items.is_empty());
        // Hidden by its header flag.
        m.u8(HEADERS + 3 * 12 + 2, 0x10);
        let (d, _) = run(&mut m, |_| {});
        assert!(d.items.is_empty());
        m.u8(HEADERS + 3 * 12 + 2, 0);
        // Hidden by its parent's body byte.
        m.u32(0x5000 + 0x14, 0x1_0004);
        m.u32(HEADERS + 4 * 12 + 8, 0x5100);
        m.u8(0x5100 + 4, 1);
        let (d, _) = run(&mut m, |_| {});
        assert!(d.items.is_empty());
    }

    #[test]
    fn an_object_out_of_reach_or_with_a_flagged_definition_gets_none() {
        let mut m = scene();
        m.vec3(0x5000 + 0x30, [30.0, 0.0, 0.0]);
        let (d, _) = run(&mut m, |_| {});
        assert!(d.items.is_empty());
        let mut m = scene();
        m.u8(DEFS + 2, 8);
        let (d, _) = run(&mut m, |_| {});
        assert!(d.items.is_empty());
    }

    #[test]
    fn a_biped_heading_for_the_point_is_near() {
        let mut m = scene();
        m.f32(0x5000 + 0x88, 3.0);
        let (d, _) = run(&mut m, |_| {});
        assert_eq!(d.items[0].flags, 1);
        assert_eq!(d.counted_a, 1);
    }

    #[test]
    fn a_marker_the_aim_meets_sends_the_disc_to_the_report() {
        let mut m = scene();
        let mut up = [0u32; 28];
        up[17] = 1.0f32.to_bits(); // +0x44: facing up
        m.markers.push((0x1100_052f, vec![up]));
        m.u16(MOVEMENT + 4, 0x800);
        let (d, r) = run(&mut m, |c| c.flags = 0x20);
        assert!(d.items.is_empty());
        assert_eq!(r.items, vec![Disc { flags: 0x80, sector: -1, tag: OBJECT, x: 3.0, y: 0.0, radius: 1.0 }]);
        assert_eq!(m.asked, vec![(0x1100_052f, 0x20)]);
    }

    #[test]
    fn the_movement_blocks_own_object_is_left_to_the_report_rules() {
        let mut m = scene();
        m.u32(MOVEMENT + 0x18, OBJECT);
        let (d, _) = run(&mut m, |_| {});
        assert_eq!(d.items.len(), 1);
        assert_eq!(d.items[0].flags, 0);
    }

    #[test]
    fn a_sphere_below_the_point_is_left_out_unless_the_aim_climbs() {
        // The point is 3 above the sphere: its bottom (-2) is above the point's z (-3).
        let mut m = scene();
        let (d, _) = run(&mut m, |c| {
            c.point = [0.0, 0.0, -3.0];
            c.reach = 20.0;
            c.aim = [1.0, 0.0, 0.0];
        });
        assert!(d.items.is_empty());
        let (d, _) = run(&mut m, |c| {
            c.point = [0.0, 0.0, -3.0];
            c.reach = 20.0;
            c.aim = [1.0, 0.0, 1.0];
        });
        assert_eq!(d.items.len(), 1);
    }

    #[test]
    fn apply_matrix_scales_rotates_and_moves() {
        let mut m = identity();
        m[10] = 1.0f32.to_bits();
        m[11] = 2.0f32.to_bits();
        m[12] = 3.0f32.to_bits();
        assert_eq!(apply_matrix(&m, [1.0, 2.0, 3.0]), [2.0, 4.0, 6.0]);
        m[0] = 2.0f32.to_bits();
        assert_eq!(apply_matrix(&m, [1.0, 2.0, 3.0]), [3.0, 6.0, 9.0]);
    }

    #[test]
    fn the_node_matrix_is_at_the_offset_in_its_body_plus_the_node() {
        let mut m = scene();
        m.u16(0x5000 + 0x116, (-0x10i16) as u16);
        assert_eq!(node_matrix_at(&mut m, OBJECT, 2), 0x5000 - 0x10 + 2 * 0x34);
    }

    #[test]
    fn the_collectors_ask_in_order_and_for_what_is_left() {
        let mut m = scene();
        let one = [0u32; 28];
        m.markers.push((0x0f00_0526, vec![one; 3]));
        m.markers.push((0x1100_0527, vec![one; 2]));
        let out = block_on(collect_a(&mut m, OBJECT, 3));
        assert_eq!(out.len(), 5);
        assert_eq!(m.asked, vec![(0x0f00_0526, 0x20), (0x1100_0527, 0x1d)]);
        m.asked.clear();
        assert!(block_on(collect_a(&mut m, OBJECT, 0)).is_empty() && m.asked.is_empty());
        let _ = block_on(collect_b(&mut m, OBJECT, 0xe0));
        assert_eq!(m.asked.iter().map(|a| a.0).collect::<Vec<_>>(), vec![0x0f00_052a, 0x1100_052b, 0x1000_052c]);
        m.asked.clear();
        let _ = block_on(collect_b(&mut m, OBJECT, 0x80));
        assert_eq!(m.asked.iter().map(|a| a.0).collect::<Vec<_>>(), vec![0x1000_052c]);
        m.asked.clear();
        let _ = block_on(collect_c(&mut m, OBJECT, 0x1800));
        assert_eq!(m.asked.iter().map(|a| a.0).collect::<Vec<_>>(), vec![0x1100_052f, 0x1000_0530]);
    }

    #[test]
    fn faces_up_wants_a_cosine_above_point_nine_five() {
        let mut up = [0u32; 28];
        up[17] = 0.96f32.to_bits();
        assert!(faces_up(&up));
        up[17] = 0.95f32.to_bits();
        assert!(!faces_up(&up));
    }

    #[test]
    fn the_cone_test_compares_the_dot_with_the_scaled_length() {
        // d along v: dot 1 * |v|; above |v| * 0.7071.
        assert!(beyond_cone([1.0, 0.0, 0.0], [2.0, 0.0, 0.0]));
        assert!(!beyond_cone([0.0, 1.0, 0.0], [2.0, 0.0, 0.0]));
        assert!(!beyond_cone([-1.0, 0.0, 0.0], [2.0, 0.0, 0.0]));
    }

    #[test]
    fn rapport_widens_by_the_actors_target_and_toughness() {
        let mut m = Mock::default();
        let a = 0x100;
        // No target: only an apart tough actor widens.
        m.u32(a + 0x26c, u32::MAX);
        assert_eq!(block_on(rapport(&mut m, a, false)), (true, 0.0));
        assert_eq!(block_on(rapport(&mut m, a, true)), (false, 0.0));
        m.u8(a + 0x223, 1);
        assert_eq!(block_on(rapport(&mut m, a, true)), (false, 0.5));
        // A target: a friend widens by 1, an apart tough one by 0.5.
        m.u32(a + 0x26c, 3);
        assert_eq!(block_on(rapport(&mut m, a, false)), (true, 1.0));
        assert_eq!(block_on(rapport(&mut m, a, true)), (false, 0.5));
    }
}
