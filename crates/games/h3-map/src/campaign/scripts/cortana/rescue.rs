//! Insertion zero. The prison shield is the actual gate. The alternate
//! insertion starts after the rescue and is not reachable on this path.
use super::*;
use crate::campaign::scripts::insertion::{poll, sleep};
use crate::campaign::{fields, reference};

pub mod escape;
pub mod reactor;

/// The rescue, title, objective-clear and reactor-return scripts, in that order.
pub const SCRIPTS: [&str; 4] = [
    "110_highcharity_cortana",
    "110_title2",
    "objective_1_clear",
    "enc_reactor_return",
];
/// Booleans the rescue sets: the stasis field is down, then Cortana is rescued.
pub const STATE: [&str; 2] = ["g_stasis_field_destroyed", "g_cortana_rescued"];
/// The volume the mission waits on before waking `enc_reactor_return`.
pub const RETURN: &str = "tv_enc_reactor_return";
/// The stasis field scenery whose shield gates the rescue.
pub const PRISON: &str = "cortana_prison";
/// The invisible switch the rescue destroys once the shield is down.
pub const CONTROL: &str = "cortana_switch";
/// The invisible switch `enc_reactor_return` powers on.
pub const PYLON: &str = "pylon_switch_01";

/// The three object names and eight cutscene flags are scenario indices.
/// The mission owns the return wait independently of the rescue thread.
#[derive(Debug)]
pub struct Rescue {
    /// Index of `cortana_prison` in the scenario's object names.
    pub prison: usize,
    /// Index of `cortana_switch` in the scenario's object names.
    pub control: usize,
    /// Index of `pylon_switch_01` in the scenario's object names.
    pub pylon: usize,
    /// Cutscene flag indices the four players teleport to: the rescue flags, then the return flags.
    pub flags: [[usize; 4]; 2],
    /// Polling interval of the wait for the prison shield to drop.
    pub interval: i16,
    /// Ticks the rescue sleeps after marking the stasis field destroyed.
    pub delay: i16,
    /// The mission's wait on `tv_enc_reactor_return` after the rescue.
    pub enter: Wait,
    /// The `enc_reactor_return` pylon sequence.
    pub reactor: reactor::Reactor,
    /// The escape and Pelican boarding, when read.
    pub escape: Option<escape::Escape>,
}

/// Name of player `player`'s cutscene flag in `group` (0: rescue, 1: return).
pub fn flag_name(group: usize, player: usize) -> String {
    if group == 0 {
        format!("stash_rescue_cortana_{:02}", player + 1)
    } else {
        format!("return_player{player}")
    }
}

fn object<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    token: &Expr,
    name: &str,
    path: &str,
) -> Result<usize> {
    let bad = || invalid(format!("unbound Cortana target {name}"));
    let Kind::Literal(raw) = token.kind else {
        return Err(bad());
    };
    let i = (raw >> 16) as usize;
    let s = fields(&m.scenario.root);
    let n = s.block("object_names")?.get(i).ok_or_else(bad)?;
    let (kind, block, palette, group) = if name == PRISON {
        ("scenery", "scenery", "scenery_palette", "scen")
    } else {
        ("control", "controls", "control_palette", "ctrl")
    };
    let index = fields(n).int("placement_index")? as usize;
    let row = fields(s.block(block)?.get(index).ok_or_else(bad)?);
    let pal = s
        .block(palette)?
        .get(row.int("palette_index")? as usize)
        .ok_or_else(bad)?;
    let tag = reference(map, pal, kind, group)?;
    if !token.named(name)
        || raw as u16 != u16::MAX
        || i >= 0x280
        || n.text("name").as_deref() != Some(name)
        || n.enum_name("type") != Some(kind)
        || row.int("name_index")? != i as i64
        || row.int("placement_flags")? != 0
        || map.tag_name(tag) != Some(path)
        || if name == PRISON {
            row.int("bsp_policy")? != 2 || row.int("manual_bsp_flags")? != 0x10
        } else {
            row.int("origin_bsp_index")? != 4 || row.int("can_attach_to_bsp_flags")? != 0x10
        }
    {
        return Err(bad());
    }
    Ok(i)
}

fn boolean(e: &Expr, value: bool) -> bool {
    e.ty == "boolean" && matches!(e.kind,Kind::Literal(v) if v>>24 == u32::from(value))
}

