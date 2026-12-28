//! The areas of the globals in the words a person looks for them by, and
//! where each value is kept (docs/apps/studio/globals-editor.md, "Areas").
//!
//! A path is a tag path as the agent API writes it
//! (`player_information[0].run_forward`). Some of what a player does is not
//! in the globals: the jump is in the player's biped and the shield in that
//! biped's model, so every group says which tag holds it ([`Home`]).

/// The tag that holds a group's values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Home {
    Globals,
    /// What the globals name as the multiplayer globals.
    Multiplayer,
    /// The biped a player spawns as.
    Biped,
    /// That biped's model.
    Model,
    /// The damage a fall does.
    Fall,
}

impl Home {
    pub const ALL: [Home; 5] = [Home::Globals, Home::Multiplayer, Home::Biped, Home::Model, Home::Fall];

    /// The group of the tag.
    pub fn group(self) -> [u8; 4] {
        match self {
            Home::Globals => *b"matg",
            Home::Multiplayer => *b"mulg",
            Home::Biped => *b"bipd",
            Home::Model => *b"hlmt",
            Home::Fall => *b"jpt!",
        }
    }
}

/// What a row says after its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    None,
    /// What it does, in words that never change.
    Does,
    /// `Standing to full speed in 0.26 seconds`: this gain, and the speed it
    /// brings someone up to.
    FullSpeedIn(&'static str),
    /// `1.14 units high`.
    JumpHeight,
    /// `A drop of 5.9 units`.
    Drop,
    /// The same, `whatever shield is left`.
    DeadlyDrop,
}

/// One value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub name: &'static str,
    /// What it does, for its tooltip and the status bar.
    pub does: &'static str,
    /// Its field, and which of a field's two numbers.
    pub path: &'static str,
    pub part: Option<u8>,
    pub unit: &'static str,
    /// What the bar behind the number runs over: how it is drawn, never a
    /// bound on what may be typed. `None` draws none.
    pub bar: Option<[f32; 2]>,
    /// How far a pixel of a drag goes, and the places shown.
    pub step: f64,
    pub places: usize,
    pub note: Note,
}

impl Row {
    const fn new(name: &'static str, path: &'static str, does: &'static str) -> Self {
        Row { name, does, path, part: None, unit: "", bar: None, step: 0.01, places: 2, note: Note::None }
    }

    const fn unit(self, unit: &'static str) -> Self {
        Row { unit, ..self }
    }

    const fn bar(self, low: f32, high: f32) -> Self {
        Row { bar: Some([low, high]), ..self }
    }

    const fn part(self, part: u8) -> Self {
        Row { part: Some(part), ..self }
    }

    const fn note(self, note: Note) -> Self {
        Row { note, ..self }
    }

    const fn step(self, step: f64, places: usize) -> Self {
        Row { step, places, ..self }
    }

    /// Its key in a page: the field, and the part of it.
    pub fn id(&self) -> String {
        match self.part {
            Some(part) => format!("{}[{part}]", self.path),
            None => self.path.to_owned(),
        }
    }
}

/// Rows under one heading, all in one tag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Group {
    pub id: &'static str,
    pub name: &'static str,
    pub home: Home,
    /// Shut until it is asked for.
    pub folded: bool,
    pub rows: &'static [Row],
}

/// What the elements of a list are called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Title {
    /// A field of the element: a name, or the file name of the tag in it.
    Field(&'static str),
    /// Words of ours, in the list's order; numbers past them.
    Words(&'static [&'static str]),
}

/// A list of the globals: the same rows for each of its elements.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct List {
    pub id: &'static str,
    pub name: &'static str,
    /// One of its elements, in words: `Material`.
    pub one: &'static str,
    pub home: Home,
    pub path: &'static str,
    pub title: Title,
    /// Each row's path is from the element.
    pub rows: &'static [Row],
}

/// How an area's page is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    /// Groups of rows, then the lists.
    Rows,
    /// The table of the four difficulties ([`crate::difficulty`]).
    Difficulty,
    /// Kinds of damage by kinds of armour.
    Armour,
}

/// One page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub id: &'static str,
    pub name: &'static str,
    pub body: Body,
    pub groups: &'static [Group],
    pub lists: &'static [List],
}

/// A heading of the tree and the areas under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub name: &'static str,
    pub areas: &'static [Area],
}

const SPEED: &str = "units a second";
const GAIN: &str = "a second";
const SECONDS: &str = "seconds";
const DEGREES: &str = "\u{b0}";

const fn speed(name: &'static str, path: &'static str, does: &'static str) -> Row {
    Row::new(name, path, does).unit(SPEED).bar(0.0, 4.0)
}

const fn seconds(name: &'static str, path: &'static str, does: &'static str) -> Row {
    Row::new(name, path, does).unit(SECONDS).bar(0.0, 10.0)
}

const fn units(name: &'static str, path: &'static str, does: &'static str) -> Row {
    Row::new(name, path, does).unit("units")
}

/// Another tag, or a value whose own type says how it is written.
const fn plain(name: &'static str, path: &'static str, does: &'static str) -> Row {
    Row::new(name, path, does)
}

const fn group(id: &'static str, name: &'static str, home: Home, rows: &'static [Row]) -> Group {
    Group { id, name, home, folded: false, rows }
}

const fn folded(id: &'static str, name: &'static str, home: Home, rows: &'static [Row]) -> Group {
    Group { id, name, home, folded: true, rows }
}

