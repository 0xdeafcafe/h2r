//! Halo 3 player and AI bipeds as Halo 2 tags. Players also carry their
//! first-person hands and body and the first-person
//! weapon graphs (docs/games/h3/animation.md, "The Spartan").
//!
//! The first-person keys a weapon names are [`first_person_hands`],
//! [`first_person_body`] and [`first_person_graph`].

pub mod ai;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use h1_store::Refs;
use h3_map::biped::{Biped, DamageInformation, InstantResponse, ModelTarget};
use h3_map::resource::MapSet;
use h3_map::{FourCc, TagId as H3Id};
use h1_assets::models::h1 as h1m;
use map::FourCC;
use map::build::Block;
use tags::defs::{self, Defs, Record, Target, Val};
use tags::repo::{LooseTag, TagFormat, TagKey};

use crate::objects::{
    Collision, Header, ModelRefs, Object, Out, coll_root, h3_key, hlmt_root_edited, mode_out, read_collision,
    render_model,
};
use crate::structure::key;
use crate::{Result, animation, faces, invalid, model};

pub(crate) mod actor_colours;
pub use actor_colours::ActorColours;
pub mod actor_variants;
mod player_variants;

/// The Spartan's third-person render model.
pub const SPARTAN_MODEL: &str = "objects\\characters\\masterchief\\mp_masterchief\\mp_masterchief";
/// The first-person hands (and arms) model.
pub const SPARTAN_FP_HANDS: &str = "objects\\characters\\masterchief\\mp_masterchief\\fp\\fp";
/// The first-person body model.
pub const SPARTAN_FP_BODY: &str = "objects\\characters\\masterchief\\mp_masterchief\\fp_body\\fp_body";
/// The Spartan's third-person animation graph.
pub const SPARTAN_GRAPH: &str = "objects\\characters\\masterchief\\masterchief";
/// Where the first-person weapon graphs are: `<dir><kind>\fp_<weapon>\fp_<weapon>`.
pub const FIRST_PERSON_GRAPHS: &str = "objects\\characters\\masterchief\\fp\\weapons\\";

/// The stored key of the first-person hands model under `prefix`.
pub fn first_person_hands(prefix: &str) -> TagKey {
    key(prefix, FourCC(*b"mode"), SPARTAN_FP_HANDS)
}

/// The stored key of the first-person body model under `prefix`.
pub fn first_person_body(prefix: &str) -> TagKey {
    key(prefix, FourCC(*b"mode"), SPARTAN_FP_BODY)
}

/// The stored key of the first-person graph of a weapon, by the Halo 3
/// graph's path (`objects\characters\masterchief\fp\weapons\rifle\fp_battle_rifle\fp_battle_rifle`).
pub fn first_person_graph(prefix: &str, path: &str) -> TagKey {
    key(prefix, FourCC(*b"jmad"), path)
}

/// The graph `id` as a Halo 2 `jmad` under `prefix`, and what it loses. Its
/// sound references are stored through `sounds` ([`crate::arsenal::Sounds`]);
/// with none, its sound events are a named loss.
pub fn graph_out<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    sounds: Option<&mut crate::arsenal::Sounds<'_, R>>,
) -> Result<(Out, Vec<String>)> {
    let (out, lost, _, _) = graph_out_modes(set, id, prefix, sounds)?;
    Ok((out, lost))
}

/// [`graph_out`], the graph's mode labels (a vehicle's seats are checked
/// against them) and the object functions its object overlays name (a
/// vehicle carries them, `vehicle_functions`).
pub fn graph_out_modes<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    sounds: Option<&mut crate::arsenal::Sounds<'_, R>>,
) -> Result<(Out, Vec<String>, Vec<String>, Vec<String>)> {
    graph_for_model(set, id, prefix, sounds, None)
}

fn graph_for_model<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    mut sounds: Option<&mut crate::arsenal::Sounds<'_, R>>,
    ai_model: Option<&model::RenderModel>,
) -> Result<(Out, Vec<String>, Vec<String>, Vec<String>)> {
    let k = h3_key(&set.main, id, prefix)?;
    let mut g = animation::read(set, id)?;
    if let Some(m) = ai_model {
        check_ai_graph(m, &g)?;
    }
    add_face(set, id, &mut g);
    let mut refs = Refs::new();
    let mut ids = Vec::new();
    let mut why: BTreeMap<String, usize> = BTreeMap::new();
    for r in &g.sounds {
        let Some(sound) = r.sound else {
            ids.push(None);
            continue;
        };
        let stored = match sounds.as_mut() {
            Some(store) => store(set, sound),
            None => Err("no sound store given: Halo 3 animation sounds convert in the import".to_owned()),
        };
        match stored {
            Ok(key) => ids.push(Some(refs.id(&key))),
            Err(w) => {
                *why.entry(w).or_default() += 1;
                ids.push(None);
            }
        }
    }
    let (root, raw) = animation::convert_with(&g, &ids)?;
    let mut losses = g.losses.clone();
    losses.extend(unheard_sounds(&g, &ids, &why));
    let modes = g.modes.iter().map(|m| m.label.clone()).collect();
    let overlay_functions = g.overlay_functions();
    Ok((Out { key: k, root, raw, refs }, losses, modes, overlay_functions))
}

/// Gives the graph of somebody who can talk the clips Halo 2 moves his face
/// by. They are in a graph his stands on, and no mode names them.
fn add_face<R: Read + Seek>(set: &mut MapSet<R>, id: H3Id, g: &mut animation::Graph) {
    if !g.nodes.iter().any(|n| n.name == "head") {
        return;
    }
    match faces::read(set, id) {
        Ok(Some(face)) => {
            let sum = g.animations.iter().map(|a| a.node_list_checksum).find(|sum| *sum != 0);
            g.animations.extend(face.clips(&g.nodes, sum.unwrap_or(0)));
        }
        Ok(None) => {}
        Err(why) => g.losses.push(format!("his face does not move as he speaks: {why}")),
    }
}

/// The loss line for the sound events of `g` whose sound reference has no
/// stored sound (`ids[i]` of `g.sounds[i]` is `None`), with each reason
/// the sounds were not stored (`why`, a count each); none when every event
/// plays.
pub fn unheard_sounds(g: &animation::Graph, ids: &[Option<map::TagId>], why: &BTreeMap<String, usize>) -> Option<String> {
    let dropped = g
        .animations
        .iter()
        .flat_map(|a| &a.sound_events)
        .filter(|e| ids.get(e.index as usize).copied().flatten().is_none())
        .count();
    if dropped == 0 {
        return None;
    }
    let mut reasons: Vec<String> = why.iter().take(3).map(|(w, n)| format!("{n} x {w}")).collect();
    if why.len() > 3 {
        reasons.push(format!("and {} more reasons", why.len() - 3));
    }
    let reasons = if reasons.is_empty() { "the references name no sound".to_owned() } else { reasons.join("; ") };
    Some(format!("{dropped} sound events left out: their sounds are not stored ({reasons})"))
}

/// The render model `id` as a Halo 2 `mode`, skinned vertices kept.
fn model_tag<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    losses: &mut Vec<(TagKey, String)>,
    materials: &mut BTreeSet<TagKey>,
) -> Result<Out> {
    let (k, m) = render_model(set, id, prefix, losses)?;
    let (h1, extra) = model::to_halo1_skinned(&m, false)?;
    materials.extend(m.materials.iter().map(|x| x.key.clone()));
    mode_out(&m, k, &h1, &extra, false)
}

fn find<R: Read + Seek>(set: &MapSet<R>, group: &str, path: &str) -> Result<H3Id> {
    set.main
        .find_tag(path, FourCc::new(group).expect("fourcc"))
        .ok_or_else(|| invalid(format!("{path}.{group}: not in the map")))
}

/// The Halo 3 movement numbers of the Spartan's `bipd`, for the globals
/// sheet's movement table ([`crate::player_globals`]).
pub fn spartan_numbers<R: Read + Seek>(set: &mut MapSet<R>) -> Result<Biped> {
    let player = match set.main.header().map_type {
        h3_map::MapType::Campaign => CHIEF,
        _ => SPARTAN,
    };
    let bipd = find(set, "bipd", player.biped)?;
    Ok(h3_map::biped::read_biped(&mut set.main, bipd)?)
}

/// The Spartan's biped (`bipd`).
pub const SPARTAN_BIPED: &str = SPARTAN_MODEL;
/// The Halo 2 player biped whose `bipd` the Spartan's is written over
/// ([`spartan_biped`]).
pub const HALO2_PLAYER: &str = "objects\\characters\\masterchief\\masterchief_mp";
/// The player's HUD (`chdt`): the one with the shield, motion sensor and
/// grenade collections (V: Guardian's `ui\chud\spartan`, docs/games/h3/hud.md).
pub const SPARTAN_HUD: &str = "ui\\chud\\spartan";

/// Halo 3 `hlmt +0x7c`: the materials (`0x14` each): the collision
/// material's name at `+0`, its global material's name at `+0xc` (V: the
/// Spartan's `head` and `body`, both `hard_metal_thin_hum_masterchief`).
pub const H3_HLMT_MATERIALS: usize = 0x7c;
pub const H3_HLMT_MATERIAL: usize = 0x14;

/// What the converted `bipd` takes from its Halo 3 tags.
#[derive(Debug, Clone, PartialEq)]
pub struct BipedSource {
    pub key: TagKey,
    pub hlmt: TagKey,
    pub mode: TagKey,
    pub bounding_radius: f32,
    pub bounding_offset: [f32; 3],
    /// The render model's node names, in order.
    pub nodes: Vec<String>,
    /// The node carrying the head marker on rigs without a node named head.
    pub head_marker_node: Option<usize>,
    /// The render model's marker group names.
    pub markers: Vec<String>,
    /// The right and left hand markers named by the campaign biped.
    pub hand_markers: [Option<String>; 2],
    /// The HUD step's `nhdt` for the player's `chdt` ([`SPARTAN_HUD`],
    /// `arsenal::hud_key`), which the biped names in its HUD interfaces;
    /// `None` when the map has no such `chdt` (the template's HUD stays,
    /// a named loss).
    pub hud: Option<TagKey>,
    /// Halo 3's movement numbers ([`biped_numbers`]); `None` leaves the
    /// template's (a test's).
    pub numbers: Option<Biped>,
    /// H2 colour channels keyed by the source actor's model variants.
    /// Players and actors without named permutations keep their template.
    pub actor_colours: Option<ActorColours>,
    /// The Halo 2 global material names of the living and dead bodies
    /// (`living_global_material_name`, `dead_global_material_name`), the
    /// Halo 3 names resolved through the conversion's list; `None` keeps
    /// the template's (named in the losses).
    pub materials: (Option<String>, Option<String>),
    /// The converted `jpt!` each melee slot names: (Halo 2 `unit` field,
    /// key of the damage effect).
    pub melee: Vec<(&'static str, TagKey)>,
    /// The melee slots Halo 3 leaves empty (the multiplayer Spartan's
    /// `melee_damage`, `landing_melee_damage`, `flurry_melee_damage`),
    /// written empty over the template's: Halo 2's hit test `0xcf3d0` falls
    /// back to the unit's own `melee_damage` (`unit +0x164`) when the held
    /// weapon names no blow, so a Halo 2 player's left in place lets a
    /// vehicle's rider, whose weapon has none, melee for Halo 2's damage.
    pub melee_empty: Vec<&'static str>,
    /// The converted material effects (`foot`: footsteps, landings and
    /// jumps by surface) in place of the template's; `None` keeps the
    /// template's.
    pub foot: Option<TagKey>,
    /// What the biped floats on ([`crate::object_water`]), written into the
    /// extension's water area; `None` writes none.
    pub water: Option<crate::vehicles::Water>,
}

/// Where one Halo 3 player character's tags are, and the Halo
/// 2 player biped its `bipd` is written over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Player {
    pub biped: &'static str,
    pub fp_hands: &'static str,
    pub fp_body: &'static str,
    /// First-person animation folders exported by this player step.
    pub fp_graphs: &'static [&'static str],
    pub hud: &'static str,
    pub halo2_template: &'static str,
}

