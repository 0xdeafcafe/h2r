//! Actor layers, descriptor stamps and impulse scratch against the retail image.

use crate::seed::{self, NONE};
use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::Squad;

fn actor(f: &mut Fixture) {
    let actor = seed::actor(f, NONE, seed::CHAR);
    f.tags = std::mem::take(&mut f.tags).with_character(seed::CHAR, seed::character(None));
    let squad = f.ai.squads.alloc(Squad::default()).unwrap();
    f.ai.squads
        .get_mut(squad)
        .unwrap()
        .set_behaviours([u32::MAX; 5]);
    let a = f.ai.actors.get_mut(actor).unwrap();
    a.set_squad(squad.raw());
    a.set_command_script(NONE);
    a.set_o26c(NONE);
    a.set_level2(4);
    a.set_o267(1);
    // Action 2 has no enter, tick or control callbacks.
    a.set_stack_top(0);
    a.bytes[0x90] = 2;
    a.bytes[0x1c4..0x1e8].fill(0xff);
    f.raw.push((0x46f348, vec![0xff; 8]));
    f.raw.push((0x4ee4ec, vec![0x77; 4]));
    f.raw.push((0x557c40, vec![0; 20]));
    f.raw.push((0x4f09c8, vec![0x55; 0x98]));
    f.raw.push((0x47e0d0 + 8, vec![0xfe; 8]));
}

fn impulses(f: &mut Fixture) {
    actor(f);
    let h = f.ai.actors.handle_at(0).unwrap();
    let a = f.ai.actors.get_mut(h).unwrap();
    for (i, (id, priority)) in [(7, 2), (9, 1), (7, 3)].into_iter().enumerate() {
        let at = 0x1c4 + i * 12;
        a.bytes[at..at + 12].copy_from_slice(&[5, 0, 4, 0, id, 0, 8, 0, 2, 0, priority, 0]);
        let slot = if i == 2 { 131 } else { 0 } + u32::from(id);
        f.raw.push((0x4ee4f0 + slot * 24, vec![0x77; 24]));
    }
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    let push = Args::none()
        .with_reg(Reg::Ebx, 0)
        .with_stack(1, 1)
        .with_mem(Slot::Stack(2), &[0x77777777; 16]);
    let queue = Args::none()
        .with_stack(0, 9)
        .with_stack(1, 5)
        .with_stack(2, 2)
        .with_stack(3, 7)
        .with_stack(4, NONE)
        .with_stack(5, 3);
    vec![
        sim_ai::case!(0x1a6f70, "mark the active stack", seed: actor, args: Args::none(), compare: [Raw]),
        sim_ai::case!(0x1a6fe0, "find an active action", seed: actor, args: Args::none().with_reg(Reg::Edi, 2), compare: [Ret]),
        sim_ai::case!(0x1a7ad0, "actor and target levels", seed: actor, args: Args::none(), compare: [Ret]),
        sim_ai::case!(0x1a7b30, "squad mask", seed: actor, args: Args::none().with_mem(Slot::Reg(Reg::Edi), &[0; 5]), compare: [Mem]),
        sim_ai::case!(0x1a7cc0, "active action ages duplicate impulses", seed: impulses, args: Args::none(), compare: [Actors, Raw]),
        sim_ai::case!(0x1a7cc0, "disabled layer backs out without aging", seed: |f| {
            impulses(f);
            let h = f.ai.actors.handle_at(0).unwrap();
            f.ai.actors.get_mut(h).unwrap().bytes[0x92] = 1;
        }, args: Args::none(), compare: [Actors, Raw]),
        sim_ai::case!(0x1a8080, "select the child layer", seed: actor, args: Args::none().with_reg(Reg::Edx, 2), compare: [Ret]),
        sim_ai::case!(0x1a80e0, "replace the root and copy the request", seed: actor, args: push, compare: [Actors, Ret, Mem]),
        sim_ai::case!(0x1a8220, "replace only the lowest priority", seed: impulses, args: queue, compare: [Actors, Ret]),
        sim_ai::case!(0x1a82d0, "action with no control callback", seed: actor, args: Args::none(), compare: [Actors]),
        sim_ai::case!(0x1a8320, "action with no movement callback", seed: actor, args: Args::none(), compare: [Actors]),
    ]
}
