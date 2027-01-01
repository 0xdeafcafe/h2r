//! Halo 3 vehicles as Halo 2 `vehi` tags for the `halo3` sandbox
//! (docs/games/h3/vehicles.md).
//!
//! A vehicle is written over the Halo 2 vehicle of its kind
//! ([`VEHICLES`]), read from the store, the way the Spartan's biped is
//! written over Halo 2's player ([`crate::characters::spartan_biped`]):
//! the Halo 2 tag keeps what Halo 3's has no counterpart for (the crash
//! sound, the speeds a jeep, tank or Chopper block lacks, the flag bits
//! Halo 2's own code reads, the HUD, camera and phantom of a vehicle Halo
//! 3 names none for: [`Pieces`]), and takes from the Halo 3 tag its model
//! chain, seats, camera tracks, HUDs, melee damage, unit weapons, drive and
//! ground laws, friction and hover points, phantom box and AI flags:
//!
//! | Halo 3 | Halo 2 | Written |
//! |---|---|---|
//! | `vehi` | `vehi` | the template's, with the Halo 3 model chain, bounding sphere and default variant; attachments at markers the model has; the unit fields of [`UNIT_FIELDS`]; powered seats; seats ([`SEAT_FIELDS`]); unit weapons; the drive of its type block ([`DRIVE_FIELDS`], gears), the ground laws ([`GROUND_FIELDS`]), friction points ([`FRICTION_FIELDS`]) and hover points ([`HOVER_FIELDS`]) |
//! | `hlmt` | `hlmt` | render, collision, physics model and graph; the regions; the variants with their attached objects ([`objects::HlmtVariant`]) |
//! | `mode` | `mode` | skinned or rigid ([`crate::model::to_halo1_skinned`]) |
//! | `coll` | `coll` | as an object's, materials through the `hlmt`'s table |
//! | `phmo` | `phmo` | built: one body from the collision ([`vehicle_physics`]), of Halo 3's mass |
//! | `jmad` | `jmad` | the vehicle's graph ([`crate::animation`]) |
//! | a variant's object | its own `vehi` | converted the same way (a warthog's turret) |
//! | a unit weapon | `weap` | [`crate::arsenal::convert_item`] |
//!
//! Every value copied is a field both games' definitions name for the same
//! quantity; angles Halo 2 keeps in degrees and Halo 3 in radians are
//! converted ([`Unit::Degrees`]).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use h1_assets::models::h1 as h1m;
use h1_store::Refs;
use h3_map::biped::DamageInformation;
use h3_map::resource::MapSet;
use h3_map::tag::{Struct, Value};
use h3_map::{FourCc, H3Map, TagId as H3Id};
use map::FourCC;
use map::build::Block;
use tags::defs::{self, Defs, Record, Str, Target, Val};
use tags::repo::{LooseTag, TagFormat, TagKey};

use crate::arsenal::{self, ItemKind, Num};
use crate::vehicle_functions::{self, FunctionSource};
use crate::characters::{DamageMaterials, collision_globals, damage_information, graph_out_modes, hlmt_materials};
use crate::objects::{
    Collision, Header, HlmtState, HlmtVariant, ModelRefs, Object, Out, h3_key, hlmt_root_edited, mode_out, read_collision,
    render_model,
};
use crate::{Error, Result, invalid, model};

/// Each Halo 3 vehicle this converts and the Halo 2 vehicle its `vehi` is
/// written over, by tag path. The template's vehicle type must be the one
/// Halo 3's type block maps to ([`TYPE_BLOCKS`]). Halo 2 has no Mongoose,
/// troop turret or Halo 3 machine-gun turret: the Mongoose is a jeep on
/// the warthog, the troop bed and the Scorpion's machine gun turrets on
/// the warthog's chaingun turret, the stand-alone machine gun on Halo 2's
/// human turret. Nor has it a Prowler, plasma cannon or Elephant: the
/// Prowler is a scout on the Ghost, the plasma cannon a turret on the
/// Covenant turret (as the Shade), the Elephant a tank on the Scorpion.
/// The Hornet (a `vtol_type`) is a dropship on the Pelican, the Chopper
/// (a `chopper_type`) a jeep on the warthog; what Halo 2's type has no
/// field for goes in the `vehi` engine extension ([`VTOL_EXTENSION`],
/// [`CHOPPER_EXTENSION`]).
pub const VEHICLES: &[(&str, &str)] = &[
    ("objects\\vehicles\\warthog\\warthog", "objects\\vehicles\\warthog\\warthog"),
    ("objects\\vehicles\\warthog\\warthog_gauss", "objects\\vehicles\\warthog\\warthog"),
    ("objects\\vehicles\\warthog\\turrets\\chaingun\\chaingun", "objects\\vehicles\\warthog\\turrets\\chaingun\\chaingun"),
    ("objects\\vehicles\\warthog\\turrets\\gauss\\gauss", "objects\\vehicles\\warthog\\turrets\\gauss\\gauss"),
    ("objects\\vehicles\\warthog\\turrets\\troop\\troop", "objects\\vehicles\\warthog\\turrets\\chaingun\\chaingun"),
    ("objects\\vehicles\\mongoose\\mongoose", "objects\\vehicles\\warthog\\warthog"),
    ("objects\\vehicles\\ghost\\ghost", "objects\\vehicles\\ghost\\ghost"),
    ("objects\\vehicles\\banshee\\banshee", "objects\\vehicles\\banshee\\banshee"),
    ("objects\\vehicles\\scorpion\\scorpion", "objects\\vehicles\\scorpion\\scorpion"),
    ("objects\\vehicles\\scorpion\\turrets\\cannon\\cannon", "objects\\vehicles\\scorpion\\turrets\\cannon\\cannon_mp"),
    (
        "objects\\vehicles\\scorpion\\turrets\\anti_infantry\\anti_infantry",
        "objects\\vehicles\\warthog\\turrets\\chaingun\\chaingun",
    ),
    ("objects\\vehicles\\wraith\\wraith", "objects\\vehicles\\wraith\\wraith"),
    ("objects\\vehicles\\wraith\\turrets\\mortar\\mortar", "objects\\vehicles\\wraith\\turrets\\mortar\\mortar_mp"),
    ("objects\\vehicles\\wraith\\turrets\\anti_air\\anti_air", "objects\\vehicles\\wraith\\turrets\\mortar\\mortar_mp"),
    (
        "objects\\vehicles\\wraith\\turrets\\anti_infantry\\anti_infantry",
        "objects\\vehicles\\wraith\\turrets\\minigun\\minigun",
    ),
    (
        "objects\\vehicles\\wraith\\turrets\\anti_infantry\\anti_infantry_anti_air_wraith",
        "objects\\vehicles\\wraith\\turrets\\minigun\\minigun",
    ),
    ("objects\\weapons\\turret\\machinegun_turret\\machinegun_turret", "objects\\vehicles\\h_turret_ap\\h_turret_ap"),
    ("objects\\vehicles\\shade\\shade", "objects\\vehicles\\c_turret_ap\\c_turret_ap"),
    // The Prowler (`mauler`, a scout type block, cargo xtask probe h3-sandbox-inventory)
    // on the Ghost; its gunner's turret on the Wraith's.
    ("objects\\vehicles\\mauler\\mauler", "objects\\vehicles\\ghost\\ghost"),
    (
        "objects\\vehicles\\mauler\\anti_infantry\\anti_infantry",
        "objects\\vehicles\\wraith\\turrets\\minigun\\minigun",
    ),
    // The plasma cannon turret on Halo 2's Covenant turret, as the Shade.
    ("objects\\weapons\\turret\\plasma_cannon\\plasma_cannon", "objects\\vehicles\\c_turret_ap\\c_turret_ap"),
    // What only missions have: the missile pod on its mount, the Sentinels'
    // hatch (a turret type block nobody mans), Truth's throne as a hologram
    // and the drop pod.
    (r"objects\weapons\turret\missile_pod\missile_pod", r"objects\vehicles\h_turret_ap\h_turret_ap"),
    (r"objects\levels\shared\sentinel_emitter\sentinel_emitter", r"objects\vehicles\c_turret_ap\c_turret_ap"),
    (
        r"objects\vehicles\gravity_throne\gravity_throne_holo\gravity_throne_holo",
        r"objects\vehicles\gravity_throne\gravity_throne",
    ),
    (r"objects\vehicles\insertion_pod\insertion_pod", r"objects\vehicles\insertion_pod\insertion_pod"),
    // Snowbound's Covenant defender (`cov_defender`, a turret type block)
    // on the same turret, manned: the automated fire is the map's turret AI.
    (
        "objects\\levels\\multi\\snowbound\\cov_defender\\cov_defender",
        "objects\\vehicles\\c_turret_ap\\c_turret_ap",
    ),
    // Shrine's Covenant defender on the same turret, as Snowbound's; the
    // security camera of Cyberdyne (a turret type block) on it as well, the
    // camera's own tag is what a `halo3` build places.
    (
        "objects\\levels\\multi\\shrine\\shrine_defender\\shrine_defender",
        "objects\\vehicles\\c_turret_ap\\c_turret_ap",
    ),
    (
        "objects\\levels\\multi\\cyberdyne\\security_camera\\security_camera",
        "objects\\vehicles\\c_turret_ap\\c_turret_ap",
    ),
    // Avalanche's own vehicles: the same ones in snow colours, and its
    // light Hornet. Each on the template of its plain one.
    (r"objects\vehicles\warthog\warthog_snow", r"objects\vehicles\warthog\warthog"),
    (
        r"objects\vehicles\warthog\turrets\chaingun\chaingun_snow",
        r"objects\vehicles\warthog\turrets\chaingun\chaingun",
    ),
    (r"objects\vehicles\warthog\turrets\gauss\gauss_snow", r"objects\vehicles\warthog\turrets\gauss\gauss"),
    (r"objects\vehicles\mongoose\mongoose_snow", r"objects\vehicles\warthog\warthog"),
    (r"objects\vehicles\ghost\ghost_snow", r"objects\vehicles\ghost\ghost"),
    (r"objects\vehicles\scorpion\scorpion_snow", r"objects\vehicles\scorpion\scorpion"),
    (r"objects\vehicles\scorpion\turrets\cannon\cannon_snow", r"objects\vehicles\scorpion\turrets\cannon\cannon_mp"),
    (
        r"objects\vehicles\scorpion\turrets\anti_infantry\anti_infantry_snow",
        r"objects\vehicles\warthog\turrets\chaingun\chaingun",
    ),
    (r"objects\levels\dlc\sidewinder\hornet_lite\hornet_lite", r"objects\vehicles\pelican\pelican"),
    // The Hornet on Halo 2's Pelican (type 3), the Chopper on the warthog
    // (type 1: Halo 2's jeep runs both its gears and anti-gravity points,
    // docs/games/h3/notes/2026-12-06-hornet-chopper-research.md).
    ("objects\\vehicles\\hornet\\hornet", "objects\\vehicles\\pelican\\pelican"),
    ("objects\\vehicles\\brute_chopper\\brute_chopper", "objects\\vehicles\\warthog\\warthog"),
    // Sierra's dropships use the plane block, not the Hornet's VTOL block.
    // Variants share the Halo 2 template but keep distinct Halo 3 keys.
    (r"objects\vehicles\phantom\phantom", r"objects\vehicles\phantom\phantom"),
    (
        r"objects\vehicles\phantom\turrets\chin_gun\chin_gun",
        r"objects\vehicles\phantom\turrets\chin_gun\chin_gun",
    ),
    (
        r"objects\vehicles\phantom\turrets\chin_gun\chin_gun_friendly",
        r"objects\vehicles\phantom\turrets\chin_gun\chin_gun",
    ),
    (r"objects\vehicles\pelican\pelican", r"objects\vehicles\pelican\pelican"),
    (
        r"objects\vehicles\pelican\pelican_rocket_pod\pelican_rocket_pod",
        r"objects\vehicles\pelican\pelican_rocket_pod\pelican_rocket_pod",
    ),
    (
        r"objects\vehicles\pelican\pelican_rocket_pod02\pelican_rocket_pod02",
        r"objects\vehicles\pelican\pelican_rocket_pod\pelican_rocket_pod",
    ),
    (r"objects\vehicles\banshee\banshee_ambient", r"objects\vehicles\banshee\banshee"),
    // Sandtrap's Elephant (`behemoth`, a tank type block) on the Scorpion;
    // its turret on the warthog's chaingun.
    ("objects\\levels\\multi\\shrine\\behemoth\\behemoth", "objects\\vehicles\\scorpion\\scorpion"),
    (
        "objects\\levels\\multi\\shrine\\behemoth\\behemoth_turret",
        "objects\\vehicles\\warthog\\turrets\\chaingun\\chaingun",
    ),
];

/// The Halo 2 vehicle a Halo 3 vehicle at `path` is written over.
pub fn template_of(path: &str) -> Option<&'static str> {
    VEHICLES.iter().find(|(h3, _)| h3.eq_ignore_ascii_case(path)).map(|(_, h2)| *h2)
}

/// Halo 3's vehicle type blocks (`vehi +0x310..+0x388`, one element on a
/// vehicle) and Halo 2's vehicle type (`vehi +0x1f0`) each maps to. V: the
/// retail templates hold 1 (warthog), 4 (ghost), 5 (banshee); Riverworld's
/// warthog and mongoose fill the jeep block, the ghost and wraith the
/// scout block, the banshee the fighter block, the scorpion the tank
/// block, every turret the turret block, the Hornet the vtol block, the
/// Chopper the chopper block. Sierra's Phantom and Pelican use the human
/// plane block and their own Halo 2 dropship templates. E: Halo 2's type 3 routine (`f2360`) flies
/// on speeds and slide rates; type 1's (`f1f80`) runs the engine and
/// gears, and the shared tail every type ends in (`206090`) reads the
/// anti-gravity and friction points, so the jeep runs the Chopper's
/// wheels and hover points both.
pub const TYPE_BLOCKS: &[(&str, u32)] = &[
    ("human_tank_type", 0),
    ("human_jeep_type", 1),
    ("human_plane_type", 3),
    ("alien_scout_type", 4),
    ("alien_fighter_type", 5),
    ("turret_type", 6),
    ("vtol_type", 3),
    ("chopper_type", 1),
];

/// Halo 3's type blocks Halo 2 has no vehicle type for: a vehicle that
/// fills one is not converted.
pub const UNSUPPORTED_TYPES: &[&str] = &["mantis_type", "guardian_type"];

/// How a value carries from Halo 3's field to Halo 2's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// As it is.
    Same,
    /// Radians to degrees. V: Halo 2's `maximum_left_turn`,
    /// `maximum_right_turn`, `turn_rate` and `damping_cusp_angle` are
    /// degrees (warthog 50, -50, 450, 5; banshee turn rate 540), Halo 3's
    /// radians (banshee turn rate 9.4248, which is 540 degrees).
    Degrees,
}

use Unit::{Degrees, Same};

/// A field pair: (Halo 2 name, Halo 3 name, unit).
pub type Pair = (&'static str, &'static str, Unit);

/// The unit fields of `vehi` copied (Halo 2 path under `unit.`). V: the
/// retail and Halo 3 warthogs agree on the field of view (1.2217), the
/// acceleration range (0.3333, 0.3333, 0.6667) and `right_hand_node`
/// (`gun`).
pub const UNIT_FIELDS: &[Pair] = &[
    ("camera_field_of_view", "camera_field_of_view", Same),
    ("camera_marker_name", "camera_marker_name", Same),
    ("pitch_auto_level", "pitch_auto_level", Same),
    ("pitch_range", "pitch_range", Same),
    ("acceleration_range", "acceleration_range", Same),
    ("action_acceleration_scale", "acceleration_action_scale", Same),
    ("attachment_acceleration_scale", "acceleration_attach_scale", Same),
    ("right_hand_node", "right_hand_node", Same),
    ("left_hand_node", "left_hand_node", Same),
    ("preferred_gun_node", "preferred_gun_node", Same),
];