/// A unit's model and its Halo 2 behaviour template. Only a player
/// brings a HUD and first-person geometry into the conversion.
#[derive(Clone, Copy, Debug)]
pub enum Character<'a> {
    Player(&'a Player),
    /// A selectable body. Its host character already supplies the rank
    /// and behavior, so it does not require named Sierra variants.
    Sandbox(AiUnit),
    Actor { biped: &'a str, halo2_template: &'a str },
}

impl<'a> Character<'a> {
    pub fn biped(self) -> &'a str {
        match self {
            Self::Player(p) => p.biped,
            Self::Sandbox(unit) => unit.biped,
            Self::Actor { biped, .. } => biped,
        }
    }

    pub fn halo2_template(self) -> &'a str {
        match self {
            Self::Player(p) => p.halo2_template,
            Self::Sandbox(unit) => unit.halo2_template,
            Self::Actor { halo2_template, .. } => halo2_template,
        }
    }
}

const ELITE_ACTOR: Character<'static> = Character::Actor {
    biped: r"objects\characters\elite\elite",
    halo2_template: r"objects\characters\elite\elite",
};
const ARBITER_ACTOR: Character<'static> = Character::Actor {
    biped: r"objects\characters\dervish\dervish_ai",
    halo2_template: r"objects\characters\dervish\dervish",
};
const MARINE_ACTOR: Character<'static> = Character::Actor {
    biped: r"objects\characters\marine\marine",
    halo2_template: r"objects\characters\marine\marine",
};

const FEMALE_MARINE_ACTOR: Character<'static> = Character::Actor {
    biped: r"objects\characters\marine\marine_female\marine_female",
    halo2_template: r"objects\characters\marine\marine_female\marine_female",
};

/// The distinct units of the crater squads and their parent characters.
/// The AI Arbiter has a separate model tag, even though it shares meshes.
pub const CRATER_ACTORS: [Character<'static>; 4] = [
    MARINE_ACTOR,
    FEMALE_MARINE_ACTOR,
    ARBITER_ACTOR,
    ELITE_ACTOR,
];

/// Distinct units referenced by The Storm's first three encounter areas.
pub const STORM_ACTORS: [Character<'static>; 5] = [
    MARINE_ACTOR,
    FEMALE_MARINE_ACTOR,
    JUNGLE_ACTORS[0],
    JUNGLE_ACTORS[1],
    JACKAL_ACTOR,
];

/// Shared by the Storm and the infantry and sniper squads in Grunt Camp.
pub const JACKAL_ACTOR: Character<'static> = Character::Actor {
    biped: r"objects\characters\jackal\jackal",
    halo2_template: r"objects\characters\jackal\jackal",
};

/// The first Jungle Walk infantry and the Heavy Grunts piloting the
/// Phantoms. Keep these dependencies separate from the crater insertion.
pub const JUNGLE_ACTORS: [Character<'static>; 2] = [
    Character::Actor {
        biped: r"objects\characters\grunt\grunt",
        halo2_template: r"objects\characters\grunt\grunt",
    },
    Character::Actor {
        biped: r"objects\characters\brute\brute",
        halo2_template: r"objects\characters\brute\brute",
    },
];

/// Shared by The Covenant and the two Hunters dropped in The Ark.
pub const HUNTER_ACTOR: Character<'static> = Character::Actor {
    biped: r"objects\characters\hunter\hunter",
    halo2_template: r"objects\characters\hunter\hunter",
};

/// The Covenant's tower defenders and post-crash combat forms.
pub const TOWER_ACTORS: [Character<'static>; 10] = [
    FLOODGATE_ACTORS[0],
    FLOOD_HUMAN_ACTOR,
    FLOOD_BRUTE_ACTOR,
    SUMMIT_ACTORS[2],
    ELITE_ACTOR,
    HUNTER_ACTOR,
    Character::Actor {
        biped: r"objects\characters\bugger\bugger",
        halo2_template: r"objects\characters\bugger\bugger",
    },
    MARINE_ACTOR,
    JUNGLE_ACTORS[1],
    Character::Actor {
        biped: r"objects\characters\brute\brute_chieftain",
        halo2_template: r"objects\characters\brute\brute",
    },
];

/// Workertown's Arbiter, Marine and two Flood combat forms, plus the
/// Arbiter's parent Elite. Each source unit is read from Floodgate.
/// Halo 2's Flood Elite supplies the Brute's biped behaviour only.
pub const WORKERTOWN_ACTORS: [Character<'static>; 5] = [
    MARINE_ACTOR,
    ARBITER_ACTOR,
    ELITE_ACTOR,
    FLOOD_HUMAN_ACTOR,
    FLOOD_BRUTE_ACTOR,
];

const FLOOD_HUMAN_ACTOR: Character<'static> = Character::Actor {
    biped: r"objects\characters\floodcombat_human\floodcombat_human",
    halo2_template: r"objects\characters\floodcombat_human\floodcombat_human",
};
const FLOOD_BRUTE_ACTOR: Character<'static> = Character::Actor {
    biped: r"objects\characters\floodcombat_brute\floodcombat_brute",
    halo2_template: r"objects\characters\floodcombat_elite\floodcombat_elite",
};

/// Additional Floodgate units. Read all three from the current mission.
pub const FLOODGATE_ACTORS: [Character<'static>; 3] = [
    Character::Actor {
        biped: r"objects\characters\floodcarrier\floodcarrier",
        halo2_template: r"objects\characters\floodcarrier\floodcarrier",
    },
    SUMMIT_ACTORS[2],
    SUMMIT_ACTORS[3],
];

/// Halo's summit actors, exported from this mission's own units. The
/// shielded promotion uses the same biped as the unshielded Elite.
pub const SUMMIT_ACTORS: [Character<'static>; 4] = [
    FLOOD_HUMAN_ACTOR,
    FLOOD_BRUTE_ACTOR,
    Character::Actor {
        biped: r"objects\characters\floodcombat_elite\floodcombat_elite",
        halo2_template: r"objects\characters\floodcombat_elite\floodcombat_elite",
    },
    Character::Actor {
        biped: r"objects\characters\flood_stalker\flood_stalker",
        halo2_template: r"objects\characters\floodcombat_elite\floodcombat_elite",
    },
];

pub(crate) const MONITOR_BIPED: &str = r"objects\characters\monitor\monitor";
const JOHNSON_BOSS_BIPED: &str = r"objects\characters\marine\marine_johnson_boss";

/// Halo's control room. Johnson's parent and boss have separate biped
/// records, even though the source bipeds share the Marine model.
pub const CONTROL_ROOM_ACTORS: [Character<'static>; 5] = [
    MARINE_ACTOR,
    Character::Actor {
        biped: JOHNSON_BOSS_BIPED,
        halo2_template: r"objects\characters\marine\marine",
    },
    Character::Actor { biped: MONITOR_BIPED, halo2_template: MONITOR_BIPED },
    ELITE_ACTOR,
    ARBITER_ACTOR,
];

/// The bodies a mission may place by hand, outside any squad: the dead of a
/// battlefield, a cutscene's extras, the Monitor. Each needs a Halo 2 unit
/// of its own kind to be written over.
const PLACED_ACTORS: [Character<'static>; 7] = [
    MARINE_ACTOR,
    FEMALE_MARINE_ACTOR,
    JUNGLE_ACTORS[0],
    JUNGLE_ACTORS[1],
    JACKAL_ACTOR,
    ELITE_ACTOR,
    CONTROL_ROOM_ACTORS[2],
];

/// The units a mission places as `bodies` (their tag paths), each once.
/// One with no Halo 2 unit of its kind is left out: its placement names it.
pub fn placed_actors<'a>(bodies: impl IntoIterator<Item = &'a str>) -> Vec<Character<'static>> {
    let bodies: std::collections::BTreeSet<String> = bodies.into_iter().map(str::to_ascii_lowercase).collect();
    PLACED_ACTORS.into_iter().filter(|a| bodies.contains(a.biped())).collect()
}

/// The rest of the bodies the nine missions' characters wear, each over the
/// Halo 2 unit most like it. What only Halo 3's has is not there: the Jump
/// Pack Brute walks, and the pure forms keep the form they are placed in.
const MORE_ACTORS: [Character<'static>; 11] = [
    Character::Actor {
        biped: r"objects\characters\sentinel_aggressor\sentinel_aggressor",
        halo2_template: r"objects\characters\sentinel_aggressor\sentinel_aggressor",
    },
    Character::Actor {
        biped: r"objects\characters\sentinel_constructor\sentinel_constructor",
        halo2_template: r"objects\characters\sentinel_constructor\sentinel_constructor",
    },
    Character::Actor {
        biped: r"objects\characters\brute\brute_jumppack",
        halo2_template: r"objects\characters\brute\brute",
    },
    Character::Actor {
        biped: r"objects\characters\odst\odst",
        halo2_template: r"objects\characters\marine\marine",
    },
    Character::Actor {
        biped: r"objects\characters\civilians\worker\worker",
        halo2_template: r"objects\characters\marine\marine",
    },
    Character::Actor {
        biped: r"objects\characters\marine\crewman\crewman",
        halo2_template: r"objects\characters\marine\crewman\crewman",
    },
    Character::Actor {
        biped: r"objects\characters\miranda\miranda",
        halo2_template: r"objects\characters\miranda\miranda",
    },
    Character::Actor {
        biped: r"objects\characters\truth\truth",
        halo2_template: r"objects\characters\prophet\truth\prophet_truth",
    },
    Character::Actor {
        biped: r"objects\characters\cortana\cortana",
        halo2_template: r"objects\characters\cortana\cortana",
    },
    Character::Actor {
        biped: r"objects\characters\flood_tank\flood_tank",
        halo2_template: r"objects\characters\flood_juggernaut\flood_juggernaut",
    },
    Character::Actor {
        biped: r"objects\characters\flood_ranged\flood_ranged",
        halo2_template: r"objects\characters\floodcombat_elite\floodcombat_elite",
    },
];

