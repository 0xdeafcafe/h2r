use super::*;

fn live(machine_index: u16, team: u8, first: u8) -> PlayerIn {
    let mut data = [0; PLAYER_DATA];
    data[TEAM_BYTE] = team;
    data[0] = first;
    PlayerIn {
        machine_index,
        data,
    }
}

/// Teams 0 and 2 play; players 0 (team 2, machine 1) and 3 (team 0,
/// machine 0) are live; machine ids are `0x1000 + k`.
fn inputs() -> Inputs {
    let mut i = Inputs::default();
    i.teams_present[0] = true;
    i.teams_present[2] = true;
    i.players[0] = Some(live(1, 2, 0xa0));
    i.players[3] = Some(live(0, 0, 0xa3));
    for k in 0..16u16 {
        i.machine_ids[usize::from(k)][..2].copy_from_slice(&(0x1000 + k).to_le_bytes());
    }
    i
}

fn id(v: u16) -> Id {
    let mut id = [0; 6];
    id[..2].copy_from_slice(&v.to_le_bytes());
    id
}

#[test]
fn the_record_round_trips() {
    let mut s = State::default();
    s.opened = 1;
    s.opened_at = 0x1234_5678;
    s.teams[3] = TeamRow {
        flag: 1,
        rank: 2,
        score: 9,
    };
    s.players[5].data[7] = 0xee;
    s.players[5].rank = 4;
    s.words[2] = 0x8001;
    s.machines[9] = Machine {
        id: id(7),
        used: 1,
        linked: 1,
        local: 0,
        opener: 1,
        extra: 3,
    };
    let mut w = Writer::new();
    s.write(&mut w);
    let bytes = w.finish();
    let mut r = Reader::new(&bytes);
    assert_eq!(State::read(&mut r), Ok(s));
    assert_eq!(r.end(0), Ok(()));
}

#[test]
fn opening_marks_the_first_used_local_machine() {
    let mut s = State::default();
    s.machines[2] = Machine {
        used: 1,
        local: 1,
        ..Machine::default()
    };
    s.machines[4] = Machine {
        used: 1,
        local: 1,
        ..Machine::default()
    };
    let k = s.begin_open();
    assert_eq!((k, s.opened), (Some(2), 1));
    s.finish_open(0x1234, k);
    assert_eq!(
        (s.opened_at, s.machines[2].opener, s.machines[4].opener),
        (0x1234, 1, 0)
    );
    let mut none = State::default();
    let k = none.begin_open();
    none.finish_open(5, k);
    assert_eq!((k, none.opened, none.opened_at), (None, 1, 5));
}

#[test]
fn teams_and_players_are_copied_and_marked() {
    let mut s = State::default();
    s.words[3] = 0xffff;
    s.teams_and_players(&inputs());
    assert_eq!(
        (s.teams[0].flag, s.teams[1].flag, s.teams[2].flag),
        (1, 0, 1)
    );
    assert_eq!(s.teams_marked, 1);
    assert_eq!((s.players[0].machine, s.players[0].data[0]), (0xff, 0xa0));
    assert_eq!(s.players[1], PlayerRow::default(), "player 1 is not live");
    assert_eq!(s.words[3], 0x8001);
    assert_eq!(s.words[0], 1);
}

#[test]
fn a_player_on_an_unmarked_team_resets_its_row() {
    let mut s = State::default();
    let mut i = Inputs::default();
    i.players[0] = Some(live(0xffff, 5, 0));
    s.teams_marked = 1;
    s.teams[5] = TeamRow {
        flag: 0,
        rank: 3,
        score: 8,
    };
    s.teams_and_players(&i);
    assert_eq!(
        s.teams[5],
        TeamRow {
            flag: 1,
            rank: 0xff,
            score: 0
        }
    );
    // A team byte of -1 names no team.
    let mut i = Inputs::default();
    i.players[1] = Some(live(0xffff, 0xff, 0));
    let mut s = State {
        teams_marked: 1,
        ..State::default()
    };
    s.teams_and_players(&i);
    assert_eq!(s.teams, [TeamRow::default(); TEAMS]);
}

#[test]
fn standings_rank_teams_and_players() {
    let mut s = State::default();
    let mut scores = [-1; TEAMS];
    scores[2] = 7;
    scores[1] = 9;
    let st = Standings {
        teams: vec![(2, 5), (1, -3)],
        players: vec![(3, 4)],
    };
    s.standings(&st, &scores);
    assert_eq!((s.teams[2].rank, s.teams[2].score), (2, 7));
    assert_eq!(
        (s.teams[1].rank, s.teams[1].score),
        (0xff, 9),
        "-3 / 2 is -1"
    );
    assert_eq!(s.players[3].rank, 2);
    let none = Standings {
        teams: vec![(4, 2)],
        players: vec![],
    };
    s.standings(&none, &scores);
    assert_eq!((s.teams[4].rank, s.teams[4].score), (1, 0), "no score is 0");
}

#[test]
fn machines_get_rows_and_unnamed_rows_clear() {
    let mut s = State::default();
    s.machines[5] = Machine {
        id: id(0x1000),
        used: 1,
        ..Machine::default()
    };
    s.machines[9] = Machine {
        id: id(0x7777),
        used: 1,
        extra: 3,
        ..Machine::default()
    };
    s.players[0].used = 1;
    s.players[3].used = 1;
    s.machines(&inputs());
    assert_eq!(s.players[3].machine, 5, "player 3 on machine 0, row 5");
    assert_eq!(
        s.players[0].machine, 0,
        "player 0's machine 1 takes the first free row"
    );
    assert_eq!((s.machines[0].id, s.machines[0].used), (id(0x1001), 1));
    assert_eq!(
        s.machines[9],
        Machine::default(),
        "row 9 was named by no player"
    );
    assert_eq!(s.machines[5].used, 1);
}

#[test]
#[should_panic(expected = "past its 16-id frame copy")]
fn a_machine_index_past_the_frame_copy_panics_by_name() {
    let mut s = State::default();
    let mut i = Inputs::default();
    i.players[0] = Some(live(16, 0, 0));
    s.machines(&i);
}

#[test]
fn links_mark_the_local_machine_and_known_peers() {
    let mut s = State::default();
    for (k, v) in [(0, 0x42), (1, 0x43), (2, 0x44)] {
        s.machines[k] = Machine {
            id: id(v),
            used: 1,
            ..Machine::default()
        };
    }
    let mut session = Session::default();
    session.machines[0] = Some(id(0x43));
    session.machines[1] = Some(id(0x44));
    let mut peers = [Peer::default(); PEERS];
    peers[4] = Peer {
        state: 7,
        flags: 8,
        id: id(0x43),
    };
    peers[6] = Peer {
        state: 2,
        flags: 8,
        id: id(0x44),
    };
    session.peers = Some(peers);
    s.links(&Net {
        local_id: id(0x42),
        session,
    });
    let state = |k: usize| (s.machines[k].linked, s.machines[k].local);
    assert_eq!(state(0), (1, 1));
    assert_eq!(state(1), (1, 0));
    assert_eq!(state(2), (0, 0));
}

#[test]
fn a_session_without_peers_links_no_one() {
    let mut s = State::default();
    s.machines[0] = Machine {
        id: id(1),
        used: 1,
        linked: 1,
        local: 1,
        ..Machine::default()
    };
    s.links(&Net::default());
    assert_eq!((s.machines[0].linked, s.machines[0].local), (0, 0));
}
