//! The summit has one dormant placement thread. The control room waits on
//! its final assignment, including on difficulties without the third wave.
use super::super::{ActiveSlot, Converted, Opening, invalid, opening_threads::delay, squads};
use super::*;
use crate::scenario::Unmapped;
use fade::Syntax;
use h3_map::campaign::squads::{Summit, SummitAction, SummitGate, read_summit};
use std::collections::BTreeSet;
use tags::repo::TagKey;
use ziggurat::WAVE;

pub(super) const NAME: &str = "ziggurat_top_encounter";
const KILLS: [&str; 2] = ["kill_pure_forms_trig", "kill_final_pure_forms_trig"];

/// Install the summit only after all character and weapon keys have been
/// exported. Keep the scenario untouched if any binding fails.
pub fn schedule_summit<R: Read + Seek>(
    converted: &mut Converted,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    switches: &[Switch],
    slots: &[ActiveSlot],
    written: &BTreeSet<TagKey>,
) -> Result<()> {
    let plan = read_summit(map, mission, opening)?;
    let mut candidate = converted.clone();
    let climb = ziggurat::ascent(map, mission, &plan.program)?;
    let crash = crash_site(map, mission, &plan.program)?;
    let mut steps = Vec::new();
    for step in switches {
        let slot = slots
            .iter()
            .find(|s| s.zone == step.to)
            .ok_or_else(|| invalid("missing summit destination slots"))?;
        steps.push((step, &slot.geometry));
    }
    let doors = ascent::bind(&mut candidate.root, &climb, &steps)?;
    let room = (doors.len() == 2)
        .then(|| h3_map::campaign::squads::ControlRoom::read(map, mission, &plan.program))
        .transpose()?;
    let combined;
    let actors = if let Some(scene) = &room {
        combined = squads::merge(&plan.actors, &scene.actors)?;
        &combined
    } else {
        &plan.actors
    };
    let rows = squads::write_summit(&mut candidate, actors, written)?;
    let room = room
        .as_ref()
        .map(|r| control::Room::bind(&mut candidate, r, &rows, written))
        .transpose()?;
    link(
        &mut candidate.root,
        opening.script_pitch,
        &plan.program,
        &crash,
        &climb,
        &doors,
        Some(Encounter {
            plan: &plan,
            rows,
            room,
        }),
    )?;
    for why in plan.losses.into_iter().chain([
        "summit smart-point scoring and meteor effects use side-specific start pools without effects".into(),
        "summit task orders, dialogue, recycling and straggler scripts are unlinked".into(),
    ]){
        candidate.report.unmapped.push(Unmapped{key:candidate.key.clone(),why,dropped:false,count:1});
    }
    *converted = candidate;
    Ok(())
}

pub(super) struct Encounter<'a> {
    pub(super) plan: &'a Summit,
    pub(super) room: Option<control::Room>,
    pub(super) rows: squads::Bindings<'a>,
}

fn volume(
    n: &mut Syntax,
    tail: usize,
    names: &[&str],
    i: usize,
    index: usize,
    enable: bool,
) -> Result<usize> {
    let name = KILLS[i];
    if names.get(index) != Some(&name) {
        return Err(invalid(format!("missing summit volume {name}")));
    }
    let (op, h) = if enable {
        n.typed_call(29, "kill_volume_enable", 4)
    } else {
        n.typed_call(30, "kill_volume_disable", 4)
    };
    let token = n.token(name);
    let v = n.push(13, 13, 9, token, index as u32);
    n.link(tail, op);
    n.link(h, v);
    Ok(op)
}

fn below(n: &mut Syntax, operand: u32, name: &str, living: bool, limit: i16) -> usize {
    let (lt, h) = n.typed_call(16, "<", 5);
    let (count, args) = if living {
        n.typed_call(326, "ai_living_count", 7)
    } else {
        n.typed_call(330, "ai_nonswarm_count", 7)
    };
    let token = n.token(name);
    let group = n.push(19, 19, 9, token, operand);
    let value = n.push(7, 7, 9, u32::MAX, limit as u32);
    n.link(h, count);
    n.link(args, group);
    n.link(count, value);
    lt
}

