//! Hangar A aircraft, separate payload quotas, and independent
//! readiness, casualty and return gates.
use super::super::{
    BSP, BSPS, Converted, FourCC, Game, Opening, invalid,
    opening_threads::{action, call, commits_installed, table},
    points, squads,
};
use super::*;
use fade::Syntax;
use h3_map::campaign::squads::{
    Group,
    ark_transport::{UNIT, hunters::CARGO},
    hangar::{self as source, *},
};
use std::collections::BTreeSet;
use tags::repo::TagKey;

const THREAD: u32 = 8;
const IDLE: u32 = 9;
const FLIGHT: u32 = 10;
const SIGNALS: [&str; 4] = [READY, RELEASE, LOSING, DONE];

mod waves;

fn bad() -> crate::Error {
    invalid("unlinked Crow's Nest Hangar A aircraft or cargo")
}

/// Link the attack only when the exact three-section route, character
/// graph, weapons and Phantom have all been exported.
pub fn schedule_hangar<R: Read + Seek>(
    dst: &mut Converted,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    written: &BTreeSet<TagKey>,
) -> Result<()> {
    let p = Program::read(&mission.scenario.root)?;
    let plan = command_center(map, mission, &p)?;
    let rows = table(&dst.root, 0x130, 14)?;
    if opening.zone_index != 0
        || opening.members != mission.zone_members(0)?
        || plan.hangar.return_path.switch.members != plan.switch.members
        || table(&dst.root, BSPS, BSP)?.len() != 3 * BSP
        || !commits_installed(rows, plan.switch.commit.iter().map(|v| v.volume))
        || !super::hangar::linked(rows, &plan.hangar)
    {
        return Err(bad());
    }
    let mut candidate = dst.clone();
    let bound = bind(
        &mut candidate,
        source::read(map, mission, &p, &plan.hangar)?,
        written,
    )?;
    link(
        &mut candidate.root,
        &p,
        opening.script_pitch,
        &plan,
        Reach::Hangar,
        Some(&bound),
    )?;
    *dst = candidate;
    Ok(())
}

pub(super) struct Link {
    ground: Vec<(i16, String)>,
    assault: u32,
    reinforcements: u32,
    covenant: u32,
    ships: [i16; PILOTS.len()],
    cargo: [(i16, u32); RIDERS.len()],
    commands: [Vec<Cue>; PATH.len()],
}

fn bind(dst: &mut Converted, mut src: Attack, written: &BTreeSet<TagKey>) -> Result<Link> {
    // Each mixed cargo gets one child of its own original parent. Loading
    // the parent would also pick up actors from earlier flights.
    let mut split = [None; RIDERS.len()];
    let mut next = src
        .actors
        .groups
        .iter()
        .map(|g| g.index)
        .max()
        .ok_or_else(bad)?
        + 1;
    for (i, &(id, _)) in RIDERS.iter().enumerate() {
        let Some((name, _)) = squads::hangar_split(id) else {
            continue;
        };
        let s = src
            .actors
            .squads
            .iter_mut()
            .find(|s| s.index == RIDERS[i].0)
            .ok_or_else(bad)?;
        if s.fireteams.len() != 2 || s.parent != if id == 178 { 2 } else { 4 } {
            return Err(bad());
        }
        src.actors.groups.push(Group {
            index: next,
            name: name.into(),
            parent: s.parent,
            objective: -1,
        });
        s.parent = i16::try_from(next).map_err(|_| bad())?;
        split[i] = Some(next);
        next += 1;
    }
    let rows = squads::write_hangar(dst, &src.actors, written)?;
    let group = |i| {
        rows.groups
            .get(&i)
            .map(|&v| 0x4000_0000 | v as u32)
            .ok_or_else(bad)
    };
    let ground = rows
        .placements
        .iter()
        .take(5)
        .map(|(row, s)| (*row, s.name.clone()))
        .collect();
    let mut ships = [0; PILOTS.len()];
    for i in 0..PILOTS.len() {
        let (row, slot) = rows
            .starting_location((PILOTS[i].0, 0, 0))
            .ok_or_else(bad)?;
        if slot != 0 {
            return Err(bad());
        }
        ships[i] = row;
    }
    let mut cargo = [(0, 0); RIDERS.len()];
    for i in 0..RIDERS.len() {
        let base = *rows.squads.get(&RIDERS[i].0).ok_or_else(bad)?;
        cargo[i] = (
            base,
            match split[i] {
                Some(id) => group(id)?,
                None => base as u32,
            },
        );
    }
    if dst.root.fixups.iter().any(|f| f.offset == 0x228) {
        return Err(bad());
    }
    points::append(
        &mut dst.root,
        [
            (SET[0], 2, src.points[0].iter().collect()),
            (SET[1], 2, src.points[1].iter().collect()),
        ],
    )?;
    let key = crate::structure::key(Game::Halo3.prefix(), FourCC(*b"vehi"), UNIT);
    let id = dst.refs.id(&key);
    let masks = CARGO
        .into_iter()
        .map(|(_, mask)| {
            let mut row = Block::zeroed(8);
            row.tag_id(0, id).put_u32(4, mask);
            row
        })
        .collect();
    crate::scenario::put_block(&mut dst.root, 0x228, 8, masks);
    Ok(Link {
        ground,
        assault: group(0)?,
        reinforcements: group(4)?,
        covenant: group(2)?,
        ships,
        cargo,
        commands: src.commands,
    })
}

