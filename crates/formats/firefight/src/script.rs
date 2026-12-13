//! Loads the handwritten Firefight director script with a wave set as its
//! data: the wave-set module supplies tuning and tables to the rules
//! compiler. The script runs on the rules runtime
//! (`game::rules::firefight::FirefightHost`).

use std::fmt::Write as _;

use ::rules::ir::{Ir, MAX_TABLE_ROWS};
use ::rules::vm::StateError;
use ::rules::Refusal as IrRefusal;

use crate::director::Settings;
use crate::{
    BONUS_SKULLS, Def, Difficulty, Drop, MAX_BONUS_ROWS, MULTIPLIER_SCALE, Refusal, Skull,
    WAVES_PER_ROUND,
};

/// The index of `skull` in [`SKULLS`]: its bit, and its row in the tables.
fn skull_index(skull: Skull) -> Option<usize> {
    SKULLS.iter().position(|&entry| entry == skull)
}

const SOURCE: &str = include_str!("../../../../content/modes/rules/firefight.rules");
const WAVE_MODULE: &str = "firefight-waves.rules";
pub const ZONE_LABEL: &str = "ff_drop";
pub const SLOT_LABEL: &str = "ff_slots";
pub const SLOT_OBJECT_BASE: u32 = 256;
const O_DIFFICULTY: u8 = 0;
const O_SKULL0: u8 = 1;

pub const SKULLS: [Skull; 9] = [
    Skull::Assassins,
    Skull::Thunderstorm,
    Skull::Famine,
    Skull::BlackEye,
    Skull::Ghost,
    Skull::Catch,
    Skull::Mythic,
    Skull::Angry,
    Skull::LowGravity,
];
const DIFFICULTIES: [Difficulty; 4] = [
    Difficulty::Easy,
    Difficulty::Normal,
    Difficulty::Heroic,
    Difficulty::Legendary,
];

// `phase` values.
pub const WARMUP: i32 = 0;
pub const SPAWNING: i32 = 1;
pub const FIGHTING: i32 = 2;
pub const CLEANUP: i32 = 3;
pub const INTERMISSION: i32 = 4;
pub const DONE: i32 = 5;
pub const BONUS: i32 = 6;

