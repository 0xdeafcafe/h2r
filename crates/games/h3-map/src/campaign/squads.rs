//! Source squads placed in Sierra 117, Floodgate and Halo. This module
//! checks the actual call predicates, then follows the selected source
//! blocks and their tag references. It does not schedule or spawn AI.

use super::scripts::{Expr, Kind, sierra_117_scripts};
use super::{Error, H3Map, Mission, Opening, Result, Struct, TagId, fields, reference};
use std::collections::BTreeSet;
use std::io::{Read, Seek};

#[path = "squads_hangar.rs"]
pub mod hangar;

#[path = "squads_ark.rs"]
mod ark;
pub use ark::{BOWL_SNIPERS, read_ark_bowl};

#[path = "squads_ark_second.rs"]
mod ark_second;
#[path = "squads_ark_transport.rs"]
pub mod ark_transport;
pub use ark_second::{BOWL_BLINDNESS, BOWL_COMBAT, BOWL_PACK, BOWL_STAND, read_ark_second};

#[path = "squads_grunt.rs"]
mod grunt;
pub use grunt::{GRUNT_CAMP, read_grunt_camp};

#[path = "squads_path_a.rs"]
mod path_a;
pub use path_a::{PATH_A, read_path_a};

#[path = "squads_substation.rs"]
mod substation;
pub use substation::{SUBSTATION, read_substation};

#[path = "squads_ambush.rs"]
mod ambush;
pub use ambush::{AMBUSH, read_ambush};

#[path = "squads_path_b.rs"]
mod path_b;
pub use path_b::{PATH_B, read_path_b};

#[path = "squads_storm.rs"]
mod storm;
#[path = "squads_storm_convoy.rs"]
pub mod convoy;
pub use storm::{Storm, read_storm};

#[path = "squads_summit.rs"]
mod summit;
pub use summit::{Summit, SummitAction, SummitGate, read_summit};

#[path = "squads_tower.rs"]
pub mod tower;

#[path = "squads_cell_c.rs"]
pub mod cell_c;

#[path = "squads_disposal.rs"]
pub mod disposal;

#[path = "squads_workertown.rs"]
mod workertown;
pub use workertown::{
    CombatWaves, Distance, FloodWave, PureStep, PureWaves, WarehouseRoom, Wave, Workertown,
    WorkertownExit, WorkertownWaves, read_floodgate_combat, read_floodgate_wave, read_lakebed_pure,
    read_warehouse_room, read_workertown, read_workertown_exit, read_workertown_waves,
};

/// A validated world-space command target.
pub struct CommandPoint {
    /// Name within its point set.
    pub name: String,
    /// World coordinates.
    pub position: [f32; 3],
    /// Yaw and pitch.
    pub facing: [f32; 2],
}

/// The source condition enclosing one ai_place call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Condition {
    /// An unconditional call in the encounter body.
    Always,
    /// The negation of game_is_cooperative.
    Solo,
    /// An inclusive upper bound on game_coop_player_count.
    AtMostPlayers(u32),
    /// game_difficulty_get is at most normal.
    NormalOrLower,
    /// game_difficulty_get is at least heroic.
    HeroicOrHigher,
}

/// One encounter's selected squads and ancestors, retaining sparse source indices.
#[derive(Debug, Clone)]
pub struct Allies {
    /// Only referenced groups and their ancestors, in source order.
    pub groups: Vec<Group>,
    /// In encounter placement order.
    pub squads: Vec<Squad>,
}

/// A referenced squad group, including its parent link.
#[derive(Debug, Clone)]
pub struct Group {
    /// Original row number within the containing source block.
    pub index: usize,
    /// Source name.
    pub name: String,
    /// Source squad group index, or -1 for a root.
    pub parent: i16,
    /// Initial AI objective index, or -1.
    pub objective: i16,
}

