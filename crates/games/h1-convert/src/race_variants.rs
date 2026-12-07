//! Halo 1's race variants as Race game variants: the race game type of
//! Halo 1 played by our Race script (`content/modes/rules/race.rules`)
//! with the options that make it Halo 1's (docs/games/h1/multiplayer/race.md).
//!
//! Halo 1 keeps a game variant as a `0x68`-byte record ([`VARIANT_SIZE`]);
//! the race engine reads four of its words (Halo 1 XBE, E):
//!
//! | Offset | Field | Read at |
//! |---|---|---|
//! | `+0x18` | game engine, 5 for race | the engine table entry `0x0022ede8` |
//! | `+0x1c` | team play (a byte) | `0x000fc5ce` |
//! | `+0x40` | laps to win | `0x000fc281`, `0x000fc863` |
//! | `+0x4c` | race type: 0 normal, 1 any order, 2 rally | `0x000fc28f`, `0x000fc56f` |
//! | `+0x50` | team scoring: 0 minimum, 1 maximum, 2 sum | `0x000fc7e0`..`0x000fc837` |
//!
//! Its four built-in race variants are made by the functions `0x00100740`,
//! `0x001006a0`, `0x00100600` and `0x00100560` of the built-in table at
//! `0x001f65e8` ([`BUILTINS`]).

use rules::ir::OptionValue;
use variants::portable::{self, Attach, Bundle};

/// The size of Halo 1's game variant record.
pub const VARIANT_SIZE: usize = 0x68;
/// Halo 1's race engine index (`+0x18`).
pub const RACE_ENGINE: u32 = 5;
/// The Race script's file stem in the `modes` package.
pub const SCRIPT: &str = "race";

/// Halo 1's race type (`+0x4c`): Race's `order` option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaceType {
    /// The checkpoints by number from the lowest, and back to it.
    Normal,
    /// Every checkpoint, then back to the first one touched.
    AnyOrder,
    /// One checkpoint at a time for everyone.
    Rally,
}

impl RaceType {
    pub fn from_raw(v: u32) -> Option<Self> {
        Some(match v {
            0 => Self::Normal,
            1 => Self::AnyOrder,
            2 => Self::Rally,
            _ => return None,
        })
    }

    /// The value of Race's `order` option.
    pub fn option(self) -> &'static str {
        match self {
            Self::Normal => "in_order",
            Self::AnyOrder => "any_order",
            Self::Rally => "rally",
        }
    }
}

/// Halo 1's team scoring (`+0x50`): Race's `team_scoring` option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeamScoring {
    Minimum,
    Maximum,
    Sum,
}

impl TeamScoring {
    pub fn from_raw(v: u32) -> Option<Self> {
        Some(match v {
            0 => Self::Minimum,
            1 => Self::Maximum,
            2 => Self::Sum,
            _ => return None,
        })
    }

    /// The value of Race's `team_scoring` option.
    pub fn option(self) -> &'static str {
        match self {
            Self::Minimum => "minimum",
            Self::Maximum => "maximum",
            Self::Sum => "sum",
        }
    }
}

/// A Halo 1 race variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RaceVariant {
    pub name: String,
    pub team: bool,
    pub race_type: RaceType,
    pub team_scoring: TeamScoring,
    pub laps: u32,
}

/// Halo 1's built-in race variants: (name, team, type, team scoring,
/// laps), each as its builder writes it.
pub const BUILTINS: [(&str, bool, RaceType, TeamScoring, u32); 4] = [
    // 0x00100740
    ("Race", false, RaceType::Normal, TeamScoring::Minimum, 3),
    // 0x001006a0
    ("Rally", false, RaceType::Rally, TeamScoring::Minimum, 15),
    // 0x00100600
    ("Team Race", true, RaceType::Normal, TeamScoring::Minimum, 3),
    // 0x00100560
    ("Team Rally", true, RaceType::Rally, TeamScoring::Minimum, 5),
];

/// The Race script's `laps` range (`option laps: int 1..32`).
pub const LAPS: std::ops::RangeInclusive<u32> = 1..=32;

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("4 bytes"))
}

