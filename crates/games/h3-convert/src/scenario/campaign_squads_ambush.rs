//! The Brute Ambush has its own insertion gate and a fire-and-forget
//! sniper thread. The approach to the dam stays on the Ambush thread.
use super::super::{
    checkpoint,
    fade::{Syntax, datum, wake},
};
use super::*;
use h3_map::campaign::{
    scripts::JungleRoute,
    squads::{AMBUSH, GRUNT_CAMP, PATH_A, PATH_B, SUBSTATION},
};

const PRIOR: usize = GRUNT_CAMP.len() + PATH_A.len() + SUBSTATION.len() + PATH_B.len();
const CONTROL: &str = "g_ba_obj_control";
const TRANSITION: &str = "g_tb_obj_control";
const JOHNSON: &str = "g_ba_johnson_objective";
const QUOTA: &str = "g_ba_jackal_remaining";

pub(super) fn validate(rows: &[Squad]) -> Result<()> {
    if rows.len() != AMBUSH.len() {
        return Err(invalid("incomplete Brute Ambush"));
    }
    for (i, (s, name)) in rows.iter().zip(AMBUSH).enumerate() {
        let condition = match i {
            1 | 2 => Condition::HeroicOrHigher,
            4 => Condition::NormalOrLower,
            _ => Condition::Always,
        };
        if s.name != name
            || s.condition != condition
            || s.expression.is_none()
            || s.parent != (if i < 5 { 45 } else { 50 })
            || s.objective != 16
            || s.fireteams.len() != if i < 3 { 2 } else { 1 }
        {
            return Err(invalid(format!("invalid Brute Ambush binding for {name}")));
        }
        for t in &s.fireteams {
            let (count, masks): (_, &[u16]) = match (i, t.index) {
                (0, 0) => (1, &[0, 12]),
                (1 | 2, 0) | (7 | 8, 0) => (1, &[3, 12]),
                (0..=2, 1) => (3, &[0; 4]),
                (3 | 4, 0) => (4, &[0; 6]),
                (5, 0) => (1, &[12]),
                _ => (1, &[0]),
            };
            if t.count != count
                || !t
                    .starts
                    .iter()
                    .map(|p| p.place_on)
                    .eq(masks.iter().copied())
                || t.starts
                    .iter()
                    .any(|p| p.bsp != (if i == 2 { 6 } else { 7 }))
            {
                return Err(invalid(format!("invalid Brute Ambush starts in {name}")));
            }
        }
    }
    Ok(())
}

/// Extend Path B without renumbering earlier squads.
pub fn combine_ambush(path: &Allies, ambush: &Allies) -> Result<Allies> {
    let first = grunt::prefix(&path.squads)?;
    jungle::validate(&path.squads[..first])?;
    if path.squads.len() != first + PRIOR {
        return Err(invalid("Brute Ambush requires Path B"));
    }
    validate(&ambush.squads)?;
    let all = merge(path, ambush)?;
    dependencies(&all)?;
    Ok(all)
}

impl Bindings<'_> {
    pub fn has_ambush(&self) -> bool {
        self.placements.len() == self.jungle_len() + PRIOR + AMBUSH.len()
    }
}

fn assign_johnson(n: &mut Syntax, prev: usize, slot: u32) -> usize {
    let (set, args) = n.typed_call(4, "set", 4);
    let name = n.token(JOHNSON);
    let target = n.push(u16::MAX, 5, 13, name, slot);
    let value = n.push(5, 5, 9, u32::MAX, 1);
    n.link(prev, set);
    n.link(args, target);
    n.link(target, value);
    set
}