/// One script-selected squad in the source scenario.
#[derive(Debug, Clone)]
pub struct Squad {
    /// Original row number within the containing source block.
    pub index: usize,
    /// Source name.
    pub name: String,
    /// Validated script predicate.
    pub condition: Condition,
    /// Salted datum of the ai_place call.
    pub expression: TagId,
    /// Raw source flags.
    pub flags: u32,
    /// Team enum, retaining the default team value.
    pub team: i16,
    /// Source squad group index, or -1 for a root.
    pub parent: i16,
    /// Initial AI zone index, independent of the active structure zone set.
    pub zone: i16,
    /// Source trigger index, or -1.
    pub trigger: i16,
    /// Initial AI objective index, or -1.
    pub objective: i16,
    /// Task index within the objective, or -1.
    pub task: i16,
    /// All source fireteams in order.
    pub fireteams: Vec<Fireteam>,
}

/// A checked scenario palette reference and the tag it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Palette {
    /// Original row number within the containing source block.
    pub index: usize,
    /// Salted datum in the mission map.
    pub id: TagId,
    /// Unprefixed path from the source tag table.
    pub path: String,
}

/// Fireteam defaults or a start’s overrides. An absent palette index is None.
#[derive(Debug, Clone)]
pub struct Loadout {
    /// Character palette selection.
    pub character: Option<Palette>,
    /// Primary weapon palette selection.
    pub primary: Option<Palette>,
    /// Secondary weapon palette selection.
    pub secondary: Option<Palette>,
    /// Equipment palette selection.
    pub equipment: Option<Palette>,
    /// Vehicle palette selection.
    pub vehicle: Option<Palette>,
    /// Source grenade type.
    pub grenades: i16,
    /// Vehicle variant name, empty if unset.
    pub vehicle_variant: String,
}

/// One fireteam. The source has a single authored count and a separate difficulty mask.
#[derive(Debug, Clone)]
pub struct Fireteam {
    /// Original row number within the containing source block.
    pub index: usize,
    /// Difficulty bits in source order. Zero is preserved.
    pub place_on: u16,
    /// Authored normal_difficulty_count.
    pub count: i16,
    /// Source major upgrade policy.
    pub major_upgrade: i16,
    /// Palette selections on this row only, before inheritance.
    pub loadout: Loadout,
    /// Placement script index, or -1.
    pub script: i16,
    /// Authored activity name, empty if unset.
    pub activity_name: String,
    /// Source activity enum.
    pub activity: i16,
    /// All source starts, before any count or difficulty selection.
    pub starts: Vec<Start>,
}

/// One starting location in the coordinate frame and BSP named by the source.
#[derive(Debug, Clone)]
pub struct Start {
    /// Original row number within the containing source block.
    pub index: usize,
    /// Source name.
    pub name: String,
    /// Original name string ID.
    pub name_sid: u32,
    /// Difficulty bits in source order. Zero is preserved.
    pub place_on: u16,
    /// Raw source flags.
    pub flags: u32,
    /// Authored position in world units.
    pub position: [f32; 3],
    /// Authored yaw and pitch in radians.
    pub facing: [f32; 2],
    /// Authored roll in radians.
    pub roll: f32,
    /// Source structure index.
    pub bsp: i16,
    /// Reference frame index, -1 for world space.
    pub reference_frame: i16,
    /// Source seat type.
    pub seat: i16,
    /// Palette selections on this row only, before inheritance.
    pub loadout: Loadout,
    /// Actor variant name, empty if unset.
    pub actor_variant: String,
    /// Initial movement distance in source world units.
    pub movement_distance: f32,
    /// Authored initial movement mode, including flying Drone starts.
    pub movement_mode: i16,
    /// Number of swarm members at this location.
    pub swarm_count: i16,
    /// Placement script index, or -1.
    pub script: i16,
    /// Authored activity name, empty if unset.
    pub activity_name: String,
    /// Source activity enum.
    pub activity: i16,
    /// Source activity variant index.
    pub activity_variant: i16,
}

fn invalid(reason: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("campaign squads: {reason}"))
}

fn builtin(e: &Expr, name: &str, ty: &str, arity: usize) -> bool {
    e.kind == Kind::Builtin
        && e.name.as_deref() == Some(name)
        && e.ty == ty
        && e.args.len() == arity
}

fn heroic(test: &Expr) -> bool {
    builtin(test, ">=", "boolean", 2)
        && builtin(&test.args[0], "game_difficulty_get", "game_difficulty", 0)
        && test.args[1].ty == "game_difficulty"
        && test.args[1].name.as_deref() == Some("heroic")
        && test.args[1].kind == Kind::Literal(0x0002_ffff)
        && test.args[1].args.is_empty()
}

