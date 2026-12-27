//! Async entries: Rust bodies for guest functions that call back into the
//! guest (docs/hooking/hooks/feature-engine.md "Calling code that is still recompiled").
//!
//! One host thread drives every guest thread, so a Rust body cannot make a
//! guest call as a plain call: the call has to unwind to the scheduler and
//! come back. An entry is therefore an `async` block. Each guest call is an
//! `.await` on [`Cx::call`]; whoever drives the future (the installer in
//! the game, [`testing::run`] in a test) sees the call, makes it, and polls
//! again with the callee's registers. The compiler writes the state machine
//! that hand-written continuation closures used to spell out.
//!
//! Guest memory is taken per closure ([`Cx::read`], [`Cx::write`]), so no
//! guard is held across an await, and the future is `Send + 'static`.
//!
//! ```
//! use guest_layout::entry::{self, Cx, GuestCall, Ret};
//! use guest_layout::testing::FakeGuest;
//!
//! // A thiscall body that asks the guest for a length and returns twice it.
//! let f = |cx: Cx| -> entry::EntryFuture {
//!     Box::pin(async move {
//!         let this = cx.entry().ecx;
//!         let r = cx.call(GuestCall::new(0x1000).ecx(this)).await?;
//!         Ok(Ret::new(r.eax * 2, 0))
//!     })
//! };
//! let mut g = FakeGuest::new();
//! g.map(0x8000, 0x1000);
//! let regs = entry::Regs { ecx: 7, esp: 0x8800, ..Default::default() };
//! let run = entry::testing::run(&f, g, regs, |call, _| {
//!     assert_eq!(call.ecx, Some(7));
//!     entry::Regs { eax: 21, ..Default::default() }
//! });
//! assert_eq!(run.result, Ok(Ret::new(42, 0)));
//! assert_eq!(run.calls.len(), 1);
//! ```

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

pub mod live_in;

use crate::memory::{GuestMemory, MemFault};
use crate::points::{Loc, Sig};

/// The integer registers, the XMM registers and an x87 result at entry or
/// after a guest call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Regs {
    pub eax: u32,
    pub ecx: u32,
    pub edx: u32,
    pub ebx: u32,
    pub esp: u32,
    pub ebp: u32,
    pub esi: u32,
    pub edi: u32,
    pub xmm0: u128,
    /// XMM3 to XMM7, as the caller left them or the callee returned them.
    pub xmm_hi: [u128; 5],
    /// After a call: the value the callee returned in `st(0)`, as the
    /// 80-bit register holds it (64-bit significand, then sign and
    /// exponent), when it left the x87 stack one deeper than it found it
    /// with its [`GuestCall::x87`] arguments popped. The driver pops it, so
    /// the stack is as it was before the call. `None` at entry and for a
    /// callee that returns nothing there.
    pub st0: Option<[u8; 10]>,
}

/// One call into the guest: the target, the registers to set (unset ones
/// keep their value), and the stack arguments, `args[0]` at `[esp+4]` when
/// the callee starts. The stack is put back after the call whatever the
/// callee pops, so caller- and callee-cleanup are the same here.
///
/// The call is made at the body's entry `ESP` lowered by `reserve` bytes:
/// a body that keeps a frame below its entry `ESP`, as the function it
/// replaces did, reserves the frame so its callees' frames go below it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuestCall {
    pub target: u32,
    pub eax: Option<u32>,
    pub ecx: Option<u32>,
    pub edx: Option<u32>,
    pub ebx: Option<u32>,
    pub esi: Option<u32>,
    pub edi: Option<u32>,
    pub xmm0: Option<u128>,
    pub xmm1: Option<u128>,
    pub xmm2: Option<u128>,
    /// XMM3 to XMM7, for callees that read a register the signature does
    /// not name (the lifted C shows which).
    pub xmm_hi: [Option<u128>; 5],
    /// Values loaded onto the x87 stack before the call, in load order:
    /// the last is `st(0)` at the callee's entry (a CRT helper such as
    /// `_CIfmod` takes its operands there and pops them). 80-bit, as
    /// [`Regs::st0`].
    pub x87: Vec<[u8; 10]>,
    /// The CPU's MXCSR becomes `(mxcsr & and) | or` before the call, as the
    /// guest's `stmxcsr`, `and`/`or` and `ldmxcsr` would leave it. A body
    /// that replaces a guest function holding those three instructions sets
    /// the same word on the call that follows them (docs/engine/havok-world-design.md,
    /// slice HV2). `None` leaves it as the last guest code left it.
    pub mxcsr: Option<(u32, u32)>,
    /// The x87 status word becomes `(status & and) | or` before the call: the
    /// flags and condition codes the body's own x87 instructions left
    /// ([`FpEffect`]). `None` leaves it as the last guest code left it.
    pub x87_status: Option<(u16, u16)>,
    pub args: Vec<u32>,
    /// Bytes below the entry `ESP` the call leaves alone.
    pub reserve: u32,
}

