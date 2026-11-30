//! The first-person filter step `11eed0` on gathered state: the
//! arithmetic of [`crate::sim_anim::filter`] with no guest memory, CPU
//! record or runtime under it (docs/rewrites/engine/first-person-filters.md). It
//! builds without `runtime-glue`, so the players phases' leaf
//! (`players_phases::leaves::filter`) and the crates that read the engine
//! without the runtime (`scene-extract`, the wasm32 build) have it;
//! `sim_anim::filter` gathers the state from the guest and scatters the
//! result back.

// Without `runtime-glue` nothing gathers or scatters: the guest
// addresses and the stores' record are the gather's.
#![cfg_attr(not(feature = "runtime-glue"), allow(dead_code))]

use crate::light_constants::X87;
use x87::abi::{arith_op, unary_op};

/// The filter step.
pub const FILTER: u32 = 0x0011_eed0;
/// First byte following the final return.
pub(crate) const FILTER_END: u32 = 0x0011_f0c2;
/// `0.5` and `2.0` in the image.
pub(crate) const HALF: u32 = 0x0045_dbbc;
pub(crate) const TWO: u32 = 0x0045_dc0c;
/// The last x87 instruction of each path (`fstp st(0)`), and the offset
/// from the body's `esp` of the last x87 memory operand before it.
pub(crate) const SNAP_LAST: u32 = 0x0011_ef8f;
pub(crate) const SNAP_OPERAND: u32 = 4;
pub(crate) const MOVE_LAST: u32 = 0x0011_f01c;
pub(crate) const MOVE_OPERAND: u32 = 0x18;
/// The body's stack window, in dwords from its `esp` (the call's `esp`
/// less 16): three locals, the return address, five arguments.
pub(crate) const WINDOW: usize = 9;
/// The window's slots.
pub(crate) const VELOCITY: usize = 0;
pub(crate) const REACH: usize = 1;
pub(crate) const SPEED_SQUARED: usize = 2;
pub(crate) const RETURN: usize = 3;
pub(crate) const TARGET: usize = 4;
pub(crate) const TICK: usize = 5;
pub(crate) const ACCEL: usize = 6;
pub(crate) const LO: usize = 7;
pub(crate) const HI: usize = 8;
/// Bytes the arguments take, popped by `ret 14h`.
pub(crate) const ARGS: u32 = 0x14;

/// Why the kernel declined the call; the caller panics with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decline {
    /// A guest read faulted: `len` bytes at `addr`.
    Fault { addr: u32, len: u32 },
    /// An instruction would deliver an unmasked SSE or x87 exception.
    Float,
    /// Stack or output storage aliases a gathered input or the body's instructions.
    Alias,
}

impl Decline {
    /// The reason as the panic names it.
    pub fn name(self) -> &'static str {
        match self {
            Decline::Fault { .. } => "fault",
            Decline::Float => "float",
            Decline::Alias => "alias",
        }
    }
}

impl std::fmt::Display for Decline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Decline::Fault { addr, len } => write!(f, "fault: read of {len} bytes at {addr:#010x}"),
            other => f.write_str(other.name()),
        }
    }
}

pub(crate) type Step<T> = Result<T, Decline>;

/// The machine state `11eed0` reads, gathered.
#[derive(Clone, Debug)]
pub struct In {
    pub velocity: u32,
    pub position: u32,
    /// The stack window from the body's `esp`: the locals (garbage on
    /// entry), the return address and the five arguments.
    pub window: [u32; WINDOW],
    pub xmm: [u128; 8],
    pub mxcsr: u32,
    pub fpu: x87::abi::X87Abi,
    pub wrap: bool,
    pub half: u32,
    pub two: u32,
}

/// What the call leaves.
#[derive(Clone, Debug)]
pub struct Out {
    pub velocity: u32,
    pub position: u32,
    pub window: [u32; WINDOW],
    pub xmm: [u128; 8],
    pub mxcsr: u32,
    pub fpu: x87::abi::X87Abi,
    /// `al`.
    pub snapped: bool,
    /// `eax` above `al`, when the sign of the acceleration was taken
    /// (`None`: the caller's `eax` is kept).
    pub sign: Option<u32>,
}

/// The SSE side, instruction by instruction on the `simd` crate.
pub(crate) struct Sse {
    x: [u128; 8],
    mxcsr: u32,
}

pub(crate) type SseOp = fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>;

