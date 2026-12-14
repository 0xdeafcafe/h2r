//! Campaign checkpoint state at a tick boundary. No observation hooks or
//! synthetic saves: the slot flags belong to the game's storage worker.

use agent_proto::campaign::{
    CHECKPOINT, CheckpointParams, CheckpointReply, REVERT, RevertParams, RevertReply,
};
use agent_proto::{Boundary, RpcError, code};
use engine::cinematic_skip::{REVERT_NOW, REVERTED_TICK, SAVING, TIME};
use engine::game_seam::save;
use guest_layout::{GuestMemory, MemFault};
use sim_bridge::sim_ext::CHECKPOINT_SLOT;

use super::unavailable;
use crate::{Access, Agent};

// The writer clears a slot on a short write. See the full-volume test
// and the two successful commits in platform/xapi/tests/checkpoints.rs.
const SLOT_VALID: u32 = 0x0050_20f2;
// The refusal path restarts the mission (game-core/src/coop_probe.rs).
const REVERT_REFUSED: u32 = 0x0054_7f6e;

pub(super) fn install(agent: &Agent) {
    agent.add_game_method(CHECKPOINT, Access::Read, |params, ctx| {
        if !params.is_null() {
            serde_json::from_value::<CheckpointParams>(params)
                .map_err(|e| RpcError::new(code::INVALID_PARAMS, format!("{CHECKPOINT}: {e}")))?;
        }
        if ctx.at.boundary != Boundary::Tick || ctx.at.mode.as_deref() != Some("campaign") {
            return Err(unavailable("checkpoint state requires a campaign tick"));
        }
        let reply = ctx.read_guest(read)??;
        Ok(serde_json::to_value(reply).expect("campaign.checkpoint serialises"))
    });
}

pub(crate) fn install_revert(agent: &Agent, sim: crate::sim::SimHandle) {
    agent.add_game_method(REVERT, Access::Act, move |params, ctx| {
        let p: RevertParams = serde_json::from_value(params)
            .map_err(|e| RpcError::new(code::INVALID_PARAMS, format!("{REVERT}: {e}")))?;
        if ctx.at.boundary != Boundary::Tick
            || ctx.at.mode.as_deref() != Some("campaign")
            || ctx.at.phase != agent_proto::Phase::Gameplay
            || ctx.at.paused
            || ctx.at.activation != p.activation
        {
            return Err(unavailable("expected the same running campaign activation"));
        }
        sim.writable_session(ctx)?;
        let reply = ctx.with_guest(|m| request(m, &p))?;
        Ok(serde_json::to_value(reply).expect("campaign.revert serialises"))
    });
}

fn request(m: &mut dyn GuestMemory, p: &RevertParams) -> Result<RevertReply, RpcError> {
    let state = read(m)?;
    if state.saving || state.save_level != 0 || state.revert_requested || state.revert_refused {
        return Err(unavailable("checkpoint busy or previous revert refused"));
    }
    if state.slot != Some(p.slot)
        || !state.valid[usize::from(p.slot)]
        || state.last_save_tick != Some(p.last_save_tick)
    {
        return Err(unavailable("no matching completed checkpoint"));
    }
    save::request_revert(m).map_err(|e| {
        unavailable(format!("cannot queue checkpoint revert at {:#010x}", e.addr))
    })?;
    Ok(RevertReply { requested_at: state.tick, slot: p.slot })
}

fn fault(e: MemFault) -> RpcError {
    unavailable(format!("unreadable checkpoint state at {:#010x}", e.addr))
}