fn placement(statement: &Expr) -> Result<(Condition, &Expr)> {
    let (condition, call) = if builtin(statement, "if", "void", 2) {
        let test = &statement.args[0];
        let condition = if builtin(test, "not", "boolean", 1)
            && builtin(&test.args[0], "game_is_cooperative", "boolean", 0)
        {
            Condition::Solo
        } else if builtin(test, "<=", "boolean", 2)
            && builtin(&test.args[0], "game_coop_player_count", "long", 0)
            && test.args[1].ty == "long"
            && let Kind::Literal(max) = test.args[1].kind
        {
            Condition::AtMostPlayers(max)
        } else if heroic(test)
        {
            Condition::HeroicOrHigher
        } else {
            return Err(invalid(format!(
                "unexpected placement predicate at {:?}",
                test.id
            )));
        };
        (condition, &statement.args[1])
    } else {
        (Condition::Always, statement)
    };
    if !builtin(call, "ai_place", "void", 1) {
        return Err(invalid(format!(
            "expected a direct ai_place at {:?}",
            call.id
        )));
    }
    Ok((condition, call))
}

fn placements(body: &[Expr]) -> Result<Vec<(usize, Condition, TagId)>> {
    let expected = [
        ("sq_johnson_marines", Condition::Always),
        ("sq_arbiter", Condition::Solo),
        ("sq_marines", Condition::AtMostPlayers(2)),
    ];
    checked_placements(body, &expected)
}

fn checked_placements(
    body: &[Expr],
    expected: &[(&str, Condition)],
) -> Result<Vec<(usize, Condition, TagId)>> {
    let calls: Vec<_> = body
        .iter()
        .filter(|row| {
            row.walk()
                .any(|e| e.kind == Kind::Builtin && e.name.as_deref() == Some("ai_place"))
        })
        .collect();
    if calls.len() != expected.len() {
        return Err(invalid(format!(
            "{} placement statements, expected {}",
            calls.len(),
            expected.len()
        )));
    }
    calls
        .into_iter()
        .zip(expected.iter().copied())
        .map(|(stmt, (name, predicate))| {
            let (condition, call) = placement(stmt)?;
            let arg = &call.args[0];
            if condition != predicate
                || arg.ty != "ai"
                || arg.name.as_deref() != Some(name)
                || !arg.args.is_empty()
            {
                return Err(invalid(format!(
                    "expected {name} under {predicate:?} at {:?}",
                    call.id
                )));
            }
            match arg.kind {
                Kind::Literal(word) if word >> 16 == 0x2000 => {
                    Ok(((word & 0xffff) as usize, condition, call.id))
                }
                _ => Err(invalid(format!("invalid squad operand for {name}"))),
            }
        })
        .collect()
}

const JUNGLE: [(&str, Condition); 4] = [
    ("sq_jw_phantom_01", Condition::Always),
    ("sq_jw_phantom_05", Condition::Always),
    ("sq_jw_u_cov_01", Condition::Always),
    ("sq_jw_u_grunts_01", Condition::HeroicOrHigher),
];

/// The route reader has validated the volume wait, diagnostic and control
/// assignment. The placement run ends at the very next one-tick sleep.
fn jungle_placements(body: &[Expr], gate: TagId) -> Result<Vec<(usize, Condition, TagId)>> {
    let i = body
        .iter()
        .position(|e| e.id == gate)
        .ok_or_else(|| invalid("missing tv_jw_03 wait in enc_jungle_walk"))?;
    let Some([first, second, debug, third, fourth, sleep]) = body.get(i + 3..i + 9) else {
        return Err(invalid("truncated placements after tv_jw_03"));
    };
    if body[..i + 3]
        .iter()
        .flat_map(Expr::walk)
        .any(|e| e.kind == Kind::Builtin && e.name.as_deref() == Some("ai_place"))
        || !builtin(first, "ai_place", "void", 1)
        || !builtin(second, "ai_place", "void", 1)
        || !builtin(debug, "if", "void", 2)
        || !matches!(debug.args[0].kind, Kind::Global(_))
        || debug.args[0].name.as_deref() != Some("debug")
        || debug.args[0].ty != "boolean"
        || !builtin(&debug.args[1], "print", "void", 1)
        || debug.args[1].args[0].ty != "string"
        || !matches!(debug.args[1].args[0].kind, Kind::Literal(_))
        || !builtin(third, "ai_place", "void", 1)
        || !builtin(fourth, "if", "void", 2)
        || !builtin(sleep, "sleep", "void", 1)
        || sleep.args[0].ty != "short"
        || sleep.args[0].kind != Kind::Literal(0x0001_ffff)
    {
        return Err(invalid("unexpected placement sequence after tv_jw_03"));
    }
    checked_placements(&body[i + 3..i + 8], &JUNGLE)
}

