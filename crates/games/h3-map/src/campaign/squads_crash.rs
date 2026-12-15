//! The Covenant's non-cinematic crash and the independent return switch.
//! The cinematic branch is checked for the same debris, glass and defenders.
use super::*;
use crate::campaign::{scripts::ZoneAction, transition::Switch};

#[path = "squads_crash_return.rs"]
mod return_waves;
pub use return_waves::{REINFORCEMENT, VOLUME};

/// Crash objects in `lockc02_start`: beam machines, tower glass, crater shield, sky scenery and the citadel door.
pub const NAMES: [&str; 9] = [
    "beam_diag_right",
    "beam_vert_right",
    "beam_vert_right_crater",
    "tower3_glass",
    "crater_shield",
    "debris_meteors",
    "high_charity",
    "cov_capital_ship",
    "citadel_entry_door01",
];
/// The Flood squads the crash places, in script order.
pub const WAVES: [&str; 3] = ["lock_c03_flood01", "lock_c03_flood02", "lock_c04_flood01"];
/// The editor folder of debris scenery both crash branches create.
pub const FOLDER: &str = "flood_chunks";
/// Zone trigger name that commits `set_cell_c_exit`.
pub const EXIT: &str = "zone_set:set_cell_c_exit";

/// The third tower crash in `lockc02_start` and the return waves after it.
pub struct Crash<'a> {
    /// The crash and return Flood squads.
    pub actors: Allies,
    /// Indices of [NAMES] in the scenario's object names.
    pub objects: [usize; 9],
    /// Scenery rows in the `flood_chunks` editor folder.
    pub chunks: Vec<usize>,
    /// The automatic switch from `set_cell_c_int02` to `set_cell_c_exit`.
    pub exit: Switch,
    /// Trigger volume row of `vol_lock_c04_exit`.
    pub exterior: usize,
    /// Body of the `cinematic_fade_to_gameplay` script.
    pub handoff: &'a Expr,
}

#[track_caller]
fn bad() -> Error {
    invalid(format!("unexpected third tower crash or return gate at {}", std::panic::Location::caller()))
}

fn check_exit<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    p: &Program,
    upper: &Expr,
) -> Result<Switch> {
    let route = p.mission_route(map, m)?;
    let exit = route.automatic_switch(m, 7, 8)?;
    let main = p.script("mission_citadel", "startup")?;
    let lock = p.script("lockc02_start", "dormant")?;
    let ([prep], [commit]) = (exit.prepare.as_slice(), exit.commit.as_slice()) else {
        return Err(bad());
    };
    if m.zones[7].name != "set_cell_c_int02"
        || m.zones[8].name != "set_cell_c_exit"
        || m.zone_members(6)? != exit.members
        || exit.retained() != 0xc0
        || (prep.volume, commit.volume) != (189, 165)
        || prep.teleport_vehicles
        || commit.teleport_vehicles
        || map.string_id(prep.name_id) != Some("begin_zone_set:set_cell_c_exit")
        || map.string_id(commit.name_id) != Some(EXIT)
    {
        return Err(bad());
    }
    for (i, id) in [prep.name_id, commit.name_id].into_iter().enumerate() {
        let mut seen = Vec::new();
        for (site, action) in &route.zones {
            if let ZoneAction::Enable { name_id, enabled } = action
                && *name_id == id
            {
                seen.push((site.script, site.call.id, *enabled));
            }
        }
        if seen
            != [
                (lock, upper.arg(46 + i)?.id, true),
                (main, p.scripts[main].root.arg(40 + i)?.id, false),
            ]
        {
            return Err(bad());
        }
    }
    Ok(exit)
}

