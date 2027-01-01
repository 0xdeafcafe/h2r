//! Halo 3's builtins that Halo 2 lacks, or has another way. One of the
//! same name with the same arguments is not here: it is passed on.
//!
//! [`RENAMED`], [`SHORTER`] and [`ANSWERED`] are the rules that need no
//! code, [`rewrite`] the ones that do, and [`DROPPED`] what Halo 2 has no
//! place for. Whatever is in none of them is a stub too, and counted by
//! name the same.

use h3_map::campaign::scripts::{Expr, Kind};
use hs::casts::types;

use crate::films;
use crate::halo2::ty;
use crate::lines;
use crate::orders::Named;
use crate::screens;
use crate::script::{Frame, Translator, Value};
use crate::text::Node;
use crate::vignettes;
use crate::zones::CURRENT;

/// Another name for the same thing: Halo 3's, Halo 2's, and why.
pub const RENAMED: &[(&str, &str, &str)] = &[
    ("chud_cinematic_fade", "hud_cinematic_fade", "the HUD's own fade"),
    ("hud_deactivate_team_nav_point_flag", "deactivate_team_nav_point_flag", "the same marker"),
    ("flock_create", "flock_start", "a converted flock is in the level from the start, stopped"),
    ("flock_delete", "flock_stop", "it stays, and flies no more"),
    ("cs_vehicle_speed_instantaneous", "cs_vehicle_speed", "Halo 2 has one speed, reached in its own time"),
    ("cs_swarm_to", "cs_go_to", "a swarm goes as any actor does"),
    ("ai_migrate_infanty", "ai_migrate", "Halo 2 moves the vehicles' crews along"),
    ("ai_allegiance_break", "ai_allegiance_remove", "the same end to an alliance"),
    ("unit_set_emotion_by_name", "unit_set_emotional_state", "the same faces by name"),
    ("cinematic_show_letterbox_immediate", "cinematic_show_letterbox", "the bars come in their own time"),
];

/// The same call with fewer arguments: Halo 3's name, Halo 2's, how many of
/// the first ones it takes, and what goes.
pub const SHORTER: &[(&str, &str, usize, &str)] = &[
    ("cs_go_to_and_posture", "cs_go_to", 1, "Halo 2's actors take no posture"),
    ("cs_crouch", "cs_crouch", 1, "how long it takes to crouch"),
    ("cs_go_to_vehicle", "cs_go_to_vehicle", 1, "which seat: the actor takes a free one"),
    ("sound_impulse_start_with_subtitle", "sound_impulse_start", 3, "the subtitle, where the disc has no words"),
    ("sound_impulse_start_cinematic", "sound_impulse_start", 3, "where in a film it is heard"),
];

/// What a question is always answered with here, and why.
pub const ANSWERED: &[(&str, f32, &str)] = &[
    ("game_insertion_point_get", 0.0, "a mission starts at its start"),
    ("campaign_metagame_enabled", 0.0, "there is no scoring"),
    ("campaign_is_finished_normal", 0.0, "Halo 2's profile does not say"),
    ("campaign_is_finished_heroic", 0.0, "Halo 2's profile does not say"),
    ("campaign_is_finished_legendary", 0.0, "Halo 2's profile does not say"),
];

/// What a film is made of. A script of these whose film is not played
/// ([`films::skipped`]) ends at once and leaves the player as it found him.
pub use h3_map::campaign::played::{FILM, is_film};