fn number(row: &Struct, field: &str) -> Result<i16> {
    i16::try_from(fields(row).int(field)?).map_err(|_| invalid(format!("invalid {field}")))
}

fn difficulty_mask(row: &Struct) -> Result<u16> {
    let mask = fields(row).u32("place_on")?;
    if mask & !0xf != 0 {
        return Err(invalid(format!(
            "unknown place_on difficulty bits in {mask:#x}"
        )));
    }
    Ok(mask as u16)
}

fn name(row: &Struct, field: &str) -> Result<String> {
    row.text(field).ok_or_else(|| fields(row).missing(field))
}

fn checked(index: i16, count: usize, field: &str) -> Result<Option<usize>> {
    match index {
        -1 => Ok(None),
        i if i >= 0 && (i as usize) < count => Ok(Some(i as usize)),
        _ => Err(invalid(format!(
            "{field} index {index} outside {count} rows"
        ))),
    }
}

fn finite<const N: usize>(row: &Struct, field: &str) -> Result<[f32; N]> {
    row.floats(field)
        .and_then(|v| v.try_into().ok())
        .filter(|v: &[f32; N]| v.iter().all(|x| x.is_finite()))
        .ok_or_else(|| invalid(format!("invalid {field}")))
}

struct Reader<'a, R> {
    map: &'a H3Map<R>,
    scenario: &'a Struct,
    members: &'a [super::ZoneMember],
    allow_world_starts: bool,
}

