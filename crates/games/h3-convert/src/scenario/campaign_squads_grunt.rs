//! Grunt Camp and Path A share difficulty-specific captains and ground starts.
use super::super::fade::{Syntax, datum};
use super::*;
use h3_map::campaign::squads::{AMBUSH, GRUNT_CAMP as NAMES, PATH_A, PATH_B, SUBSTATION};

pub(super) fn ground(s: &Squad) -> bool {
    NAMES.contains(&s.name.as_str())
        || PATH_A.contains(&s.name.as_str())
        || SUBSTATION.contains(&s.name.as_str())
        || PATH_B.contains(&s.name.as_str())
        || AMBUSH.contains(&s.name.as_str())
}

pub(super) fn captain(s: &Squad) -> Option<(&'static str, &'static str)> {
    match s.name.as_str() {
        "sq_ba_cov_01" => Some(("sq_ba_cov_01_heroic", "sq_ba_cov_01_grunts")),
        "sq_ba_cov_03" => Some(("sq_ba_cov_03_heroic", "sq_ba_cov_03_grunts")),
        "sq_ba_cov_04" => Some(("sq_ba_cov_04_heroic", "sq_ba_cov_04_grunts")),
        "sq_gc_cov_01" => Some(("sq_gc_cov_01_heroic", "sq_gc_cov_01_grunts")),
        "sq_gc_cov_03" => Some(("sq_gc_cov_03_heroic", "sq_gc_cov_03_grunts")),
        "sq_gc_cov_rein_01" => Some(("sq_gc_cov_rein_01_heroic", "sq_gc_cov_rein_01_grunts")),
        "sq_pa_cov_01" => Some(("sq_pa_cov_01_heroic", "sq_pa_cov_01_grunts")),
        "sq_pa_cov_02" => Some(("sq_pa_cov_02_heroic", "sq_pa_cov_02_grunts")),
        "sq_ss_cov_01" => Some(("sq_ss_cov_01_heroic", "sq_ss_cov_01_grunts")),
        "sq_ss_cov_02" => Some(("sq_ss_cov_02_heroic", "sq_ss_cov_02_grunts")),
        "sq_ss_cov_03" => Some(("sq_ss_cov_03_heroic", "sq_ss_cov_03_grunts")),
        "sq_ss_cov_04" => Some(("sq_ss_cov_04_heroic", "sq_ss_cov_04_grunts")),
        "sq_ss_cov_05" => Some(("sq_ss_cov_05_heroic", "sq_ss_cov_05_grunts")),
        _ => None,
    }
}

pub(super) fn rows(s: &Squad) -> Vec<(&str, &[Fireteam], u16)> {
    if substation::dock(s) {
        vec![
            (&s.name, &s.fireteams[..2], 0),
            (substation::DOCK_LOW, &s.fireteams[2..], 3),
            (substation::DOCK_HIGH, &s.fireteams[2..], 12),
        ]
    } else if let Some(high) = path_b::split(s) {
        vec![(&s.name, &s.fireteams, 3), (high, &s.fireteams, 12)]
    } else if let Some((high, common)) = captain(s) {
        vec![
            (&s.name, &s.fireteams[..1], 3),
            (high, &s.fireteams[..1], 12),
            (common, &s.fireteams[1..], 0),
        ]
    } else {
        vec![(&s.name, &s.fireteams, 0)]
    }
}

