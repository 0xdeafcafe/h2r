//! Bind the crater branch by nested calls, preserving the original source
//! tree for each conditional and every script outside the selected segment.
use super::{Expr, Kind, Mission, Opening, Program, Result, Struct, TagId, fields, invalid};
use crate::H3Map;
use std::collections::BTreeSet;
use std::io::{Read, Seek};

#[path = "route.rs"]
mod route;
pub use route::{Ambush, GruntCamp, JungleRoute, Objective};
pub(in crate::campaign) use route::{assignment, objectives};

/// A sleep_until on a named player volume.
#[derive(Debug)]
pub struct Wait {
    /// Expression to resume at, including its salt.
    pub expression: TagId,
    /// Source index in trigger_volumes.
    pub volume: usize,
    /// Authored sleep interval.
    pub interval: i16,
}

/// Conservative dependencies. Neither branch predicates nor the relative
/// timing of concurrent scripts are evaluated.
#[derive(Debug, Default)]
pub struct Dependencies {
    /// Script indices reached by calls and script-valued operands.
    pub scripts: BTreeSet<usize>,
    /// Scenario global indices, including initializer dependencies.
    pub globals: BTreeSet<usize>,
    /// Live expression datums in these branches, excluding call head tokens.
    pub expressions: BTreeSet<TagId>,
    /// Engine operations by source opcode and name.
    pub builtins: BTreeSet<(u16, String)>,
}

/// Static source bindings for Chief's Crater.
#[derive(Debug)]
pub struct OpeningScripts {
    /// Every source script and global, including other insertions.
    pub program: Program,
    /// The two startup script indices, in table order.
    pub startup: [usize; 2],
    /// Directed team pairs declared before the mission dispatch, in order.
    pub allegiances: Vec<[u16; 2]>,
    /// Independent continuous threads, in table order.
    pub continuous: Vec<usize>,
    /// Dependencies of the startups up to the two boundary waits.
    pub opening: Dependencies,
    /// Dependencies of the continuous threads, separately from startup.
    pub background: Dependencies,
    /// Source zone, profiles and starting positions.
    pub placement: Opening,
    /// Script index of the insertion at point zero.
    pub insertion: usize,
    /// Global the insertion writes and the mission waits on.
    pub insertion_global: usize,
    /// Script index of the encounter woken by the mission.
    pub encounter: usize,
    /// Squads named by ai_place before the first volume gate, in source order.
    /// Their conditions remain in the encounter tree.
    pub squads: Vec<usize>,
    /// Trigger before the encounter's first save request.
    pub before: Wait,
    /// Scenario global set to one before the save request.
    pub control_global: usize,
    /// The encounter's first game_save expression. Other threads can also save.
    pub save: TagId,
    /// First wait after that request, to distinguish resumption from restart.
    pub resume: Wait,
}

impl Expr {
    pub(in crate::campaign) fn named(&self, name: &str) -> bool {
        self.name.as_deref() == Some(name)
    }

    pub(in crate::campaign) fn builtin(&self, name: &str) -> bool {
        self.kind == Kind::Builtin && self.named(name)
    }

    pub(in crate::campaign) fn arg(&self, i: usize) -> Result<&Expr> {
        self.args
            .get(i)
            .ok_or_else(|| invalid(format!("missing argument {i} at {:?}", self.id)))
    }

    pub(in crate::campaign) fn short(&self) -> Option<i16> {
        match self.kind {
            Kind::Literal(v) if self.ty == "short" => Some((v >> 16) as i16),
            _ => None,
        }
    }

    pub(in crate::campaign) fn wakes(&self, index: usize) -> bool {
        self.builtin("wake")
            && self
                .args
                .first()
                .is_some_and(|a| a.kind == Kind::Script(index))
    }

    pub(in crate::campaign) fn global_set(&self, name: &str) -> Result<usize> {
        if self.builtin("set") && self.args.len() == 2 && self.arg(1)?.short() == Some(1) {
            let var = self.arg(0)?;
            if let Kind::Global(i) = var.kind
                && var.named(name)
                && var.ty == "short"
            {
                return Ok(i);
            }
        }
        Err(invalid(format!(
            "expected assignment of one to {name} at {:?}",
            self.id
        )))
    }
}

impl Program {
    pub(in crate::campaign) fn script(&self, name: &str, kind: &str) -> Result<usize> {
        let mut hits = self
            .scripts
            .iter()
            .enumerate()
            .filter(|(_, s)| s.name == name);
        match (hits.next(), hits.next()) {
            (Some((i, s)), None) if s.schedule == Some(kind) && s.root.builtin("begin") => Ok(i),
            _ => Err(invalid(format!("expected one {kind} script {name}"))),
        }
    }