impl<R: Read + Seek> Reader<'_, R> {
    fn string(&self, row: &Struct, field: &str) -> Result<String> {
        let id = fields(row).u32(field)?;
        if id == 0 {
            return Ok(String::new());
        }
        self.map
            .string_id(id)
            .map(str::to_owned)
            .ok_or_else(|| invalid(format!("unknown {field} string ID {id:#x}")))
    }

    fn palette(
        &self,
        row: &Struct,
        field: &str,
        table: &str,
        tag: &str,
        group: &str,
    ) -> Result<Option<Palette>> {
        let palette = fields(self.scenario).block(table)?;
        let Some(index) = checked(number(row, field)?, palette.len(), field)? else {
            return Ok(None);
        };
        let id = reference(self.map, &palette[index], tag, group)?;
        let path = self
            .map
            .tag_name(id)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| invalid(format!("unnamed {group} at {table}[{index}]")))?;
        Ok(Some(Palette {
            index,
            id,
            path: path.into(),
        }))
    }

    fn loadout(&self, row: &Struct) -> Result<Loadout> {
        let weapon = |field| self.palette(row, field, "weapon_palette", "weapon", "weap");
        Ok(Loadout {
            character: self.palette(
                row,
                "character_type_index",
                "character_palette",
                "character",
                "char",
            )?,
            primary: weapon("initial_weapon_index")?,
            secondary: weapon("initial_secondary_weapon_index")?,
            equipment: self.palette(
                row,
                "initial_equipment_index",
                "equipment_palette",
                "equipment",
                "eqip",
            )?,
            vehicle: self.palette(
                row,
                "vehicle_type_index",
                "vehicle_palette",
                "vehicle",
                "vehi",
            )?,
            grenades: number(row, "grenade_type")?,
            vehicle_variant: self.string(row, "vehicle_variant_name")?,
        })
    }

    fn script(&self, row: &Struct) -> Result<i16> {
        let index = number(row, "placement_script_index")?;
        let scripts = fields(self.scenario).block("scripts")?;
        let expected = match checked(index, scripts.len(), "placement script")? {
            Some(i) => {
                if scripts[i].enum_name("script_type") != Some("command_script")
                    || scripts[i].enum_name("return_type") != Some("void")
                    || !fields(&scripts[i]).block("parameters")?.is_empty()
                {
                    return Err(invalid(format!("invalid placement command script {i}")));
                }
                name(&scripts[i], "script_name")?
            }
            None => String::new(),
        };
        if name(row, "placement_script_name")? != expected {
            return Err(invalid(format!("placement script {index} name mismatch")));
        }
        // The Storm tank-room teams keep a point-set selection with
        // activity none and no waypoints. There is no patrol to execute.
        let point_set = number(row, "point_set_index")?;
        let inactive = self.map.header().name == "040_voi" && point_set == 2
            && number(row, "activity")? == 0
            && matches!(self.string(row, "activity_name")?.as_str(), "" | "stand");
        let camp = self.map.header().name == "010_jungle"
            && self.members.iter().map(|m| m.bsp_index).eq([2, 3, 4])
            && grunt::patrol(row)?;
        let station = self.map.header().name == "010_jungle"
            && self.members.iter().map(|m| m.bsp_index).eq([4, 5, 6, 10, 12])
            && substation::patrol(row)?;
        let bowl = self.map.header().name == "070_waste" && ark::patrol(row)?;
        let hangar = self.map.header().name == "020_base" && hangar::inactive(row)?;
        let right = self.map.header().name == "020_base" && point_set == 4
            && number(row, "activity")? == 0 && fields(row).block("points")?.is_empty();
        if !camp && !station && !bowl && !hangar && !right && (!fields(row).block("points")?.is_empty() || (point_set != -1 && !inactive)) {
            return Err(invalid("unexpected patrol route in fireteam or start"));
        }
        Ok(index)
    }

    fn start(&self, index: usize, row: &Struct) -> Result<Start> {
        let f = fields(row);
        let bsp = number(row, "bsp_index")?;
        let roll = f.f32("roll")?;
        let movement_distance = f.f32("initial_movement_distance")?;
        let movement_mode = number(row, "initial_movement_mode")?;
        let interior = self.map.header().name == "100_citadel"
            && self.members.iter().map(|m| m.bsp_index).eq([5, 6, 7]);
        let swarm_count = number(row, "swarm_count")?;
        // Some infantry starts, including the Bowl 2 snipers, have no BSP hint.
        // The encounter readers check the precise squad and BSP after decoding.
        let world_start = self.allow_world_starts && bsp == -1;
        if !world_start && !self.members.iter().any(|m| m.bsp_index == bsp as usize) {
            return Err(invalid(format!(
                "start {index} lies outside its encounter in BSP {bsp}"
            )));
        }
        if !roll.is_finite()
            || number(row, "reference_frame_index")? != -1
            || !movement_distance.is_finite()
            || movement_distance < 0.0
            || swarm_count < 0
            || (self.map.header().name != "050_floodvoi"
                && ((!interior && movement_distance != 0.0) || swarm_count != 0))
            || (movement_mode != 0 && !(interior && bsp == 7 && movement_mode == 2))
            || number(row, "emitter_vehicle_index")? != -1
            || number(row, "giant_body_index")? != -1
            || number(row, "biped_body_index")? != -1
        {
            return Err(invalid(format!(
                "unexpected pose, movement or attachment at start {index}"
            )));
        }
        Ok(Start {
            index,
            bsp,
            roll,
            movement_distance,
            movement_mode,
            swarm_count,
            name: self.string(row, "name")?,
            name_sid: f.u32("name")?,
            place_on: difficulty_mask(row)?,
            flags: f.u32("flags")?,
            position: finite(row, "position")?,
            facing: finite(row, "facing")?,
            reference_frame: number(row, "reference_frame_index")?,
            seat: number(row, "seat_type")?,
            loadout: self.loadout(row)?,
            actor_variant: self.string(row, "actor_variant_name")?,
            script: self.script(row)?,
            activity_name: self.string(row, "activity_name")?,
            activity: number(row, "activity")?,
            activity_variant: number(row, "activity_variant")?,
        })
    }

    fn fireteam(&self, index: usize, row: &Struct, allow_empty: bool) -> Result<Fireteam> {
        let f = fields(row);
        let count = number(row, "normal_difficulty_count")?;
        let starts = f
            .block("starting_locations")?
            .iter()
            .enumerate()
            .map(|(i, start)| self.start(i, start))
            .collect::<Result<Vec<_>>>()?;
        let loadout = self.loadout(row)?;
        if count < 0 || (count == 0 && !allow_empty)
            || count as usize > starts.len()
            || starts
                .iter()
                .any(|s| s.loadout.character.is_none() && loadout.character.is_none())
        {
            return Err(invalid(format!(
                "fireteam {index}: invalid count or missing character"
            )));
        }
        Ok(Fireteam {
            index,
            count,
            starts,
            loadout,
            place_on: difficulty_mask(row)?,
            major_upgrade: number(row, "major_upgrade")?,
            script: self.script(row)?,
            activity_name: self.string(row, "activity_name")?,
            activity: number(row, "activity")?,
        })
    }

    fn squad(&self, index: usize, condition: Condition, expression: TagId, empty: Option<(usize, usize)>) -> Result<Squad> {
        let scenario = fields(self.scenario);
        let row = scenario
            .block("squads")?
            .get(index)
            .ok_or_else(|| invalid(format!("missing squad {index}")))?;
        let f = fields(row);
        let flags = f.u32("flags")?;
        // Pre-placed actors would bypass the script conditions checked above.
        if flags & (1 << 4) != 0 {
            return Err(invalid(format!(
                "scripted squad {index} is initially placed"
            )));
        }
        let zone = number(row, "initial_zone_index")?;
        checked(zone, scenario.block("zones")?.len(), "zone")?;
        let trigger = number(row, "trigger_index")?;
        let triggers = scenario.block("triggers")?;
        // Script-placed squads on these missions use zero even when
        // there is no AI trigger table. Never bind it to row zero.
        let trigger = if matches!(self.map.header().name.as_str(), "020_base" | "040_voi" | "050_floodvoi" | "070_waste" | "100_citadel" | "120_halo")
            && triggers.is_empty()
            && trigger == 0
        {
            -1
        } else {
            checked(trigger, triggers.len(), "trigger")?;
            trigger
        };
        let objective = number(row, "initial_objective_index")?;
        let task = number(row, "initial_task_index")?;
        let objectives = scenario.block("ai_objectives")?;
        let tasks = match checked(objective, objectives.len(), "objective")? {
            Some(i) => fields(&objectives[i]).block("tasks")?.len(),
            None => 0,
        };
        checked(task, tasks, "task")?;
        let fireteams = f
            .block("fire_teams")?
            .iter()
            .enumerate()
            .map(|(i, team)| self.fireteam(i, team, empty == Some((index, i))))
            .collect::<Result<Vec<_>>>()?;
        if fireteams.is_empty() {
            return Err(invalid(format!("squad {index} has no fireteams")));
        }
        Ok(Squad {
            index,
            condition,
            expression,
            zone,
            trigger,
            objective,
            task,
            fireteams,
            name: name(row, "name")?,
            flags,
            team: number(row, "team")?,
            parent: number(row, "parent_squad_group_index")?,
        })
    }
}