/// A seat's fields (Halo 2 `vehi +0x1c8`, `0xb0`; Halo 3 `+0x2a0`,
/// `0xe4`). Halo 3's seat is Halo 2's with `in_seat_string` at `+0x1c`
/// and the camera's springs and acceleration added. V: the retail and
/// Halo 3 warthog driver seats agree on label `warthog_d`, markers
/// `driver` and `driver_enter`, turnover 0.65, AI threat 12 and role 5,
/// listener 0.6, speed references 5.5, 9, 1.6, entry radius 1.25 and
/// relative velocity 3.
pub const SEAT_FIELDS: &[Pair] = &[
    ("label", "seat_animation", Same),
    ("seat_marker_name", "seat_marker_name", Same),
    ("entry_marker_name", "entry_marker_s_name", Same),
    ("boarding_grenade_marker", "boarding_grenade_marker", Same),
    ("boarding_grenade_string", "boarding_grenade_string", Same),
    ("boarding_melee_string", "boarding_melee_string", Same),
    ("seat_hit_reaction_scale", "ping_scale", Same),
    ("turnover_time", "turnover_time", Same),
    ("acceleration_range", "acceleration_range", Same),
    ("seat_action_acceleration_scale", "acceleration_action_scale", Same),
    ("seat_attachment_acceleration_scale", "acceleration_attach_scale", Same),
    ("ai_threat_rating", "ai_scariness", Same),
    ("ai_seat_role", "ai_seat_type", Same),
    ("boarding_target_seat", "boarding_seat_index", Same),
    ("listener_blend", "listener_interpolation_factor", Same),
    ("yaw_rate_bounds", "yaw_rate_bounds", Same),
    ("pitch_rate_bounds", "pitch_rate_bounds", Same),
    ("low_speed_reference", "minimum_speed_reference", Same),
    ("high_speed_reference", "maximum_speed_reference", Same),
    ("speed_response_exponent", "speed_exponent", Same),
    ("camera_marker_name", "camera_marker_name", Same),
    ("camera_submerged_marker_name", "camera_submerged_marker_name", Same),
    ("pitch_auto_level", "pitch_auto_level", Same),
    ("pitch_range", "pitch_range", Same),
    ("enter_seat_string", "enter_seat_string", Same),
    ("yaw", "yaw", Same),
    ("entry_radius", "entry_radius", Same),
    ("entry_marker_cone_angle", "entry_marker_cone_angle", Same),
    ("entry_marker_facing_angle", "entry_marker_facing_angle", Same),
    ("maximum_relative_velocity", "maximum_relative_velocity", Same),
    ("invisible_seat_region", "invisible_seat_region", Same),
];

/// The seat flag bits both games give the same meaning: 0 to 19. V: the
/// retail and Halo 3 warthog seats hold the same words (`0x48014`,
/// `0x1070`, `0x1810`, `0x5810`), and Halo 1's import reads bits 2, 3, 9,
/// 11, 15 to 18 of Halo 2's seat as Halo 3's plugin names them (driver,
/// gunner, not valid without driver, boarding, open and close, not for
/// players, not for others, player gunner); bit 19 (invisible under major
/// damage) is Halo 2's own bit 19 of the same name. A set bit above is
/// carried ([`SEAT_FLAGS_CARRIED`]).
pub const SEAT_FLAGS_KEPT: u32 = (1 << 20) - 1;

/// Halo 2's seat flag the engine's enter-seat search reads to enter a
/// seat only to take the seat `boarding_seat_index` names (bit 11).
pub const SEAT_BOARDING: u32 = 1 << 11;

/// Halo 3's seat flags above Halo 2's range (bit 20 up), by bit. Halo 2's seat flags
/// word defines none of them and its code tests none (the engine extension:
/// the bits ride in the same word, bits 20 to 30), so the sim reads them
/// through `sim_objects::seat_ext`.
const SEAT_FLAGS_CARRIED_NAMES: &[(u32, &str)] = &[
    (20, "melee instant killable"),
    (21, "leader preference"),
    (22, "allows exit and detach"),
    (23, "blocks headshots"),
    (24, "exits to ground"),
    (25, "closes early opens late"),
    (26, "forward from attachment"),
    (27, "disallow AI shooting"),
    (28, "closes early opens early"),
    (29, "closes late opens late"),
    (30, "prevents weapon stowing"),
];

/// Why the sim does not run a carried seat flag, by name; `None` for a flag it
/// runs (`sim_objects::seat_ext`): melee instant killable (the melee hook),
/// blocks headshots (the damage section pass), disallow AI shooting (the
/// weapon's trigger input) and prevents weapon stowing (Halo 2's `allows
/// weapons`). Allows exit and detach gates the turret detach only; its exit
/// half is named. Each reason names the Halo 2 code that would run it.
pub fn seat_flag_unrun(name: &str) -> Option<&'static str> {
    Some(match name {
        "melee instant killable" | "blocks headshots" | "disallow AI shooting" | "prevents weapon stowing" => return None,
        "leader preference" => "the AI picks a vehicle seat in Halo 2's guest code (the vehicle entry, `0x274a50`), which has no seam to rank seats",
        "allows exit and detach" => {
            "it gates the turret detach (a seat without it exits as a tap), but not a plain exit: Halo 2's exit action (`e68c0`) and fall test (`e3700`, `sim_objects::biped::seat`) have no seam for it"
        }
        "exits to ground" => "the rider's landing is placed by Halo 2's exit action and fall test (`e68c0`, `e3700`), which have no seam to pick the ground",
        "closes early opens late" | "closes early opens early" | "closes late opens late" => {
            "Halo 2's seat has no door timing: the entry and exit animations decide when it opens and closes"
        }
        "forward from attachment" => "Halo 2's seat aim is its own unit aim code, which has no seam to turn the seat's forward",
        _ => "no sim code reads it",
    })
}

/// Halo 3's seat flag bits 20 to 30, carried in Halo 2's seat flags word.
pub const SEAT_FLAGS_CARRIED: u32 = ((1 << 31) - 1) & !SEAT_FLAGS_KEPT;

/// Halo 2's `allows weapons` seat flag (bit 5), the one Halo 3 flag with a
/// Halo 2 counterpart past bit 18: Halo 3's `prevents weapon stowing` (bit
/// 30) keeps the rider's weapon in hand, which Halo 2 does for a seat that
/// allows weapons.
pub const SEAT_ALLOWS_WEAPONS: u32 = 1 << 5;
const SEAT_DRIVER: u32 = 1 << 2;
const SEAT_GUNNER: u32 = 1 << 3;
const SEAT_PREVENTS_STOWING: u32 = 1 << 30;

/// A Halo 3 seat's flags as Halo 2's: bits 0 to 19 as they are (driver,
/// gunner, boarding, allow AI noncombatants, the player gunner), bits 20 to
/// 30 carried in the same word (`SEAT_FLAGS_CARRIED`), the boarding bit set
/// on a seat that names a boarding target, so Halo 2's enter-seat search
/// enters it as Halo 3's does, and `allows weapons` set on a passenger seat
/// (neither driver nor gunner) that prevents weapon stowing. Returns the
/// flags and the names of the carried bits.
pub fn seat_flags(h3: u32, boarding_target: i64) -> (u32, Vec<&'static str>) {
    let mut h2 = h3 & (SEAT_FLAGS_KEPT | SEAT_FLAGS_CARRIED);
    if boarding_target >= 0 {
        h2 |= SEAT_BOARDING;
    }
    if h3 & SEAT_PREVENTS_STOWING != 0 && h3 & (SEAT_DRIVER | SEAT_GUNNER) == 0 {
        h2 |= SEAT_ALLOWS_WEAPONS;
    }
    let carried = SEAT_FLAGS_CARRIED_NAMES.iter().filter(|(b, _)| h3 & (1 << b) != 0).map(|(_, n)| *n).collect();
    (h2, carried)
}

/// A seat marker of a Halo 3 seat as Halo 2 finds it on the converted
/// model: the name, when the model has it (or it is empty, the object's
/// origin); else the template seat's when the model has that; else empty,
/// the origin, as Halo 2's entry search takes. The bool is whether the
/// name changed.
pub fn seat_marker(name: &str, template: &str, markers: &[String]) -> (String, bool) {
    if name.is_empty() || markers.iter().any(|m| m == name) {
        return (name.to_owned(), false);
    }
    if !template.is_empty() && markers.iter().any(|m| m == template) {
        return (template.to_owned(), true);
    }
    (String::new(), true)
}

/// The label a seat is written with. Halo 2's unit code finds the rider's
/// animation by the seat label in the rider's graph, which holds Halo 2's
/// vehicles' labels only: a Halo 3 label the converted vehicle graph has
/// a mode for is kept (the vehicle animates), as is every label of a
/// vehicle with no graph; one a graph lacks takes the template seat's label when that is a
/// different one, so the rider sits in Halo 2's pose of its kind.
pub fn seat_label(label: &str, template: &str, graph_modes: &[String]) -> String {
    let own = !graph_modes.is_empty() && graph_modes.iter().any(|m| m == label);
    if own || graph_modes.is_empty() || template.is_empty() { label.to_owned() } else { template.to_owned() }
}

/// The powered seats (Halo 2 `unit +0x1b8`, Halo 3 `+0x288`).
pub const POWERED_FIELDS: &[Pair] =
    &[("driver_power_rise_time", "driver_powerup_time", Same), ("driver_power_fall_time", "driver_powerdown_time", Same)];

/// Per Halo 3 type block, its fields copied to Halo 2's `vehi` root. V:
/// the retail and Halo 3 ghosts agree on all eight speeds (5, 2.5, 6, 8,
/// 2.5, 2.5, 3, 10), the banshees on the speed rates (15, 25) and turn
/// rate (540 degrees).
pub const DRIVE_FIELDS: &[(&str, &[Pair])] = &[
    (
        "human_jeep_type",
        &[
            ("damping_cusp_angle", "overdampen_cusp_angle", Degrees),
            ("damping_exponent", "overdampen_exponent", Same),
            ("maximum_left_turn", "maximum_left_turn", Degrees),
            ("maximum_right_turn", "maximum_right_turn_negative", Degrees),
            ("turn_rate", "turn_rate", Degrees),
            ("engine_moment", "engine_moment", Same),
            ("engine_maximum_angular_velocity", "engine_maximum_angular_velocity", Same),
            ("wheel_circumference", "wheel_circumferance", Same),
        ],
    ),
    (
        "human_tank_type",
        &[
            ("engine_moment", "engine_moment", Same),
            ("engine_maximum_angular_velocity", "engine_maximum_angular_velocity", Same),
            ("wheel_circumference", "wheel_circumferance", Same),
            // The differential controller's steering limits: Halo 2's
            // tank steers by the stick scaled and limited by the left and
            // right slide (`unit +0x22c`, `+0x230`), and its tread update
            // reads the slide acceleration and deceleration; Halo 3's
            // forward differentials are the same four numbers.
            ("maximum_left_slide", "maximum_left_differential", Same),
            ("maximum_right_slide", "maximum_right_differential", Same),
            ("slide_acceleration", "differential_acceleration", Same),
            ("slide_deceleration", "differential_deceleration", Same),
        ],
    ),
    (
        "alien_scout_type",
        &[
            ("damping_cusp_angle", "overdampen_cusp_angle", Degrees),
            ("damping_exponent", "overdampen_exponent", Same),
            ("maximum_forward_speed", "maximum_forward_speed", Same),
            ("maximum_reverse_speed", "maximum_reverse_speed", Same),
            ("speed_acceleration", "speed_acceleration", Same),
            ("speed_deceleration", "speed_deceleration", Same),
            ("maximum_left_slide", "maximum_left_slide", Same),
            ("maximum_right_slide", "maximum_right_slide", Same),
            ("slide_acceleration", "slide_acceleration", Same),
            ("slide_deceleration", "slide_deceleration", Same),
        ],
    ),
    (
        "alien_fighter_type",
        &[
            ("damping_cusp_angle", "overdampen_cusp_angle", Degrees),
            ("damping_exponent", "overdampen_exponent", Same),
            ("maximum_left_turn", "maximum_left_turn", Degrees),
            ("maximum_right_turn", "maximum_right_turn_negative", Degrees),
            ("turn_rate", "turn_rate", Degrees),
            ("maximum_forward_speed", "maximum_forward_speed", Same),
            ("maximum_reverse_speed", "maximum_reverse_speed", Same),
            ("speed_acceleration", "speed_acceleration", Same),
            ("speed_deceleration", "speed_deceleration", Same),
            ("maximum_left_slide", "maximum_left_slide", Same),
            ("maximum_right_slide", "maximum_right_slide", Same),
            ("slide_acceleration", "slide_acceleration", Same),
            ("slide_deceleration", "slide_deceleration", Same),
            ("flight_torque_scale", "flying_torque_scale", Same),
        ],
    ),
    // The plane block already stores its speed limits and rates. There
    // is no need to derive them from thrust as for the Hornet.
    (
        "human_plane_type",
        &[
            ("maximum_forward_speed", "maximum_forward_speed", Same),
            ("maximum_reverse_speed", "maximum_reverse_speed", Same),
            ("speed_acceleration", "speed_acceleration", Same),
            ("speed_deceleration", "speed_deceleration", Same),
            ("maximum_left_slide", "maximum_left_slide", Same),
            ("maximum_right_slide", "maximum_right_slide", Same),
            ("slide_acceleration", "slide_acceleration", Same),
            ("slide_deceleration", "slide_deceleration", Same),
            ("flight_torque_scale", "flying_torque_scale", Same),
            ("air_drag_deceleration", "air_friction_deceleration", Same),
            ("thrust_multiplier", "thrust_scale", Same),
        ],
    ),
    ("turret_type", &[]),
    // The owner's map: the turns as they are; Halo 3's thrust maxima as
    // type 3's acceleration rates; the speeds are derived
    // ([`vtol_speeds`]).
    (
        "vtol_type",
        &[
            ("maximum_left_turn", "maximum_left_turn", Degrees),
            ("maximum_right_turn", "maximum_right_turn_negative", Degrees),
            ("turn_rate", "turn_rate", Degrees),
            ("speed_acceleration", "maximum_forward_acceleration", Same),
            ("slide_acceleration", "maximum_left_acceleration", Same),
            ("speed_deceleration", "constant_deceleration", Same),
        ],
    ),
    (
        "chopper_type",
        &[
            ("damping_cusp_angle", "overdampen_cusp_angle", Degrees),
            ("damping_exponent", "overdampen_exponent", Same),
            ("maximum_left_turn", "maximum_left_turn", Degrees),
            ("maximum_right_turn", "maximum_right_turn_negative", Degrees),
            ("turn_rate", "turn_rate", Degrees),
            ("engine_moment", "engine_moment", Same),
            ("engine_maximum_angular_velocity", "engine_maximum_angular_velocity", Same),
            ("wheel_circumference", "wheel_circumferance", Same),
        ],
    ),
];

/// The Hornet's `vtol_type` fields Halo 2's type 3 has none for, into the
/// `vehi` engine extension (`docs/formats/tags/objects.md`, "Engine
/// extension: vehi"). Angles stay radians, as the extension keeps them.
/// `up_acceleration` is here because type 3's lift shares
/// `slide_acceleration` (`+0x234`) with the slide, which holds
/// `maximum_left_acceleration`.
pub const VTOL_EXTENSION: &[Pair] = &[
    ("vtol_left_lift_marker", "left_lift_marker", Same),
    ("vtol_right_lift_marker", "right_lift_marker", Same),
    ("vtol_thrust_marker", "thrust_marker", Same),
    ("vtol_full_lift_angle_up", "full_lift_angle_up", Same),
    ("vtol_lift_dead_angle_up", "lift_dead_angle_up", Same),
    ("vtol_full_lift_angle_down", "full_lift_angle_down", Same),
    ("vtol_lift_dead_angle_down", "lift_dead_angle_down", Same),
    ("vtol_lift_arm_pivot_length", "lift_arm_pivot_length", Same),
    ("vtol_lift_angles_acceleration", "lift_angles_acceleration", Same),
    ("vtol_render_lift_angles_acceleration", "render_lift_angles_acceleration", Same),
    ("vtol_propeller_rotation_speed", "propeller_rotation_speed", Same),
    ("vtol_rise_target_lag", "rise_target_lag", Same),
    ("vtol_up_acceleration", "up_acceleration", Same),
    ("vtol_drag_coefficient", "drag_coeficient", Same),
    ("vtol_constant_deceleration", "constant_deceleration", Same),
    ("vtol_rotor_damping", "rotor_damping", Same),
    ("vtol_magic_angular_acceleration_exponent", "magic_angular_acceleration_exponent", Same),
    ("vtol_magic_angular_acceleration_scale", "magic_angular_acceleration_scale", Same),
    ("vtol_magic_angular_acceleration_k", "magic_angular_acceleration_k", Same),
];