/// Calls left out, by the part of Halo 3 they speak to. Each is counted.
pub const DROPPED: &[(&str, &[&str])] = &[
    ("the developers' own text and records", &["print", "cinematic_print", "data_mine_set_mission_segment"]),
    (
        "scoring and unlocking",
        &[
            "campaign_metagame_time_pause", "campaign_metagame_award_points",
            "campaign_metagame_award_primary_skull", "campaign_metagame_award_secondary_skull",
            "game_award_level_complete_achievements", "game_insertion_point_unlock",
        ],
    ),
    (
        "Halo 3's renderer",
        &[
            "render_autoexposure_instant", "render_weather", "render_atmosphere_fog", "render_patchy_fog", "render_depth_of_field_enable",
            "render_cinematic_motion_blur", "motion_blur", "texture_camera_enable_dynamic_lights",
        ],
    ),
    // The next call says at what.
    ("a texture camera that is aimed at nothing yet", &["texture_camera_on"]),
    (
        "how the player's controls ease in and out",
        &[
            "player_control_fade_in_all_input", "player_control_fade_out_all_input",
            "player_control_scale_all_input", "player_control_lock_gaze", "player_control_unlock_gaze",
            "player0_set_pitch", "player1_set_pitch", "player2_set_pitch", "player3_set_pitch",
        ],
    ),
    (
        "HUD parts and text the level does not have",
        &[
            "chud_show_arbiter_ai_navpoint", "chud_show_fire_grenades",
            "chud_show_spike_grenades", "chud_show_grenades", "chud_show_motion_sensor", "chud_show_shield",
            "chud_show_weapon_stats", "hud_set_training_text", "play_cortana_effect", "chud_cortana_suck",
            "cortana_effect_kill",
        ],
    ),
    (
        "loading and housekeeping Halo 2 does by itself",
        &[
            "prepare_to_switch_to_zone_set", "cinematic_zone_activate", "cinematic_zone_deactivate",
            "add_recycling_volume", "soft_ceiling_enable", "game_safe_to_respawn", "object_set_persistent",
            "object_set_always_active",
        ],
    ),
    (
        "what a film's own tags say here, or Halo 2's films do without",
        &[
            "cinematic_set", "cinematic_set_shot", "camera_set_cinematic", "cinematic_outro_start",
            "cinematic_object_create_cinematic_anchor", "cinematic_scripting_clean_up",
            "cinematic_lights_initialize_for_shot", "cinematic_lights_destroy",
            "cinematic_clips_initialize_for_shot", "cinematic_clips_destroy",
        ],
    ),
    // Said everywhere else ([`lines::rewrite`]).
    (
        "the lines of a film that is not played",
        &[
            "ai_play_line", "ai_play_line_at_player", "ai_play_line_on_object", "ai_play_line_on_point_set",
            "vs_play_line", "cs_play_line", "cs_play_sound", "vs_stop_sound",
        ],
    ),
    (
        "postures and other small things an actor does",
        &[
            "cs_draw", "cs_stow", "cs_posture_set", "cs_posture_exit", "cs_lower_weapon", "cs_walk", "cs_action",
            "cs_action_at_player", "cs_equipment", "cs_shoot_secondary_trigger", "cs_swarm_from",
            "cs_suppress_activity_termination", "cs_abort_on_vehicle_exit", "ai_activity_abort", "ai_activity_set",
            "ai_set_weapon_up", "ai_dont_do_avoidance", "ai_bring_forward", "ai_set_targeting_group", "vs_draw",
            "vs_stow", "vs_posture_set", "vs_posture_exit", "vs_lower_weapon", "vs_walk", "vs_action",
            "vs_action_at_player", "vs_action_at_object", "vs_swarm_from", "vs_abort_on_vehicle_exit",
        ],
    ),
    // Here a scene always goes on to its end, and does there what this would.
    ("what puts things right after a scene that was cut short", &["vs_set_cleanup_script"]),
];

/// Halo 2's place in a rule for a call named `name`.
pub fn renamed(name: &str) -> Option<&'static str> {
    RENAMED.iter().find(|r| r.0 == name).map(|r| r.1)
}

pub fn dropped(name: &str) -> bool {
    DROPPED.iter().any(|(_, names)| names.contains(&name))
}

fn boolean(node: Node) -> Value {
    Value::of(node, types::BOOLEAN)
}

fn statement(node: Node) -> Value {
    Value::of(node, types::VOID)
}

fn players() -> Node {
    Node::call("players", [])
}

