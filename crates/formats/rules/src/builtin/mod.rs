//! Built-in scripts, compiled into every build from the files of the `core`
//! and `modes` packages (`content/core/rules/`, `content/modes/rules/`):
//! one per retail game type,
//! found by type (a `uses` line) and by engine index (a record with no
//! mode), and the payoff modes as example scripts. See
//! `docs/formats/rules/rules-engine.md`, "A record with no mode", "Porting the
//! seven engines" and "Payoff", and
//! `docs/formats/rules/game-types-without-carriers.md`.

use crate::types::Type;

mod registry;
mod scenarios;
pub use scenarios::{BuiltinScenario, owner, scenarios};
pub use registry::{EXAMPLE_KEYS, LISTED_FILES, PresetRef, Registry, Role, Script, Source, package_sources};

/// Slayer (engine index 2): kill, suicide and betrayal scoring.
pub const SLAYER: &str = include_str!("../../../../../content/core/rules/slayer.rules");
/// Oddball (engine index 3): time held scores.
pub const ODDBALL: &str = include_str!("../../../../../content/core/rules/oddball.rules");
/// King of the Hill (engine index 4): time on the hill scores.
pub const KING: &str = include_str!("../../../../../content/core/rules/koth.rules");
/// Juggernaut (engine index 7): the killer of the Juggernaut takes the role.
pub const JUGGERNAUT: &str = include_str!("../../../../../content/core/rules/juggernaut.rules");
/// Territories (engine index 8): held territories score.
pub const TERRITORIES: &str = include_str!("../../../../../content/core/rules/territories.rules");
// The headers `ctf.rules` gets for CTF and Assault (`ctf.head` and
// `assault.head` beside it in the `core` package): macros, so `concat!`
// takes them and [`sources_of`] uses the same text. `const assault` tells
// the shared body which game it plays.
macro_rules! ctf_header {
    () => {
        include_str!("../../../../../content/core/rules/ctf.head")
    };
}
macro_rules! assault_header {
    () => {
        include_str!("../../../../../content/core/rules/assault.head")
    };
}

/// Capture the Flag (engine index 1). `ctf.rules` serves CTF and Assault;
/// each gets its own header, so each is its own type.
pub const CTF: &str = concat!(ctf_header!(), include_str!("../../../../../content/core/rules/ctf.rules"));
/// Assault (engine index 9), from the same body as [`CTF`].
pub const ASSAULT: &str = concat!(assault_header!(), include_str!("../../../../../content/core/rules/ctf.rules"));

/// The script sources a file of this directory makes, given its name and
/// its text now (an edited checkout's, not the baked one): `ctf.rules`
/// makes [`CTF`] and [`ASSAULT`], any other file itself. `h2 play --watch`
/// reloads these into a running game (docs/apps/app/app.md, "Watching the
/// checkout").
pub fn sources_of(file_name: &str, text: &str) -> Vec<String> {
    if file_name == "ctf.rules" {
        vec![format!("{}{text}", ctf_header!()), format!("{}{text}", assault_header!())]
    } else {
        vec![text.to_string()]
    }
}

/// Infection: a kill switches the victim to the zombies' team.
pub const INFECTION: &str = include_str!("../../../../../content/modes/rules/infection.rules");
/// Gun Game: a weapon ladder, one rung a kill.
pub const GUN_GAME: &str = include_str!("../../../../../content/modes/rules/gun_game.rules");
/// VIP: a VIP per team, worth more to kill, the role passing on.
pub const VIP: &str = include_str!("../../../../../content/modes/rules/vip.rules");
/// Headhunter: a death drops skulls, banked in a moving drop zone.
pub const HEADHUNTER: &str = include_str!("../../../../../content/modes/rules/headhunter.rules");
/// Incursion's private expedition settings and unprepared-host fallback.
pub const INCURSION: &str = include_str!("../../../../../content/modes/rules/incursion.rules");
/// Siege: the phased attack-and-defend mode.
pub const SIEGE: &str = include_str!("../../../../../content/modes/rules/siege.rules");
/// Race: numbered checkpoints, a point a lap.
pub const RACE: &str = include_str!("../../../../../content/modes/rules/race.rules");
/// Bounce Hunt: points for superbounces.
pub const BOUNCE_HUNT: &str = include_str!("../../../../../content/modes/rules/bounce_hunt.rules");
/// Superbounce: the superbounce mode's guide, and points for bounces only:
/// a kill scores nothing. Its settings block is the listed variant's.
pub const SUPERBOUNCE: &str = include_str!("../../../../../content/modes/rules/superbounce.rules");

