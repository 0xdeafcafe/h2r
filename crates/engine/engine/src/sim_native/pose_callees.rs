//! The animation callees of the node matrices `bd090` as leaf ports
//! (docs/engine/engine/pose-callees.md). `sim_physics::node_matrices`
//! runs them in place of the guest call at its call sites while
//! `impl.sim.pose-callees` is on ([`enabled`]).
//!
//! Each port is entered as the guest function is: `esp` at the return
//! address the caller pushed. It leaves every register, flag, MXCSR bit and
//! byte the guest function leaves, its dead stack included, and returns
//! through the return address as the guest `ret` does.
//!
//! The ports whose callee reaches code that is still guest (a virtual call,
//! the resource preload, the component loop) are [`Leaf`]s: they run in a
//! dry pass over [`Dry`], which holds the function's stores, and write only
//! when the pass ends at the function's return. A pass that reaches the
//! guest part, or a read that faults, declines with nothing written, and the
//! caller makes the guest call.
use super::*;
use guest_layout::points::{GAME_TIME, OBJECTS, TAG_ENTRIES};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// `16d940(definition, out)`, `ret 8`: the default orientations.
pub const SEED_ORIENTATIONS: u32 = 0x0016_d940;
/// `e1670(eax handle) -> xmm0`: the root scale.
pub const ROOT_SCALE: u32 = 0x000e_1670;
/// `1ec640(eax record) -> xmm0`: the fade `e1670` scales.
pub const FADE: u32 = 0x001e_c640;
/// `a98b0(ecx handle, esi out) -> al`: the motion position.
pub const MOTION_POSITION: u32 = 0x000a_98b0;
/// `a9940(ecx handle, esi, edi out) -> al`: the motion basis.
pub const MOTION_BASIS: u32 = 0x000a_9940;
/// `a9820(ecx handle; out)`, `ret 4`: the motion query both call.
pub const MOTION_QUERY: u32 = 0x000a_9820;
/// `1c6440(ecx channel) -> eax`: the channel's graph element.
pub const ANIMATION_GRAPH: u32 = 0x001c_6440;
/// `1daea0(edx graph; clip)`, `ret 4`: the element of a packed clip.
pub const RESOLVE_ELEMENT: u32 = 0x001d_aea0;
/// `1dd9d0(edx graph; clip)`, `ret 4`: the element's preload.
pub const PRELOAD: u32 = 0x001d_d9d0;
/// `1d3920(component, mask, scale)`, `ret 0xc`: the component's nodes.
pub const COMPONENT_NODES: u32 = 0x001d_3920;

/// The constant 1.0.
const ONE: u32 = 0x0045_dbc0;
/// The fade's per-second rate and the root scale's factor.
const FADE_RATE: u32 = 0x0045_de04;
const SCALE_FACTOR: u32 = 0x0045_ded8;
/// The motion queries' state: `+4` the records, `+8` the mode.
const MOTION_STATE: u32 = 0x004c_f77c;
/// The preload's two gates: both set, it requests the resource.
pub const PRELOAD_ON: [u32; 2] = [0x0051_0c20, 0x0051_0c21];
/// Return addresses the ports push for their inner calls.
const AFTER_FADE: u32 = 0x000e_16a4;
const AFTER_ELEMENT: u32 = 0x001c_6466;
const AFTER_PRELOAD: u32 = 0x001d_af1f;
const AFTER_POSITION_QUERY: u32 = 0x000a_9912;
const AFTER_BASIS_QUERY: u32 = 0x000a_99a2;

/// `impl.sim.pose-callees` (on): `bd090` runs these ports in place of its
/// guest calls. Off, every call goes to the guest.
static NATIVE: AtomicBool = AtomicBool::new(true);

pub fn enabled() -> bool {
    NATIVE.load(Relaxed)
}

pub fn set_enabled(on: bool) {
    NATIVE.store(on, Relaxed);
}

