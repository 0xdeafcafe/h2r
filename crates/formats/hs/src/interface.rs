//! A catalogue for a build that has a map and no executable
//! (docs/formats/hs/haloscript.md, "Without the executable").
//!
//! [`Catalog::of_map`] holds the script language's type names, the
//! signatures of the calls a cutscene is made of ([`CALLS`]), and what the
//! map's own scripts show of every other builtin. A builtin neither knows
//! has no name, so a script can't call it.

use std::collections::{BTreeMap, BTreeSet};

use crate::expression::global_word;
use crate::{Builtin, Catalog, Datum, RETAIL_BUILTINS, Result, Scenario, invalid};

/// The script types, by index.
const TYPES: [&str; 62] = [
    "unparsed",
    "special form",
    "function name",
    "passthrough",
    "void",
    "boolean",
    "real",
    "short",
    "long",
    "string",
    "script",
    "string_id",
    "unit_seat_mapping",
    "trigger_volume",
    "cutscene_flag",
    "cutscene_camera_point",
    "cutscene_title",
    "cutscene_recording",
    "device_group",
    "ai",
    "ai_command_list",
    "ai_command_script",
    "ai_behavior",
    "ai_orders",
    "starting_profile",
    "conversation",
    "structure_bsp",
    "navpoint",
    "point reference",
    "style",
    "hud_message",
    "object_list",
    "sound",
    "effect",
    "damage",
    "looping_sound",
    "animation_graph",
    "damage_effect",
    "object_definition",
    "bitmap",
    "shader",
    "render model",
    "structure definition",
    "lightmap definition",
    "game_difficulty",
    "team",
    "actor_type",
    "hud_corner",
    "model_state",
    "network_event",
    "object",
    "unit",
    "vehicle",
    "weapon",
    "device",
    "scenery",
    "object_name",
    "unit_name",
    "vehicle_name",
    "weapon_name",
    "device_name",
    "scenery_name",
];

const KINDS: [&str; 6] = [
    "startup",
    "dormant",
    "continuous",
    "static",
    "stub",
    "command_script",
];

/// How many globals the executable has.
const EXTERNAL_GLOBALS: usize = 0x41d;

/// Type indices that name something a script refers to.
pub mod names {
    pub const SCRIPT: u16 = 10;
    pub const STRING_ID: u16 = 11;
    pub const TRIGGER_VOLUME: u16 = 13;
    pub const CUTSCENE_FLAG: u16 = 14;
    pub const CUTSCENE_CAMERA_POINT: u16 = 15;
    pub const CUTSCENE_TITLE: u16 = 16;
    pub const CUTSCENE_RECORDING: u16 = 17;
    pub const SOUND: u16 = 32;
    pub const EFFECT: u16 = 33;
    pub const LOOPING_SOUND: u16 = 35;
    pub const ANIMATION_GRAPH: u16 = 36;
    pub const DAMAGE_EFFECT: u16 = 37;
    pub const BITMAP: u16 = 39;
    pub const RENDER_MODEL: u16 = 41;
    pub const OBJECT: u16 = 50;
    pub const OBJECT_NAME: u16 = 56;
    pub const UNIT_NAME: u16 = 57;
    pub const VEHICLE_NAME: u16 = 58;
    pub const WEAPON_NAME: u16 = 59;
    pub const DEVICE_NAME: u16 = 60;
    pub const SCENERY_NAME: u16 = 61;
}

const ANY: u16 = 3;
const VOID: u16 = 4;
const BOOL: u16 = 5;
const REAL: u16 = 6;
const SHORT: u16 = 7;
const STRING: u16 = 9;
const LIST: u16 = 31;
const NAME: u16 = names::STRING_ID;
const FLAG: u16 = names::CUTSCENE_FLAG;
const TITLE: u16 = names::CUTSCENE_TITLE;
const SND: u16 = names::SOUND;
const EFFE: u16 = names::EFFECT;
const LSND: u16 = names::LOOPING_SOUND;
const JMAD: u16 = names::ANIMATION_GRAPH;
const OBJECT: u16 = names::OBJECT;
const UNIT: u16 = 51;