/// A call that takes code to say in Halo 2's words. `None` leaves it to the
/// other rules.
pub fn rewrite<'a>(
    t: &mut Translator<'a>,
    name: &str,
    e: &'a Expr,
    frame: Option<&Frame<'a, '_>>,
) -> Option<Value> {
    if let Some(played) = films::rewrite(t, name, e, frame) {
        return Some(played);
    }
    if let Some(said) = lines::rewrite(t, name, e, frame) {
        return Some(said);
    }
    if name.starts_with("vs_") {
        return vignettes::rewrite(t, name, e, frame);
    }
    let args = e.args.as_slice();
    Some(match (name, args) {
        // Halo 2 tests a list of objects, so the players are one.
        ("volume_test_players" | "volume_test_players_all", [volume]) => {
            let name = if name == "volume_test_players" { "volume_test_objects" } else { "volume_test_objects_all" };
            let volume = t.value(volume, t.type_index("trigger_volume"), frame);
            if volume.missing {
                return Some(t.nowhere(e));
            }
            boolean(Node::call(name, [volume.node, players()]))
        }
        ("game_coop_player_count", []) => Value::of(Node::call("list_count", [players()]), types::SHORT),
        ("current_zone_set" | "current_zone_set_fully_active", []) => {
            Value::of(Node::call(CURRENT, []), types::SHORT)
        }
        ("switch_zone_set", [zone]) => {
            let zone = t.literal_index(zone, frame)?;
            let Some(load) = t.zones.load(zone) else {
                t.counts.unplaced("a zone set that is not converted");
                return Some(t.nowhere(e));
            };
            statement(load)
        }
        ("zone_set_trigger_volume_enable", [volume, on]) => {
            let volume = t.token(volume, frame)?.to_owned();
            let on = t.value(on, types::BOOLEAN, frame);
            let set = t.zones.enable(&volume, &on.node, &t.names.volumes);
            statement(set.unwrap_or(Node::Nothing))
        }
        // Halo 2 also says which marker.
        ("hud_activate_team_nav_point_flag", [team, flag, height]) => {
            let team = t.value(team, t.type_index("team"), frame);
            let flag = t.value(flag, ty::CUTSCENE_FLAG, frame);
            let height = t.value(height, types::REAL, frame);
            if team.missing || flag.missing {
                return Some(t.nowhere(e));
            }
            let marker = Node::name("default");
            statement(Node::call("activate_team_nav_point_flag", [marker, team.node, flag.node, height.node]))
        }
        ("ai_set_objective", [who, objective]) => {
            let Some(Named::Objective(o)) = t.goal(objective, frame) else { return None };
            let who = t.token(who, frame)?;
            let Some(join) = t.goals.join(&t.names.cast, who, o) else { return Some(t.nowhere(e)) };
            statement(join)
        }
        ("ai_set_task_condition", [task, on]) => {
            let on = t.value(on, types::BOOLEAN, frame);
            // An objective is shut by the tasks all others are under.
            let tasks: Vec<_> = match t.goal(task, frame)? {
                Named::Task(o, task) => vec![(o, task)],
                Named::Objective(o) => t.names.objectives.all[o].roots.iter().map(|&task| (o, task)).collect(),
            };
            statement(t.goals.rule(&tasks, &on.node))
        }
        ("ai_task_status", [task]) => {
            let Some(Named::Task(o, task)) = t.goal(task, frame) else { return None };
            Value::of(t.goals.status((o, task)), types::SHORT)
        }
        // Halo 2 counts a squad or a group. These count who is in an
        // objective, or at a task.
        ("ai_task_count" | "ai_living_count" | "ai_body_count" | "ai_nonswarm_count", [who])
            if t.goal(who, frame).is_some() =>
        {
            match t.goal(who, frame)? {
                Named::Task(o, task) => {
                    let ty = if t.deciding { types::SHORT } else { types::REAL };
                    Value::of(t.goals.count((o, task), t.deciding), ty)
                }
                Named::Objective(o) => Value::of(t.goals.living(o), types::SHORT),
            }
        }
        ("ai_combat_status", [who]) if t.goal(who, frame).is_some() => {
            let (Named::Task(o, _) | Named::Objective(o)) = t.goal(who, frame)?;
            Value::of(t.goals.alert(o), types::SHORT)
        }
        // An empty vehicle is an object of the level, no AI's.
        ("ai_vehicle_get_from_starting_location" | "ai_vehicle_get" | "ai_vehicle_get_from_squad", [who, ..])
            if !t.ridden(who, frame).is_empty() =>
        {
            Value::of(Node::name(&t.ridden(who, frame)[0].object), types::OBJECT_NAME)
        }
        ("ai_erase", [who]) if !t.ridden(who, frame).is_empty() => {
            let gone = t.ridden(who, frame).into_iter().map(|r| Node::call("object_destroy", [Node::name(&r.object)]));
            let gone = Node::begin(gone.collect::<Vec<_>>());
            let who = t.token(who, frame).filter(|name| t.names.cast.value(name).is_some());
            statement(Node::begin(who.map(|name| Node::call("ai_erase", [Node::name(name)])).into_iter().chain([gone])))
        }
        ("ai_place", [who]) => place(t, who, None, frame)?,
        ("ai_place", [who, count]) => place(t, who, Some(count), frame)?,
        // Halo 2 has no folders: each object in one by its own name.
        ("object_create_folder" | "object_destroy_folder", [folder]) => {
            let folder = t.folder_of(folder, frame)?;
            statement(t.folder(folder, name == "object_create_folder"))
        }
        // Halo 2's effects and teleports go to a flag, so a flag of ours
        // stands on the point.
        ("effect_new_at_ai_point" | "effect_new_random", [effect, point]) => {
            let effect = t.value(effect, t.type_index("effect"), frame);
            let flags = flags_on(t, point, frame);
            if effect.missing || flags.is_empty() {
                return Some(t.nowhere(e));
            }
            statement(Node::call("effect_new", [effect.node, any_of(&flags)]))
        }
        ("object_teleport_to_ai_point" | "ai_teleport", [who, point]) => {
            let who = t.value(who, types::OBJECT, frame);
            let flags = flags_on(t, point, frame);
            if who.missing || who.unknown || flags.is_empty() {
                return Some(t.nowhere(e));
            }
            statement(Node::call("object_teleport", [who.node, any_of(&flags)]))
        }
        // Halo 2 chooses no point for a script: any of the set's will do.
        ("ai_random_smart_point" | "ai_nearest_point" | "ai_point_set_get_point", _) => {
            let points: Vec<_> = t.points(e, frame).into_iter().map(|p| t.names.points.name(p)).collect();
            if points.is_empty() {
                return Some(t.nowhere(e));
            }
            Value::of(any_of(&points), ty::POINT)
        }
        ("ai_get_point_count", [set]) => Value::number(t.points(set, frame).len() as f32, types::SHORT),
        // A new objective is a title row like a chapter's. Halo 2's HUD has
        // no place of its own for it, so it is shown where titles are.
        ("cinematic_set_chud_objective", [title]) => {
            let title = t.value(title, t.type_index("cutscene_title"), frame);
            if title.missing {
                return Some(t.nowhere(e));
            }
            statement(Node::call("cinematic_set_title", [title.node]))
        }
        // The exit by its own animation, as Halo 1's rule has it.
        ("unit_exit_vehicle", [unit]) => {
            let unit = t.value(unit, ty::UNIT, frame);
            statement(Node::call("unit_exit_vehicle", [unit.node, Node::atom("0")]))
        }
        // These two read a unit that is none as if it were one.
        ("unit_open" | "unit_close", [unit]) => {
            let unit = t.value(unit, ty::UNIT, frame);
            if unit.missing || unit.unknown || t.halo2.taking(name, 1).is_none() {
                return Some(t.nowhere(e));
            }
            let there = Node::call(">", [Node::call("list_count", [unit.node.clone()]), Node::atom("0")]);
            statement(Node::when(there, Node::call(name, [unit.node])))
        }
        // Halo 2's own `damage_object` takes a damage tag. This one takes
        // the section and how much, as Halo 3's does.
        ("damage_object", [object, section, amount]) => {
            let object = t.value(object, types::OBJECT, frame);
            let section = t.value(section, ty::STRING_ID, frame);
            let amount = t.value(amount, types::REAL, frame);
            if object.missing || object.unknown {
                return Some(t.nowhere(e));
            }
            statement(Node::call("object_damage_damage_section", [object.node, section.node, amount.node]))
        }
        ("cs_custom_animation", said @ [_, _, _, ..]) => match custom_animation(t, said, frame) {
            Some(played) => statement(played),
            None => t.nowhere(e),
        },
        // Halo 2's enemies all prefer a target, not one group alone.
        ("ai_prefer_target_ai", [_, target, on]) => {
            let target = t.value(target, types::OBJECT_LIST, frame);
            let on = t.value(on, types::BOOLEAN, frame);
            if target.missing || target.unknown {
                return Some(t.nowhere(e));
            }
            statement(Node::call("ai_prefer_target", [target.node, on.node]))
        }
        // The dead are the ones who came and do not live.
        ("ai_body_count", [who]) => {
            let who = t.value(who, types::AI, frame);
            if who.missing || who.unknown {
                return Some(t.nowhere(e));
            }
            let came = Node::call("ai_spawn_count", [who.node.clone()]);
            let live = Node::call("ai_living_count", [who.node]);
            Value::of(Node::call("-", [came, live]), types::REAL)
        }
        // On an actor of a film it makes what his visor reflects, which no
        // material here shows.
        (screens::AIM, [object, _, _]) if films::asked(object).is_some() => {
            t.counts.unplaced("the texture camera on an actor of a film, for his visor");
            t.nowhere(e)
        }
        (screens::AIM, [object, marker, angle]) => {
            let object = t.value(object, types::OBJECT, frame);
            let marker = t.value(marker, ty::STRING_ID, frame);
            let angle = t.value(angle, types::REAL, frame);
            if object.missing || object.unknown {
                return Some(t.nowhere(e));
            }
            let shown = t.screens.show(t.halo2, object.node, marker.node, angle.node);
            shown.map_or_else(|| t.nowhere(e), statement)
        }
        (screens::OFF, []) => {
            let off = t.screens.off(t.halo2);
            off.map_or_else(|| t.nowhere(e), statement)
        }
        ("script_started" | "script_finished", [script]) => {
            let script = t.token(script, frame)?.to_owned();
            t.followed(&script, name == "script_finished")?
        }
        _ => return None,
    })
}