/// The two fields of a fall: how fast a landing starts to hurt and hurts
/// most, and how fast it kills ([`crate::motion::fall_edit`] writes them).
pub const FALL_HURTS: &str = "falling_damage[0].harmful_falling_velocity";
pub const FALL_KILLS: &str = "falling_damage[0].maximum_falling_velocity";
/// How fast a player leaves the ground, in the biped.
pub const JUMP: &str = "jump_velocity";
/// The gain and the speed of [`Note::FullSpeedIn`].
pub const RUN: &str = "player_information[0].run_forward";
pub const CROUCH: &str = "player_information[0].sneak_forward";

const MOVEMENT: &[Group] = &[
    group("running", "Running and in the air", Home::Globals, &[
        speed("Forward", RUN, "The stick pushed all the way").note(Note::Does),
        speed("Backward", "player_information[0].run_backward", "How fast a player runs backwards"),
        speed("Sideways", "player_information[0].run_sideways", "How fast a player runs sideways"),
        Row::new("Gets up to speed", "player_information[0].run_acceleration", "How much faster a player runs each second")
            .unit(GAIN)
            .bar(0.0, 20.0)
            .note(Note::FullSpeedIn(RUN)),
        Row::new(
            "Steers in the air",
            "player_information[0].airborne_acceleration",
            "How much the stick moves someone who has jumped",
        )
        .unit(GAIN)
        .bar(0.0, 5.0)
        .note(Note::Does),
    ]),
    group("crouching", "Crouching", Home::Globals, &[
        speed("Forward", CROUCH, "How fast a player moves forward while crouched"),
        speed("Backward", "player_information[0].sneak_backward", "How fast a player moves backwards while crouched"),
        speed("Sideways", "player_information[0].sneak_sideways", "How fast a player moves sideways while crouched"),
        Row::new("Gets up to speed", "player_information[0].sneak_acceleration", "How much faster a crouched player moves each second")
            .unit(GAIN)
            .bar(0.0, 20.0)
            .note(Note::FullSpeedIn(CROUCH)),
    ]),
    group("jumping", "Jumping", Home::Biped, &[Row::new("Leaves the ground at", JUMP, "How fast a player goes up as they jump")
        .unit(SPEED)
        .bar(0.0, 6.0)
        .note(Note::JumpHeight)]),
    group("falling", "Falling", Home::Globals, &[
        Row::new("Starts to hurt at", FALL_HURTS, "How fast a player has to land before it does harm")
            .part(0)
            .unit(SPEED)
            .bar(0.0, 12.0)
            .note(Note::Drop),
        Row::new("Hurts most from", FALL_HURTS, "How fast a player lands when the fall does all its harm")
            .part(1)
            .unit(SPEED)
            .bar(0.0, 12.0)
            .note(Note::Drop),
        Row::new("Kills from", FALL_KILLS, "How fast a landing kills")
            .unit(SPEED)
            .bar(0.0, 12.0)
            .note(Note::DeadlyDrop),
        plain("Damage", "falling_damage[0].falling_damage", "The damage a fall does"),
    ]),
    group("shield", "Shield and health", Home::Model, &[
        Row::new("Shield", "new_damage_info[0].maximum_shield_vitality", "How much harm the shield takes before it is gone")
            .unit("points")
            .bar(0.0, 150.0)
            .step(0.5, 0),
        seconds("Fills again after", "new_damage_info[0].shield_stun_time", "Without being hit").note(Note::Does),
        seconds("Takes", "new_damage_info[0].shield_recharge_time", "From empty to full").note(Note::Does),
        Row::new("Health", "new_damage_info[0].maximum_vitality", "How much harm the body takes once the shield is gone")
            .unit("points")
            .bar(0.0, 150.0)
            .step(0.5, 0),
        seconds("Heals after", "new_damage_info[0].stun_time", "Without being hit"),
        seconds("Takes", "new_damage_info[0].recharge_time", "From nothing to full").note(Note::Does),
    ]),
    folded("stunned", "Stunned", Home::Globals, &[
        Row::new("Movement lost", "player_information[0].stun_movement_penalty", "How much of their speed a stunned player loses, 1 for all").bar(0.0, 1.0),
        Row::new("Jump lost", "player_information[0].stun_turning_penalty", "How much of their jump a stunned player loses. The file calls it turning; the game takes it off the jump")
            .bar(0.0, 1.0),
        Row::new("Jumping", "player_information[0].stun_jumping_penalty", "What the file calls the jumping lost. Nothing is known to read it").bar(0.0, 1.0),
        seconds("At least", "player_information[0].minimum_stun_time", "The shortest a stun lasts"),
        seconds("At most", "player_information[0].maximum_stun_time", "The longest a stun lasts"),
    ]),
    folded("extras", "Sounds and extras", Home::Globals, &[
        speed("Walking", "player_information[0].walking_speed", "How fast a player walks when a script makes them"),
        seconds("Fidgets after", "player_information[0].first_person_idle_time", "The shortest wait before the hands fidget").part(0).bar(0.0, 30.0),
        seconds("At the latest", "player_information[0].first_person_idle_time", "The longest wait before the hands fidget").part(1).bar(0.0, 30.0),
        Row::new("Fidgets left out", "player_information[0].first_person_skip_fraction", "How many of the fidgets are skipped, 1 for all").bar(0.0, 1.0),
        plain("Zoom steps", "player_information[0].binoculars_zoom_count", "How many steps the player's own zoom has"),
        Row::new("Zooms from", "player_information[0].binoculars_zoom_range", "The first step of the player's own zoom").part(0).unit("\u{d7}"),
        Row::new("Zooms to", "player_information[0].binoculars_zoom_range", "The last step of the player's own zoom").part(1).unit("\u{d7}"),
        plain("Comes back with", "player_information[0].coop_respawn_effect", "The effect on a partner who comes back"),
        plain("Camouflage on", "player_information[0].active_camouflage_on", "The sound of camouflage switched on"),
        plain("Camouflage off", "player_information[0].active_camouflage_off", "The sound of camouflage switched off"),
        plain("Camouflage refused", "player_information[0].active_camouflage_error", "The sound of camouflage that cannot be used"),
        plain("Camouflage ready", "player_information[0].active_camouflage_ready", "The sound of camouflage that can be used again"),
        plain("Torch on", "player_information[0].flashlight_on", "The sound of the torch switched on"),
        plain("Torch off", "player_information[0].flashlight_off", "The sound of the torch switched off"),
        plain("Ice Cream", "player_information[0].ice_cream_sound", "The sound of a skull found"),
    ]),
];