fn effects<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    upper: &Expr,
    film: &Expr,
    skip: &Expr,
) -> Result<([usize; 9], Vec<usize>)> {
    let sc = fields(&m.scenario.root);
    let rows = sc.block("object_names")?;
    let mut objects = [0; 9];
    for (i, name) in NAMES.into_iter().enumerate() {
        let mut entries = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.text("name").as_deref() == Some(name));
        let (Some((id, row)), None) = (entries.next(), entries.next()) else {
            return Err(bad());
        };
        let scenery = matches!(i, 3 | 5..=7);
        let list = sc.block(if scenery { "scenery" } else { "machines" })?;
        let r = fields(
            list.get(number(row, "placement_index")? as usize)
                .ok_or_else(bad)?,
        );
        if row.enum_name("type") != Some(if scenery { "scenery" } else { "machine" })
            || r.int("name_index")? != id as i64
            || (r.u32("placement_flags")? & 1 != 0) != matches!(i, 5..=7)
        {
            return Err(bad());
        }
        objects[i] = id;
    }
    for (e, i) in [
        (upper.arg(25)?, 0),
        (upper.arg(26)?, 1),
        (upper.arg(27)?, 2),
        (skip.arg(5)?, 4),
    ] {
        if !e.builtin("device_set_power")
            || !object(e.arg(0)?, NAMES[i], objects[i])
            || !literal(e.arg(1)?, 0)
        {
            return Err(bad());
        }
    }
    for (at, i, op) in [
        (2, 8, "object_create"),
        (43, 4, "object_destroy"),
        (44, 5, "object_create"),
        (51, 6, "object_create"),
        (52, 7, "object_destroy"),
    ] {
        let e = upper.arg(at)?;
        if !e.builtin(op) || !object(e.arg(0)?, NAMES[i], objects[i]) {
            return Err(bad());
        }
    }
    let folder = skip.arg(3)?.arg(0)?;
    let Kind::Literal(raw) = folder.kind else {
        return Err(bad());
    };
    let folders = sc.block("editor_folders")?;
    if folders
        .get(raw as usize)
        .and_then(|r| r.text("name"))
        .as_deref()
        != Some(FOLDER)
        || folders
            .iter()
            .any(|r| r.int("parent_folder_index") == Some(raw as i64))
    {
        return Err(bad());
    }
    for (branch, at) in [(film, 15), (skip, 3)] {
        let create = branch.arg(at)?;
        let glass = branch.arg(at + 1)?;
        if !create.builtin("object_create_folder")
            || create.arg(0)?.kind != folder.kind
            || !create.arg(0)?.named(FOLDER)
            || !glass.builtin("object_set_region_state")
            || !object(glass.arg(0)?, NAMES[3], objects[3])
            || !matches!(glass.arg(1)?.kind,Kind::Literal(sid) if map.string_id(sid)==Some("window"))
            || !glass.arg(2)?.named("destroyed")
            || !literal(glass.arg(2)?, 0x4ffff)
        {
            return Err(bad());
        }
    }
    let mut chunks = Vec::new();
    for kind in [
        "scenery",
        "bipeds",
        "vehicles",
        "equipment",
        "weapons",
        "machines",
        "controls",
        "giants",
        "crates",
        "effect_scenery",
        "sound_scenery",
    ] {
        for (i, r) in sc.block(kind)?.iter().enumerate() {
            if r.int("editor_folder_index") != Some(raw as i64) {
                continue;
            }
            if kind != "scenery"
                || r.int("name_index") != Some(-1)
                || r.int("origin_bsp_index") != Some(7)
                || r.int("placement_flags") != Some(1)
            {
                return Err(bad());
            }
            chunks.push(i);
        }
    }
    if chunks.len() != 6 {
        return Err(bad());
    }
    Ok((objects, chunks))
}

fn waves<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    upper: &Expr,
    film: &Expr,
    skip: &Expr,
) -> Result<Allies> {
    let expected = WAVES[..2]
        .iter()
        .map(|&n| (n, Condition::Always))
        .collect::<Vec<_>>();
    let mut calls = checked_placements(&skip.args, &expected)?;
    let other = checked_placements(&film.args, &expected)?;
    for i in 0..2 {
        let discard = upper.arg(63 + i)?;
        if calls[i].0 != other[i].0
            || !skip.arg(1 + i)?.builtin("ai_place")
            || !film.arg(17 + i)?.builtin("ai_place")
            || !discard.builtin("ai_disposable")
            || discard.arg(0)?.kind != skip.arg(1 + i)?.arg(0)?.kind
            || !matches!(discard.arg(1)?.kind,Kind::Literal(v) if v>>24==1)
        {
            return Err(bad());
        }
    }
    calls.extend(checked_placements(
        std::slice::from_ref(upper.arg(66)?),
        &[(WAVES[2], Condition::Always)],
    )?);
    let empty = Some((calls[0].0, 0));
    let actors = read_calls_with_empty(map, m, &m.zone_members(7)?, calls, false, empty)?;
    let test = upper.arg(59)?;
    let either = test.arg(0)?;
    let down = either.arg(0)?;
    let depleted = either.arg(1)?;
    let obj = depleted.arg(0)?.arg(0)?;
    let Kind::Literal(raw) = obj.kind else {
        return Err(bad());
    };
    let id = raw as u16 as usize;
    let sc = fields(&m.scenario.root);
    let lift = down.arg(0)?.arg(0)?;
    let names = sc.block("object_names")?;
    if !test.builtin("sleep_until")
        || test.args.len() != 1
        || !either.builtin("or")
        || either.args.len() != 2
        || !down.builtin("<")
        || !down.arg(0)?.builtin("device_get_position")
        || !lift.named(third::DEVICES[0])
        || !matches!(lift.kind,Kind::Literal(raw) if names.get((raw>>16) as usize).and_then(|r|r.text("name")).as_deref()==Some(third::DEVICES[0]))
        || !literal(down.arg(1)?, 1f32.to_bits())
        || !depleted.builtin("<=")
        || depleted.arg(1)?.short() != Some(0)
        || !depleted.arg(0)?.builtin("ai_nonswarm_count")
        || raw >> 16 != 0xbfff
        || !obj.named("lock_c03_flood_obj")
        || map.string_id(fields(sc.block("ai_objectives")?.get(id).ok_or_else(bad)?).u32("name")?)
            != Some("lock_c03_flood_obj")
        || !upper.arg(61)?.builtin("sleep_until")
        || upper.arg(61)?.arg(1)?.short() != Some(5)
        || !upper.arg(61)?.arg(0)?.builtin("volume_test_players")
        || upper.arg(61)?.arg(0)?.arg(0)?.kind != upper.arg(0)?.arg(0)?.arg(0)?.kind
        || !upper.arg(65)?.builtin("game_save")
    {
        return Err(bad());
    }
    for (i, r) in sc.block("squads")?.iter().enumerate() {
        if (r.int("initial_objective_index") == Some(id as i64))
            != actors.squads[..2].iter().any(|s| s.index == i)
        {
            return Err(bad());
        }
    }
    let expected: &[&[(i16, usize, &str)]] = &[
        &[(0, 4, "flood_carrier"), (3, 3, "flood_infection")],
        &[
            (2, 5, "flood_combat_human"),
            (1, 4, "floodcombat_brute"),
            (1, 2, "floodcombat_elite"),
        ],
        &[
            (3, 3, "flood_infection"),
            (1, 3, "floodcombat_brute"),
            (2, 4, "floodcombat_elite"),
        ],
    ];
    for (i, s) in actors.squads.iter().enumerate() {
        if s.task != -1 || s.fireteams.len() != expected[i].len() {
            return Err(bad());
        }
        for (t, &(count, starts, role)) in s.fireteams.iter().zip(expected[i]) {
            if t.count != count
                || t.starts.len() != starts
                || t.loadout
                    .character
                    .as_ref()
                    .and_then(|p| p.path.rsplit('\\').next())
                    != Some(role)
                || t.starts
                    .iter()
                    .any(|v| v.bsp != if i == 2 { 6 } else { 7 } || v.loadout.character.is_some())
            {
                return Err(bad());
            }
        }
    }
    Ok(actors)
}