// The listed variants, the community's classics, that are not Slayer's
// presets: the party games and the other types' settings scripts
// (`uses`). See `LISTED`.
/// Zombies: honour rules, in `about`.
pub const ZOMBIES: &str = include_str!("../../../../../content/modes/rules/zombies.rules");
/// Hide and Seek.
pub const HIDE_AND_SEEK: &str = include_str!("../../../../../content/modes/rules/hide_and_seek.rules");
/// Clint Eastwood.
pub const CLINT_EASTWOOD: &str = include_str!("../../../../../content/modes/rules/clint_eastwood.rules");
/// Sun King.
pub const SUN_KING: &str = include_str!("../../../../../content/modes/rules/sun_king.rules");
/// Wheeeeee!
pub const WHEEEEEE: &str = include_str!("../../../../../content/modes/rules/wheeeeee.rules");
/// Jousting.
pub const JOUSTING: &str = include_str!("../../../../../content/modes/rules/jousting.rules");
/// Cops and Robbers.
pub const COPS_AND_ROBBERS: &str = include_str!("../../../../../content/modes/rules/cops_and_robbers.rules");
/// Bounce Practice: settings only, no score.
pub const BOUNCE_PRACTICE: &str = include_str!("../../../../../content/modes/rules/bounce_practice.rules");
/// Glitch Hunt.
pub const GLITCH_HUNT: &str = include_str!("../../../../../content/modes/rules/glitch_hunt.rules");
/// Bumper Cars.
pub const BUMPER_CARS: &str = include_str!("../../../../../content/modes/rules/bumper_cars.rules");

/// The variants of the default Live lineup, in lineup order: Slayer's
/// presets, keyed by reference (`slayer/Team Slayer`), then settings
/// scripts that `use` their type's built-in game, which scores them, keyed
/// by stem. A hopper entry's variant is the record of one
/// (`variants::game_type::entry`), which is mode 2 and names the script it
/// plays (a preset's, Slayer's) by its hash. `key` is the name Live's admin
/// API gives the variant (`live_proto::hopper::defaults::builtin_variants`).
pub const MATCHMAKING: &[Matchmaking] = &[
    Matchmaking { key: "slayer/Rumble Slayer", engine: 2, source: SLAYER, preset: Some("Rumble Slayer") },
    Matchmaking { key: "slayer/Team Slayer", engine: 2, source: SLAYER, preset: Some("Team Slayer") },
    Matchmaking { key: "slayer/Team Snipers", engine: 2, source: SLAYER, preset: Some("Team Snipers") },
    Matchmaking { key: "slayer/Team Heavies", engine: 2, source: SLAYER, preset: Some("Team Heavies") },
    Matchmaking { key: "oddball", engine: 3, source: include_str!("../../../../../content/modes/rules/matchmaking/oddball.rules"), preset: None },
    Matchmaking { key: "teamball", engine: 3, source: include_str!("../../../../../content/modes/rules/matchmaking/teamball.rules"), preset: None },
    Matchmaking { key: "king_of_the_hill", engine: 4, source: include_str!("../../../../../content/modes/rules/matchmaking/king_of_the_hill.rules"), preset: None },
    Matchmaking { key: "team_king", engine: 4, source: include_str!("../../../../../content/modes/rules/matchmaking/team_king.rules"), preset: None },
    Matchmaking { key: "classic_ctf", engine: 1, source: include_str!("../../../../../content/modes/rules/matchmaking/classic_ctf.rules"), preset: None },
    Matchmaking { key: "assault", engine: 9, source: include_str!("../../../../../content/modes/rules/matchmaking/assault.rules"), preset: None },
    Matchmaking { key: "territories", engine: 8, source: include_str!("../../../../../content/modes/rules/matchmaking/territories.rules"), preset: None },
];

/// One entry of [`MATCHMAKING`]: a settings script, keyed by its file's
/// stem, or a preset, keyed by its reference ([`PresetRef`], `slayer/Team
/// Slayer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Matchmaking {
    pub key: &'static str,
    /// The engine index its record is on (`ir::Header::engine`).
    pub engine: u8,
    /// The script's source; for a preset, its game type's.
    pub source: &'static str,
    /// For a preset, its name in `source`.
    pub preset: Option<&'static str>,
}