impl GuestCall {
    pub fn new(target: u32) -> Self {
        GuestCall {
            target,
            ..Default::default()
        }
    }
    pub fn eax(mut self, v: u32) -> Self {
        self.eax = Some(v);
        self
    }
    pub fn ecx(mut self, v: u32) -> Self {
        self.ecx = Some(v);
        self
    }
    pub fn edx(mut self, v: u32) -> Self {
        self.edx = Some(v);
        self
    }
    pub fn ebx(mut self, v: u32) -> Self {
        self.ebx = Some(v);
        self
    }
    pub fn esi(mut self, v: u32) -> Self {
        self.esi = Some(v);
        self
    }
    pub fn edi(mut self, v: u32) -> Self {
        self.edi = Some(v);
        self
    }
    pub fn xmm0(mut self, v: u128) -> Self {
        self.xmm0 = Some(v);
        self
    }
    pub fn xmm1(mut self, v: u128) -> Self {
        self.xmm1 = Some(v);
        self
    }
    pub fn xmm2(mut self, v: u128) -> Self {
        self.xmm2 = Some(v);
        self
    }
    /// XMM`n` (3 to 7).
    pub fn xmm(mut self, n: usize, v: u128) -> Self {
        assert!((3..=7).contains(&n), "xmm{n}: use xmm0, xmm1 or xmm2");
        self.xmm_hi[n - 3] = Some(v);
        self
    }
    /// Load `v` onto the x87 stack before the call, after any loaded
    /// before it.
    pub fn st(mut self, v: [u8; 10]) -> Self {
        self.x87.push(v);
        self
    }
    /// Set the MXCSR to `(mxcsr & and) | or` before the call
    /// ([`GuestCall::mxcsr`]).
    pub fn mxcsr(mut self, and: u32, or: u32) -> Self {
        self.mxcsr = Some((and, or));
        self
    }
    /// Stack arguments, first argument first.
    pub fn args(mut self, args: impl IntoIterator<Item = u32>) -> Self {
        self.args = args.into_iter().collect();
        self
    }
    /// Make the call with `ESP` lowered by `bytes` first.
    pub fn reserve(mut self, bytes: u32) -> Self {
        self.reserve = bytes;
        self
    }
    /// The callee's `ESP` at its first instruction for a body entered with
    /// `entry_esp`: below the reserve, the arguments and the return
    /// address.
    pub fn esp(&self, entry_esp: u32) -> u32 {
        entry_esp.wrapping_sub(self.reserve).wrapping_sub(4 * self.args.len() as u32).wrapping_sub(4)
    }