fn atom(n: &mut Syntax, ty: u16, name: &str, value: u32) -> usize {
    let token = n.token(name);
    n.push(ty, ty, 9, token, value)
}
fn assign(n: &mut Syntax, tail: usize, i: usize, on: bool) -> usize {
    let token = n.token(SIGNALS[i]);
    let dst = n.push(u16::MAX, 5, 13, token, 4 + i as u32);
    let val = n.push(5, 5, 9, u32::MAX, u32::from(on));
    action(n, tail, 4, "set", &[dst, val])
}
fn wait(n: &mut Syntax, tail: usize, i: usize) -> usize {
    let token = n.token(SIGNALS[i]);
    let flag = n.push(5, 5, 13, token, 4 + i as u32);
    action(n, tail, 21, "sleep_until", &[flag])
}
fn point(n: &mut Syntax, set: usize, i: usize) -> usize {
    atom(
        n,
        28,
        &format!("{}/p{i}", SET[set]),
        (((set + 1) as u32) << 16) | i as u32,
    )
}
fn place(n: &mut Syntax, tail: usize, id: i16, name: &str) -> usize {
    let stmt = squads::place_count(n, id, name, None);
    n.link(tail, stmt);
    stmt
}

impl Link {
    pub(super) fn launch(&self, n: &mut Syntax, mut tail: usize) -> usize {
        for (id, name) in &self.ground {
            tail = place(n, tail, *id, name);
        }
        fade::wake(n, tail, ATTACK, THREAD)
    }
    fn pilot(&self, n: &mut Syntax, i: usize) -> usize {
        atom(
            n,
            19,
            &format!("{}/pilot", PILOTS[i].1),
            0xc000_0000 | ((self.ships[i] as u32) << 16),
        )
    }
    fn vehicle(&self, n: &mut Syntax, i: usize) -> usize {
        let pilot = self.pilot(n, i);
        call(
            n,
            340,
            "ai_vehicle_get_from_starting_location",
            50,
            &[pilot],
        )
    }
    fn run(&self, n: &mut Syntax, tail: usize, i: usize, idle: bool) -> usize {
        let who = if !idle && i == 0 {
            atom(n, 19, PILOTS[i].1, self.ships[i] as u32)
        } else {
            self.pilot(n, i)
        };
        let cmd = if idle {
            atom(n, 21, WAIT, IDLE)
        } else {
            atom(n, 21, PATH[i], FLIGHT + i as u32)
        };
        action(n, tail, 365, "cs_run_command_script", &[who, cmd])
    }
    fn power(&self, n: &mut Syntax, tail: usize, i: usize, on: bool) -> usize {
        let obj = self.vehicle(n, i);
        let val = n.push(5, 5, 9, u32::MAX, u32::from(on));
        action(n, tail, 64, "object_set_phantom_power", &[obj, val])
    }
    fn unload(&self, n: &mut Syntax, tail: usize, i: usize, mask: usize) -> usize {
        let obj = self.vehicle(n, i);
        let seat = atom(n, 12, CARGO[mask].0, 0x10000 | mask as u32);
        action(n, tail, 233, "vehicle_unload", &[obj, seat])
    }
    fn deliver(&self, n: &mut Syntax, tail: usize, i: usize, j: usize) -> usize {
        let (base, target) = self.cargo[j];
        let mut tail = place(n, tail, base, RIDERS[j].1);
        let group_name = if let Some((group, second)) = squads::hangar_split(RIDERS[j].0) {
            tail = place(n, tail, base + 1, second);
            group
        } else {
            RIDERS[j].1
        };
        let obj = self.vehicle(n, i);
        let seat = atom(n, 12, CARGO[0].0, 0x10000);
        let ai = atom(n, 19, group_name, target);
        let actors = call(n, 331, "ai_actors", 31, &[ai]);
        let load = action(n, tail, 232, "vehicle_load_magic", &[obj, seat, actors]);
        let pause = delay(n, load, 1);
        if j < 2 {
            return self.unload(n, pause, i, 0);
        }
        let mut tail = self.power(n, pause, i, true);
        for (k, t) in [15, 15, 60, 60].into_iter().enumerate() {
            let drop = self.unload(n, tail, i, k + 1);
            tail = delay(n, drop, t);
        }
        self.power(n, tail, i, false)
    }
    fn command(&self, n: &mut Syntax, i: usize) -> usize {
        use Cue::*;
        let (start, mut tail) = n.typed_call(0, "begin", 4);
        for &cue in &self.commands[i] {
            tail = match cue {
                Enable => {
                    let yes = n.push(5, 5, 9, u32::MAX, 1);
                    action(n, tail, 448, "cs_enable_pathfinding_failsafe", &[yes])
                }
                Speed(v) => {
                    let speed = n.push(6, 6, 9, u32::MAX, v.to_bits());
                    action(n, tail, 406, "cs_vehicle_speed", &[speed])
                }
                To(s, j, r) | By(s, j, r) => {
                    let (op, name) = if matches!(cue, To(..)) {
                        (378, "cs_fly_to")
                    } else {
                        (382, "cs_fly_by")
                    };
                    let pt = point(n, s, j);
                    if let Some(r) = r {
                        let radius = n.push(6, 6, 9, u32::MAX, r.to_bits());
                        action(n, tail, op + 1, name, &[pt, radius])
                    } else {
                        action(n, tail, op, name, &[pt])
                    }
                }
                Face(s, j, k) => {
                    let pt = point(n, s, j);
                    let facing = point(n, s, k);
                    action(n, tail, 380, "cs_fly_to_and_face", &[pt, facing])
                }
                Power(b) => self.power(n, tail, i, b),
                Delay(t) => delay(n, tail, t),
                Dump(j) => self.deliver(n, tail, i, j),
                Trickle(j) => self.deliver(n, tail, i, j),
                DifficultyDrops => self.difficulty_drops(n, tail),
                Losing => assign(n, tail, 2, true),
                Hold => wait(n, tail, 1),
                Ready => assign(n, tail, 0, true),
                Release => assign(n, tail, 1, true),
                Erase => {
                    let ai = atom(n, 19, PILOTS[i].1, self.ships[i] as u32);
                    action(n, tail, 297, "ai_erase", &[ai])
                }
            };
        }
        start
    }
    pub(super) fn append(
        &self,
        n: &mut Syntax,
        globals: &mut Block,
        names: &[&str],
        h: &Hangar,
        defs: &mut Vec<(&'static str, u16, usize)>,
    ) -> Result<()> {
        if globals.bytes.len() != 4 * 0x28 || defs.len() + 1 != THREAD as usize {
            return Err(bad());
        }
        for name in SIGNALS {
            let at = globals.bytes.len();
            globals.bytes.resize(at + 0x28, 0);
            name32(globals, at, name)?;
            let no = n.push(5, 5, 9, u32::MAX, 0);
            globals
                .put_u16(at + 0x20, 5)
                .put_u32(at + 0x24, fade::datum(no));
        }
        let (start, head) = n.typed_call(0, "begin", 4);
        let init = place(n, head, self.ships[0], PILOTS[0].1);
        let inner = place(n, init, self.ships[1], PILOTS[1].1);
        let pause = delay(n, inner, 1);
        let idle = self.run(n, pause, 0, true);
        let idle = self.run(n, idle, 1, true);
        let door = checkpoint::volume_wait(n, idle, names, POSITION_VOLUMES[0], &h.positions[0])?;
        let on = self.power(n, door, 0, true);
        let depart = self.run(n, on, 0, false);
        let grace = delay(n, depart, 15);
        let ready = wait(n, grace, 0);
        let reset = assign(n, ready, 0, false);
        let saved = save(n, reset);
        let group = atom(n, 19, ASSAULT, self.assault);
        let count = call(n, 326, "ai_living_count", 7, &[group]);
        let one = n.push(7, 7, 9, u32::MAX, 1);
        let empty = call(n, 16, "<", 5, &[count, one]);
        let name = n.token(POSITION);
        let pos = n.push(7, 7, 13, name, super::hangar::POS);
        let one = n.push(7, 7, 9, u32::MAX, 1);
        let advanced = call(n, 15, ">", 5, &[pos, one]);
        let either = call(n, 6, "or", 5, &[empty, advanced]);
        let ticks = n.push(7, 7, 9, u32::MAX, 5);
        let gate = action(n, saved, 21, "sleep_until", &[either, ticks]);
        let fly = self.run(n, gate, 1, false);
        let outer = place(n, fly, self.ships[2], PILOTS[2].1);
        let fly = self.run(n, outer, 2, false);
        let ready = wait(n, fly, 0);
        self.finish(n, ready, h);
        defs.push((ATTACK, 1, start));
        let (idle, head) = n.typed_call(0, "begin", 4);
        action(n, head, 20, "sleep_forever", &[]);
        defs.push((WAIT, 5, idle));
        for (i, name) in PATH.into_iter().enumerate() {
            defs.push((name, 5, self.command(n, i)));
        }
        waves::return_scripts(n, names, h, defs)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) use tests::check;
