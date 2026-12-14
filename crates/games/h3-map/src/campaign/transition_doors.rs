//! Bind the lock script by named machine placement and zone readiness.
//! The door between the first two BSPs exists only once in the scenario.
use super::*;

/// One device_set_position_immediate in the concurrent lock script.
#[derive(Debug)]
pub struct Door {
    /// Source script expression.
    pub expression: TagId,
    /// Object name and index in the scenario object_names table.
    pub name: String,
    /// Name index in the source scenario.
    pub object_name: usize,
    /// Corresponding machine placement and its manual BSP mask.
    pub machine: usize,
    /// Manual structure mask on the source machine.
    pub mask: u32,
    /// Normalized value passed to the setter.
    pub position: f32,
}

/// One readiness wait, its device commands, then any folder retirements.
/// A phase with no commands still represents an authored synchronization.
#[derive(Debug)]
pub struct LockPhase {
    /// Zone index the readiness test observes.
    pub zone: usize,
    /// Require full activation instead of a loading indication.
    pub fully_active: bool,
    /// Ticks between readiness checks.
    pub interval: i16,
    /// Commands issued once the readiness test succeeds.
    pub doors: Vec<Door>,
    /// Source folders cleared after the door commands.
    pub retiring_folders: Vec<usize>,
}

fn device(mission: &Mission, call: &Expr) -> Result<Door> {
    let bad = || invalid(format!("invalid lock command at {:?}", call.id));
    let [object, value] = call.args.as_slice() else {
        return Err(bad());
    };
    let (Kind::Literal(index), Kind::Literal(bits)) = (object.kind, value.kind) else {
        return Err(bad());
    };
    let position = f32::from_bits(bits);
    if !call.builtin("device_set_position_immediate")
        || object.ty != "device"
        || value.ty != "real"
        || !(0.0..=1.0).contains(&position)
    {
        return Err(bad());
    }
    let object_name = (index >> 16) as usize;
    let scenario = fields(&mission.scenario.root);
    let names = scenario.block("object_names")?;
    let row = names.get(object_name).ok_or_else(bad)?;
    let name = row.text("name").ok_or_else(bad)?;
    let machine = usize::try_from(fields(row).int("placement_index")?).map_err(|_| bad())?;
    let placement = scenario.block("machines")?.get(machine).ok_or_else(bad)?;
    let p = fields(placement);
    if !object.named(&name)
        || row.enum_name("type") != Some("machine")
        || p.int("name_index")? != object_name as i64
        || placement.enum_name("bsp_policy") != Some("manual_bsp_index")
    {
        return Err(bad());
    }
    let mask = p.u32("manual_bsp_flags")?;
    super::super::check_mask(mask, mission.bsps.len())?;
    Ok(Door {
        expression: call.id,
        name,
        object_name,
        machine,
        mask,
        position,
    })
}

fn check_wait(expr: &Expr, zone: usize, active: bool) -> Result<i16> {
    let getter = if active {
        "current_zone_set_fully_active"
    } else {
        "current_zone_set"
    };
    if expr.builtin("sleep_until")
        && let [condition, period] = expr.args.as_slice()
        && condition.builtin(">=")
        && let [read, index] = condition.args.as_slice()
        && read.builtin(getter)
        && read.args.is_empty()
        && index.ty == "long"
        && index.kind == Kind::Literal(zone as u32)
        && let Some(interval) = period.short()
        && interval > 0
    {
        return Ok(interval);
    }
    Err(invalid(format!("expected a {getter} wait for zone {zone}")))
}