/// A built-in script or preset: its name, the engine index its record is
/// on (`ir::Header::engine`), its source (a preset's game type's) and, for a
/// preset, the preset's name in that source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Builtin {
    pub name: &'static str,
    pub engine: u8,
    pub source: &'static str,
    pub preset: Option<&'static str>,
}

/// A built-in map layout: the labels a script reads on one map, as a
/// labels-only Forge document (`Tier::Variant`, label ops on base entries)
/// the host applies to the map's census when the lobby picked no map
/// variant of its own. See `docs/formats/rules/rules-engine.md`, "Map layouts".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The script it serves, as [`layout`] names it (`siege`).
    pub script: &'static str,
    /// The map's short name (`zanzibar`).
    pub map: &'static str,
    /// The document's JSON.
    pub json: &'static str,
}

/// Every built-in layout, files of `builtin/layouts/<script>/<map>.json`.
pub const LAYOUTS: &[Layout] = &[
    Layout { script: "siege", map: "zanzibar", json: include_str!("layouts/siege/zanzibar.json") },
    // Scaffolded by `h2 siege layout` (docs/formats/rules/rules-engine.md, "Siege layouts").
    Layout { script: "siege", map: "coagulation", json: include_str!("layouts/siege/coagulation.json") },
    Layout { script: "siege", map: "headlong", json: include_str!("layouts/siege/headlong.json") },
    Layout { script: "siege", map: "waterworks", json: include_str!("layouts/siege/waterworks.json") },
];

/// The built-in layout of `script` on `map` (short names), if there is
/// one. A map without one keeps the labels its flags carry.
pub fn layout(script: &str, map: &str) -> Option<&'static str> {
    LAYOUTS.iter().find(|l| l.script == script && l.map == map).map(|l| l.json)
}

/// The type-area rows of the settings table a built-in takes as an option
/// of its own, by the row's name and the option's. A retail record with no
/// script plays its type's built-in with these options read from its type
/// area (`variants::portable::retail_options`); a script-index record sets
/// the options directly and has a zero type area.
pub const RETAIL_OPTIONS: &[(&str, &str)] = &[
    ("oddball_ball_count", "ball_count"),
    ("ctf_flag_type", "flag_type"),
    ("ctf_reset_time", "reset_time"),
    ("ctf_touch_return", "touch_return"),
    ("ctf_flag_at_home", "flag_at_home"),
    ("assault_arm_time", "arm_time"),
    ("king_moving_hill", "move_time"),
    ("territories_count", "in_play"),
    ("territories_contest_time", "contest_time"),
];

/// Every built-in script, by engine index.
pub const ALL: &[Builtin] = &[
    Builtin { name: "Capture the Flag", engine: 1, source: CTF, preset: None },
    Builtin { name: "Slayer", engine: 2, source: SLAYER, preset: None },
    Builtin { name: "Oddball", engine: 3, source: ODDBALL, preset: None },
    Builtin { name: "King of the Hill", engine: 4, source: KING, preset: None },
    Builtin { name: "Juggernaut", engine: 7, source: JUGGERNAUT, preset: None },
    Builtin { name: "Territories", engine: 8, source: TERRITORIES, preset: None },
    Builtin { name: "Assault", engine: 9, source: ASSAULT, preset: None },
];

