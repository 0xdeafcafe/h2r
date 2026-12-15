//! The register-level dispatcher the remaining hand-written bodies run on,
//! and the shared helpers of the simulation ports (design:
//! docs/engine/sim-objects/sim-rewrite-objects.md; contracts:
//! docs/engine/sim-objects/object-update.md).
//!
//! A [`Body`] is a ported function as retail-site arms over the retail
//! stack frame. At every guest call it makes, `esp`, the frame slots it
//! reads later and all eight integer registers hold what retail holds, so
//! no Rust state survives the call and the lifted original can finish a
//! frame a body started, or the reverse. A [`Table`] indexes a set of
//! bodies by entry and return site; [`drive`] runs one and every body it
//! reaches. The object update owns no bodies: every object function is a
//! typed entry over the `sim_objects` kernels (`sim_bridge::typed_entries`).
//! The tables that remain are the cache flush's
//! (`crate::native_cache_flush`, the render bridge's) and the particle
//! update's (`crate::sim_effects`).
//!
//! A body whose point other features hook as well (a `before` or `after`,
//! an observer) is [`Table::guard`]ed: calls into it go through the
//! runtime, so its hooks run around it as around the original.
//!
//! Besides the dispatcher: [`alu`] and [`sse`], the integer and SSE
//! instruction helpers; [`frame`], the stack slots; [`damage`], the tick's
//! combat event recorders; [`functions`], the tag-function curve
//! evaluator's arm and the map's object-function library.

pub mod damage;
pub mod frame;
pub mod functions;
pub(crate) mod alu;
pub(crate) mod sse;

use guest_layout::points::Point;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use std::sync::atomic::{AtomicBool, Ordering};

pub type Result<T> = std::result::Result<T, GuestFault>;

/// Where a body goes next. The body has already set every register and
/// stack slot retail has at that transfer, except the push of a call's
/// return address and the pop of a return, which [`drive`] makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// `call target`, returning to `site` (one of the body's
    /// [`Body::sites`]).
    Call { target: u32, site: u32 },
    /// Call with a return address the image resumes. A partially native
    /// function can hand its live retail frame back to the original at
    /// this boundary. Its installer requires the generated selector.
    CallOriginalResume { target: u32, site: u32 },
    /// `ret pop`.
    Ret { pop: u16 },
    /// `jmp target` out of the function (a tail call).
    Tail { target: u32 },
}

/// What a body runs on: the guest registers and guest memory, nothing
/// else. A body keeps no state of its own.
pub struct Cx<'a> {
    pub cpu: &'a mut CpuAbi,
    pub g: &'a mut Guest,
}

/// One ported function.
pub struct Body {
    /// Its entry.
    pub point: &'static Point,
    /// The retail return addresses of its guest calls, where `run` is
    /// entered again after a call.
    pub sites: &'static [u32],
    /// Run from `pc` (the entry or a site) to the next transfer.
    pub run: fn(&mut Cx<'_>, u32) -> Result<Next>,
}

/// Whether an address starts a body or resumes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Entry,
    Site,
}

/// Why a set of bodies cannot form a [`Table`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableError {
    /// Two bodies claim this address (as an entry or a site), or one body
    /// lists it twice.
    Duplicate(u32),
}

/// Immutable entry and return-site index. The small, fixed set of PCs
/// comes from the installed bodies. Compare the full PC on every probe.
struct PcIndex {
    slots: Box<[Option<(u32, Role, u16)>]>,
}

impl PcIndex {
    fn new(rows: Vec<(u32, Role, u16)>) -> Self {
        // At most half full, even for the empty table. Without removals
        // the first empty slot always terminates a miss.
        let len = (rows.len() * 2).next_power_of_two();
        let mut index = Self { slots: vec![None; len].into_boxed_slice() };
        for row in rows {
            let slot = index.probe(row.0);
            index.slots[slot] = Some(row);
        }
        index
    }

    #[inline]
    fn probe(&self, pc: u32) -> usize {
        // Multiplicative hashing uses the high bits even for aligned PCs.
        let hash = pc.wrapping_mul(0x9e37_79b9);
        let mut slot = ((u64::from(hash) * self.slots.len() as u64) >> 32) as usize;
        while let Some((key, _, _)) = self.slots[slot] {
            if key == pc {
                break;
            }
            slot = (slot + 1) & (self.slots.len() - 1);
        }
        slot
    }
}

/// A set of bodies indexed by every entry and return site.
pub struct Table {
    bodies: Vec<&'static Body>,
    index: PcIndex,
    /// Per body: calls into it go through the runtime ([`Table::guard`]).
    guarded: Vec<AtomicBool>,
    /// Per body: its segments read and write no float state
    /// ([`Table::float_free`]).
    no_float: Vec<bool>,
    nearest_x87: bool,
}