/// An animation of a graph the import wrote, and whether to blend into it.
pub fn animation<'a>(
    t: &mut Translator<'a>,
    graph: &'a Expr,
    animation: &'a Expr,
    hold: &'a Expr,
    frame: Option<&Frame<'a, '_>>,
) -> Option<[Node; 3]> {
    let graph = t.value(graph, t.type_index("animation_graph"), frame);
    let animation = t.value(animation, ty::STRING_ID, frame);
    let hold = t.value(hold, types::BOOLEAN, frame);
    (!graph.missing).then_some([graph.node, animation.node, hold.node])
}

/// What a command script plays. Halo 2 also says how long to blend in, and
/// has no point to play it from: it is played where the actor stands.
pub fn custom_animation<'a>(
    t: &mut Translator<'a>,
    said: &'a [Expr],
    frame: Option<&Frame<'a, '_>>,
) -> Option<Node> {
    let [graph, name, hold, ..] = said else { return None };
    let [graph, name, hold] = animation(t, graph, name, hold, frame)?;
    Some(Node::call("cs_custom_animation", [graph, name, Node::atom("0.0"), hold]))
}

/// Halo 3 counts a squad's fireteams together, and places some of them only
/// on some difficulties: here each is a squad, asked for by itself.
fn place<'a>(
    t: &mut Translator<'a>,
    who: &'a Expr,
    count: Option<&'a Expr>,
    frame: Option<&Frame<'a, '_>>,
) -> Option<Value> {
    let count = count.map(|c| t.value(c, types::SHORT, frame));
    if count.as_ref().is_some_and(|c| c.known == Some(0.0)) {
        return Some(statement(Node::Nothing));
    }
    let one = |name: Node, count: Option<Node>| Node::call("ai_place", std::iter::once(name).chain(count));
    let squads: Vec<_> = match t.token(who, frame) {
        Some(name) if !name.contains('/') => {
            t.names.cast.placed_by(name).into_iter().map(|s| (s.name.clone(), s.place_on, [s.count, s.starts.len() as u16])).collect()
        }
        _ => Vec::new(),
    };
    let empty: Vec<_> = t.ridden(who, frame);
    let empty = empty.into_iter().map(|r| {
        on_difficulties(r.place_on, Node::call("object_create_anew", [Node::name(&r.object)]))
    });
    let empty: Vec<_> = empty.collect();
    if squads.iter().all(|s| s.2[1] == 0) && !empty.is_empty() {
        return Some(statement(Node::begin(empty)));
    }
    if squads.is_empty() {
        let who = t.value(who, types::AI, frame);
        if who.missing || who.unknown {
            t.counts.stub("ai_place");
            return Some(Value::unknown(Node::Nothing, types::VOID));
        }
        // A start of a squad: its squad has come.
        let units = match &who.node {
            Node::Atom(name) => t.names.cast.units_of(name.trim_matches('"')),
            _ => Vec::new(),
        };
        let place = one(who.node, count.map(|c| c.node));
        return Some(statement(Node::begin([place, t.placed(&units)])));
    }
    let known = count.as_ref().and_then(|c| c.known);
    let shares = known.map(|n| share(n, &squads.iter().map(|s| s.2).collect::<Vec<_>>()));
    let mut placed = empty;
    for (i, (name, place_on, _)) in squads.into_iter().enumerate() {
        let number = match (&count, &shares) {
            (None, _) => None,
            (Some(_), Some(shares)) => match shares[i] {
                0 => continue,
                mine => Some(Node::atom(format!("{mine}"))),
            },
            (Some(_), None) if i > 0 => break,
            (Some(c), None) => Some(c.node.clone()),
        };
        placed.push(on_difficulties(place_on, one(Node::name(&name), number)));
    }
    let units = t.token(who, frame).map(|name| t.names.cast.units_of(name)).unwrap_or_default();
    placed.push(t.placed(&units));
    Some(statement(Node::begin(placed)))
}