fn mark(p: &Program, e: &Expr, name: &str) -> Result<usize> {
    if e.builtin("set")
        && let [var, value] = e.args.as_slice()
        && let Kind::Global(i) = var.kind
        && var.named(name)
        && boolean(value, true)
        && p.globals
            .get(i)
            .is_some_and(|g| g.name == name && boolean(&g.root, false))
    {
        return Ok(i);
    }
    Err(invalid(format!("expected Cortana boolean {name}")))
}

/// Reads and checks the rescue, its return wait and the reactor sequence.
pub fn read<R: Read + Seek>(map: &H3Map<R>, mission: &Mission, p: &Program) -> Result<Rescue> {
    let bad = || invalid("unexpected Cortana rescue or return");
    let [rescue, title, clear, back] = SCRIPTS;
    let dormant = |name: &str| p.script(name, "dormant");
    let call = |name: &str| p.script(name, "static").map(Kind::Call);
    let script = dormant(rescue)?;
    let sanctum = &p.scripts[dormant("enc_inner_sanctum")?].root;
    let body = &p.scripts[script].root.args;
    if body.len() != 60 || !sanctum.arg(6)?.wakes(script) || !save(sanctum.arg(2)?) {
        return Err(bad());
    }
    let interval = poll(&body[0])?;
    let either = body[0].arg(0)?;
    let [alt, test] = either.args.as_slice() else {
        return Err(bad());
    };
    let shield = test.arg(0)?;
    if !either.builtin("or")
        || !alt.builtin(">=")
        || !alt.arg(0)?.builtin("game_insertion_point_get")
        || alt.arg(1)?.short() != Some(1)
        || !test.builtin("<=")
        || !shield.builtin("object_get_shield")
        || test.arg(1)?.ty != "real"
        || test.arg(1)?.kind != Kind::Literal(0)
        || !body[1].builtin("object_destroy")
        || !body[17].builtin("object_destroy")
        || body[17].arg(0)?.kind != shield.arg(0)?.kind
        || !body[17].arg(0)?.named(PRISON)
        || body[5].kind != call("cinematic_snap_to_black")?
        || body[12].kind != call("gs_return_zone_sets")?
        || body[55].kind != call("cinematic_fade_to_title")?
        || !body[56].wakes(dormant(title)?)
        || !body[57].wakes(dormant(clear)?)
        || p.scripts[dormant(title)?].root.arg(1)?.kind != call("cinematic_title_to_gameplay")?
    {
        return Err(bad());
    }
    let prison = object(
        map,
        mission,
        shield.arg(0)?,
        PRISON,
        r"objects\levels\solo\110_hc\cortana_stasis_field\cortana_stasis_field",
    )?;
    let control = object(
        map,
        mission,
        body[1].arg(0)?,
        CONTROL,
        r"objects\device_machines\controls\invisible_switch\110_invisible_switch_a",
    )?;
    mark(p, &body[2], STATE[0])?;
    let rescued = mark(p, &body[53], STATE[1])?;
    let finish = p.scripts[dormant(clear)?].root.arg(2)?;
    if !finish.builtin("objectives_finish_up_to") || finish.arg(0)?.kind != Kind::Literal(0) {
        return Err(bad());
    }
    for (index, n) in [
        (11, 1),
        (13, 1),
        (32, 5),
        (36, 5),
        (42, 1),
        (47, 1),
        (52, 1),
    ] {
        if sleep(&body[index])? != n {
            return Err(bad());
        }
    }
    let s = fields(&mission.scenario.root);
    let mut flags = [[0; 4]; 2];
    for (group, offset) in [7, 38].into_iter().enumerate() {
        for i in 0..4 {
            let teleport = &body[offset + i];
            let target = teleport.arg(1)?;
            let Kind::Literal(raw) = target.kind else {
                return Err(bad());
            };
            let index = (raw >> 16) as usize;
            let row = s.block("cutscene_flags")?.get(index).ok_or_else(bad)?;
            let name = flag_name(group, i);
            if !teleport.builtin("object_teleport")
                || teleport.arg(0)?.kind != call(&format!("player{i}"))?
                || !target.named(&name)
                || map.string_id(fields(row).u32("name")?) != Some(name.as_str())
            {
                return Err(bad());
            }
            flags[group][i] = index;
        }
    }
    let main = &p.scripts[p.script(THREADS[0], "startup")?].root.args;
    let Some([if_inner, wait, wake]) = main.get(32..35) else {
        return Err(bad());
    };
    let either = wait.arg(0)?;
    let and = either.arg(0)?;
    let check = and.arg(0)?;
    let alt = either.arg(1)?;
    let guard = wake.arg(0)?;
    if !if_inner.arg(1)?.wakes(dormant("enc_inner_sanctum")?)
        || !either.builtin("or")
        || !and.builtin("and")
        || and.args.len() != 2
        || !check.builtin("=")
        || check.arg(0)?.kind != Kind::Global(rescued)
        || !boolean(check.arg(1)?, true)
        || !alt.builtin(">=")
        || !alt.arg(0)?.named(GLOBALS[0])
        || alt.arg(1)?.short() != Some(10)
        || !wake.builtin("if")
        || !guard.builtin("<=")
        || guard.arg(0)?.kind != alt.arg(0)?.kind
        || guard.arg(1)?.short() != Some(10)
        || !wake.arg(1)?.wakes(dormant(back)?)
    {
        return Err(bad());
    }
    let enter = player_wait(map, s.block("trigger_volumes")?, wait, and.arg(1)?, RETURN)?;
    let reactor = &p.scripts[dormant(back)?].root;
    let power = reactor.arg(24)?;
    if !save(reactor.arg(2)?)
        || sleep(reactor.arg(17)?)? != 2
        || sleep(reactor.arg(19)?)? != 2
        || !power.builtin("device_set_power")
        || power.arg(1)?.kind != Kind::Literal(1f32.to_bits())
    {
        return Err(bad());
    }
    let pylon = object(
        map,
        mission,
        power.arg(0)?,
        PYLON,
        r"objects\device_machines\controls\invisible_switch\110_invisible_switch_c",
    )?;
    Ok(Rescue {
        prison,
        control,
        pylon,
        flags,
        interval,
        delay: sleep(&body[3])?,
        escape: None,
        reactor: reactor::read(map, mission, p, reactor, pylon)?,
        enter,
    })
}