pub(super) fn schedule(
    n: &mut Syntax,
    prev: usize,
    scripts: &mut Block,
    globals: &mut Block,
    bindings: &Bindings<'_>,
    route: &JungleRoute,
    names: &[&str],
) -> Result<()> {
    let b = &route.ambush;
    let rows = bindings.wave(bindings.jungle_len() + PRIOR, &AMBUSH)?;
    let slot = (scripts.bytes.len() / 0x28) as u32;
    let arrive = checkpoint::volume_wait(n, prev, names, "tv_enc_brute_ambush", &b.entrance)?;
    wake(n, arrive, "enc_brute_ambush", slot);
    let control = grunt::counter(n, globals, CONTROL, 0)?;
    let transition = grunt::counter(n, globals, TRANSITION, 0)?;
    let at = globals.bytes.len();
    let johnson = (at / 0x28) as u32;
    let init = n.push(5, 5, 9, u32::MAX, 0);
    globals.bytes.resize(at + 0x28, 0);
    name32(globals, at, JOHNSON)?;
    globals
        .put_u16(at + 0x20, 5)
        .put_u32(at + 0x24, datum(init));

    let (entry, head) = n.typed_call(0, "begin", 4);
    let (save, _) = n.typed_call(588, "game_save", 4);
    n.link(head, save);
    let tail = grunt::spawn(n, save, rows[0]);
    let tail = grunt::bonus(n, tail, &rows[1..3]);
    let tail = grunt::spawn(n, tail, rows[3]);
    let (low, args) = n.typed_call(2, "if", 4);
    let (test, lhs) = n.typed_call(18, "<=", 5);
    let (mode, _) = n.typed_call(468, "game_difficulty_get", 44);
    let label = n.token("normal");
    let normal = n.push(44, 44, 9, label, 1);
    n.link(tail, low);
    n.link(args, test);
    n.link(lhs, mode);
    n.link(mode, normal);
    grunt::spawn(n, test, rows[4]);
    let started = wake(n, low, "ai_ba_jackal_spawn", slot + 1);
    let mut tail = substation::sleep(n, started, 1);

    for (i, gates) in b.gates.iter().enumerate() {
        if gates.len() != [2, 3, 6, 5, 4][i] {
            return Err(invalid("incomplete Brute Ambush alternatives"));
        }
        let (wait, head) = n.typed_call(21, "sleep_until", 4);
        let (either, mut last) = n.typed_call(6, "or", 5);
        for (name, gate) in gates {
            if gate.interval != 5 || gate.expression != gates[0].1.expression {
                return Err(invalid("inconsistent Brute Ambush wait"));
            }
            let test = checkpoint::volume_test(n, (name, checkpoint::volume_index(names, name)?));
            n.link(last, test);
            last = test;
        }
        let interval = n.push(7, 7, 9, u32::MAX, 5);
        n.link(tail, wait);
        n.link(head, either);
        n.link(either, interval);
        // All five Ambush saves precede their objective writes.
        let (save, _) = n.typed_call(588, "game_save", 4);
        n.link(wait, save);
        tail = checkpoint::objective(n, save, CONTROL, control, i as i16 + 1, false);
        if i == 1 {
            tail = assign_johnson(n, tail, johnson);
        }
    }
    checkpoint::objectives(n, tail, &b.transition, TRANSITION, transition, names, None)?;

    // 05 is outside the shuffle and has a high-only start.
    let (jackals, head) = n.typed_call(0, "begin", 4);
    let tail = grunt::bonus(n, head, &rows[5..6]);
    let quota = grunt::counter(n, globals, QUOTA, 2)?;
    let tail = grunt::difficulty_count(
        n,
        tail,
        QUOTA,
        quota,
        &[(2, "heroic", 4), (3, "legendary", 6)],
    );
    grunt::random_wave(n, tail, QUOTA, quota, &rows[6..]);
    for (name, root) in [("enc_brute_ambush", entry), ("ai_ba_jackal_spawn", jackals)] {
        let at = scripts.bytes.len();
        scripts.bytes.resize(at + 0x28, 0);
        name32(scripts, at, name)?;
        scripts
            .put_u16(at + 0x20, 1)
            .put_u16(at + 0x22, 4)
            .put_u32(at + 0x24, datum(root));
    }
    Ok(())
}