/// The units among `bodies` (their tag paths) that an actor of any mission
/// is converted over, each once.
pub fn cast_actors<'a>(bodies: impl IntoIterator<Item = &'a str>) -> Vec<Character<'static>> {
    let mut bodies: std::collections::BTreeSet<String> = bodies.into_iter().map(str::to_ascii_lowercase).collect();
    let all = CRATER_ACTORS.into_iter().chain(JUNGLE_ACTORS).chain([JACKAL_ACTOR, HUNTER_ACTOR]).chain(TOWER_ACTORS)
        .chain(WORKERTOWN_ACTORS).chain(FLOODGATE_ACTORS).chain(SUMMIT_ACTORS).chain(CONTROL_ROOM_ACTORS)
        .chain(PLACED_ACTORS).chain(MORE_ACTORS);
    all.filter(|a| bodies.remove(a.biped())).collect()
}

/// Additional Workertown Marine biped for the second encounter. The
/// sergeant uses the same biped as the initial Marines.
pub const WORKERTOWN_REINFORCEMENTS: [Character<'static>; 1] = [FEMALE_MARINE_ACTOR];

/// The Spartan.
pub const SPARTAN: Player = Player {
    biped: SPARTAN_BIPED,
    fp_hands: SPARTAN_FP_HANDS,
    fp_body: SPARTAN_FP_BODY,
    fp_graphs: &[FIRST_PERSON_GRAPHS],
    hud: SPARTAN_HUD,
    halo2_template: HALO2_PLAYER,
};

/// The solo player, with the campaign's own biped, hands and body.
pub const CHIEF: Player = Player {
    biped: r"objects\characters\masterchief\masterchief",
    fp_hands: r"objects\characters\masterchief\fp\fp",
    fp_body: r"objects\characters\masterchief\fp_body\fp_body",
    // Campaign has one player export. Its first-person slots also name
    // Arbiter graphs, independently of the AI Arbiter's third-person rig.
    fp_graphs: &[FIRST_PERSON_GRAPHS, ELITE_FIRST_PERSON_GRAPHS],
    halo2_template: r"objects\characters\masterchief\masterchief",
    ..SPARTAN
};

/// The Arbiter's player body in a co-op campaign seat: the player biped
/// `dervish`, not the AI Arbiter's `dervish_ai`.
pub const ARBITER_SEAT_BIPED: &str = r"objects\characters\dervish\dervish";

/// The body a retail Halo 3 co-op seat plays, as its biped tag path under the
/// import prefix: seat 0 the Chief, seat 1 the Arbiter, seats 2 and 3 the
/// Elites (N'tho and Usze). A seat past the fourth plays an Elite.
pub fn h3_coop_seat_body(seat: usize) -> &'static str {
    match seat {
        0 => CHIEF.biped,
        1 => ARBITER_SEAT_BIPED,
        _ => ELITE.biped,
    }
}

/// The tag key a seat's biped has in the store and so in the loaded map's
/// tag names: its path under the Halo 3 import prefix.
pub fn h3_coop_seat_key(seat: usize) -> String {
    format!("{}{}", h1_store::key::Game::Halo3.prefix(), h3_coop_seat_body(seat))
}

/// The role a start's `campaign_player_type` (0 Chief, 1 Arbiter, 4 Elite)
/// plays; `None` for any other value.
pub fn coop_seat_role(player_type: u16) -> Option<&'static str> {
    match player_type {
        0 => Some("chief"),
        1 => Some("arbiter"),
        4 => Some("elite"),
        _ => None,
    }
}

/// The multiplayer Elite (V: every multiplayer map on the disc holds
/// these, cargo xtask probe h3-sandbox-inventory): `mp_elite`, its hands and body
/// models, the first-person graphs under the Arbiter's (`dervish`) folder,
/// the `elite` HUD; written over Halo 2's `elite_mp`.
pub const ELITE: Player = Player {
    biped: "objects\\characters\\elite\\mp_elite\\mp_elite",
    fp_hands: "objects\\characters\\elite\\mp_elite\\fp\\fp",
    fp_body: "objects\\characters\\elite\\mp_elite\\fp_body\\fp_body",
    fp_graphs: &[ELITE_FIRST_PERSON_GRAPHS],
    hud: "ui\\chud\\elite",
    halo2_template: "objects\\characters\\elite\\elite_mp",
};

/// What a unit shows while camouflaged, shot at through its shield,
/// overshielded, or while its shield falls and recharges: Halo 2 draws all of
/// it from the unit's `hlmt` (`active_camo_shader`, the camouflage shader, and the
/// damage information's shield and overshield shaders and effects). Halo 3
/// holds the same looks in shaders and effects of its own that do not convert
/// to Halo 2's passes, so a converted player's `hlmt` names Halo 2's own for
/// the same character (V: the retail `masterchief_mp` and `elite_mp` models
/// name exactly these).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShieldLooks {
    /// `hlmt +0x94`: the shader the unit is drawn with while camouflaged.
    pub camo: &'static str,
    /// The shield's hit shader in first person and in third.
    pub hit_fp: &'static str,
    pub hit: &'static str,
    /// The overshield's shader in first person and in third.
    pub over_fp: &'static str,
    pub over: &'static str,
    /// The effects for a damaged shield (the Spartan's has none), a
    /// depleted one and a recharging one.
    pub damaged_effect: Option<&'static str>,
    pub depleted_effect: &'static str,
    pub recharging_effect: &'static str,
}

/// The Spartan's looks: Halo 2's `masterchief_mp` ones (the retail shader
/// names carry the typo `materchief`).
pub const SPARTAN_LOOKS: ShieldLooks = ShieldLooks {
    camo: "objects\\characters\\masterchief\\shaders\\active_camo",
    hit_fp: "objects\\characters\\masterchief\\shaders\\materchief_plasma_shield_fp",
    hit: "objects\\characters\\masterchief\\shaders\\materchief_plasma_shield",
    over_fp: "objects\\characters\\masterchief\\shaders\\materchief_overshield_fp",
    over: "objects\\characters\\masterchief\\shaders\\materchief_overshield",
    damaged_effect: None,
    depleted_effect: "effects\\objects\\characters\\masterchief\\masterchief_shield_depletion",
    recharging_effect: "effects\\objects\\characters\\masterchief\\shield_recharge",
};

/// The Elite's looks: Halo 2's `elite_mp` ones.
pub const ELITE_LOOKS: ShieldLooks = ShieldLooks {
    camo: "objects\\characters\\elite\\shaders\\active_camo",
    hit_fp: "objects\\characters\\elite\\shaders\\elite_plasma_shield_fp",
    hit: "objects\\characters\\elite\\shaders\\elite_plasma_shield",
    over_fp: "objects\\characters\\elite\\shaders\\elite_overshield_fp",
    over: "objects\\characters\\elite\\shaders\\elite_overshield",
    damaged_effect: Some("effects\\objects\\characters\\elite\\shield_damaged"),
    depleted_effect: "effects\\objects\\characters\\elite\\elite_shield_depletion",
    recharging_effect: "effects\\objects\\characters\\elite\\shield_recharge",
};

/// The looks of player `p`, by the Halo 2 biped it is written over.
pub fn shield_looks(p: &Player) -> Option<&'static ShieldLooks> {
    if p.halo2_template == SPARTAN.halo2_template || p.halo2_template == CHIEF.halo2_template {
        Some(&SPARTAN_LOOKS)
    } else if p.halo2_template == ELITE.halo2_template {
        Some(&ELITE_LOOKS)
    } else {
        None
    }
}

/// Writes `looks` into the `hlmt` record `r`: the camouflage shader and,
/// when the damage information is written (`damage`), the shield and
/// overshield shaders and the shield effects, all Halo 2's retail tags.
pub fn apply_shield_looks(r: &mut Record, refs: &mut Refs, looks: &ShieldLooks, damage: bool) -> Result<()> {
    let mut put = |r: &mut Record, path: &str, group: &[u8; 4], tag: &str| {
        let id = refs.id(&TagKey::new(FourCC(*group), tag.to_owned()));
        r.set(path, Val::tag(FourCC(*group), id)).map_err(|e| invalid(format!("hlmt {path}: {e}")))
    };
    put(r, "active_camo_shader", b"shad", looks.camo)?;
    if damage {
        let at = "new_damage_info[0]";
        put(r, &format!("{at}.shield_damaged_first_person_shader"), b"shad", looks.hit_fp)?;
        put(r, &format!("{at}.shield_damaged_shader"), b"shad", looks.hit)?;
        put(r, &format!("{at}.overshield_first_person_shader"), b"shad", looks.over_fp)?;
        put(r, &format!("{at}.overshield_shader"), b"shad", looks.over)?;
        if let Some(e) = looks.damaged_effect {
            put(r, &format!("{at}.shield_damaged_effect"), b"effe", e)?;
        }
        put(r, &format!("{at}.shield_depleted_effect"), b"effe", looks.depleted_effect)?;
        put(r, &format!("{at}.shield_recharging_effect"), b"effe", looks.recharging_effect)?;
    }
    Ok(())
}

/// Where the Elite's first-person weapon graphs are.
pub const ELITE_FIRST_PERSON_GRAPHS: &str = "objects\\characters\\dervish\\fp\\weapons\\";

/// A converted character, its tags and what its `bipd` takes.
#[derive(Debug, Clone)]
pub struct Spartan {
    pub object: Object,
    pub biped: BipedSource,
}

fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(b[o..o + 4].try_into().expect("4 bytes"))
}

/// Each collision material's global material and its element of `halo2`
/// (the conversion's list, `crate::materials::index`: Halo 3's own, ported,
/// else its Halo 2 alias), by the Halo 3 `hlmt`'s material table (`table`:
/// collision material, global material), or the names that have none.
pub fn collision_globals(
    names: &[String],
    table: &[(String, String)],
    halo2: &[String],
) -> std::result::Result<Vec<(String, i16)>, String> {
    let mut out = Vec::new();
    let mut missing = Vec::new();
    for n in names {
        let global = table.iter().find(|(m, _)| m == n).map_or(n.as_str(), |(_, g)| g.as_str());
        match crate::materials::index(global, halo2) {
            Some(i) => out.push((halo2[i as usize].clone(), i)),
            None => missing.push(format!("{n:?} ({global:?})")),
        }
    }
    if missing.is_empty() { Ok(out) } else { Err(missing.join(", ")) }
}

/// The Halo 3 `hlmt`'s material table: (collision material, global
/// material) names.
pub fn hlmt_materials<R: Read + Seek>(set: &mut MapSet<R>, hlmt: H3Id) -> Result<Vec<(String, String)>> {
    let bytes = set.main.read_tag(hlmt)?;
    if bytes.len() < H3_HLMT_MATERIALS + 8 {
        return Err(invalid("the hlmt ends before its materials"));
    }
    let n = be32(&bytes, H3_HLMT_MATERIALS) as usize;
    if n == 0 {
        return Ok(Vec::new());
    }
    let addr = be32(&bytes, H3_HLMT_MATERIALS + 4);
    let e = set.main.read_tag_addr(addr, n * H3_HLMT_MATERIAL)?;
    let m = &set.main;
    let name = |id: u32| m.string_id(id).unwrap_or("").to_owned();
    Ok((0..n)
        .map(|k| (name(be32(&e, k * H3_HLMT_MATERIAL)), name(be32(&e, k * H3_HLMT_MATERIAL + 0xc))))
        .collect())
}