    // Stop traversal at an authored argument boundary without editing the
    // source. The visited sets terminate recursive calls and cyclic wakeups.
    fn dependencies(&self, roots: &[usize], limits: &[(TagId, usize)]) -> Dependencies {
        let mut out = Dependencies::default();
        let mut queue: Vec<_> = roots
            .iter()
            .map(|&i| {
                out.scripts.insert(i);
                &self.scripts[i].root
            })
            .collect();
        while let Some(node) = queue.pop() {
            if !out.expressions.insert(node.id) {
                continue;
            }
            match node.kind {
                Kind::Builtin => {
                    out.builtins
                        .insert((node.opcode, node.name.clone().unwrap()));
                }
                Kind::Script(i) | Kind::Call(i) if out.scripts.insert(i) => {
                    queue.push(&self.scripts[i].root)
                }
                Kind::Global(i) if out.globals.insert(i) => queue.push(&self.globals[i].root),
                _ => {}
            }
            let count = limits
                .iter()
                .find(|(id, _)| *id == node.id)
                .map_or(node.args.len(), |(_, n)| *n);
            queue.extend(node.args.iter().take(count));
        }
        out
    }
}

pub(in crate::campaign) fn wait<R: Read + Seek>(
    map: &H3Map<R>,
    volumes: &[Struct],
    expr: &Expr,
    name: &str,
) -> Result<Wait> {
    player_wait(map, volumes, expr, expr.arg(0)?, name)
}

pub(in crate::campaign) fn player_wait<R: Read + Seek>(
    map: &H3Map<R>,
    volumes: &[Struct],
    expr: &Expr,
    test: &Expr,
    name: &str,
) -> Result<Wait> {
    if expr.builtin("sleep_until")
        && expr.args.len() == 2
        && let Some(interval) = expr.arg(1)?.short()
        && interval > 0
        && let [volume] = test.args.as_slice()
        && test.builtin("volume_test_players")
        && volume.ty == "trigger_volume"
        && volume.named(name)
        && let Kind::Literal(raw) = volume.kind
        && let Some(row) = volumes.get((raw >> 16) as usize)
        && map.string_id(fields(row).u32("name")?) == Some(name)
    {
        return Ok(Wait {
            expression: expr.id,
            volume: (raw >> 16) as usize,
            interval,
        });
    }
    Err(invalid(format!(
        "expected wait for {name} at {:?}",
        expr.id
    )))
}

// Select a top-level call in the authored begin. A matching string or a
// nested debug-only call must not satisfy an unconditional checkpoint.
fn position(rows: &[Expr], name: &str, test: impl Fn(&Expr) -> bool) -> Result<usize> {
    rows.iter()
        .position(test)
        .ok_or_else(|| invalid(format!("missing {name}")))
}

