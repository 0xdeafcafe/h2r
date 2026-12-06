use super::*;
use guest_layout::{FlatRam, MemMut};
use sim_players::{Player as Record, PlayersState};

fn record(name: &str, team: i8, unit: u32, local: i16, grace: i16) -> Record {
    let mut r = Record::default();
    r.set_machine([1, 2, 3, 4, 5, 6]);
    r.set_local_user(local);
    r.set_unit(unit);
    let mut units = [0u16; 32];
    for (slot, u) in units.iter_mut().zip(name.encode_utf16()) {
        *slot = u;
    }
    r.set_name_units(units);
    r.set_team(team);
    r.set_spawn_grace(grace);
    r
}

fn state() -> PlayersState {
    let mut s = PlayersState::default();
    s.alloc(record("Alex", 1, 0xe26f_0003, 0, 30)).unwrap();
    let gone = s.alloc(record("Gone", 0, u32::MAX, -1, 0)).unwrap();
    s.alloc(record("Pat", 2, u32::MAX, -1, 5)).unwrap();
    s.delete(gone).unwrap();
    // The globals' local-user map: user 0 is player 0, the rest unmapped.
    s.globals.addr = 0x0050_0000;
    s.globals.record.set_local_users([0, u32::MAX, u32::MAX, u32::MAX]);
    s.first_person.addr = 0x0050_1000;
    s.first_person.bytes[4..8].copy_from_slice(&0xe26f_0003u32.to_le_bytes());
    s.first_person.bytes[8..12].copy_from_slice(&5u32.to_le_bytes());
    s
}

