//! Crow's Nest. The initial pilot signals readiness on departure. The
//! second pair fly concurrently, with the outer ship unloading first.
use super::*;
use crate::campaign::scripts::{
    Program,
    crows_nest::{HANGAR, Hangar, POSITION, POSITION_VOLUMES},
};

/// The dormant Phantom attack script woken by Hangar A.
pub const ATTACK: &str = "020_04_covenant_phantom_attack";
/// The idle command script (`sleep_forever`) that holds the first two pilots.
pub const WAIT: &str = "peaceful_flyer";
/// The flight command scripts of the five Phantoms, in [PILOTS] order.
pub const PATH: [&str; 5] = [
    "020_04_phantominitpath",
    "020_04_phantom01path",
    "020_04_phantom01_5path",
    "020_04_phantom02path",
    "020_04_phantom03path",
];
/// The two point sets the Phantoms fly through.
pub const SET: [&str; 2] = ["hangar_a_phantom_path_a", "hangar_a_phantom_path_b"];
/// The boolean a pilot sets as it departs, which the attack waits on.
pub const READY: &str = "phantom_ready";
/// The boolean the `020_04_phantom01_5path` pilot sets and the `020_04_phantom01path` pilot holds on.
pub const RELEASE: &str = "hangar_a_perf_hack";
/// The squad group whose living count gates the `020_04_phantom01path` and `020_04_phantom01_5path` runs.
pub const ASSAULT: &str = "hangar_a_cov_assaulting";
/// The boolean the `020_04_phantom02path` pilot sets as it leaves.
pub const LOSING: &str = "covenant_losing";
/// The boolean the attack sets when the battle ends.
pub const DONE: &str = "hangar_a_done";
/// The squad group whose living count gates the `020_04_phantom02path` run.
pub const REINFORCEMENTS: &str = "hangar_a_cov_reinforcements";
/// The Hangar A Covenant group whose living count ends the battle.
pub const COVENANT: &str = "hangar_a_cov";
/// Squad index and name of each Phantom pilot's squad, in [PATH] order.
pub const PILOTS: [(usize, &str); 5] = [
    (1, "hangar_a_cov_init_phantom"),
    (7, "hangar_a_cov_phantom01"),
    (166, "hangar_a_cov_phantom01_5"),
    (146, "hangar_a_cov_phantom02"),
    (168, "hangar_a_cov_phantom03"),
];
/// Squad index and name of each squad the Phantoms drop.
pub const RIDERS: [(usize, &str); 10] = [
    (8, "hangar_a_cov_phantom01_drop_a"),
    (9, "hangar_a_cov_phantom01_drop_b"),
    (118, "hangar_a_cov_init_phantom_drop"),
    (10, "hangar_a_cov_phantom02_drop_a"),
    (11, "hangar_a_cov_phantom02_drop_b"),
    (12, "hangar_a_cov_phantom03_drop_a"),
    (13, "hangar_a_cov_phantom03_drop_b"),
    (167, "hangar_a_phantom04_legend_a"),
    (178, "hangar_a_phantom04_legend_c"),
    (177, "hangar_a_phantom04_legend_b"),
];
const GROUND: [(usize, &str); 5] = [
    (2, "hangar_a_cov_init_top01"),
    (3, "hangar_a_cov_init_left"),
    (4, "hangar_a_cov_init_right"),
    (6, "hangar_a_cov_init_bottom_right"),
    (5, "hangar_a_cov_init_bottom_left"),
];

/// The `020_04_covenant_phantom_attack` battle: its squads, flight points and each Phantom's commands.
pub struct Attack {
    /// The pilots, riders and ground squads the battle places.
    pub actors: Allies,
    /// The points of [SET], in the same order.
    pub points: [Vec<CommandPoint>; 2],
    /// Each Phantom's flight commands, in [PATH] order.
    pub commands: [Vec<Cue>; 5],
}

