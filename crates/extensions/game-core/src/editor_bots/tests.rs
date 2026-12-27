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
    // The main menu: no game and no lobby. The gate names where bots do
    // join: a multiplayer game or lobby, or a co-op campaign this console
    // hosts.
    let e = admit(Err(NotNow::Wait), Err(NotNow::Wait)).unwrap_err();
    assert!(e.contains("no multiplayer game or pregame lobby"), "{e}");
    assert!(e.contains("a co-op campaign it hosts"), "{e}");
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

#[test]
fn a_trained_clanker_is_seated_with_its_numbers_and_its_name() {
    let (ph, s) = seater();
    let tuning = json!({"skill": "heroic", "aggression": 0.8});
    let r = add_call(json!({"count": 2, "name": "Rusty", "tuning": tuning}), Ok(()), &s).unwrap();
    let r: SeatsResult = serde_json::from_value(r).unwrap();
    let named: Vec<(&str, &str)> = r.changed.iter().map(|b| (b.name.as_str(), b.skill.as_str())).collect();
    assert_eq!(named, [("Rusty", "heroic"), ("Rusty2", "heroic")], "the skill is the tuning's");
    let r = add_call(json!({"count": 1, "name": "Rusty", "difficulty": "easy", "tuning": tuning}), Ok(()), &s).unwrap();
    let r: SeatsResult = serde_json::from_value(r).unwrap();
    assert_eq!((r.changed[0].name.as_str(), r.changed[0].skill.as_str()), ("Rusty3", "easy"), "what is said goes first");
    let seated = ph.list().len();
    for bad in [json!({"aggression": 2.0}), json!({"agression": 0.5}), json!({"skill": "godly"})] {
        let e = add_call(json!({"count": 1, "tuning": bad}), Ok(()), &s).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{bad}");
    }
    for bad in ["", "A name of fourteen", "\u{e9}t\u{e9}"] {
        let e = add_call(json!({"count": 1, "name": bad}), Ok(()), &s).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{bad}");
    }
    assert_eq!(ph.list().len(), seated);
}

/// Studio's game with bots on a fake guest: controller 0 signs in before
/// Create, and the lobby starts with its player beside the bots.
mod seated {
    use super::super::host::{self, players};
    use super::super::profile::{self, Source};
    use crate::host_lobby::{CONTROLLER_COUNTDOWN, PlayerlessLobby, SET_VARIANT};
    use crate::sim_glue::hosted::Step;
    use crate::{coop_probe, level_boot, telemetry, variant_ext::SESSION_NETWORK_CLASS};
    use bots::guest;
    use bots::lobby;
    use bots::phantom::session::at::*;
    use guest_layout::entry::{Cx, EntryFuture, GuestCall, Regs, Ret, testing};
    use guest_layout::memory::{GuestMemory, MemFault};
    use guest_layout::points;
    use guest_layout::testing::FakeGuest;

    const S: u32 = 0x8100_0000;
    const GAME: u32 = 0x8200_0000;
    const BUFFER: u32 = 0x8300_0000;
    const WORLD: u32 = 0x8400_0000;
    const TARGET: u32 = 0x8600_0000;
    const MAP: u32 = 50;
    /// A saved profile's handle (no built-in bit), a built-in's, and the
    /// one a create makes.
    const SAVED: u32 = 0x0000_0110;
    const BUILT_IN: u32 = 0x0020_2000;
    const MADE: u32 = 0x0000_0120;
    const RECORD: u32 = 0x0054_e8e0 + profile::SLOT_RECORD;

    fn menu() -> FakeGuest {
        let mut m = FakeGuest::new();
        m.map(S, 0x7900)
            .map(TARGET, 0x7900)
            .put_u32(lobby::TARGET_SESSION, TARGET)
            .map(GAME, 0x2000)
            .map(BUFFER, 0x1000)
            .map(WORLD, 0x1000)
            .map(guest::slot(0), guest::SLOT_STRIDE * 4)
            .put_u32(points::GAME_GLOBALS.base, GAME)
            .put_u32(points::SIM_GLOBALS.base, WORLD)
            .put_u8(GAME + 0x1120, 1)
            .put_u32(GAME + telemetry::layout::OPTIONS, level_boot::MODE_MAINMENU)
            .put_u8(lobby::NETWORKING, 1)
            .put_u8(lobby::LOBBY_ON, 1)
            .put_u32(lobby::SESSION, S);
        for port in 0..4 {
            m.put_u32(guest::slot(port) + guest::SLOT_LOCAL_USER, u32::MAX);
        }
        m
    }