#[test]
fn the_players_list_in_slot_order_without_free_slots() {
    let s = state();
    let listed = players(&s);
    assert_eq!(listed.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Alex", "Pat"]);
    assert_eq!(listed[0].unit, Some(ObjectId(0xe26f_0003)));
    assert_eq!((listed[0].team, listed[0].local_user, listed[0].spawn_grace), (1, Some(0), 30));
    assert_eq!((listed[1].unit, listed[1].local_user, listed[1].machine), (None, None, [1, 2, 3, 4, 5, 6]));
    assert_eq!(listed[1].id, PlayerId(0xec72_0002));
}

#[test]
fn a_leaving_player_is_not_listed() {
    let mut s = state();
    let h = s.players.handle_at(0).unwrap();
    s.players.get_mut(h).unwrap().set_flags(1 << 1);
    let names: Vec<_> = players(&s).into_iter().map(|p| p.name).collect();
    assert_eq!(names, ["Pat"]);
}

#[test]
fn no_players_lists_nobody() {
    assert!(players(&PlayersState::default()).is_empty());
}

#[test]
fn local_users_and_first_person_read_the_blocks() {
    let s = state();
    assert_eq!(local_users(&s), [Some(0), None, None, None]);
    let fp = first_person(&s, 0).unwrap();
    assert_eq!((fp.unit, fp.key), (Some(ObjectId(0xe26f_0003)), 5));
    assert_eq!(first_person(&s, 1).unwrap().unit, Some(ObjectId(0)));
    assert!(first_person(&s, 4).is_none());
    assert_eq!(local_users(&PlayersState::default()), [None; 4]);
}

/// The animation view reads the manager `Object::ANIMATION_MANAGER` names:
/// the graph at `+0x68` and three channels of `0x20` bytes.
#[test]
fn anim_reads_the_manager_channels() {
    let (base, body) = (0x0060_0000u32, 0x0060_0100u32);
    let mut ram = FlatRam::new(base, 0x1000);
    let w = |ram: &mut FlatRam, at: u32, v: &[u8]| ram.write_bytes(at, v).unwrap();
    w(&mut ram, body + Object::ANIMATION_MANAGER.offset, &0x200i16.to_le_bytes());
    let manager = body + 0x200;
    w(&mut ram, manager + 0x68, &0xe000_0007u32.to_le_bytes());
    w(&mut ram, manager, &0xe000_0007u32.to_le_bytes());
    w(&mut ram, manager + 4, &(-1i16).to_le_bytes());
    w(&mut ram, manager + 6, &12i16.to_le_bytes());
    w(&mut ram, manager + 0x1c, &3.5f32.to_le_bytes());
    // Channels 2 and 3 are unset: graph -1.
    w(&mut ram, manager + 0x20, &u32::MAX.to_le_bytes());
    w(&mut ram, manager + 0x40, &u32::MAX.to_le_bytes());
    let a = anim(&ram, Object::at(body)).unwrap().unwrap();
    assert_eq!(a.graph, Some(0xe000_0007));
    assert!(a.channels[0].active());
    assert_eq!((a.channels[0].index, a.channels[0].frame), (12, 3.5));
    assert!(!a.channels[1].active() && !a.channels[2].active());
}

#[test]
fn an_object_without_a_manager_has_no_animation_state() {
    let (base, body) = (0x0060_0000u32, 0x0060_0100u32);
    let mut ram = FlatRam::new(base, 0x1000);
    ram.write_bytes(body + Object::ANIMATION_MANAGER.offset, &(-1i16).to_le_bytes()).unwrap();
    assert!(anim(&ram, Object::at(body)).unwrap().is_none());
}

/// The guest-word reads the HUD made before it read the views: the users'
/// `+0xc` table, the players' table and its datum check, word by word.
mod words {
    use guest_layout::{Mem, Off};

    const USERS: u32 = 0x004e_8c20;
    const PLAYERS: u32 = 0x004e_8c24;
    const PLAYER_SIZE: u32 = 0x21c;

    fn word(m: &dyn Mem, at: u32) -> Option<u32> {
        Off::<u32>::new(0).read(m, at).ok()
    }

    pub fn player_record(m: &dyn Mem, user: u32) -> Option<Option<u32>> {
        let player = if user == u32::MAX {
            u32::MAX
        } else {
            word(m, word(m, USERS)?.checked_add(user.checked_mul(4)?)?.checked_add(0xc)?)?
        };
        if player == u32::MAX {
            return Some(None);
        }
        let table = word(m, word(m, PLAYERS)?.checked_add(0x44)?)?;
        Some(Some(table.checked_add((player & 0xffff) * PLAYER_SIZE)?))
    }

    pub fn player_by_datum(m: &dyn Mem, datum: u32) -> Option<Option<u32>> {
        if datum == u32::MAX {
            return Some(None);
        }
        let table = word(m, PLAYERS)?;
        let index = datum & 0xffff;
        if index as i32 >= word(m, table.checked_add(0x38)?)? as i32 {
            return Some(None);
        }
        let size = word(m, table.checked_add(0x24)?)?;
        let at = word(m, table.checked_add(0x44)?)?.checked_add(size.checked_mul(index)?)?;
        let salt = word(m, at)? as u16 as i16;
        Some((salt != 0 && i32::from(salt) == (datum as i32) >> 16).then_some(at))
    }
}

/// The sim's views answer as the guest-word reads do, over the same
/// memory: the arena image (players scattered where the guest has them) and
/// the pool the views read.
#[test]
fn the_player_views_answer_as_the_guest_word_reads_do() {
    let mut s = state();
    // Users 1 and 2 map to the other two slots, user 3 to a slot past the
    // table, which the word read lets through without a check.
    s.globals.record.set_local_users([0, 2, 0xec71_0001, u32::MAX]);
    s.globals.record.set_local_player_count(3);
    let mem = PlayersMem::new(&s);
    for user in [0, 1, 2, 3, 4, u32::MAX] {
        let sim = local_player(&mem, user).unwrap().map(|p| p.addr);
        let read = words::player_record(&mem, user);
        // The views name four users; the guest read past them (garbage).
        if user < 4 {
            assert_eq!(Some(sim), read, "user {user}");
        } else {
            assert_eq!(sim, None, "user {user}");
        }
    }
    let listed = players(&s);
    let mut datums = vec![u32::MAX, 0, 1, 2, 3, 0x8000_0000, 0xffff_0002, 0x0001_0000];
    datums.extend(listed.iter().map(|p| p.id.0));
    // Stale salts and the freed middle slot.
    datums.extend(listed.iter().map(|p| p.id.0 ^ 0x0100_0000));
    datums.push(0xec71_0001);
    for datum in datums {
        let sim = player_by_datum(&mem, datum).unwrap().map(|p| p.addr);
        assert_eq!(Some(sim), words::player_by_datum(&mem, datum), "datum {datum:#x}");
    }
    assert_eq!(local_player_count(&s), Some(3));
    // A named player resolves, and a free slot's datum does not.
    let alex = listed[0].id.0;
    let player = player_by_datum(&mem, alex).unwrap().unwrap();
    assert_eq!(player.name(&mem).unwrap(), "Alex");
    assert!(player_by_datum(&mem, 0xec71_0001).unwrap().is_none());
}