/// The callees in [`stats`] order.
pub const CALLEES: [u32; 6] =
    [SEED_ORIENTATIONS, ROOT_SCALE, MOTION_POSITION, MOTION_BASIS, ANIMATION_GRAPH, COMPONENT_NODES];

static RAN: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
static DECLINED: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// Counts one call of `callee` (one of [`CALLEES`]): run by the port, or
/// declined to the guest.
pub fn count(callee: u32, ran: bool) {
    if let Some(i) = CALLEES.iter().position(|&c| c == callee) {
        (if ran { &RAN } else { &DECLINED })[i].fetch_add(1, Relaxed);
    }
}

/// Per callee, in [`CALLEES`] order: `(entry, ran, declined)` since start.
pub fn stats() -> [(u32, u64, u64); 6] {
    std::array::from_fn(|i| (CALLEES[i], RAN[i].load(Relaxed), DECLINED[i].load(Relaxed)))
}

/// A port that can decline: `Some` the return it made, `None` declined
/// with nothing written and the CPU untouched.
pub type Leaf = std::result::Result<Option<TransferAbi>, GuestFault>;

fn x128(c: &CpuAbi, i: usize) -> u128 {
    u128::from_le_bytes(c.xmm[i])
}

fn set128(c: &mut CpuAbi, i: usize, v: u128) {
    c.xmm[i] = v.to_le_bytes();
}

fn sse(r: std::result::Result<u128, simd::Xm>) -> u128 {
    r.expect("masked SSE exceptions")
}

/// The stores of a dry pass, in order, over guest memory read as it
/// stands: a read sees the pass's own earlier stores, byte by byte, as the
/// guest's would. A fault is `None`.
struct Dry<'a, M: Memory> {
    m: &'a M,
    stores: [(u32, u32); 16],
    len: usize,
}

impl<'a, M: Memory> Dry<'a, M> {
    fn new(m: &'a M) -> Self {
        Self { m, stores: [(0, 0); 16], len: 0 }
    }

    fn covered(&self, a: u32, n: u32) -> bool {
        self.stores[..self.len].iter().any(|&(s, _)| {
            let (s, a) = (u64::from(s), u64::from(a));
            s < a + u64::from(n) && a < s + 4
        })
    }

    fn byte(&self, a: u32) -> Option<u8> {
        for &(s, v) in self.stores[..self.len].iter().rev() {
            let d = a.wrapping_sub(s);
            if d < 4 {
                return Some((v >> (8 * d)) as u8);
            }
        }
        self.m.u8(a).ok()
    }

    fn u8(&self, a: u32) -> Option<u8> {
        self.byte(a)
    }

    fn u16(&self, a: u32) -> Option<u16> {
        if !self.covered(a, 2) {
            return self.m.u16(a).ok();
        }
        Some(u16::from_le_bytes([self.byte(a)?, self.byte(a.wrapping_add(1))?]))
    }

    fn u32(&self, a: u32) -> Option<u32> {
        if !self.covered(a, 4) {
            return self.m.u32(a).ok();
        }
        let mut b = [0; 4];
        for (i, v) in b.iter_mut().enumerate() {
            *v = self.byte(a.wrapping_add(i as u32))?;
        }
        Some(u32::from_le_bytes(b))
    }

    fn set(&mut self, a: u32, v: u32) {
        self.stores[self.len] = (a, v);
        self.len += 1;
    }

    fn push(&mut self, c: &mut CpuAbi, v: u32) {
        c.esp = c.esp.wrapping_sub(4);
        self.set(c.esp, v);
    }

    fn pop(&self, c: &mut CpuAbi) -> Option<u32> {
        let v = self.u32(c.esp)?;
        c.esp = at(c.esp, 4);
        Some(v)
    }

    fn finish(self) -> ([(u32, u32); 16], usize) {
        (self.stores, self.len)
    }
}

/// Write a finished pass's stores in order and take its CPU.
fn commit(
    c: &mut CpuAbi,
    g: &mut impl Memory,
    n: CpuAbi,
    (stores, len): ([(u32, u32); 16], usize),
    target: u32,
) -> Leaf {
    for &(a, v) in &stores[..len] {
        g.set_u32(a, v)?;
    }
    *c = n;
    Ok(Some(TransferAbi::ret(target)))
}

