use super::*;
use bots::phantom::State;
use serde_json::json;

fn seater() -> (Phantoms, Seater) {
    let ph = Phantoms::default();
    (ph.clone(), Seater::new(ph, 7))
}

#[test]
fn difficulties_parse_by_name_and_refuse_the_rest() {
    for d in Difficulty::ALL {
        assert_eq!(Difficulty::parse(d.name()).unwrap(), d);
        assert_eq!(Difficulty::parse(&d.label().to_uppercase()).unwrap(), d);
    }
    assert_eq!(Difficulty::default(), Difficulty::Normal);
    let e = Difficulty::parse("impossible").unwrap_err();
    assert!(e.contains("easy, normal, heroic, legendary or mixed"), "{e}");
}

#[test]
fn a_request_is_one_to_fifteen_bots() {
    assert!(Request::new(1, Difficulty::Easy).is_ok());
    assert!(Request::new(15, Difficulty::Mixed).is_ok());
    assert!(Request::new(0, Difficulty::Normal).is_err());
    assert!(Request::new(16, Difficulty::Normal).is_err());
}

#[test]
fn bots_add_seats_that_many_phantoms_with_clanker_names() {
    let (ph, s) = seater();
    let added = s.add(3, Difficulty::Heroic, None).unwrap();
    assert_eq!(added.len(), 3);
    let listed = ph.list();
    assert_eq!(listed.len(), 3);
    for (seat, info) in added.iter().zip(&listed) {
        assert_eq!(seat.handle, info.handle.0);
        assert_eq!(seat.name, info.identity.gamertag);
        assert_eq!(seat.skill, "heroic");
        assert_eq!(info.state, State::Pending, "on the books, joining on the game thread");
        assert!(live_proto::bots::is_local_xuid(live_proto::Xuid(info.identity.xuid)));
        assert!(info.identity.xuid & 0xffff >= u64::from(XUID_BASE), "apart from the page's");
    }
    // The host's roster draw, in order: the same names the seed gives.
    let names = live_proto::bots::names::Draw::new(7).local_roster();
    let tags: Vec<&str> = added.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(tags, names[..3]);
    assert_eq!(s.seated(), added);
}

#[test]
fn mixed_bots_are_normal_heroic_and_easy_in_turn() {
    let (_, s) = seater();
    let added = s.add(4, Difficulty::Mixed, Some(1)).unwrap();
    let skills: Vec<&str> = added.iter().map(|a| a.skill.as_str()).collect();
    assert_eq!(skills, ["normal", "heroic", "easy", "normal"]);
    assert!(added.iter().all(|a| a.team == Some(1)));
}

#[test]
fn names_already_seated_are_skipped() {
    let (ph, s) = seater();
    let first = live_proto::bots::names::Draw::new(7).local_roster()[0].clone();
    ph.add(
        Identity { xuid: 1, gamertag: first.clone() },
        None,
        Box::new(bots::Brain::default()),
    )
    .unwrap();
    let added = s.add(2, Difficulty::Normal, None).unwrap();
    assert!(added.iter().all(|a| a.name != first), "{added:?}");
    let mut tags: Vec<String> = ph.list().into_iter().map(|p| p.identity.gamertag).collect();
    tags.sort();
    tags.dedup();
    assert_eq!(tags.len(), 3);
}

#[test]
fn bots_add_stops_at_the_phantom_seats() {
    let (ph, s) = seater();
    s.add(14, Difficulty::Easy, None).unwrap();
    let e = s.add(2, Difficulty::Easy, None).unwrap_err();
    assert!(e.contains("room for 1 more"), "{e}");
    assert_eq!(ph.list().len(), 14, "nothing seated on a refusal");
    s.add(1, Difficulty::Easy, None).unwrap();
    assert_eq!(ph.list().len(), MAX_PHANTOMS);
    assert!(s.add(1, Difficulty::Easy, None).is_err());
    assert!(s.add(1, Difficulty::Easy, Some(TEAMS)).unwrap_err().contains("team 8"));
}

