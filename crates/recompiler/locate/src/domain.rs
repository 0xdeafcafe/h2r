//! The abstract domain (lane P0): a value is a small set of `(base,
//! strided interval)` pairs, or unknown with a [`Reason`]. Every value
//! carries the entry resources it was computed from ([`Val::deps`]), which
//! the live-in and write-through effects read.
//!
//! `docs/recompiler/locate/locate.md` ("The domain") describes the bases
//! and how the later lanes bind the symbolic ones.

use ir::Gpr;

/// An offset this far out is unbounded.
pub const INF: i64 = 1 << 40;

/// Frame offsets at and below half this are the aligned frame's: offset
/// `ALIGNED + j` is `j` bytes from where `and esp, -2^n` left ESP, a fixed
/// but unknown amount (less than the alignment) below the offset it
/// rounded ([`crate::walk::FnResult::align`]). Keyed in one slot map with
/// the plain frame, the aligned slots lie below every plain slot, as they
/// do on the stack.
pub const ALIGNED: i32 = -(1 << 28);

/// At most this many bases in one value; a wider set is unknown.
pub const MAX_BASES: usize = 4;

/// `lo..=hi` in steps of `stride` (`stride` is 0 exactly when `lo == hi`).
/// `lo` at `-INF` or `hi` at `INF` is unbounded that way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Si {
    pub lo: i64,
    pub hi: i64,
    pub stride: u32,
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl Si {
    pub const FULL: Si = Si { lo: -INF, hi: INF, stride: 1 };

    pub const fn single(v: i64) -> Si {
        Si { lo: v, hi: v, stride: 0 }
    }

    /// `lo..=hi` in steps of `stride`, clamped to the unbounded marks.
    pub fn range(lo: i64, hi: i64, stride: u64) -> Si {
        let lo = lo.max(-INF);
        let hi = hi.min(INF);
        if lo >= hi {
            return Si::single(lo);
        }
        let stride = if lo == -INF || hi == INF { stride.clamp(1, u64::from(u32::MAX)) } else { stride.clamp(1, (hi - lo) as u64) };
        Si { lo, hi, stride: stride as u32 }
    }

    /// The values of a `bits`-wide unsigned integer.
    pub fn unsigned(bits: u32) -> Si {
        if bits >= 32 { Si::range(0, (1i64 << 32) - 1, 1) } else { Si::range(0, (1i64 << bits) - 1, 1) }
    }

    pub fn is_single(&self) -> bool {
        self.lo == self.hi
    }

    /// One value that can be a global's address (at least 64 KiB).
    pub fn is_single_global(&self) -> bool {
        self.single_value().is_some_and(|v| (0x1_0000..1i64 << 32).contains(&v))
    }

    pub fn single_value(&self) -> Option<i64> {
        self.is_single().then_some(self.lo)
    }

    /// Both ends finite and less than 2^32 apart.
    pub fn bounded(&self) -> bool {
        self.lo > -INF && self.hi < INF && self.hi - self.lo < (1i64 << 32)
    }

    /// How many values (saturating).
    pub fn count(&self) -> u64 {
        if !self.bounded() {
            return u64::MAX;
        }
        if self.stride == 0 { 1 } else { ((self.hi - self.lo) as u64) / u64::from(self.stride) + 1 }
    }

    fn step(&self) -> u64 {
        u64::from(self.stride)
    }

    pub fn add(&self, o: &Si) -> Si {
        let stride = gcd(self.step(), o.step());
        let lo = if self.lo <= -INF || o.lo <= -INF { -INF } else { self.lo + o.lo };
        let hi = if self.hi >= INF || o.hi >= INF { INF } else { self.hi + o.hi };
        Si::range(lo, hi, stride.max(1))
    }

    pub fn neg(&self) -> Si {
        let lo = if self.hi >= INF { -INF } else { -self.hi };
        let hi = if self.lo <= -INF { INF } else { -self.lo };
        Si { lo, hi, stride: self.stride }
    }

    /// Times a constant.
    pub fn scale(&self, k: i64) -> Si {
        if k == 0 {
            return Si::single(0);
        }
        let mul = |v: i64| -> i64 { if v <= -INF || v >= INF { if (v > 0) == (k > 0) { INF } else { -INF } } else { v.saturating_mul(k).clamp(-INF, INF) } };
        let (a, b) = (mul(self.lo), mul(self.hi));
        Si::range(a.min(b), a.max(b), self.step().saturating_mul(k.unsigned_abs()).max(1))
    }

    pub fn join(&self, o: &Si) -> Si {
        let lo = self.lo.min(o.lo);
        let hi = self.hi.max(o.hi);
        let stride = gcd(gcd(self.step(), o.step()), self.lo.abs_diff(o.lo));
        Si::range(lo, hi, stride.max(1))
    }

    /// `old` widened by `new`: an end that moved goes to its unbounded mark.
    pub fn widen(old: &Si, new: &Si) -> Si {
        let j = old.join(new);
        let lo = if j.lo < old.lo { -INF } else { j.lo };
        let hi = if j.hi > old.hi { INF } else { j.hi };
        Si::range(lo, hi, j.step().max(1))
    }

    /// The values that also lie in `lo..=hi`; `None` if there are none.
    pub fn meet(&self, lo: i64, hi: i64) -> Option<Si> {
        let mut nlo = self.lo.max(lo);
        let nhi = self.hi.min(hi);
        if self.stride > 1 && nlo > self.lo && self.lo > -INF {
            let s = i64::from(self.stride);
            let r = (nlo - self.lo).rem_euclid(s);
            if r != 0 {
                nlo += s - r;
            }
        }
        if nlo > nhi {
            return None;
        }
        if nlo == nhi {
            return Some(Si::single(nlo));
        }
        Some(Si::range(nlo, nhi, self.step().max(1)))
    }

    /// Every value of `o` is a value of `self`.
    pub fn covers(&self, o: &Si) -> bool {
        if o.lo < self.lo || o.hi > self.hi {
            return false;
        }
        if self.stride <= 1 {
            return self.stride == 1 || o.is_single();
        }
        let s = i64::from(self.stride);
        (o.lo - self.lo).rem_euclid(s) == 0 && (o.is_single() || i64::from(o.stride) % s == 0)
    }

    /// Every value lies in `0..2^32`.
    pub fn in_u32(&self) -> bool {
        self.lo >= 0 && self.hi < (1i64 << 32)
    }

    /// Every value lies in the signed 32-bit range.
    pub fn in_i32(&self) -> bool {
        self.lo >= i64::from(i32::MIN) && self.hi <= i64::from(i32::MAX)
    }
}

