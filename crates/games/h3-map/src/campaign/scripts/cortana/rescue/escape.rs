//! Insertion zero's escape. The final two encounter threads have additional
//! AI waits, but neither blocks the mission or the Pelican boarding waiter.
use super::*;
use crate::campaign::transition::ending;
use reactor::{BLOWN, named, query, real};

/// The return encounter scripts the mission wakes, in route order.
pub const ROUTE: [&str; 4] = [
    "enc_hall_c_return",
    "enc_bridge_return",
    "enc_halls_a_b_return",
    "enc_pelican_hill_return",
];
/// Control globals of the Hall C and bridge return encounters.
pub const COUNTERS: [&str; 2] = ["g_hcr_obj_control", "g_brr_obj_control"];
/// The dormant script `enc_bridge_return` wakes to open the bridge escape door.
pub const DOOR_THREAD: &str = "brr_back_door";
/// The bridge escape door and its object name index.
pub const DOOR: (&str, usize) = ("door_bridge_escape", 210);
/// The screen `enc_bridge_return` destroys, and its object name index.
pub const SCREEN: (&str, usize) = ("big_screen", 127);
/// The blockage `enc_bridge_return` creates, and its object name index.
pub const BARRIER: (&str, usize) = ("blockage_03", 85);
/// The escape Pelican machine and its object name index.
pub const PELICAN: (&str, usize) = ("ptest5", 230);
/// The dormant script that waits for boarding and ends the mission.
pub const WIN: &str = "110_hc_mission_won";
/// The volume inside the Pelican that `110_hc_mission_won` waits on.
pub const INSIDE: &str = "vol_inside_pelican";

/// The return encounters, their gates and the Pelican boarding that ends the mission.
#[derive(Debug)]
pub struct Escape {
    /// The mission's waits on `tv_<script>` before waking each [ROUTE] script.
    pub dispatch: [Wait; 4],
    /// The volume gates of the Hall C and bridge return encounters.
    pub gates: [Vec<Objective>; 2],
    /// The wait for a player in `vol_inside_pelican`.
    pub board: Wait,
    /// Ticks of the exit fade: lead sleep, pre-fade sleep, fade-out length and settle sleep.
    pub fade: [i16; 4],
    /// Ticks the mission-won script sleeps before ending the mission.
    pub resume: i16,
}