const AIM: &[Group] = &[
    group("target", "Over a target", Home::Globals, &[
        Row::new("Slows by", "player_control[0].slowdown", "How much the crosshair slows over a target, 1 for all the way").bar(0.0, 1.0).note(Note::Does),
        Row::new("Follows by", "player_control[0].follow", "How much the crosshair is carried along by a target, 1 for all the way").bar(0.0, 1.0).note(Note::Does),
        Row::new("For small targets", "player_control[0].inconsequential_target_scale", "How much of both a target of no importance gets").bar(0.0, 1.0).note(Note::Does),
    ]),
    group("turning", "Looking around", Home::Globals, &[
        Row::new("Across", "player_control[0].look_default_yaw_rate", "Degrees a second with the stick pushed all the way").unit(DEGREES).bar(0.0, 360.0).step(0.5, 0).note(Note::Does),
        Row::new("Up and down", "player_control[0].look_default_pitch_rate", "Degrees a second with the stick pushed all the way").unit(DEGREES).bar(0.0, 360.0).step(0.5, 0).note(Note::Does),
        Row::new("Stick is full from", "player_control[0].look_peg_threshold_0_1", "How far the stick goes before it counts as all the way").bar(0.0, 1.0),
        seconds("Speeds up across in", "player_control[0].look_yaw_acceleration_time", "How long the stick is held before turning speeds up").bar(0.0, 2.0),
        Row::new("Then turns", "player_control[0].look_yaw_acceleration_scale", "How many times as fast it then turns").unit("\u{d7}"),
        seconds("Speeds up and down in", "player_control[0].look_pitch_acceleration_time", "How long the stick is held before looking up and down speeds up").bar(0.0, 2.0),
        Row::new("Then looks", "player_control[0].look_pitch_acceleration_scale", "How many times as fast it then looks").unit("\u{d7}"),
        Row::new("Levels itself", "player_control[0].look_autolevelling_scale", "How strongly the view comes level as a player moves"),
        plain("Levels after", "player_control[0].minimum_autolevelling_ticks", "How many ticks of moving before it does"),
    ]),
    group("running-up", "Coming up to full speed", Home::Globals, &[
        seconds("Starts after", "player_control[0].seconds_to_start", "How long a player runs before they speed up").bar(0.0, 5.0),
        seconds("Full speed after", "player_control[0].seconds_to_full_speed", "How long until they are at their fastest").bar(0.0, 5.0),
        Row::new("Dies away by", "player_control[0].decay_rate", "How fast it is lost when they slow down"),
        Row::new("Fastest", "player_control[0].full_speed_multiplier", "How many times their running speed they reach").unit("\u{d7}"),
        Row::new("Stick at least", "player_control[0].pegged_magnitude", "How far the stick has to be pushed").bar(0.0, 1.0),
        Row::new("Stick within", "player_control[0].pegged_angular_threshold", "How near straight ahead the stick has to be"),
    ]),
    group("hands", "Buttons and vehicles", Home::Globals, &[
        seconds("Hold a button for", "player_control[0].minimum_action_hold_time", "How long a button is held to pick something up").bar(0.0, 1.0),
        Row::new("Flips a vehicle past", "player_control[0].minimum_angle_for_vehicle_flipping", "How far over a vehicle has to be before a player can turn it back").unit(DEGREES).bar(0.0, 180.0).step(0.5, 0),
        Row::new("Crosshair across", "player_control[0].crosshair_location", "Where the crosshair is, from the middle").part(0),
        Row::new("Crosshair down", "player_control[0].crosshair_location", "Where the crosshair is, from the middle").part(1),
        Row::new("Gravity", "player_control[0].gravity_scale", "What the file calls the gravity of a player's control"),
    ]),
    folded("camera", "Camera", Home::Globals, &[
        plain("Track", "camera[0].default_unit_camera_track", "How the camera follows someone who has no track of their own"),
        seconds("Changes in", "camera[0].default_change_pause", "How long a change of view waits").bar(0.0, 2.0),
        seconds("To first person in", "camera[0].first_person_change_pause", "How long a change to first person waits").bar(0.0, 2.0),
        seconds("To following in", "camera[0].following_camera_change_pause", "How long a change to a following camera waits").bar(0.0, 2.0),
    ]),
];

const HANDS: &[List] = &[List {
    id: "players",
    name: "Kinds of player",
    one: "Player",
    home: Home::Globals,
    path: "player_representations",
    title: Title::Field("unit"),
    rows: &[
        plain("Hands", "first_person_hands", "The hands a player sees"),
        plain("Body", "first_person_body", "The body a player sees as they look down"),
        plain("Character", "unit", "What a player spawns as, and what others see"),
    ],
}];