impl std::fmt::Display for Si {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let end = |v: i64| {
            if v <= -INF {
                "-inf".to_string()
            } else if v >= INF {
                "inf".to_string()
            } else if v < 0 {
                format!("-{:#x}", -v)
            } else {
                format!("{v:#x}")
            }
        };
        if self.is_single() { write!(f, "{}", end(self.lo)) } else { write!(f, "[{}..{}]/{}", end(self.lo), end(self.hi), self.stride) }
    }
}

/// What a symbolic pointer starts from: a value the function does not
/// compute itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Root {
    /// The value held at this absolute address.
    Global(u32),
    /// The stack word at this offset from ESP at entry: 0 is the return
    /// address, 4 the first stack argument (bound by P2).
    Arg(i32),
    /// The register's value at entry (bound by P2).
    Entry(Gpr),
    /// What the call at `site` left in `reg`: the callee wrote it, and its
    /// summary could not say what with (bound by P2).
    Ret { site: u32, reg: Gpr },
    /// The block an allocator call at this site returns (P2 names the
    /// allocators; P1 never makes one).
    Alloc(u32),
    /// The value held at this offset in the fs segment (thread-local).
    Tls(u32),
}

impl std::fmt::Display for Root {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Root::Global(g) => write!(f, "[{g:#010x}]"),
            Root::Arg(o) => write!(f, "arg[esp+{o:#x}]"),
            Root::Entry(r) => write!(f, "entry {}", reg_name(*r)),
            Root::Ret { site, reg } => write!(f, "{} after {site:#010x}", reg_name(*reg)),
            Root::Alloc(s) => write!(f, "alloc {s:#010x}"),
            Root::Tls(o) => write!(f, "[fs:{o:#x}]"),
        }
    }
}

pub const REG_NAMES: [&str; 8] = ["eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi"];