impl Table {
    pub fn new(bodies: impl IntoIterator<Item = &'static Body>) -> std::result::Result<Self, TableError> {
        let bodies: Vec<&'static Body> = bodies.into_iter().collect();
        let mut index = Vec::new();
        for (i, body) in bodies.iter().enumerate() {
            let i = u16::try_from(i).expect("fewer than 65536 bodies");
            index.push((body.point.base, Role::Entry, i));
            index.extend(body.sites.iter().map(|&site| (site, Role::Site, i)));
        }
        index.sort_by_key(|e| e.0);
        if let Some(w) = index.windows(2).find(|w| w[0].0 == w[1].0) {
            return Err(TableError::Duplicate(w[0].0));
        }
        let index = PcIndex::new(index);
        let guarded = bodies.iter().map(|_| AtomicBool::new(false)).collect();
        let no_float = vec![false; bodies.len()];
        Ok(Table { bodies, index, guarded, no_float, nearest_x87: false })
    }

    /// The bodies starting at `entries` read and write no MXCSR, x87 or
    /// XMM state, so they run whatever the float environment
    /// ([`Table::supports_at`]). An entry with no body here is ignored.
    pub fn float_free(mut self, entries: &[u32]) -> Self {
        for &entry in entries {
            if let Some((Role::Entry, body)) = self.find(entry) {
                self.no_float[usize::from(body)] = true;
            }
        }
        self
    }

    /// The x87 gain and filter curves require round-to-nearest at every entry,
    /// including a return from a guest callback that changed the control word.
    pub fn require_nearest_x87(mut self) -> Self {
        self.nearest_x87 = true;
        self
    }

    pub fn supports(&self, cpu: &CpuAbi) -> bool {
        supported(cpu) && (!self.nearest_x87 || cpu.x87.control & 0xc00 == 0)
    }

    /// Whether the body that `pc` enters or resumes may run on `cpu`: a
    /// [`Table::float_free`] body always may, any other when
    /// [`Table::supports`] holds.
    pub fn supports_at(&self, pc: u32, cpu: &CpuAbi) -> bool {
        matches!(self.find(pc), Some((_, body)) if self.no_float[usize::from(body)]) || self.supports(cpu)
    }

    /// The position in [`Table::bodies`] of the body `pc` enters or
    /// resumes.
    pub fn index(&self, pc: u32) -> Option<usize> {
        self.find(pc).map(|(_, body)| usize::from(body))
    }

    pub fn bodies(&self) -> &[&'static Body] {
        &self.bodies
    }

    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    /// The body `pc` enters or resumes, and which.
    pub fn at(&self, pc: u32) -> Option<(&'static Body, Role)> {
        let (role, body) = self.find(pc)?;
        Some((self.bodies[usize::from(body)], role))
    }

    #[inline]
    fn find(&self, pc: u32) -> Option<(Role, u16)> {
        let (_, role, body) = self.index.slots[self.index.probe(pc)]?;
        Some((role, body))
    }

    /// Send calls into the body at `entry` through the runtime from now
    /// on: another feature hooks its point too, and a call [`drive`]
    /// fused would skip those hooks. The body still runs, entered by the
    /// point's chain. False when no body starts at `entry`. The installer
    /// guards every such point when the plan is installed; a guard is
    /// never lifted, which costs a dispatch, never a hook.
    pub fn guard(&self, entry: u32) -> bool {
        match self.find(entry) {
            Some((Role::Entry, body)) => {
                self.guarded[usize::from(body)].store(true, Ordering::Relaxed);
                true
            }
            _ => false,
        }
    }

    /// Whether the body at `entry` is [`Table::guard`]ed.
    pub fn guarded(&self, entry: u32) -> bool {
        matches!(self.find(entry), Some((Role::Entry, body)) if self.guarded[usize::from(body)].load(Ordering::Relaxed))
    }

    /// Whether a body starts at `addr`: the installer gives such a point
    /// to this switch and skips the per-function port there.
    pub fn owns(&self, addr: u32) -> bool {
        matches!(self.at(addr), Some((_, Role::Entry)))
    }

    /// Whether `addr` is a return site of a body: the installer registers
    /// the body to resume there.
    pub fn resumes(&self, addr: u32) -> bool {
        matches!(self.at(addr), Some((_, Role::Site)))
    }
}

/// The float environment every body assumes: MXCSR rounds to nearest,
/// masks every exception, and neither flushes to zero nor treats
/// denormals as zero; the x87 masks every exception, has no pending
/// error and does not use the reserved precision. When it does not hold,
/// a table's installer decides what runs; [`drive`] does not fuse into the
/// next body, except a [`Table::float_free`] one, so the call reaches that
/// body's own hook.
pub fn supported(cpu: &CpuAbi) -> bool {
    crate::sim_native::supported(cpu) && cpu.mxcsr & MXCSR_MODES == 0
}

/// MXCSR rounding control (bits 13 and 14), flush to zero (15) and
/// denormals are zero (6).
const MXCSR_MODES: u32 = 0xe040;