const FRIGHT: &[Group] = &[
    group("danger", "How dangerous it is to be", Home::Globals, &[
        Row::new("Faced", "ai_globals[0].danger_broadly_facing", "An enemy looks this way"),
        Row::new("Shot at nearby", "ai_globals[0].danger_shooting_near", "Shots land close by"),
        Row::new("Shot at", "ai_globals[0].danger_shooting_at", "Someone shoots straight at them"),
        Row::new("Very close", "ai_globals[0].danger_extremely_close", "An enemy is right beside them"),
        Row::new("Hit in the shield", "ai_globals[0].danger_shield_damage", "The shield takes a hit"),
        Row::new("Shield hit for a while", "ai_globals[0].danger_exetended_shield_damage", "The shield keeps being hit"),
        Row::new("Hit in the body", "ai_globals[0].danger_body_damage", "The body takes a hit"),
        Row::new("Body hit for a while", "ai_globals[0].danger_extended_body_damage", "The body keeps being hit"),
    ]),
    group("scary", "What frightens them", Home::Globals, &[
        Row::new("Runs from", "ai_globals[0].scary_target_threhold", "How frightening someone is before they are run from").note(Note::Does),
        Row::new("Weapon that frightens", "ai_globals[0].scary_weapon_threhold", "How frightening a weapon is before it counts").note(Note::Does),
        Row::new("A player", "ai_globals[0].player_scariness", "How frightening a player is").note(Note::Does),
        Row::new("Someone berserk", "ai_globals[0].berserking_actor_scariness", "How frightening someone gone berserk is").note(Note::Does),
    ]),
    folded("jumps", "Where they can jump and climb", Home::Globals, &[
        units("Jumps down", "ai_globals[0].jump_down", "The height the file calls down"),
        units("Jumps up a step", "ai_globals[0].jump_step", "The height the file calls a step"),
        units("Up to a crouch", "ai_globals[0].jump_crouch", "The height the file calls crouch"),
        units("Up to standing", "ai_globals[0].jump_stand", "The height the file calls stand"),
        units("Up a storey", "ai_globals[0].jump_storey", "The height the file calls a storey"),
        units("Up a tower", "ai_globals[0].jump_tower", "The height the file calls a tower"),
        units("Drops, down", "ai_globals[0].max_jump_down_height_down", "The furthest drop of that kind"),
        units("Drops, step", "ai_globals[0].max_jump_down_height_step", "The furthest drop of that kind"),
        units("Drops, crouch", "ai_globals[0].max_jump_down_height_crouch", "The furthest drop of that kind"),
        units("Drops, standing", "ai_globals[0].max_jump_down_height_stand", "The furthest drop of that kind"),
        units("Drops, storey", "ai_globals[0].max_jump_down_height_storey", "The furthest drop of that kind"),
        units("Drops, tower", "ai_globals[0].max_jump_down_height_tower", "The furthest drop of that kind"),
        units("Climbs a step from", "ai_globals[0].hoist_step", "The lowest and the highest they pull themselves up").part(0),
        units("Climbs a step to", "ai_globals[0].hoist_step", "The lowest and the highest they pull themselves up").part(1),
        units("Climbs crouched from", "ai_globals[0].hoist_crouch", "The lowest and the highest they pull themselves up").part(0),
        units("Climbs crouched to", "ai_globals[0].hoist_crouch", "The lowest and the highest they pull themselves up").part(1),
        units("Climbs standing from", "ai_globals[0].hoist_stand", "The lowest and the highest they pull themselves up").part(0),
        units("Climbs standing to", "ai_globals[0].hoist_stand", "The lowest and the highest they pull themselves up").part(1),
        units("Vaults a step from", "ai_globals[0].vault_step", "The lowest and the highest they jump over").part(0),
        units("Vaults a step to", "ai_globals[0].vault_step", "The lowest and the highest they jump over").part(1),
        units("Vaults crouched from", "ai_globals[0].vault_crouch", "The lowest and the highest they jump over").part(0),
        units("Vaults crouched to", "ai_globals[0].vault_crouch", "The lowest and the highest they jump over").part(1),
    ]),
    folded("speech", "Speech", Home::Globals, &[plain(
        "Dialogue",
        "ai_globals[0].global_dialogue_tag",
        "What they say, and when",
    )]),
];

const MATERIALS: &[List] = &[List {
    id: "materials",
    name: "Materials",
    one: "Material",
    home: Home::Globals,
    path: "materials",
    title: Title::Field("name"),
    rows: &[
        plain("Takes after", "parent_name", "The material it is like where it says nothing itself"),
        plain("Flags", "flags", "Whether it burns, and whether it is alive"),
        plain("Armour", "general_armor", "How damage to it is told, in Damage to armour"),
        plain("Its own armour", "specific_armor", "The same, where it has a row of its own"),
        Row::new("Grip", "friction", "How hard it is to slide on").bar(0.0, 2.0),
        Row::new("Bounce", "restitution", "How much of its speed a thing keeps as it bounces").bar(0.0, 1.0),
        Row::new("Weight", "density", "How heavy it is for its size").unit("a cubic unit").step(5.0, 0),
        plain("Hits and steps", "material_effects", "What a shot, a step or a tyre shows and sounds like on it"),
        plain("Breaks as", "breakable_surface", "How it comes apart when it can be broken"),
        plain("Small knock", "sound_sweetener_small", "The sound of a small knock"),
        plain("Knock", "sound_sweetener_medium", "The sound of a knock"),
        plain("Large knock", "sound_sweetener_large", "The sound of a large knock"),
        plain("Rolling", "sound_sweetener_rolling", "The sound of something rolling on it"),
        plain("Melee", "sound_sweetener_melee", "The sound of a melee hit"),
    ],
}];