pub fn reg_name(r: Gpr) -> &'static str {
    REG_NAMES[r.index()]
}

/// The region an offset is measured in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Base {
    /// The offset is the address (or the integer).
    Abs,
    /// This constant plus an index the analysis cannot bound; the offset
    /// is that index.
    Near(u32),
    /// ESP at the function's entry.
    Frame,
    /// The fs segment's base (an `Addr` in segment fs).
    Fs,
    /// A root's value.
    Root(Root),
    /// The word loaded from a root's value plus this constant.
    Field(Root, i32),
    /// Loaded through two or more pointers from a root, or through one at
    /// an offset the analysis cannot name.
    Deep(Root),
}

impl Base {
    /// The root a symbolic base hangs from.
    pub fn root(&self) -> Option<Root> {
        match self {
            Base::Root(r) | Base::Field(r, _) | Base::Deep(r) => Some(*r),
            _ => None,
        }
    }
}

impl std::fmt::Display for Base {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Base::Abs => write!(f, "abs"),
            Base::Near(c) => write!(f, "{c:#010x}+i"),
            Base::Frame => write!(f, "frame"),
            Base::Fs => write!(f, "fs"),
            Base::Root(r) => write!(f, "{r}"),
            Base::Field(r, k) => write!(f, "[{r}+{k:#x}]"),
            Base::Deep(r) => write!(f, "deep {r}"),
        }
    }
}

/// `base+si` pairs joined with ` | `, or `top(reason)`.
impl std::fmt::Display for Val {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.v {
            V::Top(r) => write!(f, "top({})", r.name()),
            V::Set(pairs) => {
                for (i, (b, si)) in pairs.iter().enumerate() {
                    if i > 0 {
                        write!(f, " | ")?;
                    }
                    if *b == Base::Frame && si.lo > -INF && si.hi < i64::from(ALIGNED / 2) {
                        write!(f, "aligned+{}", si.add(&Si::single(-i64::from(ALIGNED))))?;
                    } else {
                        write!(f, "{b}+{si}")?;
                    }
                }
                Ok(())
            }
        }
    }
}

/// Why a value or a site is not a finite set of known locations. One enum
/// serves both: a value that is unknown carries one, and a site whose
/// address is symbolic or unbounded gets one from [`crate::report`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Reason {
    // Unknown values.
    /// ESP's offset from entry is not one number here.
    EspNotStatic,
    /// A callee with no summary (missing, or recursive and unsettled)
    /// wrote the register.
    CalleeClobbered,
    /// An indirect callee the analysis could not resolve wrote it.
    IndirectCallee,
    /// Loaded through an address that was itself unknown.
    LoadedFromUnknown,
    /// Computed by an operation the domain does not follow (a product of
    /// two unknowns, a mask of a pointer, a division).
    Arithmetic,
    /// A register assembled from a partial write.
    PartialRegister,
    /// A frame slot read at a width or offset other than the one written.
    PartialSlot,
    /// An x87, SSE or MMX value: never a pointer.
    FloatOrVector,
    /// EFLAGS as a value (`pushfd`, `lahf`).
    Flags,
    /// A frame slot below the entry ESP read before any write.
    Uninitialised,
    /// A frame slot a callee or a store through an escaped pointer may
    /// have written.
    FrameClobbered,
    /// Lost at a loop head after the widening limit.
    Widened,
    /// More than [`MAX_BASES`] bases met.
    TooManyBases,
    /// The result of an intrinsic (`rdtsc`, `stmxcsr`).
    Intrinsic,
    // Sites whose address is known in form but not in extent.
    /// A stack argument or an entry register: P2 binds it per caller.
    SymbolicArgument,
    /// A callee's register return the callee's own summary leaves open:
    /// P2 binds it.
    RegisterReturn,
    /// An allocator's block: P2.
    AllocatorReturn,
    /// A pointer held in a global: P3 (the object's layout) and P5.
    PointerInGlobal,
    /// A pointer held in thread-local storage.
    PointerInTls,
    /// A pointer loaded from an object reached through another pointer:
    /// P3.
    PointerInMemory,
    /// A known region, but the offset is not bounded.
    UnboundedIndex,
    /// A table jump analysis could not bound (`SwitchShape::Unbounded`).
    SwitchUnbounded,
    /// An indirect call or jump whose target set is not finite.
    IndirectTargetUnknown,
}