/// A builtin's index, name, return type and arguments. `None` for one that
/// reads its own arguments.
type Call = (u16, &'static str, u16, Option<&'static [u16]>);

/// The calls a cutscene is made of.
const CALLS: &[Call] = &[
    (0, "begin", ANY, None),
    (1, "begin_random", ANY, None),
    (2, "if", ANY, None),
    (4, "set", ANY, None),
    (5, "and", BOOL, None),
    (6, "or", BOOL, None),
    (7, "+", REAL, None),
    (8, "-", REAL, None),
    (9, "*", REAL, None),
    (13, "=", BOOL, None),
    (15, ">", BOOL, None),
    (16, "<", BOOL, None),
    (17, ">=", BOOL, None),
    (18, "<=", BOOL, None),
    (19, "sleep", VOID, None),
    (20, "sleep_forever", VOID, None),
    (21, "sleep_until", VOID, None),
    (22, "wake", VOID, None),
    (24, "unit", UNIT, None),
    (25, "not", BOOL, Some(&[BOOL])),
    (27, "print", VOID, Some(&[STRING])),
    (28, "players", LIST, Some(&[])),
    (37, "list_get", OBJECT, Some(&[LIST, SHORT])),
    (40, "effect_new", VOID, Some(&[EFFE, FLAG])),
    (
        41,
        "effect_new_on_object_marker",
        VOID,
        Some(&[EFFE, OBJECT, NAME]),
    ),
    (46, "object_create", VOID, Some(&[names::OBJECT_NAME])),
    (48, "object_create_anew", VOID, Some(&[names::OBJECT_NAME])),
    (52, "object_destroy", VOID, Some(&[OBJECT])),
    (57, "object_hide", VOID, Some(&[OBJECT, BOOL])),
    (
        74,
        "objects_attach",
        VOID,
        Some(&[OBJECT, NAME, OBJECT, NAME]),
    ),
    (
        95,
        "object_uses_cinematic_lighting",
        VOID,
        Some(&[OBJECT, BOOL]),
    ),
    (
        96,
        "cinematic_lighting_set_primary_light",
        VOID,
        Some(&[REAL; 5]),
    ),
    (
        97,
        "cinematic_lighting_set_secondary_light",
        VOID,
        Some(&[REAL; 5]),
    ),
    (
        98,
        "cinematic_lighting_set_ambient_light",
        VOID,
        Some(&[REAL; 3]),
    ),
    (105, "object_teleport", VOID, Some(&[OBJECT, FLAG])),
    (
        138,
        "recording_play",
        BOOL,
        Some(&[UNIT, names::CUTSCENE_RECORDING]),
    ),
    (
        139,
        "recording_play_and_delete",
        BOOL,
        Some(&[UNIT, names::CUTSCENE_RECORDING]),
    ),
    (141, "recording_kill", VOID, Some(&[UNIT])),
    (199, "unit_get_custom_animation_time", SHORT, Some(&[UNIT])),
    (200, "unit_stop_custom_animation", VOID, Some(&[UNIT])),
    (
        201,
        "custom_animation",
        BOOL,
        Some(&[UNIT, JMAD, NAME, BOOL]),
    ),
    (
        202,
        "custom_animation_loop",
        BOOL,
        Some(&[UNIT, JMAD, NAME, BOOL]),
    ),
    (
        203,
        "custom_animation_relative",
        BOOL,
        Some(&[UNIT, JMAD, NAME, BOOL, OBJECT]),
    ),
    (
        204,
        "custom_animation_relative_loop",
        BOOL,
        Some(&[UNIT, JMAD, NAME, BOOL, OBJECT]),
    ),
    (
        206,
        "unit_custom_animation_at_frame",
        BOOL,
        Some(&[UNIT, JMAD, NAME, BOOL, SHORT]),
    ),
    (
        220,
        "unit_set_emotional_state",
        VOID,
        Some(&[UNIT, NAME, REAL, SHORT]),
    ),
    (449, "camera_control", VOID, Some(&[BOOL])),
    (
        450,
        "camera_set",
        VOID,
        Some(&[names::CUTSCENE_CAMERA_POINT, SHORT]),
    ),
    (460, "camera_set_field_of_view", VOID, Some(&[REAL, SHORT])),
    (474, "player_enable_input", VOID, Some(&[BOOL])),
    (552, "fade_in", VOID, Some(&[REAL, REAL, REAL, SHORT])),
    (553, "fade_out", VOID, Some(&[REAL, REAL, REAL, SHORT])),
    (554, "cinematic_start", VOID, Some(&[])),
    (555, "cinematic_stop", VOID, Some(&[])),
    (558, "cinematic_show_letterbox", VOID, Some(&[BOOL])),
    (560, "cinematic_set_title", VOID, Some(&[TITLE])),
    (563, "cinematic_subtitle", VOID, Some(&[NAME, REAL])),
    (597, "sound_impulse_start", VOID, Some(&[SND, OBJECT, REAL])),
    (603, "sound_impulse_stop", VOID, Some(&[SND])),
    (
        606,
        "sound_looping_start",
        VOID,
        Some(&[LSND, OBJECT, REAL]),
    ),
    (607, "sound_looping_stop", VOID, Some(&[LSND])),
    (609, "sound_looping_set_scale", VOID, Some(&[LSND, REAL])),
    (
        610,
        "sound_looping_set_alternate",
        VOID,
        Some(&[LSND, BOOL]),
    ),
    (705, "cinematic_screen_effect_start", VOID, Some(&[BOOL])),
    (
        706,
        "cinematic_screen_effect_set_depth_of_field",
        VOID,
        Some(&[REAL; 7]),
    ),
    (709, "cinematic_screen_effect_stop", VOID, Some(&[])),
    (
        873,
        "cinematic_clone_players_weapon",
        VOID,
        Some(&[OBJECT, NAME, NAME]),
    ),
];

