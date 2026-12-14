//! `x`: every call that leaves a lane's own function list
//! (docs/engine/sim-ai/ai-port-plan.md, "How `x::` is bound").
//!
//! `x::<group>::f<addr>(cx, ..)` takes the arguments the callee's own prologue
//! shows, in the order of "Rules for every lane" 3: each wrapper's doc comment
//! names the register or stack slot of every argument. A callee with a typed
//! port in a store `AiCx` holds is that port; any other is reached through
//! [`Host::callout`]: in a differential test the lifted callee on the IR
//! interpreter, in the game a seam on row 3's `World` row (or `gap!` for an
//! AI function no lane has landed). `Host` is the one place a callout leaves
//! the AI; no wrapper reaches lifted code another way.

use crate::cx::AiCx;
use crate::entry::{Args, MEMS, Mem, Reg, Ret, Slot};

pub mod ai;
pub mod anim;
pub mod biped;
pub mod cache;
pub mod coll;
pub mod dev;
pub mod dmg;
pub mod fx;
pub mod game;
pub mod havok;
pub mod hs;
pub mod math;
pub mod obj;
pub mod path;
pub mod path_build;
pub mod players;
pub mod seat;
pub mod sound;
pub mod unit;
pub mod veh;
pub mod weap;

/// The callout seam: a callee outside the AI that has no typed port. In a
/// differential test the host runs the lifted callee on the IR interpreter;
/// in the game each use is a line in `sim-bridge/seam-ledger.toml`.
///
/// A [`Mem`] block in `args` is put in guest scratch for the call: the host
/// writes its words, passes the address in the block's slot and reads the
/// words back into the block when the callee returns.
///
/// The call is `async`, as the sim-objects hosts' are: a host that reaches a `Callouts::call` seam
/// suspends on it, and a host that answers at once returns a ready future. The future is `Send`, so
/// a port can run on any executor thread (no `X87` or borrowed table is held across a suspension).
pub trait Host: Send {
    /// Calls the guest function at `addr` with `args`. `st` is the AI's stores the call may read
    /// and change: the host puts them where the guest sees them before the call (the dirty slots
    /// of `Ai` and of the objects) and takes back what the callee wrote after it.
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, st: Stores<'a>) -> HostFuture<'a>;

    /// Reads `out.len()` bytes of guest memory at `addr`: the block a pointer argument names. An
    /// entry that takes a pointer reads and writes through it here, as retail does.
    fn read_mem(&mut self, addr: u32, _out: &mut [u8]) {
        panic!("sim-ai: guest read at {addr:#x} reached with no host memory")
    }

    /// Writes `bytes` to guest memory at `addr`.
    fn write_mem(&mut self, addr: u32, _bytes: &[u8]) {
        panic!("sim-ai: guest write at {addr:#x} reached with no host memory")
    }

    /// `b8d30` (a marker lookup, `cl` zero) over `objects`, the AI's own table, with no guest call: `object` and
    /// `name` the first two stack arguments, `capacity` the third, `out_at` the guest address the records are written
    /// to (`None` for a block the host places) and `out` the bytes held there now. The call writes its records, or
    /// the object's root frame, into `out` and answers `eax` whole. `None` when the host does not answer it (the
    /// default: the caller makes the guest call), with `out` unchanged.
    fn marker_lookup(
        &mut self,
        _objects: &crate::cx::Objects,
        _object: u32,
        _name: u32,
        _capacity: u32,
        _out_at: Option<u32>,
        _out: &mut [u8],
    ) -> Option<u32> {
        None
    }

    /// An imported campaign can suspend the decision pass while its timer runs.
    fn behaviour_held(&mut self, _actor: u32) -> bool {
        false
    }

    /// The `after` hooks of `265d30` (`AI_TARGET_SCORE`) a Rust caller of the port skips: given the
    /// actor, the prop reference and the score the port returned, the score the guest's callers see.
    /// A host with no such hooks returns the score unchanged.
    fn target_score_after(&mut self, _actor: u32, _reference: u32, score: f32) -> f32 {
        score
    }
}

/// The stores a callout may read and change: what [`AiCx`] holds that the guest also sees. A host
/// that answers from a typed port ignores them; the guest host scatters them before the call and
/// imports them after.
pub struct Stores<'a> {
    pub ai: &'a mut crate::store::Ai,
    pub objects: &'a mut crate::cx::Objects,
    pub rng: &'a mut sim_world::Rng,
}