impl Reason {
    pub const ALL: [Reason; 23] = [
        Reason::EspNotStatic,
        Reason::CalleeClobbered,
        Reason::IndirectCallee,
        Reason::LoadedFromUnknown,
        Reason::Arithmetic,
        Reason::PartialRegister,
        Reason::PartialSlot,
        Reason::FloatOrVector,
        Reason::Flags,
        Reason::Uninitialised,
        Reason::FrameClobbered,
        Reason::Widened,
        Reason::TooManyBases,
        Reason::Intrinsic,
        Reason::SymbolicArgument,
        Reason::RegisterReturn,
        Reason::AllocatorReturn,
        Reason::PointerInGlobal,
        Reason::PointerInTls,
        Reason::PointerInMemory,
        Reason::UnboundedIndex,
        Reason::SwitchUnbounded,
        Reason::IndirectTargetUnknown,
    ];

    /// The stable name the report and `h2 graph`'s `locations` table use.
    pub fn name(self) -> &'static str {
        match self {
            Reason::EspNotStatic => "esp_not_static",
            Reason::CalleeClobbered => "callee_clobbered",
            Reason::IndirectCallee => "indirect_callee",
            Reason::LoadedFromUnknown => "loaded_from_unknown",
            Reason::Arithmetic => "arithmetic",
            Reason::PartialRegister => "partial_register",
            Reason::PartialSlot => "partial_slot",
            Reason::FloatOrVector => "float_or_vector",
            Reason::Flags => "flags",
            Reason::Uninitialised => "uninitialised",
            Reason::FrameClobbered => "frame_clobbered",
            Reason::Widened => "widened",
            Reason::TooManyBases => "too_many_bases",
            Reason::Intrinsic => "intrinsic",
            Reason::SymbolicArgument => "symbolic_argument",
            Reason::RegisterReturn => "register_return",
            Reason::AllocatorReturn => "allocator_return",
            Reason::PointerInGlobal => "pointer_in_global",
            Reason::PointerInTls => "pointer_in_tls",
            Reason::PointerInMemory => "pointer_in_memory",
            Reason::UnboundedIndex => "unbounded_index",
            Reason::SwitchUnbounded => "switch_unbounded",
            Reason::IndirectTargetUnknown => "indirect_target_unknown",
        }
    }

    /// The later lane that removes this reason (an estimate of ownership,
    /// not a promise): `docs/recompiler/locate/locate.md`, "Where the later
    /// lanes plug in".
    pub fn lane(self) -> &'static str {
        match self {
            Reason::SymbolicArgument | Reason::RegisterReturn | Reason::AllocatorReturn => "P2",
            Reason::PointerInGlobal | Reason::PointerInTls | Reason::PointerInMemory | Reason::LoadedFromUnknown => "P3",
            Reason::IndirectCallee | Reason::IndirectTargetUnknown | Reason::SwitchUnbounded => "P4",
            Reason::CalleeClobbered | Reason::EspNotStatic | Reason::FrameClobbered => "P2/P4",
            _ => "P8",
        }
    }
}

/// Entry resources a value was computed from: GPRs in bits 0-7
/// ([`Gpr::index`]), the modelled flags in bits 8-14 ([`ir::Flag::ALL`]
/// order), any stack argument in bit 15. Bits 16 and up are the named
/// assumptions the value relies on ([`DEP_A4`] to [`DEP_A7`]), not
/// resources.
pub type Deps = u32;
pub const DEP_FLAGS: Deps = 0x7f << 8;
pub const DEP_ARGS: Deps = 1 << 15;
/// The entry resources: registers, flags and stack arguments.
pub const DEP_RESOURCES: Deps = 0xffff;
/// Bound from the function's callers: assumption A4 (its direct call sites
/// in the image are its only callers).
pub const DEP_A4: Deps = 1 << 16;
/// Read from a global's value set: assumption A5 (a store the analysis
/// cannot place writes no such global).
pub const DEP_A5: Deps = 1 << 17;
/// ESP after a call whose cleanup the function's own returns pin:
/// assumption A6 (the stack depth is static, and every callee pops its
/// return address and `n >= 0` bytes).
pub const DEP_A6: Deps = 1 << 18;
/// Kept across an unresolved call: assumption A7 (an unresolved call
/// reaches a function whose address is taken, which keeps EBX, ESI, EDI
/// and EBP and reads none of them).
pub const DEP_A7: Deps = 1 << 19;
/// The assumption bits.
pub const DEP_ASSUMED: Deps = DEP_A4 | DEP_A5 | DEP_A6 | DEP_A7;