/// A biped's Halo 2 physics model from its converted collision: one rigid
/// body per model node whose collision BSPs (each region's first
/// permutation) have solid cells, the cells in that node's space, joined
/// as a ragdoll (`h1_objects::convert::biped_ragdoll`) with retail's biped
/// body words (`h1_objects::rebuild::BIPED_BODY`), as the Halo 1 import
/// builds a biped's. Over `h1_objects::physics::MAX_PIECES` cells in all,
/// each body keeps one enclosing piece. The second value says what it
/// built.
pub fn biped_physics(c: &Collision, h1: &h1m::Model) -> Result<(Block, String)> {
    character_physics(c, h1, false)
}

/// The most nodes of a body that is whole with one or two solid parts: the
/// Constructor has five nodes and two. A humanoid has over fifty.
const SMALL_MACHINE_NODES: usize = 8;

// A floating Monitor has a single rigid shell. Keep the articulated
// minimum for humanoids so a partially decoded model is still rejected.
fn character_physics(c: &Collision, h1: &h1m::Model, shell: bool) -> Result<(Block, String)> {
    use h1_objects::physics::{self as cells, MAX_PIECES};
    let mut by_node: BTreeMap<usize, Vec<cells::Hull>> = BTreeMap::new();
    for g in &c.regions {
        let Some((_, bsps)) = g.permutations.first() else { continue };
        for (node, bsp) in bsps {
            let found = cells::solid_cells(bsp);
            if found.is_empty() {
                continue;
            }
            let by_name = c.nodes.get(*node as usize).and_then(|n| h1.nodes.iter().position(|m| m.name == n.0));
            let by_index = (*node >= 0 && (*node as usize) < h1.nodes.len()).then_some(*node as usize);
            let at = by_name.or(by_index).ok_or_else(|| invalid(format!("collision node {node} has no model node")))?;
            by_node.entry(at).or_default().extend(found);
        }
    }
    if shell {
        if by_node.len() != 1 {
            return Err(invalid(format!("expected one rigid shell, got {} solid nodes", by_node.len())));
        }
    } else if by_node.is_empty() || (by_node.len() < 3 && h1.nodes.len() > SMALL_MACHINE_NODES) {
        return Err(invalid(format!("{} collision nodes with solid cells: too few for a ragdoll", by_node.len())));
    }
    let total: usize = by_node.values().map(Vec::len).sum();
    let bodies: Vec<h1_objects::rebuild::Body> = by_node
        .into_iter()
        .map(|(node, found)| {
            let pieces = if total > MAX_PIECES { cells::enclosing(&found).map_or(found, |h| vec![h]) } else { found };
            let mass = pieces.iter().map(|h| h.volume).sum::<f32>() * h1_objects::convert::DENSITY;
            h1_objects::rebuild::Body { node: node as i16, pieces, mass }
        })
        .collect();
    let nodes: Vec<h1_objects::rebuild::PhysNode> = h1
        .nodes
        .iter()
        .map(|n| h1_objects::rebuild::PhysNode {
            name: n.name.clone(),
            parent: n.parent,
            next_sibling: n.next_sibling,
            first_child: n.first_child,
        })
        .collect();
    let joints = if shell {
        Vec::new()
    } else {
        h1_objects::convert::biped_ragdoll(&h1.nodes, &bodies)
    };
    let pieces: usize = bodies.iter().map(|b| b.pieces.len()).sum();
    let how = if shell {
        format!("built from the collision: one rigid shell, {pieces} convex pieces")
    } else {
        format!(
            "built from the collision: {} rigid bodies, {pieces} convex pieces{}, ragdoll of {} constraints",
            bodies.len(),
            if total > MAX_PIECES { " (one enclosing piece a body)" } else { "" },
            joints.len()
        )
    };
    let root = h1_objects::rebuild::physics_model(&bodies, &nodes, h1_objects::rebuild::BIPED_BODY, &joints)
        .map_err(|e| invalid(format!("phmo: {e}")))?;
    Ok((root, how))
}

/// The retail disc fixture containing all seven campaign roles. Production
/// imports locate these by biped path in the disc index.
pub const AI_MAP: &str = "020_base";

/// A campaign biped and the same role's Halo 2 unit template. These
/// paths are relative to their respective games, without a store prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AiUnit {
    pub role: &'static str,
    pub biped: &'static str,
    pub halo2_template: &'static str,
}

/// The two discs use the same biped paths for these roles. The Elite is
/// already imported by the multiplayer step (see [`ELITE`]).
pub const AI_UNITS: &[AiUnit] = &[
    AiUnit::shared("grunt", r"objects\characters\grunt\grunt"),
    AiUnit::shared("jackal", r"objects\characters\jackal\jackal"),
    AiUnit::shared("hunter", r"objects\characters\hunter\hunter"),
    AiUnit::shared("marine", r"objects\characters\marine\marine"),
    AiUnit::shared("crewman", r"objects\characters\marine\crewman\crewman"),
    AiUnit::shared("brute", r"objects\characters\brute\brute"),
    AiUnit::shared("bugger", r"objects\characters\bugger\bugger"),
];

impl AiUnit {
    pub fn actor(&self) -> Character<'static> {
        Character::Sandbox(*self)
    }

    const fn shared(role: &'static str, path: &'static str) -> Self {
        Self { role, biped: path, halo2_template: path }
    }
}

/// Halo 2 reads the converted animation channels in skeleton order. Check
/// both the rig and a usable idle after inherited clips have been resolved.
/// The Hunter uses the any-mode idle instead of a combat weapon class.
pub(crate) fn check_ai_graph(m: &model::RenderModel, g: &animation::Graph) -> Result<()> {
    if m.nodes.is_empty() || m.nodes.len() != g.nodes.len()
        || !m.nodes.iter().zip(&g.nodes).all(|(a, b)| a.name == b.name && a.parent == b.parent)
    {
        return Err(invalid(format!("{}: skeleton does not match {}", m.path, g.path)));
    }
    let idle = g.modes.iter()
        .filter(|mode| matches!(mode.label.as_str(), "combat" | "any"))
        .flat_map(|mode| &mode.classes)
        .flat_map(|class| &class.types)
        .flat_map(|ty| &ty.actions)
        .filter(|a| a.label == "idle" && a.graph == -1)
        .filter_map(|a| g.animations.get(a.animation as usize))
        .any(|a| {
            // Unsupported morph clips are encoded as a channel-free rest
            // pose. Such an entry cannot stand in for a working idle.
            a.clip.static_stream.iter().chain(&a.clip.animated_stream)
                .any(|s| s.channels.iter().any(|nodes| !nodes.is_empty()))
        });
    if !idle {
        return Err(invalid(format!("{}: no resolved combat or any-mode idle for {}", g.path, m.path)));
    }
    Ok(())
}

/// Convert a campaign character with its own skinned model, collision,
/// ragdoll and graph. The caller writes [`spartan_biped`] over the role's
/// Halo 2 template. No player HUD, arms or first-person graphs are needed.
pub fn convert_ai_with<R: Read + Seek>(
    set: &mut MapSet<R>,
    prefix: &str,
    halo2: &[String],
    unit: &AiUnit,
    sounds: Option<&mut crate::arsenal::Sounds<'_, R>>,
    particles: Option<&[h1_objects::particles::ParticleShader]>,
) -> Result<Spartan> {
    convert_character(set, prefix, halo2, unit.actor(), sounds, particles)
}

/// The Spartan: its models (third person, first-person hands and body),
/// its `hlmt`, `coll` and `phmo`, its graph and every first-person weapon
/// graph of the map, and what its `bipd` takes ([`spartan_biped`] writes
/// it over Halo 2's player biped). `halo2` are Halo 2's global material
/// names. The object's key is the `bipd`'s. A first-person graph that does
/// not convert is a loss under its key; the rest is an error.
pub fn convert_spartan<R: Read + Seek>(set: &mut MapSet<R>, prefix: &str, halo2: &[String]) -> Result<Spartan> {
    convert_player(set, prefix, halo2, &SPARTAN)
}

/// [`convert_spartan`] for any multiplayer player character `p` (the
/// Spartan, the Elite): the same chain from its own tags.
pub fn convert_player<R: Read + Seek>(set: &mut MapSet<R>, prefix: &str, halo2: &[String], p: &Player) -> Result<Spartan> {
    convert_player_with(set, prefix, halo2, p, None, None)
}

/// [`convert_player`], storing each sound the biped's material effects
/// (footsteps, landings) name through `sounds` ([`crate::arsenal::Sounds`]);
/// with none, the sounds are named losses and the effects convert alone.
pub fn convert_player_with<R: Read + Seek>(
    set: &mut MapSet<R>,
    prefix: &str,
    halo2: &[String],
    p: &Player,
    sounds: Option<&mut crate::arsenal::Sounds<'_, R>>,
    particles: Option<&[h1_objects::particles::ParticleShader]>,
) -> Result<Spartan> {
    convert_character(set, prefix, halo2, Character::Player(p), sounds, particles)
}

