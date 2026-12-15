//! The reactor uses a shared position group. After the platforms extend,
//! the mission replaces each one with an initially absent damage target.
use super::*;

/// Tag path of the crate that replaces each pylon platform.
pub const CRATE_PATH: &str =
    r"objects\levels\solo\060_floodship\reactor_pylon_crate\reactor_pylon_crate";
/// The pylon platform machines and their object name indices.
pub const MACHINES: [(&str, usize); 3] = [("pylon_01", 214), ("pylon_02", 220), ("pylon_03", 222)];
/// The pylon damage targets created in place of each machine, with their object name indices.
pub const TARGETS: [(&str, usize); 3] = [("pylon_01x", 20), ("pylon_02x", 22), ("pylon_03x", 2)];
/// The blockages the reactor return creates, with their object name indices.
pub const BLOCKAGES: [(&str, usize); 2] = [("blockage_01", 4), ("blockage_02", 9)];
/// The reactor escape door and its object name index.
pub const DOOR: (&str, usize) = ("door_reactor_escape", 219);
/// Pylon target shield values set on Heroic and Legendary.
pub const HIGHER: [(&str, u16); 2] = [("heroic", 120), ("legendary", 180)];
/// The boolean set once all three pylon targets are destroyed.
pub const BLOWN: &str = "reactor_blown";
/// The device group the script waits on to reach 1.
pub const GROUP: &str = "pylons";

/// The `enc_reactor_return` pylon sequence.
#[derive(Debug)]
pub struct Reactor {
    /// String id of the `pylons` device group.
    pub group: u32,
    /// Row count of the scenario's object names.
    pub names: usize,
    /// Ticks the script sleeps after setting `reactor_blown`.
    pub delay: i16,
}

pub(super) fn named(e: &Expr, (name, index): (&str, usize)) -> bool {
    e.named(name) && e.kind == Kind::Literal(((index as u32) << 16) | 0xffff)
}
pub(super) fn real(e: &Expr, f: f32) -> bool {
    e.ty == "real" && e.kind == Kind::Literal(f.to_bits())
}
pub(super) fn query(e: &Expr, test: &str, get: &str, target: (&str, usize), value: f32) -> bool {
    e.builtin(test)
        && matches!(e.args.as_slice(),[read,v] if read.builtin(get)&&matches!(read.args.as_slice(),[obj] if named(obj,target))&&real(v,value))
}

