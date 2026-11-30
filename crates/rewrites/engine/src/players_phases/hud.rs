//! Phase 28, `hud` `0x001917b2`: the HUD's per-tick update, a `World` row
//! over the seats' state with its four guest callees as declared callouts
//! (docs/rewrites/sim-world/sim-world-design.md, slices H0 and S1b).
//!
//! The guest body, whole (`0x1917b2..0x1917ea`, no arguments, `esi` saved).
//! Retail enters it with `ebx` = the tick record; the loop keeps the user in
//! `esi`:
//!
//! | Step | Guest | Calls |
//! |---|---|---|
//! | 1 | the HUD's shared update | [`SHARED`] |
//! | 2 | the message queues' update | [`MESSAGES`] |
//! | 3 | the byte `+0x1385` of the user states `[0x5023f4]` cleared | |
//! | 4 | for each user `0..4`: its HUD state `24d8d3(user)` (`ret 4`, `esi` the user); when the byte `[[0x510c98] + 2]` is not 0, its overlay `24cdd8(eax user)` (`esi` the user) | [`USER_STATE`], [`USER_OVERLAY`] |
//!
//! Each callout states the registers retail holds at the call: `ebx` the
//! record, `esi` the user inside the loop, and the operand. None of the four
//! reads a register beyond its operand (the lifted leaves save `esi` and
//! `ebx`), but a callout passes them as the guest does, so a leaf that
//! starts to read one is not a stale-register bug. The callees read the
//! players and the objects; the state they write is the seats' (`StoreId::Seats`,
//! which the World does not hold yet) and, conservatively, the players' (the
//! callout's seam imports them, as the row's own seam did).
//! `hud_matches_lifted` (`engine/tests/sim_tick_differential.rs`) holds the
//! row to the lifted body, callee by callee, registers included.

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::MemFault;
use sim_world::{Access, StoreId, StoreSet, Tick};

use super::USERS;
use crate::sim_tick::{Callee, Callouts, GUEST_RESERVE, RowFuture, WorldRow};

/// The phase's guest entry (the table's name for the row).
pub const ENTRY: u32 = 0x0019_17b2;
/// The HUD's shared update, called first (no operands).
pub const SHARED: u32 = 0x001a_22b4;
/// The message queues' update (no operands).
pub const MESSAGES: u32 = 0x0013_91ed;
/// A user's HUD state (`ret 4`, the user on the stack).
pub const USER_STATE: u32 = 0x0024_d8d3;
/// A user's overlay (`eax` the user).
pub const USER_OVERLAY: u32 = 0x0024_cdd8;
/// Every function the phase calls as a guest call.
pub const GUEST_CALLS: &[u32] = &[SHARED, MESSAGES, USER_STATE, USER_OVERLAY];

/// The user states' pointer; `+0x1385` is a byte the phase clears.
pub const STATES: u32 = 0x0050_23f4;
pub const CLEARED: u32 = 0x1385;
/// The pointer to the record whose byte `+2` enables the overlays.
pub const OVERLAY_GATE: u32 = 0x0051_0c98;
pub const OVERLAY_GATE_BYTE: u32 = 2;

/// The frame the guest keeps under its return address: the saved `esi`.
const FRAME: u32 = 4;

/// What the callees read: the players and the objects the HUD state is
/// computed from.
const READS: StoreSet = StoreSet::of(&[StoreId::Objects, StoreId::Players]);
/// What they write: the seats' state, and the players (imported after each
/// call).
const WRITES: StoreSet = StoreSet::of(&[StoreId::Players, StoreId::Seats]);

const fn callee(entry: u32, name: &'static str) -> Callee {
    Callee { entry, name, reads: READS, writes: WRITES }
}

/// [`SHARED`] as a callee.
pub const SHARED_CALL: Callee = callee(SHARED, "hud_shared");
/// [`MESSAGES`] as a callee.
pub const MESSAGES_CALL: Callee = callee(MESSAGES, "hud_messages");
/// [`USER_STATE`] as a callee.
pub const USER_STATE_CALL: Callee = callee(USER_STATE, "hud_user_state");
/// [`USER_OVERLAY`] as a callee.
pub const USER_OVERLAY_CALL: Callee = callee(USER_OVERLAY, "hud_user_overlay");

/// The row: its four callees in call order.
pub const ROW: WorldRow =
    WorldRow { body: hud_body, callees: &[SHARED_CALL, MESSAGES_CALL, USER_STATE_CALL, USER_OVERLAY_CALL] };

/// The row alone on `cx`, over the tests' lender and no seam: the entry the
/// differential test runs against the lifted body.
pub async fn run_alone(cx: &Cx) -> Result<(), EntryError> {
    crate::sim_tick::run_row_alone(cx, ENTRY, &Tick::new(0, 30)).await
}