impl RaceVariant {
    /// The built-in variants ([`BUILTINS`]).
    pub fn builtins() -> Vec<RaceVariant> {
        BUILTINS
            .iter()
            .map(|&(name, team, race_type, team_scoring, laps)| RaceVariant {
                name: name.into(),
                team,
                race_type,
                team_scoring,
                laps,
            })
            .collect()
    }

    /// The race variant of Halo 1's record `b` named `name`; `None` for a
    /// record of another engine, a short record or a type or scoring value
    /// Halo 1 has none for.
    pub fn read(name: &str, b: &[u8]) -> Option<RaceVariant> {
        if b.len() < VARIANT_SIZE || word(b, 0x18) != RACE_ENGINE {
            return None;
        }
        Some(RaceVariant {
            name: name.into(),
            team: b[0x1c] != 0,
            race_type: RaceType::from_raw(word(b, 0x4c))?,
            team_scoring: TeamScoring::from_raw(word(b, 0x50))?,
            laps: word(b, 0x40),
        })
    }

    /// Race's options for it, by name: what `h2 variants from-script
    /// --option` takes. Laps past Race's range are held to it.
    pub fn options(&self) -> Vec<(String, OptionValue)> {
        let laps = self.laps.clamp(*LAPS.start(), *LAPS.end());
        vec![
            ("laps".into(), OptionValue::Int(i64::from(laps))),
            ("order".into(), OptionValue::Name(self.race_type.option().into())),
            (
                "team_scoring".into(),
                OptionValue::Name(self.team_scoring.option().into()),
            ),
        ]
    }

    /// The `.h2variant` of the variant: `source` (the Race script) with
    /// [`Self::options`], team play as Halo 1's, named as Halo 1 names it
    /// and described by the script's about line.
    pub fn bundle(&self, source: &str) -> Result<Bundle, String> {
        let (ir, _) = rules::ship(source).map_err(|e| format!("{SCRIPT}: {e}"))?;
        let mut v = portable::record_for_named(&ir, &self.name, &self.options())
            .map_err(|e| format!("{}: {e}", self.name))?;
        let (team_play, _) =
            rules::settings::named("team_play").ok_or("the settings table has no team_play")?;
        portable::set_row(&mut v, team_play, i32::from(self.team))
            .map_err(|e| format!("{}: {e}", self.name))?;
        let attach = Attach {
            ir: ir.encode(),
            source: Some(source.to_string()),
            options: Some(v.ext().script.options),
        };
        Bundle::new(&v, &self.name, &ir.header.about, Some(attach))
            .map_err(|e| format!("{}: {e}", self.name))
    }
}

/// Whether `v` is Race as it is listed: no teams and the script's default
/// options (Halo 1's own Race is).
pub fn is_listed_race(v: &RaceVariant, ir: &rules::Ir) -> bool {
    !v.team && ir.pack_options(&v.options()).ok() == Some(ir.default_options())
}