fn squad_groups(root: &Struct) -> Result<Vec<Group>> {
    fields(root)
        .block("squad_groups")?
        .iter()
        .enumerate()
        .map(|(index, row)| {
            Ok(Group {
                index,
                name: name(row, "name")?,
                parent: number(row, "parent_index")?,
                objective: number(row, "initial_objective_index")?,
            })
        })
        .collect()
}

fn ancestors(groups: &[Group], parents: impl IntoIterator<Item = i16>) -> Result<Vec<Group>> {
    let mut selected = BTreeSet::new();
    for mut parent in parents {
        let mut chain = BTreeSet::new();
        while let Some(i) = checked(parent, groups.len(), "squad group")? {
            if !chain.insert(i) {
                return Err(invalid(format!("cycle at squad group {i}")));
            }
            selected.insert(i);
            parent = groups[i].parent;
        }
    }
    Ok(selected.into_iter().map(|i| groups[i].clone()).collect())
}

/// Read the original placement calls in enc_chief_crater and the squads
/// they select. This validates conditions without choosing a player count.
/// Every start retains its own palette overrides, including unset indices.
pub fn read<R: Read + Seek>(map: &H3Map<R>, mission: &Mission) -> Result<Allies> {
    let scripts = sierra_117_scripts(map, mission)?;
    let body = &scripts.program.scripts[scripts.encounter].root.args;
    let end = body
        .iter()
        .position(|e| e.id == scripts.before.expression)
        .ok_or_else(|| invalid("missing first crater gate"))?;
    let calls = placements(&body[..end])?;
    // The script reader checks each AI literal against the named scenario
    // row. Cross-check our direct calls against its complete nested walk.
    if !calls
        .iter()
        .map(|(i, _, _)| *i)
        .eq(scripts.squads.iter().copied())
    {
        return Err(invalid("unexpected nested placement in opening"));
    }
    read_calls(map, mission, &scripts.placement, calls)
}