/// Only cues with a matching H2 operation. Distances and delays are
/// literals from the corresponding source calls, including explicit zeroes.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Cue {
    /// `cs_enable_pathfinding_failsafe` on.
    Enable,
    /// `cs_vehicle_speed` with this scale.
    Speed(f32),
    /// `cs_fly_to` a point (set, point, optional tolerance).
    To(usize, usize, Option<f32>),
    /// `cs_fly_by` a point (set, point, optional tolerance).
    By(usize, usize, Option<f32>),
    /// `cs_fly_to_and_face` (set, point to fly to, point to face).
    Face(usize, usize, usize),
    /// `object_set_phantom_power` on the pilot's Phantom.
    Power(bool),
    /// `sleep` for this many ticks.
    Delay(i16),
    /// `ai_dump_via_phantom` of the [RIDERS] squad at this index.
    Dump(usize),
    /// `ai_trickle_via_phantom` of the [RIDERS] squad at this index.
    Trickle(usize),
    /// The difficulty-dependent drops of `020_04_phantom02path`.
    DifficultyDrops,
    /// Sets [LOSING].
    Losing,
    /// Waits for [RELEASE].
    Hold,
    /// Sets [RELEASE].
    Release,
    /// Sets [READY].
    Ready,
    /// `ai_erase` of the pilot's squad.
    Erase,
}

fn bad() -> Error {
    invalid("unexpected Hangar A Phantom attack, aircraft route or troop drop")
}

// These editor rows select no point set, activity or script. Actual
// flight commands come from cs_run_command_script on the separate thread.
pub(super) fn inactive(row: &Struct) -> Result<bool> {
    let pts = fields(row).block("points")?;
    Ok(row.int("point_set_index") == Some(-1)
        && row.int("vehicle_type_index") == Some(0)
        && row.int("activity") == Some(0)
        && row.int("patrol_mode") == Some(1)
        && pts.len() == 2
        && pts.iter().enumerate().all(|(i, p)| {
            p.int("point_index") == Some(i as i64)
                && p.int("command_script_index") == Some(-1)
                && p.int("activity") == Some(0)
                && p.int("flags") == Some(0)
        }))
}

fn points(m: &Mission, index: usize) -> Result<Vec<CommandPoint>> {
    let [d] = fields(&m.scenario.root).block("scripting_data")? else {
        return Err(bad());
    };
    let set = fields(d).block("point_sets")?.get(index).ok_or_else(bad)?;
    let rows = fields(set).block("points")?;
    if name(set, "name")? != SET[index]
        || set.int("bsp_index") != Some(2)
        || set.int("manual_reference_frame_index") != Some(-1)
        || set.int("flags") != Some(0)
        || rows.len() != 5
    {
        return Err(bad());
    }
    rows.iter()
        .enumerate()
        .map(|(i, r)| {
            let label = format!("p{i}");
            let bsp = [[2, 8, 8, 2, 2], [8, 8, 8, 2, 2]][index][i];
            if name(r, "name")? != label
                || r.int("reference_frame_index") != Some(-1)
                || r.int("bsp_index") != Some(bsp)
            {
                return Err(bad());
            }
            Ok(CommandPoint {
                name: label,
                position: finite(r, "position")?,
                facing: finite(r, "facing_direction")?,
            })
        })
        .collect()
}

fn actor(e: &Expr, (i, name): (usize, &str), pilot: bool) -> bool {
    matches!(e.ty, "ai" | "object")
        && if pilot {
            e.named(&format!("{name}/pilot"))
                && e.kind == Kind::Literal(0x8000_0000 | ((i as u32) << 16))
        } else {
            e.named(name) && e.kind == Kind::Literal(0x2000_0000 | i as u32)
        }
}
fn boolean(e: &Expr, on: bool) -> bool {
    e.kind == Kind::Literal(if on { 0x01ff_ffff } else { 0x00ff_ffff })
}
fn global(p: &Program, e: &Expr, name: &str) -> bool {
    matches!(e.kind,Kind::Global(i) if e.named(name)&&p.globals.get(i).is_some_and(|g|g.name==name&&boolean(&g.root,false)))
}
fn power(e: &Expr, ship: usize, on: bool) -> bool {
    e.builtin("object_set_phantom_power")
        && matches!(e.args.as_slice(),[v,b] if boolean(b,on)
        && v.builtin("ai_vehicle_get_from_starting_location") && matches!(v.args.as_slice(),[a] if actor(a,PILOTS[ship],true)))
}
fn sleep(e: &Expr, t: i16) -> bool {
    e.builtin("sleep") && matches!(e.args.as_slice(),[a] if a.short()==Some(t))
}
fn point(e: &Expr, s: usize, i: usize) -> bool {
    e.named(&format!("{}/p{i}", SET[s])) && e.kind == Kind::Literal(((s as u32) << 16) | i as u32)
}

