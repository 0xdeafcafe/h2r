//! The action builder's body in Rust, in the phantom executor only
//! (docs/live/sim-bench/sim-phantom-build.md, "The builder body in Rust"), always
//! on.
//!
//! Every seat of `engine::sim_seats::phantom_body` goes into the
//! executor's dispatch at its entry and its return sites. A seat runs a
//! segment; a call it ends with is made in place (`ExecCtx::call_inline`)
//! and the seat carries on at the call's site, so a build hands the
//! runner no call while every callee returns plainly. A callee that is a
//! seat too (the control update under the builder, the target search
//! under it) enters its own Rust through the entry table. A seat that
//! declines runs the original from the same point: at its entry, or at
//! the site's generated resume. Nothing in the live game's dispatch
//! changes, so the `aim-assist` feature's hooks at `0x185be0` and
//! `0x1a50a0`, which `prefer_generated` already turns off here, stay off.
use engine::sim_seats::{self, Seat, kernels::{self, Kernel}};
use runtime::{CpuAbi, Dispatch, ExecCtx, Fallback, GuestFault, Inline, TransferAbi, abi};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// Seat segments that declined and ran the original.
pub static DECLINED: AtomicU64 = AtomicU64::new(0);
/// Calls made in place that came back to their site.
pub static RETURNED: AtomicU64 = AtomicU64::new(0);
/// Calls left to the runner, by `Fallback::index`.
pub static HANDED: [AtomicU64; Fallback::ALL.len()] =
    [const { AtomicU64::new(0) }; Fallback::ALL.len()];