/// What a script says when it calls one builtin, for a catalogue that does
/// not know it: [`Catalog::signature`] gives it and [`Catalog::teach`] takes
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub index: u16,
    pub name: String,
    pub returns: u16,
    /// Its arguments' types. `None` for one that reads its own arguments.
    pub takes: Option<Vec<u16>>,
}

/// What the map's calls of one builtin show of it.
#[derive(Default)]
struct Seen {
    /// The argument types of the calls: one shape, if they agree.
    shapes: BTreeSet<Vec<u16>>,
    returns: BTreeSet<u16>,
}

impl Catalog {
    /// The catalogue for compiling into `scenario` with no executable at
    /// hand: [`CALLS`], the host's builtins, and the builtins the map's own
    /// scripts call, as those calls have them. A learnt builtin takes the
    /// arguments every call of it has. When they differ it takes any, each
    /// checked against the map's as the compiler does for `begin`.
    ///
    /// It has no evaluator addresses: [`Scenario::unrunnable`] needs the
    /// executable's.
    pub fn of_map(scenario: &Scenario) -> Result<Self> {
        let mut functions = vec![
            Builtin {
                descriptor: 0,
                return_type: ANY,
                flags: 2,
                evaluate: 0,
                usage: None,
                parameters: Vec::new(),
                name: None,
            };
            RETAIL_BUILTINS
        ];
        for &(index, name, returns, parameters) in CALLS {
            let f = &mut functions[usize::from(index)];
            f.name = Some(name.to_owned());
            f.return_type = returns;
            if let Some(p) = parameters {
                f.flags = 0;
                f.parameters = p.to_vec();
            }
        }

        let mut globals: BTreeMap<u16, BTreeSet<u16>> = BTreeMap::new();
        let mut calls: BTreeMap<u16, Seen> = BTreeMap::new();
        for n in scenario.nodes().iter().filter(|n| n.live()) {
            if n.global() {
                let index = global_word(n.data())?;
                if index & 0x8000 != 0 {
                    globals
                        .entry(index & 0x7fff)
                        .or_default()
                        .insert(n.opcode());
                }
                continue;
            }
            if n.atom() || n.script_call() {
                continue;
            }
            let index = n.opcode();
            if functions
                .get(usize::from(index))
                .is_none_or(|f| f.name.is_some())
            {
                continue;
            }
            let head = scenario.node(Datum(n.data()))?;
            let name = scenario.string(head.string_offset())?;
            // A converted call in a retail slot has arguments of its own.
            if crate::marked::find(name).is_some_and(|m| m.claims_slot(index)) {
                continue;
            }
            let mut shape = Vec::new();
            let mut next = head.next();
            while next != Datum::NULL {
                let argument = scenario.node(next)?;
                shape.push(argument.value_type());
                next = argument.next();
            }
            let seen = calls.entry(index).or_default();
            seen.shapes.insert(shape);
            seen.returns.insert(n.value_type());
        }
        for (index, seen) in calls {
            let f = &mut functions[usize::from(index)];
            // A type the map has it as is one the interpreter can give.
            // Void says least, as anything can be thrown away.
            let returns = seen.returns.iter().copied();
            f.return_type = returns
                .clone()
                .find(|t| *t != VOID && *t != ANY)
                .or_else(|| returns.clone().next())
                .unwrap_or(ANY);
            if seen.shapes.len() == 1 {
                f.flags = 0;
                f.parameters = seen.shapes.into_iter().next().unwrap_or_default();
            }
        }
        for (index, name) in scenario.builtin_names()? {
            if let Some(f) = functions.get_mut(usize::from(index)) {
                f.name = Some(name);
            }
        }

        let mut external_global_types = vec![ANY; EXTERNAL_GLOBALS];
        for (index, types) in globals {
            if let (Some(slot), Some(&only), 1) = (
                external_global_types.get_mut(usize::from(index)),
                types.first(),
                types.len(),
            ) {
                *slot = only;
            }
        }
        Ok(Catalog {
            functions,
            types: TYPES.map(str::to_owned).to_vec(),
            script_kinds: KINDS.map(str::to_owned).to_vec(),
            external_global_types,
        }
        .with_host_builtins())
    }