const CRASHES: &[Group] = &[
    group("knocked", "Being knocked", Home::Globals, &[
        Row::new("Starts to hurt at", "collision_damage[0].min_game_acc_default", "The smallest knock that does harm").note(Note::Does),
        Row::new("Hurts most from", "collision_damage[0].max_game_acc_default", "The knock that does the most harm").note(Note::Does),
        Row::new("The least does", "collision_damage[0].min_game_scale_default", "How much of the damage the smallest does").unit("\u{d7}"),
        Row::new("The most does", "collision_damage[0].max_game_scale_default", "How much of the damage the hardest does").unit("\u{d7}"),
        plain("Damage", "collision_damage[0].collision_damage", "The damage a knock does"),
    ]),
    group("vehicles", "Vehicles and fire", Home::Globals, &[
        plain("Into the world", "falling_damage[0].vehicle_environment_collision_damage_effect", "The damage of a vehicle driven into the world"),
        plain("Run over", "falling_damage[0].vehicle_killed_unit_damage_effect", "The damage of being run over"),
        plain("Into another", "falling_damage[0].vehicle_collision_damage", "The damage of one vehicle hitting another"),
        plain("Burning", "falling_damage[0].flaming_death_damage", "The damage of burning"),
        plain("A deadly fall", "falling_damage[0].distance_damage", "The damage of a fall that kills"),
    ]),
    folded("knocked-abs", "The same, measured the other way", Home::Globals, &[
        Row::new("Starts to hurt at", "collision_damage[0].min_abs_acc_default", "What the file calls absolute"),
        Row::new("Hurts most from", "collision_damage[0].max_abs_acc_default", "What the file calls absolute"),
        Row::new("The least does", "collision_damage[0].min_abs_scale_default", "What the file calls absolute").unit("\u{d7}"),
        Row::new("The most does", "collision_damage[0].max_abs_scale_default", "What the file calls absolute").unit("\u{d7}"),
    ]),
];

const GRENADES: &[List] = &[List {
    id: "grenades",
    name: "Grenades",
    one: "Grenade",
    home: Home::Globals,
    path: "grenades",
    title: Title::Words(&["Frag", "Plasma"]),
    rows: &[
        plain("Most carried", "maximum_count", "How many a player can carry"),
        plain("Thrown with", "throwing_effect", "The effect as it is thrown"),
        plain("Lies there as", "equipment", "What a player picks up"),
        plain("Flies as", "projectile", "What is thrown"),
    ],
}];

const ITEMS: &[Group] = &[
    group("things", "What the games are played with", Home::Multiplayer, &[
        plain("Player", "runtime[0].unit", "What a player spawns as"),
        plain("Flag", "runtime[0].flag", "The flag of Capture the Flag"),
        plain("Ball", "runtime[0].ball", "The ball of Oddball"),
        plain("Bomb", "runtime[0].bomb", "The bomb of Assault"),
        plain("Juggernaut", "runtime[0].juggernaut_powerup", "What the Juggernaut is given"),
    ]),
    group("start-grenades", "Grenades at the start", Home::Multiplayer, &[
        plain("Frag", "runtime[0].default_frag_grenade_count", "How many frag grenades a player starts with"),
        plain("Plasma", "runtime[0].default_plasma_grenade_count", "How many plasma grenades a player starts with"),
    ]),
];

const fn pickable(id: &'static str, name: &'static str, one: &'static str, path: &'static str, rows: &'static [Row]) -> List {
    List { id, name, one, home: Home::Multiplayer, path, title: Title::Field(rows[0].path), rows }
}

const ITEM_LISTS: &[List] = &[
    pickable("weapons", "Weapons", "Weapon", "runtime[0].weapons", &[plain("Weapon", "weapon", "A weapon a game type can name")]),
    pickable("vehicles", "Vehicles", "Vehicle", "runtime[0].vehicles", &[plain("Vehicle", "vehicle", "A vehicle a game type can name")]),
    pickable("grenades", "Grenades", "Grenade", "runtime[0].grenades", &[plain("Grenade", "grenade", "A grenade a game type can name")]),
    pickable("powerups", "Powerups", "Powerup", "runtime[0].powerups", &[plain("Powerup", "equipment", "A powerup a game type can name")]),
];

macro_rules! ring {
    ($id:literal, $name:literal, $field:literal, $what:literal) => {
        folded($id, $name, Home::Multiplayer, &[
            units("Full within", concat!("runtime[0].", $field, "_inner_radius"), $what),
            units("Nothing past", concat!("runtime[0].", $field, "_outer_radius"), $what),
            Row::new("Counts for", concat!("runtime[0].", $field, "_weight"), "Above nothing draws players there, below it keeps them away"),
        ])
    };
}

