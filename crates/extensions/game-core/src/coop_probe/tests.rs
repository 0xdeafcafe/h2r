use super::*;
use std::collections::{BTreeMap, HashMap};

/// A sparse byte map standing in for guest memory.
#[derive(Default)]
struct Fake(BTreeMap<u32, u8>);
impl Gm for Fake {
    fn rd(&self, addr: u32, out: &mut [u8]) -> bool {
        for (i, b) in out.iter_mut().enumerate() {
            match self.0.get(&(addr + i as u32)) {
                Some(v) => *b = *v,
                None => return false,
            }
        }
        true
    }
    fn wr(&mut self, addr: u32, data: &[u8]) -> bool {
        for (i, b) in data.iter().enumerate() {
            self.0.insert(addr + i as u32, *b);
        }
        true
    }
}

fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
    let m: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    move |k| m.get(k).cloned()
}

#[test]
fn the_probe_is_off_unless_asked_for() {
    for v in [
        None,
        Some(""),
        Some("0"),
        Some("off"),
        Some("FALSE"),
        Some(" no "),
    ] {
        let e = match v {
            Some(v) => env(&[
                ("H2_COOP_PROBE", v),
                ("H2_COOP_PROBE_MAP", "03a_oldmombasa"),
            ]),
            None => env(&[("H2_COOP_PROBE_MAP", "03a_oldmombasa")]),
        };
        assert_eq!(parse(e), Ok(None), "{v:?}");
    }
    assert!(
        parse(env(&[("H2_COOP_PROBE", "maybe")]))
            .unwrap_err()
            .contains("H2_COOP_PROBE")
    );
}

#[test]
fn map_and_difficulty_have_defaults_and_are_checked() {
    assert_eq!(
        parse(env(&[("H2_COOP_PROBE", "1")])),
        Ok(Some(Config {
            map: DEFAULT_MAP.into(),
            difficulty: Difficulty::Normal
        }))
    );
    assert_eq!(
        parse(env(&[
            ("H2_COOP_PROBE", "on"),
            ("H2_COOP_PROBE_MAP", " 03a_oldmombasa.map "),
            ("H2_COOP_PROBE_DIFFICULTY", "Legendary"),
        ])),
        Ok(Some(Config {
            map: "03a_oldmombasa".into(),
            difficulty: Difficulty::Legendary
        }))
    );
    assert_eq!(
        parse(env(&[
            ("H2_COOP_PROBE", "yes"),
            ("H2_COOP_PROBE_MAP", ""),
            ("H2_COOP_PROBE_DIFFICULTY", "")
        ])),
        Ok(Some(Config {
            map: DEFAULT_MAP.into(),
            difficulty: Difficulty::Normal
        }))
    );
    let e = parse(env(&[
        ("H2_COOP_PROBE", "1"),
        ("H2_COOP_PROBE_DIFFICULTY", "mythic"),
    ]))
    .unwrap_err();
    assert!(e.contains("H2_COOP_PROBE_DIFFICULTY"), "{e}");
}

#[test]
fn only_a_campaign_level_with_ids_is_wanted() {
    let req = level_boot::Request {
        name: "03a_oldmombasa".into(),
        scenario: "scenarios\\solo\\03a_oldmombasa\\03a_oldmombasa".into(),
        campaign: 1,
        map: 5,
        difficulty: Difficulty::Heroic,
        kind: level_boot::Kind::Campaign,
        variant: None,
        options: None,
    };
    assert_eq!(
        Want::from_request(&req),
        Ok(Want {
            name: "03a_oldmombasa".into(),
            campaign: 1,
            map: 5,
            difficulty: 2
        })
    );
    let mp = level_boot::Request {
        kind: level_boot::Kind::Multiplayer,
        ..req.clone()
    };
    assert!(
        Want::from_request(&mp)
            .unwrap_err()
            .contains("not a campaign level")
    );
    let unnamed = level_boot::Request {
        map: u32::MAX,
        ..req
    };
    assert!(Want::from_request(&unnamed).is_err());
}

const S: u32 = 0x0100_0000;

/// A host lobby with `peers` machines and `players` players, not campaign.
fn lobby(peers: u32, players: u32) -> Session {
    Session {
        addr: S,
        state: 4,
        peers,
        players,
        local_peer: 0,
        local_peer_params: 0,
        host_peer: 0,
        class: 1,
        privacy: 0,
        max_peers: 16,
        max_players: 16,
        campaign: u32::MAX,
        map: 80,
        protocol: 2,
        difficulty: 0xffff,
    }
}

fn campaign(s: Session) -> Session {
    Session {
        campaign: 1,
        map: 5,
        difficulty: 1,
        protocol: 1,
        ..s
    }
}

#[test]
fn the_peer_check_is_lifted_only_for_a_two_machine_campaign() {
    assert_eq!(
        peer_bypass(&campaign(lobby(2, 2)), MAX_PLAYERS),
        Bypass::Fake {
            real: 2,
            players: None
        }
    );
    assert_eq!(
        peer_bypass(&campaign(lobby(2, 1)), MAX_PLAYERS),
        Bypass::Fake {
            real: 2,
            players: None
        }
    );
    assert!(
        matches!(peer_bypass(&lobby(2, 2), MAX_PLAYERS), Bypass::Retail(_)),
        "multiplayer stays retail"
    );
    assert!(
        matches!(
            peer_bypass(&campaign(lobby(1, 1)), MAX_PLAYERS),
            Bypass::Retail(_)
        ),
        "one machine"
    );
    assert!(matches!(
        peer_bypass(&campaign(lobby(3, 3)), MAX_PLAYERS),
        Bypass::Refuse(_)
    ));
    assert!(
        matches!(
            peer_bypass(&campaign(lobby(2, 3)), MAX_PLAYERS),
            Bypass::Refuse(_)
        ),
        "player cap"
    );
    let gone = Session {
        state: 2,
        ..campaign(lobby(2, 2))
    };
    assert!(matches!(peer_bypass(&gone, MAX_PLAYERS), Bypass::Retail(_)));
    let ended = Session {
        state: 9,
        ..campaign(lobby(2, 2))
    };
    assert!(matches!(
        peer_bypass(&ended, MAX_PLAYERS),
        Bypass::Retail(_)
    ));
}

