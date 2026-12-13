//! Lower a transfer of already placed actors to ordinary HS globals. Each
//! participating H2 row is placed at most once. Its members die or are
//! erased together with the original squad, so no actor handles need to
//! survive a checkpoint and no native squad has to be renamed or moved.
use super::*;
use fade::Syntax;

struct Cohort {
    target: i16,
    name: String,
    factory: bool,
    variable: String,
    slot: u32,
}

pub(in super::super) struct Combat<'a> {
    transfer: Vec<Cohort>,
    lake_group: i16,
    rows: &'a [(i16, &'a Squad)],
}

fn living(n: &mut Syntax, name: &str, operand: u32, ty: u16) -> usize {
    let (count, args) = n.typed_call(326, "ai_living_count", ty);
    let name = n.token(name);
    let ai = n.push(19, 19, 9, name, operand);
    n.link(args, ai);
    count
}

fn wait(n: &mut Syntax, prev: usize, test: usize) -> usize {
    let (sleep, head) = n.typed_call(21, "sleep_until", 4);
    let interval = n.push(7, 7, 9, u32::MAX, 1);
    n.link(prev, sleep);
    n.link(head, test);
    n.link(test, interval);
    sleep
}

fn progress(n: &mut Syntax, name: &str, slot: u32, at: u32) -> usize {
    let (test, args) = n.typed_call(17, ">=", 5);
    let token = n.token(name);
    let control = n.push(7, 7, 13, token, slot);
    let threshold = n.push(7, 7, 9, u32::MAX, at);
    n.link(args, control);
    n.link(control, threshold);
    test
}

impl<'a> Combat<'a> {
    pub(super) fn new(
        bindings: &'a squads::Bindings<'a>,
        members: BTreeSet<usize>,
        first: usize,
    ) -> Self {
        let mut transfer = Vec::new();
        for &(base, s) in &bindings.placements {
            if !members.contains(&s.index) {
                continue;
            }
            let teams = if squads::split_floodgate(s) {
                s.fireteams.len()
            } else {
                1
            };
            for i in 0..teams {
                let target = base + i as i16;
                transfer.push(Cohort {
                    target,
                    name: squads::floodgate_name(s, i),
                    factory: s.objective == 8,
                    variable: format!("la_transfer_{target}"),
                    slot: 0,
                });
            }
        }
        Self {
            transfer,
            lake_group: bindings.groups[&33],
            rows: &bindings.placements[first..],
        }
    }

    pub(in super::super) fn globals(&mut self, n: &mut Syntax, globals: &mut Block) -> Result<()> {
        for cohort in &mut self.transfer {
            let at = globals.bytes.len();
            let init = n.push(5, 5, 9, u32::MAX, 0);
            globals.bytes.resize(at + 0x28, 0);
            name32(globals, at, &cohort.variable)?;
            globals
                .put_u16(at + 0x20, 5)
                .put_u32(at + 0x24, fade::datum(init));
            cohort.slot = (at / 0x28) as u32;
        }
        Ok(())
    }

    fn assign(&self, n: &mut Syntax, mut prev: usize) -> usize {
        for c in &self.transfer {
            let (set, args) = n.typed_call(4, "set", 4);
            let token = n.token(&c.variable);
            let variable = n.push(u16::MAX, 5, 13, token, c.slot);
            let (test, compare) = n.typed_call(15, ">", 5);
            let count = living(n, &c.name, c.target as u32, 7);
            let zero = n.push(7, 7, 9, u32::MAX, 0);
            n.link(prev, set);
            n.link(args, variable);
            n.link(variable, test);
            n.link(compare, count);
            n.link(count, zero);
            prev = set;
        }
        prev
    }

    // Counts follow the current live squad members, not the population at
    // assignment. The H2 arithmetic special form takes real arguments.
    fn at_most(&self, n: &mut Syntax, lake: bool, limit: f32) -> usize {
        let (test, compare) = n.typed_call(18, "<=", 5);
        let (sum, mut tail) = n.typed_call(7, "+", 6);
        n.link(compare, sum);
        if lake {
            let local = living(n, "gr_la_combat", 0x4000_0000 | self.lake_group as u32, 6);
            n.link(tail, local);
            tail = local;
        }
        for c in self.transfer.iter().filter(|c| lake || c.factory) {
            let (branch, args) = n.typed_call(2, "if", 6);
            let token = n.token(&c.variable);
            let moved = n.push(5, 5, 13, token, c.slot);
            let current = living(n, &c.name, c.target as u32, 6);
            let zero = n.push(6, 6, 9, u32::MAX, 0);
            let (yes, no) = if lake {
                (current, zero)
            } else {
                (zero, current)
            };
            n.link(tail, branch);
            n.link(args, moved);
            n.link(moved, yes);
            n.link(yes, no);
            tail = branch;
        }
        let limit = n.push(6, 6, 9, u32::MAX, limit.to_bits());
        n.link(sum, limit);
        test
    }

    pub(super) fn factory(&self, n: &mut Syntax, prev: usize, slot: u32) -> Result<()> {
        let (and, args) = n.typed_call(5, "and", 5);
        let active = progress(n, factory_arm::FB_CONTROL, slot, 4);
        let count = self.at_most(n, false, 4.);
        n.link(args, active);
        n.link(active, count);
        let gate = wait(n, prev, and);
        let tail = squads::append_selected(n, gate, &self.rows[..2])?;
        let count = self.at_most(n, false, 1.);
        let gate = wait(n, tail, count);
        squads::append_selected(n, gate, &self.rows[2..5])?;
        Ok(())
    }

    pub(in super::super) fn lakebed(
        &self,
        n: &mut Syntax,
        scripts: &mut Block,
        prev: usize,
        slot: u32,
    ) -> Result<usize> {
        let prev = self.assign(n, prev);
        let (begin, mut tail) = n.typed_call(0, "begin", 4);
        for (&row, at) in self.rows[5..].iter().zip([1, 2, 4]) {
            let active = progress(n, factory_arm::LA_CONTROL, slot, at);
            tail = wait(n, tail, active);
            let count = self.at_most(n, true, 6.);
            tail = wait(n, tail, count);
            tail = super::place_teams(n, tail, row)?;
        }
        let name = "sc_la_combat_spawn";
        let index = factory_arm::dormant(scripts, name, begin)?;
        Ok(fade::wake(n, prev, name, index))
    }
}