    /// Why this call does not fit the callee's signature, none when it
    /// does (or the signature is not read). Every register argument must
    /// be set, no other register may be, and the stack must hold at least
    /// the signature's stack arguments (more is allowed: a caller may pass
    /// data under them). A callee that reads or writes a stack argument
    /// the call did not pass reaches the entry's own frame: its return
    /// address is `[esp+4]` of a call with no stack arguments.
    pub fn shape_error(&self, sig: &Sig) -> Option<String> {
        let Sig::Fn { args, .. } = sig else {
            return None;
        };
        let regs = [
            ("eax", self.eax.is_some(), [Loc::Eax, Loc::Al, Loc::Ax].as_slice()),
            ("ecx", self.ecx.is_some(), &[Loc::Ecx]),
            ("edx", self.edx.is_some(), &[Loc::Edx]),
            ("ebx", self.ebx.is_some(), &[Loc::Ebx]),
            ("esi", self.esi.is_some(), &[Loc::Esi]),
            ("edi", self.edi.is_some(), &[Loc::Edi]),
            ("xmm0", self.xmm0.is_some(), &[Loc::Xmm0]),
        ];
        let mut why = Vec::new();
        for (reg, set, locs) in regs {
            let named = args.iter().find(|(_, l)| locs.contains(l)).map(|(n, _)| *n);
            match (named, set) {
                (Some(n), false) => why.push(format!("{n} belongs in {reg}, which is not set")),
                (None, true) => why.push(format!("{reg} is set but is no argument")),
                _ => {}
            }
        }
        let stack = args
            .iter()
            .filter_map(|(_, l)| match l {
                Loc::Stack(n) => Some(usize::from(*n) + 1),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        if self.args.len() < stack {
            why.push(format!(
                "it takes {stack} stack argument(s) and the call passes {}",
                self.args.len()
            ));
        }
        (!why.is_empty()).then(|| why.join("; "))
    }
}

/// The x87 tag of a register holding `v`: 0 valid, 1 zero, 2 special
/// (NaN, infinity, denormal, unnormal); 3 is empty.
pub fn x87_tag(v: [u8; 10]) -> u16 {
    let exp = u16::from_le_bytes([v[8], v[9]]) & 0x7fff;
    let sig = u64::from_le_bytes(v[..8].try_into().expect("eight bytes"));
    match (exp, sig) {
        (0, 0) => 1,
        (0, _) | (0x7fff, _) => 2,
        (_, s) if s >> 63 == 0 => 2,
        _ => 0,
    }
}

/// `v` widened to the 80-bit format, exactly (`fld dword`).
pub fn f80_from_f32(v: f32) -> [u8; 10] {
    let bits = v.to_bits();
    let sign = ((bits >> 31) as u16) << 15;
    let exp = (bits >> 23) & 0xff;
    let frac = u64::from(bits & 0x7f_ffff);
    let (e, sig) = match exp {
        0 if frac == 0 => (0, 0),
        // A denormal: normalise it.
        0 => {
            let shift = frac.leading_zeros() - 40;
            (0x3f81 - shift as u16, frac << (40 + shift))
        }
        0xff => (0x7fff, 1 << 63 | frac << 40),
        e => ((e + 0x3fff - 127) as u16, 1 << 63 | frac << 40),
    };
    let mut out = [0u8; 10];
    out[..8].copy_from_slice(&sig.to_le_bytes());
    out[8..].copy_from_slice(&(sign | e).to_le_bytes());
    out
}

/// How an entry returns: EAX, and the argument bytes it pops (`ret n`).
/// EBX, ESI, EDI, EBP and ESP are the caller's again, whatever the body
/// called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ret {
    pub eax: u32,
    pub pop: u16,
    /// A native sorted loop may complete additional iterations in one call.
    /// Its caller's ESI must then point at the last entry it consumed.
    pub esi: Option<u32>,
    /// The low 32 bits of `xmm0` for a body that returns a float (a
    /// replaced function whose point says `-> xmm0`); the rest is zero.
    /// `None` leaves `xmm0` as the body's guest calls left it.
    pub xmm0: Option<u32>,
    /// `ecx` for a body whose retail exit leaves a value there (a register
    /// it pops, such as `bab40`'s saved `ecx` carrying its result byte).
    /// `None` leaves `ecx` as the body's guest calls left it.
    pub ecx: Option<u32>,
    /// The MXCSR becomes `(mxcsr & and) | or` at the return: the exception
    /// flags the body's own SSE arithmetic raised ([`FpEffect`]). `None`
    /// leaves it as the body's guest calls left it.
    pub mxcsr: Option<(u32, u32)>,
    /// The x87 status word becomes `(status & and) | or` at the return, as
    /// [`GuestCall::x87_status`].
    pub x87_status: Option<(u16, u16)>,
    /// A tail transfer (retail's `jmp` to another function after its frame
    /// is gone): the registers go back as for a return, but `ESP` stays the
    /// entry's, the return address still on the stack, and execution jumps
    /// to this address, whose own `ret` returns to the caller. `pop` must
    /// be 0.
    pub tail: Option<u32>,
}

impl Ret {
    pub fn new(eax: u32, pop: u16) -> Self {
        Ret { eax, pop, esi: None, xmm0: None, ecx: None, mxcsr: None, x87_status: None, tail: None }
    }

    /// Jumps to `target` with `ESP` at the entry's ([`Ret::tail`]).
    pub fn tail(eax: u32, target: u32) -> Self {
        Ret { tail: Some(target), ..Ret::new(eax, 0) }
    }

    /// Returns `v` in `xmm0` (`movss`: the upper bits zero).
    pub fn with_xmm0(mut self, v: f32) -> Self {
        self.xmm0 = Some(v.to_bits());
        self
    }

    pub fn with_esi(mut self, esi: u32) -> Self {
        self.esi = Some(esi);
        self
    }

    pub fn with_ecx(mut self, ecx: u32) -> Self {
        self.ecx = Some(ecx);
        self
    }
}

/// What a body's own float instructions do to the CPU's float state, as
/// `(and, or)` masks: the MXCSR's sticky exception flags its SSE arithmetic
/// raises, and the x87 status word's flags and condition codes its x87
/// instructions leave. A body records them with [`Cx::fp`] as it runs; the
/// effects gathered so far go out on the next guest call
/// ([`GuestCall::mxcsr`], [`GuestCall::x87_status`]) or on the return
/// ([`Ret::mxcsr`], [`Ret::x87_status`]), so the callee and the caller see
/// them where retail's instructions left them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FpEffect {
    pub mxcsr: Option<(u32, u32)>,
    pub x87_status: Option<(u16, u16)>,
}

/// `first` then `then`, as one `(and, or)`.
fn compose<T>(first: Option<(T, T)>, then: Option<(T, T)>) -> Option<(T, T)>
where
    T: Copy + std::ops::BitAnd<Output = T> + std::ops::BitOr<Output = T>,
{
    match (first, then) {
        (None, x) | (x, None) => x,
        (Some((a1, o1)), Some((a2, o2))) => Some((a1 & a2, (o1 & a2) | o2)),
    }
}

impl FpEffect {
    /// `self`, then `later`.
    pub fn then(self, later: FpEffect) -> FpEffect {
        FpEffect { mxcsr: compose(self.mxcsr, later.mxcsr), x87_status: compose(self.x87_status, later.x87_status) }
    }
    pub fn is_none(&self) -> bool {
        self.mxcsr.is_none() && self.x87_status.is_none()
    }
}