    fn level() -> level_boot::Request {
        level_boot::Request {
            name: "ascension".into(),
            scenario: r"scenarios\multi\ascension\ascension".into(),
            campaign: u32::MAX,
            map: MAP,
            difficulty: level_boot::Difficulty::Normal,
            kind: level_boot::Kind::Multiplayer,
            variant: None,
            options: None,
        }
    }

    fn utf16(name: &str) -> Vec<u8> {
        name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
    }

    fn read_utf16(m: &dyn GuestMemory, at: u32) -> String {
        let units: Vec<u16> = (0..32)
            .map(|i| m.u16(at + 2 * i).unwrap())
            .take_while(|&u| u != 0)
            .collect();
        String::from_utf16_lossy(&units)
    }

    /// What the data dir holds: controller 0's last profile and the saved
    /// profiles the list finds.
    #[derive(Clone, Copy)]
    struct Disk {
        last: Option<u32>,
        listed: &'static [u32],
    }

    /// The profile UI's calls, as retail answers them on `disk`.
    fn profile_reply(disk: Disk, f: &GuestCall, m: &mut dyn GuestMemory) -> Option<u32> {
        Some(match f.target {
            profile::LAST_PROFILE => {
                assert_eq!(f.eax, Some(profile::PORT));
                m.set_u32(f.ecx.unwrap(), disk.last.unwrap_or(u32::MAX)).unwrap();
                u32::from(disk.last.is_some())
            }
            profile::SAVED_FILES => {
                // Every controller, profiles, no built-ins.
                assert_eq!((f.args[0], f.args[1], f.args[4]), (0xff, 0, 0));
                assert!(m.u16(f.args[2]).unwrap() as usize >= disk.listed.len());
                for (i, &h) in disk.listed.iter().enumerate() {
                    m.set_u32(f.args[3] + 4 * i as u32, h).unwrap();
                }
                m.set_u16(f.args[2], disk.listed.len() as u16).unwrap();
                0
            }
            profile::CREATE_PROFILE => {
                assert_eq!(f.args[0], profile::PORT);
                assert_eq!(read_utf16(m, f.args[1]), profile::STUDIO);
                MADE
            }
            profile::RECORD_RESET => {
                assert_eq!((f.eax, f.edx), (Some(profile::PORT), Some(RECORD)));
                m.set_u32(RECORD, 0).unwrap();
                m.set_u32(RECORD + 4, u32::MAX).unwrap();
                m.write(RECORD + 8, &[0; 0x1e0]).unwrap();
                0
            }
            profile::RECORD_LOAD => {
                assert_eq!(f.esi, Some(RECORD));
                let file = f.edi.unwrap();
                let name = match file {
                    SAVED => "Halo0001",
                    MADE => profile::STUDIO,
                    other => panic!("loaded file {other:#x}"),
                };
                m.write(RECORD + 0x10, &utf16(name)).unwrap();
                m.set_u32(RECORD + 4, file).unwrap();
                1
            }
            profile::REMEMBER => {
                assert_eq!(f.eax, Some(profile::PORT));
                assert_eq!(f.args, [RECORD + 0x10]);
                0
            }
            profile::RECORD_SIGN_IN => {
                assert_eq!((f.esi, f.ebx), (Some(RECORD), Some(0)));
                // PROFILE_SIGN_IN(slot, block, file): the block to +0x18,
                // the profile flag, a local user.
                let block = m.bytes(RECORD + 8, 0x1e0).unwrap();
                let slot = guest::slot(0);
                m.write(slot + 0x18, &block).unwrap();
                m.set_u32(slot, guest::SLOT_PROFILE).unwrap();
                m.set_u32(slot + guest::SLOT_LOCAL_USER, 0).unwrap();
                0
            }
            _ => return None,
        })
    }