/// A script's number shared over fireteams of these counts and starts: each
/// in order up to its own count, and what is left to where there are starts
/// for more. The Storm asks for six of a squad that is two by itself.
fn share(n: f32, teams: &[[u16; 2]]) -> Vec<u16> {
    let mut left = n.max(0.0) as u16;
    let mut out = vec![0; teams.len()];
    for most in [0, 1] {
        for (mine, team) in out.iter_mut().zip(teams) {
            let more = team[most].saturating_sub(*mine).min(left);
            *mine += more;
            left -= more;
        }
    }
    out
}

/// The statement, on the difficulties of a `place_on` mask alone.
pub fn on_difficulties(mask: u16, statement: Node) -> Node {
    if mask == 0 || mask == 0xf {
        return statement;
    }
    let difficulty = || Node::call("game_difficulty_get", []);
    let named = crate::cast::DIFFICULTIES.iter().enumerate().filter(|(i, _)| mask & (1 << i) != 0);
    let mut tests: Vec<_> = named.map(|(_, name)| Node::call("=", [difficulty(), Node::name(name)])).collect();
    let test = if tests.len() == 1 { tests.remove(0) } else { Node::call("or", tests) };
    Node::when(test, statement)
}

fn flags_on<'a>(t: &Translator<'a>, point: &'a Expr, frame: Option<&Frame<'a, '_>>) -> Vec<String> {
    sample(t.points(point, frame)).into_iter().map(|p| t.names.flag_on(p)).collect()
}