/// Read Sierra's source script graph and bind insertion zero through the
/// encounter's next wait. This cannot establish when a snapshot succeeds.
pub fn sierra_117_scripts<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
) -> Result<OpeningScripts> {
    let placement = super::super::sierra_117_opening(map, mission)?;
    let scenario = &mission.scenario.root;
    let program = Program::read(scenario)?;
    let scheduled = |kind| {
        program
            .scripts
            .iter()
            .enumerate()
            .filter_map(|(i, s)| (s.schedule == Some(kind)).then_some(i))
            .collect::<Vec<_>>()
    };
    let startup: [usize; 2] = scheduled("startup")
        .try_into()
        .map_err(|_| invalid("expected two startups"))?;
    let continuous = scheduled("continuous");
    let segment = program.script("beginning_mission_segment", "startup")?;
    let mission = program.script("mission_jungle", "startup")?;
    let start = program.script("start", "static")?;
    let insertion = program.script("ins_chief_crater", "static")?;
    let encounter = program.script("enc_chief_crater", "dormant")?;
    let fade = program.script("md_cc_fade_in", "dormant")?;
    let title = program.script("cinematic_fade_to_title", "static")?;
    if !program.scripts[segment].root.args.iter().any(|e| {
        e.builtin("data_mine_set_mission_segment")
            && e.args
                .first()
                .is_some_and(|a| a.ty == "string" && a.named("mission_start"))
    }) {
        return Err(invalid("missing mission_start marker"));
    }
    let dispatch = &program.scripts[start].root.args;
    let branch = &dispatch[position(dispatch, "insertion dispatch", |e| e.builtin("if"))?];
    let eq = branch.arg(0)?;
    let body = branch.arg(1)?;
    if !eq.builtin("=")
        || !eq.arg(0)?.builtin("game_insertion_point_get")
        || eq.arg(1)?.short() != Some(0)
        || !body.builtin("begin")
        || body.arg(0)?.kind != Kind::Call(insertion)
    {
        return Err(invalid("point zero does not call ins_chief_crater"));
    }
    let ins = &program.scripts[insertion].root.args;
    let set = position(ins, "insertion index", |e| {
        e.builtin("set") && e.args.first().is_some_and(|a| a.named("g_insertion_index"))
    })?;
    let insertion_global = ins[set].global_set("g_insertion_index")?;
    let black = program.script("cinematic_snap_to_black", "static")?;
    if !ins[set + 1..].iter().any(|e| e.kind == Kind::Call(black)) {
        return Err(invalid("missing insertion transition"));
    }
    let main = &program.scripts[mission].root;
    let launch = position(&main.args, "player startup", |e| {
        e.builtin("if") && e.args.get(1).is_some_and(|a| a.kind == Kind::Call(start))
    })?;
    let mut allegiances = Vec::new();
    for call in main.args[..launch].iter().filter(|e| e.builtin("ai_allegiance")) {
        let [from, to] = call.args.as_slice() else {
            return Err(invalid("expected two allegiance operands"));
        };
        let team = |e: &Expr| match e.kind {
            Kind::Literal(raw) if e.ty == "team" => Ok((raw >> 16) as u16),
            _ => Err(invalid("expected literal allegiance team")),
        };
        allegiances.push([team(from)?, team(to)?]);
    }
    if allegiances.is_empty() {
        return Err(invalid("missing mission_jungle allegiances"));
    }
    let test = main.args[launch].arg(0)?;
    let players = test.arg(1)?;
    if !test.builtin("and")
        || !test.arg(0)?.builtin("not")
        || !test.arg(0)?.arg(0)?.named("editor")
        || !players.builtin(">")
        || players.arg(0)?.kind != Kind::Call(program.script("player_count", "static")?)
        || players.arg(1)?.short() != Some(0)
    {
        return Err(invalid("invalid startup player gate"));
    }
    let wait_index = main.arg(launch + 1)?;
    let wake = main.arg(launch + 2)?;
    let next = main.arg(launch + 3)?;
    for (row, op) in [(wait_index, ">="), (wake, "<=")] {
        let gate = row.arg(0)?;
        if !gate.builtin(op)
            || gate.arg(0)?.kind != Kind::Global(insertion_global)
            || gate.arg(1)?.short() != Some(1)
        {
            return Err(invalid("invalid encounter insertion gate"));
        }
    }
    if !wait_index.builtin("sleep_until")
        || !wake.builtin("if")
        || !wake.arg(1)?.wakes(encounter)
        || !next.builtin("sleep_until")
        || !next.arg(0)?.builtin("or")
        || !next.arg(0)?.arg(0)?.builtin("volume_test_players")
        || !next.arg(0)?.arg(0)?.arg(0)?.named("tv_enc_jungle_walk")
    {
        return Err(invalid("missing crater wake or next encounter wait"));
    }
    let enc = &program.scripts[encounter].root;
    let save_at = position(&enc.args, "game_save", |e| e.builtin("game_save"))?;
    let save = enc.arg(save_at)?;
    let gate = enc.args[..save_at]
        .iter()
        .rposition(|e| e.builtin("sleep_until"))
        .ok_or_else(|| invalid("no checkpoint gate"))?;
    if !save.args.is_empty()
        || gate + 1 >= save_at
        || !enc.args[..gate].iter().any(|e| e.wakes(fade))
        || !program.scripts[fade]
            .root
            .args
            .iter()
            .any(|e| e.kind == Kind::Call(title))
    {
        return Err(invalid("missing fade or invalid checkpoint sequence"));
    }
    let source_squads = fields(scenario).block("squads")?;
    let mut squads = Vec::new();
    for call in enc.args[..gate]
        .iter()
        .flat_map(Expr::walk)
        .filter(|e| e.builtin("ai_place"))
    {
        let arg = call.arg(0)?;
        let Kind::Literal(raw) = arg.kind else {
            return Err(invalid("nonliteral crater squad"));
        };
        let i = (raw & 0xffff) as usize;
        if arg.ty != "ai"
            || raw >> 16 != 0x2000
            || arg.name.is_none()
            || source_squads.get(i).and_then(|row| row.text("name")) != arg.name
        {
            return Err(invalid(format!("invalid squad at {:?}", arg.id)));
        }
        squads.push(i);
    }
    let control_global = enc.arg(save_at - 1)?.global_set("g_cc_obj_control")?;
    let volumes = fields(scenario).block("trigger_volumes")?;
    let before = wait(map, volumes, enc.arg(gate)?, "tv_cc_01")?;
    let resume = wait(map, volumes, enc.arg(save_at + 1)?, "tv_cc_02")?;
    let limits = [(branch.id, 2), (main.id, launch + 4), (enc.id, save_at + 2)];
    let opening = program.dependencies(&startup, &limits);
    let background = program.dependencies(&continuous, &[]);
    Ok(OpeningScripts {
        allegiances,
        placement,
        startup,
        continuous,
        insertion,
        insertion_global,
        encounter,
        squads,
        control_global,
        before,
        save: save.id,
        resume,
        opening,
        background,
        program,
    })
}