#[path = "squads_hangar_wave.rs"]
mod wave;
use wave::{continuation, difficulty, drops};

fn flights(
    p: &Program,
    ship: usize,
    calls: &mut Vec<(usize, Condition, TagId)>,
) -> Result<Vec<Cue>> {
    use Cue::*;
    let cmd = &p.scripts[p.script(PATH[ship], "command_script")?].root.args;
    let mut route = Vec::new();
    let debug = match ship {
        3 => "phantom 02 unload",
        4 => "phantom 03 unload",
        _ => "phantom 01 unload",
    };
    // Music and the debug print carry no aircraft command.
    let mut cursor=cmd.iter().filter(|e| {
        !(ship==3 && e.builtin("if") && matches!(e.args.as_slice(),[test,body] if difficulty(test,false)
            && body.builtin("begin") && matches!(body.args.as_slice(),[music,flag] if music.builtin("sound_looping_set_alternate")
                && flag.builtin("set") && flag.args.first().is_some_and(|g|g.named("g_music_020_05"))))
          || ship==4 && (e.builtin("sound_looping_set_alternate")
              || e.builtin("set") && e.args.first().is_some_and(|g|g.named("g_music_020_05")))
          || ship==1 && e.builtin("set") && matches!(e.args.as_slice(),[var,b] if var.named("g_music_020_04")&&boolean(b,true))
          || e.builtin("if") && matches!(e.args.as_slice(),[flag,print] if flag.named("debug")&&print.builtin("print")&&matches!(print.args.as_slice(),[msg] if msg.named(debug))))
    });
    let mut check = |cue: Option<Cue>| -> Result<()> {
        let e = cursor.next().ok_or_else(bad)?;
        let Some(cue) = cue else {
            // An object physics toggle on the pilot has no H2 command.
            // Scripts 379 and 381 both name the pilot of 01.
            if !e.builtin("object_set_physics")
                || !matches!(e.args.as_slice(),[a,b] if actor(a,PILOTS[if ship==3 {3} else {ship.min(1)}],true)&&boolean(b,false))
            {
                return Err(bad());
            }
            return Ok(());
        };
        let ok = match cue {
            Enable => {
                e.builtin("cs_enable_pathfinding_failsafe")
                    && matches!(e.args.as_slice(),[b] if boolean(b,true))
            }
            Speed(v) => {
                e.builtin("cs_vehicle_speed")
                    && matches!(e.args.as_slice(),[r] if r.kind==Kind::Literal(v.to_bits()))
            }
            To(s, i, r) | By(s, i, r) => {
                e.builtin(if matches!(cue, To(..)) {
                    "cs_fly_to"
                } else {
                    "cs_fly_by"
                }) && point(e.arg(0)?, s, i)
                    && match r {
                        Some(r) => {
                            e.args.len() == 2 && e.args[1].kind == Kind::Literal(r.to_bits())
                        }
                        None => e.args.len() == 1,
                    }
            }
            Face(s, i, j) => {
                e.builtin("cs_fly_to_and_face")
                    && matches!(e.args.as_slice(),[a,b] if point(a,s,i)&&point(b,s,j))
            }
            Power(b) => power(e, ship, b),
            Delay(t) => sleep(e, t),
            DifficultyDrops => {
                drops(p, e, calls)?;
                true
            }
            Losing => {
                e.builtin("set")
                    && matches!(e.args.as_slice(),[a,v] if global(p,a,LOSING)&&boolean(v,true))
            }
            Dump(i) | Trickle(i) => {
                let helper = if matches!(cue, Dump(_)) {
                    "ai_dump_via_phantom"
                } else {
                    "ai_trickle_via_phantom"
                };
                calls.push((
                    RIDERS[i].0,
                    if ship == 4 {
                        Condition::HeroicOrHigher
                    } else {
                        Condition::Always
                    },
                    e.id,
                ));
                e.kind == Kind::Call(p.script(helper, "static")?)
                    && matches!(e.args.as_slice(),[a,b] if actor(a,PILOTS[ship],true)&&actor(b,RIDERS[i],false))
            }
            Ready | Release => {
                e.builtin("set")
                    && matches!(e.args.as_slice(),[a,b] if global(p,a,if cue==Ready {READY}else{RELEASE})&&boolean(b,true))
            }
            Hold => {
                e.builtin("sleep_until")
                    && matches!(e.args.as_slice(),[eq] if eq.builtin("=")&&matches!(eq.args.as_slice(),[a,b] if global(p,a,RELEASE)&&boolean(b,true)))
            }
            Erase => {
                e.builtin("ai_erase")
                    && matches!(e.args.as_slice(),[a] if actor(a,PILOTS[ship],false))
            }
        };
        if !ok {
            return Err(invalid(format!(
                "unexpected {} {cue:?} at {:?}",
                PATH[ship], e.id
            )));
        }
        route.push(cue);
        Ok(())
    };
    check(Some(Enable))?;
    if ship == 0 {
        check(Some(Speed(0.9)))?;
    } else {
        for cue in [
            Speed(1.),
            To(0, 2, Some(10.)),
            Speed(0.8),
            By(0, 1, Some(10.)),
        ] {
            check(Some(cue))?;
        }
        check(Some(Speed(0.6)))?;
        check(Some(To(
            0,
            match ship {
                1 => 4,
                2 => 3,
                _ => 0,
            },
            Some(2.),
        )))?;
        check(Some(Power(true)))?;
        if ship == 2 {
            for cue in [Dump(0), Delay(90), Dump(1), Delay(90)] {
                check(Some(cue))?;
            }
        } else if ship == 1 {
            check(Some(Hold))?;
            check(Some(Trickle(2)))?;
        } else if ship == 3 {
            check(Some(DifficultyDrops))?;
        } else {
            for cue in [Trickle(7), Delay(90), Trickle(8), Delay(90), Trickle(9)] {
                check(Some(cue))?;
            }
        }
        check(Some(Power(false)))?;
        if ship != 2 {
            check(Some(Delay(30)))?;
        }
        check(Some(Speed(0.8)))?;
    }
    check(Some(Face(1, 4, 3)))?;
    check(None)?;
    if ship == 2 {
        check(Some(Release))?;
    }
    check(Some(Face(1, 0, 3)))?;
    if ship != 2 {
        check(Some(Ready))?;
    }
    if ship == 3 {
        check(Some(Losing))?;
    }
    check(Some(Speed(1.)))?;
    check(Some(By(1, 1, None)))?;
    check(Some(To(1, 2, (ship == 0).then_some(0.))))?;
    check(Some(Erase))?;
    if cursor.next().is_some() {
        return Err(bad());
    }
    Ok(route)
}