impl Encounter<'_> {
    pub(super) fn disable(&self, n: &mut Syntax, mut tail: usize, names: &[&str]) -> Result<usize> {
        for (i, &v) in self.plan.disable.iter().enumerate() {
            tail = volume(n, tail, names, i, v, false)?;
        }
        Ok(tail)
    }
    pub(super) fn enable(&self, n: &mut Syntax, tail: usize, names: &[&str]) -> Result<usize> {
        volume(n, tail, names, 0, self.plan.disable[0], true)
    }
    fn group(&self, index: usize) -> Result<(u32, &str)> {
        let i = *self
            .rows
            .groups
            .get(&index)
            .ok_or_else(|| invalid("unlinked summit group"))?;
        let group = self
            .plan
            .actors
            .groups
            .get(i as usize)
            .ok_or_else(|| invalid("missing summit group"))?;
        Ok((0x4000_0000 | i as u32, &group.name))
    }
    fn wait(&self, n: &mut Syntax, tail: usize, g: &SummitGate) -> Result<usize> {
        let (wait, head) = n.typed_call(21, "sleep_until", 4);
        n.link(tail, wait);
        let (mut previous, mut root) = (head, None);
        if g.counts.len() > 1 {
            let (all, h) = n.typed_call(5, "and", 5);
            n.link(head, all);
            previous = h;
            root = Some(all);
        }
        for &(index, living, limit) in &g.counts {
            let (word, name) = self.group(index)?;
            let test = below(n, word, name, living, limit);
            n.link(previous, test);
            previous = test;
        }
        let period = n.push(7, 7, 9, u32::MAX, g.interval as u32);
        let timeout = n.push(8, 8, 9, u32::MAX, g.timeout);
        n.link(root.unwrap_or(previous), period);
        n.link(period, timeout);
        Ok(wait)
    }
    fn run(&self, n: &mut Syntax, mut tail: usize, run: usize) -> Result<usize> {
        use SummitAction::*;
        for action in &self.plan.runs[run] {
            tail = match action {
                Place(index, guarded) => {
                    let i = *self
                        .rows
                        .squads
                        .get(index)
                        .ok_or_else(|| invalid("unbound summit placement"))?;
                    let s = self.rows.placements[i as usize].1;
                    let place = squads::place_count(n, i, &s.name, (!guarded).then_some(1));
                    if *guarded {
                        // spawnme's one-tick point poll succeeds on the first
                        // try when adjacent pools are disjoint.
                        let poll = delay(n, tail, 1);
                        let (branch, h) = n.typed_call(2, "if", 4);
                        let empty = below(n, i as u32, &s.name, false, 1);
                        n.link(poll, branch);
                        n.link(h, empty);
                        n.link(empty, place);
                        branch
                    } else {
                        n.link(tail, place);
                        place
                    }
                }
                Pause(lo, hi) => {
                    let (sleep, h) = n.typed_call(19, "sleep", 4);
                    let (random, args) = n.typed_call(124, "random_range", 7);
                    let low = n.push(7, 7, 9, u32::MAX, *lo as u32);
                    let high = n.push(7, 7, 9, u32::MAX, *hi as u32);
                    n.link(tail, sleep);
                    n.link(h, random);
                    n.link(args, low);
                    n.link(low, high);
                    sleep
                }
                Wait(g) => self.wait(n, tail, g)?,
                Save => save(n, tail),
            }
        }
        Ok(tail)
    }
    pub(super) fn emit(&self, n: &mut Syntax, names: &[&str]) -> Result<usize> {
        let (begin, h) = n.typed_call(0, "begin", 4);
        let one = checkpoint::objective(n, h, WAVE, ascent::WAVE_SLOT, 1, false);
        let left = self.run(n, one, 0)?;
        let two = checkpoint::objective(n, left, WAVE, ascent::WAVE_SLOT, 2, false);
        let right = self.run(n, two, 1)?;
        let (branch, h) = n.typed_call(2, "if", 4);
        let (gt, test) = n.typed_call(15, ">", 5);
        let (difficulty, _) = n.typed_call(469, "game_difficulty_get_real", 44);
        let token = n.token("normal");
        let normal = n.push(44, 44, 9, token, 1);
        n.link(right, branch);
        n.link(h, gt);
        n.link(test, difficulty);
        n.link(difficulty, normal);
        let mut prev = gt;
        for run in [2, 3] {
            let (body, h) = n.typed_call(0, "begin", 4);
            n.link(prev, body);
            self.run(n, h, run)?;
            prev = body;
        }
        let clear = self.wait(n, branch, &self.plan.finish[0])?;
        let kill = volume(n, clear, names, 1, self.plan.kill_volume, true)?;
        let finish = self.wait(n, kill, &self.plan.finish[1])?;
        let (cleanup, h) = n.typed_call(296, "ai_kill_silent", 4);
        let (group, name) = self.group(1)?;
        let token = n.token(name);
        let all = n.push(19, 19, 9, token, group);
        n.link(finish, cleanup);
        n.link(h, all);
        checkpoint::objective(n, cleanup, WAVE, ascent::WAVE_SLOT, 7, false);
        Ok(begin)
    }
}