/// The common world model, collision, graph, material and physics conversion
/// for a player or a campaign actor.
pub fn convert_character<R: Read + Seek>(
    set: &mut MapSet<R>,
    prefix: &str,
    halo2: &[String],
    character: Character<'_>,
    mut sounds: Option<&mut crate::arsenal::Sounds<'_, R>>,
    particles: Option<&[h1_objects::particles::ParticleShader]>,
) -> Result<Spartan> {
    let mut losses = Vec::new();
    let mut materials = BTreeSet::new();
    let mut tags = Vec::new();

    let bipd = find(set, "bipd", character.biped())?;
    let bipd_key = h3_key(&set.main, bipd, prefix)?;
    let what = bipd_key.to_string();
    let h = Header::read(&set.main.read_tag(bipd)?, &what)?;
    let hlmt = h.model.ok_or_else(|| invalid(format!("{what}: no model (hlmt)")))?;
    let hlmt_key = h3_key(&set.main, hlmt, prefix)?;
    let source_hlmt = set.main.read_tag(hlmt)?;
    let refs3 = ModelRefs::read(&source_hlmt, &hlmt_key.to_string())?;
    let render = refs3.render.ok_or_else(|| invalid(format!("{hlmt_key}: no render model")))?;
    let coll = refs3.collision.ok_or_else(|| invalid(format!("{hlmt_key}: no collision model")))?;
    let graph = refs3.animation.ok_or_else(|| invalid(format!("{hlmt_key}: no animation graph")))?;
    if let Some(p) = refs3.physics {
        let k = h3_key(&set.main, p, prefix)?;
        losses.push((k, "Halo 3's physics model is not read: the biped's is built from its collision (by design: the biped dies and ragdolls on Halo 2's physics model, which Halo 2 builds from the collision model's regions; Halo 3's rigid bodies and joints are not a Halo 2 ragdoll)".to_owned()));
    }

    let actor = (!matches!(character, Character::Player(_))).then_some(hlmt);
    let (mode_key, m) = crate::objects::render_model_with_attachments(set, render, prefix, &mut losses, actor)?;
    let (h1, extra) = model::to_halo1_skinned(&m, false)?;
    materials.extend(m.materials.iter().map(|x| x.key.clone()));

    // Halo 3's numbers: the biped part and character physics, the damage
    // effects its melee slots name, the materials of its bodies.
    let numbers = h3_map::biped::read_biped(&mut set.main, bipd)?;
    let mut melee = Vec::new();
    let mut melee_empty = Vec::new();
    let mut named = Vec::new();
    for (h2, h3, id) in [
        ("unit.melee_damage", "melee_damage", numbers.melee_damage),
        ("unit.boarding_melee_damage", "boarding_melee_damage", numbers.boarding_melee_damage),
        ("unit.landing_melee_damage", "landing_melee_damage", numbers.landing_melee_damage),
        ("unit.flurry_melee_damage", "flurry_melee_damage", numbers.flurry_melee_damage),
    ] {
        if id.is_none() {
            melee_empty.push(h2);
        } else {
            named.push((h2, h3, id));
        }
    }
    if !numbers.eviction_melee_damage.is_none() {
        losses.push((bipd_key.clone(), "eviction_melee_damage: Halo 2's unit has no such slot".to_owned()));
    }
    let refs: Vec<(FourCc, H3Id)> = named.iter().map(|(_, _, id)| (FourCc::new("jpt!").expect("fourcc"), *id)).collect();
    let damage = crate::arsenal::convert_refs(set, prefix, halo2, None, &bipd_key, &refs, particles);
    losses.extend(damage.losses);
    materials.extend(damage.materials);
    for ((h2, h3, _), k) in named.iter().zip(&damage.keys) {
        match k {
            Some(k) => melee.push((*h2, k.clone())),
            None => losses.push((bipd_key.clone(), format!("{h3}: its damage effect did not convert; the template's value stays"))),
        }
    }
    tags.extend(damage.tags);
    // The biped's material effects (`foot`): its footsteps, landings and
    // jumps by surface, Halo 3's in place of the template's.
    let mut foot = None;
    let root = set.main.read_typed(bipd)?.root;
    match crate::arsenal::reference(&root, "material_effects", "foot") {
        Ok(Some(f)) => {
            let c = crate::arsenal::convert_refs(set, prefix, halo2, sounds.as_deref_mut(), &bipd_key, &[(FourCc::new("foot").expect("fourcc"), f)], particles);
            losses.extend(c.losses);
            materials.extend(c.materials);
            tags.extend(c.tags);
            foot = c.keys.into_iter().next().flatten();
        }
        Ok(None) => {}
        Err(e) => losses.push((bipd_key.clone(), format!("material_effects: not a foot tag, the template's effects stand: {e}"))),
    }
    let mut body_material = |id: u32, what: &str| -> Option<String> {
        let name = set.main.string_id(id).unwrap_or("").to_owned();
        match crate::materials::index(&name, halo2) {
            Some(i) => Some(halo2[i as usize].clone()),
            None => {
                losses.push((bipd_key.clone(), format!("{what}: global material {name:?} is in no list; the template's value stays")));
                None
            }
        }
    };
    let materials_of = (
        body_material(numbers.living_global_material_name, "living_global_material_name"),
        body_material(numbers.dead_global_material_name, "dead_global_material_name"),
    );
    // What it floats on: the class of its header, the model's physics body
    // or the cube of its bounding sphere ([`crate::object_water`]).
    let class = crate::object_water::class_of(&set.main.read_tag(bipd)?);
    let (water, why) = crate::object_water::water(set, class, true, refs3.physics, h.bounding_radius, h.bounding_offset);
    losses.extend(why.into_iter().map(|w| (bipd_key.clone(), format!("no buoyancy or a fallback: {w}"))));
    let source = BipedSource {
        water,
        key: bipd_key.clone(),
        hlmt: hlmt_key.clone(),
        mode: mode_key.clone(),
        bounding_radius: h.bounding_radius,
        bounding_offset: h.bounding_offset,
        nodes: m.nodes.iter().map(|n| n.name.clone()).collect(),
        // The Hunter attaches its head marker to headextend.
        head_marker_node: m.markers.iter().find(|g| g.name == "head")
            .and_then(|g| g.markers.first())
            .and_then(|marker| usize::try_from(marker.node).ok())
            .filter(|&i| i < m.nodes.len()),
        markers: m.markers.iter().map(|g| g.name.clone()).collect(),
        // A Halo 2 Brute can name right_hand_brute. Its Halo 3 rig
        // names right_hand. The Drone intentionally reverses the hands.
        hand_markers: ["right_hand_node", "left_hand_node"].map(|field| {
            if matches!(character, Character::Player(_)) {
                return None;
            }
            let id = root.int(field)? as u32;
            let name = set.main.string_id(id)?;
            m.markers.iter().any(|g| g.name == name && !g.markers.is_empty()).then(|| name.to_owned())
        }),
        hud: match character {
            Character::Actor { .. } | Character::Sandbox(_) => None,
            Character::Player(p) => match find(set, "chdt", p.hud) {
                Ok(id) => Some(crate::arsenal::hud_key(&set.main, id, prefix)?),
                Err(e) => {
                    losses.push((bipd_key.clone(), format!("HUD: Halo 2's player's kept: {e}")));
                    None
                }
            },
        },
        numbers: Some(numbers),
        actor_colours: match character {
            Character::Player(_) => None,
            Character::Actor { .. } | Character::Sandbox(_) => {
                actor_colours::read(&root, |id| set.main.string_id(id).map(str::to_owned))?
            }
        },
        materials: materials_of,
        melee,
        melee_empty,
        foot,
    };
    tags.push(mode_out(&m, mode_key.clone(), &h1, &extra, false)?);

    let coll_key = h3_key(&set.main, coll, prefix)?;
    let col = read_collision(&mut set.main, coll)?;
    let table = hlmt_materials(set, hlmt)?;
    let globals = collision_globals(&col.materials, &table, halo2)
        .map_err(|names| invalid(format!("{coll_key}: collision materials with no global material: {names}")))?;
    if col.dropped.slip + col.dropped.plane_negated > 0 {
        losses.push((
            coll_key.clone(),
            format!(
                "surface flags Halo 2 has no field for: slip on {}, plane negated on {}",
                col.dropped.slip, col.dropped.plane_negated
            ),
        ));
    }
    let (phmo_root, how) = character_physics(&col, &h1, character.biped() == MONITOR_BIPED)
        .map_err(|e| invalid(format!("{what}: {e}")))?;
    losses.push((coll_key.clone(), format!("{what}: physics model {how}")));
    let phmo_key = TagKey::new(FourCC(*b"phmo"), coll_key.path.clone());

    let (graph_tag, lost, _, _) = graph_for_model(
        set, graph, prefix, sounds.as_deref_mut(), match character {
            Character::Player(p) if p == &ELITE => Some(&m),
            Character::Sandbox(_) => Some(&m),
            _ => None,
        },
    )?;
    let graph_key = graph_tag.key.clone();
    losses.extend(lost.into_iter().map(|l| (graph_key.clone(), l)));

    let mut hlmt_refs = Refs::new();
    let mode_id = hlmt_refs.id(&mode_key);
    let coll_id = hlmt_refs.id(&coll_key);
    let phmo_id = hlmt_refs.id(&phmo_key);
    let graph_id = hlmt_refs.id(&graph_key);
    let info = h3_map::biped::read_damage_information(&mut set.main, hlmt)?;
    let section_names: Vec<String> = info.as_ref().map_or_else(Vec::new, |i| {
        i.sections.iter().map(|x| set.main.string_id(x.name).unwrap_or("").to_owned()).collect()
    });
    let damage_materials = match &info {
        Some(i) => {
            let m = &set.main;
            DamageMaterials::of(i, &|sid| m.string_id(sid).unwrap_or("").to_owned(), halo2)?
        }
        None => DamageMaterials::default(),
    };
    let targets = h3_map::biped::read_model_targets(&mut set.main, hlmt)?;
    let target_markers: Vec<String> = targets.iter().map(|t| set.main.string_id(t.marker).unwrap_or("").to_owned()).collect();
    let model_markers: Vec<String> = m.markers.iter().map(|g| g.name.clone()).collect();
    let mut damage_losses = Vec::new();
    let variants = match character {
        Character::Player(p) => player_variants::convert(p, &h1)?,
        Character::Actor { .. } | Character::Sandbox(_) => {
            match actor_variants::convert(&mut set.main, hlmt, &h1) {
                Ok((variants, issues)) => {
                    losses.extend(issues.into_iter().map(|why| (hlmt_key.clone(), why)));
                    variants
                }
                Err(e @ crate::Error::Unsupported(_)) if matches!(character, Character::Sandbox(_)) => {
                    losses.push((hlmt_key.clone(), format!("sandbox body uses the default variant: {e}")));
                    Vec::new()
                }
                Err(e) => return Err(e),
            }
        }
    };
    let hlmt_root = hlmt_root_edited(
        &h1,
        mode_id,
        Some((coll_id, &col, globals.as_slice())),
        Some(phmo_id),
        Some(graph_id),
        &[],
        &mut |r| {
            if !variants.is_empty() {
                r.set("variants", Val::Block(variants.clone())).map_err(|e| invalid(format!("{hlmt_key} variants: {e}")))?;
            }
            crate::objects::shadow_lod(r, &source_hlmt, &hlmt_key)?;
            if let Some(i) = &info {
                damage_losses = damage_information(r, i, &section_names, &damage_materials, &|sid| set.main.string_id(sid).unwrap_or("").to_owned())?;
            }
            damage_losses.extend(model_targets(r, &targets, &target_markers, &model_markers, section_names.len())?);
            let looks = match character {
                Character::Player(p) => shield_looks(p),
                Character::Actor { halo2_template: r"objects\characters\dervish\dervish" | r"objects\characters\elite\elite", .. } => Some(&ELITE_LOOKS),
                Character::Actor { .. } | Character::Sandbox(_) => None,
            };
            if let Some(looks) = looks {
                apply_shield_looks(r, &mut hlmt_refs, looks, info.is_some())?;
            }
            Ok(())
        },
    )?;
    if info.is_none() {
        damage_losses.push("no damage information: Halo 3 damage and shields have nothing to read".to_owned());
    }
    losses.extend(damage_losses.into_iter().map(|l| (hlmt_key.clone(), l)));
    tags.push(Out { key: hlmt_key, root: hlmt_root, raw: Vec::new(), refs: hlmt_refs });
    tags.push(Out { key: coll_key, root: coll_root(&col, false), raw: Vec::new(), refs: Refs::new() });
    tags.push(Out { key: phmo_key, root: phmo_root, raw: Vec::new(), refs: Refs::new() });
    tags.push(graph_tag);

    if let Character::Player(p) = character {
        for path in [p.fp_hands, p.fp_body] {
            let id = find(set, "mode", path)?;
            tags.push(model_tag(set, id, prefix, &mut losses, &mut materials)?);
        }
        let jmad = FourCc::new("jmad").expect("fourcc");
        let first_person: Vec<H3Id> = set
            .main
            .tags_of_group(jmad)
            .into_iter()
            .filter(|&id| set.main.tag_name(id).is_some_and(|n| p.fp_graphs.iter().any(|&folder| n.starts_with(folder))))
            .collect();
        for id in first_person {
            let k = h3_key(&set.main, id, prefix)?;
            match graph_out(set, id, prefix, sounds.as_deref_mut()) {
                Ok((out, lost)) => {
                    losses.extend(lost.into_iter().map(|l| (k.clone(), l)));
                    tags.push(out);
                }
                Err(e) => losses.push((k, format!("not converted: {e}"))),
            }
        }
    }
    let object = Object { key: source.key.clone(), tags, materials, losses };
    Ok(Spartan { object, biped: source })
}

