//! The direct insertion follows the on-foot route through the cavern.
//! Check direct statements in order so a nested branch or a different
//! insertion cannot supply a checkpoint or advance an objective.
use super::{Expr, Kind, Mission, Objective, Program, Result, Wait, invalid, player_wait, wait};
use crate::H3Map;
use std::io::{Read, Seek};

/// Devices in script order. The last is a control, the rest are machines.
pub const DEVICES: [&str; 4] = [
    "cavern_entrance",
    "cavern_exit",
    "cavern_entrance_but",
    "cavern_entrance_switch_01",
];
/// Mission, title, elevator and cavern script names.
pub const THREADS: [&str; 4] = [
    "mission_outskirts",
    "sc_elev_title1",
    "sc_elevator_start",
    "sc_cavern_start",
];
/// Insertion, elevator and cavern control globals.
pub const GLOBALS: [&str; 3] = [
    "s_insertion_index",
    "s_elevator_obj_control",
    "s_cavern_obj_control",
];
/// Player exclusion volume before the entrance button is pressed.
pub const CLEAR: &str = "tv_elev_nokill";

/// Resolved insertion-zero statements in the source scenario.
#[derive(Debug)]
pub struct Elevator {
    /// Directed team pairs installed before the insertion.
    pub alliances: Vec<[u16; 2]>,
    /// Script containing the slow camera fade.
    pub handoff: usize,
    /// Delay before the camera fade.
    pub title_delay: i16,
    /// Title-to-gameplay sleeps on either side of movement release.
    pub gameplay: [Vec<i16>; 2],
    /// Object-name indices in DEVICES order.
    pub devices: [usize; 4],
    /// The mission independently wakes the cavern at the second elevator gate.
    pub dispatch: Wait,
    /// Two independent encounter threads in elevator, cavern order.
    pub paths: [Vec<Objective>; 2],
    /// Delay after entering the cavern.
    pub cavern_delay: i16,
    /// On-foot delays from lineup through the load-up call.
    pub lineup: Vec<i16>,
    /// Wait for all players to leave the door operator's space.
    pub clear: Wait,
    /// Door operator's sleeps before and after the exclusion check.
    pub button: [i16; 2],
    /// Immediate target at the fourth cavern gate, as IEEE bits.
    pub exit_position: u32,
}

fn sleep(e: &Expr) -> Result<i16> {
    if e.builtin("sleep")
        && let [n] = e.args.as_slice()
        && let Some(n) = n.short()
        && n > 0
    {
        return Ok(n);
    }
    Err(invalid("invalid Tsavo delay"))
}

fn boolean(e: &Expr, value: bool) -> bool {
    e.ty == "boolean" && matches!(e.kind,Kind::Literal(raw) if raw>>24==u32::from(value))
}

fn control(e: &Expr, name: &str, value: bool) -> bool {
    e.builtin(name) && matches!(e.args.as_slice(), [v] if boolean(v,value))
}

fn device(e: &Expr, name: &str) -> Result<usize> {
    if e.ty == "device"
        && e.opcode == 76
        && e.named(name)
        && let Kind::Literal(raw) = e.kind
    {
        return Ok((raw >> 16) as usize);
    }
    Err(invalid(format!("expected Tsavo device {name}")))
}

fn command(e: &Expr, op: &str, i: usize, pos: f32) -> Result<usize> {
    if e.builtin(op)
        && let [d, v] = e.args.as_slice()
        && v.ty == "real"
        && v.kind == Kind::Literal(pos.to_bits())
    {
        return device(d, DEVICES[i]);
    }
    Err(invalid(format!("unexpected {op} on {}", DEVICES[i])))
}

fn comparison(e: &Expr, op: &str, global: usize, value: i16) -> bool {
    e.builtin(op)
        && matches!(e.args.as_slice(), [g,n] if g.kind==Kind::Global(global) && n.short()==Some(value))
}

fn dispatch(e: &Expr, index: usize, n: i16, thread: usize) -> bool {
    e.builtin("if")
        && matches!(e.args.as_slice(), [cond,branch] if comparison(cond,"<=",index,n)
        && branch.builtin("begin") && matches!(branch.args.as_slice(),[wake] if wake.wakes(thread)))
}

// The filtered stream retains every statement that can change the player
// route. The omitted AI, hints, music and dialogue have separate bindings.
fn route(body: &[Expr]) -> impl Iterator<Item = &Expr> {
    body.iter().filter(|e| {
        matches!(
            e.name.as_deref(),
            Some(
                "sleep_until"
                    | "sleep"
                    | "set"
                    | "game_save"
                    | "device_set_position_immediate"
                    | "device_set_position"
                    | "device_set_power"
                    | "object_create_anew"
            )
        )
    })
}