const SPAWNS: &[Group] = &[
    group("choice", "Choosing a place", Home::Multiplayer, &[
        Row::new("Left to chance", "runtime[0].multiplayer_constants[0].maximum_random_spawn_bias", "How much luck counts between two places").note(Note::Does),
        units("Up to", "runtime[0].upper_height", "How far above a place someone still counts"),
        units("Down to", "runtime[0].lower_height", "How far below a place someone still counts"),
        seconds("Teleporter waits", "runtime[0].multiplayer_constants[0].teleporter_recharge_time", "How long a teleporter waits before it works again"),
    ]),
    group("spawn-grenades", "Grenades close by", Home::Multiplayer, &[
        Row::new("Counts for", "runtime[0].multiplayer_constants[0].grenade_danger_weight", "Below nothing keeps players away"),
        units("Full within", "runtime[0].multiplayer_constants[0].grenade_danger_inner_radius", "How near a grenade counts in full"),
        units("Nothing past", "runtime[0].multiplayer_constants[0].grenade_danger_outer_radius", "How far off a grenade no longer counts"),
        seconds("Looks ahead", "runtime[0].multiplayer_constants[0].grenade_danger_lead_time", "How far ahead of its flight is looked"),
    ]),
    group("spawn-vehicles", "Vehicles close by", Home::Multiplayer, &[
        Row::new("Counts for", "runtime[0].multiplayer_constants[0].vehicle_danger_weight", "Below nothing keeps players away"),
        units("Within", "runtime[0].multiplayer_constants[0].vehicle_danger_radius", "How near a vehicle counts"),
        Row::new("From", "runtime[0].multiplayer_constants[0].vehicle_danger_minimum_speed", "How fast a vehicle moves before it counts").unit(SPEED),
        seconds("Looks ahead", "runtime[0].multiplayer_constants[0].vehicle_danger_lead_time", "How far ahead of its path is looked"),
    ]),
    ring!("ball", "Near the ball", "oddball_inclusion", "How near the ball a place is"),
    ring!("ball-away", "Too near the ball", "oddball_exclusion", "How near the ball a place is"),
    ring!("hill", "Near the hill", "hill_inclusion", "How near the hill a place is"),
    ring!("hill-away", "Too near the hill", "hill_exclusion", "How near the hill a place is"),
];

const EVENT: &[Row] = &[
    plain("Heard by", "audience", "Who is told"),
    plain("Says", "display_string", "The words on the screen"),
    plain("Sound", "sound", "What the announcer says"),
    seconds("Waits", "sound_delay", "How long before it is said").bar(0.0, 5.0),
    plain("Announcer", "sound_flags", "Whether it waits its turn with what the announcer says"),
];

const fn events(id: &'static str, name: &'static str, path: &'static str) -> List {
    List { id, name, one: "Event", home: Home::Multiplayer, path, title: Title::Field("event"), rows: EVENT }
}

const ANNOUNCER: &[List] = &[
    events("general", "Any game", "runtime[0].general_events"),
    events("medals", "Medals", "runtime[0].flavor_events"),
    events("slayer", "Slayer", "runtime[0].slayer_events"),
    events("ctf", "Capture the Flag", "runtime[0].ctf_events"),
    events("oddball", "Oddball", "runtime[0].oddball_events"),
    events("king", "King of the Hill", "runtime[0].king_of_the_hill_events"),
    events("juggernaut", "Juggernaut", "runtime[0].juggernaut_events"),
    events("territories", "Territories", "runtime[0].territories_events"),
    events("assault", "Assault", "runtime[0].assault_events"),
];

const TEAMS: &[Group] = &[group("names", "Names", Home::Multiplayer, &[
    plain("Teams", "universal[0].team_names", "What the teams are called"),
    plain("Players without a name", "universal[0].random_player_names", "What a player is called who has no name"),
    plain("Words of the games", "universal[0].multiplayer_text", "What the games say on the screen"),
])];

const TEAM_COLOURS: &[List] = &[List {
    id: "team-colours",
    name: "Colours",
    one: "Team",
    home: Home::Multiplayer,
    path: "universal[0].team_colors",
    title: Title::Words(&["Red", "Blue", "Yellow", "Green", "Purple", "Orange", "Brown", "Pink"]),
    rows: &[plain("Colour", "color", "The colour of the team's armour and its marks")],
}];

const SOUND: &[Group] = &[group("sound", "Sound", Home::Globals, &[
    plain("Kinds of sound", "sound_globals[0].sound_classes", "How far each kind of sound carries and which gives way"),
    plain("Effects", "sound_globals[0].sound_effects", "Echo and other effects on what is heard"),
    plain("Mix", "sound_globals[0].sound_mix", "How loud each kind is against the others"),
    plain("Talk in a fight", "sound_globals[0].sound_combat_dialogue_constants", "How often characters speak in a fight"),
])];

const HUD: &[Group] = &[
    group("hud", "HUD", Home::Globals, &[
        plain("HUD", "interface[0].hud_globals", "What the HUD is made of"),
        plain("Multiplayer pictures", "interface[0].multiplayer_hud_bitmap", "The marks of a multiplayer game"),
        plain("Motion sensor sweep", "interface[0].motion_sensor_sweep_bitmap", "The ring that goes over the motion sensor"),
        plain("Its mask", "interface[0].motion_sensor_sweep_bitmap_mask", "What the ring is cut out by"),
        plain("Motion sensor dot", "interface[0].motion_sensor_blip_bitmap", "The dot of someone who moves"),
    ]),
    group("menus", "Menus", Home::Globals, &[
        plain("Main menu", "interface[0].mainmenu_ui_globals", "The menus of the main menu"),
        plain("Campaign", "interface[0].campaign_ui_globals", "The menus of a campaign level"),
        plain("Multiplayer", "interface[0].multiplayer_ui_globals", "The menus of a multiplayer level"),
    ]),
    group("tables", "Colours of words", Home::Globals, &[
        plain("Screens", "interface[0].screen_color_table", "The colours of words in the menus"),
        plain("HUD", "interface[0].hud_color_table", "The colours of words in the HUD"),
        plain("Dialogs", "interface[0].dialog_color_table", "The colours of words in dialogs"),
    ]),
];