/// The Chopper's `chopper_type` fields Halo 2's jeep has none for, into
/// the `vehi` engine extension.
pub const CHOPPER_EXTENSION: &[Pair] = &[
    ("chopper_rotation_marker", "rotation_marker", Same),
    ("chopper_magic_turning_scale", "magic_turning_scale", Same),
    ("chopper_magic_turning_acceleration", "magic_turning_acceleration", Same),
    ("chopper_magic_turning_maximum_velocity", "magic_turning_maximum_velocity", Same),
    ("chopper_magic_turning_exponent", "magic_turning_exponent", Same),
    ("chopper_bank_to_slide_ratio", "bank_to_slide_ratio", Same),
    ("chopper_bank_slide_exponent", "bank_slide_exponent", Same),
    ("chopper_bank_to_turn_ratio", "bank_to_turn_ratio", Same),
    ("chopper_bank_turn_exponent", "bank_turn_exponent", Same),
    ("chopper_bank_fraction", "bank_fraction", Same),
    ("chopper_bank_rate", "bank_rate", Same),
    ("chopper_wheel_acceleration", "wheel_acceleration", Same),
    ("chopper_gyroscopic_damping", "gyroscopic_damping", Same),
];

/// The boost (`vehi` root, every vehicle that has one): Halo 2's cycle
/// words from Halo 3's. Halo 2's own boost (the Ghost's and the Banshee's)
/// runs on them. The push along the heading has no Halo 2 field:
/// `chopper_boost_push` holds Halo 3's peak power again, for the Chopper.
pub const BOOST_FIELDS: &[Pair] = &[
    ("boost_peak", "boost_peak_power", Same),
    ("boost_rise_power", "boost_rise_power", Same),
    ("boost_peak_duration", "boost_peak_time", Same),
    ("boost_fall_power", "boost_fall_power", Same),
    ("boost_recovery_time", "boost_dead_time", Same),
    ("chopper_boost_push", "boost_peak_power", Same),
];

/// The extension's behaviour bits (`vehi +0x304`, `h3_behaviours`).
pub const BEHAVIOUR_VTOL: u32 = 1 << 0;
pub const BEHAVIOUR_CHOPPER: u32 = 1 << 1;
/// A jeep-type vehicle that boosts (the Mongoose): the engine runs Halo 2's
/// boost words as a speed limit on it.
pub const BEHAVIOUR_BOOST: u32 = 1 << 3;
/// A vehicle that floats: the extension holds its water values
/// ([`Water`]) for the native buoyancy step.
pub const BEHAVIOUR_BUOYANT: u32 = 1 << 4;

/// Halo 3's tick rate, the drag's clamp scale (`*(short *)(clock + 4)`,
/// 30 on Halo 3).
pub const H3_TICK_RATE: f32 = 30.0;

/// The Hornet's drag on a speed `v` (`0x82375b18` step 6): the
/// deceleration `v ((drag v)^2 + clamp(constant - (drag v)^2, 0, ticks v))`.
pub fn vtol_drag(v: f32, drag: f32, constant: f32) -> f32 {
    let quad = (drag * v) * (drag * v);
    v * (quad + (constant - quad).clamp(0.0, H3_TICK_RATE * v))
}

/// The speed at which thrust `accel` meets the Hornet's drag: its
/// terminal speed, the Halo 2 speed limit it is written as. `None` when
/// the drag never reaches `accel`.
pub fn terminal_speed(accel: f32, drag: f32, constant: f32) -> Option<f32> {
    terminal_speed_by(accel, |v| vtol_drag(v, drag, constant))
}

/// The speed at which `decel` (rising with speed) meets thrust `accel`.
fn terminal_speed_by(accel: f32, decel: impl Fn(f32) -> f32) -> Option<f32> {
    if accel <= 0.0 {
        return Some(0.0);
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    while decel(hi) < accel {
        hi *= 2.0;
        if hi > 1.0e6 {
            return None;
        }
    }
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if decel(mid) < accel {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(0.5 * (lo + hi))
}

/// `alien_scout_type.specific_type` of a hovercraft (the Prowler): the
/// scout update (`0x823714e8`, `*(char *)(block + 0x28) == 4`) thrusts it
/// by `speed_acceleration` forward and `speed_deceleration` in reverse
/// (times the throttle, the driver's power and the mass), with no slide
/// thrust and none of the speed fields the Ghost's branch reads.
pub const SCOUT_HOVERCRAFT: i64 = 4;

/// The scout update's drag on a speed `v` (`0x823714e8`, after the thrust):
/// the velocity is normalised (`0x8209b308` returns the length and scales
/// the vector to one) and its opposite scaled by
/// `(drag v)^2 + clamp(constant - (drag v)^2, 0, ticks v)`: an acceleration,
/// the same for every mass, whose clamp is the speed one tick would take off
/// whole.
pub fn scout_drag(v: f32, drag: f32, constant: f32) -> f32 {
    let quad = (drag * v) * (drag * v);
    quad + (constant - quad).clamp(0.0, H3_TICK_RATE * v)
}

/// A hovercraft's speed limits from its thrust and drag: `(forward,
/// reverse)`, each the speed at which that thrust meets [`scout_drag`]
/// (the Prowler's 10 and 5 against drag 0.45 and 2.5 settle at 7.03 and
/// 4.97). `None` for a scout of another specific type (the Ghost and
/// Wraith carry their speed fields) or a drag that never meets the thrust.
pub fn hover_speeds(drive: &Fields) -> Option<[f32; 2]> {
    if int_of(drive, "specific_type") != SCOUT_HOVERCRAFT {
        return None;
    }
    let f = |name: &str| match drive.get(name) {
        Some(H3Val::Num(Num::Float(x))) => *x,
        _ => 0.0,
    };
    let (drag, constant) = (f("drag_coeficient"), f("constant_deceleration"));
    let terminal = |accel: f32| terminal_speed_by(accel, |v| scout_drag(v, drag, constant));
    Some([terminal(f("speed_acceleration"))?, terminal(f("speed_deceleration"))?])
}

/// A scout, plane or tank block's Halo 3 numbers that reach no Halo 2 field:
/// those `pairs` do not carry and a hovercraft's derived speeds do not
/// read (the other blocks name their losses with their extension).
pub fn dropped_drive(block: &str, drive: &Fields, pairs: &[Pair]) -> Vec<String> {
    if !matches!(block, "alien_scout_type" | "human_tank_type" | "human_plane_type") {
        return Vec::new();
    }
    let hover = hover_speeds(drive).is_some();
    drive
        .keys()
        .filter(|k| !pairs.iter().any(|(_, h3, _)| *h3 == k.as_str()))
        .filter(|k| !(hover && matches!(k.as_str(), "drag_coeficient" | "constant_deceleration" | "specific_type")))
        .cloned()
        .collect()
}

/// Type 3's speed limits from the Hornet's thrust and drag: forward and
/// reverse at the forward thrust's terminal speed, left and right slide
/// at the left thrust's. (forward, reverse, left, right).
pub fn vtol_speeds(drive: &Fields) -> Result<[f32; 4]> {
    let f = |name: &str| match drive.get(name) {
        Some(H3Val::Num(Num::Float(x))) => Ok(*x),
        _ => Err(invalid(format!("Halo 3 has no field {name} (for the Hornet's speeds)"))),
    };
    let (drag, constant) = (f("drag_coeficient")?, f("constant_deceleration")?);
    let terminal = |accel: f32| {
        terminal_speed(accel, drag, constant)
            .ok_or_else(|| invalid(format!("thrust {accel} never meets drag {drag}, {constant}")))
    };
    let forward = terminal(f("maximum_forward_acceleration")?)?;
    let left = terminal(f("maximum_left_acceleration")?)?;
    Ok([forward, forward, left, left])
}

/// An engine gear (Halo 2 `vehi +0x268`, Halo 3 the jeep's and tank's
/// `gears`, `0x44` each): the same seventeen floats in the same order.
pub const GEAR_FIELDS: &[Pair] = &[
    ("drive_at_rest", "minimum_torque", Same),
    ("drive_at_peak", "maximum_torque", Same),
    ("drive_peak_fraction", "peak_torque_scale", Same),
    ("drive_exponent", "past_peak_torque_exponent", Same),
    ("drive_at_limit", "torque_at_maximum_angular_velocity", Same),
    ("drive_at_double_limit", "torque_at_2x_maximum_angular_velocity", Same),
    ("coast_at_rest", "cruising_torque_minimum_torque", Same),
    ("coast_at_peak", "cruising_torque_maximum_torque", Same),
    ("coast_peak_fraction", "cruising_torque_peak_torque_scale", Same),
    ("coast_exponent", "cruising_torque_past_peak_torque_exponent", Same),
    ("coast_at_limit", "cruising_torque_torque_at_maximum_angular_velocity", Same),
    ("coast_at_double_limit", "cruising_torque_torque_at_2x_maximum_angular_velocity", Same),
    ("upshift_seconds", "minimum_time_to_up_shift", Same),
    ("upshift_fraction", "engine_up_shift_scale", Same),
    ("speed_ratio", "gear_ratio", Same),
    ("downshift_seconds", "minimum_time_to_down_shift", Same),
    ("downshift_fraction", "engine_down_shift_scale", Same),
];

/// The vehicle fields of the root both games name alike, in the same unit
/// (floats, seconds, radians a second), that Halo 3's `vehi` holds and the
/// template would otherwise keep: how fast a flipped vehicle may spin, the
/// crouch, the seat accelerations and the wheel blur. Written when Halo 3's
/// definition has them (`copy_present`).
pub const VEHICLE_FIELDS: &[Pair] = &[
    ("minimum_flipping_angular_velocity", "minimum_flipping_angular_velocity", Same),
    ("maximum_flipping_angular_velocity", "maximum_flipping_angular_velocity", Same),
    ("crouch_transition_time", "crouch_transition_time", Same),
    ("seat_entrance_acceleration_scale", "seat_entrance_acceleration_scale", Same),
    ("seat_exit_acceleration_scale", "seat_exit_acceleration_scale", Same),
    ("blur_speed", "blur_speed", Same),
];

/// The ground and anti-gravity laws (`vehi` root). V: the retail and
/// Halo 3 warthogs agree on both slopes (0.766, 0.6428), the ghosts on the
/// bank lift (0.7).
pub const GROUND_FIELDS: &[Pair] = &[
    ("ground_friction", "ground_friction", Same),
    ("ground_depth", "ground_depth", Same),
    ("ground_damp_factor", "ground_damp_factor", Same),
    ("ground_moving_friction", "ground_moving_friction", Same),
    ("ground_maximum_slope_0", "ground_maximum_slope_0", Same),
    ("ground_maximum_slope_1", "ground_maximum_slope_1", Same),
    ("anti_gravity_bank_lift", "anti_gravity_bank_lift", Same),
    ("steering_bank_reaction_scale", "steering_bank_reaction_scale", Same),
    ("gravity_scale", "gravity_scale", Same),
    ("vehicle_physics_radius", "radius", Same),
];

/// A friction point (`0x4c` in both). V: the retail and Halo 3 warthogs'
/// four agree on markers, flags (`0x26`, `0x32`), radii, contact type,
/// material and hand-brake values (0.0075, 1, 3). The material index and
/// region index are found by name ([`vehicle_tag`]).
pub const FRICTION_FIELDS: &[Pair] = &[
    ("marker_name", "marker_name", Same),
    ("flags", "flags", Same),
    ("fraction_of_total_mass", "fraction_of_total_mass", Same),
    ("radius", "radius", Same),
    ("damaged_contact_radius", "damaged_radius", Same),
    ("contact_friction_type", "friction_type", Same),
    ("slip_velocity_difference", "moving_friction_velocity_differential", Same),
    ("braking_slide_friction", "e_brake_moving_friction", Same),
    ("handbrake_friction", "e_brake_friction", Same),
    ("braking_slip_velocity", "e_brake_moving_friction_velocity_differential", Same),
    ("collision_global_material_name", "collision_global_material_name", Same),
    ("destroyed_model_state", "model_state_destroyed", Same),
    ("region_name", "region_name", Same),
];

/// A hover point (`0x4c` in both). V: the retail ghost's three hold flags
/// 1 and Halo 3's plugin names bit 0 `gets_damage_from_region`; the damage
/// region index is found by name.
pub const HOVER_FIELDS: &[Pair] = &[
    ("marker_name", "marker_name", Same),
    ("hover_point_flags", "flags", Same),
    ("antigrav_strength", "antigrav_strength", Same),
    ("antigrav_offset", "antigrav_offset", Same),
    ("antigrav_height", "antigrav_height", Same),
    ("antigrav_damp_factor", "antigrav_damp_factor", Same),
    ("antigrav_normal_k1", "antigrav_normal_k1", Same),
    ("antigrav_normal_k0", "antigrav_normal_k0", Same),
    ("radius", "radius", Same),
    ("damage_source_region_name", "damage_source_region_name", Same),
    ("intact_lift_error", "default_state_error", Same),
    ("light_damage_lift_error", "minor_damage_error", Same),
    ("moderate_damage_lift_error", "medium_damage_error", Same),
    ("heavy_damage_lift_error", "major_damage_error", Same),
    ("destroyed_lift_error", "destroyed_state_error", Same),
];

// ---- Halo 3 values ------------------------------------------------------------

/// A Halo 3 field's value: a number, or a string id's text.
#[derive(Clone, Debug, PartialEq)]
pub enum H3Val {
    Num(Num),
    Text(String),
}

/// A Halo 3 struct's plain fields by name (blocks and references left out).
pub type Fields = BTreeMap<String, H3Val>;

/// The plain fields of `s`, string ids as text (`strings` gives an id's
/// text; one it does not know is left out, and a copy of it fails).
pub fn fields_of(s: &Struct, strings: &dyn Fn(u32) -> Option<String>) -> Fields {
    let mut out = Fields::new();
    for (f, v) in s.def.fields.iter().zip(&s.values) {
        let x = match v {
            Value::Int(i) => H3Val::Num(Num::Int(*i)),
            Value::Float(x) => H3Val::Num(Num::Float(*x)),
            Value::Floats(xs) => H3Val::Num(Num::Floats(xs.clone())),
            Value::Ints(xs) => H3Val::Num(Num::Ints(xs.iter().map(|x| i64::from(*x)).collect())),
            Value::Enum(x) | Value::Flags(x) => H3Val::Num(Num::Int(i64::from(*x))),
            Value::StringId(0) => H3Val::Text(String::new()),
            Value::StringId(id) => match strings(*id) {
                Some(t) => H3Val::Text(t),
                None => continue,
            },
            _ => continue,
        };
        out.insert(f.name.clone(), x);
    }
    out
}

fn text<'a>(f: &'a Fields, name: &str) -> &'a str {
    match f.get(name) {
        Some(H3Val::Text(t)) => t,
        _ => "",
    }
}

/// A Halo 2 record's text field, empty when it holds none.
fn text_of(r: &Record, path: &str) -> String {
    match r.get(path) {
        Some(Val::String(Str::Text(t))) => t.clone(),
        _ => String::new(),
    }
}

fn int_of(f: &Fields, name: &str) -> i64 {
    match f.get(name) {
        Some(H3Val::Num(Num::Int(i))) => *i,
        _ => 0,
    }
}

/// `v` in degrees when `unit` says so.
pub fn in_unit(v: &Num, unit: Unit) -> Num {
    let deg = |x: f32| x.to_degrees();
    match (unit, v) {
        (Degrees, Num::Float(x)) => Num::Float(deg(*x)),
        (Degrees, Num::Floats(xs)) => Num::Floats(xs.iter().map(|x| deg(*x)).collect()),
        _ => v.clone(),
    }
}

// ---- writing ------------------------------------------------------------------

fn def(group: &[u8; 4]) -> &'static defs::StructDef {
    Defs::builtin().group(FourCC(*group)).expect("a Halo 2 definition")
}

fn set(r: &mut Record, path: &str, v: Val) -> Result<()> {
    r.set(path, v).map_err(|e| invalid(format!("vehi {path}: {e}")))
}

/// Writes each pair of `pairs` from `src` to `r` (Halo 2 paths under
/// `base`). A Halo 3 field `src` lacks is an error naming it.
pub fn copy_pairs(r: &mut Record, base: &str, src: &Fields, pairs: &[Pair]) -> Result<()> {
    for (h2, h3, unit) in pairs {
        let path = format!("{base}{h2}");
        match src.get(*h3) {
            Some(H3Val::Text(t)) => set(r, &path, Val::text(t))?,
            Some(H3Val::Num(n)) => {
                arsenal::put(r, &path, in_unit(n, *unit)).map_err(|e| invalid(format!("vehi {path}: {e}")))?
            }
            None => return Err(invalid(format!("Halo 3 has no field {h3} (for {path})"))),
        }
    }
    Ok(())
}