/// Why an entry did not return.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryError {
    /// A guest access from Rust faulted.
    Fault(MemFault),
    /// The body awaited something other than a guest call.
    Stalled,
    /// A nested isolated guest call failed.
    IsolatedCall(String),
}

impl From<MemFault> for EntryError {
    fn from(f: MemFault) -> Self {
        EntryError::Fault(f)
    }
}

impl std::fmt::Display for EntryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EntryError::Fault(m) => write!(
                f,
                "guest {} fault at {:#010x} ({} bytes)",
                if m.write { "write" } else { "read" },
                m.addr,
                m.len
            ),
            EntryError::IsolatedCall(msg) => f.write_str(msg),
            EntryError::Stalled => f.write_str("awaited something other than a guest call"),
        }
    }
}

pub type EntryResult = Result<Ret, EntryError>;
pub type EntryFuture = Pin<Box<dyn Future<Output = EntryResult> + Send>>;
/// An entry: called once per guest call with a fresh [`Cx`].
pub type EntryFn = dyn Fn(Cx) -> EntryFuture + Send + Sync;

/// Guest memory for a [`Cx`], taken for one closure at a time.
pub trait Mem: Send + Sync {
    fn with(&self, f: &mut dyn FnMut(&mut dyn GuestMemory));
    /// The process's guest memory, when this is it: a handle that may outlive the entry (the
    /// runtime's). `None` for memory an entry owns (a harness's), which no reader may keep past
    /// the entry.
    fn process(&self) -> Option<Arc<dyn Mem>> {
        None
    }
    /// Logical year, month, day, hour, minute and second, when a kernel is installed.
    /// Like the counter, read only outside memory closures.
    fn calendar(&self) -> Option<[u16; 6]> {
        None
    }
    /// The next value of the guest's time-stamp counter, the one `rdtsc` reads
    /// (`runtime::tsc`), when this is the process's memory; `None` for a
    /// harness's. Called with no memory closure open: the counter's clock
    /// takes the kernel lock, which comes before guest memory.
    fn tsc(&self) -> Option<u64> {
        None
    }
}

impl<G: GuestMemory + Send> Mem for Mutex<G> {
    fn with(&self, f: &mut dyn FnMut(&mut dyn GuestMemory)) {
        let mut g = self.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut *g)
    }
}

impl<M: Mem + ?Sized> Mem for Arc<M> {
    fn with(&self, f: &mut dyn FnMut(&mut dyn GuestMemory)) {
        (**self).with(f)
    }
    fn process(&self) -> Option<Arc<dyn Mem>> {
        (**self).process()
    }
    fn calendar(&self) -> Option<[u16; 6]> {
        (**self).calendar()
    }
    fn tsc(&self) -> Option<u64> {
        (**self).tsc()
    }
}

enum Slot {
    Idle,
    Want(GuestCall),
    Made,
    Done(Regs),
}

struct Inner {
    mem: Box<dyn Mem>,
    entry: Regs,
    /// The guest's MXCSR at entry, where the caller knows it.
    mxcsr: Option<u32>,
    /// The guest's x87 control word at entry, where the caller knows it.
    x87_control: Option<u16>,
    /// The float effects not yet handed out ([`FpEffect`]).
    fp: Mutex<FpEffect>,
    slot: Mutex<Slot>,
}

/// What an entry body gets: the registers it was entered with, guest
/// memory per closure, and guest calls. Cheap to clone.
#[derive(Clone)]
pub struct Cx(Arc<Inner>);