fn join(players: u32, difficulty: u16) -> JoinInputs {
    JoinInputs {
        ready: true,
        state: 4,
        privacy: 0,
        players,
        max_players: 16,
        life_cycle: 0,
        difficulty,
    }
}

#[test]
fn joinable_drops_only_the_campaign_clause_and_caps_at_two() {
    // Multiplayer: as retail either way.
    assert!(joinable(&join(1, 0xffff), None));
    assert!(joinable(&join(1, 0xffff), Some(MAX_PLAYERS)));
    // Campaign: retail says no; the probe says yes while one player is in.
    assert!(!joinable(&join(1, 1), None));
    assert!(joinable(&join(1, 1), Some(MAX_PLAYERS)));
    assert!(
        !joinable(&join(2, 1), Some(MAX_PLAYERS)),
        "two players: full"
    );
    // Every other retail clause still holds.
    for j in [
        JoinInputs {
            ready: false,
            ..join(1, 1)
        },
        JoinInputs {
            state: 2,
            ..join(1, 1)
        },
        JoinInputs {
            state: 9,
            ..join(1, 1)
        },
        JoinInputs {
            privacy: 1,
            ..join(1, 1)
        },
        JoinInputs {
            max_players: 1,
            ..join(1, 1)
        },
        JoinInputs {
            life_cycle: 6,
            ..join(1, 1)
        },
        JoinInputs {
            life_cycle: 9,
            ..join(1, 1)
        },
    ] {
        assert!(!joinable(&j, Some(MAX_PLAYERS)), "{j:?}");
        assert!(
            !joinable(
                &JoinInputs {
                    difficulty: 0xffff,
                    ..j
                },
                None
            ),
            "{j:?}"
        );
    }
    assert!(joinable(
        &JoinInputs {
            life_cycle: 5,
            ..join(1, 1)
        },
        Some(MAX_PLAYERS)
    ));
}

fn want() -> Want {
    Want {
        name: "01a_tutorial".into(),
        campaign: 1,
        map: 5,
        difficulty: 1,
    }
}

#[test]
fn the_host_sets_the_lobby_once_a_second_machine_is_in() {
    assert!(
        matches!(host_setup(&lobby(1, 1), &want(), MAX_PLAYERS), Setup::Wait(w) if w.contains("second machine"))
    );
    assert_eq!(host_setup(&lobby(2, 2), &want(), MAX_PLAYERS), Setup::Due);
    assert_eq!(
        host_setup(&campaign(lobby(2, 2)), &want(), MAX_PLAYERS),
        Setup::Done
    );
    assert_eq!(
        host_setup(&campaign(lobby(1, 1)), &want(), MAX_PLAYERS),
        Setup::Done,
        "done needs no guest"
    );
    let hard = Session {
        difficulty: 3,
        ..campaign(lobby(2, 2))
    };
    assert_eq!(
        host_setup(&hard, &want(), MAX_PLAYERS),
        Setup::Due,
        "another difficulty"
    );
    let guest = Session {
        local_peer_params: 1,
        local_peer: 1,
        ..lobby(2, 2)
    };
    assert!(
        matches!(host_setup(&guest, &want(), MAX_PLAYERS), Setup::Wait(w) if w.contains("host"))
    );
    let other_class = Session {
        class: 2,
        ..lobby(2, 2)
    };
    assert!(matches!(
        host_setup(&other_class, &want(), MAX_PLAYERS),
        Setup::Wait(_)
    ));
    assert!(matches!(
        host_setup(&lobby(3, 3), &want(), MAX_PLAYERS),
        Setup::Wait(_)
    ));
    assert!(matches!(
        host_setup(
            &Session {
                state: 1,
                ..lobby(2, 2)
            },
            &want(),
            MAX_PLAYERS
        ),
        Setup::Wait(_)
    ));
}

#[test]
fn the_setup_calls_are_the_menus_two() {
    let [map, difficulty] = setup_calls(&Want {
        difficulty: 3,
        ..want()
    });
    assert_eq!(map.point.base, 0x0019_a6f2);
    assert_eq!((map.esi, map.args, map.eax), (Some(5), [Some(1)], None));
    assert_eq!(difficulty.point.base, 0x0019_a76d);
    assert_eq!(
        (difficulty.eax, difficulty.esi, difficulty.args),
        (Some(3), None, [None])
    );
}

