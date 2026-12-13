//! The mission thread dispatches Grunt Camp independently of the two
//! earlier encounters. An actor taking notice can satisfy the first gate.
use super::*;
use h3_map::campaign::scripts::GruntCamp;

const CONTROL: &str = "g_gc_obj_control";
pub(in super::super) const SLOT: u32 = 4;

fn alert(n: &mut Syntax, group: u16) -> usize {
    let (compare, lhs) = n.typed_call(17, ">=", 5);
    let (status, arg) = n.typed_call(352, "ai_combat_status", 7);
    let name = n.token("gr_gc_covenant");
    let g = n.push(19, 19, 9, name, 0x4000_0000 | u32::from(group));
    let threshold = n.push(7, 7, 9, u32::MAX, 4);
    n.link(lhs, status);
    n.link(arg, g);
    n.link(status, threshold);
    compare
}

// The player can leave a trigger between sleep_until and the branch.
// Keep both tests and the final authored choice in that case.
fn choice(n: &mut Syntax, tests: &[(&str, u16)], values: [i16; 3]) -> usize {
    let mut otherwise = assignment(n, CONTROL, SLOT, values[2]);
    for (i, &volume) in tests.iter().enumerate().rev() {
        let (branch, args) = n.typed_call(2, "if", 4);
        let test = volume_test(n, volume);
        let set = assignment(n, CONTROL, SLOT, values[i]);
        n.link(args, test);
        n.link(test, set);
        n.link(set, otherwise);
        otherwise = branch;
    }
    otherwise
}

pub(in super::super) fn continue_camp(
    n: &mut Syntax,
    previous: usize,
    names: &[&str],
    camp: &GruntCamp,
    group: u16,
) -> Result<usize> {
    let mut tail = volume_wait(n, previous, names, "tv_gc_ini_01", &camp.initial)?;
    for (i, gates) in camp.gates.iter().enumerate() {
        if gates.len() != [1, 2, 2, 3, 2][i] {
            return Err(invalid("incomplete Grunt Camp alternatives"));
        }
        let tests = gates
            .iter()
            .map(|(name, _)| Ok((*name, volume_index(names, name)?)))
            .collect::<Result<Vec<_>>>()?;
        let (wait, head) = n.typed_call(21, "sleep_until", 4);
        let (either, mut last) = n.typed_call(6, "or", 5);
        for &volume in &tests {
            let arm = volume_test(n, volume);
            n.link(last, arm);
            last = arm;
        }
        if i == 0 {
            let alarm = alert(n, group);
            n.link(last, alarm);
        }
        let interval = n.push(7, 7, 9, u32::MAX, gates[0].1.interval as u32);
        n.link(tail, wait);
        n.link(head, either);
        n.link(either, interval);
        let write = match i {
            1 => choice(n, &tests, [2, 3, 2]),
            2 => choice(n, &tests, [4, 5, 5]),
            _ => assignment(n, CONTROL, SLOT, [1, 0, 0, 6, 7][i]),
        };
        n.link(wait, write);
        let (save, _) = n.typed_call(588, "game_save", 4);
        n.link(write, save);
        tail = save;
    }
    Ok(tail)
}