/// [`copy_pairs`] for the pairs `src` has; one it lacks keeps the template's.
pub fn copy_present(r: &mut Record, base: &str, src: &Fields, pairs: &[Pair]) -> Result<()> {
    let have: Vec<Pair> = pairs.iter().filter(|(_, h3, _)| src.contains_key(*h3)).copied().collect();
    copy_pairs(r, base, src, &have)
}

/// What a type block's numbers need to drive at all: Halo 2's engine types
/// (tank, jeep) go nowhere on a zero engine or wheel, and its flying and
/// hover types stand still on a zero speed. `(Halo 3 block, floats that
/// must be above zero)`.
pub const DRIVE_MUST_BE_POSITIVE: &[(&str, &[&str])] = &[
    ("human_jeep_type", &["engine_moment", "engine_maximum_angular_velocity", "wheel_circumferance"]),
    ("human_tank_type", &["engine_moment", "engine_maximum_angular_velocity", "wheel_circumferance"]),
    ("chopper_type", &["engine_moment", "engine_maximum_angular_velocity", "wheel_circumferance"]),
    ("alien_scout_type", &["maximum_forward_speed", "speed_acceleration"]),
    ("alien_fighter_type", &["maximum_forward_speed", "speed_acceleration"]),
    ("human_plane_type", &["maximum_forward_speed", "speed_acceleration"]),
];

/// The names of `block`'s drive numbers that are not above zero
/// ([`DRIVE_MUST_BE_POSITIVE`]); a field Halo 3 lacks counts.
pub fn drive_problems(block: &str, drive: &Fields) -> Vec<&'static str> {
    let Some((_, names)) = DRIVE_MUST_BE_POSITIVE.iter().find(|(b, _)| *b == block) else { return Vec::new() };
    names
        .iter()
        .copied()
        .filter(|n| !matches!(drive.get(*n), Some(H3Val::Num(Num::Float(x))) if x.is_finite() && *x > 0.0))
        .collect()
}

/// The index of `name` in `names`, -1 none or empty.
pub fn index_of(names: &[String], name: &str) -> i64 {
    if name.is_empty() {
        return -1;
    }
    names.iter().position(|n| n == name).map_or(-1, |i| i as i64)
}

/// The kind of a seat by its flags: driver (bit 2), gunner (bit 3), else
/// passenger.
fn seat_kind(flags: i64) -> u8 {
    if flags & 1 << 2 != 0 {
        0
    } else if flags & 1 << 3 != 0 {
        1
    } else {
        2
    }
}

/// The template seat a Halo 3 seat is written over: the one of the same
/// label, else the first of the same kind (driver, gunner, other), else
/// the first. Its camera tracks and HUD stay.
pub fn template_seat<'a>(seats: &'a [Record], label: &str, flags: i64) -> Option<&'a Record> {
    let label_of = |s: &Record| match s.get("label") {
        Some(Val::String(Str::Text(t))) => t.clone(),
        _ => String::new(),
    };
    let flags_of = |s: &Record| match s.get("flags") {
        Some(Val::Flags(f)) => i64::from(*f),
        _ => 0,
    };
    seats
        .iter()
        .find(|s| label_of(s) == label)
        .or_else(|| seats.iter().find(|s| seat_kind(flags_of(s)) == seat_kind(flags)))
        .or_else(|| seats.first())
}

/// What a vehicle's `vehi` takes from Halo 3 beside its model chain,
/// seats and drive: the tags it names (converted, so each is a key of a
/// Halo 2 tag), and the one block Halo 3 holds that Halo 2's `vehi` has
/// too (docs/games/h3/vehicles.md, "How it works"). A list empty
/// here is a piece Halo 3 names none of or none converts; the template's
/// stays, named.
#[derive(Clone, Debug, Default)]
pub struct Pieces {
    /// The unit's camera tracks (`trak`), and each seat's by Halo 3's seat index.
    pub camera_tracks: Vec<TagKey>,
    pub seat_camera_tracks: Vec<Vec<TagKey>>,
    /// The unit's HUDs (`nhdt` of the `chdt`), and each seat's.
    pub huds: Vec<TagKey>,
    pub seat_huds: Vec<Vec<TagKey>>,
    /// The converted `jpt!` each melee slot names: (Halo 2 `unit` path, key).
    pub melee: Vec<(&'static str, TagKey)>,
    /// The melee slots Halo 3 leaves empty (Halo 2's template would
    /// otherwise melee for its own damage).
    pub melee_empty: Vec<&'static str>,
    /// `suspension_sound` (a stored `snd!`) and `special_effect` (a
    /// converted `effe`); `None` is a slot Halo 3 names none for.
    pub suspension_sound: Option<TagKey>,
    pub special_effect: Option<TagKey>,
    /// The first element of Halo 3's `phantom_shapes` (the hover
    /// vehicles' ray box and sphere sets), when it has one.
    pub phantom: Option<Fields>,
}

/// Halo 3 `vehicle_flags` bits and the Halo 2 bit each is. Halo 2's low
/// half is Halo 1's (the flags of five of eight retail pairs agree,
/// docs/games/h1/objects/notes/2026-12-05-rebuild-vehicles-reference.md),
/// and Halo 2's AI reads bit 8 (the rider aims from the vehicle), 11 (the
/// rider drives it), 12 and 13 (how: flying, sidestepping)
/// (`sim_ai::tags::AiTags::vehicle_definition`); those four are Halo 3's
/// `ai_weapon_cannot_rotate`, `ai_driver_enable`, `ai_driver_flying` and
/// `ai_driver_can_sidestep`. (Halo 3 bit, Halo 2 bit.)
pub const FLAG_BITS: &[(u32, u32)] = &[(3, 8), (5, 11), (6, 12), (7, 13)];

/// Halo 3's `vehicle_flags` bit names (`defs/vehi.txt`).
const H3_FLAG_NAMES: &[&str] = &[
    "no_friction_with_driver",
    "can_trigger_automatic_opening_doors",
    "autoaim_when_teamless",
    "ai_weapon_cannot_rotate",
    "ai_does_not_require_driver",
    "ai_driver_enable",
    "ai_driver_flying",
    "ai_driver_can_sidestep",
    "ai_driver_hovering",
    "noncombat_vehicle",
    "causes_collision_damage",
    "huge_vehicle_physics_group",
    "enable_wheelie_popping_hack",
    "ai_auto_turret",
];

/// Halo 2's `vehicle_flags` for a template word and Halo 3's: the
/// [`FLAG_BITS`] are Halo 3's, every other bit the template's; and the
/// names of Halo 3's set bits with no Halo 2 bit to take them.
pub fn vehicle_flags(template: u32, h3: u32) -> (u32, Vec<&'static str>) {
    let mask = FLAG_BITS.iter().fold(0, |m, (_, to)| m | 1 << to);
    let mut word = template & !mask;
    for (from, to) in FLAG_BITS {
        if h3 & 1 << from != 0 {
            word |= 1 << to;
        }
    }
    let carried = FLAG_BITS.iter().fold(0, |m, (from, _)| m | 1 << from);
    let lost = (0..H3_FLAG_NAMES.len() as u32)
        .filter(|b| h3 & !carried & 1 << b != 0)
        .map(|b| H3_FLAG_NAMES[b as usize])
        .collect();
    (word, lost)
}

/// Halo 2's speed words of a vehicle type.
const SPEED_WORDS: &[&str] = &[
    "maximum_forward_speed",
    "maximum_reverse_speed",
    "speed_acceleration",
    "speed_deceleration",
    "maximum_left_slide",
    "maximum_right_slide",
    "slide_acceleration",
    "slide_deceleration",
];

/// The phantom's box and sphere fields, Halo 3's name then Halo 2's: the
/// box `0x205510` copies to build the phantom, the set count and all four
/// sphere sets. Physics creation builds the wheel phantom from the sets
/// and the friction loop reads point `i`'s contact from sphere `i`
/// (`sim_objects::vehicle_body`), so a vehicle of more than eight friction
/// points needs the second set. Halo 2's set headers and shape indices are
/// the loader's (`0x205550` fills them from `multisphere_count`).
fn phantom_pairs() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = ["x0", "x1", "y0", "y1", "z0", "z1", "multisphere_count", "number_of_spheres"]
        .iter()
        .map(|n| ((*n).to_owned(), (*n).to_owned()))
        .collect();
    for k in 0..8 {
        v.push((format!("sphere_{k}"), format!("sphere_{k}")));
        v.push((format!("w_sphere_{k}"), format!("w_sphere_{k}")));
    }
    for n in 1..4 {
        v.push((format!("sphere_representation_{n}_number_of_spheres"), format!("multisphere_{n}.number_of_spheres")));
        for k in 0..8 {
            v.push((format!("four_vectors_{n}_sphere_{k}"), format!("multisphere_{n}.sphere_{k}")));
            v.push((format!("four_vectors_{n}_w_sphere_{k}"), format!("multisphere_{n}.sphere_radius_{k}")));
        }
    }
    v
}

/// Writes Halo 3's phantom element `ph` over element 0 of the record's
/// `phantom_shapes` (made when the template has none): flags bits 0 and 1
/// (the box is valid; bit 1 forces the phantom, `0x1d5837`), the box and
/// the sphere sets.
pub fn write_phantom(r: &mut Record, d: &defs::StructDef, ph: &Fields) -> Result<()> {
    let pd = d.child("phantom_shapes").expect("vehi phantom shapes");
    let mut block = match r.at("phantom_shapes") {
        Some(Val::Block(b)) => b.clone(),
        _ => Vec::new(),
    };
    if block.is_empty() {
        block.push(defs::default_record(pd));
    }
    let flags = int_of(ph, "flags") & 0x3;
    arsenal::put(&mut block[0], "flags", Num::Int(flags)).map_err(|e| invalid(format!("vehi phantom_shapes: {e}")))?;
    for (h3, h2) in phantom_pairs() {
        if let Some(H3Val::Num(n)) = ph.get(&h3) {
            arsenal::put(&mut block[0], &h2, n.clone()).map_err(|e| invalid(format!("vehi phantom_shapes {h2}: {e}")))?;
        }
    }
    set(r, "phantom_shapes", Val::Block(block))
}

/// A block of one tag reference (`field`, of `group`) per key.
fn ref_block(bd: &defs::StructDef, field: &str, group: &[u8; 4], keys: &[TagKey]) -> Result<Val> {
    let mut out = Vec::with_capacity(keys.len());
    for k in keys {
        let mut e = defs::default_record(bd);
        set(&mut e, field, Val::Ref { group: FourCC(*group).as_u32(), target: Target::Key(k.clone()) })?;
        out.push(e);
    }
    Ok(Val::Block(out))
}

/// Replaces the block `path` of `r` with `keys` when Halo 3 has some; with
/// none (Halo 3 names none, or none converts) the template's stays, named
/// when it has any.
#[allow(clippy::too_many_arguments)]
fn carry_refs(
    r: &mut Record,
    path: &str,
    bd: &defs::StructDef,
    field: &str,
    group: &[u8; 4],
    keys: Option<&Vec<TagKey>>,
    what: &str,
    why: &str,
    losses: &mut Vec<String>,
) -> Result<()> {
    match keys {
        Some(k) if !k.is_empty() => set(r, path, ref_block(bd, field, group, k)?),
        _ => {
            if matches!(r.at(path), Some(Val::Block(b)) if !b.is_empty()) {
                losses.push(format!("{what}: Halo 3 names none that converts, so the Halo 2 template's stay ({why})"));
            }
            Ok(())
        }
    }
}

/// A Halo 2 `trak` from a Halo 3 camera track's `flags` and control
/// points (position, orientation quaternion `i, j, k, w`): the layouts are
/// the same.
pub fn track_root(flags: i64, points: &[([f32; 3], [f32; 4])]) -> Result<Block> {
    let d = def(b"trak");
    let mut r = defs::default_record(d);
    arsenal::put(&mut r, "flags", Num::Int(flags)).map_err(|e| invalid(format!("trak: {e}")))?;
    let pd = d.child("control_points").expect("trak control points");
    let mut out = Vec::with_capacity(points.len());
    for (position, orientation) in points {
        let mut p = defs::default_record(pd);
        set(&mut p, "position", Val::floats(position))?;
        set(&mut p, "orientation", Val::floats(orientation))?;
        out.push(p);
    }
    set(&mut r, "control_points", Val::Block(out))?;
    defs::to_built(d, &r, &mut |_| None).map_err(|e| invalid(format!("trak: {e}")))
}

/// What a vehicle's `vehi` takes from Halo 3: its chain's keys and the
/// Halo 3 tag's values.
#[derive(Clone, Debug)]
pub struct VehicleSource {
    pub key: TagKey,
    pub hlmt: TagKey,
    pub mode: TagKey,
    pub bounding_radius: f32,
    pub bounding_offset: [f32; 3],
    pub default_variant: String,
    /// The Halo 3 type block filled and its Halo 2 vehicle type.
    pub type_block: String,
    pub vehicle_type: u32,
    /// The type block's element and its gears.
    pub drive: Fields,
    pub gears: Vec<Fields>,
    /// The root's plain fields (unit, ground laws).
    pub root: Fields,
    pub seats: Vec<Fields>,
    pub powered: Vec<Fields>,
    pub friction: Vec<Fields>,
    pub hover: Vec<Fields>,
    /// Per Halo 3 unit weapon, the converted `weap`, or `None` to keep the
    /// template's weapon of that index.
    pub weapons: Vec<Option<TagKey>>,
    /// The `hlmt`'s regions (the render model's) and the model's markers.
    pub regions: Vec<String>,
    pub markers: Vec<String>,
    /// The mode labels of the vehicle's converted graph; empty when it has
    /// none (every seat label is then kept).
    pub graph_modes: Vec<String>,
    /// The converted looping sounds (`lsnd`) the Halo 3 vehicle attaches
    /// (its engine loop), in attachment order: each replaces the sound of
    /// the template's looping-sound attachment of the same index, which
    /// keeps its marker and its speed-driven pitch and gain functions.
    pub engine_sounds: Vec<TagKey>,
    /// The converted material effects (`foot`: impact, scrape and tire
    /// sounds and effects by surface) in place of the template's; `None`
    /// keeps the template's.
    pub foot: Option<TagKey>,
    /// The vehicle's own object functions and the ones its graph's object
    /// overlays name ([`crate::vehicle_functions`]).
    pub functions: Vec<FunctionSource>,
    pub overlay_functions: Vec<String>,
    /// What the vehicle floats on, when Halo 3's tags give it
    /// ([`water_of`]); `None` writes no buoyancy.
    pub water: Option<Water>,
    /// The tags it names beside the chain ([`Pieces`]).
    pub pieces: Pieces,
}

/// Whether the attachment `a` is a looping sound.
fn is_looping(a: &Record) -> bool {
    matches!(a.get("type"), Some(Val::Ref { group, .. }) if *group == FourCC(*b"lsnd").as_u32())
}

