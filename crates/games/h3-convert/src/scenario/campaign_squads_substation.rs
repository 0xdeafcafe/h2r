//! Substation ground encounters on the existing Sierra mission thread.
use super::super::{
    checkpoint,
    fade::{Syntax, datum, wake},
};
use super::*;
use h3_map::campaign::{
    scripts::JungleRoute,
    squads::{GRUNT_CAMP, PATH_A, SUBSTATION as NAMES},
};

const CONTROL: &str = "g_ss_obj_control";
pub(super) const DOCK_LOW: &str = "sq_ss_dock_marines_low";
pub(super) const DOCK_HIGH: &str = "sq_ss_dock_marines_high";
const PRIOR: usize = GRUNT_CAMP.len() + PATH_A.len();
type Row<'a> = (i16, &'a Squad);

pub(super) fn dock(s: &Squad) -> bool {
    s.name == NAMES[0]
}

pub(super) fn validate(rows: &[Squad]) -> Result<()> {
    if rows.len() != NAMES.len() {
        return Err(invalid("incomplete Substation"));
    }
    for (i, (s, name)) in rows.iter().zip(NAMES).enumerate() {
        let cond = if matches!(i, 4..=8 | 12) {
            Condition::HeroicOrHigher
        } else {
            Condition::Always
        };
        let (parent, objective, bsp) = match i {
            0 => (28, 11, 5),
            1..=3 | 10 | 11 => (30, 12, 5),
            4..=8 => (33, 12, 5),
            9 => (33, 12, -1),
            _ => (38, 14, 6),
        };
        if s.name != name
            || s.condition != cond
            || s.expression.is_none()
            || s.parent != parent
            || s.objective != objective
            || s.fireteams.len()
                != match i {
                    0 => 3,
                    1..=3 | 10 | 11 => 2,
                    _ => 1,
                }
            || s.fireteams
                .iter()
                .flat_map(|t| &t.starts)
                .any(|p| p.bsp != bsp)
        {
            return Err(invalid(format!("invalid Substation binding for {name}")));
        }
    }
    Ok(())
}

/// Extend the complete Path A graph with the dock, ridge and first reinforcements.
pub fn combine_substation(path: &Allies, station: &Allies) -> Result<Allies> {
    let first = grunt::prefix(&path.squads)?;
    jungle::validate(&path.squads[..first])?;
    if path.squads.len() != first + PRIOR {
        return Err(invalid("Substation requires Path A"));
    }
    validate(&station.squads)?;
    let all = merge(path, station)?;
    dependencies(&all)?;
    Ok(all)
}

impl Bindings<'_> {
    /// Both Substation ground threads and the ridge sniper have bindings.
    pub fn has_substation(&self) -> bool {
        self.placements.len() == self.jungle_len() + PRIOR + NAMES.len() || self.has_path_b()
    }
}

pub(super) fn sleep(n: &mut Syntax, prev: usize, ticks: u32) -> usize {
    let (delay, arg) = n.typed_call(19, "sleep", 4);
    let t = n.push(7, 7, 9, u32::MAX, ticks);
    n.link(prev, delay);
    n.link(arg, t);
    delay
}

fn dock_marines(n: &mut Syntax, prev: usize, (target, s): Row<'_>) -> usize {
    let common = place(n, target, &s.name);
    let (branch, test) = heroic(n);
    let high = place(n, target + 2, DOCK_HIGH);
    let low = place(n, target + 1, DOCK_LOW);
    n.link(prev, common);
    n.link(common, branch);
    n.link(test, high);
    n.link(high, low);
    branch
}

