//! Reserve native game-state storage for the campaign squad arrays.

use guest_layout::{entry::{Cx, EntryError, GuestCall, Ret}, memory::MemFault};
use engine::campaign_squad_pool as pool;
use hooks::{BuildError, Builder, Flow, Manifest, SnapshotPolicy, points};

const ALLOCATOR: u32 = 0x0051_0c2c;
const INITIAL_HANDLES: [u32; 5] = [0x557c74, 0x557c78, 0x557c7c, 0x557c80, 0x557c84];

pub struct SquadStorage;

impl hooks::Feature for SquadStorage {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            "campaign-squad-pools",
            "Reserve native campaign squad storage",
        )
        .doc("docs/games/h1-runtime/ai-control.md")
    }

    fn build(&self, b: &mut Builder<'_>) -> Result<(), BuildError> {
        b.raw().before(
            &points::AI_SQUADS_ALLOCATE,
            "reserve AI game-state storage",
            |call| call.answer_async(|cx| Box::pin(allocate(cx))),
        );
        b.raw().before(&points::AI_SQUADS_INITIALIZE, "set squad capacity before activation", |call| {
            let mut guest = call.ctx.runtime().memory();
            pool::prepare(&mut *guest).map_err(|f| runtime::GuestFault {
                addr: f.addr,
                len: f.len as usize,
                access: if f.write {
                    runtime::guest::Access::Write
                } else {
                    runtime::guest::Access::Read
                },
                reason: runtime::guest::FaultReason::Unmapped,
            })?;
            Ok(Flow::Continue)
        });
        // The script pools and the syntax bitmap a converted scenario needs
        // are sized for every map by the game's `hs-runtime` feature
        // (engine::hs_pool, engine::hs_syntax).
        b.snapshot(SnapshotPolicy::Stateless);
        Ok(())
    }
}

async fn allocate(cx: Cx) -> Result<Ret, EntryError> {
    let (allocator, alloc, group_bytes) = cx.write(|m| {
        for address in INITIAL_HANDLES {
            m.set_u32(address, u32::MAX)?;
        }
        let allocator = m.u32(ALLOCATOR)?;
        // The actor array is made before the squads (`1c7804`, `1c7813`); its capacity sizes the
        // actor-state table behind the group array.
        let group_bytes = pool::group_allocation_bytes_now(&*m)?;
        Ok::<_, MemFault>((allocator, m.u32(m.u32(allocator)?)?, group_bytes))
    })?;
    let squad = cx
        .call(
            GuestCall::new(alloc)
                .ecx(allocator)
                .args([pool::SQUAD_BYTES]),
        )
        .await?
        .eax;
    let group = cx
        .call(
            GuestCall::new(alloc)
                .ecx(allocator)
                .args([group_bytes]),
        )
        .await?
        .eax;
    cx.write(|m| pool::publish(m, squad, group, allocator))?;
    Ok(Ret::new(0, 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{datum::{self, layout}, entry::{EntryFuture, Regs, testing}, testing::FakeGuest};

    /// The squads take the reservation's size from the actor array the guest made first.
    fn reserve_with_actors(actors: u32) {
        let mut guest = FakeGuest::new();
        let allocator = 0x800000;
        let vtable = 0x801000;
        let alloc = 0x810000;
        let squad = 0x820000;
        let actor_array = 0x900000;
        let group = squad + pool::SQUAD_BYTES;
        let group_bytes = pool::group_allocation_bytes(actors);
        guest
            .put_u32(ALLOCATOR, allocator)
            .put_u32(allocator, vtable)
            .put_u32(vtable, alloc)
            .map(INITIAL_HANDLES[0], 20)
            .map(squad, pool::SQUAD_BYTES + group_bytes)
            .put_u32(0x51e9d8, 0)
            .put_u32(0x51e9dc, 0)
            .put_u32(guest_layout::global::ACTORS.base, actor_array)
            .map(actor_array, layout::HEADER_SIZE)
            .put_u32(actor_array + layout::MAXIMUM_COUNT, actors)
            .put_u32(actor_array + layout::SIGNATURE, datum::SIGNATURE)
            .put(0x4561e4, b"squad group\0squad\0");
        let run = testing::run(
            &|cx| -> EntryFuture { Box::pin(allocate(cx)) },
            guest,
            Regs::default(),
            |call, _| {
                assert_eq!(call.target, alloc);
                assert_eq!(call.ecx, Some(allocator));
                let eax = match call.args.as_slice() {
                    [pool::SQUAD_BYTES] => squad,
                    [n] if *n == group_bytes => group,
                    _ => panic!("unexpected game-state allocation"),
                };
                Regs {
                    eax,
                    ..Default::default()
                }
            },
        );
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        assert_eq!(run.calls.len(), 2);
    }

    #[test]
    fn reserve_calls_the_guest_game_state_allocator_for_both_arrays() {
        reserve_with_actors(256);
    }

    #[test]
    fn a_wider_actor_array_widens_the_actor_state_reservation() {
        reserve_with_actors(512);
    }
}