/// The static script that toggles the outbound and return zone triggers.
pub const RETURN_SCRIPT: &str = "gs_return_zone_sets";
/// Trigger volume row that commits `set_bridge_return`.
pub const BRIDGE_VOLUME: usize = 13;
/// Zone trigger name of the bridge return commit.
pub const BRIDGE_GATE: &str = "zone_set:set_bridge_return";

/// Both return sets are initially disabled. At the prison the rescue
/// script retires all outbound triggers and enables both return pairs.
pub(super) fn validate_return<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    p: &Program,
    steps: &[&Switch],
) -> Result<()> {
    let bad = || invalid("unexpected Cortana return trigger or script");
    let startup = &p.scripts[p.script(THREADS[0], "startup")?].root;
    let prison = &p.scripts[p.script(SCRIPTS[0], "dormant")?].root;
    let enable = p.script(RETURN_SCRIPT, "static")?;
    let commands = &p.scripts[enable].root;
    if prison.arg(12)?.kind != Kind::Call(enable) || commands.args.len() != 12 {
        return Err(bad());
    }
    let route = p.mission_route(map, mission)?;
    let toggles = |e: &Expr, id: u32, value: bool| {
        e.builtin("zone_set_trigger_volume_enable")
            && matches!(e.args.as_slice(),[name,state] if name.kind==Kind::Literal(id)&&boolean(state,value))
    };
    for (i, step) in steps.iter().enumerate() {
        let back = i >= 4;
        if back {
            let src = route.automatic_switch(mission, i, i + 1)?;
            let (prepare, commit): (&[usize], usize) = if i == 4 {
                (&[11, 12], BRIDGE_VOLUME)
            } else {
                (&[14], 15)
            };
            if step.from != i
                || step.to != i + 1
                || mission.zones[i + 1].name != ZONES[i + 1]
                || src.members != step.members
                || src.from_mask != step.from_mask
                || src.to_mask != step.to_mask
                || src.prepare != step.prepare
                || src.commit != step.commit
                || !step
                    .prepare
                    .iter()
                    .map(|v| v.volume)
                    .eq(prepare.iter().copied())
                || !step.commit.iter().map(|v| v.volume).eq([commit])
            {
                return Err(bad());
            }
        }
        for (j, entries) in [&step.prepare, &step.commit].into_iter().enumerate() {
            let prefix = if j == 0 { "begin_zone_set" } else { "zone_set" };
            let expected = format!("{prefix}:{}", ZONES[i + 1]);
            let k = 2 * i + j;
            if entries.is_empty() {
                return Err(bad());
            }
            for v in entries {
                if v.teleport_vehicles
                    || map.string_id(v.name_id) != Some(expected.as_str())
                    || !toggles(commands.arg(k)?, v.name_id, back)
                    || (back && !toggles(startup.arg(k + 2)?, v.name_id, false))
                {
                    return Err(bad());
                }
            }
        }
    }
    Ok(())
}