// The two difficulty alternatives have disjoint actors. Apply the source
// squad flag to every destination row, including the shared Grunts.
fn protect(n: &mut Syntax, mut tail: usize, rows: &[Row<'_>], on: bool) -> usize {
    for &(target, s) in rows {
        for (i, (label, _, _)) in grunt::rows(s).into_iter().enumerate() {
            let (cmd, arg) = n.typed_call(293, "ai_cannot_die", 4);
            let name = n.token(label);
            let squad = n.push(19, 19, 9, name, target as u32 + i as u32);
            let state = n.push(5, 5, 9, u32::MAX, u32::from(on));
            n.link(tail, cmd);
            n.link(arg, squad);
            n.link(squad, state);
            tail = cmd;
        }
    }
    tail
}

fn snipers(n: &mut Syntax, prev: usize, rows: &[Row<'_>]) -> usize {
    let (branch, test) = heroic(n);
    let (begin, head) = n.typed_call(0, "begin", 4);
    n.link(prev, branch);
    n.link(test, begin);
    let (choose, arg) = n.typed_call(2, "if", 4);
    let (equal, lhs) = n.typed_call(13, "=", 5);
    let (difficulty, _) = n.typed_call(468, "game_difficulty_get", 44);
    let token = n.token("heroic");
    let heroic = n.push(44, 44, 9, token, 2);
    let one = place_count(n, rows[4].0, NAMES[4], Some(1));
    let two = place_count(n, rows[4].0, NAMES[4], Some(2));
    n.link(head, choose);
    n.link(arg, equal);
    n.link(lhs, difficulty);
    n.link(difficulty, heroic);
    n.link(equal, one);
    n.link(one, two);
    let mut tail = choose;
    for pair in rows[5..9].chunks_exact(2) {
        tail = sleep(n, tail, 1);
        tail = grunt::spawn(n, tail, pair[0]);
        tail = grunt::spawn(n, tail, pair[1]);
    }
    branch
}

fn initial(n: &mut Syntax, b: &Bindings<'_>, rows: &[Row<'_>]) -> Result<usize> {
    let (begin, head) = n.typed_call(0, "begin", 4);
    let mut tail = sleep(n, head, 5);
    tail = grunt::spawn(n, tail, rows[1]);
    tail = grunt::spawn(n, tail, rows[2]);
    tail = sleep(n, tail, 5);
    tail = protect(n, tail, &rows[1..3], true);
    tail = grunt::spawn(n, tail, rows[3]);
    tail = sleep(n, tail, 5);
    tail = protect(n, tail, &rows[3..4], true);
    tail = snipers(n, tail, rows);
    tail = sleep(n, tail, 1);
    let (branch, head) = n.typed_call(2, "if", 4);
    let enough = grunt::population(n, b, 5, "gr_marines", 5, true)?;
    let (kill, arg) = n.typed_call(295, "ai_kill", 4);
    let dock = *b
        .groups
        .get(&28)
        .ok_or_else(|| invalid("missing dock Marine group"))?;
    let name = n.token("gr_ss_dock_marines");
    let ai = n.push(19, 19, 9, name, 0x4000_0000 | dock as u32);
    n.link(tail, branch);
    n.link(head, enough);
    n.link(enough, kill);
    n.link(arg, ai);
    protect(n, branch, &rows[4..9], true);
    Ok(begin)
}

// Only the initial ground population is installed at this gate. The
// Phantom-only AI task and Path B transfer are not part of this thread.
fn reinforcements(n: &mut Syntax, b: &Bindings<'_>, rows: &[Row<'_>], slot: u32) -> Result<usize> {
    let (begin, head) = n.typed_call(0, "begin", 4);
    let (first, arg) = n.typed_call(21, "sleep_until", 4);
    let two = grunt::control(n, CONTROL, slot, 2);
    n.link(head, first);
    n.link(arg, two);
    let (wait, arg) = n.typed_call(21, "sleep_until", 4);
    let (either, lhs) = n.typed_call(6, "or", 5);
    let four = grunt::control(n, CONTROL, slot, 4);
    let low = grunt::population(n, b, 30, "gr_ss_covenant", 6, false)?;
    let period = n.push(7, 7, 9, u32::MAX, 5);
    n.link(first, wait);
    n.link(arg, either);
    n.link(lhs, four);
    n.link(four, low);
    n.link(either, period);
    let mut tail = wait;
    for &row in &rows[9..12] {
        tail = grunt::spawn(n, tail, row);
    }
    sleep(n, tail, 1);
    Ok(begin)
}

pub(in super::super) fn schedule_substation(
    n: &mut Syntax,
    prev: usize,
    scripts: &mut Block,
    globals: &mut Block,
    b: &Bindings<'_>,
    route: &JungleRoute,
    names: &[&str],
) -> Result<()> {
    let rows = b.wave(b.jungle_len() + PRIOR, &NAMES)?;
    let at = globals.bytes.len();
    let slot = (at / 0x28) as u32;
    let init = n.push(7, 7, 9, u32::MAX, 0);
    globals.bytes.resize(at + 0x28, 0);
    name32(globals, at, CONTROL)?;
    globals
        .put_u16(at + 0x20, 7)
        .put_u32(at + 0x24, datum(init));
    let start = (scripts.bytes.len() / 0x28) as u32;
    let arrive = checkpoint::volume_wait(
        n,
        prev,
        names,
        "tv_enc_substation",
        &route.substation_entrance,
    )?;
    let labels = ["enc_substation", "ai_ss_initial_cov", "ai_ss_cov_reins"];
    let entered = wake(n, arrive, labels[0], start);
    let (entry, head) = n.typed_call(0, "begin", 4);
    let (save, _) = n.typed_call(588, "game_save", 4);
    n.link(head, save);
    let tail = wake(n, save, labels[1], start + 1);
    let tail = wake(n, tail, labels[2], start + 2);
    let tail = dock_marines(n, tail, rows[0]);
    let tail = sleep(n, tail, 1);
    checkpoint::direct_steps(
        n,
        tail,
        names,
        &route.substation,
        CONTROL,
        slot,
        |n, last, step| {
            Ok(match step {
                1 => protect(n, last, &rows[1..9], false),
                8 => grunt::bonus(n, last, &rows[12..]),
                _ => last,
            })
        },
    )?;
    for (label, root) in labels.into_iter().zip([
        entry,
        initial(n, b, rows)?,
        reinforcements(n, b, rows, slot)?,
    ]) {
        let at = scripts.bytes.len();
        scripts.bytes.resize(at + 0x28, 0);
        name32(scripts, at, label)?;
        scripts
            .put_u16(at + 0x20, 1)
            .put_u16(at + 0x22, 4)
            .put_u32(at + 0x24, datum(root));
    }
    if b.has_path_b() {
        path_b::schedule(n, entered, scripts, globals, b, route, names)?;
    }
    Ok(())
}
