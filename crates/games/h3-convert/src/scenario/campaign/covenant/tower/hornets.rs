//! A pilot script targets the current command actor. A player's seat
//! check instead follows the vehicle attached to its original squad start.
use super::super::super::points;
use super::*;
use crate::scenario::{FourCC, Game, put_block};
use h3_map::campaign::transition::{AIRCRAFT, HORNET_COMMANDS, Hornets};

pub(super) const SPAWN: &str = "spawn_air_forces";
pub(super) const FLIGHT: &str = "cellb_start";
const LOAD: &str = "cell_b_hornet_loadup";
const FIRST_COMMAND: u32 = 12;
const MAPPINGS: u32 = 0x228;
const SEAT: &str = "hornet_d";
const SETS: [&str; 2] = ["beach_pts", "cell_b_pts"];

pub(super) struct Link<'a> {
    source: Hornets<'a>,
    // Source and destination squad, destination starting location.
    aircraft: [(usize, u32, u32); 5],
    allies: u32,
    water: std::ops::Range<usize>,
}

pub(super) fn bind<'a>(
    dst: &mut Converted,
    source: Hornets<'a>,
    bindings: &squads::Bindings<'_>,
    slots: &[ActiveSlot],
) -> Result<Link<'a>> {
    let bad = || invalid("missing Hornet start, command point or driver mapping");
    let mut aircraft = [(0, 0, 0); 5];
    for (i, s) in source.actors.squads.iter().enumerate() {
        let (squad, location) = bindings
            .starting_location((s.index, 0, 0))
            .ok_or_else(bad)?;
        if location != 0 || squad < 0 || s.name != AIRCRAFT[i] {
            return Err(bad());
        }
        aircraft[i] = (
            s.index,
            squad as u32,
            0xc0000000 | ((squad as u32) << 16) | location as u32,
        );
    }
    let allies = bindings
        .groups
        .get(&0)
        .copied()
        .filter(|_| {
            source
                .actors
                .groups
                .iter()
                .any(|g| g.index == 0 && g.name == "all_allies")
        })
        .ok_or_else(bad)?;
    let first = slots.iter().position(|s| s.zone == 5).ok_or_else(bad)?;
    let home = |i: usize| {
        slots
            .iter()
            .position(|s| s.zone == 2 && s.full.get(i) == Some(&true))
            .map(|i| i as u16)
            .ok_or_else(bad)
    };
    points::append(
        &mut dst.root,
        [
            (SETS[0], home(0)?, source.points[0].iter().collect()),
            (SETS[1], home(1)?, source.points[1].iter().collect()),
        ],
    )?;
    if dst.root.fixups.iter().any(|f| f.offset == MAPPINGS) {
        return Err(bad());
    }
    let key = crate::structure::key(
        Game::Halo3.prefix(),
        FourCC(*b"vehi"),
        r"objects\vehicles\hornet\hornet",
    );
    let mut row = Block::zeroed(8);
    row.tag_id(0, dst.refs.id(&key)).put_u32(4, 1);
    put_block(&mut dst.root, MAPPINGS, 8, vec![row]);
    Ok(Link {
        source,
        aircraft,
        allies: 0x4000_0000 | allies as u32,
        water: first..slots.len(),
    })
}