/// The node-index fields of a Halo 2 `bipd` and the Spartan node each
/// names (`h1_objects::rebuild::BIPED_NODES`' fields; V: the Spartan
/// model's `pelvis` and `head`).
pub const BIPED_NODES: [(&str, &str); 3] =
    [("physics_control_node_index", "pelvis"), ("pelvis_node_index", "pelvis"), ("head_node_index", "head")];

/// The marker-name fields of a Halo 2 unit (`h1_objects::rebuild::UNIT_MARKERS`).
pub const UNIT_MARKERS: [&str; 3] = ["unit.camera_marker_name", "unit.right_hand_node", "unit.left_hand_node"];

/// A converted `bipd` uses Halo 2's matching player or AI biped `template`
/// from the store with the Halo 3 model chain
/// (`hlmt`, its `mode` the one predicted resource), bounding sphere and
/// node indices, and Halo 3's numbers ([`biped_numbers`]: the retail
/// fields and the `h3` extension; the tag is written in Halo 3's format, so
/// it carries the `bipd·h3` marker), its melee damage effects and body
/// materials. Shapes, weapons and any HUD without a replacement come
/// from the template. Each node or marker the model lacks, and each
/// Halo 3 value with no field, is a returned loss.
pub fn spartan_biped(template: &LooseTag, src: &BipedSource) -> Result<(LooseTag, Vec<String>)> {
    let d = Defs::builtin().group(FourCC(*b"bipd")).expect("a Halo 2 definition");
    let mut r = defs::decode(d, template).map_err(|e| invalid(format!("{}: {e}", template.key)))?;
    let put = |r: &mut Record, path: &str, v: Val| r.set(path, v).map_err(|e| invalid(format!("bipd {path}: {e}")));
    put(&mut r, "unit.obje.model", Val::Ref { group: FourCC(*b"hlmt").as_u32(), target: Target::Key(src.hlmt.clone()) })?;
    put(&mut r, "unit.obje.bounding_radius", Val::Float(src.bounding_radius))?;
    put(&mut r, "unit.obje.bounding_offset", Val::floats(&src.bounding_offset))?;
    if let Some(colours) = &src.actor_colours {
        put(&mut r, "unit.obje.default_variant", Val::text(&colours.default_variant))?;
        put(&mut r, "unit.obje.change_colors", Val::Block(colours.channels.clone()))?;
    }
    let pd = d.child("unit.obje.predicted_resources").expect("bipd predicted resources");
    let mut p = defs::default_record(pd);
    put(&mut p, "type", Val::Enum(2))?;
    put(&mut p, "resource_index", Val::Int(-1))?;
    put(&mut p, "tag", Val::Datum(Target::Key(src.mode.clone())))?;
    put(&mut r, "unit.obje.predicted_resources", Val::Block(vec![p]))?;
    // Halo 3's HUD in the one interface the HUD reads (`unit +0x1a0`,
    // docs/games/h1-runtime/hud.md, "The switch"), as a weapon names
    // its own (`arsenal`): the biped is the `halo3` sandbox's alone, so no
    // swap is needed.
    if let Some(hud) = &src.hud {
        let hd = d.child("unit.hud_interfaces").expect("bipd HUD interfaces");
        let mut h = defs::default_record(hd);
        put(&mut h, "hud_interface", Val::Ref { group: FourCC(*b"nhdt").as_u32(), target: Target::Key(hud.clone()) })?;
        put(&mut r, "unit.hud_interfaces", Val::Block(vec![h]))?;
    }
    let mut losses = Vec::new();
    for (path, name) in BIPED_NODES {
        let at = src.nodes.iter().position(|n| n.eq_ignore_ascii_case(name))
            .or(if name == "head" { src.head_marker_node } else { None });
        if at.is_none() {
            losses.push(format!("{path}: the model has no node {name}"));
        }
        put(&mut r, path, Val::Int(at.map_or(-1, |i| i as i64)))?;
    }
    for (path, marker) in ["unit.right_hand_node", "unit.left_hand_node"].into_iter().zip(&src.hand_markers) {
        if let Some(name) = marker {
            put(&mut r, path, Val::text(name))?;
        }
    }
    for path in UNIT_MARKERS {
        if let Some(Val::String(defs::Str::Text(m))) = r.at(path)
            && !src.markers.iter().any(|x| x == m)
        {
            losses.push(format!("{path}: the model has no marker {m}"));
        }
    }
    if let Some(b) = &src.numbers {
        // Halo 3's Guilty team is outside H2's team table. The H2
        // Monitor belongs to the Sentinels, whose player allegiance the
        // source control-room script breaks before creating the boss.
        if b.default_team == 8 && template.key.path == MONITOR_BIPED
            && src.key.path.ends_with(MONITOR_BIPED)
        {
            if r.at("unit.default_team") != Some(&Val::Enum(5)) {
                return Err(invalid("the Halo 2 Monitor must belong to the Sentinel team"));
            }
            let mut monitor = b.clone();
            monitor.default_team = 5;
            losses.extend(biped_numbers(&mut r, &monitor)?);
            losses.push("H3 Guilty team shares the H2 Monitor's Sentinel allegiance".into());
        } else {
            losses.extend(biped_numbers(&mut r, b)?);
        }
    }
    for (path, key) in &src.melee {
        put(&mut r, path, Val::Ref { group: FourCC(*b"jpt!").as_u32(), target: Target::Key(key.clone()) })?;
    }
    for path in &src.melee_empty {
        put(&mut r, path, Val::Ref { group: u32::MAX, target: Target::Null })?;
        losses.push(format!("{path}: Halo 3 names none, so it is empty (the template's would melee for Halo 2's damage)"));
    }
    if let Some(w) = &src.water {
        crate::object_water::write_area(&mut r, w)?;
        losses.push(crate::object_water::written(w));
    }
    if let Some(foot) = &src.foot {
        put(&mut r, "unit.obje.material_effects", Val::Ref { group: FourCC(*b"foot").as_u32(), target: Target::Key(foot.clone()) })?;
    }
    for (path, name) in
        [("living_global_material_name", &src.materials.0), ("dead_global_material_name", &src.materials.1)]
    {
        if let Some(name) = name {
            put(&mut r, path, Val::text(name))?;
        }
    }
    let region = match &template.body {
        tags::repo::Body::Tree(t) => t.region,
        _ => return Err(invalid(format!("{}: an alias, not a tree", template.key))),
    };
    let tag = defs::encode_as(d, src.key.clone(), &r, region, TagFormat::Halo3).map_err(|e| invalid(format!("{}: {e}", src.key)))?;
    Ok((tag, losses))
}

/// Halo 3's `biped_flags` bit names, by bit (docs/games/h3/bipeds.md).
pub const H3_BIPED_FLAGS: [&str; 13] = [
    "turns_without_animating",
    "bit_1",
    "immune_to_falling_damage",
    "bit_3",
    "bit_4",
    "bit_5",
    "random_speed_increase",
    "bit_7",
    "spawn_death_children_on_destroy",
    "stunned_by_emp_damage",
    "dead_physics_when_stunned",
    "always_ragdoll_when_dead",
    "snaps_turns",
];

/// Halo 3's `biped_flags` bits Halo 2's `bipd` flags (`+0x1f0`) name the
/// same: (Halo 3 bit, Halo 2 bit). Halo 3's `spawn_death_children_on_destroy`,
/// `stunned_by_emp_damage` and `dead_physics_when_stunned` (bits 8 to 10)
/// are Halo 2's bits 9 to 11.
pub const BIPED_FLAG_BITS: [(u32, u32); 5] = [(0, 0), (2, 2), (8, 9), (9, 10), (10, 11)];

/// Halo 2's `bipd` flags for Halo 3's `biped_flags` `h3`: the bits both
/// games name take Halo 3's value, every other bit of `template` (Halo 2's
/// `passes_through_other_bipeds` and `uses_limp_body_physics`) is kept; and
/// the names of the Halo 3 bits set that Halo 2 has no bit for.
pub fn biped_flags(h3: u32, template: u32) -> (u32, Vec<String>) {
    let mapped = BIPED_FLAG_BITS.iter().fold(0u32, |m, (_, h2)| m | 1 << h2);
    let mut out = template & !mapped;
    let mut lost = Vec::new();
    for bit in 0..32 {
        if h3 & (1 << bit) == 0 {
            continue;
        }
        match BIPED_FLAG_BITS.iter().find(|(b, _)| *b == bit) {
            Some((_, h2)) => out |= 1 << h2,
            None => lost.push(H3_BIPED_FLAGS.get(bit as usize).map_or_else(|| format!("bit {bit}"), |n| (*n).to_owned())),
        }
    }
    (out, lost)
}

/// The float fields of Halo 2's `bipd` Halo 3's numbers land in, by the
/// Halo 2 field's path: the retail fields of the same name and meaning
/// (angles in radians in both), then the `h3` extension's.
pub fn biped_floats(b: &Biped) -> Vec<(&'static str, f32)> {
    vec![
        ("moving_turning_speed", b.moving_turning_speed),
        ("stationary_turning_threshold", b.stationary_turning_threshold),
        ("cosine_stationary_turning_threshold", b.cosine_stationary_turning_threshold),
        ("jump_velocity", b.jump_velocity),
        ("maximum_soft_landing_time", b.maximum_soft_landing_time),
        ("maximum_hard_landing_time", b.maximum_hard_landing_time),
        ("minimum_soft_landing_velocity", b.minimum_soft_landing_velocity),
        ("minimum_hard_landing_velocity", b.minimum_hard_landing_velocity),
        ("maximum_hard_landing_velocity", b.maximum_hard_landing_velocity),
        ("death_hard_landing_velocity", b.death_hard_landing_velocity),
        ("stun_duration", b.stun_duration),
        ("standing_camera_height", b.standing_camera_height),
        ("crouching_camera_height", b.crouching_camera_height),
        ("crouch_transition_time", b.crouch_transition_time),
        ("camera_interpolation_start", b.camera_interpolation_start),
        ("camera_interpolation_end", b.camera_interpolation_end),
        ("camera_forward_movement_scale", b.camera_forward_movement_scale),
        ("camera_side_movement_scale", b.camera_side_movement_scale),
        ("camera_vertical_movement_scale", b.camera_vertical_movement_scale),
        ("camera_exclusion_distance", b.camera_exclusion_distance),
        ("crouch_transition_velocity", b.crouch_transition_velocity),
        ("unit.stunned_movement_threshold", b.stunned_movement_threshold),
        ("height_standing", b.height_standing),
        ("height_crouching", b.height_crouching),
        ("radius", b.radius),
        ("mass", b.mass),
        ("maximum_slope_angle", b.maximum_slope_angle),
        ("downhill_falloff_angle", b.downhill_falloff_angle),
        ("downhill_cutoff_angle", b.downhill_cutoff_angle),
        ("uphill_falloff_angle", b.uphill_falloff_angle),
        ("uphill_cutoff_angle", b.uphill_cutoff_angle),
        ("downhill_velocity_scale", b.downhill_velocity_scale),
        ("uphill_velocity_scale", b.uphill_velocity_scale),
        ("cosine_maximum_slope_angle", b.cosine_maximum_slope_angle),
        ("negative_sine_downhill_falloff_angle", b.negative_sine_downhill_falloff_angle),
        ("negative_sine_downhill_cutoff_angle", b.negative_sine_downhill_cutoff_angle),
        ("sine_uphill_falloff_angle", b.sine_uphill_falloff_angle),
        ("sine_uphill_cutoff_angle", b.sine_uphill_cutoff_angle),
        ("bank_angle", b.bank_angle),
        ("bank_apply_time", b.bank_apply_time),
        ("bank_decay_time", b.bank_decay_time),
        ("pitch_ratio", b.pitch_ratio),
        ("maximum_velocity", b.maximum_velocity),
        ("maximum_sidestep_velocity", b.maximum_sidestep_velocity),
        ("acceleration", b.acceleration),
        ("deceleration", b.deceleration),
        ("angular_velocity_maximum", b.angular_velocity_maximum),
        ("angular_acceleration_maximum", b.angular_acceleration_maximum),
        ("crouch_velocity_modifier", b.crouch_velocity_modifier),
        // The `h3` extension (`bipd +0x31c..+0x35c`).
        ("climb_inflection_angle", b.climb_inflection_angle),
        ("airborne_reaction_time_scale", b.airborne_reaction_time_scale),
        ("ground_adhesion_velocity_scale", b.ground_adhesion_velocity_scale),
        ("gravity_scale", b.gravity_scale),
        ("ground_normal_dampening", b.ground_normal_dampening),
        ("root_offset_maximum_scale", b.root_offset_maximum_scale),
        ("root_offset_dampening", b.root_offset_dampening),
        ("following_camera_scale", b.following_camera_scale),
        ("root_leaning_scale", b.root_leaning_scale),
        ("foot_roll_maximum", b.foot_roll_maximum),
        ("foot_pitch_maximum", b.foot_pitch_maximum),
        ("pivot_on_foot_scale", b.pivot_on_foot_scale),
        ("pivot_minimum_foot_delta", b.pivot_minimum_foot_delta),
        ("pivot_stride_length_scale", b.pivot_stride_length_scale),
        ("pivot_throttle_scale", b.pivot_throttle_scale),
        ("pivot_offset_dampening", b.pivot_offset_dampening),
    ]
}

