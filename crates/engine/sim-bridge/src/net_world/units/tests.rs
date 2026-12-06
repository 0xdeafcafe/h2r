use super::*;
use sim_players::Player;

const UNIT: usize = 0x400;

struct Env {
    shape: WeaponShape,
    scales: MovingScales,
    row_flags: u8,
    mode: u32,
}

impl Default for Env {
    fn default() -> Self {
        Self { shape: WeaponShape::default(), scales: MovingScales { carrying: 2.0, other: 5.0, z: 0.5 }, row_flags: 4, mode: 1 }
    }
}

impl UnitEnv for Env {
    fn weapon_shape(&self, _: u32) -> Option<WeaponShape> {
        Some(self.shape.clone())
    }
    fn rigid_velocity(&self, _: u32) -> Option<[f32; 3]> {
        None
    }
    fn moving_scales(&self) -> MovingScales {
        self.scales
    }
    fn row_flags(&self, _: u32) -> u8 {
        self.row_flags
    }
    fn network_mode(&self) -> u32 {
        self.mode
    }
}

fn object(kind: u8) -> ObjectRecord {
    ObjectRecord::with_core(0, kind, UNIT as u16)
}

/// A unit (type 0) and a weapon (type 2) in its slot 0.
fn scene() -> (ObjectTable, u32, u32) {
    let mut table = ObjectTable::default();
    let weapon = table.alloc(object(2)).unwrap().raw();
    let mut unit = object(0);
    unit.set_body_u8(SLOT_BYTES, 0);
    unit.set_body_u8(SLOT_BYTES + 1, 0xff);
    unit.set_body_u32(SLOT_IDS, weapon);
    unit.set_body_u32(CARRIER_THRESHOLD, NONE);
    unit.set_body_u32(CHAIN, NONE);
    unit.set_body_u32(ENTITY, 77);
    let unit = table.alloc(unit).unwrap().raw();
    (table, unit, weapon)
}

fn units<'a>(table: &'a mut ObjectTable, players: &'a PlayersState, by_entity: &'a HashMap<u32, u32>, env: &'a Env) -> WorldUnits<'a> {
    WorldUnits { objects: table, players, by_entity, env }
}

#[test]
fn the_facts_are_the_weapon_dword_and_the_aux_byte() {
    let (mut table, unit, _) = scene();
    let h = table.at_slot_of(unit).unwrap().0;
    let rec = table.get_mut(h).unwrap();
    rec.set_body_u32(WEAPON_WORD, 0x0203_0001);
    rec.set_body_u8(AUX, 0xfe);
    let (players, map, env) = (PlayersState::default(), HashMap::new(), Env::default());
    let units = units(&mut table, &players, &map, &env);
    assert_eq!(units.facts(unit), UnitFacts { weapons: 0x0203_0001, aux: -2 });
}

#[test]
fn a_unit_without_a_weapon_clears_the_tail() {
    let (mut table, _, _) = scene();
    let (players, map, env) = (PlayersState::default(), HashMap::new(), Env::default());
    let mut out = Forwarded([0xaa; 0x34]);
    units(&mut table, &players, &map, &env).tail(NONE, &[0; 0x28], &mut out);
    assert_eq!(&out.0[0x18..0x1d], &[0; 5]);
    assert_eq!((out.u32(0x20), out.u32(0x24), out.u32(0x28), out.u32(0x2c)), (0, 0, NONE, NONE));
    assert_eq!((out.0[0x30], out.0[0x31]), (0, 0));
}

#[test]
fn a_firing_weapon_marks_its_record_and_a_set_flag_is_taken() {
    let (mut table, unit, weapon) = scene();
    let h = table.at_slot_of(weapon).unwrap().0;
    {
        let w = table.get_mut(h).unwrap();
        // Record 1 is of kind 2 and its state byte is 1; record 0 names state entry 0, whose flag has bit 7.
        w.set_body_u8(WEAPON_RECORD_STATES + 0xc, 1);
        w.set_body_u16(WEAPON_STATES + 4, 0x0081);
    }
    let env = Env {
        shape: WeaponShape { records: vec![TriggerRecord { index: 0, kind: 0 }, TriggerRecord { index: -1, kind: 2 }], states: 1, magazines: vec![] },
        ..Env::default()
    };
    let (players, map) = (PlayersState::default(), HashMap::new());
    let mut out = Forwarded::default();
    units(&mut table, &players, &map, &env).tail(unit, &[0; 0x28], &mut out);
    assert_eq!(out.0[0x19], 1, "weapon 0, record 1");
    assert_eq!(out.0[0x18], 0);
    assert_eq!(out.0[0x30], 1, "the state flag was set");
    assert_eq!(table.get(h).unwrap().body_u16(WEAPON_STATES + 4), 0x0001, "and is cleared");
}