const LOADING: &[Group] = &[group("loading", "Loading screens", Home::Globals, &[
    plain("Picture", "rasterizer_data[0].loading_screen", "What is behind a level that loads"),
    plain("Sweep", "rasterizer_data[0].loading_screen_sweep", "The light that goes over it"),
    plain("Spinners", "rasterizer_data[0].loading_screen_spinners", "What turns while it loads"),
    plain("Logos", "rasterizer_data[0].loading_screen_logos", "The logos on it"),
    plain("Tickers", "rasterizer_data[0].loading_screen_tickers", "The lines of figures on it"),
])];

const COLOURS: &[List] = &[List {
    id: "player-colours",
    name: "Player colours",
    one: "Colour",
    home: Home::Globals,
    path: "profile_colors",
    title: Title::Words(&[]),
    rows: &[plain("Colour", "color", "A colour a player can pick for their armour")],
}];

const fn area(id: &'static str, name: &'static str, groups: &'static [Group], lists: &'static [List]) -> Area {
    Area { id, name, body: Body::Rows, groups, lists }
}

/// The page a globals tag opens on.
pub const FIRST: &str = "movement";

/// Every area, as the tree lists them.
pub const PARTS: &[Part] = &[
    Part {
        name: "Players",
        areas: &[
            area(FIRST, "Movement and shields", MOVEMENT, &[]),
            area("aim", "Aim and look", AIM, &[]),
            area("hands", "Hands and body", &[], HANDS),
        ],
    },
    Part {
        name: "Enemies and allies",
        areas: &[
            Area { id: "difficulty", name: "Difficulty", body: Body::Difficulty, groups: &[], lists: &[] },
            area("fright", "What frightens them", FRIGHT, &[]),
        ],
    },
    Part {
        name: "The world",
        areas: &[
            area("materials", "Materials and impacts", &[], MATERIALS),
            Area { id: "armour", name: "Damage to armour", body: Body::Armour, groups: &[], lists: &[] },
            area("crashes", "Crashes", CRASHES, &[]),
            area("grenades", "Grenades", &[], GRENADES),
        ],
    },
    Part {
        name: "Multiplayer",
        areas: &[
            area("items", "Weapons and powerups", ITEMS, ITEM_LISTS),
            area("spawns", "Where players come back", SPAWNS, &[]),
            area("announcer", "Announcer", &[], ANNOUNCER),
            area("teams", "Team names and colours", TEAMS, TEAM_COLOURS),
        ],
    },
    Part {
        name: "The whole game",
        areas: &[
            area("sound", "Sound", SOUND, &[]),
            area("hud", "HUD and menus", HUD, &[]),
            area("loading", "Loading screens", LOADING, &[]),
            area("colours", "Player colours", &[], COLOURS),
        ],
    },
];

/// The damage table's kinds of damage, and an armour row of one.
pub const DAMAGES: &str = "damage_table[0].damage_groups";
pub const DAMAGE_NAME: &str = "name";
pub const ARMOURS: &str = "armor_modifiers";
pub const ARMOUR_TIMES: &str = "damage_multiplier";

/// Every area in the tree's order.
pub fn all() -> impl Iterator<Item = &'static Area> {
    PARTS.iter().flat_map(|p| p.areas)
}

pub fn by_id(id: &str) -> Option<&'static Area> {
    all().find(|a| a.id == id)
}

impl Area {
    /// The start of every field it shows in `home`, for telling whose a
    /// changed field is.
    pub fn holds(&self, home: Home, path: &str) -> bool {
        // `path` may name a part of a field, or an element of a list.
        let under = |start: &str| path.strip_prefix(start).is_some_and(|rest| rest.is_empty() || rest.starts_with(['[', '.']));
        match self.body {
            Body::Difficulty => home == Home::Globals && under("difficulty"),
            Body::Armour => home == Home::Globals && under("damage_table"),
            Body::Rows => {
                self.groups.iter().filter(|g| g.home == home).any(|g| g.rows.iter().any(|r| under(r.path)))
                    || self.lists.iter().any(|l| l.home == home && under(l.path))
            }
        }
    }

    /// Whether a search for `words` finds it: its name, or a row of its.
    pub fn found(&self, words: &str) -> bool {
        let words = words.trim().to_lowercase();
        let has = |text: &str| text.to_lowercase().contains(&words);
        let row = |r: &Row| has(r.name) || has(r.does);
        has(self.name)
            || self.groups.iter().any(|g| has(g.name) || g.rows.iter().any(row))
            || self.lists.iter().any(|l| has(l.name) || l.rows.iter().any(row))
            || (self.body == Body::Difficulty && crate::difficulty::rows().any(|r| has(r.name) || has(r.does)))
    }
}

/// A number as a row's note says it: `5.9`, `10.8`.
fn tenths(n: f32) -> String {
    format!("{n:.1}")
}

impl Note {
    /// The words after a number. `value` is the row's and `top` the speed
    /// it brings someone up to.
    pub fn told(self, does: &str, value: f32, top: Option<f32>) -> String {
        use crate::motion::{drop_of, jump_height, up_to_speed};
        match self {
            Note::None => String::new(),
            Note::Does => does.to_owned(),
            Note::FullSpeedIn(_) => match top.and_then(|top| up_to_speed(top, value)) {
                Some(s) => format!("Standing to full speed in {s:.2} seconds"),
                None => "Never gets up to speed".to_owned(),
            },
            Note::JumpHeight => format!("{:.2} units high", jump_height(value)),
            Note::Drop => format!("A drop of {} units", tenths(drop_of(value))),
            Note::DeadlyDrop => format!("A drop of {} units, whatever shield is left", tenths(drop_of(value))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::registry::{Field, Kind, Layout, Registry};

    /// The field at a path of a tag's layout, walked by name as the
    /// editor's tag paths are.
    fn field<'a>(layout: &'a Layout, path: &str) -> Option<&'a Field> {
        let (head, rest) = path.split_once('.').map_or((path, None), |(h, r)| (h, Some(r)));
        let name = head.split('[').next().unwrap();
        let f = layout.fields.iter().find(|f| f.name == name)?;
        match (rest, &f.kind) {
            (None, _) => Some(f),
            (Some(rest), Kind::Block(child)) => field(child, rest),
            _ => None,
        }
    }

    fn layout(home: Home) -> &'static Layout {
        Registry::builtin().group(map::FourCC(home.group())).unwrap()
    }