/// The most things one choice is made among.
const CHOICES: usize = 6;

/// A few of many, spread over all of them.
fn sample<T>(all: Vec<T>) -> Vec<T> {
    let step = all.len().div_ceil(CHOICES).max(1);
    all.into_iter().step_by(step).collect()
}

/// One of the names, chosen anew each time.
fn any_of(names: &[String]) -> Node {
    let some = sample(names.iter().collect());
    let Some((last, before)) = some.split_last() else { return Node::name("none") };
    before.iter().rev().enumerate().fold(Node::name(last), |rest, (after, name)| {
        let draw = Node::call("random_range", [Node::atom("0"), Node::atom((after + 2).to_string())]);
        let first = Node::call("=", [draw, Node::atom("0")]);
        Node::call("if", [first, Node::name(name), rest])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_name_has_one_rule() {
        let mut seen = std::collections::BTreeSet::new();
        let dropped = DROPPED.iter().flat_map(|(_, names)| names.iter().copied());
        let renamed = RENAMED.iter().map(|r| r.0);
        let shorter = SHORTER.iter().map(|r| r.0);
        let answered = ANSWERED.iter().map(|r| r.0);
        for name in dropped.chain(renamed).chain(shorter).chain(answered) {
            assert!(seen.insert(name), "{name} has two rules");
        }
        assert!(RENAMED.iter().all(|r| !r.2.is_empty()));
    }

    #[test]
    fn a_choice_is_even_and_bounded() {
        let names: Vec<_> = (0..3).map(|i| format!("p{i}")).collect();
        assert_eq!(
            any_of(&names).to_string(),
            "(if (= (random_range 0 3) 0) \"p0\" (if (= (random_range 0 2) 0) \"p1\" \"p2\"))"
        );
        assert_eq!(any_of(&names[..1]).to_string(), "\"p0\"");
        assert!(sample((0..100).collect()).len() <= CHOICES);
    }

    #[test]
    fn a_fireteam_for_some_difficulties_is_asked_for_on_those() {
        let place = || Node::call("ai_place", [Node::name("sq")]);
        assert_eq!(on_difficulties(0, place()), place());
        assert_eq!(on_difficulties(0xf, place()), place());
        assert_eq!(
            on_difficulties(0b1100, place()).to_string(),
            "(if (or (= (game_difficulty_get) \"heroic\") (= (game_difficulty_get) \"legendary\")) (ai_place \"sq\"))"
        );
    }

    #[test]
    fn a_number_is_shared_up_to_the_counts_and_then_up_to_the_starts() {
        assert_eq!(share(4.0, &[[3, 5], [1, 1]]), [3, 1]);
        assert_eq!(share(6.0, &[[2, 8]]), [6], "more than it is by itself");
        assert_eq!(share(9.0, &[[2, 3], [1, 2]]), [3, 2], "no more than there are starts");
        assert_eq!(share(1.0, &[[2, 3], [1, 2]]), [1, 0]);
    }
}