/// The `vehi` of `src`: Halo 2's `template` with what [`VehicleSource`]
/// holds (the module's table). `halo2` are Halo 2's global material
/// names. Returns the tag and what it leaves out.
pub fn vehicle_tag(template: &LooseTag, src: &VehicleSource, halo2: &[String]) -> Result<(LooseTag, Vec<String>)> {
    let d = def(b"vehi");
    let mut r = defs::decode(d, template).map_err(|e| invalid(format!("{}: {e}", template.key)))?;
    let mut losses = Vec::new();
    match r.at("vehicle_type") {
        Some(Val::Enum(t)) if *t == src.vehicle_type => {}
        other => {
            return Err(invalid(format!(
                "{}: vehicle type {other:?}, where Halo 3's {} is Halo 2's {}",
                template.key, src.type_block, src.vehicle_type
            )));
        }
    }

    // The object.
    set(&mut r, "unit.obje.model", Val::Ref { group: FourCC(*b"hlmt").as_u32(), target: Target::Key(src.hlmt.clone()) })?;
    set(&mut r, "unit.obje.bounding_radius", Val::Float(src.bounding_radius))?;
    set(&mut r, "unit.obje.bounding_offset", Val::floats(&src.bounding_offset))?;
    set(&mut r, "unit.obje.default_variant", Val::text(&src.default_variant))?;
    let pd = d.child("unit.obje.predicted_resources").expect("vehi predicted resources");
    let mut p = defs::default_record(pd);
    set(&mut p, "type", Val::Enum(2))?;
    set(&mut p, "resource_index", Val::Int(-1))?;
    set(&mut p, "tag", Val::Datum(Target::Key(src.mode.clone())))?;
    set(&mut r, "unit.obje.predicted_resources", Val::Block(vec![p]))?;
    if let Some(foot) = &src.foot {
        set(&mut r, "unit.obje.material_effects", Val::Ref { group: FourCC(*b"foot").as_u32(), target: Target::Key(foot.clone()) })?;
    }
    if let Some(Val::Block(mut att)) = r.at("unit.obje.attachments").cloned() {
        // The engine loop: Halo 3's looping sound over the template's, the
        // template's marker and functions (pitch and gain by speed) kept.
        let mut engine = src.engine_sounds.iter();
        for a in att.iter_mut().filter(|a| is_looping(a)) {
            match engine.next() {
                Some(k) => set(a, "type", Val::Ref { group: FourCC(*b"lsnd").as_u32(), target: Target::Key(k.clone()) })?,
                None if !src.engine_sounds.is_empty() => {
                    losses.push("a template looping sound is kept: the Halo 3 vehicle attaches fewer".into());
                }
                None => {}
            }
        }
        // A Halo 3 vehicle that attaches more loops than the template: each extra rides a copy of
        // the template's last looping attachment (its marker and its speed-driven pitch and gain),
        // as Halo 2's engine loops play. With no template loop, a default attachment on the
        // object's origin.
        let extra: Vec<&TagKey> = engine.collect();
        if !extra.is_empty() {
            let base = match att.iter().rev().find(|a| is_looping(a)) {
                Some(a) => a.clone(),
                None => {
                    let ad = d.child("unit.obje.attachments").expect("vehi attachments");
                    defs::default_record(ad)
                }
            };
            for k in extra {
                let mut a = base.clone();
                set(&mut a, "type", Val::Ref { group: FourCC(*b"lsnd").as_u32(), target: Target::Key(k.clone()) })?;
                att.push(a);
            }
        }
        let (kept, dropped): (Vec<Record>, Vec<Record>) = att.into_iter().partition(|a| {
            is_looping(a)
                || match a.get("marker") {
                    Some(Val::String(Str::Text(m))) => src.markers.iter().any(|x| x == m),
                    _ => true,
                }
        });
        if !dropped.is_empty() {
            losses.push(format!(
                "{} of the template's attachments are dropped: the Halo 3 model has none of their markers",
                dropped.len()
            ));
        }
        set(&mut r, "unit.obje.attachments", Val::Block(kept))?;
    }
    if let Some(Val::Block(w)) = r.at("unit.obje.widgets")
        && !w.is_empty()
    {
        losses.push(format!("the template's {} widgets are dropped (Halo 2's, on its model)", w.len()));
        set(&mut r, "unit.obje.widgets", Val::Block(Vec::new()))?;
    }

    // The moving parts: the object functions the graph's overlays name.
    let fd = d.child("unit.obje.functions").expect("vehi functions");
    vehicle_functions::records(&mut r, fd, "unit.obje.functions", &src.functions, &src.overlay_functions, &mut losses)?;

    // The unit.
    copy_pairs(&mut r, "unit.", &src.root, UNIT_FIELDS)?;
    let wd = d.child("unit.weapons").expect("unit weapons");
    let template_weapons = match r.at("unit.weapons") {
        Some(Val::Block(b)) => b.clone(),
        _ => Vec::new(),
    };
    let mut weapons = Vec::new();
    for (i, w) in src.weapons.iter().enumerate() {
        match w {
            Some(k) => {
                let mut e = defs::default_record(wd);
                set(&mut e, "weapon", Val::Ref { group: FourCC(*b"weap").as_u32(), target: Target::Key(k.clone()) })?;
                weapons.push(e);
            }
            None => match template_weapons.get(i) {
                Some(e) => {
                    losses.push(format!("unit weapon {i}: the template's weapon is kept"));
                    weapons.push(e.clone());
                }
                None => losses.push(format!("unit weapon {i}: not converted and the template has none")),
            },
        }
    }
    set(&mut r, "unit.weapons", Val::Block(weapons))?;
    let pwd = d.child("unit.powered_seats").expect("unit powered seats");
    let mut powered = Vec::new();
    for f in &src.powered {
        let mut e = defs::default_record(pwd);
        copy_pairs(&mut e, "", f, POWERED_FIELDS)?;
        powered.push(e);
    }
    set(&mut r, "unit.powered_seats", Val::Block(powered))?;

    // The seats.
    let sd = d.child("seats").expect("vehi seats");
    let template_seats = match r.at("seats") {
        Some(Val::Block(b)) => b.clone(),
        _ => Vec::new(),
    };
    let mut seats = Vec::new();
    for (i, f) in src.seats.iter().enumerate() {
        let label = text(f, "seat_animation");
        let flags = int_of(f, "flags");
        let mut e = template_seat(&template_seats, label, flags).cloned().unwrap_or_else(|| defs::default_record(sd));
        let (tmpl_label, tmpl_seat_marker, tmpl_entry) = (
            text_of(&e, "label"),
            text_of(&e, "seat_marker_name"),
            text_of(&e, "entry_marker_name"),
        );
        copy_pairs(&mut e, "", f, SEAT_FIELDS)?;
        let (flags2, lost) = seat_flags(flags as u32, int_of(f, "boarding_seat_index"));
        set(&mut e, "flags", Val::Flags(flags2))?;
        // `prevents weapon stowing` is kept in full: a passenger seat gets
        // Halo 2's `allows weapons`, and a driver's or gunner's weapon is the
        // vehicle's own, which no seat stows.
        let (stowing, lost): (Vec<&str>, Vec<&str>) = lost.into_iter().partition(|n| *n == "prevents weapon stowing");
        for name in &lost {
            if let Some(why) = seat_flag_unrun(name) {
                losses.push(format!("seat {i} ({label}): flag {name} is carried in the seat's flags word and not run: {why}"));
            }
        }
        if !stowing.is_empty() {
            let how = if flags as u32 & (SEAT_DRIVER | SEAT_GUNNER) == 0 {
                "a passenger seat gets Halo 2's allows weapons flag, which keeps the rider's weapon in hand"
            } else {
                "the weapon of a driver's or gunner's seat is the vehicle's own, which no seat stows"
            };
            losses.push(format!("seat {i} ({label}): prevents weapon stowing (by design: Halo 3's behaviour is kept in full: {how})"));
        }
        if flags as u32 & SEAT_BOARDING == 0 && flags2 & SEAT_BOARDING != 0 {
            losses.push(format!("seat {i} ({label}): names a boarding target, so the boarding flag is set"));
        }
        for (path, name, tmpl) in
            [("seat_marker_name", "seat_marker_name", &tmpl_seat_marker), ("entry_marker_name", "entry_marker_s_name", &tmpl_entry)]
        {
            let (m, changed) = seat_marker(text(f, name), tmpl, &src.markers);
            if changed {
                losses.push(format!("seat {i} ({label}): the model has no marker {:?}; {path} is {m:?}", text(f, name)));
                set(&mut e, path, Val::text(&m))?;
            }
        }
        let kept = seat_label(label, &tmpl_label, &src.graph_modes);
        if kept != label {
            losses.push(format!("seat {i}: label {label:?} has no mode in the vehicle's graph; Halo 2's {kept:?} animates the rider (by design: Halo 2 finds the rider's animation by the seat label in its own graph)"));
            set(&mut e, "label", Val::text(&kept))?;
        }
        set(&mut e, "built_in_gunner", Val::Ref { group: u32::MAX, target: Target::Null })?;
        set(&mut e, "invisible_seat_region_index", Val::Int(index_of(&src.regions, text(f, "invisible_seat_region"))))?;
        carry_refs(
            &mut e,
            "camera_tracks",
            sd.child("camera_tracks").expect("seat camera tracks"),
            "track",
            b"trak",
            src.pieces.seat_camera_tracks.get(i),
            &format!("seat {i} ({label}) camera tracks"),
            "Halo 2's seat camera has no track of its own to fall back to",
            &mut losses,
        )?;
        carry_refs(
            &mut e,
            "unit_hud_interface",
            sd.child("unit_hud_interface").expect("seat HUD"),
            "hud_interface",
            b"nhdt",
            src.pieces.seat_huds.get(i),
            &format!("seat {i} ({label}) HUD"),
            "Halo 3's HUD for the seat is not one the HUD step draws, or the seat names none",
            &mut losses,
        )?;
        seats.push(e);
    }
    set(&mut r, "seats", Val::Block(seats))?;

    // The unit's camera tracks and HUDs, melee damage, sounds, phantom and flags.
    carry_refs(
        &mut r,
        "unit.camera_tracks",
        d.child("unit.camera_tracks").expect("unit camera tracks"),
        "track",
        b"trak",
        Some(&src.pieces.camera_tracks),
        "unit camera tracks",
        "Halo 2's third-person camera reads a track",
        &mut losses,
    )?;
    carry_refs(
        &mut r,
        "unit.hud_interfaces",
        d.child("unit.hud_interfaces").expect("unit HUDs"),
        "hud_interface",
        b"nhdt",
        Some(&src.pieces.huds),
        "unit HUD",
        "Halo 3's HUD for the unit is not one the HUD step draws, or the unit names none",
        &mut losses,
    )?;
    for (path, key) in &src.pieces.melee {
        set(&mut r, path, Val::Ref { group: FourCC(*b"jpt!").as_u32(), target: Target::Key(key.clone()) })?;
    }
    for path in &src.pieces.melee_empty {
        set(&mut r, path, Val::Ref { group: u32::MAX, target: Target::Null })?;
    }
    for (path, group, key) in [
        ("suspension_sound", b"snd!", &src.pieces.suspension_sound),
        ("special_effect", b"effe", &src.pieces.special_effect),
    ] {
        let v = match key {
            Some(k) => Val::Ref { group: FourCC(*group).as_u32(), target: Target::Key(k.clone()) },
            None => Val::Ref { group: u32::MAX, target: Target::Null },
        };
        set(&mut r, path, v)?;
    }
    match &src.pieces.phantom {
        Some(ph) => write_phantom(&mut r, d, ph)?,
        None => {
            if matches!(r.at("phantom_shapes"), Some(Val::Block(b)) if b.first().is_some_and(|e| matches!(e.get("flags"), Some(Val::Flags(f)) if f & 1 != 0))) {
                losses.push("phantom_shapes: Halo 3 names none, so the template's box stays (Halo 2's hover lift casts its ray against it)".into());
            }
        }
    }
    let template_flags = match r.at("vehicle_flags") {
        Some(Val::Int(x)) => *x as u32,
        Some(Val::Word(x) | Val::Flags(x)) => *x,
        _ => 0,
    };
    let (flags, uncarried) = vehicle_flags(template_flags, int_of(&src.root, "vehicle_flags") as u32);
    arsenal::put(&mut r, "vehicle_flags", Num::Int(i64::from(flags))).map_err(|e| invalid(format!("vehi vehicle_flags: {e}")))?;
    if !uncarried.is_empty() {
        losses.push(format!(
            "vehicle_flags: {} have no Halo 2 bit proven to mean the same, so they are not carried; the template's other bits (the physics wakes and Halo 2's own) stay",
            uncarried.join(", ")
        ));
    }

    // The drive.
    let pairs = DRIVE_FIELDS
        .iter()
        .find(|(b, _)| *b == src.type_block)
        .ok_or_else(|| invalid(format!("no drive fields for {}", src.type_block)))?
        .1;
    // A number Halo 3 holds at zero (or lacks) where Halo 2 divides by it or
    // stands still on it keeps the template's: named, not copied.
    let mut drive = src.drive.clone();
    // A hovercraft (the Prowler) has no speed fields: Halo 3's scout
    // update thrusts it against drag, so its speeds are where the two
    // meet, with no slide.
    if let Some([forward, reverse]) = hover_speeds(&src.drive) {
        for (n, v) in [
            ("maximum_forward_speed", forward),
            ("maximum_reverse_speed", reverse),
            ("maximum_left_slide", 0.0),
            ("maximum_right_slide", 0.0),
        ] {
            drive.insert(n.into(), H3Val::Num(Num::Float(v)));
        }
        losses.push(format!(
            "speeds derived from Halo 3's thrust and drag: forward {forward:.2}, reverse {reverse:.2}, no slide; the Ghost template's are not kept"
        ));
    }
    let lost = dropped_drive(&src.type_block, &src.drive, pairs);
    if !lost.is_empty() {
        losses.push(format!("{} numbers with no Halo 2 field, not carried: {}", src.type_block, lost.join(", ")));
    }
    // Checked on the drive as written: a hovercraft's derived speeds count.
    for n in drive_problems(&src.type_block, &drive.clone()) {
        drive.remove(n);
        losses.push(format!("{} {n} is not above zero: the template's value is kept", src.type_block));
    }
    copy_present(&mut r, "", &drive, pairs)?;
    if matches!(src.vehicle_type, 0 | 1) {
        if src.gears.is_empty() {
            losses.push("Halo 3's type block has no gears: the template's are kept".into());
        } else {
            let gd = d.child("gears").expect("vehi gears");
            let mut gears = Vec::new();
            for g in &src.gears {
                let mut e = defs::default_record(gd);
                copy_pairs(&mut e, "", g, GEAR_FIELDS)?;
                gears.push(e);
            }
            set(&mut r, "gears", Val::Block(gears))?;
        }
    }
    match src.type_block.as_str() {
        "vtol_type" => {
            let [forward, reverse, left, right] = vtol_speeds(&src.drive)?;
            for (path, v) in [
                ("maximum_forward_speed", forward),
                ("maximum_reverse_speed", reverse),
                ("maximum_left_slide", left),
                ("maximum_right_slide", right),
            ] {
                set(&mut r, path, Val::Float(v))?;
            }
            copy_pairs(&mut r, "", &src.drive, VTOL_EXTENSION)?;
            set(&mut r, "h3_behaviours", Val::Flags(BEHAVIOUR_VTOL))?;
            losses.push(format!(
                "speeds derived from Halo 3's thrust and drag: forward and reverse {forward:.2}, slides {left:.2}"
            ));
            losses.push(
                "rise target, up acceleration, lift arms, propellers and drag are kept in the engine extension; the native update runs the self-righting and rotor damping, type 3 the rest (its yaw follows the aim at the converted `turn_rate`)".into(),
            );
        }
        "chopper_type" => {
            copy_pairs(&mut r, "", &src.drive, CHOPPER_EXTENSION)?;
            copy_pairs(&mut r, "", &src.root, BOOST_FIELDS)?;
            set(&mut r, "h3_behaviours", Val::Flags(BEHAVIOUR_CHOPPER))?;
            losses.push(
                "magic turning and bank are kept in the engine extension; the native update runs the boost push and gyroscope, type 1 the rest".into(),
            );
        }
        "alien_fighter_type" => losses.push(
            "the trick's frequency and durations are not carried: Halo 2's type 5 rolls and loops on its own constants".into(),
        ),
        _ => {}
    }
    if src.type_block != "chopper_type" {
        // Every other vehicle's boost (Ghost, Banshee, Mongoose, ...): Halo 2's
        // cycle words from Halo 3's, those it has.
        copy_present(&mut r, "", &src.root, &BOOST_FIELDS[..5])?;
        // Halo 2's jeep type runs no boost: a jeep whose Halo 3 root boosts
        // (a peak time above zero) gets the engine's.
        let boosts = matches!(src.root.get("boost_peak_time"), Some(H3Val::Num(Num::Float(x))) if *x > 0.0);
        if src.type_block == "human_jeep_type" && boosts {
            set(&mut r, "h3_behaviours", Val::Flags(BEHAVIOUR_BOOST))?;
            losses.push(
                "the jeep type has no boost: the engine's native update raises the forward speed by Halo 2's boost words".into(),
            );
        }
    }
    if let Some(w) = &src.water {
        write_water(&mut r, w)?;
        losses.push(format!(
            "water values kept in the engine extension for the buoyancy step: density {} against water's, mass {}, box {:?} to {:?} (by design: nothing is lost, Halo 2's tag has no water fields so the engine extension holds them)",
            w.density, w.mass, w.min, w.max
        ));
    }
    copy_pairs(&mut r, "", &src.root, GROUND_FIELDS)?;
    copy_present(&mut r, "", &src.root, VEHICLE_FIELDS)?;
    let fd = d.child("friction_points").expect("vehi friction points");
    let mut points = Vec::new();
    for f in &src.friction {
        let mut e = defs::default_record(fd);
        copy_pairs(&mut e, "", f, FRICTION_FIELDS)?;
        let material = text(f, "collision_global_material_name");
        let index = crate::materials::index(material, halo2).map_or(-1, i64::from);
        if index < 0 && !material.is_empty() {
            losses.push(format!("friction point {}: material {material:?} has no global material", text(f, "marker_name")));
        }
        set(&mut e, "collision_material_index", Val::Int(index))?;
        set(&mut e, "region_index", Val::Int(index_of(&src.regions, text(f, "region_name"))))?;
        points.push(e);
    }
    set(&mut r, "friction_points", Val::Block(points))?;
    let hd = d.child("anti_gravity_points").expect("vehi anti-gravity points");
    let mut hover = Vec::new();
    for f in &src.hover {
        let mut e = defs::default_record(hd);
        copy_pairs(&mut e, "", f, HOVER_FIELDS)?;
        set(&mut e, "damage_region_index", Val::Int(index_of(&src.regions, text(f, "damage_source_region_name"))))?;
        hover.push(e);
    }
    set(&mut r, "anti_gravity_points", Val::Block(hover))?;

    {
        let (path, name) = ("unit.camera_marker_name", "camera_marker_name");
        let m = text(&src.root, name);
        if !m.is_empty() && !src.markers.iter().any(|x| x == m) {
            losses.push(format!("{path}: the model has no marker {m}"));
        }
    }
    // The speeds Halo 3's type block has no number for: the template's.
    if src.type_block != "vtol_type" {
        let kept: Vec<String> = SPEED_WORDS
            .iter()
            .filter(|w| !pairs.iter().any(|(h2, _, _)| h2 == *w))
            .filter_map(|w| match r.at(w) {
                Some(Val::Float(x)) => Some(format!("{w} {x}")),
                _ => None,
            })
            .collect();
        if !kept.is_empty() {
            losses.push(format!(
                "{} has no number for Halo 2's speed words (by design: the jeep, tank and Chopper drive on Halo 3's engine, gears and wheel, and Halo 2's type reads these as the template's cap and rates): {}",
                src.type_block,
                kept.join(", ")
            ));
        }
    }
    // What Halo 3's vehicle names that Halo 2's `vehi` has no slot for.
    losses.push(
        "crash_sound stays the template's: Halo 3's vehicle has no such slot (its crashes are the material effects' impacts)".into(),
    );
    let region = match &template.body {
        tags::repo::Body::Tree(t) => t.region,
        _ => return Err(invalid(format!("{}: an alias, not a tree", template.key))),
    };
    let tag = defs::encode_as(d, src.key.clone(), &r, region, TagFormat::Halo3).map_err(|e| invalid(format!("{}: {e}", src.key)))?;
    Ok((tag, losses))
}