impl Cx {
    pub fn new(mem: impl Mem + 'static, entry: Regs) -> Self {
        Cx(Arc::new(Inner {
            mem: Box::new(mem),
            entry,
            mxcsr: None,
            x87_control: None,
            fp: Mutex::new(FpEffect::default()),
            slot: Mutex::new(Slot::Idle),
        }))
    }
    /// [`Self::new`] for an entry entered with the guest's MXCSR at `mxcsr`
    /// (the runtime's entries: `hooks::entry::start_with`).
    pub fn with_mxcsr(mem: impl Mem + 'static, entry: Regs, mxcsr: u32) -> Self {
        Cx(Arc::new(Inner {
            mem: Box::new(mem),
            entry,
            mxcsr: Some(mxcsr),
            x87_control: None,
            fp: Mutex::new(FpEffect::default()),
            slot: Mutex::new(Slot::Idle),
        }))
    }
    /// [`Self::with_mxcsr`] with the guest's x87 control word at `control`
    /// too (the runtime's entries: `hooks::entry::start_with`).
    pub fn with_fpu(mem: impl Mem + 'static, entry: Regs, mxcsr: u32, control: u16) -> Self {
        Cx(Arc::new(Inner {
            mem: Box::new(mem),
            entry,
            mxcsr: Some(mxcsr),
            x87_control: Some(control),
            fp: Mutex::new(FpEffect::default()),
            slot: Mutex::new(Slot::Idle),
        }))
    }
    /// The guest's x87 control word at entry, or `None` for a context made
    /// without it (a harness's).
    pub fn x87_control(&self) -> Option<u16> {
        self.0.x87_control
    }
    /// The guest's MXCSR at entry, or `None` for a context made without it
    /// (a harness's).
    pub fn mxcsr(&self) -> Option<u32> {
        self.0.mxcsr
    }
    /// The registers at entry (`esp` points at the return address).
    pub fn entry(&self) -> Regs {
        self.0.entry
    }
    /// The kernel calendar ([`Mem::calendar`]). Call outside memory closures.
    pub fn calendar(&self) -> Option<[u16; 6]> {
        self.0.mem.calendar()
    }
    /// The guest's next `rdtsc` value ([`Mem::tsc`]), or `None` for a context
    /// whose memory has no counter (a harness's). Never call it inside
    /// [`Cx::read`] or [`Cx::write`].
    pub fn tsc(&self) -> Option<u64> {
        self.0.mem.tsc()
    }
    /// The process's guest memory behind this entry, if it is the process's ([`Mem::process`]):
    /// a handle a reader may keep after the entry ends.
    pub fn process_memory(&self) -> Option<Arc<dyn Mem>> {
        self.0.mem.process()
    }
    /// The `n`-th dword stack argument at entry (0-based: `[esp+4+4n]`).
    pub fn arg(&self, n: u32) -> Result<u32, MemFault> {
        let at = self.0.entry.esp.wrapping_add(4 + 4 * n);
        self.read(|m| m.u32(at))
    }
    /// Runs `f` on guest memory. Never hold what it returns across an await
    /// if it borrows memory (it cannot: the borrow ends here).
    pub fn read<T>(&self, f: impl FnOnce(&dyn GuestMemory) -> T) -> T {
        let mut f = Some(f);
        let mut out = None;
        self.0.mem.with(&mut |m| {
            if let Some(f) = f.take() {
                out = Some(f(m));
            }
        });
        out.expect("Mem::with runs its closure")
    }
    /// Runs `f` on guest memory, mutably.
    pub fn write<T>(&self, f: impl FnOnce(&mut dyn GuestMemory) -> T) -> T {
        let mut f = Some(f);
        let mut out = None;
        self.0.mem.with(&mut |m| {
            if let Some(f) = f.take() {
                out = Some(f(m));
            }
        });
        out.expect("Mem::with runs its closure")
    }
    /// Calls into the guest; resolves to the registers when it returns.
    /// A debug build checks the call sets every register its target reads
    /// at entry ([`live_in`]), naming this call's source line.
    #[track_caller]
    pub fn call(&self, call: GuestCall) -> CallFuture {
        if cfg!(debug_assertions) && live_in::missing(call.target, live_in::set_by(&call)).all != 0 {
            let at = std::panic::Location::caller();
            live_in::check(&format!("{}:{}", at.file(), at.line()), call.target, live_in::set_by(&call));
        }
        self.future(call)
    }
    /// [`Cx::call`] for a port that names its calls (`what`, as
    /// `callouts::call` does): the live-in check names it and the source
    /// line.
    #[track_caller]
    pub fn call_as(&self, what: &str, call: GuestCall) -> CallFuture {
        if cfg!(debug_assertions) && live_in::missing(call.target, live_in::set_by(&call)).all != 0 {
            let at = std::panic::Location::caller();
            live_in::check(&format!("{what} ({}:{})", at.file(), at.line()), call.target, live_in::set_by(&call));
        }
        self.future(call)
    }
    fn future(&self, call: GuestCall) -> CallFuture {
        CallFuture {
            cx: self.clone(),
            call: Some(call),
        }
    }

    /// Records what the body's own float instructions did ([`FpEffect`]),
    /// after what it recorded before.
    pub fn fp(&self, effect: FpEffect) {
        let mut fp = self.0.fp.lock().unwrap_or_else(|e| e.into_inner());
        *fp = fp.then(effect);
    }
    /// The float effects recorded since the last call or return, taken.
    pub fn take_fp(&self) -> FpEffect {
        std::mem::take(&mut *self.0.fp.lock().unwrap_or_else(|e| e.into_inner()))
    }
    fn slot(&self) -> std::sync::MutexGuard<'_, Slot> {
        self.0.slot.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The future of one [`Cx::call`].
pub struct CallFuture {
    cx: Cx,
    call: Option<GuestCall>,
}

impl Future for CallFuture {
    type Output = Result<Regs, EntryError>;
    fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        if let Some(mut call) = self.call.take() {
            // The body's float effects so far happen before the call's own MXCSR.
            let fp = self.cx.take_fp();
            call.mxcsr = compose(fp.mxcsr, call.mxcsr);
            call.x87_status = compose(fp.x87_status, call.x87_status);
            *self.cx.slot() = Slot::Want(call);
            return Poll::Pending;
        }
        let mut slot = self.cx.slot();
        match std::mem::replace(&mut *slot, Slot::Idle) {
            Slot::Done(r) => Poll::Ready(Ok(r)),
            other => {
                *slot = other;
                Poll::Pending
            }
        }
    }
}

/// What a driver does next.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Make this call, then [`resume`] with its registers and poll again.
    Call(GuestCall),
    /// The body finished.
    Done(EntryResult),
}