/// Why a definition did not load into the director script.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ScriptRefusal {
    #[error(transparent)]
    Def(#[from] Refusal),
    #[error("the definition has {rows} squads; a rules table holds {MAX_TABLE_ROWS}")]
    Squads { rows: usize },
    #[error("the director script could not be loaded: {0}")]
    Source(String),
    #[error("the director script does not verify: {0}")]
    Verify(#[from] IrRefusal),
    #[error(transparent)]
    State(#[from] StateError),
}

/// One editable script with the same wave tables as the runtime. Keeping
/// the public rule name lets an author start from any wave set.
pub fn editable_source(def: &Def) -> Result<String, ScriptRefusal> {
    crate::validate::definition(def)?;
    let data = wave_module(def)?;
    let directive = format!("use \"{WAVE_MODULE}\"");
    let (before, after) = SOURCE.split_once(&directive)
        .ok_or_else(|| ScriptRefusal::Source(format!("missing {directive}")))?;
    Ok(format!("{before}{data}{after}"))
}

/// Loads the handwritten director with a validated wave set as its data.
pub fn load(def: &Def) -> Result<Ir, ScriptRefusal> {
    crate::validate::definition(def)?;
    let data = wave_module(def)?;

    // Names may contain quotes and backslashes. Definition validation
    // rejects control characters, so these are the only escapes needed.
    let name = def.name.replace('\\', "\\\\").replace('"', r#"\""#);
    let source = SOURCE.replacen("rules \"Firefight\" 1", &format!("rules \"{name}\" 1"), 1);
    let (ir, _) = ::rules::ship_files("firefight.rules", &source, &|file| {
        (file == WAVE_MODULE).then(|| data.clone())
    })
    .map_err(|error| ScriptRefusal::Source(error.to_string()))?;
    Ok(ir)
}

fn wave_module(def: &Def) -> Result<String, ScriptRefusal> {
    let ally_rows = def.rounds.iter().map(|round| round.allies.len()).sum::<usize>();
    let squad_rows = def
        .rounds
        .iter()
        .flat_map(|round| &round.waves)
        .map(|wave| wave.squads.len())
        .sum::<usize>()
        + usize::from(def.bonus.is_some())
        + ally_rows;
    if squad_rows > MAX_TABLE_ROWS {
        return Err(ScriptRefusal::Squads { rows: squad_rows });
    }

    let mut data = format!("teams {}\n", def.teams);
    let largest = def
        .caps
        .live_actors_by_players
        .last()
        .map_or(1, |&(n, _)| n);
    let pool = def.lives.pool_start;
    let constants = [
        ("team_count", u32::from(def.teams)),
        ("shared_lives", u32::from(def.lives.shared)),
        ("start_pool", u32::from(pool)),
        ("second_pool", if def.teams == 2 { u32::from(pool) } else { 0 }),
        ("bonus_lives", u32::from(def.lives.per_round_bonus)),
        ("player_kill_points", u32::from(def.scoring.player_kill)),
        ("assist_share", u32::from(def.scoring.assist)),
        ("largest_roster", u32::from(largest)),
        ("waves_per_round", WAVES_PER_ROUND as u32),
        ("endless", u32::from(def.set.endless)),
        ("set_scale", u32::from(def.set.scale)),
        ("set_skull_count", def.set.skulls.len() as u32),
        ("zero_holds", u32::from(def.lives.zero_holds)),
        ("bonus_on", u32::from(def.bonus.is_some())),
        ("bonus_ticks", def.bonus.as_ref().map_or(0, |b| b.ticks)),
        ("set_rounds", set_rounds(def)),
    ];
    for (name, value) in constants {
        writeln!(data, "const {name} = {value}").unwrap();
    }

    data.push_str("table squads: (kind: Class, per_player: int, minimum: int, maximum: int, preferred: int, tier: int, zone_role: int, arrival: int) = [\n");
    for squad in def.rounds.iter().flat_map(|r| &r.waves).flat_map(|w| &w.squads) {
        let (preferred, role) = drop_columns(squad.drop);
        writeln!(
            data,
            "(\"{}\", {}, {}, {}, {preferred}, {}, {role}, {}),",
            squad.class,
            squad.count.per_player,
            squad.count.min,
            squad.count.max,
            squad.weapon_tier,
            squad.arrival.number(),
        )
        .unwrap();
    }
    // The bonus squad is the last row, after every wave's.
    if let Some(bonus) = &def.bonus {
        let squad = &bonus.squad;
        let (preferred, role) = drop_columns(squad.drop);
        writeln!(
            data,
            "(\"{}\", {}, {}, {}, {preferred}, {}, {role}, {}),",
            squad.class, squad.count.per_player, squad.count.min, squad.count.max, squad.weapon_tier,
            squad.arrival.number(),
        )
        .unwrap();
    }
    // The rounds' allies: a row each, and each round's first row and count.
    // A table needs a row, so a definition with none has one that no
    // round's count reaches.
    data.push_str("]\ntable ally_squads: (kind: Class, per_player: int, minimum: int, maximum: int, preferred: int, tier: int, zone_role: int, arrival: int) = [\n");
    for squad in def.rounds.iter().flat_map(|round| &round.allies) {
        let (preferred, role) = drop_columns(squad.drop);
        writeln!(
            data,
            "(\"{}\", {}, {}, {}, {preferred}, {}, {role}, {}),",
            squad.class,
            squad.count.per_player,
            squad.count.min,
            squad.count.max,
            squad.weapon_tier,
            squad.arrival.number(),
        )
        .unwrap();
    }
    if ally_rows == 0 {
        let class = &def.rounds[0].waves[0].squads[0].class;
        writeln!(data, "(\"{class}\", 0, 1, 1, -1, 0, 0, 1),").unwrap();
    }
    data.push_str("]\ntable ally_rounds: (first: int, count: int) = [\n");
    let mut first = 0;
    for round in &def.rounds {
        writeln!(data, "({first}, {}),", round.allies.len()).unwrap();
        first += round.allies.len();
    }
    data.push_str("]\ntable waves: (first: int, count: int, gap: int) = [\n");
    let mut first = 0;
    for wave in def.rounds.iter().flat_map(|r| &r.waves) {
        let count = wave.squads.len();
        writeln!(data, "({first}, {count}, {}),", wave.gap_ticks).unwrap();
        first += count;
    }
    if def.bonus.is_some() {
        writeln!(data, "({first}, 1, 0),").unwrap();
    }

    data.push_str("]\ntable round_data: (s0: int, s1: int, s2: int, s3: int, s4: int, s5: int, s6: int, s7: int, s8: int) = [\n");
    for round in &def.rounds {
        let row = std::array::from_fn::<_, 9, _>(|i| {
            round.skulls_on.get(i)
                .and_then(|&skull| skull_index(skull))
                .map_or(-1, |index| index as i32)
                .to_string()
        });
        writeln!(data, "({}),", row.join(", ")).unwrap();
    }

    // The set skulls, by `skull_data` row: sets 2, 3 and 4. A table needs a
    // row, so an empty list is one `-1` that `set_skull_count` (0) never reads.
    data.push_str("]\ntable set_skulls: (which: int) = [\n");
    for skull in &def.set.skulls {
        let index = skull_index(*skull).expect("a set skull is one the director knows");
        writeln!(data, "({index}),").unwrap();
    }
    if def.set.skulls.is_empty() {
        data.push_str("(-1),\n");
    }
    data.push_str("]\ntable actor_caps: (actors: int) = [\n");
    for players in 1..=largest {
        writeln!(data, "({}),", def.caps.for_players(players).unwrap_or(0)).unwrap();
    }
    data.push_str("]\ntable class_points: (kind: Class, value: int) = [\n");
    for (class, points) in &def.scoring.by_class {
        writeln!(data, "(\"{class}\", {points}),").unwrap();
    }
    data.push_str("]\ntable difficulties: (multiplier: int) = [\n");
    for difficulty in DIFFICULTIES {
        writeln!(data, "({}),", def.scoring.difficulty_multiplier.get(difficulty)).unwrap();
    }

    data.push_str("]\ntable skull_data: (id: int, bit: int, multiplier: int, scheduled: int) = [\n");
    for (index, skull) in SKULLS.iter().enumerate() {
        let multiplier = def
            .scoring
            .skull_multipliers
            .get(skull)
            .copied()
            .unwrap_or(MULTIPLIER_SCALE);
        // `scheduled`: some round switches it on, so a new set switches it off.
        let scheduled = def.rounds.iter().any(|round| round.skulls_on.contains(skull));
        writeln!(
            data,
            "({}, {}, {multiplier}, {}),",
            *skull as i32,
            1 << index,
            u8::from(scheduled)
        )
        .unwrap();
    }

    // The skulls the bonus round switches on, as places in the skull list.
    data.push_str("]\ntable bonus_skulls: (s0: int, s1: int, s2: int, s3: int, s4: int, s5: int, s6: int, s7: int, s8: int) = [\n");
    let listed = BONUS_SKULLS.map(|skull| SKULLS.iter().position(|entry| *entry == skull));
    let row = std::array::from_fn::<_, 9, _>(|i| {
        listed
            .get(i)
            .copied()
            .flatten()
            .map_or(-1, |index| index as i32)
            .to_string()
    });
    writeln!(data, "({}),", row.join(", ")).unwrap();

    // The points-to-lives table in one row, unused places -1.
    data.push_str("]\ntable bonus_rows: (");
    let names: Vec<String> = (0..MAX_BONUS_ROWS)
        .flat_map(|i| [format!("need{i}: int"), format!("extra{i}: int")])
        .collect();
    data.push_str(&names.join(", "));
    data.push_str(") = [\n(");
    let cells: Vec<String> = (0..MAX_BONUS_ROWS)
        .flat_map(|i| {
            let row = def
                .bonus
                .as_ref()
                .and_then(|bonus| bonus.lives_by_points.get(i));
            match row {
                Some(&(points, lives)) => [points.to_string(), lives.to_string()],
                None => ["-1".to_string(), "0".to_string()],
            }
        })
        .collect();
    data.push_str(&cells.join(", "));
    data.push_str("),\n]\n");
    Ok(data)
}

/// A squad's preferred zone and zone-role mask columns.
fn drop_columns(drop: Drop) -> (i32, i32) {
    match drop {
        Drop::Edge => (-1, 0),
        Drop::PreferZone(zone) => (i32::from(zone), 0),
        Drop::Role(role) => (-1, i32::from(role.bit())),
    }
}

/// Rounds in a set: the bonus round follows each set's last round. A
/// definition is one set until it grows its own (`Def.set`).
fn set_rounds(def: &Def) -> u32 {
    def.rounds.len().max(1) as u32
}

/// The option bits for a match's settings.
pub fn options(ir: &Ir, settings: &Settings) -> u32 {
    let offsets = ir.option_offsets();
    let at = |index: u8| offsets.get(usize::from(index)).copied().unwrap_or(0);
    let difficulty = DIFFICULTIES
        .iter()
        .position(|&d| d == settings.difficulty)
        .unwrap_or(1) as u32;
    let mut bits = difficulty << at(O_DIFFICULTY);
    for (k, skull) in SKULLS.iter().enumerate() {
        if settings.skulls.contains(skull) {
            bits |= 1 << at(O_SKULL0 + k as u8);
        }
    }
    bits
}

/// The match seed to hand the VM so that its generator starts where the
/// Rust director's does (the settings' seed mixed with the definition's
/// hash): the VM mixes in the blob's hash itself ([`::rules::vm::seed`]).
pub fn match_seed(def: &Def, ir: &Ir, seed: u64) -> Result<u64, ScriptRefusal> {
    let prefix = |bytes: &[u8]| {
        let mut b = [0u8; 8];
        b.copy_from_slice(&bytes[..8]);
        u64::from_le_bytes(b)
    };
    Ok(seed ^ prefix(&def.id()?.0) ^ prefix(&ir.id().0))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::director::SQUAD_SLOTS;
    use ::rules::ir::LabelKind;

    use crate::builtin;

    #[test]
    fn every_builtin_loads_verifies_and_hashes_stably() {
        let mut ids = BTreeSet::new();
        for def in builtin::definitions() {
            let ir = load(&def).unwrap();
            assert_eq!(load(&def).unwrap().encode(), ir.encode());
            assert_eq!(Ir::decode(&ir.encode()).unwrap(), ir);
            assert!(::rules::verify::unhostable(&ir).is_none());
            assert!(ir.encode().len() <= ::rules::ir::MAX_IR_BYTES);
            ids.insert(ir.id());
        }
        assert_eq!(ids.len(), builtin::definitions().len());
    }

    #[test]
    fn the_director_bounds_the_kit_zones_and_has_one_record_per_slot() {
        let ir = load(&builtin::definitions()[0]).unwrap();
        let [zones, slots] = ir.labels.as_slice() else {
            panic!("expected drop-zone and squad-slot labels");
        };
        assert_eq!(
            (zones.text.as_str(), zones.kind, zones.min, zones.max),
            (ZONE_LABEL, LabelKind::Object, 0, 12)
        );
        assert_eq!(
            (slots.text.as_str(), slots.kind, slots.min, slots.max),
            (SLOT_LABEL, LabelKind::Object, SQUAD_SLOTS as u16, SQUAD_SLOTS as u16)
        );
    }

    #[test]
    fn options_carry_the_difficulty_and_the_starting_skulls() {
        let ir = load(&builtin::definitions()[0]).unwrap();
        let settings = Settings {
            seed: 0,
            difficulty: Difficulty::Legendary,
            skulls: [Skull::Assassins, Skull::LowGravity].into(),
        };
        assert_eq!(options(&ir, &settings), 3 | 1 << 2 | 1 << 10);
        let normal = Settings {
            seed: 0,
            difficulty: Difficulty::Normal,
            skulls: BTreeSet::new(),
        };
        assert_eq!(options(&ir, &normal), ir.default_options());
    }

    #[test]
    fn a_definition_with_more_squads_than_a_table_holds_is_refused() {
        let mut def = builtin::definitions()[0].clone();
        let mut squad = def.rounds[0].waves[0].squads[0].clone();
        squad.count = crate::Count {
            per_player: 0,
            min: 1,
            max: 1,
        };
        let mut round = def.rounds[0].clone();
        for wave in &mut round.waves {
            wave.squads = vec![squad.clone(); 6];
        }
        def.rounds = vec![round; 9];
        def.rounds.iter_mut().for_each(|r| r.skulls_on.clear());
        assert_eq!(load(&def), Err(ScriptRefusal::Squads { rows: 270 }));
    }
}