pub(super) fn read(
    mission: &Mission,
    program: &Program,
    route: &MissionRoute<'_>,
    startup: &[Expr],
    [switch, retirement, lakebed, factory, lake_a, floodship]: [&Switch; 6],
) -> Result<Vec<LockPhase>> {
    let script = program.script("gs_lock_doors", "dormant")?;
    if !startup
        .iter()
        .take_while(|e| !e.builtin("sleep_until"))
        .any(|e| e.wakes(script))
    {
        return Err(invalid("missing startup wake of gs_lock_doors"));
    }
    let (skip, mut body) = program.scripts[script]
        .root
        .args
        .split_first()
        .ok_or_else(|| invalid("missing gs_lock_doors body"))?;
    if !skip.builtin("if")
        || !skip.arg(0)?.builtin(">=")
        || !skip.arg(0)?.arg(0)?.builtin("current_zone_set")
        || skip.arg(0)?.arg(1)?.kind != Kind::Literal(mission.zones.len() as u32)
        || !skip.arg(1)?.builtin("sleep_forever")
    {
        return Err(invalid("unexpected lock script zone guard"));
    }
    let mut phases = Vec::new();
    for (zone, active, names) in [
        (switch.from, false, &["door_sm_wt02"][..]),
        (switch.from, true, &["door_sm_wt02"][..]),
        (switch.to, false, &["door_sm_wt02"][..]),
        (switch.to, true, &["door_sm_lb01"][..]),
        (
            retirement.to,
            false,
            &["door_sm_wt02", "door_sm_lb01", "door_sm_tr03"][..],
        ),
        (retirement.to, true, &[][..]),
        (lakebed.to, false, &["door_sm_lb01", "door_sm_tr03"][..]),
        (
            lakebed.to,
            true,
            &["door_sm_lb01", "door_lg_ab01", "door_lg_ab05"][..],
        ),
        (
            factory.to,
            false,
            &["door_sm_lb01", "door_lg_ab01", "door_lg_ab05"][..],
        ),
        (factory.to, true, &[][..]),
        (lake_a.to, false, &["door_lg_ab01"][..]),
        (lake_a.to, true, &["door_lg_ab05"][..]),
        (floodship.to, false, &["door_lg_ab05"][..]),
        (floodship.to, true, &[][..]),
    ] {
        let [wait, debug, rest @ ..] = body else {
            return Err(invalid("truncated zone door commands"));
        };
        let interval = check_wait(wait, zone, active)?;
        if !debug.builtin("if") || !debug.arg(0)?.named("debug") || !debug.arg(1)?.builtin("print")
        {
            return Err(invalid("unexpected action before a zone door command"));
        }
        body = rest;
        let mut doors = Vec::new();
        for &expected in names {
            let (call, rest) = body
                .split_first()
                .ok_or_else(|| invalid("missing door command"))?;
            let door = device(mission, call)?;
            if door.name != expected {
                return Err(invalid(format!("expected command for {expected}")));
            }
            doors.push(door);
            body = rest;
        }
        let mut retiring_folders = Vec::new();
        let release = match (zone, active) {
            (n, false) if n == retirement.to => Some((switch, "workertown")),
            (n, false) if n == lakebed.to => Some((retirement, "warehouse")),
            (n, false) if n == factory.to => Some((lakebed, "trans_a")),
            (n, false) if n == lake_a.to => Some((factory, "lakebed_b")),
            (n, false) if n == floodship.to => Some((lake_a, "factory_arm_b")),
            _ => None,
        };
        if let Some((previous, area)) = release {
            (retiring_folders, body) = retire(mission, route, script, previous, area, body)?;
        }
        phases.push(LockPhase {
            zone,
            fully_active: active,
            interval,
            doors,
            retiring_folders,
        });
    }
    Ok(phases)
}

fn retire<'a>(
    mission: &Mission,
    route: &MissionRoute<'_>,
    script: usize,
    switch: &Switch,
    area: &str,
    mut body: &'a [Expr],
) -> Result<(Vec<usize>, &'a [Expr])> {
    // The commit shapes share one enabling ID. A single disable must
    // cover the entire list, not just the first matching trigger volume.
    for entries in [&switch.commit, &switch.prepare] {
        let (call, rest) = body
            .split_first()
            .ok_or_else(|| invalid("missing switch disable"))?;
        let Some((
            _,
            ZoneAction::Enable {
                name_id,
                enabled: false,
            },
        )) = route
            .zones
            .iter()
            .find(|(site, _)| site.script == script && site.call.id == call.id)
        else {
            return Err(invalid("expected prior switch disable"));
        };
        if entries.is_empty() || entries.iter().any(|t| t.name_id != *name_id) {
            return Err(invalid("inconsistent prior switch names"));
        }
        body = rest;
    }
    let mut folders = Vec::new();
    let rows = fields(&mission.scenario.root).block("editor_folders")?;
    let prefixes: &[&str] = match area {
        "workertown" | "warehouse" => &["bp", "sc", "cr"],
        "trans_a" | "lakebed_b" => &["sc", "cr"],
        "factory_arm_b" => &["cr"],
        _ => return Err(invalid("unexpected retirement area")),
    };
    for prefix in prefixes {
        let name = format!("{prefix}_{area}");
        let (call, rest) = body
            .split_first()
            .ok_or_else(|| invalid("missing folder retirement"))?;
        if call.builtin("object_destroy_folder")
            && let [arg] = call.args.as_slice()
            && arg.ty == "folder"
            && arg.named(&name)
            && let Kind::Literal(i) = arg.kind
            && rows.get(i as usize).and_then(|r| r.text("name")).as_deref() == Some(name.as_str())
        {
            folders.push(i as usize);
        } else {
            return Err(invalid(format!("expected retirement of {name}")));
        }
        body = rest;
    }
    Ok((folders, body))
}

impl LockPhase {
    /// The direct members of each object_destroy_folder, in script order.
    /// Rows identify source placement blocks, including unnamed objects.
    /// A nested or otherwise unsupported folder needs explicit resolution
    /// before it is safe to retire its contents.
    pub fn retiring_placements(&self, mission: &Mission) -> Result<Vec<(&'static str, usize)>> {
        let root = &mission.scenario.root;
        let folders = fields(root).block("editor_folders")?;
        let mut out = Vec::new();
        for &folder in &self.retiring_folders {
            if folder >= folders.len()
                || folders
                    .iter()
                    .any(|r| r.int("parent_folder_index") == Some(folder as i64))
            {
                return Err(invalid("invalid or nested retirement folder"));
            }
            for field in &root.def.fields {
                let Some(rows) = root.block(&field.name) else {
                    continue;
                };
                for (i, row) in rows.iter().enumerate() {
                    if row.int("editor_folder_index") != Some(folder as i64) {
                        continue;
                    }
                    let kind = match field.name.as_str() {
                        "bipeds" => "bipeds",
                        "scenery" => "scenery",
                        "crates" => "crates",
                        other => {
                            return Err(invalid(format!("unsupported retirement block {other}")));
                        }
                    };
                    out.push((kind, i));
                }
            }
        }
        Ok(out)
    }
}