fn hud_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        let below = crate::sim_tick::below(FRAME);
        let record = c.record();
        // The registers retail holds at each call: `ebx` the record.
        let call = |callee: &Callee| c.guest_call(callee).reserve(below).ebx(record);
        c.call(a, &SHARED_CALL, call(&SHARED_CALL)).await?;
        c.call(a, &MESSAGES_CALL, call(&MESSAGES_CALL)).await?;
        // The user states are guest memory no store holds (the seats').
        c.frame(|m| -> Result<(), MemFault> {
            let states = m.u32(STATES)?;
            m.set_u8(states.wrapping_add(CLEARED), 0)
        })?;
        for user in 0..USERS {
            c.call(a, &USER_STATE_CALL, call(&USER_STATE_CALL).esi(user).args([user])).await?;
            // The gate is read after each user's state, which may write it.
            let gate = c.read(|m| -> Result<u8, MemFault> { m.u8(m.u32(OVERLAY_GATE)?.wrapping_add(OVERLAY_GATE_BYTE)) })?;
            if gate != 0 {
                c.call(a, &USER_OVERLAY_CALL, call(&USER_OVERLAY_CALL).esi(user).eax(user)).await?;
            }
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim_tick::RECORD_SIZE;
    use guest_layout::entry::{self, EntryFuture, Regs, Ret};
    use guest_layout::testing::FakeGuest;
    use guest_layout::memory::GuestMemory as _;

    const STACK: u32 = 0x0030_0000;
    const STATES_AT: u32 = 0x0063_0000;
    const GATE_AT: u32 = 0x0063_2000;

    /// The row alone over a guest whose overlay gate byte is `gate`.
    fn run(gate: u8) -> entry::testing::Run {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x8000, 0x10000).map(STATES & !0xfff, 0x1000).map(OVERLAY_GATE & !0xfff, 0x1000);
        g.map(STATES_AT, 0x2000).map(GATE_AT, 0x1000);
        g.put_u32(STATES, STATES_AT).put_u32(OVERLAY_GATE, GATE_AT);
        g.put_u8(GATE_AT + OVERLAY_GATE_BYTE, gate).put_u8(STATES_AT + CLEARED, 0xff);
        let f = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                run_alone(&cx).await?;
                Ok(Ret::new(0, 0))
            })
        };
        let run = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |_, _| Regs::default());
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        run
    }

    /// Every callee is declared, and inside the row's own sets.
    #[test]
    fn the_row_declares_its_four_callees() {
        let row = crate::sim_tick::SYSTEMS.iter().find(|r| r.entry == ENTRY).unwrap();
        assert!(matches!(row.run, crate::sim_tick::Run::World(_)));
        assert_eq!(row.callees().iter().map(|c| c.entry).collect::<Vec<_>>(), GUEST_CALLS);
        for c in row.callees() {
            for store in c.reads.union(c.writes).iter() {
                assert!(row.reads.union(row.writes).contains(store), "{} touches {}", c.name, store.name());
            }
        }
    }

    /// Gate off: the two updates and each user's state, with the registers
    /// retail holds (`ebx` the record, `esi` and the stack word the user);
    /// the byte the phase clears is clear.
    #[test]
    fn the_gate_off_calls_the_updates_and_each_users_state() {
        let r = run(0);
        let targets: Vec<u32> = r.calls.iter().map(|c| c.target).collect();
        assert_eq!(targets, [SHARED, MESSAGES, USER_STATE, USER_STATE, USER_STATE, USER_STATE]);
        let record = STACK - RECORD_SIZE;
        for c in &r.calls {
            assert_eq!(c.ebx, Some(record), "{:#x}", c.target);
        }
        for (user, c) in r.calls[2..].iter().enumerate() {
            assert_eq!((c.esi, c.args.clone()), (Some(user as u32), vec![user as u32]));
        }
        assert_eq!(r.guest.u8(STATES_AT + CLEARED), Ok(0));
    }

    /// Gate on: each user's overlay follows its state, `eax` and `esi` the user.
    #[test]
    fn the_gate_on_adds_each_users_overlay() {
        let r = run(0x80);
        let targets: Vec<u32> = r.calls.iter().map(|c| c.target).collect();
        let mut want = vec![SHARED, MESSAGES];
        for _ in 0..4 {
            want.extend([USER_STATE, USER_OVERLAY]);
        }
        assert_eq!(targets, want);
        for (user, pair) in r.calls[2..].chunks(2).enumerate() {
            let overlay = &pair[1];
            assert_eq!((overlay.eax, overlay.esi, overlay.ebx), (Some(user as u32), Some(user as u32), Some(STACK - RECORD_SIZE)));
        }
    }
}
