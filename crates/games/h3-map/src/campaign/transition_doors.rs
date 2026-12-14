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
    /// Structure mask authorized by the source machine policy.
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
    {
        return Err(bad());
    }
    let mask = match placement.enum_name("bsp_policy") {
        Some("manual_bsp_index") => p.u32("manual_bsp_flags")?,
        Some("default")
            if name == "door_sm_wh01"
                && p.int("origin_bsp_index")? == 1
                && p.u32("can_attach_to_bsp_flags")? == 2 =>
        {
            2
        }
        _ => return Err(bad()),
    };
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

impl Warehouse {
    /// Static door states shared by placement commands and the joined AI graph.
    /// The other Warehouse doors have distinct dependencies and stay separate.
    pub fn corridor(&self, mission: &Mission, p: &Program) -> Result<[Door; 2]> {
        let bad = || invalid("unverified Workertown/Warehouse corridor");
        let active = |e: &Expr| e.builtin("current_zone_set_fully_active") && e.args.is_empty();
        let script = p.script("gs_door_positions", "continuous")?;
        let [wait, cases_ref, done] = p.scripts[script].root.args.as_slice() else {
            return Err(bad());
        };
        let wt = p.script("gs_wt_doors", "static")?;
        let wh = p.script("gs_wh_doors", "static")?;
        let state = wait.arg(0)?.arg(1)?;
        let Kind::Global(slot) = state.kind else {
            return Err(bad());
        };
        if !wait.builtin("sleep_until")
            || !wait.arg(0)?.builtin("!=")
            || !active(wait.arg(0)?.arg(0)?)
            || wait.arg(1)?.short() != Some(1)
            || !state.named("g_current_zone_set_active")
            || p.globals.get(slot).and_then(|g| g.root.short()) != Some(100)
            || !done.builtin("set")
            || done.arg(0)?.kind != state.kind
            || !active(done.arg(1)?)
        {
            return Err(bad());
        }
        // A compiled if/else arm may carry a single expression in a begin.
        fn arm(mut e: &Expr) -> &Expr {
            while e.builtin("begin") && e.args.len() == 1 {
                e = &e.args[0];
            }
            e
        }
        let mut cases = cases_ref;
        for zone in 0..=1 {
            let test = cases.arg(0)?;
            let calls = arm(cases.arg(1)?);
            if !cases.builtin("if")
                || !test.builtin("=")
                || !active(test.arg(0)?)
                || test.arg(1)?.kind != Kind::Literal(zone)
                || !calls.builtin("begin")
                || !calls.arg(0)?.builtin("if")
                || !calls.arg(0)?.arg(0)?.named("debug")
                || !calls.arg(1)?.builtin("set")
                || calls.arg(2)?.kind != Kind::Call(wt)
                || calls.arg(3)?.kind != Kind::Call(wh)
            {
                return Err(bad());
            }
            cases = arm(cases.arg(2)?);
        }
        let wt_door = device(mission, p.scripts[wt].root.arg(1)?)?;
        let wh_door = device(mission, p.scripts[wh].root.arg(1)?)?;
        let seam = self
            .locks
            .get(2)
            .and_then(|p| p.doors.first())
            .ok_or_else(bad)?;
        if (
            wt_door.name.as_str(),
            wt_door.machine,
            wt_door.mask,
            wt_door.position,
        ) != ("door_sm_wt01", 0, 1, 0.875)
            || (
                wh_door.name.as_str(),
                wh_door.machine,
                wh_door.mask,
                wh_door.position,
            ) != ("door_sm_wh01", 11, 2, 1.0)
            || (seam.name.as_str(), seam.machine, seam.mask, seam.position)
                != ("door_sm_wt02", 1, 3, 0.75)
            || (self.switch.from, self.switch.to, self.retirement.to) != (0, 1, 2)
        {
            return Err(bad());
        }
        // Reject other writers to the same devices. The lock script closes
        // the shared door only on retirement, in a different H2 structure.
        for door in [&wt_door, &wh_door, seam] {
            let expected = if door.machine == seam.machine { 4 } else { 1 };
            if p.scripts
                .iter()
                .flat_map(|s| s.root.walk())
                .filter(|e| e.ty == "device" && e.named(&door.name))
                .count()
                != expected
            {
                return Err(bad());
            }
        }
        Ok([wt_door, wh_door])
    }
}