#[test]
fn the_peer_limit_goes_back_to_two_for_a_campaign() {
    // What 0x6e720 leaves a campaign: peer limit 1, player limit 2.
    let one = Session {
        max_peers: 1,
        max_players: 2,
        ..campaign(lobby(2, 2))
    };
    assert_eq!(
        limits_fix(&one, MAX_PLAYERS),
        LimitsFix {
            peers: Some(2),
            players: None
        },
        "two players: only the peer limit, as before"
    );
    assert_eq!(
        limits_fix(
            &Session {
                max_peers: 2,
                ..one
            },
            MAX_PLAYERS
        ),
        LimitsFix::default()
    );
    assert_eq!(
        limits_fix(
            &Session {
                max_peers: 1,
                ..lobby(2, 2)
            },
            MAX_PLAYERS
        ),
        LimitsFix::default(),
        "multiplayer"
    );
    assert_eq!(
        limits_fix(&Session { state: 0, ..one }, MAX_PLAYERS),
        LimitsFix::default()
    );
}

/// The playerless sim lobby (docs/live/sim-bench/sim.md, "The playerless System Link host"): a
/// System Link custom game the host leads with no player of its own, one
/// peer per phantom. Neither the start's peer-count window nor the game
/// limits' campaign fix may touch it, however the co-op arm is set: they
/// would cap a 16-peer custom game at co-op's two.
#[test]
fn co_op_session_hooks_leave_a_playerless_multiplayer_lobby_alone() {
    for (peers, players) in [(5, 4), (16, 15), (2, 1)] {
        let s = Session {
            state: 5,
            max_players: players,
            ..lobby(peers, players)
        };
        for limit in [MAX_PLAYERS, 4, CEILING] {
            assert!(
                matches!(peer_bypass(&s, limit), Bypass::Retail(_)),
                "{peers} peers, limit {limit}"
            );
            assert_eq!(limits_fix(&s, limit), LimitsFix::default());
            // Lowered limits (what 0x6e720 leaves a campaign) stay as retail set them too.
            let low = Session {
                max_peers: 1,
                max_players: 1,
                ..s
            };
            assert_eq!(limits_fix(&low, limit), LimitsFix::default());
        }
    }
}

#[test]
fn a_larger_co_op_lifts_both_limits_to_it() {
    let one = Session {
        max_peers: 1,
        max_players: 2,
        ..campaign(lobby(4, 4))
    };
    assert_eq!(
        limits_fix(&one, 4),
        LimitsFix {
            peers: Some(4),
            players: Some(4)
        }
    );
    assert_eq!(
        limits_fix(&one, CEILING),
        LimitsFix {
            peers: Some(16),
            players: Some(16)
        }
    );
    assert_eq!(
        limits_fix(
            &Session {
                max_peers: 16,
                max_players: 16,
                ..one
            },
            4
        ),
        LimitsFix::default(),
        "never lowered"
    );
}

#[test]
fn a_larger_co_op_shows_the_start_one_peer_and_two_players() {
    // Up to the limit: one peer, and two players when there are more.
    assert_eq!(
        peer_bypass(&campaign(lobby(3, 3)), 4),
        Bypass::Fake {
            real: 3,
            players: Some(3)
        }
    );
    assert_eq!(
        peer_bypass(&campaign(lobby(16, 16)), CEILING),
        Bypass::Fake {
            real: 16,
            players: Some(16)
        }
    );
    assert_eq!(
        peer_bypass(&campaign(lobby(2, 2)), 4),
        Bypass::Fake {
            real: 2,
            players: None
        },
        "two players pass 0x6ee9b as they are"
    );
    // Past the limit: retail refuses.
    assert!(
        matches!(peer_bypass(&campaign(lobby(5, 5)), 4), Bypass::Refuse(w) if w.contains("5 peers"))
    );
    assert!(
        matches!(peer_bypass(&campaign(lobby(4, 5)), 4), Bypass::Refuse(w) if w.contains("5 players"))
    );
    assert!(
        matches!(peer_bypass(&lobby(4, 4), 4), Bypass::Retail(_)),
        "multiplayer"
    );
}

#[test]
fn the_window_puts_both_counts_back() {
    let mut m = Fake::default();
    let s = campaign(lobby(4, 4));
    put_session(&mut m, &s);
    m.set_u32(s.addr + layout::PEERS, 1);
    m.set_u32(s.addr + layout::PLAYERS, START_PLAYER_CHECK);
    let lines = restore_counts(
        &mut m,
        Pending {
            addr: s.addr,
            peers: 4,
            players: Some(4),
        },
        "before OPTIONS_NEW",
    );
    assert_eq!(m.u32(s.addr + layout::PEERS), Some(4));
    assert_eq!(m.u32(s.addr + layout::PLAYERS), Some(4));
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[1].contains("player count back to 4"), "{lines:?}");
    // Two players: only the peers were changed.
    m.set_u32(s.addr + layout::PEERS, 1);
    let lines = restore_counts(
        &mut m,
        Pending {
            addr: s.addr,
            peers: 2,
            players: None,
        },
        "after a refused start",
    );
    assert_eq!(m.u32(s.addr + layout::PEERS), Some(2));
    assert_eq!(m.u32(s.addr + layout::PLAYERS), Some(4), "untouched");
    assert_eq!(lines.len(), 1);
}

#[test]
fn a_larger_co_op_stays_joinable_and_due_up_to_its_limit() {
    let mut j = join(3, 1);
    assert!(joinable(&j, Some(4)));
    assert!(!joinable(&j, Some(MAX_PLAYERS)), "two: full at two");
    j.players = 4;
    assert!(!joinable(&j, Some(4)), "full at the limit");
    assert!(!joinable(&j, None), "retail: never for a campaign");
    assert_eq!(host_setup(&lobby(3, 3), &want(), 4), Setup::Due);
    assert_eq!(host_setup(&lobby(4, 4), &want(), 4), Setup::Due);
    assert!(
        matches!(host_setup(&lobby(5, 5), &want(), 4), Setup::Wait(w) if w.contains("stops at 4"))
    );
}

