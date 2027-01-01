//! What a builtin is for, by its name: the game's own names start with
//! what they act on (`object_`, `cs_`), and the few that do not are listed.

/// What a list of builtins is grouped by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Purpose {
    Flow,
    Numbers,
    Objects,
    Units,
    Players,
    Ai,
    Commands,
    Devices,
    Volumes,
    Cameras,
    Cinematics,
    Sound,
    Effects,
    Light,
    Hud,
    Game,
    /// A name that says none of the others.
    Other,
}

use Purpose::*;

/// Names no first word tells, or that it would tell wrong.
const WHOLE: &[(Purpose, &[&str])] = &[
    (Flow, &["begin", "begin_random", "if", "cond", "set", "and", "or", "not", "=", "!=", ">", "<", ">=", "<=", "wake", "inspect", "print", "cls"]),
    (Numbers, &["+", "-", "*", "/", "min", "max", "pin", "random_range", "real_random_range"]),
    (Units, &["drop"]),
    (Hud, &["enable_hud_help_flash", "pause_hud_timer", "scripted_show_hud_messages"]),
    (Sound, &["set_global_sound_environment", "scripted_game_sound_player_effects_set_global_effect_scale"]),
    (Objects, &["scripted_object_function_set"]),
    (Cameras, &["object_pvs_set_camera"]),
    (Game, &["play_credits", "bink_time", "map_reset", "switch_bsp", "switch_bsp_by_name"]),
];

/// What a name starts with, the longer of two that fit first.
const STARTS: &[(&str, Purpose)] = &[
    ("sleep", Flow),
    ("objectives_", Hud),
    ("object_", Objects),
    ("objects_", Objects),
    ("list_", Objects),
    ("breakable_", Objects),
    ("garbage_", Objects),
    ("physics_", Objects),
    ("unit", Units),
    ("vehicle_", Units),
    ("biped_", Units),
    ("weapon_", Units),
    ("custom_animation", Units),
    ("magic_", Units),
    ("player_effect_", Effects),
    ("player", Players),
    ("controller_", Players),
    ("cheat", Players),
    ("input_", Players),
    ("ai", Ai),
    ("flock_", Ai),
    ("cs_", Commands),
    ("device_", Devices),
    ("volume_", Volumes),
    ("kill_volume_", Volumes),
    ("camera_", Cameras),
    ("debug_camera_", Cameras),
    ("texture_camera_", Cameras),
    ("pvs_", Cameras),
    ("cinematic_lighting_", Light),
    ("cinematic_lightmap_", Light),
    ("cinematic_", Cinematics),
    ("fade_", Cinematics),
    ("scenery_", Cinematics),
    ("recording_", Cinematics),
    ("time_code_", Cinematics),
    ("sound_", Sound),
    ("effect_", Effects),
    ("damage_", Effects),
    ("weather_", Effects),
    ("interpolator_", Effects),
    ("hs_interpolator_", Effects),
    ("script_screen_effect_", Effects),
    ("rasterizer_screen_effect_", Effects),
    ("render_", Light),
    ("rasterizer_", Light),
    ("sun_", Light),
    ("time_of_day_", Light),
    ("cloud_cover_", Light),
    ("film_light", Light),
    ("hud_", Hud),
    ("show_hud", Hud),
    ("activate_", Hud),
    ("deactivate_", Hud),
    ("game_", Game),
    ("structure_", Game),
    ("texture_cache_", Game),
    ("geometry_cache_", Game),
    ("cache_", Game),
    ("predict_", Game),
    ("position_predict", Game),
    ("shader_predict", Game),
    ("bitmap_predict", Game),
    ("data_mine_", Game),
];

impl Purpose {
    pub const ALL: [Purpose; 17] =
        [Flow, Numbers, Objects, Units, Players, Ai, Commands, Devices, Volumes, Cameras, Cinematics, Sound, Effects, Light, Hud, Game, Other];