pub(super) fn prefix(squads: &[Squad]) -> Result<usize> {
    let Some(first) = squads.iter().position(ground) else {
        return Ok(squads.len());
    };
    let tail = &squads[first..];
    let station = NAMES.len() + PATH_A.len();
    let path_b = station + SUBSTATION.len();
    if tail.len() >= path_b {
        substation::validate(&tail[station..path_b])?;
        if tail.len() > path_b {
            let ambush = path_b + PATH_B.len();
            path_b::validate(tail.get(path_b..ambush).ok_or_else(|| invalid("incomplete Path B"))?)?;
            if tail.len() > ambush {
                ambush::validate(&tail[ambush..])?;
            }
        }
    } else if tail.len() != NAMES.len() && tail.len() != NAMES.len() + PATH_A.len() {
        return Err(invalid("incomplete Grunt Camp bindings"));
    }
    for (i, (s, name)) in tail.iter().zip(NAMES).enumerate() {
        let condition = if matches!(i, 4 | 5) {
            Condition::HeroicOrHigher
        } else {
            Condition::Always
        };
        if s.name != name
            || s.condition != condition
            || s.expression.is_none()
            || s.objective != 8
            || s.parent
                != match i {
                    5 | 8 => 19,
                    9.. => 20,
                    _ => 18,
                }
            || s.fireteams.len() != if captain(s).is_some() { 2 } else { 1 }
        {
            return Err(invalid(format!("invalid Grunt Camp binding for {name}")));
        }
    }
    for (i, (s, name)) in tail[NAMES.len()..].iter().zip(PATH_A).enumerate() {
        let condition = if matches!(i, 1..=3 | 7) {
            Condition::HeroicOrHigher
        } else {
            Condition::Always
        };
        if s.name != name
            || s.condition != condition
            || s.expression.is_none()
            || s.objective != if i == 4 { 9 } else { 10 }
            || s.parent != [24, 24, 25, 25, 22, 24, 25, 24][i]
            || s.fireteams.len() != if captain(s).is_some() { 2 } else { 1 }
        {
            return Err(invalid(format!("invalid Path A binding for {name}")));
        }
    }
    Ok(first)
}

/// Extend a verified Jungle Walk selection without changing its assigned indices.
pub fn combine_grunt_camp(opening: &Allies, camp: &Allies) -> Result<Allies> {
    jungle::validate(&opening.squads)?;
    let all = merge(opening, camp)?;
    if prefix(&all.squads)? != opening.squads.len() || camp.squads.len() != NAMES.len() {
        return Err(invalid("missing Grunt Camp squads"));
    }
    dependencies(&all)?;
    Ok(all)
}

/// Attach the two Path A waves to the preceding Sierra ground encounters.
pub fn combine_path_a(camp: &Allies, path: &Allies) -> Result<Allies> {
    let first = prefix(&camp.squads)?;
    jungle::validate(&camp.squads[..first])?;
    if camp.squads.len() != first + NAMES.len() || path.squads.len() != PATH_A.len() {
        return Err(invalid("Path A requires a complete Grunt Camp"));
    }
    let all = merge(camp, path)?;
    prefix(&all.squads)?;
    dependencies(&all)?;
    Ok(all)
}

impl Bindings<'_> {
    pub(super) fn jungle_len(&self) -> usize {
        self.placements
            .iter()
            .position(|(_, s)| ground(s))
            .unwrap_or(self.placements.len())
    }

    /// Whether the entire camp subtree has been installed.
    pub fn has_grunt_camp(&self) -> bool {
        self.placements.len() - self.jungle_len() == NAMES.len() || self.has_path_a()
    }

    /// Whether both Path A waves are installed after the camp.
    pub fn has_path_a(&self) -> bool {
        self.placements.len() - self.jungle_len() == NAMES.len() + PATH_A.len()
            || self.has_substation()
    }

    fn camp_rows(&self) -> Result<&[(i16, &Squad)]> {
        self.wave(self.jungle_len(), &NAMES)
    }

    fn path_rows(&self) -> Result<&[(i16, &Squad)]> {
        self.wave(self.jungle_len() + NAMES.len(), &PATH_A)
    }

    pub(super) fn wave(&self, first: usize, names: &[&str]) -> Result<&[(i16, &Squad)]> {
        let rows = self
            .placements
            .get(first..first + names.len())
            .ok_or_else(|| invalid("incomplete Sierra placement map"))?;
        if !rows
            .iter()
            .zip(names)
            .all(|((target, s), &name)| s.name == name && self.squads.get(&s.index) == Some(target))
        {
            return Err(invalid("invalid Sierra placement map"));
        }
        Ok(rows)
    }
}

pub(super) fn spawn(n: &mut Syntax, prev: usize, row: (i16, &Squad)) -> usize {
    let (target, s) = row;
    if let Some((hard, common)) = captain(s) {
        let (branch, test) = heroic(n);
        let high = place(n, target + 1, hard);
        let low = place(n, target, &s.name);
        let grunts = place(n, target + 2, common);
        n.link(prev, branch);
        n.link(test, high);
        n.link(high, low);
        n.link(branch, grunts);
        grunts
    } else {
        let call = place(n, target, &s.name);
        n.link(prev, call);
        call
    }
}