/// How many blocks a body's segment loop, or transfers [`drive`]'s loop,
/// may run without leaving to the guest before a test build gives up.
/// Far above any real segment: the longest makes a few hundred.
const PROGRESS_CAP: u32 = 1 << 20;

/// One more block (or fused transfer) at `pc` since the body at `entry`
/// last left. In the unit tests and the differential harness, a loop
/// that never reaches a transfer (a `next` that maps back to itself, a
/// misread jump) fails here with the pc instead of hanging; elsewhere
/// this is nothing.
#[inline(always)]
fn progress(n: &mut u32, entry: u32, pc: u32) {
    if cfg!(any(test, feature = "differential")) {
        *n += 1;
        assert!(*n < PROGRESS_CAP, "body {entry:#x}: no transfer to the guest in {PROGRESS_CAP} steps, at {pc:#x}");
    }
}

fn unowned(pc: u32) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 1,
        access: runtime::guest::Access::Execute,
        reason: runtime::guest::FaultReason::Unmapped,
    }
}

/// Run the body at `pc` (an entry or a site in `table`) and every body it
/// reaches by call, return or tail jump, until a transfer leaves the
/// table: a call to a function with no body (a true callout) or to a
/// guarded one, a return to a caller that is not a body site, or a tail
/// jump to guest code. That
/// transfer is returned for the runtime to take. The guest stack holds
/// every frame, so the runtime can stop at any callout and resume at the
/// site, which the installer registers.
///
/// No yield point is added: the scheduler gets control at true callouts,
/// as it does inside a lifted function.
pub fn drive(cpu: &mut CpuAbi, g: &mut Guest, table: &Table, pc: u32) -> Result<TransferAbi> {
    drive_with(cpu, g, table, pc, Body::segment)
}

impl Body {
    /// One segment, including the guest stack change made by its transfer.
    /// The caller decides whether to fuse into the target or visit the runtime.
    pub fn segment(&self, cpu: &mut CpuAbi, g: &mut Guest, pc: u32) -> Result<TransferAbi> {
        let next = (self.run)(&mut Cx { cpu, g }, pc)?;
        match next {
            Next::Call { target, site } => {
                debug_assert!(
                    self.sites.contains(&site),
                    "{} calls {target:#x} from an unlisted site {site:#x}",
                    self.point.name
                );
                frame::push(cpu, g, site)?;
                Ok(TransferAbi::call(target, site))
            }
            Next::CallOriginalResume { target, site } => {
                frame::push(cpu, g, site)?;
                Ok(TransferAbi::call(target, site))
            }
            Next::Ret { pop } => {
                let target = frame::pop(cpu, g)?;
                cpu.esp = cpu.esp.wrapping_add(u32::from(pop));
                Ok(TransferAbi::ret(target))
            }
            Next::Tail { target } => Ok(TransferAbi::jump(target)),
        }
    }
}

/// As [`drive`], with a caller-supplied runner for each individual segment,
/// including internal calls and resumes. Differential tests can compare one
/// segment before running its callee.
pub fn drive_with(
    cpu: &mut CpuAbi,
    g: &mut Guest,
    table: &Table,
    pc: u32,
    run_segment: impl FnMut(&Body, &mut CpuAbi, &mut Guest, u32) -> Result<TransferAbi>,
) -> Result<TransferAbi> {
    drive_admitting(cpu, g, table, pc, |_, _| true, run_segment)
}

/// As [`drive_with`], fusing a transfer the table would fuse only when
/// `admit(target, transfer)` says so, asked last; otherwise the transfer goes to the
/// runtime. A body's arm admits a segment whose turn is an answer.
pub fn drive_admitting(
    cpu: &mut CpuAbi,
    g: &mut Guest,
    table: &Table,
    mut pc: u32,
    mut admit: impl FnMut(u32, TransferAbi) -> bool,
    mut run_segment: impl FnMut(&Body, &mut CpuAbi, &mut Guest, u32) -> Result<TransferAbi>,
) -> Result<TransferAbi> {
    let (first, mut fused) = (pc, 0);
    let mut body = table.index(pc).ok_or_else(|| unowned(pc))?;
    loop {
        progress(&mut fused, first, pc);
        let transfer = run_segment(table.bodies[body], cpu, g, pc)?;
        // One probe supplies the role, guard, float policy and next body.
        // Guarded entries must still run the complete hook chain.
        let Some((role, next)) = table.find(transfer.target_pc) else {
            return Ok(transfer);
        };
        let next = usize::from(next);
        let fuse = match transfer.kind {
            runtime::abi::CALL | runtime::abi::JUMP => {
                role == Role::Entry && !table.guarded[next].load(Ordering::Relaxed)
            }
            runtime::abi::RETURN => role == Role::Site,
            _ => false,
        };
        if !fuse || !(table.no_float[next] || table.supports(cpu)) || !admit(transfer.target_pc, transfer) {
            return Ok(transfer);
        }
        pc = transfer.target_pc;
        body = next;
    }
}

#[cfg(test)]
mod tests;