// ---- physics ------------------------------------------------------------------

/// A vehicle's Halo 2 physics model: one rigid body on the object (node
/// -1) of `mass`, one enclosing piece per collision node of each region's
/// first permutation, placed by the render model's default pose (`h1`),
/// as the Halo 1 import builds a vehicle's (`h1_objects::convert`,
/// docs/games/h1/objects/rebuild.md). The regions in `wheels` (the
/// friction points' regions) are left out: Halo 2 holds a vehicle up on
/// its friction points. The second value says what it built.
pub fn vehicle_physics(c: &Collision, h1: &h1m::Model, wheels: &BTreeSet<String>, mass: f32) -> Result<(Block, String)> {
    use h1_objects::physics::{self as cells, MAX_PIECES, Transform};
    let world = h1_assets::models::mode::world_transforms(
        &h1.nodes.iter().map(|n| (n.parent, n.rotation, n.translation)).collect::<Vec<_>>(),
    );
    let mut pieces = Vec::new();
    let mut left_out = 0;
    for g in &c.regions {
        if wheels.contains(&g.name) {
            left_out += 1;
            continue;
        }
        let Some((_, bsps)) = g.permutations.first() else { continue };
        for (node, bsp) in bsps {
            let found = cells::solid_cells(bsp);
            if found.is_empty() {
                continue;
            }
            let by_name = c.nodes.get(*node as usize).and_then(|n| h1.nodes.iter().position(|m| m.name == n.0));
            let by_index = (*node >= 0 && (*node as usize) < h1.nodes.len()).then_some(*node as usize);
            let at = by_name.or(by_index).unwrap_or(0);
            let (r, t) = world.get(at).copied().unwrap_or((Transform::IDENTITY.r, Transform::IDENTITY.t));
            pieces.extend(cells::enclosed(found).iter().map(|h| h.transformed(&Transform { r, t })));
        }
    }
    if pieces.is_empty() {
        return Err(invalid("the collision has no solid cell outside the wheels: no physics model"));
    }
    if pieces.len() > MAX_PIECES {
        pieces = cells::enclosed(pieces);
    }
    let how = format!(
        "built from the collision: one rigid body of {mass:.1}, {} convex pieces (one enclosing piece per collision node){}",
        pieces.len(),
        if left_out > 0 { format!("; {left_out} wheel regions held by the friction points (by design: Halo 2 holds a vehicle up on its friction points, so a wheel needs no body of its own)") } else { String::new() }
    );
    let body = h1_objects::rebuild::Body { node: -1, pieces, mass };
    let root = h1_objects::rebuild::physics_model(&[body], &[], h1_objects::rebuild::DEVICE_BODY, &[])
        .map_err(|e| invalid(format!("phmo: {e}")))?;
    Ok((root, how))
}

/// The mass of a Halo 3 physics model: the sum of its rigid bodies'
/// (`rigid_bodies +0x5c`). V: the root's `mass` is not the vehicle's
/// (the warthog's root holds 28.7, its bodies 28.7 and 3293.4; the
/// ghost's root 0.1).
pub fn physics_mass<R: Read + Seek>(m: &mut H3Map<R>, id: H3Id) -> Result<f32> {
    let t = m.read_typed(id)?;
    let bodies = t.root.block("rigid_bodies").ok_or_else(|| invalid("phmo has no rigid_bodies"))?;
    Ok(bodies.iter().filter_map(|b| b.float("mass")).filter(|x| x.is_finite() && *x > 0.0).sum())
}

/// What a vehicle floats on, from Halo 3's tags: the object's water
/// density class (`vehi +0x1b`), the heaviest rigid body of its physics
/// model (its shape's box, moved by `+0x38..+0x4c`, centre of mass
/// `+0x60`, mass `+0x5c`) and the water's own drag
/// ([`crate::materials::water_drag`]: `k`, `q`, `e`, then the five
/// classes' values).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Water {
    /// The class's value of the water: the object's density against
    /// water's.
    pub density: f32,
    /// The water's drag `k`, `q`, `e`.
    pub drag: [f32; 3],
    /// The body's box, its least and its greatest corner.
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub center_of_mass: [f32; 3],
    pub mass: f32,
}

/// A physics model's heaviest rigid body as buoyancy reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WaterBody {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub center_of_mass: [f32; 3],
    pub mass: f32,
}

/// What an object whose class is `default` does in water. Halo 3 asks what
/// the object is (its floating objects' set-up, `0x820ef198`, by way of
/// `0x821ba488`): a vehicle, a creature and a living biped are super
/// sinkers, everything else is a floater.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unset {
    Floats,
    Sinks,
}

/// The heaviest rigid body of the Halo 3 physics model `id`, `None` when
/// it has no body with a mass.
///
/// Its box is its shape's, each side moved by the body's water physics value
/// (`+0x38..+0x4c`: x0 x1 y0 y1 z0 z1), as Halo 3 adds them
/// (`0x820ef198`). Most bodies hold zeros there.
pub fn physics_water<R: Read + Seek>(m: &mut H3Map<R>, id: H3Id) -> Result<Option<WaterBody>> {
    let t = m.read_typed(id)?;
    let bodies = t.root.block("rigid_bodies").ok_or_else(|| invalid("phmo has no rigid_bodies"))?;
    let mass = |b: &Struct| b.float("mass").filter(|x| x.is_finite() && *x > 0.0);
    let heaviest = bodies
        .iter()
        .enumerate()
        .filter_map(|(i, b)| Some((i, b, mass(b)?)))
        .max_by(|a, b| a.2.total_cmp(&b.2));
    let Some((index, b, mass)) = heaviest else { return Ok(None) };
    let f = |n: &str| b.float(n).filter(|x| x.is_finite()).ok_or_else(|| invalid(format!("phmo rigid body: no float {n}")));
    let com = match b.floats("center_of_mass") {
        Some([x, y, z]) => [*x, *y, *z],
        _ => return Err(invalid("phmo rigid body: no center_of_mass")),
    };
    let shapes = crate::physics_shapes::read_shapes(&t.root, &|_| String::new())?;
    let points = shapes.bodies.get(index).into_iter().flat_map(|(_, pieces)| pieces).flat_map(|p| &p.points);
    let Some((min, max)) = extent(points) else {
        return Err(invalid("phmo rigid body: its shape has no solid piece"));
    };
    let least = [f("water_physics_x0")?, f("water_physics_y0")?, f("water_physics_z0")?];
    let most = [f("water_physics_x1")?, f("water_physics_y1")?, f("water_physics_z1")?];
    Ok(Some(WaterBody {
        min: std::array::from_fn(|k| min[k] + least[k]),
        max: std::array::from_fn(|k| max[k] + most[k]),
        center_of_mass: com,
        mass,
    }))
}

/// The least and the greatest corner of `points`, `None` when there are none.
fn extent<'a>(points: impl Iterator<Item = &'a [f32; 3]>) -> Option<([f32; 3], [f32; 3])> {
    points.fold(None, |box_, p| {
        let (min, max) = box_.unwrap_or((*p, *p));
        Some((std::array::from_fn(|k| min[k].min(p[k])), std::array::from_fn(|k| max[k].max(p[k]))))
    })
}

/// A water density class's value of the water's drag (`k`, `q`, `e`,
/// super floater, floater, neutral, sinker, super sinker), as Halo 3 picks
/// it: `default` (0) is what the object is (`unset`); `none` (6) and an
/// unknown class give none.
pub fn water_class_value(drag: &[f32; 8], class: i64, unset: Unset) -> Option<f32> {
    match (class, unset) {
        (1, _) => Some(drag[3]),
        (0, Unset::Floats) | (2, _) => Some(drag[4]),
        (3, _) => Some(drag[5]),
        (4, _) => Some(drag[6]),
        (0, Unset::Sinks) | (5, _) => Some(drag[7]),
        _ => None,
    }
}

/// The values an object floats on, from its class, its body and the water's
/// drag. `None` when the class is `none`, the density is not positive or
/// the box has no height.
pub fn water_of(class: i64, unset: Unset, body: &WaterBody, drag: &[f32; 8]) -> Option<Water> {
    let density = water_class_value(drag, class, unset).filter(|d| d.is_finite() && *d > 0.0)?;
    (body.max[2] > body.min[2] && body.mass > 0.0).then(|| Water {
        density,
        drag: [drag[0], drag[1], drag[2]],
        min: body.min,
        max: body.max,
        center_of_mass: body.center_of_mass,
        mass: body.mass,
    })
}

/// Writes the extension's water fields and the buoyancy bit.
fn write_water(r: &mut Record, w: &Water) -> Result<()> {
    let put3 = |r: &mut Record, path: &str, v: [f32; 3]| set(r, path, Val::floats(&v));
    set(r, "water_density", Val::Float(w.density))?;
    put3(r, "water_drag", w.drag)?;
    put3(r, "water_box_min", w.min)?;
    put3(r, "water_box_max", w.max)?;
    put3(r, "water_center_of_mass", w.center_of_mass)?;
    set(r, "water_mass", Val::Float(w.mass))?;
    let bits = match r.at("h3_behaviours") {
        Some(Val::Flags(b)) => *b,
        _ => 0,
    };
    set(r, "h3_behaviours", Val::Flags(bits | BEHAVIOUR_BUOYANT))
}

impl<R: Read + Seek> Cx<'_, '_, '_, R> {
    /// The vehicle `key`'s water values (`root` its Halo 3 root's fields),
    /// or `None` with the reason in the losses: no physics model, no body,
    /// a class of `none`, or a material with no water drag.
    fn water(&mut self, key: TagKey, physics: Option<H3Id>, root: &Fields) -> Option<Water> {
        let class = int_of(root, "water_density");
        let mut lose = |why: String| self.losses.push((key.clone(), format!("no buoyancy: {why}")));
        let Some(p) = physics else {
            lose("the model has no physics model".into());
            return None;
        };
        let body = match physics_water(&mut self.set.main, p) {
            Ok(Some(b)) => b,
            Ok(None) => {
                lose("the physics model has no rigid body with a mass".into());
                return None;
            }
            Err(e) => {
                lose(format!("the physics model's water fields: {e}"));
                return None;
            }
        };
        let materials = match crate::materials::read_globals(&mut self.set.main) {
            Ok(m) => m,
            Err(e) => {
                lose(format!("the global materials: {e}"));
                return None;
            }
        };
        let Some(drag) = crate::materials::water_drag(&materials) else {
            lose("no global material is a water with a drag".into());
            return None;
        };
        let water = water_of(class, Unset::Sinks, &body, &drag);
        if water.is_none() && class == crate::object_water::CLASS_NONE {
            lose("water density class none: no lift (by design: Halo 3 gives a vehicle of class none no buoyancy either, so it takes none here)".into());
        } else if water.is_none() {
            lose(format!("water density class {class} gives no floating density, or the water box has no height"));
        }
        water
    }
}

// ---- the hlmt's variants --------------------------------------------------------

/// Halo 3 `hlmt +0x64`: the variants (`0x38` each): name `+0`, regions at
/// `+0x14` (`0x18` each: name `+0`, permutations at `+8`, `0x24` each:
/// name `+0`, probability `+8`), objects at `+0x20` (`0x1c` each: parent
/// marker `+0`, child marker `+4`, child variant `+8`, the object's
/// reference `+0xc`, its datum `+0x18`). V: Riverworld's warthog lists
/// `default`, `gauss`, `wrecked`, `troop`, `no_turret`, `wrecked_turret`,
/// each turret on marker `turret`.
pub const H3_VARIANTS: usize = 0x64;
pub const H3_VARIANT: usize = 0x38;

/// A Halo 3 model variant as read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct H3Variant {
    pub name: String,
    /// Region name, then each permutation's name and probability.
    pub regions: Vec<(String, Vec<(String, f32)>)>,
    /// Parent marker, child marker, child variant, the object.
    pub objects: Vec<(String, String, String, Option<H3Id>)>,
    /// The permutation states of every permutation.
    pub states: Vec<H3State>,
}

/// A permutation state of a Halo 3 variant (`states`, `0x20` each at the
/// permutation's `+0xc`): the permutation it is on, the permutation it
/// draws (`name` `+0`), `property_flags` (`+5`: bit 0 blurred, 1 hella
/// blurred, 2 unshielded, 3 battery depleted), `state` (`+6`), the looping
/// effect (reference `+8`, datum `+0x14`), its marker (`+0x18`) and
/// `initial_probability` (`+0x1c`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct H3State {
    pub region: String,
    /// The permutation of the region the state is on.
    pub on: String,
    /// That permutation's `copy_states_to_all_permutations` (`+5`, bit 0):
    /// the state is on every permutation the variant region lists.
    pub copy_to_all: bool,
    pub name: String,
    pub flags: u8,
    pub state: u16,
    pub effect: Option<H3Id>,
    pub marker: String,
    pub probability: f32,
}

/// The property flags Halo 2's permutation state has (`blurred`,
/// `hella_blurred`); Halo 3's `unshielded` and `battery_depleted` have none.
pub const STATE_FLAGS_KEPT: u8 = 0b11;

pub(crate) fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(b[o..o + 4].try_into().expect("4 bytes"))
}

pub(crate) fn block_bytes<R: Read + Seek>(m: &mut H3Map<R>, b: &[u8], at: usize, stride: usize) -> Result<Vec<Vec<u8>>> {
    if b.len() < at + 8 {
        return Err(invalid(format!("a block at {at:#x} past the element")));
    }
    let n = be32(b, at) as usize;
    if n == 0 {
        return Ok(Vec::new());
    }
    if n > 4096 {
        return Err(invalid(format!("a block of {n} elements at {at:#x}")));
    }
    let e = m.read_tag_addr(be32(b, at + 4), n * stride)?;
    Ok(e.chunks_exact(stride).map(<[u8]>::to_vec).collect())
}