impl Sse {
    fn low(&self, r: usize) -> u32 {
        self.x[r] as u32
    }
    /// `movss xmm, m32`: the upper lanes cleared.
    fn load(&mut self, r: usize, v: u32) {
        self.x[r] = u128::from(v);
    }
    /// `movaps xmm, xmm`.
    fn mov(&mut self, d: usize, s: usize) {
        self.x[d] = self.x[s];
    }
    fn op(&mut self, r: usize, b: u32, f: SseOp) -> Step<()> {
        self.x[r] = f(&mut self.mxcsr, self.x[r], b).map_err(|_| Decline::Float)?;
        Ok(())
    }
    fn add(&mut self, r: usize, b: u32) -> Step<()> {
        self.op(r, b, simd::addss)
    }
    fn sub(&mut self, r: usize, b: u32) -> Step<()> {
        self.op(r, b, simd::subss)
    }
    fn mul(&mut self, r: usize, b: u32) -> Step<()> {
        self.op(r, b, simd::mulss)
    }
    /// `comiss a, b` then `ja`.
    fn above(&mut self, a: u32, b: u32) -> Step<bool> {
        let f = simd::comiss(&mut self.mxcsr, a, b).map_err(|_| Decline::Float)?;
        Ok(f & 0x41 == 0)
    }
}

pub(crate) fn fpu_ok(r: Result<(), crate::light_constants::Error>) -> Step<()> {
    r.map_err(|_| Decline::Float)
}

pub(crate) fn fpu_val<T>(r: Result<T, crate::light_constants::Error>) -> Step<T> {
    r.map_err(|_| Decline::Float)
}

/// Body stores between the call's return-address push and the two axis
/// outputs. One path writes all nine: two locals, two distances, two
/// reaches, the stopping speed and its negation, then the acceleration.
#[derive(Default)]
pub(crate) struct StackStores {
    pub(crate) entries: [(usize, u32); 9],
    pub(crate) len: usize,
}

impl StackStores {
    fn write(&mut self, window: &mut [u32; WINDOW], slot: usize, value: u32) {
        window[slot] = value;
        self.entries[self.len] = (slot, value);
        self.len += 1;
    }
}

/// `11eed0`'s body on gathered state, in the guest's instruction order.
/// No guest memory is touched.
pub fn step(i: &In) -> Step<Out> {
    step_with_stores(i, &mut StackStores::default())
}