    fn check(home: Home, start: &str, row: &Row) {
        let path = format!("{start}{}", row.path);
        let f = field(layout(home), &path).unwrap_or_else(|| panic!("{home:?} {path}"));
        let count = match f.kind {
            Kind::Float { count, .. } | Kind::Int { count, .. } => count,
            _ => 1,
        };
        assert!(f.storage_refusal().is_none(), "{path} is reserved");
        assert_eq!(row.part.is_some(), count == 2, "{path} holds {count}");
        assert!(row.unit.is_empty() && row.bar.is_none() || matches!(f.kind, Kind::Float { .. }), "{path} is no number");
    }

    #[test]
    fn every_row_is_a_field_of_its_tag() {
        for area in all() {
            for g in area.groups {
                g.rows.iter().for_each(|r| check(g.home, "", r));
            }
            for l in area.lists {
                assert!(matches!(field(layout(l.home), l.path).unwrap().kind, Kind::Block(_)), "{}", l.path);
                let start = format!("{}[0].", l.path);
                l.rows.iter().for_each(|r| check(l.home, &start, r));
                if let Title::Field(name) = l.title {
                    assert!(field(layout(l.home), &format!("{start}{name}")).is_some(), "{} {name}", l.path);
                }
            }
        }
        for row in crate::difficulty::rows() {
            for n in 0..4 {
                assert!(field(layout(Home::Globals), &row.path(n)).is_some(), "{}", row.path(n));
            }
        }
        for path in [format!("{DAMAGES}[0].{DAMAGE_NAME}"), format!("{DAMAGES}[0].{ARMOURS}[0].{ARMOUR_TIMES}")] {
            assert!(field(layout(Home::Globals), &path).is_some(), "{path}");
        }
        for path in crate::motion::fall_edit(crate::motion::Landing::Kills, 9.0).map(|w| w.path) {
            assert!(field(layout(Home::Globals), path).is_some(), "{path}");
        }
        assert!(field(layout(Home::Fall), "damage_upper_bound").is_some());
    }

    #[test]
    fn the_tree_is_the_drawings() {
        let names: Vec<_> = PARTS.iter().map(|p| (p.name, p.areas.len())).collect();
        assert_eq!(names, [("Players", 3), ("Enemies and allies", 2), ("The world", 4), ("Multiplayer", 4), ("The whole game", 4)]);
        let mut ids: Vec<_> = all().map(|a| a.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 17);
        for area in all() {
            let mut keys: Vec<_> = area.groups.iter().map(|g| g.id).chain(area.lists.iter().map(|l| l.id)).collect();
            let n = keys.len();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), n, "{}", area.id);
        }
    }

    #[test]
    fn a_change_belongs_to_the_area_that_shows_it() {
        let owner = |home, path: &str| all().filter(|a| a.holds(home, path)).map(|a| a.id).collect::<Vec<_>>();
        assert_eq!(owner(Home::Globals, "player_information[0].run_forward"), ["movement"]);
        assert_eq!(owner(Home::Globals, "falling_damage[0].harmful_falling_velocity[1]"), ["movement"]);
        assert_eq!(owner(Home::Globals, "difficulty[0].imposs_enemy_damage"), ["difficulty"]);
        assert_eq!(owner(Home::Globals, "materials[7].friction"), ["materials"]);
        assert_eq!(owner(Home::Multiplayer, "universal[0].team_colors[1].color"), ["teams"]);
        assert_eq!(owner(Home::Model, "new_damage_info[0].stun_time"), ["movement"]);
        assert!(owner(Home::Biped, "difficulty[0].easy_enemy_damage").is_empty());
    }

    #[test]
    fn the_notes_say_what_the_drawing_says() {
        assert_eq!(Note::FullSpeedIn(RUN).told("", 9.6, Some(2.5)), "Standing to full speed in 0.26 seconds");
        assert_eq!(Note::FullSpeedIn(RUN).told("", 0.0, Some(2.5)), "Never gets up to speed");
        assert_eq!(Note::JumpHeight.told("", 3.08, None), "1.14 units high");
        assert_eq!(Note::Drop.told("", 6.205, None), "A drop of 4.6 units");
        assert_eq!(Note::Drop.told("", 8.011, None), "A drop of 7.7 units");
        assert_eq!(Note::DeadlyDrop.told("", 9.479, None), "A drop of 10.8 units, whatever shield is left");
        assert_eq!(Note::Does.told("Without being hit", 5.0, None), "Without being hit");
    }

    #[test]
    fn a_search_finds_a_row_by_its_words() {
        let found = |words: &str| all().filter(|a| a.found(words)).map(|a| a.id).collect::<Vec<_>>();
        assert!(found("crouch").contains(&"movement"));
        assert!(found("Enemies hit").contains(&"difficulty"));
        assert_eq!(found("ice cream"), ["movement"]);
        assert!(found("nothing of that kind at all").is_empty());
    }
}