#[test]
fn a_loaded_magazine_sets_the_trigger_and_takes_the_tied_handle() {
    let (mut table, unit, weapon) = scene();
    let h = table.at_slot_of(weapon).unwrap().0;
    table.get_mut(h).unwrap().set_body_u8(WEAPON_RECORD_STATES + 4, 0x20);
    let env = Env {
        shape: WeaponShape { records: vec![TriggerRecord { index: 0, kind: 1 }], states: 0, magazines: vec![1] },
        ..Env::default()
    };
    // The record names the unit with a timer: +0 the handle, +4 a word, +0x1c and +0x20 the timers.
    let mut src = [0u8; 0x28];
    src[0..4].copy_from_slice(&unit.to_le_bytes());
    src[4..8].copy_from_slice(&0x1234u32.to_le_bytes());
    src[0x1c..0x20].copy_from_slice(&0.5f32.to_le_bytes());
    let (players, map) = (PlayersState::default(), HashMap::new());
    let mut out = Forwarded::default();
    units(&mut table, &players, &map, &env).tail(unit, &src, &mut out);
    assert_eq!((out.0[0x18], out.0[0x1c]), (1, 1));
    assert_eq!((out.u32(0x28), out.u32(0x2c)), (77, 0x1234), "the unit's entity and the word");
    assert_eq!((out.f32(0x20), out.f32(0x24)), (0.5, 0.0));
}

#[test]
fn the_network_mode_picks_which_flag_state_ties() {
    let (mut table, unit, weapon) = scene();
    let h = table.at_slot_of(weapon).unwrap().0;
    table.get_mut(h).unwrap().set_body_u8(WEAPON_RECORD_STATES + 4, 0x20);
    let mut src = [0u8; 0x28];
    src[0..4].copy_from_slice(&unit.to_le_bytes());
    src[0x1c..0x20].copy_from_slice(&1.0f32.to_le_bytes());
    let (players, map) = (PlayersState::default(), HashMap::new());
    for (mode, flags, ties) in [(1, 4, true), (1, 0, false), (3, 0, true), (3, 4, false), (5, 4, false)] {
        let env = Env {
            shape: WeaponShape { records: vec![TriggerRecord { index: 0, kind: 1 }], states: 0, magazines: vec![1] },
            row_flags: flags,
            mode,
            ..Env::default()
        };
        let mut out = Forwarded::default();
        units(&mut table, &players, &map, &env).tail(unit, &src, &mut out);
        assert_eq!(out.u32(0x28) != NONE, ties, "mode {mode}, row flags {flags}");
    }
}

#[test]
fn a_fast_unit_is_moving_and_a_still_one_is_not() {
    let (mut table, unit, _) = scene();
    let h = table.at_slot_of(unit).unwrap().0;
    let (players, map, env) = (PlayersState::default(), HashMap::new(), Env::default());
    let set = |table: &mut ObjectTable, v: [f32; 3], flags: u8| {
        let r = table.get_mut(h).unwrap();
        for (k, c) in v.iter().enumerate() {
            r.set_body_u32(VELOCITY + 4 * k, c.to_bits());
        }
        r.set_body_u8(STILL_FLAGS, flags);
    };
    // The unit's `+0x13c` is none: the second threshold (5) applies.
    set(&mut table, [5.0, 0.0, 0.0], 0);
    assert!(units(&mut table, &players, &map, &env).moving(unit), "a speed at the threshold is moving");
    set(&mut table, [4.9, 0.0, 0.0], 0);
    assert!(!units(&mut table, &players, &map, &env).moving(unit));
    set(&mut table, [0.0, 0.0, 10.0], 0);
    assert!(units(&mut table, &players, &map, &env).moving(unit), "z is scaled by 0.5 first");
    set(&mut table, [50.0, 0.0, 0.0], 1);
    assert!(!units(&mut table, &players, &map, &env).moving(unit), "a body that holds still has no speed");
}

#[test]
fn the_players_unit_and_the_tied_lookup() {
    let (mut table, unit, _) = scene();
    let mut players = PlayersState::default();
    let mut p = Player::default();
    p.set_unit(unit);
    let h = players.alloc(p).unwrap();
    let mut map = HashMap::new();
    map.insert(77u32, unit);
    let env = Env::default();
    let mut units = units(&mut table, &players, &map, &env);
    assert_eq!(units.player_unit(h.raw()), unit);
    assert_eq!(units.player_unit(h.raw() + 1), NONE, "a datum with no player");
    assert_eq!((units.tied(77), units.tied(78)), (unit, NONE));
}