#[test]
fn the_limit_is_the_hosts_setting_and_a_guest_follows_the_host() {
    let arm = Arm::session();
    assert_eq!(arm.max_players(), CEILING, "the engine's own by default");
    assert_eq!(arm.set_max_players(4), 4);
    assert_eq!(arm.set_max_players(1), MAX_PLAYERS, "held to 2");
    assert_eq!(arm.set_max_players(99), CEILING, "held to 16");
    arm.set_max_players(4);
    let host = campaign(lobby(3, 3));
    assert!(host.is_host());
    assert_eq!(arm.limit_for(&host), 4);
    let guest = Session {
        local_peer: 1,
        ..host
    };
    assert_eq!(arm.limit_for(&guest), CEILING);
    assert_eq!(
        Arm::forced(None).max_players(),
        CEILING,
        "the probe follows it"
    );
}

fn put_session(m: &mut Fake, s: &Session) {
    use layout::*;
    for (o, v) in [
        (STATE, s.state),
        (PEERS, s.peers),
        (PLAYERS, s.players),
        (LOCAL_PEER, s.local_peer),
        (LOCAL_PEER_PARAMS, s.local_peer_params),
        (HOST_PEER, s.host_peer),
        (CLASS, s.class),
        (PRIVACY, s.privacy),
        (MAX_PEERS, s.max_peers),
        (MAX_PLAYERS, s.max_players),
        (CAMPAIGN, s.campaign),
        (MAP, s.map),
        (PROTOCOL, s.protocol),
    ] {
        m.set_u32(s.addr + o, v);
    }
    m.set_u16(s.addr + DIFFICULTY, s.difficulty);
}

#[test]
fn the_session_is_read_through_the_life_cycle() {
    let mut m = Fake::default();
    assert_eq!(read_session(&m), None, "nothing mapped");
    m.wr(points::NETWORK_READY.base, &[0]);
    m.set_u32(points::SQUAD_SESSION.base, S);
    assert_eq!(read_session(&m), None, "not ready");
    m.wr(points::NETWORK_READY.base, &[1]);
    assert_eq!(read_session(&m), None, "session not mapped");
    let s = campaign(lobby(2, 2));
    put_session(&mut m, &s);
    assert_eq!(read_session(&m), Some(s));
    assert!(
        s.describe().contains("peers 2 (max 16), players 2"),
        "{}",
        s.describe()
    );
    assert!(s.describe().contains("protocol 1 (synchronous)"));
    m.set_u32(S + layout::STATE, 0);
    assert_eq!(read_session(&m), None, "state 0: no session");
    m.set_u32(points::SQUAD_SESSION.base, 0);
    assert_eq!(read_session(&m), None);
    // The joinable inputs follow the session.
    m.set_u32(points::SQUAD_SESSION.base, S);
    m.set_u32(S + layout::STATE, 4);
    m.set_u32(LIFE_CYCLE, 7);
    let j = read_join(&m);
    assert_eq!(
        (j.ready, j.players, j.difficulty, j.life_cycle),
        (true, 2, 1, 7)
    );
}

#[test]
fn the_simulation_mode_and_latches_are_reported_on_change() {
    let mut m = Fake::default();
    assert_eq!(read_sim(&m), None);
    let g = 0x0200_0000;
    m.set_u32(points::SIM_GLOBALS.base, g);
    m.set_u32(g + 8, 2);
    m.set_u32(g + 0x28, 77);
    m.wr(g + 0x2c, &[0]);
    let s = read_sim(&m).unwrap();
    assert_eq!(
        s,
        Sim {
            mode: 2,
            update: 77,
            desync: 0,
            ended: 0
        }
    );
    assert_eq!(
        sim_changes(None, s, Some(10)),
        ["simulation mode sync-server (2) at tick 10"]
    );
    assert!(sim_changes(Some(s), s, Some(11)).is_empty());
    let bad = Sim { desync: 1, ..s };
    let l = sim_changes(Some(s), bad, Some(12));
    assert_eq!(l.len(), 1);
    assert!(
        l[0].starts_with("OUT OF SYNC") && l[0].contains("tick 12, update 77"),
        "{l:?}"
    );
    assert!(sim_changes(Some(bad), bad, Some(13)).is_empty(), "once");
    assert_eq!(
        sim_changes(Some(bad), s, None),
        ["the out-of-sync latch cleared"]
    );
    let ended = Sim { ended: 1, ..s };
    assert!(sim_changes(Some(s), ended, Some(14))[0].contains("ended latch"));
    assert_eq!(
        (mode_name(2), role(2), role(3), role(1)),
        ("sync-server", "host", "guest", "local")
    );
    // The world's numbering, from the game's through 0x68da8.
    let names: Vec<_> = (1..=5)
        .map(|game| {
            let world = bots::phantom::session::world_mode(game).unwrap();
            (mode_name(world), role(world))
        })
        .collect();
    assert_eq!(
        names,
        [
            ("local", "local"),
            ("sync-client", "guest"),
            ("sync-server", "host"),
            ("dist-client", "guest"),
            ("dist-server", "host"),
        ]
    );
    assert_eq!((mode_name(0), mode_name(6)), ("none", "?"));
}