pub(in super::super) fn append_grunt_camp(
    n: &mut Syntax,
    mut tail: usize,
    b: &Bindings<'_>,
) -> Result<usize> {
    let rows = b.camp_rows()?;
    for &row in &rows[..4] {
        tail = spawn(n, tail, row)
    }
    Ok(bonus(n, tail, &rows[4..6]))
}

pub(super) fn bonus(n: &mut Syntax, prev: usize, rows: &[(i16, &Squad)]) -> usize {
    let (branch, test) = heroic(n);
    let (begin, mut tail) = n.typed_call(0, "begin", 4);
    n.link(prev, branch);
    n.link(test, begin);
    for &row in rows {
        tail = spawn(n, tail, row);
    }
    branch
}

// The additional Grunts and the pair of snipers use distinct Heroic
// predicates. The Marine is placed on every difficulty before sleep 1.
pub(in super::super) fn append_path_a(
    n: &mut Syntax,
    prev: usize,
    b: &Bindings<'_>,
) -> Result<usize> {
    let rows = b.path_rows()?;
    let tail = spawn(n, prev, rows[0]);
    let tail = bonus(n, tail, &rows[1..2]);
    let tail = bonus(n, tail, &rows[2..4]);
    Ok(spawn(n, tail, rows[4]))
}

// The caller owns the volume wait, objective assignment and save.
pub(in super::super) fn append_path_a_upper(
    n: &mut Syntax,
    prev: usize,
    b: &Bindings<'_>,
) -> Result<usize> {
    let rows = b.path_rows()?;
    let tail = spawn(n, prev, rows[5]);
    let tail = spawn(n, tail, rows[6]);
    Ok(bonus(n, tail, &rows[7..]))
}

pub(super) fn population(
    n: &mut Syntax,
    b: &Bindings<'_>,
    index: usize,
    name: &str,
    limit: u32,
    at_least: bool,
) -> Result<usize> {
    let group = *b
        .groups
        .get(&index)
        .ok_or_else(|| invalid(format!("missing {name}")))?;
    let (opcode, op) = if at_least { (17, ">=") } else { (18, "<=") };
    let (test, args) = n.typed_call(opcode, op, 5);
    let (living, operand) = n.typed_call(326, "ai_living_count", 7);
    let token = n.token(name);
    let reference = n.push(19, 19, 9, token, 0x4000_0000 | group as u32);
    let max = n.push(7, 7, 9, u32::MAX, limit);
    n.link(args, living);
    n.link(operand, reference);
    n.link(living, max);
    Ok(test)
}

pub(super) fn control(n: &mut Syntax, name: &str, slot: u32, at: u32) -> usize {
    let (test, args) = n.typed_call(17, ">=", 5);
    let token = n.token(name);
    let variable = n.push(7, 7, 13, token, slot);
    let value = n.push(7, 7, 9, u32::MAX, at);
    n.link(args, variable);
    n.link(variable, value);
    test
}

pub(in super::super) fn append_grunt_reinforcements(
    n: &mut Syntax,
    prev: usize,
    b: &Bindings<'_>,
    slot: u32,
) -> Result<usize> {
    let rows = b.camp_rows()?;
    let (sleep, args) = n.typed_call(21, "sleep_until", 4);
    let (or, left) = n.typed_call(6, "or", 5);
    let four = control(n, "g_gc_obj_control", slot, 4);
    let (and, right) = n.typed_call(5, "and", 5);
    let low = population(n, b, 17, "gr_gc_covenant", 10, false)?;
    let one = control(n, "g_gc_obj_control", slot, 1);
    n.link(prev, sleep);
    n.link(args, or);
    n.link(left, four);
    n.link(four, and);
    n.link(right, low);
    n.link(low, one);
    let mut tail = sleep;
    for (group, label, threshold, spawn_rows) in [
        (18, "gr_gc_cov_infantry", 10, &rows[6..8]),
        (19, "gr_gc_jackals", 3, &rows[8..9]),
    ] {
        let (branch, head) = n.typed_call(2, "if", 4);
        let test = population(n, b, group, label, threshold, false)?;
        let (body, mut last) = n.typed_call(0, "begin", 4);
        n.link(tail, branch);
        n.link(head, test);
        n.link(test, body);
        for &row in spawn_rows {
            last = spawn(n, last, row)
        }
        tail = branch;
    }
    Ok(tail)
}