pub fn dep_reg(r: Gpr) -> Deps {
    1 << r.index()
}

/// The abstract value of a register, a temp or a frame slot.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Val {
    pub v: V,
    pub deps: Deps,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum V {
    Top(Reason),
    /// Sorted by base, one interval per base, at most [`MAX_BASES`].
    Set(Vec<(Base, Si)>),
}

impl Val {
    pub fn top(r: Reason) -> Val {
        Val { v: V::Top(r), deps: 0 }
    }

    pub fn konst(c: u32) -> Val {
        Val { v: V::Set(vec![(Base::Abs, Si::single(i64::from(c)))]), deps: 0 }
    }

    pub fn of(base: Base, si: Si) -> Val {
        Val { v: V::Set(vec![(base, si)]), deps: 0 }
    }

    pub fn ints(si: Si) -> Val {
        Val::of(Base::Abs, si)
    }

    pub fn with_deps(mut self, d: Deps) -> Val {
        self.deps |= d;
        self
    }

    pub fn set(&self) -> Option<&[(Base, Si)]> {
        match &self.v {
            V::Set(s) => Some(s),
            V::Top(_) => None,
        }
    }

    pub fn reason(&self) -> Option<Reason> {
        match self.v {
            V::Top(r) => Some(r),
            V::Set(_) => None,
        }
    }

    /// The one constant this value can be.
    pub fn as_const(&self) -> Option<u32> {
        match self.set()? {
            [(Base::Abs, si)] => si.single_value().map(|v| v as u32),
            _ => None,
        }
    }

    /// The integer interval, when the value is only integers.
    pub fn as_ints(&self) -> Option<Si> {
        match self.set()? {
            [(Base::Abs, si)] => Some(*si),
            _ => None,
        }
    }

    /// The frame offset, when the value is exactly one.
    pub fn frame_offset(&self) -> Option<i32> {
        match self.set()? {
            [(Base::Frame, si)] => si.single_value().map(|v| v as i32),
            _ => None,
        }
    }

    pub fn has_frame(&self) -> bool {
        self.set().is_some_and(|s| s.iter().any(|(b, _)| *b == Base::Frame))
    }

    /// Every pair is a region whose name does not depend on the function
    /// it was computed in: an integer, a global or thread-local base, or
    /// (when `frame` is set) the frame. Such a value can cross into a
    /// callee as a binding.
    pub fn context_free(&self, frame: bool) -> bool {
        let free = |r: &Root| matches!(r, Root::Global(_) | Root::Tls(_));
        self.set().is_some_and(|s| {
            s.iter().all(|(b, _)| match b {
                Base::Abs | Base::Near(_) | Base::Fs => true,
                Base::Frame => frame,
                Base::Root(r) | Base::Field(r, _) | Base::Deep(r) => free(r),
            })
        })
    }

    /// Every location `self` names is one `o` names too (both sets).
    pub fn within(&self, o: &Val) -> bool {
        let (Some(a), Some(b)) = (self.set(), o.set()) else {
            return false;
        };
        a.iter().all(|(base, si)| b.iter().any(|(ob, os)| ob == base && os.covers(si)))
    }

    /// Exactly `root + 0`.
    pub fn is_root(&self, r: Root) -> bool {
        matches!(self.set(), Some([(Base::Root(q), si)]) if *q == r && si.single_value() == Some(0))
    }

    fn from_pairs(mut pairs: Vec<(Base, Si)>, deps: Deps) -> Val {
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        let mut out: Vec<(Base, Si)> = Vec::with_capacity(pairs.len());
        for (b, s) in pairs {
            match out.last_mut() {
                Some((lb, ls)) if *lb == b => *ls = ls.join(&s),
                _ => out.push((b, s)),
            }
        }
        if out.len() > MAX_BASES {
            return Val { v: V::Top(Reason::TooManyBases), deps };
        }
        Val { v: V::Set(out), deps }
    }