    /// The System Link Create path's calls.
    fn lobby_reply(f: &GuestCall, m: &mut dyn GuestMemory) -> u32 {
        match f.target {
            t if t == points::BROWSER_CREATE_SQUAD.base => {
                assert!(guest::signed_in(m, 0).unwrap(), "controller 0 signs in before Create");
                m.set_u32(S + STATE, 5).unwrap();
                m.set_u32(S + SESSION_NETWORK_CLASS, 1).unwrap();
                m.set_u32(S + PEER_COUNT, 1).unwrap();
                m.set_u32(S + CLASS, 1).unwrap();
                m.set_u32(S + PROTOCOL, 2).unwrap();
                m.set_u32(S + MAX_PLAYERS, 16).unwrap();
                m.set_u32(lobby::SESSION_TYPE, 1).unwrap();
                1
            }
            t if t == points::LOBBY_MODE_SET.base => 0,
            t if t == points::LOBBY_SET_MAP.base => {
                m.set_u32(S + coop_probe::layout::MAP, f.esi.unwrap()).unwrap();
                1
            }
            level_boot::VARIANT_DEFAULTS => 0,
            t if t == SET_VARIANT.base => {
                let raw = m.bytes(BUFFER, level_boot::VARIANT_SIZE as usize).unwrap();
                m.write(S + VARIANT, &raw).unwrap();
                1
            }
            t if t == points::LOBBY_START_STATE.base => lobby::READY,
            CONTROLLER_COUNTDOWN => {
                // Controller 0 has a local user: retail's own countdown.
                assert_eq!(f.eax, Some(0));
                assert_ne!(m.u32(guest::slot(0) + guest::SLOT_LOCAL_USER), Ok(u32::MAX));
                1
            }
            other => panic!("unexpected guest call {other:#x}"),
        }
    }

    fn reply(disk: Disk) -> impl FnMut(&GuestCall, &mut dyn GuestMemory) -> Regs {
        move |f, m| Regs {
            eax: profile_reply(disk, f, m).unwrap_or_else(|| lobby_reply(f, m)),
            ..Default::default()
        }
    }

    fn player(m: &mut dyn GuestMemory, slot: u32, peer: u32, name: &str) -> Result<(), MemFault> {
        let p = S + PLAYERS + slot * PLAYER_SIZE;
        m.set_u32(p + P_PEER, peer)?;
        m.write(p + P_EFFECTIVE, &utf16(name))?;
        let mask = m.u32(S + PLAYER_MASK)? | (1 << slot);
        m.set_u32(S + PLAYER_COUNT, mask.count_ones())?;
        m.set_u32(S + PLAYER_MASK, mask)
    }