#[test]
fn bots_remove_takes_off_by_count_name_or_all() {
    let (ph, s) = seater();
    let added = s.add(4, Difficulty::Normal, None).unwrap();
    // The last seated go first.
    let gone = s.remove(&RemoveParams { count: Some(1), ..Default::default() }).unwrap();
    assert_eq!(gone, added[3..]);
    let gone = s
        .remove(&RemoveParams { bots: vec![added[0].name.to_lowercase(), added[1].handle.to_string()], ..Default::default() })
        .unwrap();
    assert_eq!(gone, added[..2]);
    assert_eq!(s.seated(), added[2..3]);
    assert_eq!(ph.list().len(), 1);
    let e = s.remove(&RemoveParams { bots: vec!["Nobody".into()], ..Default::default() }).unwrap_err();
    assert!(e.contains("no bot \"Nobody\""), "{e}");
    assert!(s.remove(&RemoveParams::default()).is_err(), "one selector");
    assert!(s.remove(&RemoveParams { all: true, count: Some(1), ..Default::default() }).is_err());
    s.remove(&RemoveParams { all: true, ..Default::default() }).unwrap();
    assert!(ph.list().is_empty());
    assert!(s.seated().is_empty());
}

#[test]
fn only_its_own_bots_are_removed_and_ones_gone_are_forgotten() {
    let (ph, s) = seater();
    let page = ph
        .add(Identity { xuid: 1, gamertag: "Page Bot".into() }, None, Box::new(bots::Brain::default()))
        .unwrap();
    let added = s.add(2, Difficulty::Normal, None).unwrap();
    ph.remove(PhantomHandle(added[0].handle)).unwrap();
    assert_eq!(s.seated(), added[1..]);
    s.remove(&RemoveParams { all: true, ..Default::default() }).unwrap();
    assert_eq!(ph.list().iter().map(|p| p.handle).collect::<Vec<_>>(), [page]);
}

#[test]
fn bots_add_is_refused_outside_a_hosted_multiplayer_game() {
    let local = NotNow::NotHost(
        "a local game (simulation mode 1, Split Screen): phantoms join System Link and Xbox Live games only".into(),
    );
    // A level boot's local game, a campaign or Split Screen: a game runs
    // and no lobby is up, and the game is not a distributed host's.
    let e = admit(Err(local.clone()), Err(NotNow::Wait)).unwrap_err();
    assert!(e.contains("this console hosts") && e.contains("a local game"), "{e}");
    // The main menu: no game and no lobby.
    let e = admit(Err(NotNow::Wait), Err(NotNow::Wait)).unwrap_err();
    assert!(e.contains("no multiplayer game or pregame lobby"), "{e}");
    // A lobby another console hosts.
    let e = admit(Err(NotNow::Wait), Err(NotNow::NotHost("this console does not host it".into()))).unwrap_err();
    assert!(e.contains("does not host it"), "{e}");
    assert!(admit(Err(NotNow::Wait), Err(NotNow::Full)).unwrap_err().contains("no room"));
    // A hosted game, or a hosted pregame lobby.
    assert!(admit(Ok(0x8100_0000), Err(NotNow::Wait)).is_ok());
    assert!(admit(Err(NotNow::Wait), Ok(0x8100_0000)).is_ok());

    // The method: refused with UNAVAILABLE and nothing seated.
    let (ph, s) = seater();
    let gate = admit(Err(local), Err(NotNow::Wait));
    let e = add_call(json!({"count": 2}), gate, &s).unwrap_err();
    assert_eq!(e.code, code::UNAVAILABLE);
    assert!(ph.list().is_empty());
}

#[test]
fn the_methods_seat_and_take_off_over_the_wire() {
    let (ph, s) = seater();
    let r = add_call(json!({"count": 2, "difficulty": "legendary"}), Ok(()), &s).unwrap();
    let r: SeatsResult = serde_json::from_value(r).unwrap();
    assert_eq!(r.changed.len(), 2);
    assert_eq!(r.seated, r.changed);
    assert!(r.changed.iter().all(|b| b.skill == "legendary"));
    assert_eq!(ph.list().len(), 2);
    for bad in [json!({"count": 0}), json!({"count": 16}), json!({"count": 1, "difficulty": "x"}), json!({"count": 1, "team": 9}), json!({})] {
        let e = add_call(bad.clone(), Ok(()), &s).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{bad}");
    }
    let r = remove_call(json!({"all": true}), &s).unwrap();
    let r: SeatsResult = serde_json::from_value(r).unwrap();
    assert_eq!(r.changed.len(), 2);
    assert!(r.seated.is_empty());
    assert!(ph.list().is_empty());
}
