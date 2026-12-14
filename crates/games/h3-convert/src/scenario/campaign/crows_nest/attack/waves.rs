//! Aircraft 02 and 03, the live-group checks and the return across 196.
use super::*;

const RETURN: &str = "020_05_loop01_return";
const CROSSING: &str = "020_04_return_switch";
const NEXT: u32 = FLIGHT + PATH.len() as u32;

fn heroic(n: &mut Syntax, tail: usize) -> (usize, usize) {
    let (branch, head) = n.typed_call(2, "if", 4);
    let (difficulty, _) = n.typed_call(469, "game_difficulty_get_real", 44);
    let high = atom(n, 44, "heroic", 2);
    let check = call(n, 17, ">=", 5, &[difficulty, high]);
    let (body, h) = n.typed_call(0, "begin", 4);
    n.link(tail, branch);
    n.link(head, check);
    n.link(check, body);
    (branch, h)
}

fn below(n: &mut Syntax, name: &str, group: u32, limit: u32) -> usize {
    let squad = atom(n, 19, name, group);
    let alive = call(n, 326, "ai_living_count", 7, &[squad]);
    let limit = n.push(7, 7, 9, u32::MAX, limit);
    call(n, 16, "<", 5, &[alive, limit])
}

impl Link {
    pub(super) fn difficulty_drops(&self, n: &mut Syntax, tail: usize) -> usize {
        // The disc checks <= Normal and >= Heroic. Only the higher
        // difficulty branch requests a save before loading its troops.
        let (branch, h) = n.typed_call(2, "if", 4);
        let (difficulty, _) = n.typed_call(469, "game_difficulty_get_real", 44);
        let normal = atom(n, 44, "normal", 1);
        let test = call(n, 18, "<=", 5, &[difficulty, normal]);
        n.link(tail, branch);
        n.link(h, test);
        let (low, start) = n.typed_call(0, "begin", 4);
        n.link(test, low);
        let (_, high) = heroic(n, low);
        let saved = save(n, high);
        for (mut prev, cargo) in [(start, 3), (saved, 5)] {
            for j in cargo..cargo + 2 {
                let loaded = self.deliver(n, prev, 3, j);
                prev = delay(n, loaded, 90);
            }
        }
        branch
    }

    pub(super) fn finish(&self, n: &mut Syntax, ready: usize, h: &Hangar) {
        let second = place(n, ready, self.ships[3], PILOTS[3].1);
        let saved = save(n, second);
        let reset = assign(n, saved, 0, false);
        let gate = below(n, REINFORCEMENTS, self.reinforcements, 6);
        let poll = n.push(7, 7, 9, u32::MAX, 5);
        let clear = action(n, reset, 21, "sleep_until", &[gate, poll]);
        let fly = self.run(n, clear, 3, false);
        let count = below(n, COVENANT, self.covenant, 4);
        let name = n.token(LOSING);
        let losing = n.push(5, 5, 13, name, 6);
        let both = call(n, 5, "and", 5, &[count, losing]);
        let gate = action(n, fly, 21, "sleep_until", &[both]);
        let saved = save(n, gate);
        let pos = checkpoint::objective(n, saved, POSITION, super::super::hangar::POS, 4, false);
        let (branch, head) = heroic(n, pos);
        let reset = assign(n, head, 0, false);
        let third = place(n, reset, self.ships[4], PILOTS[4].1);
        let fly = self.run(n, third, 4, false);
        wait(n, fly, 0);
        let empty = below(n, COVENANT, self.covenant, 1);
        let done = action(n, branch, 21, "sleep_until", &[empty]);
        // The two enabled source boxes prepare and commit the same
        // retained members as section 1. No unconditional reverse row.
        let enabled = fade::wake(n, done, CROSSING, NEXT);
        let done = assign(n, enabled, 3, true);
        let name = n.token(HALL_DOOR);
        let device = n.push(60, 54, 9, name, h.door as u32);
        let open = n.push(6, 6, 9, u32::MAX, 1f32.to_bits());
        let opened = action(n, done, 256, "device_set_position", &[device, open]);
        fade::wake(n, opened, RETURN, NEXT + 1);
    }
}

pub(super) fn return_scripts(
    n: &mut Syntax,
    names: &[&str],
    h: &Hangar,
    defs: &mut Vec<(&'static str, u16, usize)>,
) -> Result<()> {
    let back = &h.return_path;
    let [commit] = back.switch.commit.as_slice() else {
        return Err(bad());
    };
    let name = "zone_set:020_00_01_return";
    let volume = checkpoint::volume_index(names, name)?;
    if volume as usize != commit.volume || defs.len() + 1 != NEXT as usize {
        return Err(bad());
    }
    let (switch, head) = n.typed_call(0, "begin", 4);
    let gate = checkpoint::player_wait(n, (name, volume), None, Some(1));
    n.link(head, gate);
    let destination = n.push(7, 7, 9, u32::MAX, 1);
    action(n, gate, 508, "switch_bsp", &[destination]);
    defs.push((CROSSING, 1, switch));

    // Insertion zero. Only after completion can a player in volume 10
    // start the return. Its exit and Marine gates are independent of
    // the automatic zone commit. No replacement Marine orders are issued.
    let (entry, head) = n.typed_call(0, "begin", 4);
    let complete = wait(n, head, 3);
    let entered =
        checkpoint::volume_wait(n, complete, names, "loop01_return_start_trig", &back.start)?;
    let objective = checkpoint::objective(n, entered, CONTROL, BASE, back.control, false);
    let exit = checkpoint::volume_wait(n, objective, names, "cortana_exit_run_trig", &back.exit)?;
    let resume = delay(n, exit, back.delay);
    let regroup =
        checkpoint::volume_wait(n, resume, names, "cave_a_hwy_marines00_trig", &back.marines)?;
    save(n, regroup);
    defs.push((RETURN, 1, entry));
    Ok(())
}