/// The variants of the Halo 3 `hlmt` `id`.
pub fn read_variants<R: Read + Seek>(m: &mut H3Map<R>, id: H3Id) -> Result<Vec<H3Variant>> {
    let bytes = m.read_tag(id)?;
    let name = |m: &H3Map<R>, v: u32| if v == 0 { String::new() } else { m.string_id(v).unwrap_or("").to_owned() };
    let mut out = Vec::new();
    for v in block_bytes(m, &bytes, H3_VARIANTS, H3_VARIANT)? {
        let mut x = H3Variant { name: name(m, be32(&v, 0)), ..Default::default() };
        for g in block_bytes(m, &v, 0x14, 0x18)? {
            let mut perms = Vec::new();
            let region = name(m, be32(&g, 0));
            for p in block_bytes(m, &g, 0x8, 0x24)? {
                let on = name(m, be32(&p, 0));
                perms.push((on.clone(), f32::from_bits(be32(&p, 8))));
                for s in block_bytes(m, &p, 0xc, 0x20)? {
                    let datum = H3Id(be32(&s, 0x14));
                    x.states.push(H3State {
                        region: region.clone(),
                        on: on.clone(),
                        copy_to_all: p[5] & 1 != 0,
                        name: name(m, be32(&s, 0)),
                        flags: s[5],
                        state: u16::from_be_bytes([s[6], s[7]]),
                        effect: (!datum.is_none()).then_some(datum),
                        marker: name(m, be32(&s, 0x18)),
                        probability: f32::from_bits(be32(&s, 0x1c)),
                    });
                }
            }
            x.regions.push((region, perms));
        }
        for o in block_bytes(m, &v, 0x20, 0x1c)? {
            let datum = H3Id(be32(&o, 0x18));
            x.objects.push((
                name(m, be32(&o, 0)),
                name(m, be32(&o, 4)),
                name(m, be32(&o, 8)),
                (!datum.is_none()).then_some(datum),
            ));
        }
        out.push(x);
    }
    Ok(out)
}

/// The regions of a Halo 2 variant from Halo 3's `v` over the render
/// model `h1`: every model region up to [`crate::objects::VARIANT_REGIONS`],
/// with the permutations `v` lists for it that the model has, else its
/// first permutation. A listed permutation the model lacks and a region
/// past the map are named in the second value.
pub fn variant_regions(h1: &h1m::Model, v: &H3Variant) -> (Vec<(usize, Vec<(usize, f32)>)>, Vec<String>) {
    let mut out = Vec::new();
    let mut lost = Vec::new();
    for (k, g) in h1.regions.iter().enumerate() {
        if k >= crate::objects::VARIANT_REGIONS {
            lost.push(format!("variant {}: region {} is past the region map", v.name, g.name));
            continue;
        }
        let listed = v.regions.iter().find(|(n, _)| *n == crate::model::continued(&g.name));
        let mut perms = Vec::new();
        if let Some((_, ps)) = listed {
            for (p, probability) in ps {
                match g.permutations.iter().position(|q| q.name == *p) {
                    Some(i) => perms.push((i, if *probability > 0.0 { *probability } else { 1.0 })),
                    None => lost.push(format!("variant {}: region {} has no permutation {p}", v.name, g.name)),
                }
            }
        }
        if perms.is_empty() && !g.permutations.is_empty() {
            perms.push((0, 1.0));
        }
        out.push((k, perms));
    }
    (out, lost)
}

/// The permutation states of Halo 3's variant `v` as Halo 2's, on the
/// permutations `regions` ([`variant_regions`]) lists for it, each with the
/// Halo 3 effect it plays (converted by the caller). A state on a
/// permutation with `copy_states_to_all_permutations` is on every
/// permutation the variant lists for the region. A state on or drawing a
/// permutation the model lacks, a region the model lacks, and the property
/// flags Halo 2 has no bit for (`unshielded`, `battery_depleted`) are named
/// in the second value.
pub fn variant_states(
    h1: &h1m::Model,
    v: &H3Variant,
    regions: &[(usize, Vec<(usize, f32)>)],
) -> (Vec<(HlmtState, Option<H3Id>)>, Vec<String>) {
    let mut out = Vec::new();
    let mut lost = Vec::new();
    let mut flags_lost = false;
    for st in &v.states {
        if st.name.is_empty() {
            continue;
        }
        let Some(k) = h1.regions.iter().position(|g| g.name == st.region) else {
            lost.push(format!("variant {}: a state on region {}, which the model lacks", v.name, st.region));
            continue;
        };
        let g = &h1.regions[k];
        let Some((_, perms)) = regions.iter().find(|(r, _)| *r == k) else { continue };
        let Some(drawn) = g.permutations.iter().position(|q| q.name == st.name) else {
            lost.push(format!("variant {}: region {} has no permutation {} for a state", v.name, g.name, st.name));
            continue;
        };
        let on = g.permutations.iter().position(|q| q.name == st.on);
        let slots: Vec<usize> = (0..perms.len()).filter(|&j| st.copy_to_all || Some(perms[j].0) == on).collect();
        if slots.is_empty() {
            lost.push(format!("variant {}: region {} has no permutation {} for a state to be on", v.name, g.name, st.on));
            continue;
        }
        if st.flags & !STATE_FLAGS_KEPT != 0 && !flags_lost {
            flags_lost = true;
            lost.push(format!("variant {}: permutation state flags unshielded and battery_depleted: Halo 2's state has no such bit", v.name));
        }
        for slot in slots {
            out.push((
                HlmtState {
                    region: k,
                    slot,
                    permutation: drawn,
                    flags: st.flags & STATE_FLAGS_KEPT,
                    state: st.state,
                    effect: None,
                    marker: st.marker.clone(),
                    probability: st.probability,
                },
                st.effect,
            ));
        }
    }
    (out, lost)
}

// ---- converting -------------------------------------------------------------------

/// A converted vehicle: its chain (the `hlmt`, `mode`, `coll`, `phmo`,
/// `jmad` and weapons of it and of every vehicle its variants attach) and
/// each `vehi`, the vehicle's first. The object's key is the vehicle's.
#[derive(Debug, Clone)]
pub struct Converted {
    pub object: Object,
    pub vehicles: Vec<LooseTag>,
}

/// Reads a Halo 2 template by key, or says why not.
pub type Templates<'a> = dyn FnMut(&TagKey) -> std::result::Result<LooseTag, String> + 'a;

struct Cx<'a, 'b, 's, R> {
    set: &'a mut MapSet<R>,
    prefix: &'a str,
    halo2: &'a [String],
    templates: &'a mut Templates<'b>,
    sounds: Option<&'a mut arsenal::Sounds<'s, R>>,
    particles: Option<&'a [h1_objects::particles::ParticleShader]>,
    tags: Vec<Out>,
    vehicles: Vec<LooseTag>,
    materials: BTreeSet<TagKey>,
    losses: Vec<(TagKey, String)>,
    done: BTreeMap<u32, std::result::Result<TagKey, String>>,
    /// The looping effects of permutation states, converted once each.
    state_effects: BTreeMap<u32, Option<TagKey>>,
}

/// Converts the Halo 3 vehicle `id` of `set` and every vehicle its model
/// variants attach, every key under `prefix`; `halo2` are Halo 2's global
/// material names; `templates` reads Halo 2's vehicles ([`VEHICLES`]). A
/// variant's object that does not convert is left off the variant, named;
/// a unit weapon that does not convert keeps the template's, named. Unit
/// weapons' effects convert without their sounds ([`convert_vehicle_with`]
/// stores them).
pub fn convert_vehicle<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    halo2: &[String],
    templates: &mut Templates<'_>,
) -> Result<Converted> {
    convert_vehicle_with(set, id, prefix, halo2, templates, None, None)
}

/// [`convert_vehicle`], storing each sound its unit weapons and their
/// effects name through `sounds` ([`arsenal::Sounds`]).
pub fn convert_vehicle_with<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    halo2: &[String],
    templates: &mut Templates<'_>,
    sounds: Option<&mut arsenal::Sounds<'_, R>>,
    particles: Option<&[h1_objects::particles::ParticleShader]>,
) -> Result<Converted> {
    let mut cx = Cx {
        set,
        prefix,
        halo2,
        templates,
        sounds,
        particles,
        tags: Vec::new(),
        vehicles: Vec::new(),
        materials: BTreeSet::new(),
        losses: Vec::new(),
        done: BTreeMap::new(),
        state_effects: BTreeMap::new(),
    };
    let key = cx.vehicle(id, 0)?;
    // The vehicle first.
    if let Some(i) = cx.vehicles.iter().position(|t| t.key == key) {
        let v = cx.vehicles.remove(i);
        cx.vehicles.insert(0, v);
    }
    Ok(Converted {
        object: Object { key, tags: cx.tags, materials: cx.materials, losses: cx.losses },
        vehicles: cx.vehicles,
    })
}

/// How deep variants may attach vehicles to vehicles.
const MAX_DEPTH: usize = 3;