/// Read the four direct placements after tv_jw_03 in enc_jungle_walk.
/// Retain the authored difficulty condition, alternative starts, vehicles
/// and command-script indices without evaluating or executing them.
pub fn read_jungle_walk<R: Read + Seek>(map: &H3Map<R>, mission: &Mission) -> Result<Allies> {
    let scripts = sierra_117_scripts(map, mission)?;
    let route = scripts.jungle_route(map, mission)?;
    let gate = route
        .jungle
        .last()
        .filter(|step| step.name == "tv_jw_03")
        .ok_or_else(|| invalid("missing Jungle Walk objective 3"))?;
    // jungle_route checks that this is a unique dormant script woken by
    // the mission, and binds its waits to this scenario's trigger volumes.
    let script = scripts
        .program
        .scripts
        .iter()
        .find(|s| s.name == "enc_jungle_walk")
        .ok_or_else(|| invalid("missing enc_jungle_walk"))?;
    let calls = jungle_placements(&script.root.args, gate.gate.expression)?;
    let rows = fields(&mission.scenario.root).block("squads")?;
    for (&(index, _, id), (name, _)) in calls.iter().zip(JUNGLE) {
        if rows.get(index).and_then(|row| row.text("name")).as_deref() != Some(name) {
            return Err(invalid(format!(
                "expected {name} in squad {index} at {id:?}"
            )));
        }
    }
    read_calls(map, mission, &scripts.placement, calls)
}

pub(super) fn read_calls<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    calls: Vec<(usize, Condition, TagId)>,
) -> Result<Allies> {
    read_zone_calls(map, mission, &opening.members, calls, false)
}

pub(super) fn read_zone_calls<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    members: &[super::ZoneMember],
    calls: Vec<(usize, Condition, TagId)>,
    allow_world_starts: bool,
) -> Result<Allies> {
    read_calls_with_empty(map, mission, members, calls, allow_world_starts, None)
}

// Read an explicitly known zero-quota row, preserving its starts so
// the caller can validate it before lowering to single-count H2 rows.
fn read_calls_with_empty<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    members: &[super::ZoneMember],
    calls: Vec<(usize, Condition, TagId)>,
    allow_world_starts: bool,
    empty: Option<(usize, usize)>,
) -> Result<Allies> {
    let reader = Reader {
        map,
        scenario: &mission.scenario.root,
        members,
        allow_world_starts,
    };
    let squads = calls
        .into_iter()
        .map(|(i, cond, id)| reader.squad(i, cond, id, empty))
        .collect::<Result<Vec<_>>>()?;
    let source = fields(reader.scenario);
    let all = squad_groups(reader.scenario)?;
    let groups = ancestors(&all, squads.iter().map(|s| s.parent))?;
    for g in &groups {
        checked(
            g.objective,
            source.block("ai_objectives")?.len(),
            "group objective",
        )?;
    }
    Ok(Allies { groups, squads })
}

#[cfg(test)]
#[path = "squads_tests.rs"]
mod tests;

#[path = "squads_control.rs"]
mod control;
pub use control::{ControlRoom, read_control_room};