/// What [`Host::callout`] returns.
pub type HostFuture<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>>;

/// A host that answers no call: a test whose function reaches no callout uses it.
pub struct NoHost;

impl Host for NoHost {
    fn callout<'a>(&'a mut self, addr: u32, _args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        panic!("sim-ai: callout {addr:#x} reached with no host")
    }
}

/// What a register or a stack slot carries: every integer width, a flag, a
/// handle, a float's bits.
pub trait Word: Copy {
    /// The 32 bits as the guest holds them: a narrower integer is sign
    /// extended when signed and zero extended when not, as `movsx` and
    /// `movzx` would.
    fn word(self) -> u32;
}

macro_rules! word_int {
    ($($t:ty => $via:ty),* $(,)?) => {
        $(impl Word for $t {
            fn word(self) -> u32 {
                self as $via as u32
            }
        })*
    };
}

word_int!(u8 => u8, u16 => u16, u32 => u32, i8 => i32, i16 => i32, i32 => i32);

impl Word for bool {
    fn word(self) -> u32 {
        u32::from(self)
    }
}

impl Word for f32 {
    fn word(self) -> u32 {
        self.to_bits()
    }
}

impl Word for sim_world::Handle {
    fn word(self) -> u32 {
        self.raw()
    }
}

/// A call with no pointer argument: `regs` and `stack` as the callee's prologue reads them.
pub(crate) async fn call(cx: &mut AiCx<'_>, addr: u32, regs: &[(Reg, u32)], stack: &[u32]) -> Ret {
    let mut args = Args::none();
    for &(r, v) in regs {
        args.regs[r as usize] = v;
    }
    args.stack[..stack.len()].copy_from_slice(stack);
    let st = Stores { ai: &mut *cx.ai, objects: &mut *cx.objects, rng: &mut *cx.rng };
    cx.host.callout(addr, &mut args, st).await
}

/// A call with pointer arguments: each [`Mem`] block is passed by address in its slot and
/// comes back in `mem` as the callee left it.
pub(crate) async fn call_mem(
    cx: &mut AiCx<'_>,
    addr: u32,
    regs: &[(Reg, u32)],
    stack: &[u32],
    mem: &mut [Option<Mem>],
) -> Ret {
    let mut args = Args::none();
    for &(r, v) in regs {
        args.regs[r as usize] = v;
    }
    args.stack[..stack.len()].copy_from_slice(stack);
    assert!(mem.len() <= MEMS, "sim-ai: a call passes at most {MEMS} pointers");
    args.mem[..mem.len()].clone_from_slice(mem);
    let st = Stores { ai: &mut *cx.ai, objects: &mut *cx.objects, rng: &mut *cx.rng };
    let ret = cx.host.callout(addr, &mut args, st).await;
    mem.clone_from_slice(&args.mem[..mem.len()]);
    ret
}

/// [`call_mem`] for a callee that reads and writes none of the [`Stores`]: a lookup in the level's
/// structure and the tags (a point's leaf, a cluster's flags) or arithmetic on its arguments alone
/// ([`Args::storeless`]). The guest host puts no store before it and reads none back after, so it
/// costs the call alone; a callee that reads an actor, an object or the random stream is not one.
pub(crate) async fn call_level(cx: &mut AiCx<'_>, addr: u32, regs: &[(Reg, u32)], stack: &[u32], mem: &mut [Option<Mem>]) -> Ret {
    let mut args = Args::none();
    args.storeless = true;
    for &(r, v) in regs {
        args.regs[r as usize] = v;
    }
    args.stack[..stack.len()].copy_from_slice(stack);
    assert!(mem.len() <= MEMS, "sim-ai: a call passes at most {MEMS} pointers");
    args.mem[..mem.len()].clone_from_slice(mem);
    let st = Stores { ai: &mut *cx.ai, objects: &mut *cx.objects, rng: &mut *cx.rng };
    let ret = cx.host.callout(addr, &mut args, st).await;
    mem.clone_from_slice(&args.mem[..mem.len()]);
    ret
}

/// A [`Mem`] block of three floats, passed in `at`.
pub(crate) fn vec3(at: Slot, v: [f32; 3]) -> Option<Mem> {
    Some(Mem::floats(at, &v))
}