/// The (seat, point) declines already said.
static SAID: Mutex<BTreeSet<(&'static str, u32)>> = Mutex::new(BTreeSet::new());

/// Open gaps past which no more are kept: a build that ended in a fault
/// leaves its gaps unresumed, and they record nothing.
const LEFT_MAX: usize = 64;

thread_local! {
    /// `H2_SIM_NEST=1`: the calls left to the runner on this thread whose
    /// seat has not resumed yet, by the site it resumes at.
    static LEFT: RefCell<Vec<(u32, timeline::nest::Gap)>> = const { RefCell::new(Vec::new()) };
}

/// A call to `target` left to the runner, which resumes the seat at
/// `site`: a `handed` gap from now to that resume ([`resumed`]).
fn left(site: u32, target: u32) {
    let Some(gap) = timeline::nest::gap(timeline::nest::Kind::Handed, target) else { return };
    LEFT.with_borrow_mut(|l| {
        if l.len() >= LEFT_MAX {
            l.clear();
        }
        l.push((site, gap));
    });
}

/// The seat resumed at `site`: close the latest gap left there. A gap a
/// seat under another left closes under a frame it did not open under and
/// records nothing; the outer seat's gap holds that time.
fn resumed(site: u32) {
    if !timeline::nest::on() {
        return;
    }
    let found = LEFT.with_borrow_mut(|l| {
        let i = l.iter().rposition(|(s, _)| *s == site)?;
        Some(l.remove(i))
    });
    if let Some((_, gap)) = found {
        gap.close();
    }
}

/// Install every phantom seat in `d`, after `prefer_generated`, and the
/// kernels under them that are on ([`install_visit`]).
pub fn install(d: &mut Dispatch) {
    for seat in sim_seats::phantom_body() {
        let run = move |cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32| drive(seat, cpu, ctx, pc);
        let _ = d.register_override(seat.point.base, format!("phantom body: {}", seat.name), run);
        d.implement_resumes(seat.point.base, seat.sites, run);
    }
    install_visit(d);
}

/// The dispatch name of the typed spatial visit.
pub const VISIT_NAME: &str = "phantom: typed spatial visit";

/// Spatial visits the typed kernel declined, which ran the guest's.
pub static VISIT_DECLINED: AtomicU64 = AtomicU64::new(0);

/// `impl.sim.phantom-visit`: the object spatial visit `0xbb050`, which the
/// interaction search calls for the objects in reach, answered whole by
/// the typed visit (`sim_seats::kernels::spatial_visit`), so the call
/// returns in place. A visit the kernel declines runs the generated one
/// from its entry. Only the main arm installs it: the check mode's
/// reference arm keeps the guest's.
fn install_visit(d: &mut Dispatch) {
    let kernel = Kernel::SpatialVisit;
    if !kernels::on(kernel) {
        return;
    }
    let visit = kernel.target();
    let _ = d.register_override(visit, VISIT_NAME, move |cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32| {
        if pc == visit {
            let answered = {
                let _kernel = timeline::nest::enter(timeline::nest::Kind::Rust, visit);
                let mut mem = ctx.memory();
                kernels::spatial_visit(cpu, &mut mem)?
            };
            if let Some(transfer) = answered {
                return Ok(transfer);
            }
        }
        VISIT_DECLINED.fetch_add(1, Ordering::Relaxed);
        original(cpu, ctx, pc, false)
    });
}

/// Run `seat` from `pc` (its entry, or one of its sites) until a transfer
/// leaves for the runner.
fn drive(seat: &'static Seat, cpu: &mut CpuAbi, ctx: &mut ExecCtx, mut pc: u32) -> Result<TransferAbi, GuestFault> {
    if pc != seat.point.base {
        resumed(pc);
    }
    loop {
        let site = pc != seat.point.base;
        if site && seat.sites.binary_search(&pc).is_err() {
            return original(cpu, ctx, pc, true);
        }
        // `H2_SIM_NEST=1`: the segment is a Rust frame at the seat's entry,
        // so the seat's own time leaves the frame of the guest call above.
        let segment = timeline::nest::enter(timeline::nest::Kind::Rust, seat.point.base);
        let step = {
            let mut mem = ctx.memory();
            (seat.run)(cpu, &mut mem, pc)
        };
        drop(segment);
        let Some(transfer) = step? else {
            declined(seat, pc);
            let _guest = timeline::nest::enter(timeline::nest::Kind::Guest, pc);
            return original(cpu, ctx, pc, site);
        };
        let at = transfer.resume_pc;
        if transfer.kind != abi::CALL || seat.sites.binary_search(&at).is_err() {
            return Ok(transfer);
        }
        // A callee made in place is a guest frame at its target; a callee
        // that is a seat opens its own Rust frames below it.
        let target = transfer.target_pc;
        let callee = timeline::nest::enter(timeline::nest::Kind::Guest, target);
        let inline = ctx.call_inline(cpu, target, at);
        drop(callee);
        match inline {
            Inline::Returned => {
                RETURNED.fetch_add(1, Ordering::Relaxed);
                pc = at;
            }
            Inline::Leave { transfer, why } => {
                HANDED[why.index()].fetch_add(1, Ordering::Relaxed);
                left(at, target);
                return Ok(transfer);
            }
        }
    }
}

/// A decline, counted and said once a seat and point.
fn declined(seat: &'static Seat, pc: u32) {
    DECLINED.fetch_add(1, Ordering::Relaxed);
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.insert((seat.name, pc)) {
        logging::info!(
            target: "phantoms", "the action body {} declined at {pc:#x}; that call runs the guest from there",
            seat.name
        );
    }
}

/// The original at `pc`: its entry, or the generated resume at a site.
fn original(cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32, site: bool) -> Result<TransferAbi, GuestFault> {
    let found = if site {
        ctx.runtime().resolve_original_resume(pc)
    } else {
        ctx.runtime().resolve_original(pc).map(|h| (h, pc))
    };
    let (handler, selector) = found.ok_or(GuestFault {
        addr: pc,
        len: 1,
        access: runtime::guest::Access::Execute,
        reason: runtime::guest::FaultReason::Unmapped,
    })?;
    Ok(handler.invoke(cpu, ctx, selector))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phantom_body_holds_the_builder_its_search_and_the_seats_under_it() {
        let points: BTreeSet<u32> = sim_seats::phantom_body().map(|s| s.point.base).collect();
        for at in [0x186ab0, 0x151110, 0x185be0, 0x185b30, 0x1a4900, 0x1a5370, 0x1a66f0] {
            assert!(points.contains(&at), "{at:#x}");
        }
        // The interaction search's spatial visit is the typed kernel, whole
        // (`impl.sim.phantom-visit`, on by default).
        let mut d = Dispatch::default();
        install(&mut d);
        assert_eq!(d.override_name(Kernel::SpatialVisit.target()), Some(VISIT_NAME));
        assert_eq!(Kernel::SpatialVisit.target(), 0x000b_b050);
        // The aim-assist cone keeps per-player host state: never a phantom seat.
        assert!(!points.contains(&0x1a50a0));
        for seat in sim_seats::phantom_body() {
            assert!(seat.sites.windows(2).all(|w| w[0] < w[1]), "{}: sites unsorted", seat.name);
        }
    }

    #[test]
    fn the_report_names_the_hand_off_reasons_in_the_runtime_order() {
        let names: Vec<&str> = Fallback::ALL.iter().map(|f| f.name()).collect();
        assert_eq!(names, sim_bench::metrics::PHANTOM_HANDOFF_REASONS);
    }

    #[test]
    fn a_call_left_to_the_runner_is_a_handed_gap_until_its_seat_resumes() {
        use timeline::nest::{self, Kind};
        nest::set_on(true);
        let base = nest::totals();
        let row = nest::row("test phantom gap").expect("a row");
        let call = nest::enter(Kind::Guest, 0x186ab0);
        left(0x186c00, 0x1a54a0);
        resumed(0x186c00);
        // A resume with no gap left at its site closes nothing.
        resumed(0x186c04);
        drop(call);
        drop(row);
        let d = nest::totals().since(&base);
        assert_eq!(d.targets[&("test phantom gap", Kind::Handed, 0x1a54a0)].calls, 1);
        assert!(d.targets.contains_key(&("test phantom gap", Kind::Guest, 0x186ab0)));
        assert!(LEFT.with_borrow(|l| l.is_empty()));
    }
}
