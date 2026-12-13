//! Grunt Camp ground squads and their two independently woken spawn runs.
use super::super::fade::{Syntax, datum};
use super::*;
use h3_map::campaign::squads::GRUNT_CAMP as NAMES;

pub(super) fn camp(s: &Squad) -> bool {
    NAMES.contains(&s.name.as_str())
}

pub(super) fn captain(s: &Squad) -> Option<(&'static str, &'static str)> {
    match s.name.as_str() {
        "sq_gc_cov_01" => Some(("sq_gc_cov_01_heroic", "sq_gc_cov_01_grunts")),
        "sq_gc_cov_03" => Some(("sq_gc_cov_03_heroic", "sq_gc_cov_03_grunts")),
        "sq_gc_cov_rein_01" => Some(("sq_gc_cov_rein_01_heroic", "sq_gc_cov_rein_01_grunts")),
        _ => None,
    }
}

pub(super) fn rows(s: &Squad) -> Vec<(&str, &[Fireteam], u16)> {
    if let Some((high, common)) = captain(s) {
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
    let Some(first) = squads.iter().position(camp) else {
        return Ok(squads.len());
    };
    let tail = &squads[first..];
    if tail.len() != NAMES.len() {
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
    Ok(first)
}

/// Extend a verified Jungle Walk selection without changing its assigned indices.
pub fn combine_grunt_camp(opening: &Allies, camp: &Allies) -> Result<Allies> {
    jungle::validate(&opening.squads)?;
    let all = merge(opening, camp)?;
    if prefix(&all.squads)? != opening.squads.len() || camp.squads.is_empty() {
        return Err(invalid("missing Grunt Camp squads"));
    }
    dependencies(&all)?;
    Ok(all)
}

impl Bindings<'_> {
    pub(super) fn jungle_len(&self) -> usize {
        self.placements
            .iter()
            .position(|(_, s)| camp(s))
            .unwrap_or(self.placements.len())
    }

    /// Whether the entire camp subtree has been installed.
    pub fn has_grunt_camp(&self) -> bool {
        self.placements.len() - self.jungle_len() == NAMES.len()
    }

    fn camp_rows(&self) -> Result<&[(i16, &Squad)]> {
        let rows = &self.placements[self.jungle_len()..];
        if rows.len() != NAMES.len()
            || !rows.iter().zip(NAMES).all(|((target, s), name)| {
                s.name == name && self.squads.get(&s.index) == Some(target)
            })
        {
            return Err(invalid("incomplete Grunt Camp placement map"));
        }
        Ok(rows)
    }
}

fn spawn(n: &mut Syntax, prev: usize, row: (i16, &Squad)) -> usize {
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
    let (branch, test) = heroic(n);
    let (begin, head) = n.typed_call(0, "begin", 4);
    n.link(tail, branch);
    n.link(test, begin);
    let prev = spawn(n, head, rows[4]);
    spawn(n, prev, rows[5]);
    Ok(branch)
}

fn at_most(
    n: &mut Syntax,
    b: &Bindings<'_>,
    index: usize,
    name: &str,
    limit: u32,
) -> Result<usize> {
    let group = *b
        .groups
        .get(&index)
        .ok_or_else(|| invalid(format!("missing {name}")))?;
    let (test, args) = n.typed_call(18, "<=", 5);
    let (living, operand) = n.typed_call(326, "ai_living_count", 7);
    let token = n.token(name);
    let reference = n.push(19, 19, 9, token, 0x4000_0000 | group as u32);
    let max = n.push(7, 7, 9, u32::MAX, limit);
    n.link(args, living);
    n.link(operand, reference);
    n.link(living, max);
    Ok(test)
}

fn control(n: &mut Syntax, slot: u32, at: u32) -> usize {
    let (test, args) = n.typed_call(17, ">=", 5);
    let token = n.token("g_gc_obj_control");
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
    let four = control(n, slot, 4);
    let (and, right) = n.typed_call(5, "and", 5);
    let low = at_most(n, b, 17, "gr_gc_covenant", 10)?;
    let one = control(n, slot, 1);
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
        let test = at_most(n, b, group, label, threshold)?;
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
    mut tail: usize,
    b: &Bindings<'_>,
    globals: &mut Block,
) -> Result<usize> {
    let rows = b.camp_rows()?;
    let name = "g_gc_jackal_remaining";
    let at = globals.bytes.len();
    let slot = (at / 0x28) as u32;
    let init = n.push(7, 7, 9, u32::MAX, 4);
    globals.bytes.resize(at + 0x28, 0);
    name32(globals, at, name)?;
    globals
        .put_u16(at + 0x20, 7)
        .put_u32(at + 0x24, datum(init));
    let token = n.token(name);
    for (index, label, count) in [(1, "normal", 0), (2, "heroic", 2)] {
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
    let (sleep, args) = n.typed_call(19, "sleep", 4);
    let delay = n.push(7, 7, 9, u32::MAX, 1);
    n.link(tail, sleep);
    n.link(args, delay);
    let (random, mut pick) = n.typed_call(1, "begin_random", 4);
    n.link(sleep, random);
    for &row in &rows[9..] {
        let (branch, predicate) = n.typed_call(2, "if", 4);
        let (positive, args) = n.typed_call(15, ">", 5);
        let left = n.push(7, 7, 13, token, slot);
        let zero = n.push(7, 7, 9, u32::MAX, 0);
        let (body, head) = n.typed_call(0, "begin", 4);
        n.link(pick, branch);
        n.link(predicate, positive);
        n.link(args, left);
        n.link(left, zero);
        n.link(positive, body);
        let placed = spawn(n, head, row);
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
        pick = branch;
    }
    Ok(random)
}