pub(super) fn read<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    p: &Program,
    body: &Expr,
    pylon: usize,
) -> Result<Reactor> {
    let bad = || invalid("invalid Cortana reactor sequence");
    let r = &body.args;
    let s = fields(&m.scenario.root);
    let names = s.block("object_names")?;
    if r.len() != 60 || pylon != 229 || names.len() + 6 > 0x280 {
        return Err(bad());
    }
    let get = r[26].arg(0)?.arg(0)?;
    let Kind::Literal(group) = get.arg(0)?.kind else {
        return Err(bad());
    };
    let row = s.block("device_groups")?.get(2).ok_or_else(bad)?;
    let control = fields(s.block("controls")?.get(1).ok_or_else(bad)?);
    if !r[26].builtin("sleep_until")
        || r[26].args.len() != 1
        || !r[26].arg(0)?.builtin("=")
        || !get.builtin("device_group_get")
        || !get.arg(0)?.named(GROUP)
        || group != 0xe5660002
        || !real(r[26].arg(0)?.arg(1)?, 1.)
        || row.text("name").as_deref() != Some(GROUP)
        || row.float("initial_value") != Some(0.)
        || row.int("flags") != Some(1)
        || control.int("name_index")? != pylon as i64
        || control.int("position_group_index")? != 2
        || control.int("device_flags")? != 6
        || !r[27].builtin("device_set_power")
        || !named(r[27].arg(0)?, (PYLON, pylon))
        || !real(r[27].arg(1)?, 0.)
    {
        return Err(bad());
    }
    let scheduled = |e: &Expr| {
        e.builtin("sleep_until")
            && matches!(e.args.as_slice(),[and] if and.builtin("and")&&and.args.len()==3)
    };
    if !scheduled(&r[29]) || !scheduled(&r[43]) {
        return Err(bad());
    }
    for (i, blockage) in BLOCKAGES.into_iter().enumerate() {
        if !r[22 + i].builtin("object_create_anew") || !named(r[22 + i].arg(0)?, blockage) {
            return Err(bad());
        }
    }
    for i in 0..3 {
        let motor = MACHINES[i];
        let target = TARGETS[i];
        let placement = |idx: usize, block: &str| {
            let slot = fields(names.get(idx).ok_or_else(bad)?).int("placement_index")? as usize;
            Ok::<_, crate::Error>(fields(s.block(block)?.get(slot).ok_or_else(bad)?))
        };
        let machine = placement(motor.1, "machines")?;
        let rest = placement(target.1, "crates")?;
        let palette = s
            .block("crates_palette")?
            .get(rest.int("palette_index")? as usize)
            .ok_or_else(bad)?;
        if machine.int("position_group_index")? != 2
            || machine.int("name_index")? != motor.1 as i64
            || rest.int("name_index")? != target.1 as i64
            || rest.int("placement_flags")? != 0x21
            || rest.int("manual_bsp_flags")? != 0x10
            || map.tag_name(reference(map, palette, "crate", "bloc")?) != Some(CRATE_PATH)
            || !query(r[29].arg(0)?.arg(i)?, "=", "device_get_position", motor, 1.)
            || !r[36 + 2 * i].builtin("object_destroy")
            || !named(r[36 + 2 * i].arg(0)?, motor)
            || !r[37 + 2 * i].builtin("object_create")
            || !named(r[37 + 2 * i].arg(0)?, target)
            || !query(r[43].arg(0)?.arg(i)?, "<=", "object_get_health", target, 0.)
        {
            return Err(bad());
        }
    }
    let mut branch = &r[42];
    for (i, (difficulty, max)) in HIGHER.into_iter().enumerate() {
        let id = p.script(&format!("difficulty_{difficulty}"), "static")?;
        let cmp = p.scripts[id].root.arg(0)?;
        if !branch.builtin("if")
            || branch.arg(0)?.kind != Kind::Call(id)
            || !cmp.builtin("=")
            || !cmp.arg(0)?.builtin("game_difficulty_get")
            || !named(cmp.arg(1)?, (difficulty, i + 2))
        {
            return Err(bad());
        }
        let commands = branch.arg(1)?.arg(0)?;
        if !branch.arg(1)?.builtin("begin")
            || !commands.builtin("begin")
            || commands.args.len() != 3
        {
            return Err(bad());
        }
        for (e, target) in commands.args.iter().zip(TARGETS) {
            if !e.builtin("object_set_shield")
                || !named(e.arg(0)?, target)
                || !real(e.arg(1)?, max as f32)
            {
                return Err(bad());
            }
        }
        if i == 0 {
            branch = branch.arg(2)?;
        }
    }
    mark(p, &r[44], BLOWN)?;
    let clear = p.script("objective_2_clear", "dormant")?;
    let next = p.script("objective_3_set", "dormant")?;
    let done = p.scripts[clear].root.arg(2)?;
    let show = p.scripts[next].root.arg(3)?;
    if !r[51].wakes(clear)
        || !r[52].wakes(next)
        || !done.builtin("objectives_finish_up_to")
        || done.arg(0)?.kind != Kind::Literal(1)
        || sleep(p.scripts[next].root.arg(0)?)? != 30
        || !show.builtin("objectives_show_up_to")
        || show.arg(0)?.kind != Kind::Literal(2)
        || !save(&r[53])
        || sleep(&r[55])? != 1
        || poll(&r[58])? != 1
        || !query(r[58].arg(0)?, "=", "device_get_position", DOOR, 1.)
    {
        return Err(bad());
    }
    for (i, op, value) in [
        (56, "device_set_power", 1.),
        (57, "device_set_position", 1.),
        (59, "device_set_power", 0.),
    ] {
        if !r[i].builtin(op) || !named(r[i].arg(0)?, DOOR) || !real(r[i].arg(1)?, value) {
            return Err(bad());
        }
    }
    Ok(Reactor {
        group,
        names: names.len(),
        delay: sleep(&r[46])?,
    })
}