    #[test]
    fn the_last_patrol_can_leave_only_the_owned_private_incursion_round_open() {
        use bots::phantom::{PhantomHandle, machine_id, session};
        use crate::health::CACHE_MAP_NAME;

        let test = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                let level = level();
                let mut lobby = PlayerlessLobby::seated();
                let mut step = Step::Create;
                for _ in 0..8 {
                    if step == Step::Start {
                        break;
                    }
                    step = host::advance(&cx, &level, step, 0, BUFFER, &mut lobby).await?.0;
                }
                assert_eq!(step, Step::Start);
                let owner = lobby.owned_squad();
                let mut m = menu();
                m.put(CACHE_MAP_NAME, b"incursion\0")
                    .put_u32(points::GAME_TIME.base, BUFFER)
                    .put_u8(points::NETWORK_READY.base, 1)
                    .put_u32(GAME + guest::OPTIONS, guest::MODE_MULTIPLAYER)
                    .put_u32(WORLD + SIM_MODE, session::WORLD_DIST_SERVER)
                    .put_u32(lobby::SESSION_TYPE, 3)
                    .put_u32(S + STATE, session::STATE_LIVE)
                    .put_u32(S + SESSION_NETWORK_CLASS, crate::variant_ext::SYSTEM_LINK)
                    .put_u32(S + CLASS, 4)
                    .put_u32(S + VARIANT + VARIANT_FLAGS, 1)
                    .put_u32(S + PEER_COUNT, 1);
                player(&mut m, 0, 0, "Studio")?;
                assert!(host::patrol_round(&m, owner));
                let peer = S + PEERS + PEER_SIZE + PEER_MAC;
                m.put_u32(S + PEER_COUNT, 2).put(peer, &machine_id(PhantomHandle(1)));
                player(&mut m, 1, 1, "Clanker")?;
                assert!(host::patrol_round(&m, owner));
                m.put(peer, &[0; 6]);
                assert!(!host::patrol_round(&m, owner), "remote peer");
                m.put_u32(S + PEER_COUNT, 1).put_u32(S + PLAYER_COUNT, 1).put_u32(S + PLAYER_MASK, 1);
                assert!(host::patrol_round(&m, owner), "last defender retired");
                assert!(!host::patrol_round(&m, None));
                m.put(CACHE_MAP_NAME, b"coagulation\0");
                assert!(!host::patrol_round(&m, owner));
                m.put(CACHE_MAP_NAME, b"incursion\0").put_u32(S + VARIANT + VARIANT_FLAGS, 0);
                assert!(!host::patrol_round(&m, owner));
                Ok(Ret::new(1, 0))
            })
        };
        let disk = Disk { last: None, listed: &[BUILT_IN, SAVED] };
        let run = testing::run(&test, menu(), Regs::default(), reply(disk));
        assert_eq!(run.result.unwrap(), Ret::new(1, 0));
    }

    #[test]
    fn the_editor_host_signs_in_before_create_then_starts_with_one_local_and_the_bots() {
        const BOTS: usize = 2;
        let test = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                let level = level();
                let mut lobby = PlayerlessLobby::seated();
                // Create's first tick signs controller 0 in, and only that.
                let (step, why) =
                    host::advance(&cx, &level, Step::Create, BOTS, BUFFER, &mut lobby).await?;
                assert_eq!(step, Step::Create);
                assert!(why.unwrap().contains("\"Halo0001\""));
                assert!(lobby.owned_squad().is_none(), "no squad yet");
                // Then the System Link Create path, the profile kept.
                let mut step = step;
                for _ in 0..8 {
                    if step == Step::Start {
                        break;
                    }
                    step = host::advance(&cx, &level, step, BOTS, BUFFER, &mut lobby).await?.0;
                }
                assert_eq!(step, Step::Start);
                // The bots' peers join with a player each; every peer
                // has the map.
                cx.write(|m| -> Result<(), MemFault> {
                    m.set_u32(S + PEER_COUNT, 1 + BOTS as u32)?;
                    for p in 0..=BOTS as u32 {
                        m.set_u32(S + PEERS + p * PEER_SIZE + PEER_MAP_STATUS, 3)?;
                    }
                    player(m, 3, 1, "Clanker A")?;
                    player(m, 4, 2, "Clanker B")
                })?;
                let (held, why) =
                    host::advance(&cx, &level, Step::Start, BOTS, BUFFER, &mut lobby).await?;
                assert_eq!(held, Step::Start);
                assert_eq!(
                    why.as_deref(),
                    Some("2 of 3 seats have a player"),
                    "the bots alone do not start it"
                );
                // The session adds controller 0's player on this
                // machine's own peer (0): one local and the bots.
                cx.write(|m| player(m, 0, 0, "Halo0001"))?;
                assert_eq!(players(BOTS), 3);
                let (started, why) =
                    host::advance(&cx, &level, Step::Start, BOTS, BUFFER, &mut lobby).await?;
                assert_eq!((started, why), (Step::Loading, None));
                Ok(Ret::new(1, 0))
            })
        };
        let disk = Disk { last: None, listed: &[BUILT_IN, SAVED] };
        let run = testing::run(&test, menu(), Regs::default(), reply(disk));
        assert_eq!(run.result.unwrap(), Ret::new(1, 0));
        let targets: Vec<u32> = run.calls.iter().map(|c| c.target).collect();
        let create = targets.iter().position(|&t| t == points::BROWSER_CREATE_SQUAD.base).unwrap();
        let signed = targets.iter().position(|&t| t == profile::RECORD_SIGN_IN).unwrap();
        assert!(signed < create, "sign-in before Create: {targets:x?}");
        assert_eq!(targets.iter().filter(|&&t| t == profile::RECORD_SIGN_IN).count(), 1, "signed in once");
        assert!(!targets.contains(&profile::CREATE_PROFILE), "the saved profile is used");
        assert!(targets.contains(&CONTROLLER_COUNTDOWN));
        assert!(guest::signed_in(&run.guest, 0).unwrap());
    }

    /// Signs controller 0 in on `disk`: where the profile came from, its
    /// name, and every call made.
    fn sign_in(disk: Disk, m: FakeGuest) -> (Source, String, Vec<u32>) {
        let out = std::sync::Arc::new(std::sync::Mutex::new(None));
        let keep = out.clone();
        let test = move |cx: Cx| -> EntryFuture {
            let keep = keep.clone();
            Box::pin(async move {
                let who = profile::sign_in(&cx, BUFFER + 0x800).await?;
                *keep.lock().unwrap() = Some((who.source, who.name));
                Ok(Ret::new(1, 0))
            })
        };
        let run = testing::run(&test, m, Regs::default(), reply(disk));
        assert_eq!(run.result.unwrap(), Ret::new(1, 0));
        let (source, name) = out.lock().unwrap().take().unwrap();
        (source, name, run.calls.iter().map(|c| c.target).collect())
    }

    #[test]
    fn no_profile_is_made_when_the_data_dir_has_one() {
        // Controller 0's last profile.
        let (source, name, calls) = sign_in(Disk { last: Some(SAVED), listed: &[] }, menu());
        assert_eq!((source, name.as_str()), (Source::Last, "Halo0001"));
        assert!(!calls.contains(&profile::SAVED_FILES));
        assert!(!calls.contains(&profile::CREATE_PROFILE));
        // No last profile: the first saved one, built-ins passed over.
        let (source, name, calls) = sign_in(Disk { last: None, listed: &[BUILT_IN, SAVED] }, menu());
        assert_eq!((source, name.as_str()), (Source::Saved, "Halo0001"));
        assert!(!calls.contains(&profile::CREATE_PROFILE));
        // A last profile that is a built-in is not the user's either.
        let (source, _, calls) = sign_in(Disk { last: Some(BUILT_IN), listed: &[SAVED] }, menu());
        assert_eq!(source, Source::Saved);
        assert!(!calls.contains(&profile::CREATE_PROFILE));
        // Signed in already: nothing is called.
        let mut signed = menu();
        signed.put_u32(guest::slot(0), guest::SLOT_PROFILE).put(guest::slot(0) + 0x20, &utf16("Mine"));
        let (source, name, calls) = sign_in(Disk { last: None, listed: &[] }, signed);
        assert_eq!((source, name.as_str(), calls.len()), (Source::Already, "Mine", 0));
    }

    #[test]
    fn an_empty_data_dir_gets_a_studio_profile_through_the_create_path() {
        let (source, name, calls) = sign_in(Disk { last: None, listed: &[BUILT_IN] }, menu());
        assert_eq!((source, name.as_str()), (Source::Created, profile::STUDIO));
        assert_eq!(
            calls,
            [
                profile::LAST_PROFILE,
                profile::SAVED_FILES,
                profile::CREATE_PROFILE,
                profile::RECORD_RESET,
                profile::RECORD_LOAD,
                profile::REMEMBER,
                profile::RECORD_SIGN_IN,
            ]
        );
    }
}