// No other script reads the three source locals. One saved quota is
// equivalent over the four candidates. Easy's zero limit never trips
// after the first increment, so it selects all four, as does Legendary.
pub(in super::super) fn append_grunt_jackals(
    n: &mut Syntax,
    tail: usize,
    b: &Bindings<'_>,
    globals: &mut Block,
) -> Result<usize> {
    let rows = b.camp_rows()?;
    let name = "g_gc_jackal_remaining";
    let slot = counter(n, globals, name, 4)?;
    let tail = difficulty_count(n, tail, name, slot, &[(1, "normal", 0), (2, "heroic", 2)]);
    Ok(random_wave(n, tail, name, slot, &rows[9..]))
}

pub(super) fn counter(n: &mut Syntax, globals: &mut Block, name: &str, initial: u32) -> Result<u32> {
    let at = globals.bytes.len();
    let slot = (at / 0x28) as u32;
    let init = n.push(7, 7, 9, u32::MAX, initial);
    globals.bytes.resize(at + 0x28, 0);
    name32(globals, at, name)?;
    globals
        .put_u16(at + 0x20, 7)
        .put_u32(at + 0x24, datum(init));
    Ok(slot)
}

pub(super) fn difficulty_count(
    n: &mut Syntax, mut tail: usize, name: &str, slot: u32, overrides: &[(u32, &str, u32)],
) -> usize {
    let token = n.token(name);
    for &(index, label, count) in overrides {
        let (branch, predicate) = n.typed_call(2, "if", 4);
        let (eq, args) = n.typed_call(13, "=", 5);
        let (difficulty, _) = n.typed_call(468, "game_difficulty_get", 44);
        let text = n.token(label);
        let mode = n.push(44, 44, 9, text, index);
        let (set, left) = n.typed_call(4, "set", 4);
        let target = n.push(u16::MAX, 7, 13, token, slot);
        let value = n.push(7, 7, 9, u32::MAX, count);
        n.link(tail, branch);
        n.link(predicate, eq);
        n.link(args, difficulty);
        n.link(difficulty, mode);
        n.link(eq, set);
        n.link(left, target);
        n.link(target, value);
        tail = branch;
    }
    tail
}

/// Shuffle all operands once and spend a shared quota in script order.
pub(super) fn random_wave(
    n: &mut Syntax, tail: usize, name: &str, slot: u32, rows: &[(i16, &Squad)],
) -> usize {
    let token = n.token(name);
    let (sleep, args) = n.typed_call(19, "sleep", 4);
    let delay = n.push(7, 7, 9, u32::MAX, 1);
    n.link(tail, sleep);
    n.link(args, delay);
    let (random, mut pick) = n.typed_call(1, "begin_random", 4);
    n.link(sleep, random);
    for &row in rows {
        let (branch, predicate) = n.typed_call(2, "if", 4);
        let (positive, args) = n.typed_call(15, ">", 5);
        let left = n.push(7, 7, 13, token, slot);
        let zero = n.push(7, 7, 9, u32::MAX, 0);
        let (body, head) = n.typed_call(0, "begin", 4);
        let choice = if row.1.condition == Condition::HeroicOrHigher {
            let (outer, test) = heroic(n);
            n.link(test, branch);
            outer
        } else {
            branch
        };
        n.link(pick, choice);
        n.link(predicate, positive);
        n.link(args, left);
        n.link(left, zero);
        n.link(positive, body);
        let placed = if PATH_B.contains(&row.1.name.as_str()) || path_b::split(row.1).is_some() {
            path_b::pick(n, head, row)
        } else {
            spawn(n, head, row)
        };
        let (set, lhs) = n.typed_call(4, "set", 4);
        let target = n.push(u16::MAX, 7, 13, token, slot);
        let (minus, operands) = n.typed_call(8, "-", 7);
        let remaining = n.push(7, 6, 13, token, slot);
        let one = n.push(6, 6, 9, u32::MAX, 1.0f32.to_bits());
        n.link(placed, set);
        n.link(lhs, target);
        n.link(target, minus);
        n.link(operands, remaining);
        n.link(remaining, one);
        pick = choice;
    }
    random
}