/// Writes Halo 1's built-in race variants into the game's variant store
/// `dir` (`<data>/game-variants`, where the game lists a `.h2variant` with
/// its script) as `Halo 1 <name>.h2variant`, each played by the built-in
/// Race script. Halo 1's Race is the listed Race entry itself
/// ([`is_listed_race`]) and is not written. Returns the files' names.
pub fn write(dir: &std::path::Path) -> Result<Vec<String>, String> {
    let (ir, _) = rules::ship(rules::builtin::RACE).map_err(|e| format!("{SCRIPT}: {e}"))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for v in RaceVariant::builtins() {
        if is_listed_race(&v, &ir) {
            continue;
        }
        let b = v.bundle(rules::builtin::RACE)?;
        let name = format!("Halo 1 {}", portable::file_name(&b.name));
        let path = dir.join(&name);
        std::fs::write(&path, b.canonical() + "\n")
            .map_err(|e| format!("{}: {e}", path.display()))?;
        out.push(name);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record as Halo 1's builder leaves it: zeros but the fields it sets.
    fn record(engine: u32, team: u8, laps: u32, race_type: u32, scoring: u32) -> Vec<u8> {
        let mut b = vec![0; VARIANT_SIZE];
        b[0x18..0x1c].copy_from_slice(&engine.to_le_bytes());
        b[0x1c] = team;
        b[0x40..0x44].copy_from_slice(&laps.to_le_bytes());
        b[0x4c..0x50].copy_from_slice(&race_type.to_le_bytes());
        b[0x50..0x54].copy_from_slice(&scoring.to_le_bytes());
        b
    }

    #[test]
    fn a_halo1_record_reads_as_its_race_variant() {
        let v = RaceVariant::read("Team Rally", &record(5, 1, 5, 2, 0)).unwrap();
        assert_eq!(v, RaceVariant::builtins()[3]);
        let any = RaceVariant::read("x", &record(5, 0, 4, 1, 2)).unwrap();
        assert_eq!((any.race_type, any.team_scoring, any.team), (RaceType::AnyOrder, TeamScoring::Sum, false));
        // Another engine (Slayer, 2), a race type past rally, a short record.
        assert_eq!(RaceVariant::read("x", &record(2, 0, 3, 0, 0)), None);
        assert_eq!(RaceVariant::read("x", &record(5, 0, 3, 3, 0)), None);
        assert_eq!(RaceVariant::read("x", &record(5, 0, 3, 0, 0)[..0x50]), None);
    }

    #[test]
    fn each_type_and_scoring_is_a_race_option_value() {
        let v = &RaceVariant::builtins()[1];
        assert_eq!(
            v.options(),
            vec![
                ("laps".to_string(), OptionValue::Int(15)),
                ("order".to_string(), OptionValue::Name("rally".into())),
                ("team_scoring".to_string(), OptionValue::Name("minimum".into())),
            ]
        );
        let ir = rules::compile(rules::builtin::RACE).unwrap();
        for t in [RaceType::Normal, RaceType::AnyOrder, RaceType::Rally] {
            for s in [TeamScoring::Minimum, TeamScoring::Maximum, TeamScoring::Sum] {
                let v = RaceVariant { name: "x".into(), team: true, race_type: t, team_scoring: s, laps: 40 };
                let bits = ir.pack_options(&v.options()).unwrap();
                assert_eq!(ir.option_value(bits, "laps"), Some(32), "held to the range");
                assert_eq!(
                    ir.option_value(bits, "order"),
                    Some(t as i32),
                    "{t:?} is the order of its own number"
                );
                assert_eq!(ir.option_value(bits, "team_scoring"), Some(s as i32));
            }
        }
    }

    #[test]
    fn the_builtins_become_race_variants_with_their_options_and_teams() {
        let ir = rules::compile(rules::builtin::RACE).unwrap();
        for v in RaceVariant::builtins() {
            let b = v.bundle(rules::builtin::RACE).unwrap();
            assert_eq!(b.name, v.name);
            let record = b.variant().unwrap();
            assert_eq!(record.team_play(), v.team, "{}", v.name);
            let bits = record.ext().script.options;
            assert_eq!(ir.option_value(bits, "laps"), Some(v.laps as i32), "{}", v.name);
            assert_eq!(ir.option_value(bits, "order"), Some(v.race_type as i32), "{}", v.name);
            assert_eq!(b.script.as_ref().unwrap().name, "Race");
        }
    }

    #[test]
    fn write_puts_all_but_the_listed_race_in_the_variant_store() {
        let ir = rules::compile(rules::builtin::RACE).unwrap();
        let listed: Vec<bool> = RaceVariant::builtins().iter().map(|v| is_listed_race(v, &ir)).collect();
        assert_eq!(listed, [true, false, false, false]);
        let dir = std::env::temp_dir().join(format!("h1-race-variants-{}", std::process::id()));
        let names = write(&dir).unwrap();
        assert_eq!(
            names,
            ["Halo 1 Rally.h2variant", "Halo 1 Team Race.h2variant", "Halo 1 Team Rally.h2variant"]
        );
        for n in &names {
            let text = std::fs::read_to_string(dir.join(n)).unwrap();
            portable::read(&text).unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