/// Reads and checks the crash, its objects, waves and exit switch.
pub fn read<'a, R: Read + Seek>(map: &H3Map<R>, m: &Mission, p: &'a Program) -> Result<Crash<'a>> {
    let root = |name: &str| -> Result<&'a Expr> { Ok(&p.scripts[p.script(name, "static")?].root) };
    let upper = &p.scripts[p.script("lockc02_start", "dormant")?].root;
    let guard = upper.arg(32)?;
    let film = guard.arg(1)?;
    let skip = guard.arg(2)?;
    let cleanup = root("100lb_hc_crash_cleanup")?;
    let black = root("cinematic_fade_to_black")?;
    let handoff = root("cinematic_fade_to_gameplay")?;
    let next = &p.scripts[p.script("objective_3_set", "dormant")?].root;
    let sleep = |e: &Expr, n: i16| {
        e.builtin("sleep") && matches!(e.args.as_slice(),[v] if v.short()==Some(n))
    };
    let call = |name: &str| p.script(name, "static").map(Kind::Call);
    if map.header().name != "100_citadel"
        || upper.arg(29)?.kind != call("cinematic_fade_to_black")?
        || !guard.builtin("if")
        || guard.args.len() != 3
        || !guard.arg(0)?.named("g_play_cinematics")
        || !matches!(guard.arg(0)?.kind, Kind::Global(_))
        || !film.builtin("begin")
        || film.args.len() != 19
        || !film.arg(5)?.builtin("if")
        || film.arg(5)?.arg(0)?.kind != call("cinematic_skip_start")?
        || film.arg(5)?.arg(1)?.arg(1)?.kind != call("100lb_hc_crash")?
        || !skip.builtin("begin")
        || skip.args.len() != 6
        || upper.arg(33)?.kind != call("100lb_hc_crash_cleanup")?
        || cleanup.args.len() != 1
        || !cleanup.arg(0)?.builtin("cinematic_scripting_clean_up")
        || upper.arg(34)?.kind != call("cinematic_fade_to_gameplay")?
        || !sleep(black.arg(8)?, 10)
        || !sleep(black.arg(11)?, 5)
        || !black.arg(12)?.builtin("fade_out")
        || !black.arg(12)?.args.iter().take(3).all(|e| literal(e, 0))
        || black.arg(12)?.arg(3)?.short() != Some(30)
        || !sleep(black.arg(13)?, 30)
        || !sleep(black.arg(22)?, 1)
        || !handoff.arg(32)?.builtin("game_save")
        || !upper
            .arg(53)?
            .wakes(p.script("objective_3_set", "dormant")?)
        || !sleep(next.arg(0)?, 30)
        || !next.arg(3)?.builtin("objectives_show_up_to")
        || !literal(next.arg(3)?.arg(0)?, 2)
        || !upper.arg(57)?.builtin("game_save_immediate")
        || !sleep(upper.arg(58)?, 90)
    {
        return Err(bad());
    }
    let exit = check_exit(map, m, p, upper)?;
    let (objects, chunks) = effects(map, m, upper, film, skip)?;
    let mut actors = waves(map, m, upper, film, skip)?;
    // Keep the original team number on the active infection starts.
    // A zero-count carrier pool must not enter H2's single quota.
    actors.squads[0].fireteams.remove(0);
    let exterior = return_waves::append(map, m, p, upper, &mut actors)?;
    Ok(Crash {
        exterior,
        actors,
        objects,
        chunks,
        exit,
        handoff,
    })
}