#[test]
fn tick_lines_parse_back_as_a_hash_log() {
    let pools = vec![
        lockstep::pools::Pool {
            name: "(head)".into(),
            offset: 0,
            len: 0x10,
        },
        lockstep::pools::Pool {
            name: "cached object render states".into(),
            offset: 0x10,
            len: 0x10,
        },
    ];
    let mut text = format!("{}\n# role host\n", lockstep::pools::LOG_HEADER);
    text += &tick_lines(7, 0xabc, &pools, &[1, 2]);
    text += "# tick 8 checkpoint save\n";
    text += &tick_lines(8, 0xdef, &pools, &[1, 3]);
    let log = lockstep::pools::Log::parse(&text).unwrap();
    assert_eq!(log.ticks.len(), 2);
    assert_eq!(log.ticks[&7]["*"], 0xabc);
    assert_eq!(log.ticks[&8]["cached_object_render_states"], 3);
    assert_eq!(log.notes_at(8), ["checkpoint save"]);
    assert_eq!(tick_lines(1, 2, &[], &[]), "1 * 0000000000000002\n");
}

fn runtime() -> std::sync::Arc<runtime::Runtime> {
    runtime::Runtime::new(
        runtime::Guest::new(),
        runtime::dispatch::Dispatch::default(),
    )
}

#[test]
fn off_adds_nothing() {
    let rt = runtime();
    let mut r = hooks::Registry::new(hooks::Switches::defaults());
    let got = install(
        &rt,
        &mut r,
        None,
        Path::new("/nonexistent"),
        Path::new("/nonexistent"),
    )
    .unwrap();
    assert_eq!(got, Installed::Off);
    let plan = r.build(&hooks::Base).unwrap();
    assert!(!plan.text().contains(ID), "{}", plan.text());
}

#[test]
fn on_it_places_every_hook_in_the_plan() {
    let rt = runtime();
    let mut r = hooks::Registry::new(hooks::Switches::defaults());
    let cfg = Config {
        map: "01a_tutorial".into(),
        difficulty: Difficulty::Normal,
    };
    // No disc here: the level does not resolve, so no host setup, but the
    // rest is placed.
    let got = install(
        &rt,
        &mut r,
        Some(cfg),
        Path::new("/nonexistent/disc.iso"),
        Path::new("/nonexistent"),
    )
    .unwrap();
    assert_eq!(got, Installed::Added { level: None });
    let plan = r.build(&hooks::Base).unwrap();
    let text = plan.text();
    for p in HOOKED {
        assert!(text.contains(p.name), "{} missing:\n{text}", p.name);
    }
    assert!(!text.contains("host lobby setup"), "{text}");
}

#[test]
fn with_a_level_the_host_setup_is_on_the_tick() {
    let mut r = hooks::Registry::new(hooks::Switches::defaults());
    r.add(&Probe::new(Some(want()), PathBuf::from("/nonexistent")))
        .unwrap();
    let text = r.build(&hooks::Base).unwrap().text();
    assert!(text.contains("host lobby setup"), "{text}");
    // It shares the tick with another feature's tick listener.
    let mut r = hooks::Registry::new(hooks::Switches::defaults());
    r.add(&Probe::new(Some(want()), PathBuf::from("/nonexistent")))
        .unwrap();
    r.add(&lockstep::TickObserver(lockstep::Recorder::new(None)))
        .unwrap();
    assert!(r.build(&hooks::Base).is_ok());
    // H2_FEATURES=-coop-probe still turns it off.
    let mut r = hooks::Registry::new(hooks::Switches::parse("-coop-probe").unwrap());
    assert_eq!(
        r.add(&Probe::new(None, PathBuf::from("/nonexistent"))),
        Ok(false)
    );
}

#[test]
fn an_address_overridden_outside_the_plan_refuses_the_probe_cleanly() {
    let rt = runtime();
    rt.edit_dispatch(|d| {
        d.register_override(
            points::SESSION_GAME_START.base,
            "someone-else",
            |_, _, _| unreachable!(),
        );
    });
    let mut r = hooks::Registry::new(hooks::Switches::defaults());
    let cfg = Config {
        map: DEFAULT_MAP.into(),
        difficulty: Difficulty::Normal,
    };
    let got = install(
        &rt,
        &mut r,
        Some(cfg),
        Path::new("/nonexistent"),
        Path::new("/nonexistent"),
    )
    .unwrap();
    let Installed::Refused(why) = got else {
        panic!("{got:?}")
    };
    assert_eq!(why.len(), 1);
    assert!(
        why[0].contains("SESSION_GAME_START") && why[0].contains("someone-else"),
        "{why:?}"
    );
    // Nothing of the probe is in the plan, so the plan installs.
    let plan = r.build(&hooks::Base).unwrap();
    assert!(!plan.text().contains(ID));
    assert_eq!(
        occupied(|a| (a == points::SESSION_GAME_START.base).then(|| "x".to_owned())),
        [format!(
            "SESSION_GAME_START ({:#010x}) has x",
            points::SESSION_GAME_START.base
        )]
    );
    assert!(occupied(|a| (a == points::GAME_TICK.base).then(|| "x".to_owned())).is_empty());
    assert!(occupied(|_| None).is_empty());
}

/// The game-end path can return every tick: the probe said "game end at
/// tick N" on each, thousands of lines. Once a game
/// now, again after the next start.
#[test]
fn game_end_is_said_once_a_game() {
    let mut s = State::default();
    assert!(s.end_first(), "the first return of the end path");
    for _ in 0..1000 {
        assert!(!s.end_first(), "the frames after it");
    }
    s.started();
    assert!(s.end_first(), "the next game's end");
    assert!(!s.end_first());
}