    /// What the builtin called `name` is for.
    pub fn of(name: &str) -> Purpose {
        let whole = WHOLE.iter().find(|(_, names)| names.contains(&name)).map(|(p, _)| *p);
        whole.or_else(|| STARTS.iter().find(|(start, _)| name.starts_with(start)).map(|(_, p)| *p)).unwrap_or(Other)
    }

    /// Its id: `ai`, `commands`.
    pub fn id(self) -> &'static str {
        match self {
            Flow => "flow",
            Numbers => "numbers",
            Objects => "objects",
            Units => "units",
            Players => "players",
            Ai => "ai",
            Commands => "commands",
            Devices => "devices",
            Volumes => "volumes",
            Cameras => "cameras",
            Cinematics => "cinematics",
            Sound => "sound",
            Effects => "effects",
            Light => "light",
            Hud => "hud",
            Game => "game",
            Other => "other",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Flow => "What runs, and when",
            Numbers => "Numbers",
            Objects => "Objects",
            Units => "Characters and vehicles",
            Players => "Players",
            Ai => "AI",
            Commands => "Orders to a character",
            Devices => "Doors and machines",
            Volumes => "Trigger volumes",
            Cameras => "Cameras",
            Cinematics => "Cutscenes",
            Sound => "Sound",
            Effects => "Effects",
            Light => "Light and sky",
            Hud => "HUD",
            Game => "The game",
            Other => "Other",
        }
    }

    /// What the group is, for its tooltip.
    pub fn does(self) -> &'static str {
        match self {
            Flow => "Runs things in turn, waits, and chooses",
            Numbers => "Sums, limits and chance",
            Objects => "Makes, moves, hides and asks about objects",
            Units => "Bodies, seats, weapons and their animations",
            Players => "What a player may do, and has pressed",
            Ai => "Squads: places them, and tells them what to do",
            Commands => "What a character's own command script has it do",
            Devices => "Doors, lifts, switches and their groups",
            Volumes => "What is inside a trigger volume",
            Cameras => "Where the picture is seen from",
            Cinematics => "Starts and stops cutscenes, fades, titles and recordings",
            Sound => "Plays, loops and quietens sounds",
            Effects => "Effects, damage, weather and what moves a value over time",
            Light => "Lights, shadows, the sun and how the picture is drawn",
            Hud => "Help, objectives, timers and markers",
            Game => "Saves, difficulty, parts of the level and what is loaded",
            Other => "Its name does not say what it is for",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_what_it_is_for() {
        for (name, purpose) in [
            ("begin_random", Flow),
            ("sleep_until", Flow),
            ("objects_attach", Objects),
            ("objectives_clear", Hud),
            ("player_effect_start", Effects),
            ("player_action_test_reset", Players),
            ("cinematic_lighting_set_primary_light", Light),
            ("cinematic_start", Cinematics),
            ("cs_go_to", Commands),
            ("time_of_day_set", Light),
            ("time_code_show", Cinematics),
            ("ice_cream_flavor_stock", Other),
        ] {
            assert_eq!(Purpose::of(name), purpose, "{name}");
        }
        for host in crate::HOST_BUILTINS {
            assert_eq!(Purpose::of(host.name), Light, "{}", host.name);
        }
    }

    #[test]
    fn a_start_is_not_hidden_by_a_shorter_one_before_it() {
        for (n, (start, purpose)) in STARTS.iter().enumerate() {
            let first = STARTS.iter().find(|(s, _)| start.starts_with(s)).unwrap();
            assert_eq!(first.1, *purpose, "{start} at {n}");
        }
    }

    /// The groups are for finding things: few names are left out of them.
    #[test]
    fn most_of_what_the_executable_names_has_a_purpose() {
        use crate::identified::{CODE, HALO1, IDENTIFIED, UNIT_BUILTINS};
        let rows = HALO1.iter().chain(CODE).map(|(_, row)| row.name).chain(IDENTIFIED.iter().chain(UNIT_BUILTINS).map(|row| row.name));
        let other: Vec<_> = rows.filter(|name| Purpose::of(name) == Other).collect();
        assert_eq!(other, ["error_overflow_suppression"]);
    }
}