macro_rules! or_decline {
    ($e:expr) => {
        match $e {
            Some(v) => v,
            None => return Ok(None),
        }
    };
}

/// `16d940(definition, out)`, `ret 8`: each node's default rotation
/// (`+0x18`, four words) and translation (`+0xc`, three) into its 0x20-byte
/// record, with a scale of 1.0. The count `[definition + 0x48]` and the
/// node array `[definition + 0x4c]` are read again for every node, as the
/// loop does.
pub fn seed_orientations(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = g.u32(at(c.esp, 4))?;
    c.ecx = g.u32(at(c.eax, 0x48))?;
    let saved = c.esi;
    push(c, g, saved)?;
    c.esi = 0;
    logic_flags(c, c.ecx);
    if c.ecx as i32 <= 0 {
        c.esi = pop(c, g)?;
        return ret(g, c, 8);
    }
    c.ecx = g.u32(at(c.esp, 0xc))?;
    let one = g.u32(ONE)?;
    put_xmm(c, 0, [one, 0, 0, 0]);
    for r in [c.ebx, c.ebp] {
        push(c, g, r)?;
    }
    c.edx = 0;
    c.ecx = at(c.ecx, 0x1c);
    let saved = c.edi;
    push(c, g, saved)?;
    loop {
        c.eax = g.u32(at(c.eax, 0x4c))?;
        c.eax = at(c.eax, c.edx);
        c.edi = at(c.eax, 0x18);
        c.ebx = c.ecx.wrapping_sub(0x1c);
        for off in [0, 4, 8] {
            c.ebp = g.u32(at(c.edi, off))?;
            g.set_u32(at(c.ebx, off), c.ebp)?;
        }
        c.edi = g.u32(at(c.edi, 0xc))?;
        g.set_u32(at(c.ebx, 0xc), c.edi)?;
        c.eax = at(c.eax, 0xc);
        c.edi = c.ecx.wrapping_sub(0xc);
        for off in [0, 4] {
            c.ebx = g.u32(at(c.eax, off))?;
            g.set_u32(at(c.edi, off), c.ebx)?;
        }
        c.eax = g.u32(at(c.eax, 8))?;
        g.set_u32(at(c.edi, 8), c.eax)?;
        c.eax = g.u32(at(c.esp, 0x14))?;
        g.set_u32(c.ecx, one)?;
        c.edi = g.u32(at(c.eax, 0x48))?;
        c.esi = at(c.esi, 1);
        c.edx = at(c.edx, 0x60);
        c.ecx = at(c.ecx, 0x20);
        sub_flags(c, c.esi, c.edi, 32);
        if (c.esi as i32) >= (c.edi as i32) {
            break;
        }
    }
    c.edi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esi = pop(c, g)?;
    ret(g, c, 8)
}

/// `e1670(eax handle) -> xmm0`: zero, unless the body's `+0x34b` is 1 and
/// `+0x3dc` is 3; then the fade `1ec640` of the record at `+0x3ec` times
/// `[45ded8]`.
pub fn root_scale(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.ecx = g.u32(OBJECTS.base)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    set128(c, 0, 0);
    c.eax &= 0xffff;
    c.eax = c.eax.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    let state = g.u8(at(c.eax, 0x34b))?;
    sub_flags(c, u32::from(state), 1, 8);
    if state != 1 {
        return ret(g, c, 0);
    }
    let kind = g.u8(at(c.eax, 0x3dc))?;
    sub_flags(c, u32::from(kind), 3, 8);
    if kind != 3 {
        return ret(g, c, 0);
    }
    c.eax = at(c.eax, 0x3ec);
    push(c, g, AFTER_FADE)?;
    fade(c, g)?;
    let factor = g.u32(SCALE_FACTOR)?;
    let x0 = x128(c, 0);
    let x = sse(simd::mulss(&mut c.mxcsr, x0, factor));
    set128(c, 0, x);
    ret(g, c, 0)
}