    pub fn join(&self, o: &Val) -> Val {
        let deps = self.deps | o.deps;
        match (&self.v, &o.v) {
            (V::Top(a), V::Top(b)) => Val { v: V::Top((*a).min(*b)), deps },
            (V::Top(a), _) | (_, V::Top(a)) => Val { v: V::Top(*a), deps },
            (V::Set(a), V::Set(b)) => {
                if a == b {
                    return Val { v: self.v.clone(), deps };
                }
                Val::from_pairs(a.iter().chain(b).copied().collect(), deps)
            }
        }
    }

    /// `self` (the old value at a loop head) widened by `new`.
    pub fn widen(&self, new: &Val) -> Val {
        let j = self.join(new);
        let (V::Set(old), V::Set(js)) = (&self.v, &j.v) else {
            return j;
        };
        let out = js
            .iter()
            .map(|(b, s)| match old.iter().find(|(ob, _)| ob == b) {
                Some((_, os)) => (*b, Si::widen(os, s)),
                None => (*b, *s),
            })
            .collect();
        Val { v: V::Set(out), deps: j.deps }
    }

    /// Apply `f` to every pair.
    pub fn map(&self, f: impl Fn(Base, Si) -> Option<(Base, Si)>, why: Reason) -> Val {
        match &self.v {
            V::Top(r) => Val { v: V::Top(*r), deps: self.deps },
            V::Set(s) => {
                let mut out = Vec::with_capacity(s.len());
                for &(b, si) in s {
                    match f(b, si) {
                        Some(p) => out.push(p),
                        None => {
                            return Val { v: V::Top(why), deps: self.deps };
                        }
                    }
                }
                Val::from_pairs(out, self.deps)
            }
        }
    }

    /// `self + o`.
    pub fn add(&self, o: &Val) -> Val {
        let deps = self.deps | o.deps;
        match (&self.v, &o.v) {
            (V::Set(a), V::Set(b)) => {
                let mut out = Vec::new();
                for &(ba, sa) in a {
                    for &(bb, sb) in b {
                        let pair = match (ba, bb) {
                            (Base::Abs, Base::Abs) => (Base::Abs, wrap_abs(sa.add(&sb))),
                            (Base::Abs, Base::Near(c)) | (Base::Near(c), Base::Abs) => (Base::Near(c), Si::FULL),
                            (Base::Abs, other) => (other, as_offset(sa).add(&sb)),
                            (other, Base::Abs) => (other, sa.add(&as_offset(sb))),
                            // A pointer plus a pointer: one of them is an
                            // integer, so the address lies in either region.
                            (x, y) => {
                                out.push((y, Si::FULL));
                                (x, Si::FULL)
                            }
                        };
                        out.push(pair);
                    }
                }
                Val::from_pairs(out, deps)
            }
            (V::Top(_), V::Set(s)) | (V::Set(s), V::Top(_)) => {
                // A known base plus an unknown integer keeps the base.
                let out = s.iter().map(|&(b, si)| (index_base(b, si), Si::FULL)).collect();
                let v = Val::from_pairs(out, deps);
                if s.iter().all(|(b, si)| *b == Base::Abs && !si.is_single_global()) {
                    // Integer plus unknown: unknown, with the unknown's reason.
                    let r = self.reason().or(o.reason()).unwrap_or(Reason::Arithmetic);
                    return Val { v: V::Top(r), deps };
                }
                v
            }
            (V::Top(a), V::Top(b)) => Val { v: V::Top((*a).min(*b)), deps },
        }
    }