impl Link<'_> {
    fn ai(&self, raw: u32, name: &str) -> Option<u32> {
        if raw == 0x4000_0000 && name == "all_allies" {
            return Some(self.allies);
        }
        for (i, &(index, squad, location)) in self.aircraft.iter().enumerate() {
            if raw == (0x2000_0000 | index as u32) && name == AIRCRAFT[i] {
                return Some(squad);
            }
            if raw == (0x8000_0000 | ((index as u32) << 16))
                && name == format!("{}/driver01", AIRCRAFT[i])
            {
                return Some(location);
            }
        }
        None
    }

    // Lower only the operations in these checked source threads. Keep
    // branches and nested waits intact, including the two co-op checks.
    fn emit(&self, n: &mut Syntax, e: &Expr, ty: u16) -> Result<usize> {
        let name = e.name.as_deref().unwrap_or("");
        let bad = || {
            invalid(format!(
                "unsupported Hornet operand {name} ({}, {ty}) at {:?}",
                e.ty, e.id
            ))
        };
        match e.kind {
            Kind::Script(_) if ty == 21 => {
                let i = HORNET_COMMANDS
                    .iter()
                    .position(|&label| label == name)
                    .ok_or_else(bad)?;
                return Ok(atom(n, 21, 21, name, FIRST_COMMAND + i as u32));
            }
            Kind::External(_) if ty == 19 && name == "ai_current_actor" => {
                // H2 external 0x31e addresses the actor context word at
                // 0x502428, distinct from the encounter at 0x50242c.
                let t = n.token(name);
                return Ok(n.push(19, 19, 13, t, 0x831e));
            }
            Kind::Literal(v) => {
                let value = match (e.ty, ty) {
                    ("boolean", 5) if v >> 24 <= 1 => v >> 24,
                    ("real", 6) if f32::from_bits(v).is_finite() => v,
                    ("short", 7) => v >> 16,
                    ("long", 8) => v,
                    ("ai", 19) => self.ai(v, name).ok_or_else(bad)?,
                    ("trigger_volume", 13)
                        if matches!(
                            (name, v >> 16),
                            ("vol_cell_b_start", 15)
                                | ("vol_cell_b_objectives", 75)
                                | ("vol_cell_b_hornet_pickup", 129)
                        ) =>
                    {
                        v >> 16
                    }
                    ("point_reference", 28) => {
                        let (set, label) = name.split_once('/').ok_or_else(bad)?;
                        let i = SETS.iter().position(|&x| x == set).ok_or_else(bad)?;
                        let j = self.source.points[i]
                            .iter()
                            .position(|p| p.name == label)
                            .ok_or_else(bad)?;
                        ((i as u32 + 1) << 16) | j as u32
                    }
                    ("unit_seat_mapping", 12) if v == u32::MAX && name.is_empty() => {
                        // The all-seat mask has a real, empty symbol.
                        let t = n.token("");
                        return Ok(n.push(12, 12, 9, t, u32::MAX));
                    }
                    ("unit_seat_mapping", 12) if name == SEAT && v == 0x10029 => 0x10000,
                    ("string_id" | "unit_seat_mapping", 11)
                        if name == SEAT && matches!(v, 0x10029 | 0x19ad) =>
                    {
                        let i = atom(n, 11, 11, name, 0);
                        n.0.string_id((i * 20 + 16) as u32, name);
                        return Ok(i);
                    }
                    _ => return Err(bad()),
                };
                return Ok(atom(n, ty, ty, name, value));
            }
            Kind::Builtin => (),
            _ => return Err(bad()),
        }
        if name == "game_insertion_point_get" && e.args.is_empty() && ty == 7 {
            // The continuous campaign always starts at insertion zero.
            return Ok(atom(n, 7, 7, "", 0));
        }
        if name == "game_coop_player_count" && e.args.is_empty() && ty == 8 {
            let players = call(n, 28, "players", 31, &[]);
            return Ok(call(n, 38, "list_count", 8, &[players]));
        }
        if matches!(name, "volume_test_players" | "volume_test_players_all")
            && ty == 5
            && e.args.len() == 1
        {
            let id = self.emit(n, &e.args[0], 13)?;
            let players = call(n, 28, "players", 31, &[]);
            let (op, name) = if name == "volume_test_players" {
                (33, "volume_test_objects")
            } else {
                (34, "volume_test_objects_all")
            };
            return Ok(call(n, op, name, 5, &[id, players]));
        }
        if name == "begin" && ty == 4 {
            let mut args = Vec::new();
            for (i, arg) in e.args.iter().enumerate() {
                // The solo spawn branch also starts the Pelican escort.
                // Those four statements have no Hornet operands.
                if e.id == self.source.spawn.args[4].args[1].id && i >= 3 {
                    break;
                }
                // H3's task condition has no equivalent in the H2 squad
                // rows. Keep its explicit vehicle re-entry orders below.
                if arg.name.as_deref() == Some("ai_set_task_condition") {
                    continue;
                }
                args.push(self.emit(n, arg, 4)?);
            }
            return Ok(call(n, 0, name, 4, &args));
        }
        let (op, inputs): (u16, &[u16]) = match (name, ty, e.args.len()) {
            ("if", 4, 2) => (2, &[5, 4]),
            ("or", 5, 2) => (6, &[5, 5]),
            ("or", 5, 4) => (6, &[5, 5, 5, 5]),
            ("and", 5, 2) => (5, &[5, 5]),
            ("=", 5, 2) => match e.args[0].ty {
                "boolean" => (13, &[5, 5]),
                "short" => (13, &[7, 7]),
                "long" => (13, &[8, 8]),
                _ => return Err(bad()),
            },
            (">=", 5, 2) => (17, &[8, 8]),
            ("<=", 5, 2) => (18, &[6, 6]),
            ("sleep", 4, 1) => (19, &[7]),
            ("sleep_until", 4, 1) => (21, &[5]),
            ("sleep_until", 4, 2) => (21, &[5, 7]),
            ("players", 31, 0) => (28, &[]),
            ("volume_test_object", 5, 2) => (32, &[13, 50]),
            ("object_get_health", 6, 1) => (69, &[50]),
            ("vehicle_test_seat_list", 5, 3) => (223, &[52, 11, 31]),
            ("vehicle_unload", 4, 2) => (233, &[50, 12]),
            ("ai_place", 4, 1) => (290, &[19]),
            ("ai_vehicle_get", 50..=52, 1) => (339, &[19]),
            ("ai_vehicle_get_from_starting_location", 50..=52, 1) => (340, &[19]),
            ("ai_vehicle_reserve_seat", 4, 3) => (341, &[52, 11, 5]),
            ("ai_vehicle_reserve", 4, 2) => (342, &[52, 5]),
            ("ai_vehicle_enter", 4, 3) => (343, &[19, 51, 12]),
            ("ai_enter_squad_vehicles", 4, 1) => (347, &[19]),
            ("cs_run_command_script", 4, 2) => (365, &[19, 21]),
            ("cs_fly_to", 4, 2) => (379, &[28, 6]),
            ("cs_fly_by", 4, 2) => (383, &[28, 6]),
            ("cs_face", 4, 2) => (398, &[5, 28]),
            ("cs_pause", 4, 1) => (402, &[6]),
            ("cs_enable_pathfinding_failsafe", 4, 1) => (448, &[5]),
            ("game_is_cooperative", 5, 0) => (569, &[]),
            ("game_save", 4, 0) => (588, &[]),
            _ => return Err(bad()),
        };
        let args = e
            .args
            .iter()
            .zip(inputs)
            .map(|(a, &t)| self.emit(n, a, t))
            .collect::<Result<Vec<_>>>()?;
        Ok(call(n, op, name, ty, &args))
    }

    pub(super) fn append(&self, n: &mut Syntax, scripts: &mut Block) -> Result<()> {
        if scripts.bytes.len() != 9 * 0x28 {
            return Err(invalid("unexpected Hornet script base"));
        }
        let p = &self.source;
        let mut spawn = Thread::new(n);
        for i in [0, 1, 2, 3, 4, 5, 10, 21, 26, 35, 36] {
            let action = self.emit(spawn.n, &p.spawn.args[i], 4)?;
            spawn.add(action)
        }
        let spawn = spawn.root;
        let mut flight = Thread::new(n);
        let seat = self.emit(flight.n, &p.flight.args[0], 4)?;
        flight.add(seat);
        flight.wake(LOAD, 11);
        for i in [20, 29] {
            let action = self.emit(flight.n, &p.flight.args[i], 4)?;
            flight.add(action)
        }
        flight.active(self.water.clone());
        for i in [38, 39] {
            let action = self.emit(flight.n, &p.flight.args[i], 4)?;
            flight.add(action)
        }
        let flight = flight.root;
        let load = self.emit(n, p.load, 4)?;
        let mut definitions = vec![(SPAWN, 1, spawn), (FLIGHT, 1, flight), (LOAD, 1, load)];
        for (name, source) in HORNET_COMMANDS.into_iter().zip(p.commands) {
            definitions.push((name, 5, self.emit(n, source, 4)?))
        }
        append_scripts(scripts, definitions)
    }
}