/// docs/runtime/snapshot/snapshots.md: the hooks block a snapshot while armed, while
/// a session start's counts are shown changed, and while a hash log is
/// open; disarmed and idle they don't.
#[test]
fn the_probe_blocks_snapshots_while_armed_mid_start_or_logging() {
    let arm = Arm::session();
    let st = Mutex::new(State::default());
    assert_eq!(probe_live(&arm, &st), None, "disarmed and idle");
    arm.arm(None);
    assert_eq!(
        probe_live(&arm, &st).as_deref(),
        Some("a co-op session has armed the co-op hooks")
    );
    arm.disarm();
    assert_eq!(probe_live(&arm, &st), None);

    lock(&st).pending = Some(Pending {
        addr: 0x1000,
        peers: 2,
        players: None,
    });
    assert_eq!(
        probe_live(&arm, &st).as_deref(),
        Some("a session start's peer count is shown changed")
    );
    lock(&st).pending = None;

    let name = format!("coop-probe-snap-{}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    lock(&st).log = Some(HashLog::open(&dir, "host", &[]).unwrap());
    let why = probe_live(&arm, &st).unwrap();
    assert!(why.starts_with("the co-op hash log "), "{why}");
    lock(&st).log = None;
    assert_eq!(probe_live(&arm, &st), None);
    let _ = std::fs::remove_dir_all(&dir);

    let forced = Arm::forced(None);
    assert_eq!(
        probe_live(&forced, &st).as_deref(),
        Some("the co-op probe is on")
    );
}

/// The co-op over Live features on one plan: none blocks a snapshot until
/// a session arms them; armed, the probe, players and join in progress do.
#[test]
fn the_co_op_features_block_snapshots_only_while_armed() {
    let rt = runtime::Runtime::new(
        runtime::Guest::new(),
        runtime::dispatch::Dispatch::default(),
    );
    let mut r = hooks::Registry::new(hooks::Switches::defaults());
    let arm = install_live(&rt, &mut r, Path::new("/nonexistent"))
        .unwrap()
        .unwrap();
    let plan = r.build(&hooks::Base).unwrap();
    assert_eq!(plan.snapshot_blockers(), Vec::new());
    arm.arm(None);
    let blockers = plan.snapshot_blockers();
    let mut ids: Vec<&str> = blockers.iter().map(|(id, _)| *id).collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        [
            crate::coop_jip::FEATURE,
            LIVE_ID,
            crate::coop_players::FEATURE,
            crate::coop_roster::FEATURE,
        ]
    );
    arm.disarm();
    assert_eq!(plan.snapshot_blockers(), Vec::new());
}

/// A networked campaign session in the lobby, this console hosting.
fn alone(peers: u32, players: u32) -> Session {
    Session {
        state: 5,
        peers,
        players,
        class: 1,
        difficulty: 1,
        ..Session::default()
    }
}

/// docs/live/coop/live-coop-join.md 13.4: a Live co-op host alone is shown two
/// players until OPTIONS_NEW (the co-op byte), and its one peer and one
/// player go back; anything else is the peer bypass as before.
#[test]
fn a_host_alone_starts_a_co_op_game_for_friends_to_join() {
    assert_eq!(
        start_bypass(&alone(1, 1), 2, true),
        Bypass::Fake {
            real: 1,
            players: Some(1)
        }
    );
    // Without the solo start (the probe, or join in progress off): retail.
    assert_eq!(
        start_bypass(&alone(1, 1), 2, false),
        Bypass::Retail("one peer: retail starts it")
    );
    // Split screen on the host (two local players): retail's own co-op.
    assert_eq!(
        start_bypass(&alone(1, 2), 2, true),
        Bypass::Retail("one peer: retail starts it")
    );
    // A local (unnetworked) session, a multiplayer one, a session not in a
    // lobby or game state: never.
    let local = Session {
        class: 0,
        ..alone(1, 1)
    };
    let mp = Session {
        difficulty: NO_DIFFICULTY,
        ..alone(1, 1)
    };
    let gone = Session {
        state: 0,
        ..alone(1, 1)
    };
    for s in [local, mp, gone] {
        assert!(
            matches!(start_bypass(&s, 2, true), Bypass::Retail(_)),
            "{s:?}"
        );
    }
    // Two consoles: the peer bypass, whatever the solo start says.
    for solo in [true, false] {
        assert_eq!(start_bypass(&alone(2, 2), 2, solo), peer_bypass(&alone(2, 2), 2));
    }
    // The window's lines, and the count it puts back.
    assert!(fake_line(1).starts_with("session start: campaign with 1 peer (alone): "));
    assert!(fake_line(1).contains("showing the start 2 players until OPTIONS_NEW"));
    assert_eq!(
        fake_line(3),
        "session start: campaign with 3 peers: showing the start 1 peer until OPTIONS_NEW"
    );
    let mut m = Fake::default();
    let p = Pending {
        addr: 0x1000,
        peers: 1,
        players: Some(1),
    };
    let lines = restore_counts(&mut m, p, "before OPTIONS_NEW");
    assert_eq!(m.u32(0x1000 + layout::PLAYERS), Some(1));
    assert_eq!(m.u32(0x1000 + layout::PEERS), Some(1));
    assert_eq!(lines.len(), 2, "{lines:?}");
}

#[test]
fn only_a_live_co_op_arm_starts_alone() {
    assert!(Arm::session().solo_start(), "join in progress is on by default");
    assert!(!Arm::forced(None).solo_start(), "the probe keeps retail's start");
}