    /// How builtin `index` is called, if it has a name.
    pub fn signature(&self, index: u16) -> Option<Signature> {
        let f = self.functions.get(usize::from(index))?;
        Some(Signature {
            index,
            name: f.name.clone()?,
            returns: f.return_type,
            takes: (f.flags & 2 == 0).then(|| f.parameters.clone()),
        })
    }

    /// Give builtin `known.index` the signature `known`. One that has another
    /// name keeps it, and the call is refused.
    pub fn teach(&mut self, known: &Signature) -> Result<()> {
        let types = self.types.len();
        let mut said = known.takes.iter().flatten().chain([&known.returns]);
        if said.any(|t| usize::from(*t) >= types) {
            return Err(invalid(format!("{}: unknown type", known.name)));
        }
        let f = self
            .functions
            .get_mut(usize::from(known.index))
            .ok_or_else(|| invalid(format!("unknown builtin index {}", known.index)))?;
        if let Some(name) = f.name.as_ref().filter(|n| **n != known.name) {
            return Err(invalid(format!("builtin {} is {name}, not {}", known.index, known.name)));
        }
        f.name = Some(known.name.clone());
        f.return_type = known.returns;
        f.flags = if known.takes.is_some() { 0 } else { 2 };
        f.parameters = known.takes.clone().unwrap_or_default();
        Ok(())
    }
}

#[cfg(test)]
#[path = "interface_tests.rs"]
mod tests;