/// `1ec640(eax record) -> xmm0`, through its `ret`: with the record's
/// start tick `+0x5c` set, `1 - (now - start) · seconds · rate` clamped to
/// `[0, 1]`; else 0. A NaN takes the lower bound's branch.
fn fade(c: &mut CpuAbi, g: &mut impl Memory) -> std::result::Result<(), GuestFault> {
    c.eax = g.u32(at(c.eax, 0x5c))?;
    sub_flags(c, c.eax, u32::MAX, 32);
    set128(c, 3, 0);
    set128(c, 0, 0);
    if c.eax != u32::MAX {
        c.ecx = g.u32(GAME_TIME.base)?;
        c.edx = g.u32(at(c.ecx, 8))?;
        let one = g.u32(ONE)?;
        set128(c, 2, u128::from(one));
        c.edx = c.edx.wrapping_sub(c.eax);
        let seconds = g.u32(at(c.ecx, 4))?;
        let rate = g.u32(FADE_RATE)?;
        let (x0, edx) = (x128(c, 0), c.edx);
        let mut x = sse(simd::cvtsi2ss(&mut c.mxcsr, x0, edx));
        x = sse(simd::mulss(&mut c.mxcsr, x, seconds));
        x = sse(simd::mulss(&mut c.mxcsr, x, rate));
        set128(c, 0, x);
        let x2 = x128(c, 2);
        let left = sse(simd::subss(&mut c.mxcsr, x2, x as u32));
        set128(c, 1, left);
        // `comiss xmm3, xmm1; jbe`: below zero gives zero.
        let f = compare(c, 0, left as u32);
        if f & 0x41 == 0 {
            set128(c, 0, 0);
        } else {
            // `comiss xmm1, xmm2; ja`: above one gives one.
            let f = compare(c, left as u32, one);
            set128(c, 0, if f & 0x41 == 0 { u128::from(one) } else { left });
        }
    }
    pop(c, g)?;
    Ok(())
}

/// `a98b0` (`bit` 1, the position) or `a9940` (`bit` 2, the basis), with
/// `ecx` the handle: false at once for an attached object (`+0x14` set) or
/// one without motion (`+0xd8` bit 0 clear); else the motion query
/// `a9820` into a zeroed record on the stack. The query is false, with no
/// call, unless the mode `[[4cf77c] + 8]` is 4 or 5, the body's motion
/// `+0xd4` is set and its record is live; a live record makes the query's
/// virtual call, and this port declines.
fn motion(c: &mut CpuAbi, g: &mut impl Memory, query_site: u32) -> Leaf {
    let mut copy = *c;
    let n = &mut copy;
    let mut d = Dry::new(&*g);
    let objects = or_decline!(d.u32(OBJECTS.base));
    n.edx = or_decline!(d.u32(at(objects, 0x44)));
    n.eax = (n.ecx & 0xffff).wrapping_mul(3);
    n.eax = or_decline!(d.u32(at(n.edx, n.eax.wrapping_mul(4).wrapping_add(8))));
    n.edx = or_decline!(d.u32(at(n.eax, 0x14)));
    n.esp = n.esp.wrapping_sub(0x28);
    d.push(n, n.ebx);
    n.ebx = 0;
    if n.edx == u32::MAX && or_decline!(d.u8(at(n.eax, 0xd8))) & 1 != 0 {
        n.eax = 0;
        for off in [8, 0xc, 0x10, 0x14, 0x18, 0x1c, 0x20] {
            d.set(at(n.esp, off), 0);
        }
        n.edx = at(n.esp, 4);
        d.set(at(n.esp, 0x24), 0);
        d.push(n, n.edx);
        d.set(at(n.esp, 8), n.ebx);
        d.set(at(n.esp, 0x2c), n.eax);
        d.push(n, query_site);
        // `a9820`.
        n.edx = or_decline!(d.u32(MOTION_STATE));
        n.eax = or_decline!(d.u32(at(n.edx, 8)));
        d.push(n, n.ebx);
        if n.eax == 4 || n.eax == 5 {
            n.ecx &= 0xffff;
            n.eax = n.ecx;
            n.ecx = or_decline!(d.u32(OBJECTS.base));
            n.ecx = or_decline!(d.u32(at(n.ecx, 0x44)));
            n.eax = n.eax.wrapping_mul(3);
            n.eax = or_decline!(d.u32(at(n.ecx, n.eax.wrapping_mul(4).wrapping_add(8))));
            n.eax = or_decline!(d.u32(at(n.eax, 0xd4)));
            if n.eax != u32::MAX {
                n.edx = or_decline!(d.u32(at(n.edx, 4)));
                n.eax = (n.eax & 0x3ff) << 5;
                let record = at(n.eax, n.edx);
                let live = or_decline!(d.u8(at(record, 0x20b2)));
                n.ecx = low(n.ecx, live);
                n.eax = at(record, 0x20ac);
                if live != 0 {
                    return Ok(None);
                }
            }
        }
        // `mov al, bl; pop ebx; ret 4`, then `test al, al; je`.
        n.eax = low(n.eax, n.ebx as u8);
        n.ebx = or_decline!(d.pop(n));
        or_decline!(d.pop(n));
        n.esp = at(n.esp, 4);
    }
    // `mov al, bl; pop ebx; add esp, 28h; ret`.
    n.eax = low(n.eax, n.ebx as u8);
    n.ebx = or_decline!(d.pop(n));
    add_flags(n, n.esp, 0x28);
    n.esp = at(n.esp, 0x28);
    let target = or_decline!(d.pop(n));
    let stores = d.finish();
    let n = *n;
    commit(c, g, n, stores, target)
}