/// The options check wants exactly the listed players the "more than one
/// player" byte promises, one without it and two with it, and the session
/// start gives up on a game it refuses: a squad of three or more is shown
/// its first two listed players, and a console alone, shown two at the
/// start for the byte, is shown the byte clear. All of it goes back, and
/// the lines say what the options hold.
#[test]
fn the_options_check_is_shown_the_players_its_rule_wants() {
    use crate::level_boot::{
        MODE_CAMPAIGN, MODE_MULTIPLAYER, OPT_CAMPAIGN, OPT_MAP, OPT_MODE, OPT_PATH, OPT_PATH_LEN,
        OPT_SPLIT,
    };
    const O: u32 = 0x2000;
    const PATH: &str = "scenarios\\solo\\01a_tutorial\\01a_tutorial";
    let entry = |index: usize| O + options::PLAYERS + index as u32 * options::PLAYER;
    let build = |mode: u32, co_op: u8, listed: usize| {
        let mut m = Fake::default();
        m.set_u32(O + OPT_MODE, mode);
        m.set_u32(O + OPT_CAMPAIGN, 1);
        m.set_u32(O + OPT_MAP, 105);
        m.0.insert(O + OPT_SPLIT, co_op);
        for i in 0..OPT_PATH_LEN {
            m.0.insert(O + OPT_PATH + i, 0);
        }
        for (i, b) in PATH.bytes().enumerate() {
            m.0.insert(O + OPT_PATH + i as u32, b);
        }
        for index in 0..CEILING as usize {
            m.0.insert(entry(index), u8::from(index < listed));
        }
        m
    };
    let described = |listed: usize| {
        format!(
            "options check: mode {MODE_CAMPAIGN}, campaign 1, map 105, {listed} listed, \
             co-op byte 1: {PATH}"
        )
    };

    // Three listed with the byte: the third is hidden until the check answers.
    let mut m = build(MODE_CAMPAIGN, 1, 3);
    let (patch, lines) = hide_players(&mut m, O).unwrap();
    let patch = patch.expect("three players need hiding");
    assert!(
        lines
            == [
                described(3),
                "options check: 3 players: showing the first two until it answers".to_owned()
            ],
        "{lines:?}"
    );
    assert!(apply_options_patch(&mut m, &patch));
    assert_eq!(m.u8(entry(0)), Some(1));
    assert_eq!(m.u8(entry(1)), Some(1));
    assert_eq!(m.u8(entry(2)), Some(0));
    assert_eq!(m.u8(O + OPT_SPLIT), Some(1), "two listed keep the byte");
    assert!(restore_options(&mut m, &patch));
    assert_eq!(m.u8(entry(2)), Some(1), "back");

    // The whole squad: fourteen hidden, each back where it was.
    let mut m = build(MODE_CAMPAIGN, 1, 16);
    m.0.insert(entry(15), 7);
    let (patch, _) = hide_players(&mut m, O).unwrap();
    let patch = patch.unwrap();
    assert_eq!(patch.hidden.len(), 14);
    assert!(apply_options_patch(&mut m, &patch));
    for index in 2..16 {
        assert_eq!(m.u8(entry(index)), Some(0));
    }
    assert!(restore_options(&mut m, &patch));
    assert_eq!(m.u8(entry(15)), Some(7));
    assert_eq!(m.u8(entry(2)), Some(1));

    // Alone with the co-op byte (the solo start's two shown): the byte is
    // shown clear, and put back.
    let mut m = build(MODE_CAMPAIGN, 1, 1);
    let (patch, lines) = hide_players(&mut m, O).unwrap();
    let patch = patch.expect("one player with the byte needs the byte clear");
    assert!(patch.hidden.is_empty());
    assert_eq!(lines[0], described(1), "{lines:?}");
    assert!(
        lines[1].contains("1 player with the co-op byte: showing the byte clear"),
        "{lines:?}"
    );
    assert!(apply_options_patch(&mut m, &patch));
    assert_eq!(m.u8(O + OPT_SPLIT), Some(0));
    assert_eq!(m.u8(entry(0)), Some(1));
    assert!(restore_options(&mut m, &patch));
    assert_eq!(m.u8(O + OPT_SPLIT), Some(1));

    // Retail's own options pass as they are, said and not touched: one
    // alone without the byte, two with it, a multiplayer game's, none listed.
    for (mode, co_op, listed) in [
        (MODE_CAMPAIGN, 0, 1),
        (MODE_CAMPAIGN, 1, 2),
        (MODE_CAMPAIGN, 0, 2),
        (MODE_MULTIPLAYER, 0, 8),
        (MODE_CAMPAIGN, 0, 0),
    ] {
        let mut m = build(mode, co_op, listed);
        let (patch, lines) = hide_players(&mut m, O).unwrap();
        assert!(patch.is_none(), "{mode} {co_op} {listed}");
        assert_eq!(lines.len(), 1, "{mode} {co_op} {listed}: {lines:?}");
        assert!(lines[0].starts_with("options check: mode "), "{lines:?}");
    }
    // Options that cannot be read: nothing.
    assert_eq!(hide_players(&mut Fake::default(), O), None);
}