/// The scripts that are built-in variants, in list order: the entries the
/// game's variant list gets at load (`docs/formats/variants/rules-variants.md`,
/// "Built-in list entries"). `engine` is its record's engine index. A
/// Slayer variant is a preset of [`SLAYER`]. The
/// scripted modes after the settings scripts (Superbounce, Siege, Gun Game, Race, VIP,
/// Headhunter) are
/// examples too, so `examples()` names them by key.
pub const LISTED: &[Builtin] = &[
    Builtin { name: "Zombies", engine: 2, source: ZOMBIES, preset: None },
    Builtin { name: "Hide and Seek", engine: 7, source: HIDE_AND_SEEK, preset: None },
    Builtin { name: "Jousting", engine: 2, source: JOUSTING, preset: None },
    Builtin { name: "SWAT", engine: 2, source: SLAYER, preset: Some("SWAT") },
    Builtin { name: "Duel", engine: 2, source: SLAYER, preset: Some("Duel") },
    Builtin { name: "Clint Eastwood", engine: 7, source: CLINT_EASTWOOD, preset: None },
    Builtin { name: "Sun King", engine: 4, source: SUN_KING, preset: None },
    Builtin { name: "Tower of Power", engine: 2, source: SLAYER, preset: Some("Tower of Power") },
    Builtin { name: "Wheeeeee!", engine: 3, source: WHEEEEEE, preset: None },
    Builtin { name: "Cops and Robbers", engine: 2, source: COPS_AND_ROBBERS, preset: None },
    Builtin { name: "Bounce Practice", engine: 2, source: BOUNCE_PRACTICE, preset: None },
    Builtin { name: "Glitch Hunt", engine: 2, source: GLITCH_HUNT, preset: None },
    Builtin { name: "Bumper Cars", engine: 2, source: BUMPER_CARS, preset: None },
    Builtin { name: "Superbounce", engine: 2, source: SUPERBOUNCE, preset: None },
    Builtin { name: "Siege", engine: 2, source: SIEGE, preset: None },
    Builtin { name: "Gun Game", engine: 2, source: GUN_GAME, preset: None },
    Builtin { name: "Race", engine: 2, source: RACE, preset: None },
    Builtin { name: "VIP", engine: 2, source: VIP, preset: None },
    Builtin { name: "Headhunter", engine: 2, source: HEADHUNTER, preset: None },
    Builtin { name: "Incursion", engine: 2, source: INCURSION, preset: None },
];

/// The built-in script source for a retail engine index, for the engines
/// whose script exists.
pub fn builtin(engine_index: u8) -> Option<&'static str> {
    match engine_index {
        1 => Some(CTF),
        2 => Some(SLAYER),
        3 => Some(ODDBALL),
        4 => Some(KING),
        7 => Some(JUGGERNAUT),
        8 => Some(TERRITORIES),
        9 => Some(ASSAULT),
        _ => None,
    }
}

/// The built-in script of a retail type: the game a `uses` line plays.
pub fn of_type(ty: Type) -> Option<&'static str> {
    if ty.is_retail() { builtin(ty.engine()) } else { None }
}