/// Polls the body once. A body pending on anything but a guest call is
/// [`EntryError::Stalled`] (there is nothing else to wait for).
pub fn poll(fut: &mut EntryFuture, cx: &Cx) -> Step {
    let mut task = Context::from_waker(Waker::noop());
    match fut.as_mut().poll(&mut task) {
        Poll::Ready(r) => Step::Done(r.map(|mut ret| {
            let fp = cx.take_fp();
            ret.mxcsr = compose(fp.mxcsr, ret.mxcsr);
            ret.x87_status = compose(fp.x87_status, ret.x87_status);
            ret
        })),
        Poll::Pending => {
            let mut slot = cx.slot();
            match std::mem::replace(&mut *slot, Slot::Made) {
                Slot::Want(c) => Step::Call(c),
                _ => {
                    *slot = Slot::Idle;
                    Step::Done(Err(EntryError::Stalled))
                }
            }
        }
    }
}

/// Hands a finished call's registers to the body that asked for it.
pub fn resume(cx: &Cx, regs: Regs) {
    *cx.slot() = Slot::Done(regs);
}

/// Running entries without the runtime: fake callees on a fake guest.
pub mod testing {
    use super::*;
    use crate::testing::FakeGuest;

    /// What [`run`] saw.
    pub struct Run {
        pub result: EntryResult,
        /// Every guest call, in order.
        pub calls: Vec<GuestCall>,
        pub guest: FakeGuest,
    }

    /// The return address [`run`] writes for a call with a reserve.
    pub const RETURN: u32 = 0xffff_fff0;