/// Bind the on-foot branch from ins_elevator through tv_cav_oc8.
pub fn opening<R: Read + Seek>(map: &H3Map<R>, mission: &Mission, p: &Program) -> Result<Elevator> {
    let bad = || invalid("unexpected Tsavo Highway opening");
    if map.header().name != "030_outskirts"
        || !mission
            .zones
            .first()
            .is_some_and(|z| z.name == "ab" && z.mask == 3)
    {
        return Err(bad());
    }
    let volumes = mission
        .scenario
        .root
        .block("trigger_volumes")
        .ok_or_else(bad)?;
    let body = |i: usize| p.scripts[i].root.args.as_slice();
    let [mission, title, elev, cav] = THREADS;
    let startup = body(p.script(mission, "startup")?);
    let dormant = |name: &str| p.script(name, "dormant");
    let elevator = dormant(elev)?;
    let cavern = dormant(cav)?;
    let ins = body(p.script("ins_elevator", "static")?);
    let index = ins.last().ok_or_else(bad)?.global_set(GLOBALS[0])?;
    let globals = GLOBALS.map(|name| {
        p.globals
            .iter()
            .position(|g| g.name == name && g.root.short() == Some(0))
    });
    let [Some(slot), Some(top), Some(bottom)] = globals else {
        return Err(bad());
    };
    let mut wakes = startup
        .windows(4)
        .filter(|w| dispatch(&w[1], index, 1, elevator));
    let (Some([ready, _, gate, next]), None) = (wakes.next(), wakes.next()) else {
        return Err(bad());
    };
    let either = gate.arg(0)?;
    if slot != index
        || !ready.builtin("sleep_until")
        || !comparison(ready.arg(0)?, ">=", index, 1)
        || ready.arg(1)?.short() != Some(1)
        || !either.builtin("or")
        || either.args.len() != 2
        || !comparison(either.arg(1)?, ">=", index, 2)
        || !dispatch(next, index, 2, cavern)
    {
        return Err(bad());
    }
    let dispatch = player_wait(map, volumes, gate, either.arg(0)?, "tv_elev_oc2")?;
    let mut alliances = Vec::new();
    for e in startup
        .iter()
        .take_while(|e| !e.builtin("objectives_clear"))
        .filter(|e| e.builtin("ai_allegiance"))
    {
        let team = |v: &Expr| match v.kind {
            Kind::Literal(raw) if v.ty == "team" => Ok((raw >> 16) as u16),
            _ => Err(bad()),
        };
        alliances.push([team(e.arg(0)?)?, team(e.arg(1)?)?]);
    }
    if alliances != [[3, 7], [1, 2]] {
        return Err(bad());
    }
    let opening = dormant("sc_elev_opening")?;
    let show = dormant(title)?;
    let handoff = p.script("cinematic_fade_to_title_slow", "static")?;
    let play = p.script("cinematic_title_to_gameplay", "static")?;
    let [delay, fade, caption, go] = body(show) else {
        return Err(bad());
    };
    if !body(elevator).iter().any(|e| e.wakes(opening))
        || !body(opening).windows(3).any(|w| {
            w[0].wakes(show)
                && control(&w[1], "player_enable_input", true)
                && control(&w[2], "player_camera_control", true)
        })
        || fade.kind != Kind::Call(handoff)
        || !caption.builtin("cinematic_set_title")
        || go.kind != Kind::Call(play)
    {
        return Err(bad());
    }
    let title_delay = sleep(delay)?;
    let mut gameplay = [Vec::new(), Vec::new()];
    let mut releases = 0;
    for e in body(play) {
        if e.builtin("sleep") {
            gameplay[usize::from(releases == 2)].push(sleep(e)?)
        } else if releases == 0 && control(e, "player_enable_input", true)
            || releases == 1 && control(e, "player_disable_movement", false)
        {
            releases += 1
        }
    }
    if releases != 2
        || !body(play)
            .last()
            .is_some_and(|e| e.builtin("game_save") && e.args.is_empty())
    {
        return Err(bad());
    }

    let mut first = route(body(elevator));
    let mut next = || first.next().ok_or_else(bad);
    let mut doors = [0; 2];
    for (i, door) in doors.iter_mut().enumerate() {
        let create = next()?;
        *door = command(next()?, "device_set_position", i, 0.)?;
        if !create.builtin("object_create_anew")
            || !create.arg(0)?.named(DEVICES[i])
            || !matches!(create.arg(0)?.kind,Kind::Literal(raw) if (raw>>16) as usize==*door)
        {
            return Err(bad());
        }
    }
    let [entrance, exit] = doors;
    let [mut upper, mut lower] = [Vec::new(), Vec::new()];
    let mut cavern_delay = 0;
    let mut exit_position = None;
    for (path, mut rows, prefix, g, count) in [
        (&mut upper, first, "elev", top, 3),
        (&mut lower, route(body(cavern)), "cav", bottom, 8),
    ] {
        let mut next = || rows.next().ok_or_else(bad);
        for value in 1..=count {
            let name = format!("tv_{prefix}_oc{value}");
            let gate = wait(map, volumes, next()?, &name)?;
            let set = next()?;
            let save = value == 1 || (g == bottom && value == 5);
            if !comparison(set, "set", g, value) || save && !next()?.builtin("game_save") {
                return Err(bad());
            }
            path.push(Objective {
                name,
                gate,
                alternative: None,
                value,
                save,
            });
            if g == bottom {
                match value {
                    1 => cavern_delay = sleep(next()?)?,
                    4 => {
                        let open = next()?;
                        if !open.builtin("device_set_position_immediate")
                            || device(open.arg(0)?, DEVICES[1])? != exit
                            || open.arg(1)?.ty != "real"
                        {
                            return Err(bad());
                        }
                        let Kind::Literal(raw) = open.arg(1)?.kind else {
                            return Err(bad());
                        };
                        if !(0.0..=1.0).contains(&f32::from_bits(raw)) || f32::from_bits(raw) == 0.0
                        {
                            return Err(bad());
                        }
                        exit_position = Some(raw);
                    }
                    7 => {
                        if command(next()?, "device_set_power", 0, 0.)? != entrance
                            || command(next()?, "device_set_position_immediate", 0, 0.)? != entrance
                        {
                            return Err(bad());
                        }
                    }
                    _ => {}
                }
            }
        }
        if rows.next().is_some() {
            return Err(bad());
        }
    }
    // Follow the unconditional on-foot path to the blast door. The second,
    // vehicle-dependent wake can shorten the dialogue on a mounted route.
    let mut parent = elevator;
    for name in [
        "sc_elev_init",
        "sc_elev_door_open",
        "sc_elev_lineup",
        "sc_elev_sarge_hogs",
        "sc_elev_load_up",
        "sc_elev_blast_door",
    ] {
        let target = dormant(name)?;
        if !body(parent).iter().any(|e| e.wakes(target)) {
            return Err(bad());
        }
        parent = target;
    }
    let formation = body(dormant("sc_elev_lineup")?);
    let mut lines=formation.iter().skip_while(|e|!e.builtin("sleep_until") ||
        !matches!(e.args.as_slice(), [test,delay] if comparison(test,">=",top,3) && delay.short()==Some(1)));
    let load = body(dormant("sc_elev_load_up")?);
    let mut lineup = lines
        .by_ref()
        .filter(|e| e.builtin("sleep"))
        .map(sleep)
        .collect::<Result<Vec<_>>>()?;
    let Some((i, _)) = load.iter().enumerate().find(|(_, e)| e.wakes(parent)) else {
        return Err(bad());
    };
    let set = load.get(i + 1).ok_or_else(bad)?;
    if lineup.len() != 1
        || !set.builtin("set")
        || !set.arg(0)?.named("b_elev_blast_door")
        || !boolean(set.arg(1)?, true)
    {
        return Err(bad());
    }
    lineup.extend(
        load[..i]
            .iter()
            .filter(|e| e.builtin("sleep"))
            .map(sleep)
            .collect::<Result<Vec<_>>>()?,
    );
    let blast = body(parent);
    let ready = blast.first().ok_or_else(bad)?;
    let [cond, actions] = blast
        .iter()
        .find(|e| e.builtin("if"))
        .ok_or_else(bad)?
        .args
        .as_slice()
    else {
        return Err(bad());
    };
    if !ready.builtin("sleep_until")
        || !ready.arg(0)?.builtin("=")
        || ready.arg(0)?.arg(0)?.kind != set.arg(0)?.kind
        || !boolean(ready.arg(0)?.arg(1)?, true)
        || !cond.builtin("=")
        || !cond.arg(0)?.builtin("device_get_position")
        || device(cond.arg(0)?.arg(0)?, DEVICES[0])? != entrance
        || cond.arg(1)?.kind != Kind::Literal(0)
        || !actions.builtin("begin")
    {
        return Err(bad());
    }
    let steps = route(&actions.args).collect::<Vec<_>>();
    let [before, gate, after, open, button, power] = steps.as_slice() else {
        return Err(bad());
    };
    let eq = gate.arg(0)?;
    if !eq.builtin("=")
        || !boolean(eq.arg(1)?, false)
        || command(open, "device_set_position", 0, 1.)? != entrance
    {
        return Err(bad());
    }
    let clear = player_wait(map, volumes, gate, eq.arg(0)?, CLEAR)?;
    let devices = [
        entrance,
        exit,
        command(button, "device_set_position", 2, 1.)?,
        command(power, "device_set_power", 3, 0.)?,
    ];
    Ok(Elevator {
        alliances,
        handoff,
        title_delay,
        gameplay,
        devices,
        dispatch,
        paths: [upper, lower],
        cavern_delay,
        lineup,
        clear,
        button: [sleep(before)?, sleep(after)?],
        exit_position: exit_position.ok_or_else(bad)?,
    })
}
