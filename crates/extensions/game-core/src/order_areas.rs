//! Task-specific squad areas for guest callers (docs/games/h1-runtime/ai-control.md, "Task-specific squad
//! areas"): the candidate walk `0x261ec0` (reached from `0x1bcfd0` through `0x261d20`) and the membership
//! test `0x262590` (from `0x1b1f70`) where the guest still runs them. The rules are sim-ai's
//! (`sim_ai::order_areas`), the same the native walk takes. Both hooks read the same order. They never
//! install an order on the squad.

use guest_layout::{
    DatumHandle, GuestMemory, MemFault,
    actor::Actor,
    datum::DatumArray,
    entry::{Cx, EntryError, GuestCall, Ret},
    global::{ACTORS, SCENARIO},
    view::Datums,
};
use hooks::{BuildError, Builder, Flow, Manifest, points};
use sim_bridge::sim_ai_host::order_areas as rules;

const SQUADS: u32 = 0x0051_e9d8;
const PLACE_AREA: u32 = 0x0026_2180;
pub const GUEST_CALLS: &[u32] = &[PLACE_AREA];

pub struct OrderAreas;

impl hooks::Feature for OrderAreas {
    fn manifest(&self) -> Manifest {
        Manifest::new("ai-order-areas", "Task-specific squad areas")
            .doc("docs/games/h1-runtime/ai-control.md")
            .always_on()
    }

    fn build(&self, b: &mut Builder<'_>) -> Result<(), BuildError> {
        // All persistent state belongs to the squad and actor in guest RAM.
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        b.calls_guest_slice(GUEST_CALLS);
        b.raw().before(
            &points::AI_ORDER_AREAS,
            "walk the actor's order areas",
            |call| {
                let (Some(actor), Some(squad)) = (call.arg_u32("actor"), call.arg_u32("squad"))
                else {
                    return Ok(Flow::Continue);
                };
                let Some(selection) = select(&*call.ctx.runtime().memory(), actor, Some(squad))
                else {
                    return Ok(Flow::Continue);
                };
                call.answer_async(move |cx| Box::pin(walk(cx, actor, selection)))
            },
        );
        b.raw().before(
            &points::AI_ORDER_CONTAINS,
            "check the actor's held position",
            |call| {
                let (Some(actor), Some(position), Some(goal)) = (
                    call.arg_u32("actor"),
                    call.arg_u32("position"),
                    call.arg_u32("goal"),
                ) else {
                    return Ok(Flow::Continue);
                };
                let keep = {
                    let m = call.ctx.runtime().memory();
                    let Some(selection) = select(&*m, actor, None) else {
                        return Ok(Flow::Continue);
                    };
                    let Some(contains) = selection.contains(&*m, position, goal as u8 != 0) else {
                        return Ok(Flow::Continue);
                    };
                    contains
                };
                call.cpu.eax = u32::from(keep);
                call.ret(8).map(Flow::Return)
            },
        );
        Ok(())
    }
}

/// Guest memory as the rules read it.
struct Guest<'a>(&'a dyn GuestMemory);

impl rules::Read for Guest<'_> {
    fn read(&mut self, at: u32, out: &mut [u8]) -> Option<()> {
        self.0.read(at, out).ok()
    }
}

/// The list the actor's task selects, with the actor's fields as the rules read them.
struct Selection {
    actor: rules::Actor,
    list: rules::Selection,
}

/// The selection for the actor `handle` walking `requested_squad` (its own squad when none), from guest
/// memory; none keeps the original function.
fn select(m: &dyn GuestMemory, handle: u32, requested_squad: Option<u32>) -> Option<Selection> {
    let view = Datums::<Actor>::from_global(m, ACTORS.base)
        .ok()??
        .get(m, DatumHandle(handle))
        .ok()??;
    let squad = view.squad(m).ok()?;
    if squad == rules::NONE || requested_squad.is_some_and(|s| s != squad) {
        return None;
    }
    let runtime = DatumArray::at(m.u32(SQUADS).ok()?)
        .get_absolute(m, i32::from(squad as u16))
        .ok()??;
    let mut r = Guest(m);
    let fields = rules::Squad::read(&mut r, runtime)?;
    let scenario = m.u32(SCENARIO.base).ok()?;
    let (actor, list) = rules::select(&mut r, scenario, squad, &fields, |r| {
        rules::Actor::read(r, view.addr)
    })?;
    Some(Selection { actor, list })
}

impl Selection {
    fn contains(&self, m: &dyn GuestMemory, position: u32, goal: bool) -> Option<bool> {
        self.list.contains(&mut Guest(m), &self.actor, position, goal)
    }
}

async fn walk(cx: Cx, actor: u32, selection: Selection) -> Result<Ret, EntryError> {
    let (list, count, capacity, query) = (cx.arg(2)?, cx.arg(3)?, cx.arg(4)?, cx.arg(5)?);
    let mask = cx.write(|m| {
        let goal = query != 0 && m.u8(query + 0x69c)? != 0;
        let mask = selection.list.mask(&selection.actor, goal);
        if query != 0 {
            m.set_u16(query + 0x69e, mask)?;
        }
        Ok::<_, MemFault>(mask)
    })?;
    for area in &selection.list.areas {
        if mask & (1 << area.kind) != 0 {
            // 0x2620d7. Keep retail sector checks, capacity, scoring and
            // candidate layout. The caller still appends any firing set.
            cx.call(GuestCall::new(PLACE_AREA).args([
                actor,
                u32::from(area.zone),
                u32::from(area.index),
                list,
                count,
                capacity,
                query,
                u32::from(area.kind),
            ]))
            .await?;
        }
    }
    Ok(Ret::new(1, 24))
}

#[cfg(test)]
mod tests;