    /// Runs `f` entered with `regs` on `guest`, answering each guest call
    /// with `callee` (which may change memory as the real callee would).
    /// A call with a [`GuestCall::reserve`] has its arguments and
    /// [`RETURN`] written where the driver pushes them
    /// ([`GuestCall::esp`]), so that stack must be mapped; a call without
    /// one touches no stack.
    pub fn run(
        f: &EntryFn,
        guest: FakeGuest,
        regs: Regs,
        mut callee: impl FnMut(&GuestCall, &mut dyn GuestMemory) -> Regs,
    ) -> Run {
        let mem = Arc::new(Mutex::new(guest));
        let cx = Cx::new(Arc::clone(&mem), regs);
        let mut fut = f(cx.clone());
        let mut calls = Vec::new();
        let result = loop {
            match poll(&mut fut, &cx) {
                Step::Done(Ok(ret)) if ret.tail.is_some() => {
                    // The tail transfer, answered as a call made at the entry's
                    // `ESP`: the callee's `eax` and pops are the entry's.
                    let t = ret.tail.unwrap_or_default();
                    let c = GuestCall::new(t).eax(ret.eax).ebx(regs.ebx).esi(ret.esi.unwrap_or(regs.esi)).edi(regs.edi);
                    let out = callee(&c, &mut *mem.lock().unwrap());
                    calls.push(c);
                    break Ok(Ret { eax: out.eax, tail: None, ..ret });
                }
                Step::Done(r) => break r,
                Step::Call(c) => {
                    let out = {
                        let mut g = mem.lock().unwrap();
                        if c.reserve != 0 {
                            let esp = c.esp(regs.esp);
                            for (i, &v) in std::iter::once(&RETURN).chain(&c.args).enumerate() {
                                let at = esp.wrapping_add(4 * i as u32);
                                g.set_u32(at, v)
                                    .unwrap_or_else(|f| panic!("call {:#x}: its stack at {at:#x} is not mapped: {f:?}", c.target));
                            }
                        }
                        callee(&c, &mut *g)
                    };
                    calls.push(c);
                    resume(&cx, out);
                }
            }
        };
        drop(fut);
        drop(cx);
        let guest = Arc::try_unwrap(mem)
            .expect("the entry kept no memory handle")
            .into_inner()
            .unwrap();
        Run {
            result,
            calls,
            guest,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeGuest;

    fn boxed(
        f: impl Fn(Cx) -> Pin<Box<dyn Future<Output = EntryResult> + Send>> + Send + Sync,
    ) -> impl Fn(Cx) -> EntryFuture + Send + Sync {
        f
    }

    /// `fld dword` of these, as the x87 holds them.
    #[test]
    fn floats_widen_to_the_80_bit_format_exactly() {
        let f80 = |sig: u64, se: u16| {
            let mut v = [0u8; 10];
            v[..8].copy_from_slice(&sig.to_le_bytes());
            v[8..].copy_from_slice(&se.to_le_bytes());
            v
        };
        assert_eq!(f80_from_f32(1.0), f80(1 << 63, 0x3fff));
        assert_eq!(f80_from_f32(-2.5), f80(0xa000_0000_0000_0000, 0xc000));
        assert_eq!(f80_from_f32(0.0), f80(0, 0));
        assert_eq!(f80_from_f32(-0.0), f80(0, 0x8000));
        assert_eq!(f80_from_f32(f32::INFINITY), f80(1 << 63, 0x7fff));
        // The smallest denormal, 2^-149.
        assert_eq!(f80_from_f32(f32::from_bits(1)), f80(1 << 63, 0x3fff - 149));
        // The largest, (2^23 - 1) * 2^-149.
        assert_eq!(f80_from_f32(f32::from_bits(0x7f_ffff)), f80(0xffff_fe00_0000_0000, 0x3fff - 127));
        assert_eq!(x87_tag(f80_from_f32(1.0)), 0);
        assert_eq!(x87_tag(f80_from_f32(-0.0)), 1);
        assert_eq!(x87_tag(f80_from_f32(f32::NAN)), 2);
        assert_eq!(x87_tag(f80(1, 0)), 2);
        assert_eq!(x87_tag(f80(1, 0x3fff)), 2);
    }

    #[test]
    fn a_call_loads_its_x87_operands_in_order() {
        let c = GuestCall::new(0x373b6a).st(f80_from_f32(5.0)).st(f80_from_f32(2.0));
        assert_eq!(c.x87, [f80_from_f32(5.0), f80_from_f32(2.0)]);
    }

    #[test]
    fn a_call_with_a_stack_argument_in_a_register_is_the_wrong_shape() {
        use crate::points;
        // The Firefight drop ship's crash: the list cast takes the `ai` on
        // the stack and writes its list datum over that slot, so passing the
        // squad in EAX with no stack argument let it overwrite the entry's
        // return address.
        let sig = &points::OBJECT_LIST_FROM_AI.sig;
        let bad = GuestCall::new(points::OBJECT_LIST_FROM_AI.base).eax(1);
        let why = bad.shape_error(sig).expect("the register call is refused");
        assert!(why.contains("eax is set but is no argument"), "{why}");
        assert!(why.contains("1 stack argument(s) and the call passes 0"), "{why}");
        let good = GuestCall::new(points::OBJECT_LIST_FROM_AI.base).args([1]);
        assert_eq!(good.shape_error(sig), None);
    }

    #[test]
    fn register_arguments_must_be_set_and_extra_stack_words_are_allowed() {
        use crate::points;
        let sig = &points::VEHICLE_LOAD.sig;
        let no_edx = GuestCall::new(points::VEHICLE_LOAD.base).args([u32::MAX, 7]);
        assert!(no_edx.shape_error(sig).unwrap().contains("vehicle belongs in edx"));
        let more = GuestCall::new(points::VEHICLE_LOAD.base).edx(3).args([u32::MAX, 7, 0]);
        assert_eq!(more.shape_error(sig), None);
        assert_eq!(GuestCall::new(0x1234).eax(1).shape_error(&points::Sig::Opaque), None);
    }

    #[test]
    fn calls_are_made_in_order_with_their_results_and_memory_between() {
        let f = boxed(|cx| {
            Box::pin(async move {
                let a = cx.call(GuestCall::new(0x100).args([1, 2])).await?;
                cx.write(|m| m.set_u32(0x5000, a.eax))?;
                let b = cx.call(GuestCall::new(0x200).edi(a.eax)).await?;
                Ok(Ret::new(b.eax + cx.read(|m| m.u32(0x5000))?, 8))
            })
        });
        let mut g = FakeGuest::new();
        g.map(0x5000, 4);
        let run = testing::run(&f, g, Regs::default(), |c, m| match c.target {
            0x100 => Regs {
                eax: c.args[0] + c.args[1],
                ..Default::default()
            },
            0x200 => {
                // The callee sees what the body wrote before calling it.
                assert_eq!(m.u32(0x5000), Ok(3));
                Regs {
                    eax: c.edi.unwrap() * 10,
                    ..Default::default()
                }
            }
            _ => panic!("unexpected call"),
        });
        assert_eq!(run.result, Ok(Ret::new(33, 8)));
        assert_eq!(
            run.calls,
            [
                GuestCall::new(0x100).args([1, 2]),
                GuestCall::new(0x200).edi(3)
            ]
        );
    }

    #[test]
    fn a_fault_ends_the_body_and_no_further_call_is_made() {
        let f = boxed(|cx| {
            Box::pin(async move {
                cx.read(|m| m.u32(0x9000))?;
                cx.call(GuestCall::new(0x100)).await?;
                Ok(Ret::new(0, 0))
            })
        });
        let run = testing::run(&f, FakeGuest::new(), Regs::default(), |_, _| {
            panic!("no call after a fault")
        });
        assert!(matches!(
            run.result,
            Err(EntryError::Fault(MemFault { addr: 0x9000, .. }))
        ));
    }

    #[test]
    fn arguments_are_read_from_the_entry_stack() {
        let f = boxed(|cx| Box::pin(async move { Ok(Ret::new(cx.arg(1)?, 8)) }));
        let mut g = FakeGuest::new();
        g.put_u32(0x7000, 0xdead)
            .put_u32(0x7004, 1)
            .put_u32(0x7008, 2);
        let regs = Regs {
            esp: 0x7000,
            ..Default::default()
        };
        let run = testing::run(&f, g, regs, |_, _| unreachable!());
        assert_eq!(run.result, Ok(Ret::new(2, 8)));
    }

    /// A tail transfer is the last call, made with the entry's `eax`,
    /// `ebx`, `esi` and `edi`; its `eax` is the entry's answer.
    #[test]
    fn a_tail_transfer_is_answered_as_the_last_call() {
        let f = boxed(|_cx| Box::pin(async move { Ok(Ret::tail(5, 0x1234)) }));
        let regs = Regs { ebx: 1, esi: 2, edi: 3, esp: 0x7000, ..Default::default() };
        let run = testing::run(&f, FakeGuest::new(), regs, |c, _| {
            assert_eq!((c.target, c.eax, c.ebx, c.esi, c.edi), (0x1234, Some(5), Some(1), Some(2), Some(3)));
            Regs { eax: 9, ..Default::default() }
        });
        assert_eq!(run.result, Ok(Ret::new(9, 0)));
        assert_eq!(run.calls.len(), 1);
        assert_eq!(run.calls[0].reserve, 0);
    }

    #[test]
    fn a_reserved_call_is_made_below_the_reserved_bytes() {
        let f = boxed(|cx| {
            Box::pin(async move {
                let esp = cx.entry().esp;
                // The body's frame, below its entry ESP.
                cx.write(|m| m.set_u32(esp - 8, 0xfeed))?;
                cx.call(GuestCall::new(0x100).reserve(0x40).args([7, 8])).await?;
                Ok(Ret::new(cx.read(|m| m.u32(esp - 8))?, 0))
            })
        });
        let mut g = FakeGuest::new();
        g.map(0x7000, 0x1000);
        let regs = Regs { esp: 0x7800, ..Default::default() };
        let run = testing::run(&f, g, regs, |c, m| {
            let esp = c.esp(0x7800);
            assert_eq!(esp, 0x7800 - 0x40 - 8 - 4);
            assert_eq!(m.u32(esp), Ok(testing::RETURN));
            assert_eq!((m.u32(esp + 4), m.u32(esp + 8)), (Ok(7), Ok(8)));
            // The callee's own frame goes below its ESP.
            m.set_u32(esp - 4, 0xdead).unwrap();
            Regs::default()
        });
        assert_eq!(run.result, Ok(Ret::new(0xfeed, 0)), "the frame is untouched");
        assert_eq!(run.calls[0].reserve, 0x40);
    }

    #[test]
    fn a_body_is_polled_once_per_guest_call_plus_one_and_takes_memory_only_when_it_asks() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        // The driver's cost scales with the calls a body makes: one poll
        // per call and one to finish. Polling never touches guest memory;
        // only the body's own reads and writes do.
        struct Counted(Mutex<FakeGuest>, Arc<AtomicUsize>);
        impl Mem for Counted {
            fn with(&self, f: &mut dyn FnMut(&mut dyn GuestMemory)) {
                self.1.fetch_add(1, Ordering::Relaxed);
                self.0.with(f)
            }
        }
        let withs = Arc::new(AtomicUsize::new(0));
        let mut g = FakeGuest::new();
        g.map(0x5000, 4);
        let cx = Cx::new(Counted(Mutex::new(g), Arc::clone(&withs)), Regs::default());
        let body = cx.clone();
        let mut fut: EntryFuture = Box::pin(async move {
            for target in [0x100, 0x200, 0x300] {
                body.call(GuestCall::new(target)).await?;
            }
            body.write(|m| m.set_u32(0x5000, 1))?;
            Ok(Ret::new(body.read(|m| m.u32(0x5000))?, 0))
        });
        let mut polls = 0;
        let result = loop {
            polls += 1;
            match poll(&mut fut, &cx) {
                Step::Done(r) => break r,
                Step::Call(_) => resume(&cx, Regs::default()),
            }
        };
        assert_eq!(result, Ok(Ret::new(1, 0)));
        assert_eq!(polls, 4, "three calls, then the finish");
        assert_eq!(
            withs.load(Ordering::Relaxed),
            2,
            "the body's write and read only"
        );
    }

    #[test]
    fn a_call_without_a_reserve_is_made_at_the_entry_esp() {
        let call = GuestCall::new(1).args([1]);
        assert_eq!(call.reserve, 0);
        assert_eq!(call.esp(0x1000), 0x1000 - 8);
    }

    #[test]
    fn awaiting_anything_else_is_a_stall_not_a_hang() {
        let f = boxed(|_| {
            Box::pin(async move {
                std::future::pending::<()>().await;
                Ok(Ret::new(0, 0))
            })
        });
        let run = testing::run(&f, FakeGuest::new(), Regs::default(), |_, _| unreachable!());
        assert_eq!(run.result, Err(EntryError::Stalled));
    }

    #[test]
    fn the_future_is_send_and_static() {
        fn is_send<T: Send + 'static>(_: &T) {}
        let cx = Cx::new(Mutex::new(FakeGuest::new()), Regs::default());
        let fut: EntryFuture = Box::pin(async move {
            cx.call(GuestCall::new(1)).await?;
            Ok(Ret::new(0, 0))
        });
        is_send(&fut);
    }
}