fn helpers(m: &Mission, p: &Program, vehicle: TagId) -> Result<()> {
    let cmd = &p.scripts[p.script("ai_trickle_via_phantom", "static")?]
        .root
        .args;
    ark_transport::hunters::trickle(m, cmd, vehicle)?;
    let [place, load, pause, unload] = p.scripts[p.script("ai_dump_via_phantom", "static")?]
        .root
        .args
        .as_slice()
    else {
        return Err(bad());
    };
    if !builtin(place, "ai_place", "void", 1)
        || place.arg(0)?.kind != Kind::Parameter(1)
        || !builtin(load, "vehicle_load_magic", "void", 3)
        || !builtin(load.arg(2)?, "ai_actors", "object_list", 1)
        || load.arg(2)?.arg(0)?.kind != Kind::Parameter(1)
        || !sleep(pause, 1)
        || !builtin(unload, "vehicle_unload", "void", 2)
    {
        return Err(bad());
    }
    for e in [load, unload] {
        let ship = e.arg(0)?;
        if !builtin(ship, "ai_vehicle_get_from_starting_location", "object", 1)
            || ship.arg(0)?.kind != Kind::Parameter(0)
            || !e.arg(1)?.named("phantom_pc")
            || e.arg(1)?.kind != cmd[1].arg(1)?.kind
        {
            return Err(bad());
        }
    }
    Ok(())
}