impl<R: Read + Seek> Cx<'_, '_, '_, R> {
    /// What the vehicle names beside its chain ([`Pieces`]): camera tracks,
    /// HUDs, melee damage, the suspension sound, the special effect and
    /// the phantom box, each converted once; what does not convert is
    /// named and the template's stays.
    fn pieces(&mut self, key: &TagKey, s: &Struct) -> Result<Pieces> {
        let mut p = Pieces {
            camera_tracks: self.tracks(key, s.block("camera_tracks").unwrap_or_default(), "track"),
            huds: self.huds(key, s.block("hud_interfaces").unwrap_or_default(), "unit_hud_interface"),
            ..Pieces::default()
        };
        for seat in s.block("seats").unwrap_or_default() {
            let tracks = self.tracks(key, seat.block("camera_tracks").unwrap_or_default(), "track");
            let huds = self.huds(key, seat.block("unit_hud_interface").unwrap_or_default(), "unit_hud_interface");
            p.seat_camera_tracks.push(tracks);
            p.seat_huds.push(huds);
        }
        // The melee damage effects, as the biped path converts them
        // ([`crate::characters`]), and the obstacle smash.
        let mut named = Vec::new();
        for (h2, h3) in [
            ("unit.melee_damage", "melee_damage"),
            ("unit.boarding_melee_damage", "boarding_melee_damage"),
            ("unit.landing_melee_damage", "landing_melee_damage"),
            ("unit.flurry_melee_damage", "flurry_melee_damage"),
            ("unit.obstacle_smash_damage", "obstacle_smash_damage"),
        ] {
            match arsenal::reference(s, h3, "jpt!") {
                Ok(Some(id)) => named.push((h2, h3, id)),
                Ok(None) => p.melee_empty.push(h2),
                Err(e) => self.losses.push((key.clone(), format!("{h3}: not a damage effect, left empty: {e}"))),
            }
        }
        let group = h3_map::FourCc::new("jpt!").expect("fourcc");
        let refs: Vec<(FourCc, H3Id)> = named.iter().map(|(_, _, id)| (group, *id)).collect();
        let converted = self.convert(key, &refs);
        for ((h2, h3, _), k) in named.iter().zip(&converted) {
            match k {
                Some(k) => p.melee.push((*h2, k.clone())),
                None => {
                    self.losses.push((key.clone(), format!("{h3}: its damage effect did not convert, left empty")));
                    p.melee_empty.push(*h2);
                }
            }
        }
        // The slots Halo 2's `vehi` has none for.
        let unslotted: Vec<&str> = [
            "collision_damage",
            "boost_collision_damage",
            "exit_and_detach_damage",
            "driver_boost_damage_effect_or_response",
            "rider_boost_damage_effect_or_response",
            "eviction_melee_damage",
            "eviction_melee_response",
            "boarding_melee_response",
            "melee_sound",
        ]
        .into_iter()
        .filter(|n| arsenal::names_tag(s, n))
        .collect();
        if !unslotted.is_empty() {
            self.losses.push((key.clone(), format!("Halo 2's vehicle has no slot for: {}", unslotted.join(", "))));
        }
        // The suspension sound and the special effect.
        match arsenal::reference(s, "suspension_sound", "snd!") {
            Ok(Some(id)) => match self.sounds.as_mut() {
                Some(store) => match store(self.set, id) {
                    Ok(k) => p.suspension_sound = Some(k),
                    Err(e) => self.losses.push((key.clone(), format!("suspension_sound not converted: {e}"))),
                },
                None => self.losses.push((key.clone(), "suspension_sound not converted: no sound store given".into())),
            },
            Ok(None) => {}
            Err(e) => {
                self.losses.push((key.clone(), format!("suspension_sound: not a sound Halo 2's slot plays, left empty: {e}")));
            }
        }
        match arsenal::reference(s, "special_effect", "effe") {
            Ok(Some(id)) => {
                let c = self.convert(key, &[(h3_map::FourCc::new("effe").expect("fourcc"), id)]);
                p.special_effect = c.into_iter().next().flatten();
            }
            Ok(None) => {}
            Err(e) => self.losses.push((key.clone(), format!("special_effect: not an effect, left empty: {e}"))),
        }
        let m3 = &self.set.main;
        let strings = |id: u32| m3.string_id(id).map(str::to_owned);
        p.phantom = s.block("phantom_shapes").and_then(<[Struct]>::first).map(|e| fields_of(e, &strings));
        if s.block("phantom_shapes").is_some_and(|b| b.len() > 1) {
            self.losses.push((key.clone(), "phantom_shapes: only the first element is carried (Halo 2's vehicles hold one)".into()));
        }
        Ok(p)
    }

    /// [`arsenal::convert_refs`] of `refs`, its tags and losses taken in.
    fn convert(&mut self, owner: &TagKey, refs: &[(FourCc, H3Id)]) -> Vec<Option<TagKey>> {
        let sounds = self.sounds.as_deref_mut();
        let c = arsenal::convert_refs(self.set, self.prefix, self.halo2, sounds, owner, refs, self.particles);
        for t in c.tags {
            if !self.tags.iter().any(|x| x.key == t.key) {
                self.tags.push(t);
            }
        }
        self.losses.extend(c.losses);
        self.materials.extend(c.materials);
        c.keys
    }

    /// The Halo 2 `trak` of each camera track (`field` of each element of
    /// `els`) that converts, once each.
    fn tracks(&mut self, owner: &TagKey, els: &[Struct], field: &str) -> Vec<TagKey> {
        let mut out = Vec::new();
        for e in els {
            match arsenal::reference(e, field, "trak") {
                Ok(Some(id)) => match self.track(id) {
                    Ok(k) => out.push(k),
                    Err(e) => self.losses.push((owner.clone(), format!("camera track not converted: {e}"))),
                },
                Ok(None) => {}
                Err(e) => self.losses.push((owner.clone(), format!("camera track: {e}"))),
            }
        }
        out
    }

    fn track(&mut self, id: H3Id) -> Result<TagKey> {
        let key = h3_key(&self.set.main, id, self.prefix)?;
        if self.tags.iter().any(|t| t.key == key) {
            return Ok(key);
        }
        let tag = self.set.main.read_typed(id)?;
        let points: Vec<([f32; 3], [f32; 4])> = tag
            .root
            .block("control_points")
            .unwrap_or_default()
            .iter()
            .map(|p| {
                let f = |name: &str, n: usize| -> Vec<f32> {
                    let v = p.floats(name).unwrap_or(&[]);
                    (0..n).map(|i| v.get(i).copied().unwrap_or(0.0)).collect()
                };
                let (a, b) = (f("position", 3), f("orientation", 4));
                ([a[0], a[1], a[2]], [b[0], b[1], b[2], b[3]])
            })
            .collect();
        let root = track_root(tag.root.int("flags").unwrap_or(0), &points)?;
        self.tags.push(Out { key: key.clone(), root, raw: Vec::new(), refs: Refs::new() });
        Ok(key)
    }

    /// The Halo 2 HUD (`nhdt`) the HUD step writes for each `chdt` (`field`
    /// of each element of `els`) of a shape it draws; one it does not
    /// draw is named.
    fn huds(&mut self, owner: &TagKey, els: &[Struct], field: &str) -> Vec<TagKey> {
        let mut out = Vec::new();
        for e in els {
            match arsenal::reference(e, field, "chdt") {
                Ok(Some(id)) => match crate::hud::read(&mut self.set.main, id) {
                    Ok(c) if c.is_drawn() => match arsenal::hud_key(&self.set.main, id, self.prefix) {
                        Ok(k) => out.push(k),
                        Err(e) => self.losses.push((owner.clone(), format!("HUD: {e}"))),
                    },
                    Ok(_) => {
                        let name = self.set.main.tag_name(id).unwrap_or("?").to_owned();
                        self.losses.push((owner.clone(), format!("HUD {name}: no unit or weapon collection the HUD step draws")));
                    }
                    Err(e) => self.losses.push((owner.clone(), format!("HUD: did not read: {e}"))),
                },
                Ok(None) => {}
                Err(e) => self.losses.push((owner.clone(), format!("HUD: {e}"))),
            }
        }
        out
    }

    fn vehicle(&mut self, id: H3Id, depth: usize) -> Result<TagKey> {
        if let Some(done) = self.done.get(&id.0) {
            return done.clone().map_err(invalid);
        }
        let r = self.vehicle_once(id, depth);
        self.done.insert(id.0, r.as_ref().map(Clone::clone).map_err(ToString::to_string));
        r
    }

    fn vehicle_once(&mut self, id: H3Id, depth: usize) -> Result<TagKey> {
        let prefix = self.prefix;
        let key = h3_key(&self.set.main, id, prefix)?;
        let what = key.to_string();
        if key.group != FourCC(*b"vehi") {
            return Err(Error::Unsupported(format!("{what}: not a vehicle")));
        }
        let path = self.set.main.tag_name(id).unwrap_or_default().to_owned();
        let template_path =
            template_of(&path).ok_or_else(|| Error::Unsupported(format!("{what}: no Halo 2 vehicle to write it over")))?;
        let template_key = TagKey::new(FourCC(*b"vehi"), template_path);
        let template = (self.templates)(&template_key).map_err(|e| invalid(format!("{what}: template: {e}")))?;

        let typed = self.set.main.read_typed(id)?;
        let s = &typed.root;
        let m3 = &self.set.main;
        let strings = move |id: u32| m3.string_id(id).map(str::to_owned);
        let filled: Vec<&str> = TYPE_BLOCKS
            .iter()
            .map(|(b, _)| *b)
            .chain(UNSUPPORTED_TYPES.iter().copied())
            .filter(|b| s.block(b).is_some_and(|e| !e.is_empty()))
            .collect();
        let [type_block] = filled.as_slice() else {
            return Err(invalid(format!("{what}: type blocks {filled:?}: one is needed")));
        };
        let Some(&(_, vehicle_type)) = TYPE_BLOCKS.iter().find(|(b, _)| b == type_block) else {
            return Err(Error::Unsupported(format!("{what}: Halo 2 has no vehicle type for {type_block}")));
        };
        let drive_el = &s.block(type_block).expect("filled")[0];
        let drive = fields_of(drive_el, &strings);
        let gears = drive_el.block("gears").map_or_else(Vec::new, |g| g.iter().map(|e| fields_of(e, &strings)).collect());
        let root = fields_of(s, &strings);
        let functions = vehicle_functions::read(s, &strings);
        let each = |name: &str| -> Vec<Fields> {
            s.block(name).map_or_else(Vec::new, |b| b.iter().map(|e| fields_of(e, &strings)).collect())
        };
        let (seats, powered, friction, hover) =
            (each("seats"), each("powered_seats"), each("friction_points"), each("anti_gravity_points"));
        let weapon_ids: Vec<Option<H3Id>> = match s.block("weapons") {
            Some(b) => b.iter().map(|e| arsenal::reference(e, "weapon", "weap")).collect::<Result<_>>()?,
            None => Vec::new(),
        };
        let default_variant = text(&root, "default_model_variant").to_owned();
        // The looping sounds it attaches (its engine loop).
        let mut loop_ids = Vec::new();
        for a in s.block("attachments").unwrap_or_default() {
            if let Some(t) = a.tag_ref("type").filter(|t| !t.datum.is_none())
                && self.set.main.tag_group(t.datum)? == FourCc::new("lsnd").expect("fourcc")
            {
                loop_ids.push(t.datum);
            }
        }

        // The model chain.
        let h = Header::read(&self.set.main.read_tag(id)?, &what)?;
        let hlmt = h.model.ok_or_else(|| invalid(format!("{what}: no model (hlmt)")))?;
        let hlmt_key = h3_key(&self.set.main, hlmt, prefix)?;
        let source_hlmt = self.set.main.read_tag(hlmt)?;
        let refs3 = ModelRefs::read(&source_hlmt, &hlmt_key.to_string())?;
        let render = refs3.render.ok_or_else(|| invalid(format!("{hlmt_key}: no render model")))?;
        let coll = refs3.collision.ok_or_else(|| invalid(format!("{hlmt_key}: no collision model")))?;
        let (mode_key, m) = render_model(self.set, render, prefix, &mut self.losses)?;
        let (h1, extra) = model::to_halo1_skinned(&m, false)?;
        self.materials.extend(m.materials.iter().map(|x| x.key.clone()));
        let mode = mode_out(&m, mode_key.clone(), &h1, &extra, false)?;

        let coll_key = h3_key(&self.set.main, coll, prefix)?;
        let col = read_collision(&mut self.set.main, coll)?;
        let table = hlmt_materials(self.set, hlmt)?;
        let globals = collision_globals(&col.materials, &table, self.halo2)
            .map_err(|n| invalid(format!("{coll_key}: collision materials with no global material: {n}")))?;
        if col.dropped.slip + col.dropped.plane_negated > 0 {
            self.losses.push((
                coll_key.clone(),
                format!(
                    "surface flags Halo 2 has no field for: slip on {}, plane negated on {}",
                    col.dropped.slip, col.dropped.plane_negated
                ),
            ));
        }
        let wheels: BTreeSet<String> =
            friction.iter().map(|f| text(f, "region_name").to_owned()).filter(|n| !n.is_empty()).collect();
        let mass = match refs3.physics {
            Some(p) => physics_mass(&mut self.set.main, p)?,
            None => 0.0,
        };
        let mass = if mass > 0.0 {
            mass
        } else {
            self.losses.push((key.clone(), "no Halo 3 physics mass: the body weighs its pieces' volume".into()));
            phmo_volume(&col, &wheels) * h1_objects::convert::DENSITY
        };
        let water = self.water(key.clone(), refs3.physics, &root);
        let (phmo_root, how) = vehicle_physics(&col, &h1, &wheels, mass).map_err(|e| invalid(format!("{what}: {e}")))?;
        self.losses.push((coll_key.clone(), format!("{what}: physics model {how}")));
        let phmo_key = TagKey::new(FourCC(*b"phmo"), coll_key.path.clone());

        let mut graph_modes = Vec::new();
        let mut overlay_functions = Vec::new();
        let graph = match refs3.animation {
            Some(g) => match graph_out_modes(self.set, g, prefix, self.sounds.as_deref_mut()) {
                Ok((out, lost, modes, functions)) => {
                    graph_modes = modes;
                    overlay_functions = functions;
                    let k = out.key.clone();
                    self.losses.extend(lost.into_iter().map(|l| (k.clone(), l)));
                    self.tags.push(out);
                    Some(k)
                }
                Err(e) => {
                    let k = h3_key(&self.set.main, g, prefix)?;
                    self.losses.push((k, format!("{what}: its graph is not converted, the vehicle does not animate: {e}")));
                    None
                }
            },
            None => None,
        };

        // The variants and the vehicles they attach.
        let mut hlmt_refs = Refs::new();
        let mut variants = Vec::new();
        for v in read_variants(&mut self.set.main, hlmt)? {
            let (regions, lost) = variant_regions(&h1, &v);
            self.losses.extend(lost.into_iter().map(|l| (hlmt_key.clone(), l)));
            let mut objects = Vec::new();
            for (parent, child, child_variant, object) in &v.objects {
                let Some(object) = object else { continue };
                if depth >= MAX_DEPTH {
                    self.losses.push((hlmt_key.clone(), format!("variant {}: attached objects nest too deep", v.name)));
                    continue;
                }
                match self.vehicle(*object, depth + 1) {
                    Ok(k) => {
                        if !child_variant.is_empty() {
                            self.losses.push((
                                hlmt_key.clone(),
                                format!("variant {}: Halo 2 names no variant of the attached {k} ({child_variant})", v.name),
                            ));
                        }
                        objects.push((parent.clone(), child.clone(), k.group, hlmt_refs.id(&k)));
                    }
                    Err(e) => self.losses.push((
                        hlmt_key.clone(),
                        format!("variant {}: the object on marker {parent} is left off: {e}", v.name),
                    )),
                }
            }
            // The permutation states (the damage looks) and the looping
            // effects they play, each effect converted once.
            let (pending, lost) = variant_states(&h1, &v, &regions);
            self.losses.extend(lost.into_iter().map(|l| (hlmt_key.clone(), l)));
            let mut states = Vec::new();
            for (mut state, effect) in pending {
                if let Some(effect) = effect {
                    let converted = match self.state_effects.get(&effect.0) {
                        Some(k) => k.clone(),
                        None => {
                            let sounds = self.sounds.as_deref_mut();
                            let group = h3_map::FourCc::new("effe").expect("fourcc");
                            let c = arsenal::convert_refs(self.set, prefix, self.halo2, sounds, &hlmt_key, &[(group, effect)], self.particles);
                            for t in c.tags {
                                if !self.tags.iter().any(|x| x.key == t.key) {
                                    self.tags.push(t);
                                }
                            }
                            self.losses.extend(c.losses);
                            self.materials.extend(c.materials);
                            let k = c.keys.into_iter().next().flatten();
                            self.state_effects.insert(effect.0, k.clone());
                            k
                        }
                    };
                    state.effect = converted.map(|k| (k.group, hlmt_refs.id(&k)));
                }
                states.push(state);
            }
            variants.push(HlmtVariant { name: v.name.clone(), regions, objects, states });
        }
        let mode_id = hlmt_refs.id(&mode_key);
        let coll_id = hlmt_refs.id(&coll_key);
        let phmo_id = hlmt_refs.id(&phmo_key);
        let graph_id = graph.as_ref().map(|g| hlmt_refs.id(g));
        let (info, section_names) = model_damage(&mut self.set.main, hlmt)?;
        let damage_materials = match &info {
            Some(i) => {
                let m = &self.set.main;
                DamageMaterials::of(i, &|sid| m.string_id(sid).unwrap_or("").to_owned(), self.halo2)?
            }
            None => DamageMaterials::default(),
        };
        let targets = h3_map::biped::read_model_targets(&mut self.set.main, hlmt)?;
        let target_markers: Vec<String> = targets.iter().map(|t| self.set.main.string_id(t.marker).unwrap_or("").to_owned()).collect();
        let model_markers: Vec<String> = m.markers.iter().map(|g| g.name.clone()).collect();
        let mut damage_losses = Vec::new();
        let hlmt_root = hlmt_root_edited(
            &h1,
            mode_id,
            Some((coll_id, &col, globals.as_slice())),
            Some(phmo_id),
            graph_id,
            &variants,
            &mut |r| {
                crate::objects::shadow_lod(r, &source_hlmt, &hlmt_key)?;
                if let Some(i) = &info {
                    damage_losses = damage_information(r, i, &section_names, &damage_materials, &|sid| self.set.main.string_id(sid).unwrap_or("").to_owned())?;
                }
                damage_losses.extend(crate::characters::model_targets(r, &targets, &target_markers, &model_markers, section_names.len())?);
                Ok(())
            },
        )?;
        if info.is_none() {
            damage_losses.push("no damage information: the vehicle has no body or shield vitality".to_owned());
        }
        self.losses.extend(damage_losses.into_iter().map(|l| (hlmt_key.clone(), l)));

        // The unit weapons.
        let mut weapons = Vec::new();
        for (i, w) in weapon_ids.iter().enumerate() {
            let Some(w) = w else {
                weapons.push(None);
                continue;
            };
            let sounds = self.sounds.as_deref_mut();
            match arsenal::convert_item_with_particles(self.set, *w, prefix, self.halo2, ItemKind::UnitWeapon, sounds, self.particles) {
                Ok(o) => {
                    weapons.push(Some(o.key.clone()));
                    for t in o.tags {
                        if !self.tags.iter().any(|x| x.key == t.key) {
                            self.tags.push(t);
                        }
                    }
                    self.materials.extend(o.materials);
                    self.losses.extend(o.losses);
                }
                Err(e) => {
                    self.losses.push((key.clone(), format!("unit weapon {i} not converted: {e}")));
                    weapons.push(None);
                }
            }
        }

        let mut engine_sounds = Vec::new();
        for id in loop_ids {
            match self.sounds.as_mut() {
                Some(store) => match store(self.set, id) {
                    Ok(k) => engine_sounds.push(k),
                    Err(e) => self.losses.push((key.clone(), format!("engine sound not converted: {e}"))),
                },
                None => {
                    self.losses.push((key.clone(), "engine sound not converted: no sound store given".into()));
                    break;
                }
            }
        }
        // The material effects (`foot`): impacts, scrapes and tires by
        // surface, Halo 3's in place of the template's; the template's stand
        // when the vehicle names none or none converts.
        let mut foot = None;
        match arsenal::reference(s, "material_effects", "foot") {
            Ok(Some(f)) => {
                let sounds = self.sounds.as_deref_mut();
                let c = arsenal::convert_refs(self.set, prefix, self.halo2, sounds, &key, &[(h3_map::FourCc::new("foot").expect("fourcc"), f)], self.particles);
                for t in c.tags {
                    if !self.tags.iter().any(|x| x.key == t.key) {
                        self.tags.push(t);
                    }
                }
                self.losses.extend(c.losses);
                self.materials.extend(c.materials);
                foot = c.keys.into_iter().next().flatten();
            }
            Ok(None) => {}
            Err(e) => self.losses.push((key.clone(), format!("material_effects: not a foot tag, the template's stand: {e}"))),
        }

        let pieces = self.pieces(&key, s)?;
        let src = VehicleSource {
            key: key.clone(),
            hlmt: hlmt_key.clone(),
            mode: mode_key.clone(),
            bounding_radius: h.bounding_radius,
            bounding_offset: h.bounding_offset,
            default_variant,
            type_block: (*type_block).to_owned(),
            vehicle_type,
            drive,
            gears,
            root,
            seats,
            powered,
            friction,
            hover,
            weapons,
            regions: h1.regions.iter().map(|g| g.name.clone()).collect(),
            markers: m.markers.iter().map(|g| g.name.clone()).collect(),
            graph_modes,
            engine_sounds,
            foot,
            functions,
            overlay_functions,
            water,
            pieces,
        };
        let (tag, lost) = vehicle_tag(&template, &src, self.halo2)?;
        self.losses.extend(lost.into_iter().map(|l| (key.clone(), format!("{l} ({template_key})"))));

        self.tags.push(mode);
        self.tags.push(Out { key: hlmt_key, root: hlmt_root, raw: Vec::new(), refs: hlmt_refs });
        self.tags.push(Out { key: coll_key, root: crate::objects::coll_root(&col, false), raw: Vec::new(), refs: Refs::new() });
        self.tags.push(Out { key: phmo_key, root: phmo_root, raw: Vec::new(), refs: Refs::new() });
        self.vehicles.push(tag);
        Ok(key)
    }
}

/// The Halo 3 `hlmt` `id`'s damage information and its damage sections'
/// names, in order (the biped path's reader, `characters::damage_information`
/// writes it).
pub fn model_damage<R: Read + Seek>(m: &mut H3Map<R>, id: H3Id) -> Result<(Option<DamageInformation>, Vec<String>)> {
    let info = h3_map::biped::read_damage_information(m, id)?;
    let names = info.as_ref().map_or_else(Vec::new, |i| {
        i.sections.iter().map(|x| m.string_id(x.name).unwrap_or("").to_owned()).collect()
    });
    Ok((info, names))
}

/// The volume of the pieces [`vehicle_physics`] builds (mass of a vehicle
/// with no Halo 3 physics model).
fn phmo_volume(c: &Collision, wheels: &BTreeSet<String>) -> f32 {
    let mut v = 0.0;
    for g in &c.regions {
        if wheels.contains(&g.name) {
            continue;
        }
        let Some((_, bsps)) = g.permutations.first() else { continue };
        for (_, bsp) in bsps {
            v += h1_objects::physics::enclosed(h1_objects::physics::solid_cells(bsp)).iter().map(|h| h.volume).sum::<f32>();
        }
    }
    v
}

/// The Halo 3 group code `vehi`.
pub fn group() -> FourCc {
    FourCc::new("vehi").expect("fourcc")
}

#[cfg(test)]
#[path = "vehicles_tests.rs"]
mod tests;