/// Reads and checks the return dispatch, the bridge door and the Pelican boarding.
pub fn read<R: Read + Seek>(map: &H3Map<R>, mission: &Mission, p: &Program) -> Result<Escape> {
    let bad = || invalid("invalid Cortana escape or boarding sequence");
    let s = fields(&mission.scenario.root);
    let volumes = s.block("trigger_volumes")?;
    let main = &p.scripts[p.script(THREADS[0], "startup")?].root;
    let global = |name: &str| {
        p.globals
            .iter()
            .position(|g| g.name == name)
            .ok_or_else(bad)
    };
    let index = global(GLOBALS[0])?;
    let blown = global(BLOWN)?;
    let dormant = |name: &str| p.script(name, "dormant");
    let mut dispatch = Vec::new();
    let mut gates = [Vec::new(), Vec::new()];
    for (i, name) in ROUTE.into_iter().enumerate() {
        let id = dormant(name)?;
        let wait = main.arg(35 + i * 2)?;
        let wake = main.arg(36 + i * 2)?;
        let either = wait.arg(0)?;
        let guard = |e: &Expr, op: &str| {
            e.builtin(op)
                && matches!(e.args.as_slice(),[var,value] if var.kind==Kind::Global(index) && value.short()==Some(11+i as i16))
        };
        if !either.builtin("or")
            || !matches!(either.args.as_slice(),[_,alt] if guard(alt,">="))
            || !wake.builtin("if")
            || !matches!(wake.args.as_slice(),[gate,call] if guard(gate,"<=")&&call.wakes(id))
        {
            return Err(bad());
        }
        let mut test = either.arg(0)?;
        if i > 0 {
            let check = test.arg(0)?;
            if !test.builtin("and")
                || test.args.len() != 2
                || !check.builtin("=")
                || !matches!(check.args.as_slice(),[g,v] if g.kind==Kind::Global(blown) && boolean(v,true))
            {
                return Err(bad());
            }
            test = test.arg(1)?;
        }
        dispatch.push(player_wait(
            map,
            volumes,
            wait,
            test,
            &format!("tv_{name}"),
        )?);
        let body = &p.scripts[id].root;
        if i == 0 {
            if sleep(body.arg(0)?)? != 1
                || !body
                    .args
                    .get(1..5)
                    .is_some_and(|rows| rows.iter().all(|e| e.builtin("ai_place")))
            {
                return Err(bad());
            }
        } else if !body.arg(0)?.builtin("data_mine_set_mission_segment")
            || !body.arg(1)?.builtin("if")
            || !save(body.arg(2)?)
        {
            return Err(bad());
        }
        if i < 2 {
            let control = global(COUNTERS[i])?;
            if p.globals[control].root.short() != Some(0) {
                return Err(bad());
            }
            for (j, n) in [&[3, 2, 1][..], &[1, 2, 3, 4][..]][i].iter().enumerate() {
                let name = format!("tv_{}_{n:02}", ["hc", "br_return"][i]);
                let at = [5, 8][i] + 4 * j;
                let value = (j + 1) as i16;
                let wait = body.arg(at)?;
                if !assignment(&body.args[at..], &name, control, value)? {
                    return Err(bad());
                }
                gates[i].push(Objective {
                    name: name.clone(),
                    gate: player_wait(map, volumes, wait, wait.arg(0)?, &name)?,
                    alternative: None,
                    value,
                    save: true,
                });
            }
        }
    }
    let bridge = &p.scripts[dormant(ROUTE[1])?].root;
    let door = dormant(DOOR_THREAD)?;
    let r = &p.scripts[door].root;
    let gate = r.arg(0)?;
    let at = gate.arg(0)?;
    if !bridge.arg(3)?.wakes(door)
        || !bridge.arg(5)?.builtin("object_destroy")
        || !named(bridge.arg(5)?.arg(0)?, SCREEN)
        || !bridge.arg(6)?.builtin("object_create_anew")
        || !named(bridge.arg(6)?.arg(0)?, BARRIER)
        || !gate.builtin("sleep_until")
        || gate.args.len() != 1
        || !at.builtin(">=")
        || at.arg(0)?.kind != Kind::Global(global(COUNTERS[1])?)
        || at.arg(1)?.short() != Some(3)
        || !r.arg(3)?.builtin("ai_place")
        || poll(r.arg(4)?)? != 1
        || !query(r.arg(4)?.arg(0)?, "=", "device_get_position", DOOR, 1.)
    {
        return Err(bad());
    }
    for (i, op, v) in [
        (1, "device_set_power", 1.),
        (2, "device_set_position", 1.),
        (5, "device_set_power", 0.),
    ] {
        let e = r.arg(i)?;
        if !e.builtin(op) || !named(e.arg(0)?, DOOR) || !real(e.arg(1)?, v) {
            return Err(bad());
        }
    }

    // The mission-won waiter starts before the optional pureform-count
    // test. The earlier approach and nav volumes do not stand in for it.
    let won = dormant(WIN)?;
    let hill = &p.scripts[dormant(ROUTE[3])?].root;
    let w = &p.scripts[won].root;
    let wait = w.arg(0)?;
    let test = wait.arg(0)?;
    let clear = dormant("objective_3_clear")?;
    let finish = p.scripts[clear].root.arg(2)?;
    if !hill.arg(3)?.wakes(won)
        || w.args.len() != 19
        || !test.builtin("=")
        || !boolean(test.arg(1)?, true)
        || !w.arg(5)?.wakes(clear)
        || !finish.builtin("objectives_finish_up_to")
        || finish.arg(0)?.kind != Kind::Literal(2)
        || !w.arg(7)?.builtin("game_award_level_complete_achievements")
        || !w.arg(8)?.builtin("ai_erase_all")
        || !w.arg(14)?.builtin("if")
        || !w.arg(14)?.arg(0)?.named("g_play_cinematics")
        || ending::black(w.arg(15)?)? != 0
        || !w.arg(16)?.builtin("sound_class_set_gain")
    {
        return Err(bad());
    }
    let board = player_wait(map, volumes, wait, test.arg(0)?, INSIDE)?;
    let row = fields(&volumes[board.volume]);
    let name = s.block("object_names")?.get(PELICAN.1).ok_or_else(bad)?;
    let machine = fields(
        s.block("machines")?
            .get(fields(name).int("placement_index")? as usize)
            .ok_or_else(bad)?,
    );
    let palette = s
        .block("machine_palette")?
        .get(machine.int("palette_index")? as usize)
        .ok_or_else(bad)?;
    if row.int("object_name_index")? != -1
        || name.text("name").as_deref() != Some(PELICAN.0)
        || name.enum_name("type") != Some("machine")
        || machine.int("name_index")? != PELICAN.1 as i64
        || machine.int("placement_flags")? != 0
        || machine.int("origin_bsp_index")? != 1
        || map.tag_name(reference(map, palette, "machine", "mach")?)
            != Some(r"objects\levels\shared\pelican_110_hc\pelican_110_hc")
    {
        return Err(bad());
    }
    ending::exit(p, w.arg(18)?)?;
    Ok(Escape {
        dispatch: dispatch.try_into().map_err(|_| bad())?,
        gates,
        board,
        fade: ending::fade(p, w.arg(6)?)?,
        resume: sleep(w.arg(17)?)?,
    })
}