fn read(m: &dyn GuestMemory) -> Result<CheckpointReply, RpcError> {
    let time = m.u32(TIME).map_err(fault)?;
    let tick = time
        .checked_add(8)
        .filter(|_| time != 0)
        .ok_or_else(|| unavailable("no campaign time globals"))?;
    let slot = match m.u16(CHECKPOINT_SLOT).map_err(fault)? {
        u16::MAX => None,
        index @ 0..=1 => Some(index),
        index => return Err(unavailable(format!("invalid checkpoint slot {index}"))),
    };
    let policy = save::read(m, &Default::default()).map_err(fault)?;
    Ok(CheckpointReply {
        tick: m.i32(tick).map_err(fault)?,
        save_level: policy.kind,
        save_tick: policy.since,
        check_wait: policy.wait,
        safe_checks: policy.safe,
        blocker: (policy.blocker != u32::MAX).then_some(policy.blocker),
        last_save_tick: (policy.last_save != u32::MAX).then_some(policy.last_save),
        saving: m.u8(SAVING).map_err(fault)? != 0,
        slot,
        valid: [
            m.u8(SLOT_VALID).map_err(fault)? != 0,
            m.u8(SLOT_VALID + 1).map_err(fault)? != 0,
        ],
        reverted_tick: m.i32(REVERTED_TICK).map_err(fault)?,
        revert_requested: m.u8(REVERT_NOW).map_err(fault)? != 0,
        revert_refused: m.u8(REVERT_REFUSED).map_err(fault)? != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    fn game() -> FakeGuest {
        let mut m = FakeGuest::new();
        m.put_u32(TIME, 0x1000)
            .put_u32(0x1008, 140)
            .put_u32(save::KIND, 1)
            .put_u32(save::SINCE, 110)
            .put_u32(save::WAIT, 5)
            .put_u16(save::SAFE, 0)
            .put_u32(save::BLOCKER, 0xe001_0002)
            .put_u32(save::LAST_SAVE, 0x3000)
            .put_u32(0x3000, u32::MAX)
            .put_u8(SAVING, 0)
            .put_u16(CHECKPOINT_SLOT, u16::MAX)
            .put_u16(SLOT_VALID, 0)
            .put_u32(REVERTED_TICK, u32::MAX)
            .put_u8(REVERT_NOW, 0)
            .put_u8(REVERT_REFUSED, 0);
        m
    }

    #[test]
    fn a_request_selection_and_completion_are_distinct() {
        let mut m = game();
        let requested = read(&m).unwrap();
        assert_eq!(requested.slot, None);
        assert_eq!((requested.check_wait, requested.safe_checks), (5, 0));
        assert_eq!(requested.blocker, Some(0xe001_0002));
        assert_eq!(requested.last_save_tick, None);
        m.put_u32(save::BLOCKER, u32::MAX).put_u32(0x3000, 138);
        let stamped = read(&m).unwrap();
        assert_eq!(stamped.blocker, None);
        assert_eq!(stamped.last_save_tick, Some(138));
        assert_eq!(stamped.valid, [false, false]);
        assert_eq!(
            (requested.tick, requested.save_level, requested.save_tick),
            (140, 1, 110)
        );
        assert_eq!(requested.reverted_tick, -1);
        m.put_u32(save::KIND, 0)
            .put_u8(SAVING, 1)
            .put_u16(CHECKPOINT_SLOT, 0);
        let pending = read(&m).unwrap();
        assert!(pending.saving);
        assert_eq!(pending.slot, Some(0));
        assert_eq!(pending.valid, [false, false]);
        m.put_u8(SAVING, 0).put_u8(SLOT_VALID, 1);
        let done = read(&m).unwrap();
        assert!(!done.saving);
        assert_eq!(done.valid, [true, false]);
        // A failed write leaves the older slot available.
        m.put_u16(CHECKPOINT_SLOT, 1);
        let failed = read(&m).unwrap();
        assert_eq!(failed.slot, Some(1));
        assert_eq!(failed.valid, [true, false]);
    }

    #[test]
    fn a_revert_request_or_refusal_is_distinct_from_a_restored_tick() {
        let mut m = game();
        m.put_u8(REVERT_NOW, 1);
        assert!(read(&m).unwrap().revert_requested);
        m.put_u8(REVERT_NOW, 0).put_u8(REVERT_REFUSED, 1);
        let refused = read(&m).unwrap();
        assert!(refused.revert_refused);
        assert_eq!(refused.reverted_tick, -1);
        m.put_u8(REVERT_REFUSED, 0)
            .put_u32(0x1008, 112)
            .put_u32(REVERTED_TICK, 111);
        let restored = read(&m).unwrap();
        assert!(!restored.revert_requested && !restored.revert_refused);
        assert_eq!((restored.tick, restored.reverted_tick), (112, 111));
    }

    #[test]
    fn revert_requires_the_observed_completed_slot_and_queues_only_once() {
        let mut m = game();
        let mut p = RevertParams { activation: 0, slot: 1, last_save_tick: 138 };
        m.put_u8(0x0054_7f75, 0).put_u8(0x0054_7f74, 0);
        assert!(request(&mut m, &p).is_err());
        m.put_u32(save::KIND, 0).put_u16(CHECKPOINT_SLOT, 1).put_u32(0x3000, 138);
        assert!(request(&mut m, &p).is_err());
        m.put_u8(SLOT_VALID + 1, 1);
        for flag in [SAVING, REVERT_REFUSED, save::KIND] {
            m.put_u8(flag, 1);
            assert!(request(&mut m, &p).is_err());
            m.put_u8(flag, 0);
        }
        p.slot = u16::MAX;
        assert!(request(&mut m, &p).is_err());
        p.slot = 1;
        p.last_save_tick = 137;
        assert!(request(&mut m, &p).is_err());
        assert!(!read(&m).unwrap().revert_requested);
        p.last_save_tick = 138;
        assert_eq!(request(&mut m, &p).unwrap(), RevertReply { requested_at: 140, slot: 1 });
        for addr in [REVERT_NOW, 0x0054_7f75, 0x0054_7f74] {
            assert_eq!(m.u8(addr).unwrap(), 1);
        }
        assert_eq!(read(&m).unwrap().reverted_tick, -1);
        assert!(request(&mut m, &p).is_err());
    }

    #[test]
    fn an_invalid_slot_or_unreadable_clock_has_no_answer() {
        assert!(read(game().put_u16(CHECKPOINT_SLOT, 2)).is_err());
        for time in [0, 0x2000, u32::MAX] {
            assert!(read(game().put_u32(TIME, time)).is_err());
        }
    }
}