/// Writes Halo 3's movement numbers `b` into a Halo 2 `bipd` record: the
/// floats of [`biped_floats`], the flags ([`biped_flags`]), `physics_flags`
/// (`biped_flags_2` bits 0 to 6, Halo 2's names) and the extension's
/// `h3_flags_2` (bit 7) and `flying_flags`. The returned losses name the
/// Halo 3 values Halo 2 has no field for and the Halo 2 values kept.
pub fn biped_numbers(r: &mut Record, b: &Biped) -> Result<Vec<String>> {
    let put = |r: &mut Record, path: &str, v: Val| r.set(path, v).map_err(|e| invalid(format!("bipd {path}: {e}")));
    // The two games share team IDs through prophet. Species can change
    // sides, so inheriting the target template's team is unsafe.
    if b.default_team > 7 {
        return Err(invalid(format!("unsupported bipd default team {}", b.default_team)));
    }
    put(r, "unit.default_team", Val::Enum(b.default_team))?;
    for (path, v) in biped_floats(b) {
        put(r, path, Val::Float(v))?;
    }
    let template = match r.at("flags") {
        Some(Val::Flags(f)) => *f,
        other => return Err(invalid(format!("bipd flags: {other:?} is not a flag word"))),
    };
    let (flags, lost) = biped_flags(b.biped_flags, template);
    put(r, "flags", Val::Flags(flags))?;
    let mut losses = Vec::new();
    if !lost.is_empty() {
        losses.push(format!("biped_flags with no Halo 2 bit: {}", lost.join(", ")));
    }
    put(r, "physics_flags", Val::Flags(b.biped_flags_2 & 0x7f))?;
    put(r, "h3_flags_2", Val::Flags(b.biped_flags_2 >> 7 & 1))?;
    if b.biped_flags_2 >> 8 != 0 {
        losses.push(format!("biped_flags_2 bits {:#x} have no field", b.biped_flags_2 >> 8 << 8));
    }
    put(r, "flying_flags", Val::Flags(b.flying_flags))?;
    losses.push(
        "dead sphere, pill and sphere shapes and autoaim: Halo 2's player's stay; Halo 3's pills are the collision step's"
            .to_owned(),
    );
    Ok(losses)
}

/// Halo 3's target `lock_on_flags` bits Halo 2's `targets.flags` names:
/// human tracking, plasma tracking, headshot, vulnerable, always plasma
/// tracking (bits 0 to 4, the same order in both).
pub const TARGET_FLAGS_RETAIL: u32 = 0x1f;

/// A model's aim-assist targets in Halo 2's `hlmt +0x68` block
/// (`targets`, `0x1c` each), which Halo 2's target search (`0x1a5d18`) and
/// shot aim (`0x1a6ca3`) read and resolve by marker: without one, a unit
/// has no point for the red reticle, the sticky pull or the shot bend, and
/// no weapon's cone finds it. Each of Halo 3's (`markers` names them, in
/// order) becomes one: marker, `size` as the radius, `cone_angle`,
/// `targeting_relevance` as the weight, the lock-on flags
/// ([`TARGET_FLAGS_RETAIL`]) and distance. A damage section index is kept
/// when the model has that section (`sections`), else -1. The variant index
/// is -1 (the target serves every variant): converted variants are not in
/// Halo 3's order. A target whose marker the converted model lacks is left
/// out, as Halo 2's lookup could not place it. Returns the losses.
pub fn model_targets(
    r: &mut Record,
    targets: &[ModelTarget],
    markers: &[String],
    model_markers: &[String],
    sections: usize,
) -> Result<Vec<String>> {
    let d = Defs::builtin().group(FourCC(*b"hlmt")).expect("a Halo 2 definition");
    let td = d.child("targets").expect("hlmt targets");
    let put = |r: &mut Record, path: &str, v: Val| r.set(path, v).map_err(|e| invalid(format!("hlmt targets {path}: {e}")));
    let mut losses = Vec::new();
    let mut out = Vec::new();
    for (t, name) in targets.iter().zip(markers) {
        if !model_markers.iter().any(|m| m == name) {
            losses.push(format!("aim target on marker {name:?}: the converted model has no such marker"));
            continue;
        }
        if t.lock_on_flags & !TARGET_FLAGS_RETAIL != 0 {
            losses.push(format!("aim target {name:?}: lock-on flags {:#x} have no Halo 2 bit", t.lock_on_flags & !TARGET_FLAGS_RETAIL));
        }
        if t.variant_index >= 0 {
            losses.push(format!("aim target {name:?}: Halo 3's variant {} is not kept, the target serves every variant", t.variant_index));
        }
        let mut e = defs::default_record(td);
        put(&mut e, "marker", Val::text(name))?;
        put(&mut e, "radius", Val::Float(t.size))?;
        put(&mut e, "cone_angle", Val::Float(t.cone_angle))?;
        let section = if usize::try_from(t.damage_section_index).is_ok_and(|i| i < sections) { t.damage_section_index } else { -1 };
        put(&mut e, "damage_section_index", Val::Int(section))?;
        put(&mut e, "variant_index", Val::Int(-1))?;
        put(&mut e, "weight", Val::Float(t.targeting_relevance))?;
        put(&mut e, "flags", Val::Int(i64::from(t.lock_on_flags & TARGET_FLAGS_RETAIL)))?;
        put(&mut e, "lock_on_distance", Val::Float(t.lock_on_distance))?;
        out.push(e);
    }
    if !out.is_empty() {
        r.set("targets", Val::Block(out)).map_err(|e| invalid(format!("hlmt targets: {e}")))?;
    }
    Ok(losses)
}

/// Halo 3's `new_damage_info` flag bits Halo 2's names (bits 0 to 8).
pub const DAMAGE_FLAGS_RETAIL: u32 = 0x1ff;
/// Halo 3's damage section flag bits Halo 2's names (bits 0 to 8).
pub const SECTION_FLAGS_RETAIL: u32 = 0x1ff;

/// The global materials a model's damage information names, each with its
/// element of the converted globals ([`crate::materials::index`]): the
/// shield's (`shield_global_material_name`) and the body's indirect one
/// (`indirect_global_material_name`, for a hit that names no collision
/// material). `None` for a name Halo 3 leaves empty.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DamageMaterials {
    pub shield: Option<(String, i16)>,
    pub indirect: Option<(String, i16)>,
}

impl DamageMaterials {
    /// The materials `info` names: `name` resolves a string id and
    /// `globals` is the list a conversion indexes ([`crate::materials::globals`]).
    /// A name with no element is an error naming it: Halo 2's damage would
    /// read another material's armour.
    pub fn of(info: &DamageInformation, name: &dyn Fn(u32) -> String, globals: &[String]) -> Result<Self> {
        let pick = |sid: u32| -> Result<Option<(String, i16)>> {
            let n = if sid == 0 { String::new() } else { name(sid) };
            if n.trim().is_empty() {
                return Ok(None);
            }
            let i = crate::materials::index(&n, globals)
                .ok_or_else(|| invalid(format!("damage information: global material {n:?} is not in the globals")))?;
            Ok(Some((globals[i as usize].clone(), i)))
        };
        Ok(DamageMaterials { shield: pick(info.shield_material)?, indirect: pick(info.indirect_material)? })
    }
}