/// The payoff modes, by name: example scripts, not built-ins by engine.
/// A variant names one by its blob's hash.
pub fn examples() -> &'static [(&'static str, &'static str)] {
    &[
        ("infection", INFECTION),
        ("gun_game", GUN_GAME),
        ("vip", VIP),
        ("siege", SIEGE),
        ("race", RACE),
        ("bounce_hunt", BOUNCE_HUNT),
        ("superbounce", SUPERBOUNCE),
        ("headhunter", HEADHUNTER),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_compiles_verifies_and_rides_its_own_engine() {
        for index in 0..=u8::MAX {
            let Some(src) = builtin(index) else { continue };
            let ir = crate::lang::compile(src).unwrap();
            assert_eq!(ir.header.engine(), index);
            assert_eq!(ir.header.uses, None, "engine {index}");
            assert_eq!(of_type(ir.header.game_type), Some(src), "engine {index}");
            let report = crate::verify::verify(&ir).unwrap();
            assert!(report.fits(), "engine {index}: worst tick {}", report.worst_tick);
            // A port declares what it does itself: a carried objective's
            // script returns it by removing it (`delete`), as no engine
            // slot runs for it, and the objective ports show their state
            // in widgets and waypoints.
            let wants: &[&str] = match index {
                1 | 3 | 9 => &["hud.waypoints", "hud.widgets", "objects.delete"],
                4 | 8 => &["hud.waypoints", "hud.widgets"],
                _ => &[],
            };
            let mut requires = ir.header.requires.clone();
            requires.sort();
            assert_eq!(requires, wants, "engine {index}");
        }
        for index in [1, 2, 3, 4, 7, 8, 9] {
            assert!(builtin(index).is_some(), "engine {index}");
        }
        for index in [0, 5, 6, 10] {
            assert!(builtin(index).is_none(), "engine {index}");
        }
        // Slayer needs nothing a host lacks; the other ports wait on the
        // entries their headers name.
        let slayer = crate::lang::compile(SLAYER).unwrap();
        assert_eq!(crate::verify::unhostable(&slayer), None);
        for b in ALL {
            assert_eq!(builtin(b.engine), Some(b.source));
            assert_eq!(crate::lang::compile(b.source).unwrap().header.name, b.name);
        }
    }

    #[test]
    fn every_matchmaking_variant_is_a_settings_script_or_a_preset_of_its_type() {
        for m in MATCHMAKING {
            let ir = crate::lang::compile(m.source).unwrap_or_else(|e| panic!("{}: {e}", m.key));
            assert_eq!(ir.header.engine(), m.engine, "{}", m.key);
            assert!(crate::verify::verify(&ir).unwrap().fits(), "{}", m.key);
            let settings = match m.preset {
                // A preset of a retail type's script, keyed by reference.
                Some(name) => {
                    assert_eq!(Some(m.source), builtin(m.engine), "{}", m.key);
                    let r = PresetRef::parse(m.key).unwrap_or_else(|| panic!("{} is no reference", m.key));
                    assert_eq!((r.game_type, r.preset), ("slayer", name));
                    let presets = crate::lang::diagnose(m.source).presets;
                    let p = presets.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("{}: no preset", m.key));
                    p.settings_over(&ir.settings)
                }
                // A settings script, keyed by its name's snake case.
                None => {
                    assert_eq!(ir.header.uses, Some(ir.header.game_type), "{}", m.key);
                    assert_eq!(ir.header.name.to_lowercase().replace(' ', "_"), m.key);
                    ir.settings.clone()
                }
            };
            // Every one clears the hopper defaults writer's three settings.
            for name in ["setting_twelve", "setting_thirteen", "join_in_progress"] {
                let (at, _) = crate::settings::named(name).unwrap();
                assert!(
                    settings.iter().any(|s| s.index == at && s.value == 0),
                    "{}: {name}",
                    m.key
                );
            }
        }
        let mut hashes: Vec<_> = MATCHMAKING
            .iter()
            .filter(|m| m.preset.is_none())
            .map(|m| crate::lang::compile(m.source).unwrap().id().0)
            .collect();
        let scripts = hashes.len();
        hashes.sort();
        hashes.dedup();
        assert_eq!(hashes.len(), scripts, "two scripts are one blob");
    }

    #[test]
    fn every_listed_and_example_script_has_its_type_and_engine() {
        for b in LISTED {
            let ir = crate::lang::compile(b.source).unwrap_or_else(|e| panic!("{}: {e}", b.name));
            assert_eq!(ir.header.engine(), b.engine, "{}", b.name);
        }
        let ty = |src: &str| crate::lang::compile(src).unwrap().header.game_type;
        assert_eq!(ty(SIEGE), Type::Siege);
        assert_eq!(ty(SUPERBOUNCE), Type::Party);
        assert_eq!(ty(SUN_KING), Type::Koth);
        assert_eq!(ty(ZOMBIES), Type::Party);
        let race = crate::lang::compile(RACE).unwrap();
        assert_eq!(race.header.points, "Laps");
        assert_eq!(crate::lang::compile(CTF).unwrap().header.points, "Captures");
        let hide = crate::lang::compile(HIDE_AND_SEEK).unwrap();
        assert_eq!((hide.header.game_type, hide.header.uses), (Type::Party, Some(Type::Juggernaut)));
        for t in crate::types::TABLE {
            assert_eq!(of_type(t.ty).is_some(), t.ty.is_retail(), "{}", t.name);
        }
    }

    /// The option bits a script's record carries (`ir::OPTION_BITS`).
    fn option_bits(ir: &crate::Ir) -> u32 {
        ir.options.iter().map(crate::ir::OptionDef::bits).sum()
    }

    #[test]
    fn each_retail_game_fits_its_type_area_in_the_option_bits() {
        // GT7 of docs/formats/rules/game-types-without-carriers.md reads a retail
        // record's type-area settings into the script's options. Each
        // type-area row of the settings table, at the record's own range,
        // and the built-in's options must fit the record's 32 option bits
        // together (docs/formats/rules/notes/2026-11-24-game-type-engine-reads.md).
        // A row a built-in has an option for (`RETAIL_OPTIONS`, by the row's name and
        // the option's) is that option's bits, counted once.
        let width = |(lo, hi): (i32, i32)| 64 - ((hi - lo).max(0) as u64).leading_zeros();
        let mut counted = Vec::new();
        for b in ALL {
            let ir = crate::lang::compile(b.source).unwrap();
            let has = |name: &str| (0..ir.options.len()).any(|i| ir.option_name(i) == name);
            let area: u32 = crate::settings::TABLE
                .iter()
                .filter(|r| !r.carriers.is_empty() && r.applies(b.engine))
                .filter(|r| !RETAIL_OPTIONS.iter().any(|&(row, option)| row == r.name && has(option)))
                .map(|r| width(r.kind.range()))
                .sum();
            let total = option_bits(&ir) + area;
            assert!(total <= crate::ir::OPTION_BITS, "{}: {total} bits", b.name);
            counted.push((b.engine, option_bits(&ir), area));
        }
        // (engine, the built-in's options, the type area).
        assert_eq!(
            counted,
            [(1, 20, 0), (2, 5, 0), (3, 8, 3), (4, 9, 0), (7, 5, 6), (8, 8, 0), (9, 20, 0)]
        );
        for b in LISTED.iter().chain(&[Builtin { name: "Infection", engine: 2, source: INFECTION, preset: None }]) {
            let ir = crate::lang::compile(b.source).unwrap();
            assert!(option_bits(&ir) <= crate::ir::OPTION_BITS, "{}", b.name);
        }
    }

    /// A layout is a labels-only variant: wire format 2, no recipe, source
    /// or import, and only label ops on base entries whose text is a label
    /// the file's script names (`<script>_...`).
    #[test]
    fn every_layout_is_a_labels_only_variant() {
        assert!(!LAYOUTS.is_empty());
        for l in LAYOUTS {
            let what = format!("{}/{}", l.script, l.map);
            let doc: serde_json::Value = serde_json::from_str(l.json).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(doc["format"], 2, "{what}");
            assert_eq!(doc["base"]["map"], l.map, "{what}");
            for empty in ["recipes", "sources", "imports"] {
                assert_eq!(doc[empty].as_array().map(Vec::len), Some(0), "{what}: {empty}");
            }
            assert!(doc.get("waves").is_none() && doc.get("expect").is_none(), "{what}");
            assert!(doc["title"].as_str().is_some_and(|t| (1..=16).contains(&t.chars().count())), "{what}");
            let ops = doc["ops"].as_array().unwrap();
            assert!(!ops.is_empty(), "{what}");
            let mut ids = std::collections::BTreeSet::new();
            let mut targets = std::collections::BTreeSet::new();
            for op in ops {
                assert!(ids.insert(op["id"].as_u64().unwrap()), "{what}: a repeated op id");
                let label = &op["edit"]["forge"]["label"];
                let base = &label["target"]["base"];
                assert!(base["block"].is_string() && base["index"].is_u64(), "{what}: a label op on a base entry: {op}");
                assert!(targets.insert((base["block"].to_string(), base["index"].as_u64())), "{what}: an entry labelled twice");
                let text = label["label"]["text"].as_str().unwrap();
                assert!(text.starts_with(&format!("{}_", l.script)), "{what}: {text}");
                assert!(text.len() <= 32 && text.chars().all(|c| c.is_ascii_lowercase() || c == '_'), "{what}: {text}");
            }
            assert_eq!(layout(l.script, l.map), Some(l.json));
        }
        assert_eq!(layout("siege", "no_such_map"), None);
        assert_eq!(layout("slayer", "zanzibar"), None);
    }

    #[test]
    fn compiling_a_builtin_is_deterministic() {
        for src in [SLAYER, CTF, ODDBALL] {
            let a = crate::lang::compile(src).unwrap();
            let b = crate::lang::compile(src).unwrap();
            assert_eq!(a.encode(), b.encode());
            assert_eq!(a.id(), b.id());
        }
    }

    #[test]
    fn sources_of_a_file_are_the_baked_scripts() {
        let ctf = include_str!("../../../../../content/core/rules/ctf.rules");
        assert_eq!(sources_of("ctf.rules", ctf), vec![CTF.to_string(), ASSAULT.to_string()]);
        assert_eq!(sources_of("slayer.rules", SLAYER), vec![SLAYER.to_string()]);
    }

    #[test]
    fn ctf_and_assault_share_a_body_and_differ_by_header() {
        let ctf = crate::lang::compile(CTF).unwrap();
        let assault = crate::lang::compile(ASSAULT).unwrap();
        // One body, so the same handlers in the same order; the header's
        // `const assault` is folded into their code, which is how they differ.
        let events = |ir: &crate::ir::Ir| ir.handlers.iter().map(|h| h.event).collect::<Vec<_>>();
        assert_eq!(events(&ctf), events(&assault));
        assert_ne!(ctf.handlers, assault.handlers);
        assert_ne!(ctf.id(), assault.id());
        let body = include_str!("../../../../../content/core/rules/ctf.rules");
        assert!(CTF.ends_with(body) && ASSAULT.ends_with(body));
    }
}