    /// `self - o`.
    pub fn sub(&self, o: &Val) -> Val {
        let deps = self.deps | o.deps;
        match (&self.v, &o.v) {
            (V::Set(a), V::Set(b)) => {
                let mut out = Vec::new();
                for &(ba, sa) in a {
                    for &(bb, sb) in b {
                        if bb == Base::Abs {
                            let s = if ba == Base::Abs { sa.add(&sb.neg()) } else { sa.add(&as_offset(sb).neg()) };
                            out.push(if ba == Base::Abs { (Base::Abs, wrap_abs(s)) } else { (ba, s) });
                        } else if ba == bb {
                            out.push((Base::Abs, sa.add(&sb.neg())));
                        } else if ba == Base::Abs {
                            return Val { v: V::Top(Reason::Arithmetic), deps };
                        } else {
                            out.push((ba, Si::FULL));
                        }
                    }
                }
                Val::from_pairs(out, deps)
            }
            (V::Set(s), V::Top(r)) => {
                if s.iter().all(|(b, _)| *b == Base::Abs) {
                    return Val { v: V::Top(*r), deps };
                }
                Val::from_pairs(s.iter().map(|&(b, si)| (index_base(b, si), Si::FULL)).collect(), deps)
            }
            (V::Top(r), _) => Val { v: V::Top(*r), deps },
        }
    }

    /// Integers only: `f` on the interval.
    pub fn int_op(&self, f: impl Fn(Si) -> Option<Si>) -> Val {
        match self.as_ints().and_then(f) {
            Some(s) => Val { v: V::Set(vec![(Base::Abs, s)]), deps: self.deps },
            None => Val { v: V::Top(self.reason().unwrap_or(Reason::Arithmetic)), deps: self.deps },
        }
    }
}

/// A constant region plus an unbounded index: the region keeps its anchor.
fn index_base(b: Base, si: Si) -> Base {
    match b {
        Base::Abs => Base::Near(si.lo.clamp(0, i64::from(u32::MAX)) as u32),
        b => b,
    }
}

/// A constant added to a pointer is a signed 32-bit displacement.
fn as_offset(s: Si) -> Si {
    match s.single_value() {
        Some(v) if (1i64 << 31..1i64 << 32).contains(&v) => Si::single(v - (1i64 << 32)),
        _ => s,
    }
}

/// Absolute values wrap at 2^32: a single value folds back into range.
fn wrap_abs(s: Si) -> Si {
    if s.is_single() && s.lo > -INF && s.lo < INF {
        return Si::single(s.lo.rem_euclid(1i64 << 32));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervals_add_scale_and_widen() {
        let i = Si::range(0, 9, 1);
        assert_eq!(i.scale(4), Si::range(0, 36, 4));
        assert_eq!(i.scale(4).add(&Si::single(0x50_0000)), Si::range(0x50_0000, 0x50_0024, 4));
        assert_eq!(Si::single(4).join(&Si::single(12)), Si::range(4, 12, 8));
        let w = Si::widen(&Si::single(0), &Si::range(0, 4, 4));
        assert_eq!((w.lo, w.hi, w.stride), (0, INF, 4));
        assert_eq!(Si::range(0, INF, 1).meet(i64::MIN, 9), Some(Si::range(0, 9, 1)));
        assert_eq!(Si::range(0, 16, 8).meet(1, 16), Some(Si::single(8)).map(|_| Si::range(8, 16, 8)));
        assert_eq!(Si::single(5).meet(6, 9), None);
    }

    #[test]
    fn values_keep_bases_and_deps() {
        let p = Val::of(Base::Root(Root::Entry(Gpr::Ecx)), Si::single(0)).with_deps(dep_reg(Gpr::Ecx));
        let q = p.add(&Val::konst(0x10));
        assert_eq!(q.set(), Some(&[(Base::Root(Root::Entry(Gpr::Ecx)), Si::single(0x10))][..]));
        assert_eq!(q.deps, dep_reg(Gpr::Ecx));
        // A global plus an unknown index stays anchored at the global.
        let a = Val::konst(0x50_0000).add(&Val::top(Reason::LoadedFromUnknown));
        assert_eq!(a.set(), Some(&[(Base::Near(0x50_0000), Si::FULL)][..]));
        // Pointer difference is an integer.
        assert_eq!(q.sub(&p).as_const(), Some(0x10));
        assert_eq!(Val::konst(0).sub(&Val::konst(4)).as_const(), Some(0xffff_fffc));
        // A displacement above 2^31 is negative.
        let f = Val::of(Base::Frame, Si::single(0)).add(&Val::konst(0xffff_fff8));
        assert_eq!(f.frame_offset(), Some(-8));
        assert_eq!(Val::of(Base::Frame, Si::single(0)).sub(&Val::konst(0xffff_fff8)).frame_offset(), Some(8));
    }
}