fn gates(p: &Program, b: &[Expr], hangar: &Hangar) -> Result<()> {
    let [idle] = p.scripts[p.script(WAIT, "command_script")?]
        .root
        .args
        .as_slice()
    else {
        return Err(bad());
    };
    if !idle.builtin("sleep_forever") || !idle.args.is_empty() || !sleep(&b[11], 1) {
        return Err(bad());
    }
    for (i, ship, pilot, script) in [
        (13, 0, true, WAIT),
        (14, 1, true, WAIT),
        (17, 0, false, PATH[0]),
        (23, 1, true, PATH[1]),
        (27, 2, true, PATH[2]),
    ] {
        let j = p.script(script, "command_script")?;
        if !b[i].builtin("cs_run_command_script")
            || !matches!(b[i].args.as_slice(),[who,s] if actor(who,PILOTS[ship],pilot)&&s.kind==Kind::Script(j))
        {
            return Err(bad());
        }
    }
    let gate = &hangar.positions[0];
    let test = b[15].arg(0)?;
    let either = b[22].arg(0)?;
    let lt = either.arg(0)?;
    let count = lt.arg(0)?;
    let gt = either.arg(1)?;
    if gate.interval != 5
        || gate.volume != 3
        || !builtin(&b[15], "sleep_until", "void", 2)
        || !builtin(test, "volume_test_players", "boolean", 1)
        || !test.arg(0)?.named(POSITION_VOLUMES[0])
        || test.arg(0)?.kind != Kind::Literal(0x3ffff)
        || b[15].arg(1)?.short() != Some(5)
        || !power(&b[16], 0, true)
        || !sleep(&b[18], 15)
        || ![19, 29].into_iter().all(|i| {
            b[i].builtin("sleep_until") && matches!(b[i].args.as_slice(),[a] if global(p,a,READY))
        })
        || !b[20].builtin("set")
        || !matches!(b[20].args.as_slice(),[a,v] if global(p,a,READY)&&boolean(v,false))
        || !b[21].builtin("game_save")
        || !b[21].args.is_empty()
        || !builtin(&b[22], "sleep_until", "void", 2)
        || b[22].arg(1)?.short() != Some(5)
        || !builtin(either, "or", "boolean", 2)
        || !builtin(lt, "<", "boolean", 2)
        || lt.arg(1)?.short() != Some(1)
        || !builtin(count, "ai_living_count", "short", 1)
        || !count.arg(0)?.named(ASSAULT)
        || count.arg(0)?.kind != Kind::Literal(0x4000_0000)
        || !builtin(gt, ">", "boolean", 2)
        || gt.arg(1)?.short() != Some(1)
        || !gt.arg(0)?.named(POSITION)
        || !matches!(gt.arg(0)?.kind,Kind::Global(i) if p.globals.get(i).is_some_and(|g|g.name==POSITION))
    {
        return Err(bad());
    }
    Ok(())
}