/// Writes Halo 3's damage information into the `hlmt` record `r`
/// (`new_damage_info`, one element, and the extension's `h3_damage_flags`,
/// Halo 3's flag bits 9 to 14 kept from bit 0); `names` are the damage
/// sections' names, in order, and `materials` the shield's and the indirect
/// global materials ([`DamageMaterials::of`]). Every number is the Halo 2
/// field of the same name, so Halo 2's own shield and body damage
/// (`d9110`, `d8cb0`) and recharge (`d5de0`) take a hit and recharge on
/// Halo 3's numbers (docs/games/h3/bipeds.md, "Shields and damage"). The
/// materials are written by name and by element (`+0xcc`, `+0xce`, which
/// Halo 2's damage reads with the globals' damage table), `-1` for none.
/// The two damage reporting types take Halo 2's of the same name
/// ([`reporting_type`]), Halo 3's own number in the extension
/// (`h3_*_damage_reporting_type`); each section's instant responses are
/// Halo 2's ([`instant_response`]). The losses name what has no field: the
/// reporting types Halo 2 has no name for, the shield effects and the
/// instant responses' effects (a model's own effects are not converted
/// from here: a player takes Halo 2's shield effects,
/// [`apply_shield_looks`]) and what an instant response has no field for.
/// `strings` resolves a string id.
pub fn damage_information(
    r: &mut Record,
    info: &DamageInformation,
    names: &[String],
    materials: &DamageMaterials,
    strings: &dyn Fn(u32) -> String,
) -> Result<Vec<String>> {
    let d = Defs::builtin().group(FourCC(*b"hlmt")).expect("a Halo 2 definition");
    let nd = d.child("new_damage_info").expect("hlmt damage information");
    let sd = d.child("new_damage_info.damage_sections").expect("hlmt damage sections");
    let ird = d.child("new_damage_info.damage_sections.instant_responses").expect("hlmt instant responses");
    let put = |r: &mut Record, path: &str, v: Val| r.set(path, v).map_err(|e| invalid(format!("hlmt {path}: {e}")));
    let mut e = defs::default_record(nd);
    put(&mut e, "flags", Val::Flags(info.flags & DAMAGE_FLAGS_RETAIL))?;
    for (path, v) in [
        ("maximum_vitality", info.maximum_vitality),
        ("minimum_stun_damage", info.minimum_stun_damage),
        ("stun_time", info.stun_time),
        ("recharge_time", info.recharge_time),
        ("recharge_fraction", info.recharge_fraction),
        ("maximum_shield_vitality", info.maximum_shield_vitality),
        ("shield_minimum_stun_damage", info.shield_minimum_stun_damage),
        ("shield_stun_time", info.shield_stun_time),
        ("shield_recharge_time", info.shield_recharge_time),
        ("shield_damaged_threshold", info.shield_damaged_threshold),
        ("shield_recharge_velocity", info.shield_recharge_velocity),
        ("health_recharge_velocity", info.health_recharge_velocity),
    ] {
        put(&mut e, path, Val::Float(v))?;
    }
    for (name, index, material) in [
        ("shield_global_material_name", "shield_global_material_index", &materials.shield),
        ("indirect_global_material_name", "indirect_global_material_index", &materials.indirect),
    ] {
        if let Some((n, _)) = material {
            put(&mut e, name, Val::text(n))?;
        }
        put(&mut e, index, Val::Int(material.as_ref().map_or(-1, |(_, i)| i64::from(*i))))?;
    }
    let mut losses = Vec::new();
    for (path, ext, what, v) in [
        ("collision_damage_reporting_type", "h3_collision_damage_reporting_type", "collision", info.collision_reporting_type),
        ("response_damage_reporting_type", "h3_response_damage_reporting_type", "response", info.response_reporting_type),
    ] {
        let (h2, lost) = reporting_type(v);
        if let Some(h2) = h2 {
            put(&mut e, path, Val::Enum(h2 as u32))?;
        }
        put(r, ext, Val::Int(i64::from(v)))?;
        if let Some(name) = lost {
            losses.push(format!(
                "damage information: the {what} damage reporting type {name} has no Halo 2 type of that name: Halo 2's field keeps its default, Halo 3's number is in {ext}"
            ));
        }
    }
    if !info.shield_effects.is_empty() {
        losses.push(format!(
            "damage information: {}: a model's own shield effects are not converted from here (by design: a player takes Halo 2's shield effects, [`apply_shield_looks`]; any other model's stay empty, as Halo 2's shield effects play on a biped's shield only)",
            info.shield_effects.join(", ")
        ));
    }
    let mut sections = Vec::new();
    for (k, s) in info.sections.iter().enumerate() {
        let mut x = defs::default_record(sd);
        put(&mut x, "name", Val::text(names.get(k).map_or("", String::as_str)))?;
        put(&mut x, "flags", Val::Flags(s.flags & SECTION_FLAGS_RETAIL))?;
        put(&mut x, "vitality_percentage", Val::Float(s.vitality_percentage))?;
        put(&mut x, "stun_time", Val::Float(s.stun_time))?;
        put(&mut x, "recharge_time", Val::Float(s.recharge_time))?;
        put(&mut x, "runtime_recharge_velocity", Val::Float(s.runtime_recharge_velocity))?;
        if s.flags & !SECTION_FLAGS_RETAIL != 0 {
            losses.push(format!("damage section {k}: flag bits {:#x} have no Halo 2 bit", s.flags & !SECTION_FLAGS_RETAIL));
        }
        let mut responses = Vec::new();
        for (j, i) in s.instant_responses.iter().enumerate() {
            let (x, lost) = instant_response(ird, i, strings)?;
            for why in lost {
                let line = format!("damage section {k} instant response {j}: {why}");
                if !losses.contains(&line) {
                    losses.push(line);
                }
            }
            responses.push(x);
        }
        put(&mut x, "instant_responses", Val::Block(responses))?;
        sections.push(x);
    }
    put(&mut e, "damage_sections", Val::Block(sections))?;
    put(r, "new_damage_info", Val::Block(vec![e]))?;
    put(r, "h3_damage_flags", Val::Flags(info.flags >> 9 & 0x3f))?;
    if info.flags >> 15 != 0 {
        losses.push(format!("damage information: flag bits {:#x} have no field", info.flags >> 15 << 15));
    }
    Ok(losses)
}

/// Halo 3's damage reporting type names, in its order (`hlmt`
/// `new_damage_info` `collision_damage_reporting_type`).
pub const H3_REPORTING_TYPES: [&str; 61] = [
    "guardians", "falling_damage", "generic_collision_damage", "generic_melee_damage", "generic_explosion", "magnum",
    "plasma_pistol", "needler", "mauler", "smg", "plasma_rifle", "battle_rifle", "carbine", "shotgun", "sniper_rifle",
    "beam_rifle", "assault_rifle", "spiker", "fuel_rod_cannon", "missile_pod", "rocket_launcher", "spartan_laser",
    "brute_shot", "flamethrower", "sentinel_gun", "energy_sword", "gravity_hammer", "frag_grenade", "plasma_grenade",
    "spike_grenade", "firebomb_grenade", "flag_melee_damage", "bomb_melee_damage", "bomb_explosion_damage",
    "ball_melee_damage", "machinegun_turret", "plasma_cannon", "plasma_mortar", "plasma_turret", "banshee", "ghost",
    "mongoose", "scorpion", "scorpion_gunner", "spectre", "spectre_gunner", "warthog", "warthog_gunner",
    "warthog_gauss_turret", "wraith", "wraith_gunner", "tank", "chopper", "hornet", "mantis", "prowler", "sentinel_beam",
    "sentinel_rpg", "teleporter", "tripmine", "elephant_turret",
];

/// Halo 2's damage reporting type names, in its order.
pub const H2_REPORTING_TYPES: [&str; 42] = [
    "guardians", "falling_damage", "generic_collision_damage", "generic_melee_damage", "generic_explosion",
    "magnum_pistol", "plasma_pistol", "needler", "smg", "plasma_rifle", "battle_rifle", "carbine", "shotgun",
    "sniper_rifle", "beam_rifle", "rocket_launcher", "flak_cannon", "brute_shot", "disintegrator", "brute_plasma_rifle",
    "energy_sword", "frag_grenade", "plasma_grenade", "flag_melee_damage", "bomb_melee_damage", "bomb_explosion_damage",
    "ball_melee_damage", "human_turret", "plasma_turret", "banshee", "ghost", "mongoose", "scorpion", "spectre_driver",
    "spectre_gunner", "warthog_driver", "warthog_gunner", "wraith", "tank", "sentinel_beam", "sentinel_rpg", "teleporter",
];

/// Halo 2's damage reporting type for Halo 3's `h3` and, when Halo 2 has
/// no type of that name, Halo 3's name. Halo 3's magnum is Halo 2's magnum
/// pistol and its spectre and warthog are Halo 2's driver types (the
/// vehicle's own damage, as Halo 2 reports the driver's seat).
pub fn reporting_type(h3: u8) -> (Option<i64>, Option<&'static str>) {
    let Some(name) = H3_REPORTING_TYPES.get(usize::from(h3)).copied() else {
        return (None, Some("(past Halo 3's list)"));
    };
    let h2 = match name {
        "magnum" => "magnum_pistol",
        "spectre" => "spectre_driver",
        "warthog" => "warthog_driver",
        n => n,
    };
    match H2_REPORTING_TYPES.iter().position(|x| *x == h2) {
        Some(i) => (Some(i as i64), None),
        None => (None, Some(name)),
    }
}

/// Halo 3's instant response flag bits Halo 2's has the same bit for:
/// 0 to 17 and 19 to 24 (bit 18 is `fires_on_creation` in Halo 3 and
/// `destroy_all_group_constraints` in Halo 2's list).
pub const INSTANT_FLAGS_RETAIL: u32 = 0x1ff_ffff & !(1 << 18);

/// One Halo 3 instant response as Halo 2's (`ird` is its definition):
/// every number, flag and name Halo 2's response holds. Returns what it
/// has no field for.
pub fn instant_response(ird: &defs::StructDef, i: &InstantResponse, strings: &dyn Fn(u32) -> String) -> Result<(Record, Vec<String>)> {
    let put = |x: &mut Record, path: &str, v: Val| x.set(path, v).map_err(|e| invalid(format!("hlmt instant response {path}: {e}")));
    let text = |sid: u32| if sid == 0 { String::new() } else { strings(sid) };
    let mut x = defs::default_record(ird);
    put(&mut x, "response_type", Val::Enum(i.response_type as u32))?;
    put(&mut x, "constraint_damage_type", Val::Enum(i.constraint_damage_type as u32))?;
    put(&mut x, "flags", Val::Flags(i.flags & INSTANT_FLAGS_RETAIL))?;
    put(&mut x, "damage_threshold", Val::Float(i.damage_threshold))?;
    put(&mut x, "region", Val::text(&text(i.region)))?;
    put(&mut x, "new_state", Val::Enum(i.new_state as u32))?;
    put(&mut x, "effect_marker_name", Val::text(&text(i.effect_marker_name)))?;
    put(&mut x, "damage_effect_marker_name", Val::text(&text(i.damage_effect_marker_name)))?;
    put(&mut x, "response_delay", Val::Float(i.response_delay))?;
    put(&mut x, "delay_effect_marker_name", Val::text(&text(i.delay_effect_marker_name)))?;
    put(&mut x, "constraint_group_name", Val::text(&text(i.constraint_group_name)))?;
    put(&mut x, "ejecting_seat_label", Val::text(&text(i.ejecting_seat_label)))?;
    put(&mut x, "skip_fraction", Val::Float(i.skip_fraction))?;
    put(&mut x, "destroyed_child_object_marker_name", Val::text(&text(i.destroyed_child_object_marker_name)))?;
    put(&mut x, "total_damage_threshold", Val::Float(i.total_damage_threshold))?;
    let mut lost = Vec::new();
    if i.flags & !INSTANT_FLAGS_RETAIL != 0 {
        lost.push(format!("flag bits {:#x} have no Halo 2 bit", i.flags & !INSTANT_FLAGS_RETAIL));
    }
    if !i.references.is_empty() {
        lost.push(format!(
            "{}: a response's effects are not converted from a model's damage information (by design: Halo 2's transition, damage and delay effects are tags this step does not convert; the response still changes the region, the state and its marker names)",
            i.references.join(", ")
        ));
    }
    if i.secondary_region != 0 {
        lost.push(format!("secondary region {:?} (new state {}) has no Halo 2 field", text(i.secondary_region), i.secondary_new_state));
    }
    if i.destroy_instance_group_index > 0 {
        lost.push(format!("destroy instance group {} has no Halo 2 field", i.destroy_instance_group_index));
    }
    if i.custom_response_behavior != 0 || i.custom_response_label != 0 {
        lost.push("the custom response behavior and label have no Halo 2 field (a response plays always)".to_owned());
    }
    Ok((x, lost))
}