/// `a98b0(ecx handle, esi out) -> al`.
pub fn motion_position(c: &mut CpuAbi, g: &mut impl Memory) -> Leaf {
    motion(c, g, AFTER_POSITION_QUERY)
}

/// `a9940(ecx handle, esi, edi out) -> al`.
pub fn motion_basis(c: &mut CpuAbi, g: &mut impl Memory) -> Leaf {
    motion(c, g, AFTER_BASIS_QUERY)
}

/// `1c6440(ecx channel) -> eax`: 0 for a channel with no clip (`+6` is
/// `ffff`); else the element `1daea0` of its packed clip `+4` in the graph
/// of its tag `+0`. The element's preload `1dd9d0` returns at once unless
/// both of its gates are set; then this port declines.
pub fn animation_graph(c: &mut CpuAbi, g: &mut impl Memory) -> Leaf {
    let mut copy = *c;
    let n = &mut copy;
    let mut d = Dry::new(&*g);
    n.eax = 0;
    let clip = or_decline!(d.u16(at(n.ecx, 6)));
    sub_flags(n, u32::from(clip), 0xffff, 16);
    if clip != 0xffff {
        n.eax = or_decline!(d.u32(n.ecx));
        n.edx = or_decline!(d.u32(TAG_ENTRIES.base));
        n.eax = (n.eax & 0xffff) << 4;
        n.edx = or_decline!(d.u32(at(at(n.eax, n.edx), 8)));
        n.eax = or_decline!(d.u32(at(n.ecx, 4)));
        d.push(n, n.eax);
        d.push(n, AFTER_ELEMENT);
        or_decline!(element(n, &mut d));
    }
    let target = or_decline!(d.pop(n));
    let stores = d.finish();
    let n = *n;
    commit(c, g, n, stores, target)
}

fn sx16(v: u32) -> u32 {
    v as u16 as i16 as i32 as u32
}