/// The editor's game with bots registers the host and Forge together
/// (`--editor --bots N`). Both hook the tick `before` and `last`, so the
/// plan needs an order between them: without one it refuses the boot.
/// Forge is a stand-in with Forge's id and its kind of hook, since this
/// crate cannot depend on the Forge one.
#[test]
fn the_hosts_tick_hook_is_ordered_inside_forges() {
    use hooks::{Builder, BuildError, Feature, Manifest, TickFlow};

    struct ForgeTick;
    impl Feature for ForgeTick {
        fn manifest(&self) -> Manifest {
            Manifest::new(crate::feature_ids::FORGE, "Forge's before-tick hook")
                .doc("docs/extensions/forge/forge-design.md")
        }

        fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
            b.tick()
                .before("park the Forge body's biped", |_| Ok(TickFlow::Continue))
                .last()
                .after_feature("sim-metrics");
            Ok(())
        }
    }

    let level = crate::level_boot::Request {
        name: "ascension".into(),
        scenario: r"scenarios\multi\ascension\ascension".into(),
        campaign: u32::MAX,
        map: 305,
        difficulty: crate::level_boot::Difficulty::Normal,
        kind: crate::level_boot::Kind::Multiplayer,
        variant: None,
        options: None,
    };
    let mut features = hooks::Registry::new(hooks::Switches::defaults());
    assert!(features.add(&ForgeTick).unwrap(), "the stand-in is on");
    let host = host::EditorHost::new(level).unwrap();
    assert!(features.add(&host).unwrap(), "the host is on");
    let plan = features
        .build(&hooks::Base)
        .map_err(|conflicts| panic!("the editor's game with bots would not boot: {conflicts:?}"))
        .unwrap();
    // The tick's rows in run order: the outer `before` runs first.
    let order: Vec<(&str, &str)> = plan.tick_rows.iter().map(|r| (r.feature, r.label)).collect();
    let position = |feature: &str, label: &str| {
        order
            .iter()
            .position(|(f, l)| *f == feature && *l == label)
            .unwrap_or_else(|| panic!("{feature}: {label} is not a tick row: {order:?}"))
    };
    let forge = position(crate::feature_ids::FORGE, "park the Forge body's biped");
    let bots = position(host::FEATURE, "editor bots: System Link host");
    assert!(forge < bots, "Forge's park runs outside the host's: {order:?}");
}