/// Resolve all actors before accepting either living-count branch.
pub fn read<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    p: &Program,
    hangar: &Hangar,
) -> Result<Attack> {
    let h = &p.scripts[p.script(HANGAR, "dormant")?].root.args;
    let attack = p.script(ATTACK, "dormant")?;
    let b = &p.scripts[attack].root.args;
    if map.header().name != "020_base"
        || h.len() < 28
        || !h[27].wakes(attack)
        || b.len() < 47
        || !hangar
            .switch
            .members
            .iter()
            .map(|m| m.bsp_index)
            .eq([1, 2, 8])
    {
        return Err(bad());
    }
    gates(p, b, hangar)?;
    continuation(p, b)?;
    wave::verify_groups(m)?;
    let mut calls = Vec::new();
    for (body, indices, actors) in [
        (h, &[17, 18, 19, 24, 25][..], &GROUND[..]),
        (b, &[0, 2, 25, 30][..], &PILOTS[..4]),
    ] {
        for (&i, &s) in indices.iter().zip(actors) {
            let e = &body[i];
            if !e.builtin("ai_place") || !matches!(e.args.as_slice(),[a] if actor(a,s,false)) {
                return Err(bad());
            }
            calls.push((s.0, Condition::Always, e.id));
        }
    }
    let extra = b[40].arg(1)?.arg(1)?;
    if !extra.builtin("ai_place")
        || !matches!(extra.args.as_slice(),[who] if actor(who,PILOTS[4],false))
    {
        return Err(bad());
    }
    calls.push((PILOTS[4].0, Condition::HeroicOrHigher, extra.id));
    let init = flights(p, 0, &mut calls)?;
    let outer = flights(p, 2, &mut calls)?;
    let inner = flights(p, 1, &mut calls)?;
    let second = flights(p, 3, &mut calls)?;
    let third = flights(p, 4, &mut calls)?;
    if calls.len() != GROUND.len() + PILOTS.len() + RIDERS.len() {
        return Err(bad());
    }
    let actors = read_zone_calls(map, m, &hangar.switch.members, calls, true)?;
    for (s, (id, label)) in actors
        .squads
        .iter()
        .zip(GROUND.into_iter().chain(PILOTS).chain(RIDERS))
    {
        let (parent, bsp, roster): (_, _, &[(i16, usize)]) = match id {
            2 => (0, 2, &[(2, 4)]),
            3 | 4 => (0, 2, &[(2, 3)]),
            5 | 6 => (1, -1, &[(3, 3)]),
            1 => (44, 2, &[(1, 2)]),
            7 | 166 | 146 | 168 => (44, 8, &[(1, 2)]),
            8 | 118 => (4, 2, &[(1, 9), (3, 3)]),
            9 => (4, 2, &[(2, 4)]),
            10 | 12 => (4, 2, &[(3, 3), (1, 9)]),
            11 => (4, 2, &[(1, 2), (2, 4)]),
            13 => (4, 2, &[(2, 2)]),
            167 | 177 => (2, 2, &[(3, 3)]),
            178 => (2, 2, &[(1, 9), (3, 4)]),
            _ => return Err(bad()),
        };
        if s.index != id
            || s.name != label
            || s.parent != parent
            || s.flags != if id == 1 { 32 } else { 0 }
            || s.fireteams.len() != roster.len()
        {
            return Err(bad());
        }
        for (t, &(count, char_id)) in s.fireteams.iter().zip(roster) {
            if t.major_upgrade != if id == 178 && t.index == 0 { 2 } else { 0 }
                || t.count != count
                || t.loadout.character.as_ref().map(|c| c.index) != Some(char_id)
                || t.starts.iter().any(|x| {
                    x.bsp != bsp || x.loadout.character.is_some() || x.loadout.vehicle.is_some()
                })
            {
                return Err(bad());
            }
            if parent == 44 {
                if t.starts.len() != 1
                    || t.starts[0].name != "pilot"
                    || t.loadout.vehicle_variant != "deathless"
                    || !t
                        .loadout
                        .vehicle
                        .as_ref()
                        .is_some_and(|v| v.index == 0 && v.path == ark_transport::UNIT)
                {
                    return Err(bad());
                }
            } else if t.loadout.vehicle.is_some() {
                return Err(bad());
            }
        }
    }
    if !actors
        .groups
        .iter()
        .any(|g| g.index == 0 && g.name == ASSAULT && g.parent == 2)
        || !actors
            .groups
            .iter()
            .any(|g| g.index == 4 && g.name == REINFORCEMENTS && g.parent == 2)
        || !actors
            .groups
            .iter()
            .any(|g| g.index == 2 && g.name == COVENANT && g.parent == 8)
        || !actors
            .groups
            .iter()
            .any(|g| g.index == 1 && g.name == "hangar_a_cov_defending" && g.parent == 2)
        || !actors.groups.iter().any(|g| g.index == 44 && g.parent == 8)
    {
        return Err(bad());
    }
    let vehicle = actors.squads[5].fireteams[0]
        .loadout
        .vehicle
        .as_ref()
        .ok_or_else(bad)?
        .id;
    helpers(m, p, vehicle)?;
    Ok(Attack {
        actors,
        points: [points(m, 0)?, points(m, 1)?],
        commands: [init, inner, outer, second, third],
    })
}