pub(crate) fn step_with_stores(i: &In, stores: &mut StackStores) -> Step<Out> {
    let mut w = i.window;
    let mut s = Sse {
        x: i.xmm,
        mxcsr: i.mxcsr,
    };
    let mut f = X87(i.fpu);
    let mut sign = None;

    // 11eed0: the velocity, the position, a zero, the squared speed
    // bound, and the distance to the target.
    s.load(0, i.velocity);
    s.load(6, i.position);
    s.x[7] = 0;
    stores.write(&mut w, VELOCITY, s.low(0));
    s.mov(0, 5);
    s.mul(0, s.low(5))?;
    stores.write(&mut w, SPEED_SQUARED, s.low(0));
    s.load(0, w[TARGET]);
    s.mov(2, 0);
    s.sub(2, s.low(6))?;
    stores.write(&mut w, TARGET, s.low(2));
    if i.wrap {
        // 11ef09: the short way round `[lo, hi]`.
        s.load(1, w[HI]);
        s.sub(1, w[LO])?;
        s.mul(1, i.half)?;
        if s.above(s.low(2), s.low(1))? {
            s.mul(1, i.two)?;
            s.sub(2, s.low(1))?;
            stores.write(&mut w, TARGET, s.low(2));
        } else {
            s.mov(3, 7);
            s.sub(3, s.low(1))?;
            if s.above(s.low(3), s.low(2))? {
                s.mul(1, i.two)?;
                s.add(1, s.low(2))?;
                s.mov(2, 1);
                stores.write(&mut w, TARGET, s.low(2));
            }
        }
    }
    // 11ef51: a tick's reach, the smaller of the two bounds' reaches.
    s.load(3, w[TICK]);
    s.mov(1, 3);
    s.mul(1, s.low(3))?;
    s.mul(1, w[ACCEL])?;
    s.mov(4, 3);
    s.mul(4, s.low(5))?;
    let longer = s.above(s.low(1), s.low(4))?;
    stores.write(&mut w, REACH, s.low(4));
    if !longer {
        stores.write(&mut w, REACH, s.low(1));
    }
    // 11ef7c: |distance - velocity * tick| against the reach.
    fpu_ok(f.fld(w[VELOCITY]))?;
    fpu_ok(f.fmul_m(w[TICK]))?;
    fpu_ok(f.arith_m(arith_op::SUBR, w[TARGET]))?;
    fpu_ok(f.unary(unary_op::ABS))?;
    fpu_ok(f.fld(w[REACH]))?;
    let within = fpu_val(f.fcomip(1))?;
    fpu_ok(f.fstp_st(0))?;
    if within & 1 == 0 {
        // 11ef93: snap to the target, clamped; the velocity stops.
        s.load(2, w[LO]);
        let low = s.above(s.low(2), s.low(0))?;
        s.mov(1, 7);
        if low {
            s.mov(0, 2);
        } else {
            s.load(2, w[HI]);
            if s.above(s.low(0), s.low(2))? {
                s.mov(0, 2);
            }
        }
        return Ok(Out {
            velocity: s.low(1),
            position: s.low(0),
            window: w,
            xmm: s.x,
            mxcsr: s.mxcsr,
            fpu: f.0,
            snapped: true,
            sign,
        });
    }

    // 11efc1: the speed that stops at the target under the acceleration
    // bound, sqrt(2 * accel * |distance|), capped at the speed bound.
    fpu_ok(f.fld(w[TARGET]))?;
    fpu_ok(f.unary(unary_op::ABS))?;
    fpu_ok(f.fmul_m(w[ACCEL]))?;
    fpu_ok(f.arith_reg(arith_op::ADD, 0, 0, false))?;
    fpu_ok(f.fld(w[SPEED_SQUARED]))?;
    fpu_ok(f.fld_st(1))?;
    let slower = fpu_val(f.fcomip(1))?;
    fpu_ok(f.fstp_st(0))?;
    if slower & 1 != 0 {
        fpu_ok(f.unary(unary_op::SQRT))?;
        stores.write(&mut w, TARGET, fpu_val(f.fstp_m32())?);
    } else {
        fpu_ok(f.fstp_st(0))?;
        stores.write(&mut w, TARGET, s.low(5));
    }
    // 11efe9: toward the target.
    if s.above(s.low(7), s.low(2))? {
        s.mov(0, 7);
        s.sub(0, w[TARGET])?;
        stores.write(&mut w, TARGET, s.low(0));
    }
    // 11effd: the acceleration that reaches that speed in one tick,
    // stored over the tick argument, and its size against the bound.
    fpu_ok(f.fld(w[TARGET]))?;
    fpu_ok(f.arith_m(arith_op::SUB, w[VELOCITY]))?;
    fpu_ok(f.arith_m(arith_op::DIV, w[TICK]))?;
    stores.write(&mut w, TICK, fpu_val(f.fst_m32())?);
    fpu_ok(f.unary(unary_op::ABS))?;
    s.load(0, w[TICK]);
    fpu_ok(f.fld(w[ACCEL]))?;
    fpu_ok(f.fxch(1))?;
    let over = fpu_val(f.fcomip(1))?;
    fpu_ok(f.fstp_st(0))?;
    if over & 0x41 == 0 {
        // 11f020: the bound, signed as the acceleration (`lahf` and
        // `test ah, 44h` separate equal from the rest).
        let (a, b) = (s.low(0), s.low(7));
        let u = simd::ucomiss(&mut s.mxcsr, a, b).map_err(|_| Decline::Float)?;
        let eax = if u & 0x44 == 0x40 {
            0
        } else if s.above(s.low(7), s.low(0))? {
            u32::MAX
        } else {
            1
        };
        sign = Some(eax);
        s.x[0] = simd::cvtsi2ss(&mut s.mxcsr, s.x[0], eax).map_err(|_| Decline::Float)?;
        s.mul(0, w[ACCEL])?;
    }
    // 11f048: the new velocity and position.
    s.load(2, w[LO]);
    s.mul(0, s.low(3))?;
    s.mov(1, 0);
    s.mul(0, i.half)?;
    s.add(1, w[VELOCITY])?;
    s.add(0, s.low(1))?;
    s.mul(0, s.low(3))?;
    s.add(0, s.low(6))?;
    if i.wrap {
        if s.above(s.low(2), s.low(0))? {
            s.load(3, w[HI]);
            s.sub(3, s.low(2))?;
            s.add(3, s.low(0))?;
            s.mov(0, 3);
        } else if s.above(s.low(0), w[HI])? {
            s.load(3, w[HI]);
            s.sub(3, s.low(2))?;
            s.sub(0, s.low(3))?;
        }
    }
    // 11f09f: clamped into `[lo, hi]`.
    if s.above(s.low(2), s.low(0))? {
        s.mov(0, 2);
    } else {
        s.load(2, w[HI]);
        if s.above(s.low(0), s.low(2))? {
            s.mov(0, 2);
        }
    }
    Ok(Out {
        velocity: s.low(1),
        position: s.low(0),
        window: w,
        xmm: s.x,
        mxcsr: s.mxcsr,
        fpu: f.0,
        snapped: false,
        sign,
    })
}