/// Who asked for a checkpoint revert: the line carries the engine's revert
/// flags (a script's `game_revert` sets the now flag with both kinds, a
/// lost game sets it alone), the lost countdown and the players' dead
/// bytes, each a question mark when it cannot be read.
#[test]
fn a_checkpoint_revert_says_what_asked_for_it() {
    const G: u32 = 0x3000;
    const P: u32 = 0x4000;
    let mut m = Fake::default();
    m.set_u32(points::GAME_GLOBALS.base, G);
    m.set_u32(PLAYERS_GLOBALS, P);
    m.0.insert(G + LOST.0, 1);
    m.set_u32(G + LOST.1, 7);
    m.0.insert(P + 4, 0);
    m.0.insert(P + 5, 1);
    m.0.insert(REVERT_NOW, 1);
    m.0.insert(REVERT_KINDS[0], 1);
    m.0.insert(REVERT_KINDS[1], 1);
    m.0.insert(REVERT_PENDING, 0);
    assert_eq!(
        revert_line(&m),
        "checkpoint revert: flags now 1, kinds 11, pending 0; lost 1, its countdown 7; \
         players dead: all 0, some 1"
    );
    // A lost game: the now flag alone.
    m.0.insert(REVERT_KINDS[0], 0);
    m.0.insert(REVERT_KINDS[1], 0);
    assert!(
        revert_line(&m).starts_with("checkpoint revert: flags now 1, kinds 00, pending 0; lost 1"),
        "{}",
        revert_line(&m)
    );
    // Nothing to read: question marks.
    assert_eq!(
        revert_line(&Fake::default()),
        "checkpoint revert: flags now ?, kinds ??, pending ?; lost ?, its countdown ?; \
         players dead: all ?, some ?"
    );
}

/// What a script's `game_reverted` goes by: the scripts' tick against the
/// reverted tick, with the save request's level and tick; each unreadable
/// word a question mark.
#[test]
fn the_scripts_tick_and_the_reverted_tick_are_said_for_the_first_ticks() {
    const T: u32 = 0x5000;
    let mut m = Fake::default();
    m.set_u32(TIME, T);
    m.set_u32(T + 8, 7);
    m.set_u32(REVERTED_TICK, 7);
    m.set_u32(SAVE_LEVEL, 4);
    m.set_u32(SAVE_TICK, 6);
    assert_eq!(
        reverted_line(&m),
        "scripts: tick 7, reverted tick 7; save level 4, save tick 6"
    );
    assert_eq!(
        reverted_line(&Fake::default()),
        "scripts: tick ?, reverted tick ?; save level ?, save tick ?"
    );
}

/// Right after a revert: the reverted tick it stamped (or -1 while its
/// callbacks never ran), the refused byte it sets when a check turns the
/// slot down, and the re-save path's byte; each unreadable word a question
/// mark.
#[test]
fn a_reverts_aftermath_says_whether_the_slot_was_taken() {
    let mut m = Fake::default();
    m.set_u32(REVERTED_TICK, 1);
    m.0.insert(REVERT_REFUSED, 0);
    m.0.insert(REVERT_RESAVED, 0);
    assert_eq!(
        aftermath_line(&m),
        "revert aftermath: reverted tick 1, refused 0, resaved 0"
    );
    m.set_u32(REVERTED_TICK, u32::MAX);
    m.0.insert(REVERT_REFUSED, 1);
    assert_eq!(
        aftermath_line(&m),
        "revert aftermath: reverted tick -1, refused 1, resaved 0"
    );
    assert_eq!(
        aftermath_line(&Fake::default()),
        "revert aftermath: reverted tick ?, refused ?, resaved ?"
    );
}

#[test]
fn the_hash_line_names_the_tick_and_the_whole_block() {
    assert_eq!(hash_line(120, 0xab), "sim hash at tick 120: 00000000000000ab");
}

#[test]
fn a_hash_is_logged_every_sixty_ticks_and_after_an_event() {
    assert!(says_hash(0, false));
    assert!(says_hash(120, false));
    assert!(!says_hash(61, false));
    assert!(says_hash(61, true), "the tick after a checkpoint or BSP event");
}

#[test]
fn a_guest_gets_its_own_ids_for_the_hosts_level_and_the_host_keeps_its_own() {
    let local = Want { campaign: 14, map: 0x2001, ..want() };
    let guest = |c, m| Session {
        host_peer: 1,
        local_peer: 0,
        campaign: c,
        map: m,
        difficulty: 1,
        ..lobby(2, 2)
    };
    // The session holds the host's ids: ours go over them.
    assert_eq!(local_fix(&guest(9, 0x1001), &local), Some((14, 0x2001)));
    // Already ours, not a campaign, not live: left alone.
    assert_eq!(local_fix(&guest(14, 0x2001), &local), None);
    assert_eq!(local_fix(&Session { difficulty: NO_DIFFICULTY, ..guest(9, 1) }, &local), None);
    assert_eq!(local_fix(&Session { state: 0, ..guest(9, 1) }, &local), None);
    // The host's own session is never rewritten.
    assert_eq!(local_fix(&Session { host_peer: 0, ..guest(9, 1) }, &local), None);
    // Written into memory.
    let mut m = Fake::default();
    assert!(Gm::set_u32(&mut m, S + layout::CAMPAIGN, 9));
    assert!(Gm::set_u32(&mut m, S + layout::MAP, 0x1001));
    assert!(write_local(&mut m, &guest(9, 0x1001), &local));
    assert_eq!((m.u32(S + layout::CAMPAIGN), m.u32(S + layout::MAP)), (Some(14), Some(0x2001)));
    // The arm hands it out while armed and drops it on disarm.
    let arm = Arm::session();
    arm.set_local(Some(local.clone()));
    assert_eq!(arm.local(), None, "not armed yet");
    arm.arm(None);
    assert_eq!(arm.local(), Some(local));
    arm.disarm();
    assert_eq!(arm.local(), None);
}