/// `1daea0(edx graph; clip)`, through its `ret 4`. `None` declines: a
/// fault, or the preload's gates both set.
fn element<M: Memory>(n: &mut CpuAbi, d: &mut Dry<'_, M>) -> Option<()> {
    n.ecx = d.u32(at(n.esp, 4))? >> 16;
    n.eax = 0;
    sub_flags(n, n.ecx & 0xffff, 0xffff, 16);
    if n.ecx as u16 != 0xffff {
        d.push(n, n.ebx);
        n.ebx = d.u32(at(n.esp, 8))?;
        d.push(n, n.esi);
        if n.ebx as u16 == 0xffff {
            // The graph's own element; `cmp eax, -1` cannot be equal.
            n.eax = sx16(n.ecx);
            n.ecx = d.u32(at(n.edx, 0x30))?;
            n.eax = n.eax.wrapping_mul(0x6c).wrapping_add(n.ecx);
            n.esi = n.eax;
        } else {
            // The slot's parent graph, 0 for none (`1dafc0` inline).
            n.esi = d.u32(at(n.edx, 0x4c))?;
            n.eax = sx16(n.ebx);
            d.push(n, n.edi);
            n.edi = 0;
            if (n.eax as i32) < (n.esi as i32) {
                n.esi = d.u32(at(n.edx, 0x50))?;
                n.eax = (n.eax << 5).wrapping_add(n.esi);
                n.eax = d.u32(at(n.eax, 4))?;
                if n.eax != u32::MAX {
                    n.esi = d.u32(TAG_ENTRIES.base)?;
                    n.eax = (n.eax & 0xffff) << 4;
                    n.edi = d.u32(at(at(n.eax, n.esi), 8))?;
                }
            }
            n.eax = sx16(n.ecx);
            n.ecx = d.u32(at(n.edi, 0x30))?;
            n.eax = n.eax.wrapping_mul(0x6c).wrapping_add(n.ecx);
            n.esi = n.eax;
            n.edi = d.pop(n)?;
        }
        logic_flags(n, n.esi);
        if n.esi != 0 {
            d.push(n, n.ebx);
            d.push(n, AFTER_PRELOAD);
            // `1dd9d0`: `mov al, [gate]; test al, al; je` for each gate.
            let mut open = true;
            for gate in PRELOAD_ON {
                let v = d.u8(gate)?;
                n.eax = low(n.eax, v);
                test_byte(n, v);
                if v == 0 {
                    open = false;
                    break;
                }
            }
            if open {
                return None;
            }
            d.pop(n)?;
            n.esp = at(n.esp, 4);
        }
        n.eax = n.esi;
        n.esi = d.pop(n)?;
        n.ebx = d.pop(n)?;
    }
    d.pop(n)?;
    n.esp = at(n.esp, 4);
    Some(())
}

/// `1d3920(component, mask, scale)`, `ret 0xc`, when it returns before its
/// node loop: the component's flags `+4` have bit 9 set, or its node count
/// `+0x74` is at or below 0. Otherwise the loop makes virtual calls, and
/// this port declines.
pub fn component_nodes(c: &mut CpuAbi, g: &mut impl Memory) -> Leaf {
    let mut copy = *c;
    let n = &mut copy;
    let mut d = Dry::new(&*g);
    d.push(n, n.ebp);
    n.ebp = n.esp;
    n.esp = (n.esp & !0xf).wrapping_sub(0x184);
    d.push(n, n.ebx);
    n.ebx = or_decline!(d.u32(at(n.ebp, 8)));
    n.eax = or_decline!(d.u32(at(n.ebx, 4))) >> 9;
    test_byte(n, n.eax as u8 & 1);
    d.push(n, n.esi);
    d.push(n, n.edi);
    if n.eax & 1 == 0 {
        n.eax = or_decline!(d.u32(at(n.ebx, 0x74)));
        logic_flags(n, n.eax);
        if n.eax as i32 > 0 {
            return Ok(None);
        }
    }
    n.edi = or_decline!(d.pop(n));
    n.esi = or_decline!(d.pop(n));
    n.ebx = or_decline!(d.pop(n));
    n.esp = n.ebp;
    n.ebp = or_decline!(d.pop(n));
    let target = or_decline!(d.pop(n));
    n.esp = at(n.esp, 0xc);
    let stores = d.finish();
    let n = *n;
    commit(c, g, n, stores, target)
}

#[cfg(test)]
mod tests;
