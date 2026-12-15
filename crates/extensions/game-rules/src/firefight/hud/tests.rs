use std::collections::BTreeSet;

use ::firefight::director::{Kill, SQUAD_SLOTS};
use crate::rules::firefight::{FirefightHost, GameState, PlayerSeen, ZoneSeen};
use ::firefight::{
    Caps, Command, Count, Def, Difficulty, DifficultyMultipliers, Drop, FORMAT, Outcome,
    Round, Scoring, Settings, Side, Skull, SquadSpec, Wave,
};

use super::*;
use hud_kit_core::views::firefight as ff;

/// A match: every element as the blob says.
const M: Scope = Scope::Match;

/// `rounds` rounds of five waves, each of three one-actor squads, two ticks
/// apart: a match the director finishes in a few hundred ticks.
fn small_def(shared: bool, rounds: usize) -> Def {
    let waves = || {
        (0..5)
            .map(|wave| Wave {
                squads: (0..3)
                    .map(|_| SquadSpec {
                        class: "elite".into(),
                        count: Count {
                            per_player: 1,
                            min: 1,
                            max: 1,
                        },
                        drop: Drop::Edge,
                        weapon_tier: 0,
                        side: Side::Enemy,
                        arrival: ::firefight::Arrival::Auto,
                    })
                    .collect(),
                boss: wave == 4,
                gap_ticks: 2,
            })
            .collect::<Vec<_>>()
    };
    Def {
        format: FORMAT,
        name: "Hud".into(),
        teams: 1,
        set: ::firefight::SetRules::finite(),
        // Each skull is switched on by one round only.
        rounds: [Skull::Famine, Skull::BlackEye, Skull::Ghost, Skull::Catch, Skull::Mythic]
            .into_iter()
            .take(rounds)
            .map(|skull| Round {
                waves: waves(),
                skulls_on: vec![skull],
                allies: Vec::new(),
            })
            .collect(),
        lives: ::firefight::Lives {
            pool_start: 6,
            per_round_bonus: 2,
            shared,
            zero_holds: false,
        },
        caps: Caps {
            live_actors_by_players: vec![(4, 8)],
        },
        scoring: Scoring {
            by_class: [("elite".into(), 100)].into(),
            player_kill: 0,
            difficulty_multiplier: DifficultyMultipliers {
                easy: 1_000,
                normal: 1_000,
                heroic: 1_000,
                legendary: 1_000,
            },
            skull_multipliers: [(Skull::Famine, 1_100)].into(),
            assist: 250,
        },
        bonus: None,
    }
}

/// [`small_def`] for two teams.
fn two_team_def(shared: bool, rounds: usize) -> Def {
    ::firefight::builtin::with_teams(small_def(shared, rounds), 2)
}

fn director(def: Def) -> FirefightHost {
    FirefightHost::start(
        def,
        Settings {
            seed: 7,
            difficulty: Difficulty::Normal,
            skulls: BTreeSet::new(),
        },
    )
    .unwrap()
}

/// The players alive, each on game team `slot % 2` (one team ignores it),
/// and `kills` Elites killed this tick.
fn seen(players: &[u8], alive: [u16; SQUAD_SLOTS], kills: Vec<Kill>) -> GameState {
    GameState {
        players: players
            .iter()
            .map(|&slot| PlayerSeen {
                slot,
                alive: true,
                team: slot % 2,
            })
            .collect(),
        actors_alive_by_squad: alive,
        zones: vec![
            ZoneSeen {
                seen: false,
                distance: 100,
                team_distance: [100, 100],
                roles: ::firefight::ALL_ZONE_ROLES,
            };
            3
        ],
        kills,
        player_kills: Vec::new(),
        ship: Default::default(),
        pods: Default::default(),
    }
}

/// What a match shows, tick by tick: the host's mode, and a client's, which
/// has only the host's bytes.
struct Played {
    stages: BTreeSet<u8>,
    /// Every banner the client's feed showed.
    banners: BTreeSet<String>,
    /// Every banner the blobs announced, shown or not: a banner queued
    /// behind another is replaced by the next announcement, and these
    /// waves clear in ten ticks.
    announced: BTreeSet<String>,
    boss_spawn: bool,
    ticks: u32,
    finished: Option<Outcome>,
    /// The banners shown, in order, each once.
    shown: Vec<String>,
    /// The last tick's values.
    last: Option<Values>,
    /// The client's feed, for ticks past the match's end.
    feed: Feed,
}

/// Plays the director against a scripted game in which every placed squad
/// lives ten ticks and is killed by the first player. At each tick the
/// client's mode and view must equal the host's, from the encoded bytes
/// alone; a feed on the client's mode shows the banners.
fn play(mut d: FirefightHost, players: &[u8], local: u8) -> Played {
    let mut alive = [0u16; SQUAD_SLOTS];
    let mut placed_at = [0u32; SQUAD_SLOTS];
    let mut out = Played {
        stages: BTreeSet::new(),
        banners: BTreeSet::new(),
        announced: BTreeSet::new(),
        boss_spawn: false,
        ticks: 0,
        finished: None,
        shown: Vec::new(),
        last: None,
        feed: Feed::default(),
    };
    let mut prev: Option<Mode> = None;
    for tick in 0..4_000u32 {
        let mut kills = Vec::new();
        for slot in 0..SQUAD_SLOTS {
            if alive[slot] > 0 && tick >= placed_at[slot] + 10 {
                for _ in 0..alive[slot] {
                    kills.push(Kill {
                        class: "elite".into(),
                        killer: Some(players[0]),
                        assist: None,
                    });
                }
                alive[slot] = 0;
            }
        }
        for command in d.step(tick, &seen(players, alive, kills)) {
            match command {
                Command::PlaceSquad { slot, count, .. } => {
                    alive[usize::from(slot)] = count;
                    placed_at[usize::from(slot)] = tick;
                }
                Command::Finish { outcome } => out.finished = Some(outcome),
                _ => {}
            }
        }
        let host = Mode::of(&d, players.len() as u8, out.finished).unwrap();
        let blob = host.encode();
        assert!(blob.len() <= MAX_BLOB, "{} bytes", blob.len());
        let client = Mode::decode(&blob).unwrap();
        assert_eq!(client, host, "tick {tick}");
        assert_eq!(view(&client, local, M), view(&host, local, M), "tick {tick}");
        for screen in Screen::ALL {
            let at = |m: &Mode| layout::layout(m, local, M, screen, Some("WAVE 1"));
            assert_eq!(at(&client), at(&host), "tick {tick} {screen:?}");
        }
        out.announced.extend(
            banners::events(prev.as_ref(), &client, local, skull_name)
                .iter()
                .map(Banner::text),
        );
        prev = Some(client.clone());
        let values = out.feed.tick(Some(Ok(client.clone())), local, M, Screen::Full);
        if let Some(b) = values.get(ff::BANNER).filter(|b| b.shown) {
            out.banners.insert(b.text.clone());
            if out.shown.last() != Some(&b.text) {
                out.shown.push(b.text.clone());
            }
        }
        out.last = Some(values);
        out.stages.insert(host.stage as u8);
        out.boss_spawn |= host.stage == Stage::Spawning && host.boss;
        out.ticks = tick;
        if out.finished.is_some() {
            break;
        }
    }
    out
}

/// A client given only the encoded mode draws what the host draws, at every
/// tick of a whole match: [`view`] and [`Mode::decode`] take bytes and a
/// roster slot and nothing else, and the feed's banners come from the
/// blobs of the match.
#[test]
fn the_hud_reads_only_the_mode_blob() {
    let played = play(director(small_def(true, 2)), &[0], 0);
    assert_eq!(
        played.finished,
        Some(Outcome::Won),
        "{} ticks",
        played.ticks
    );
    for stage in [
        Stage::Warmup,
        Stage::Spawning,
        Stage::Fighting,
        Stage::Intermission,
        Stage::Won,
    ] {
        assert!(played.stages.contains(&(stage as u8)), "{stage:?}");
    }
    assert!(played.boss_spawn, "a boss wave spawned");
    for banner in ["BOSS WAVE", "WAVE CLEAR", "ROUND COMPLETE", "VICTORY"] {
        assert!(
            played.banners.contains(banner),
            "{banner}: {:?}",
            played.banners
        );
    }
    // Round one's skull comes on with its first wave, so the feed shows
    // the skull and the first wave waits behind it; the blobs announce it.
    assert!(played.announced.contains("WAVE 1"), "{:?}", played.announced);

    // Two teams, a player each: the first scores every kill, so its team
    // wins at the end; each viewer reads its own team's pool.
    for local in [0, 1] {
        let played = play(director(two_team_def(true, 2)), &[0, 1], local);
        assert_eq!(played.finished, Some(Outcome::TeamWon { team: 0 }));
        assert!(played.stages.contains(&(Stage::Team0Won as u8)));
        assert!(played.banners.contains("RED TEAM WINS"), "{:?}", played.banners);
        assert!(played.boss_spawn);
    }
    // The signature says it: bytes and a slot in, values out.
    let _: fn(&[u8]) -> Result<Mode, Error> = Mode::decode;
    let _: fn(&Mode, u8, Scope) -> Values = view;
}

/// With lives not shared each player's own count is in the blob, and each
/// client reads its own.
#[test]
fn each_player_reads_their_own_lives_from_the_blob() {
    let played = play(director(small_def(false, 1)), &[0, 3], 3);
    assert_eq!(played.finished, Some(Outcome::Won));
    let mut d = director(small_def(false, 1));
    d.step(0, &seen(&[0, 3], [0; SQUAD_SLOTS], Vec::new()));
    let mode = Mode::of(&d, 2, None).unwrap();
    assert_eq!(mode.lives, Lives::Each(vec![(0, 6), (3, 6)]));
    let blob = mode.encode();
    let mine = view(&Mode::decode(&blob).unwrap(), 3, M);
    assert_eq!(mine.get(ff::LIVES).unwrap().text, "6");
    let absent = view(&Mode::decode(&blob).unwrap(), 5, M);
    assert!(!absent.get(ff::LIVES).unwrap().shown, "no count, no line");
}

#[test]
fn more_players_than_the_blob_holds_are_refused_by_name() {
    let mut d = director(small_def(false, 1));
    let slots: Vec<u8> = (0..9).collect();
    d.step(0, &seen(&slots, [0; SQUAD_SLOTS], Vec::new()));
    assert_eq!(Mode::of(&d, 9, None), Err(Error::TooManyPlayers(9)));
    assert!(Error::TooManyPlayers(9).to_string().contains("9 players"));
}

fn sample_mode() -> Mode {
    Mode {
        stage: Stage::Fighting,
        round: 1,
        rounds: 3,
        wave: 2,
        waves: 5,
        boss: false,
        left: 9,
        skulls: 0,
        set: 0,
        endless: false,
        bonus_left: 0,
        total: 12,
        score: 3_400,
        lives: Lives::Shared(4),
        teams: None,
    }
}

/// [`sample_mode`] for two teams: slots 1 and 3 on the second.
fn two_team_mode() -> Mode {
    Mode {
        lives: Lives::Teams([6, 2]),
        score: 0,
        teams: Some(Teams {
            scores: [450, 1_100],
            second: 0b1010,
        }),
        ..sample_mode()
    }
}

#[test]
fn mode_blobs_round_trip_within_the_channel_limit() {
    let shared = sample_mode();
    assert_eq!(shared.encode().len(), 26);
    assert_eq!(Mode::decode(&shared.encode()), Ok(shared));
    let each = Mode {
        boss: true,
        lives: Lives::Each(
            (0..MAX_EACH as u8)
                .map(|s| (s, u16::from(s) * 100))
                .collect(),
        ),
        ..sample_mode()
    };
    let bytes = each.encode();
    assert_eq!(bytes.len(), 42);
    assert!(bytes.len() <= MAX_BLOB);
    assert_eq!(Mode::decode(&bytes), Ok(each.clone()));
    // Two teams: their points and members, then the team pools or each
    // player's own lives.
    let teams = two_team_mode();
    assert_eq!(teams.encode().len(), 34);
    assert_eq!(Mode::decode(&teams.encode()), Ok(teams.clone()));
    let teams_each = Mode {
        lives: each.lives.clone(),
        ..teams
    };
    let bytes = teams_each.encode();
    assert_eq!(bytes.len(), 48);
    assert!(bytes.len() <= MAX_BLOB);
    assert_eq!(Mode::decode(&bytes), Ok(teams_each));
    for stage in [Stage::Team0Won, Stage::Team1Won, Stage::Draw] {
        let over = Mode {
            stage,
            ..two_team_mode()
        };
        assert_eq!(Mode::decode(&over.encode()), Ok(over));
    }
}

#[test]
fn a_blob_it_does_not_understand_is_refused() {
    let good = sample_mode().encode();
    let mut v = good.clone();
    v[0] = 1;
    assert_eq!(Mode::decode(&v), Err(Error::Version(1)));
    assert!(matches!(
        Mode::decode(&good[..good.len() - 1]),
        Err(Error::Length { .. })
    ));
    let mut long = good.clone();
    long.push(0);
    assert!(matches!(Mode::decode(&long), Err(Error::Length { .. })));
    assert!(matches!(Mode::decode(&[]), Err(Error::Length { .. })));
    assert!(matches!(
        Mode::decode(&[0; MAX_BLOB + 1]),
        Err(Error::Length { .. })
    ));
    let field = |at: usize, value: u8| {
        let mut v = good.clone();
        v[at] = value;
        Mode::decode(&v)
    };
    assert_eq!(field(1, 11), Err(Error::Field("stage")));
    // A two-team stage in a blob of one team.
    for stage in [Stage::Team0Won, Stage::Team1Won, Stage::Draw] {
        assert_eq!(field(1, stage as u8), Err(Error::Field("stage")));
    }
    assert_eq!(field(2, 3), Err(Error::Field("round")));
    assert_eq!(field(3, 13), Err(Error::Field("round")));
    assert_eq!(field(4, 5), Err(Error::Field("wave")));
    assert_eq!(field(5, 17), Err(Error::Field("wave")));
    assert_eq!(field(6, 4), Err(Error::Field("flags")));
    // A set past the first needs an endless definition; one team only.
    assert_eq!(field(13, 1), Err(Error::Field("set")));
    assert!(field(6, 2).is_ok());
    let mut two = two_team_mode().encode();
    two[6] |= 2;
    assert_eq!(Mode::decode(&two), Err(Error::Field("flags")));
    assert_eq!(field(TEAM_COUNT, 0), Err(Error::Field("teams")));
    assert_eq!(field(TEAM_COUNT, 3), Err(Error::Field("teams")));
    // A skull Firefight never turns on (Envy, index 0; a bit past 16).
    assert_eq!(field(9, 1), Err(Error::Field("skulls")));
    assert_eq!(field(12, 0x80), Err(Error::Field("skulls")));
    // Two teams named with no room for their part.
    assert!(matches!(field(TEAM_COUNT, 2), Err(Error::Length { .. })));
    assert_eq!(field(HEAD + 4, 3), Err(Error::Field("lives")));
    // Team pools in a blob of one team, and one pool in a blob of two.
    assert_eq!(field(HEAD + 4, LIVES_TEAMS), Err(Error::Field("lives")));
    let mut teams = two_team_mode().encode();
    teams[HEAD + TEAMS] = LIVES_SHARED;
    assert!(Mode::decode(&teams).is_err());
    // Per-player lives: more slots than the blob holds, and counts missing.
    let mut each = Mode {
        lives: Lives::Each(vec![(1, 1), (2, 2)]),
        ..sample_mode()
    }
    .encode();
    // Nine slots named.
    each[HEAD + 5] = 0xff;
    each[HEAD + 6] = 0x01;
    assert_eq!(Mode::decode(&each), Err(Error::Field("lives")));
    // Three slots named with two counts behind them.
    each[HEAD + 5] = 0b111;
    each[HEAD + 6] = 0;
    assert!(matches!(Mode::decode(&each), Err(Error::Length { .. })));
}

/// With two teams each viewer reads its own team's pool, and the end
/// names the winner or a draw. The plate has the points: the HUD has no
/// score line.
#[test]
fn two_teams_show_each_viewer_its_teams_lives() {
    let m = two_team_mode();
    let red = view(&m, 0, M);
    let blue = view(&m, 3, M);
    assert_eq!(red.get(ff::LIVES).unwrap().text, "6");
    assert_eq!(blue.get(ff::LIVES).unwrap().text, "2");
    assert!(red.get("ff.score").is_none());
    for (stage, banner) in [
        (Stage::Team0Won, "RED TEAM WINS"),
        (Stage::Team1Won, "BLUE TEAM WINS"),
        (Stage::Draw, "DRAW"),
    ] {
        let over = view(
            &Mode {
                stage,
                ..two_team_mode()
            },
            3,
            M,
        );
        assert_eq!(over.get(ff::BANNER).unwrap().text, banner);
        assert!(!over.get(ff::LIVES).unwrap().shown, "{banner}");
    }
    assert_eq!(Stage::team_won(0), Stage::Team0Won);
    assert_eq!(Stage::team_won(1), Stage::Team1Won);
}

/// The director's two teams reach the blob: the team pools, the points
/// and the second team's slots.
#[test]
fn the_directors_two_teams_reach_the_blob() {
    let mut d = director(two_team_def(true, 1));
    d.step(0, &seen(&[0, 1, 3], [0; SQUAD_SLOTS], Vec::new()));
    let mode = Mode::of(&d, 3, None).unwrap();
    assert_eq!(mode.lives, Lives::Teams([6, 6]));
    assert_eq!(
        mode.teams,
        Some(Teams {
            scores: [0, 0],
            second: 0b1010
        })
    );
    let draw = Mode::of(&d, 3, Some(Outcome::Draw)).unwrap();
    assert_eq!(draw.stage, Stage::Draw);
    let won = Mode::of(&d, 3, Some(Outcome::TeamWon { team: 1 })).unwrap();
    assert_eq!(won.stage, Stage::Team1Won);
}

/// What the block says, stage by stage: the lives' count, the enemies,
/// the round and the wave as pips with the set beside them, the same as
/// words where pips cannot show them, and the ending banner. The plate
/// has the score.
#[test]
fn each_stage_has_its_words() {
    let text = |m: &Mode| -> Vec<String> {
        let v = view(m, 0, M);
        [ff::LIVES, ff::ENEMIES, ff::WAVE, ff::ROUND, ff::SET, ff::BANNER]
            .into_iter()
            .map(|id| {
                let x = v.get(id).unwrap();
                format!("{id}={}", if x.shown { x.text.as_str() } else { "-" })
            })
            .collect()
    };
    // The pips as a viewer reads them, left to right, the rounds then the
    // waves: `x` done, `X` the one that is on, `o` still to come.
    let pips = |m: &Mode| -> (String, String) {
        let s = state_of(&layout::layout(m, 0, M, Screen::Full, None));
        let read = |steps: &[Option<ff::Step>]| -> String {
            steps
                .iter()
                .rev()
                .flatten()
                .map(|step| match step {
                    ff::Step::Done => 'x',
                    ff::Step::Current => 'X',
                    ff::Step::ToCome => 'o',
                })
                .collect()
        };
        (read(&s.rounds), read(&s.waves))
    };
    let both = |rounds: &str, waves: &str| (rounds.to_owned(), waves.to_owned());
    // Round 2 of 3, wave 3 of 5, four lives, nine enemies.
    assert_eq!(
        text(&sample_mode()),
        ["ff.lives=4", "ff.enemies=Enemies 9", "ff.wave=-", "ff.round=-", "ff.set=-", "ff.banner=-"]
    );
    assert_eq!(pips(&sample_mode()), both("xXo", "xxXoo"));
    let boss = Mode {
        stage: Stage::Spawning,
        wave: 4,
        boss: true,
        ..sample_mode()
    };
    assert_eq!(text(&boss)[1], "ff.enemies=Enemies 9", "a wave is on");
    assert_eq!(pips(&boss), both("xXo", "xxxxX"));
    let first = Mode {
        round: 0,
        wave: 0,
        ..sample_mode()
    };
    assert_eq!(pips(&first), both("Xoo", "Xoooo"));
    // A definition of two rounds has two round pips.
    let short = Mode {
        round: 1,
        rounds: 2,
        ..sample_mode()
    };
    assert_eq!(pips(&short), both("xX", "xxXoo"));
    let won = Mode {
        stage: Stage::Won,
        left: 0,
        ..sample_mode()
    };
    assert_eq!(
        text(&won),
        ["ff.lives=-", "ff.enemies=-", "ff.wave=-", "ff.round=-", "ff.set=-", "ff.banner=VICTORY"]
    );
    assert_eq!(pips(&won), both("", ""));
    let lost = Mode {
        stage: Stage::Lost,
        ..won.clone()
    };
    assert_eq!(text(&lost)[5], "ff.banner=GAME OVER");
    // Between waves: no enemies while no wave is on, the rest stays, and a
    // banner is an event, not a stage.
    let between = Mode {
        stage: Stage::Intermission,
        left: 0,
        ..sample_mode()
    };
    assert_eq!(
        text(&between),
        ["ff.lives=4", "ff.enemies=-", "ff.wave=-", "ff.round=-", "ff.set=-", "ff.banner=-"]
    );
    assert_eq!(pips(&between), both("xXo", "xxXoo"));
    // A bonus round shows its clock in the wave's place and the round as
    // words beside it, with no pips, and no enemies even while its wave is
    // on.
    let bonus = Mode {
        stage: Stage::Intermission,
        bonus_left: 1_260,
        total: 2_520,
        ..sample_mode()
    };
    let clock = ["ff.enemies=-", "ff.wave=Bonus 0:42", "ff.round=Round 2 of 3", "ff.set=-"];
    assert_eq!(text(&bonus)[1..5], clock);
    assert_eq!(pips(&bonus), both("", ""));
    let fought = Mode {
        stage: Stage::Fighting,
        ..bonus.clone()
    };
    assert_eq!(text(&fought)[1..5], clock);
    // Sets that repeat name the set left of the round pips.
    let endless = Mode {
        set: 1,
        endless: true,
        round: 0,
        wave: 4,
        ..sample_mode()
    };
    assert_eq!(text(&endless)[2..5], ["ff.wave=-", "ff.round=-", "ff.set=Set 2"]);
    assert_eq!(pips(&endless), both("Xoo", "xxxxX"));
    // More rounds than round pips: the round and the wave are words, and
    // the set's are the round's first.
    let long = Mode {
        round: 6,
        rounds: 12,
        ..sample_mode()
    };
    assert_eq!(text(&long)[2..5], ["ff.wave=Wave 3 of 5", "ff.round=Round 7 of 12", "ff.set=-"]);
    assert_eq!(pips(&long), both("", ""));
    let long_sets = Mode {
        set: 1,
        endless: true,
        ..long.clone()
    };
    assert_eq!(text(&long_sets)[3..5], ["ff.round=Set 2  Round 7 of 12", "ff.set=-"]);
    // More waves than wave pips are words too.
    let waves = Mode {
        wave: 5,
        waves: 6,
        ..sample_mode()
    };
    assert_eq!(text(&waves)[2..4], ["ff.wave=Wave 6 of 6", "ff.round=Round 2 of 3"]);
    assert!(layout::as_pips(&sample_mode()) && !layout::as_pips(&long) && !layout::as_pips(&bonus));
    // The numbers stop at what a slot has room for.
    let many = Mode {
        left: u16::MAX,
        lives: Lives::Shared(u16::MAX),
        ..sample_mode()
    };
    assert_eq!(text(&many)[..2], ["ff.lives=999", "ff.enemies=Enemies 999"]);
    // The plate shows the score: the HUD has no element for it.
    assert!(ff::IDS.iter().all(|id| !id.contains("score")));
    assert!(layout::IDS.iter().all(|id| !id.contains("score")));
}

/// What each screen and scope shows, and where. A half screen is the full
/// screen's block; a quarter is the same block one plate line lower,
/// with no words for the round; the monitor has none of it. A slot is
/// fixed for the screen whatever it shows, so nothing moves from state to
/// state, and all but the pip that is on is steady.
#[test]
fn the_readouts_keep_their_slots_on_every_screen() {
    let endless = Mode {
        set: 1,
        endless: true,
        round: 0,
        wave: 4,
        ..sample_mode()
    };
    // The same match in a definition of twelve rounds: words, not pips.
    let long = Mode {
        rounds: 12,
        ..endless.clone()
    };
    let shown = |v: &Values| -> Vec<&'static str> {
        ff::IDS.into_iter().filter(|id| v.get(id).unwrap().shown).collect()
    };
    let mut pips = vec![ff::LIVES, ff::LIVES_ICON, ff::ENEMIES, ff::SET];
    pips.extend(ff::ROUNDS);
    pips.extend(ff::WAVES);
    for screen in Screen::ALL {
        assert_eq!(shown(&view_on(&endless, 0, M, screen, None)), pips, "{screen:?}");
        let words: &[&str] = if screen == Screen::Quarter {
            &[ff::LIVES, ff::LIVES_ICON, ff::ENEMIES, ff::WAVE]
        } else {
            &[ff::LIVES, ff::LIVES_ICON, ff::ENEMIES, ff::WAVE, ff::ROUND]
        };
        assert_eq!(shown(&view_on(&long, 0, M, screen, None)), words, "{screen:?}");
        let monitor = view_on(&endless, 0, Scope::Monitor, screen, None);
        assert!(shown(&monitor).is_empty(), "{screen:?}");
    }
    use hud_kit_core::motion::Motion;
    let v = view(&sample_mode(), 0, M);
    for id in [ff::LIVES, ff::LIVES_ICON, ff::ENEMIES, ff::WAVES[3], ff::WAVES[0]] {
        assert_eq!(v.get(id).unwrap().motion, Motion::None, "{id}");
    }
    // Wave 3 of 5 is on: the third pip from the left blinks as it arrives.
    assert_eq!(v.get(ff::WAVES[2]).unwrap().motion, Motion::Arrive);
    // The slots at 640 by 480, from the frame's bottom right corner
    // (592, 444): the lower line's top is 91 above it, the upper's 112,
    // the skull row's 132. The wave's words end 6 short of the corner and
    // a picture's cell 5.
    let r = layout::Rect::new;
    let l = layout::layout(&endless, 0, M, Screen::Full, None);
    let at = |id: &str| l.iter().find(|e| e.id == id).unwrap().rect;
    assert_eq!(at(layout::LIVES), r(592 - 19 - 27, 444 - 91, 27, 21));
    assert_eq!(at(layout::LIVES_ICON), r(592 - 5 - 12, 444 - 86, 12, 12));
    assert_eq!(at(layout::ENEMIES), r(592 - 56 - 85, 444 - 91, 85, 21));
    assert_eq!(at(layout::WAVE), r(592 - 6 - 92, 444 - 112, 92, 21));
    assert_eq!(at(layout::ROUND), r(592 - 108 - 156, 444 - 112, 156, 21));
    assert_eq!(at(layout::SET), r(592 - 87 - 51, 444 - 112, 51, 21));
    assert_eq!(at(layout::WAVE_PIP_IDS[0]), r(592 - 5 - 8, 444 - 106, 8, 10));
    assert_eq!(at(layout::WAVE_PIP_IDS[4]), r(592 - 37 - 8, 444 - 106, 8, 10));
    assert_eq!(at(layout::ROUND_PIP_IDS[0]), r(592 - 51 - 10, 444 - 106, 10, 10));
    assert_eq!(at(layout::ROUND_PIP_IDS[2]), r(592 - 71 - 10, 444 - 106, 10, 10));
    assert_eq!(at(layout::SKULL_IDS[0]), r(592 - 5 - 20, 444 - 132, 20, 20));
    assert_eq!(at(layout::SKULL_IDS[6]), r(592 - 125 - 20, 444 - 132, 20, 20));
    // A half screen: the same block from its own corner (592, 222).
    assert_eq!(layout::slot(layout::ROUND, Screen::Half), Some(r(592 - 108 - 156, 222 - 112, 156, 21)));
    assert_eq!(layout::slot(layout::LIVES_ICON, Screen::Half), Some(r(592 - 17, 222 - 86, 12, 12)));
    // A quarter, from (296, 222): one plate line lower, and no words for
    // the round.
    let q = layout::layout(&endless, 0, M, Screen::Quarter, None);
    let ids: Vec<_> = q.iter().map(|e| e.id).collect();
    let want: Vec<_> = layout::IDS.into_iter().filter(|id| *id != layout::ROUND).collect();
    assert_eq!(ids, want);
    let at = |id: &str| q.iter().find(|e| e.id == id).unwrap().rect;
    assert_eq!(at(layout::LIVES), r(296 - 19 - 27, 222 - 77, 27, 21));
    assert_eq!(at(layout::LIVES_ICON), r(296 - 17, 222 - 72, 12, 12));
    assert_eq!(at(layout::ENEMIES), r(296 - 56 - 85, 222 - 77, 85, 21));
    assert_eq!(at(layout::WAVE), r(296 - 6 - 92, 222 - 98, 92, 21));
    assert_eq!(at(layout::SET), r(296 - 87 - 51, 222 - 98, 51, 21));
    assert_eq!(at(layout::WAVE_PIP_IDS[0]), r(296 - 13, 222 - 92, 8, 10));
    assert_eq!(at(layout::ROUND_PIP_IDS[2]), r(296 - 81, 222 - 92, 10, 10));
    assert_eq!(at(layout::SKULL_IDS[0]), r(296 - 25, 222 - 118, 20, 20));
    assert_eq!(layout::slot(layout::ROUND, Screen::Quarter), None);
    // No state moves an element off its slot, and no words outgrow theirs.
    for (name, m) in states() {
        for screen in Screen::ALL {
            for e in layout::layout(&m, 0, M, screen, None) {
                if e.kind == layout::Kind::Line {
                    continue;
                }
                assert_eq!(Some(e.rect), layout::slot(e.id, screen), "{name} {screen:?} {}", e.id);
                if e.kind == layout::Kind::Text {
                    let room = layout::longest(e.id).unwrap().chars().count();
                    assert!(e.text.chars().count() <= room, "{name}: {:?}", e.text);
                }
            }
        }
    }
}

/// The lives are a count beside their mark. The last life blinks three
/// times as it appears, count and mark; none left is the warning colour,
/// steady, and the hollow mark.
#[test]
fn the_last_life_and_none_flash() {
    use hud_kit_core::motion::Motion;
    let lives = |n: u16| {
        let m = Mode {
            lives: Lives::Shared(n),
            ..sample_mode()
        };
        let v = view(&m, 0, M);
        (v.get(ff::LIVES).unwrap().clone(), v.get(ff::LIVES_ICON).unwrap().clone())
    };
    let (two, mark) = lives(2);
    assert_eq!((two.text.as_str(), two.style, two.motion), ("2", Style::Normal, Motion::None));
    assert!(mark.shown && mark.fill == 1.0 && mark.motion == Motion::None);
    let (one, mark) = lives(1);
    assert_eq!((one.text.as_str(), one.motion), ("1", Motion::Arrive));
    assert!(mark.shown && mark.fill == 1.0 && mark.motion == Motion::Arrive);
    let (none, mark) = lives(0);
    assert_eq!(none.text, "0");
    assert_eq!(
        none.style,
        Style::Flash(hud_kit_core::model::Pulse::TimeWarning)
    );
    assert_eq!(none.motion, Motion::None);
    assert!(mark.shown && mark.fill == 0.0 && mark.motion == Motion::None);
}

/// Every blob gives the kit HUD's one layout: a value for each of its
/// elements and nothing else, in every stage, lives kind, viewer and
/// screen.
#[test]
fn every_blob_gives_the_kits_one_layout() {
    let hud = ff::hud();
    let mut modes = vec![sample_mode(), two_team_mode()];
    for stage in Stage::ALL {
        let base = if stage.two_teams_only() {
            two_team_mode()
        } else {
            sample_mode()
        };
        modes.push(Mode { stage, ..base });
    }
    modes.push(Mode {
        lives: Lives::Each(vec![(0, 3), (2, 1)]),
        ..sample_mode()
    });
    for m in &modes {
        for local in [0, 1, 3, 7] {
            for scope in [M, Scope::Biped, Scope::Monitor] {
                for screen in Screen::ALL {
                    let v = view_on(m, local, scope, screen, Some("WAVE 3"));
                    assert_eq!(
                        v.layout_problems(&hud),
                        Vec::<String>::new(),
                        "{m:?} {local} {scope:?} {screen:?}"
                    );
                }
            }
        }
    }
}

/// The feed: no match hides the HUD; a match's first blob shows no banner,
/// a new round does; an unreadable blob hides it and forgets the banners.
#[test]
fn the_feed_publishes_the_view_and_the_banners_a_change_begins() {
    let hidden = ff::hidden();
    let mut f = Feed::default();
    assert_eq!(f.tick(None, 0, M, Screen::Full), hidden);
    let values = f.tick(Some(Ok(sample_mode())), 0, M, Screen::Full);
    assert_eq!(values, view(&sample_mode(), 0, M), "the first blob begins nothing");
    let next = Mode {
        stage: Stage::Spawning,
        round: 2,
        wave: 0,
        ..sample_mode()
    };
    let values = f.tick(Some(Ok(next.clone())), 0, M, Screen::Full);
    assert_eq!(values.get(ff::BANNER).unwrap().text, "ROUND 3");
    assert_eq!(values, view_on(&next, 0, M, Screen::Full, Some("ROUND 3")));
    let values = f.tick(Some(Err(Error::Version(1))), 0, M, Screen::Full);
    assert_eq!(values, hidden);
    assert_eq!(f.error.as_deref(), Some(Error::Version(1).to_string().as_str()));
    // After it, a blob is the first again.
    let values = f.tick(Some(Ok(next.clone())), 0, M, Screen::Full);
    assert!(!values.get(ff::BANNER).unwrap().shown);
    assert_eq!(f.error, None);
}

#[test]
fn the_published_blob_is_the_latest_or_none() {
    let held = Slot::new();
    assert_eq!(held.get(), None);
    held.set(Some(sample_mode().encode()));
    assert_eq!(Mode::decode(&held.get().unwrap()), Ok(sample_mode()));
    held.set(None);
    assert_eq!(held.get(), None);
}

/// The skulls on are in the blob, one bit a session skull index, and only
/// Firefight's; every Firefight skull is in [`FIREFIGHT_SKULLS`].
#[test]
fn the_skulls_on_ride_in_the_blob() {
    // Exhaustive: a new Firefight skull fails to compile here until it is
    // listed.
    let listed = |s: Skull| match s {
        Skull::Assassins
        | Skull::Thunderstorm
        | Skull::Famine
        | Skull::BlackEye
        | Skull::Ghost
        | Skull::Catch
        | Skull::Mythic
        | Skull::Angry
        | Skull::Iron
        | Skull::LowGravity => FIREFIGHT_SKULLS.contains(&s),
    };
    assert!(FIREFIGHT_SKULLS.iter().all(|s| listed(*s)));
    assert_eq!(SKULL_BITS.count_ones(), 10);
    assert_eq!(ENGINE_SKULL_BITS, SKULL_BITS & !(1 << 11));
    assert_eq!(skull_mask(&[Skull::Mythic, Skull::LowGravity]), 1 << 12 | 1 << 16);
    let m = Mode {
        skulls: skull_mask(&FIREFIGHT_SKULLS),
        ..sample_mode()
    };
    assert_eq!(m.skulls, SKULL_BITS);
    assert_eq!(Mode::decode(&m.encode()), Ok(m.clone()));
    // The row shows the six of the ten that have a picture, in slot order
    // from the right; Iron's slot has no skull, so the last place is empty.
    let l = layout::layout(&m, 0, M, Screen::Full, None);
    assert_eq!(state_of(&l).skulls, [true, true, true, true, true, true, false]);
    let row: Vec<_> = l
        .iter()
        .filter(|e| layout::SKULL_IDS.contains(&e.id))
        .map(|e| (e.shown, e.step))
        .collect();
    assert_eq!(row, [(true, 1), (true, 2), (true, 3), (true, 4), (true, 5), (true, 6), (false, 0)]);
    // The director's set reaches the blob.
    let mut d = director(small_def(true, 2));
    d.step(0, &seen(&[0], [0; SQUAD_SLOTS], Vec::new()));
    let mode = Mode::of(&d, 1, None).unwrap();
    assert_eq!(mode.skulls, skull_mask(&d.state().skulls));
    assert_eq!(skull_name(12), Some("Mythic"));
    assert_eq!(skull_name(200), None);
}

/// A round that starts is a banner a client shows from the blob alone, and
/// a skull switched on is the banner of its name, in the order the round,
/// the skull, the wave.
#[test]
fn a_rounds_skull_is_a_banner_from_the_blob() {
    let played = play(director(small_def(true, 2)), &[0], 0);
    assert_eq!(played.finished, Some(Outcome::Won));
    assert!(played.shown.len() > 3, "{:?}", played.shown);
    let before = Mode {
        stage: Stage::Intermission,
        ..sample_mode()
    };
    let after = Mode {
        stage: Stage::Spawning,
        round: 2,
        wave: 0,
        skulls: skull_mask(&[Skull::BlackEye]),
        ..sample_mode()
    };
    let events = banners::events(Some(&before), &after, 0, skull_name);
    let words: Vec<String> = events.iter().map(Banner::text).collect();
    assert_eq!(words, ["ROUND 3", "BLACK EYE ON", "WAVE 1"]);
}

/// Each Firefight event says its line: a wave starts, a wave is cleared,
/// each skull that switches on, and all of them at once.
#[test]
fn each_event_says_its_announcer_line() {
    let wave = |n| Mode { stage: Stage::Spawning, wave: n, ..sample_mode() };
    let between = Mode { stage: Stage::Intermission, ..sample_mode() };
    let say = |before: &Mode, after: &Mode| {
        let events = banners::events(Some(before), after, 0, skull_name);
        banners::lines(Some(before), after, 0, &events)
    };
    assert_eq!(say(&between, &wave(1)), ["new-wave"]);
    let fighting = Mode { stage: Stage::Fighting, ..sample_mode() };
    assert_eq!(say(&fighting, &between), ["wave-complete"]);
    // The skull lines, one for each skull that switches on.
    for (skull, clip) in [
        (Skull::Assassins, "assassins-on"),
        (Skull::Thunderstorm, "thunderstorm-on"),
        (Skull::Famine, "famine-on"),
        (Skull::Ghost, "ghost-on"),
        (Skull::BlackEye, "black-eye-on"),
        (Skull::Catch, "catch-on"),
        (Skull::Mythic, "mythic-on"),
        (Skull::Angry, "angry-on"),
        (Skull::Iron, "iron-on"),
    ] {
        let on = Mode { skulls: skull_mask(&[skull]), ..fighting.clone() };
        assert_eq!(say(&fighting, &on), [clip], "{skull:?}");
    }
    // A skull with no clip is silent; the other session skulls have one.
    assert_eq!(banners::skull_clip("Low Gravity"), None);
    for name in ["Envy", "Grunt Birthday Party", "IWHBYD", "Blind", "Sputnik", "Iron", "Bandana"] {
        assert!(banners::skull_clip(name).is_some(), "{name}");
    }
    // Every skull on at once: one All Skulls On for the tick, not eight.
    let all = Mode { skulls: SKULL_BITS, ..fighting.clone() };
    assert_eq!(say(&fighting, &all), ["all-skulls-on"]);
    // Iron is the bonus round's: the engine skulls alone are all of them.
    let engine = Mode { skulls: ENGINE_SKULL_BITS, ..fighting.clone() };
    assert_eq!(say(&fighting, &engine), ["all-skulls-on"]);
    // The last skull to switch on completes the set.
    let almost = Mode { skulls: SKULL_BITS & !skull_mask(&[Skull::Angry]), ..fighting.clone() };
    assert_eq!(say(&almost, &all), ["all-skulls-on"]);
    // The rest of a match: a set, a round and a bonus round end, lives are
    // added, the last life, the skulls going off, and the game over.
    let set_done = Mode { stage: Stage::Intermission, set: 1, round: 0, wave: 0, ..sample_mode() };
    assert_eq!(say(&fighting, &set_done), ["set-complete"]);
    let round_done = Mode { stage: Stage::Intermission, round: 1, wave: 0, ..sample_mode() };
    assert_eq!(say(&fighting, &round_done), ["round-complete"]);
    let bonus = Mode { bonus_left: 900, ..fighting.clone() };
    assert_eq!(say(&fighting, &bonus), ["bonus-round"]);
    let paid = Mode { lives: Lives::Shared(6), ..fighting.clone() };
    assert_eq!(say(&bonus, &paid), ["bonus-round-complete", "lives-added"]);
    let two = Mode { lives: Lives::Shared(2), ..fighting.clone() };
    let one = Mode { lives: Lives::Shared(1), ..fighting.clone() };
    assert_eq!(say(&two, &one), ["last-life"]);
    assert_eq!(say(&one, &two), ["lives-added"]);
    let on = Mode { skulls: skull_mask(&[Skull::Ghost, Skull::Famine]), ..fighting.clone() };
    assert_eq!(say(&on, &fighting), ["skulls-off"]);
    let swapped = Mode { skulls: skull_mask(&[Skull::Catch]), ..fighting.clone() };
    assert_eq!(say(&on, &swapped), ["skulls-off", "catch-on"]);
    let lost = Mode { stage: Stage::Lost, ..sample_mode() };
    assert_eq!(say(&fighting, &lost), ["game-over"]);
    // The first blob of a match says nothing: its skulls are the lobby's.
    assert!(banners::lines(None, &on, 0, &[]).is_empty());
    // Every clip is the announcer's own, and plays.
    for id in [
        "set-complete", "round-complete", "bonus-round", "bonus-round-complete",
        "lives-added", "last-life", "game-over", "skulls-off",
    ] {
        assert!(crate::medal_announcer::clip_bytes(id).is_some(), "{id}");
    }
    // Every clip is stored as audio the announcer can play.
    for id in ["new-wave", "wave-complete", "all-skulls-on"] {
        let bytes = crate::medal_announcer::clip_bytes(id).unwrap();
        assert!(crate::medal_announcer::parse_wav(bytes).is_ok(), "{id}");
    }
}

/// The end of a won match is a banner that stays up, from the blob alone.
#[test]
fn a_won_match_ends_on_a_banner_that_stays() {
    let mut played = play(director(small_def(true, 2)), &[0], 0);
    assert_eq!(played.finished, Some(Outcome::Won));
    assert_eq!(played.shown.last().map(String::as_str), Some("VICTORY"));
    let over = Mode::of(&director(small_def(true, 2)), 1, played.finished).unwrap();
    for _ in 0..(2 * banners::HOLD) {
        let v = played.feed.tick(Some(Ok(over.clone())), 0, M, Screen::Full);
        assert_eq!(v.get(ff::BANNER).unwrap().text, "VICTORY");
    }
    assert_eq!(
        played.shown.iter().filter(|b| *b == "VICTORY").count(),
        1,
        "{:?}",
        played.shown
    );
}

/// Split screen: each local user's feed views the blob at its own roster
/// slot, so each sees its own lives and gets its own banners; a user with no
/// player is hidden.
#[test]
fn each_local_user_sees_its_own_lives() {
    let m = Mode {
        lives: Lives::Each(vec![(0, 3), (2, 2)]),
        ..sample_mode()
    };
    let now = Some(Mode::decode(&m.encode()));
    let mut feeds: Feeds = Default::default();
    let slots = [Some(0), Some(2), None, None];
    let all = tick_all(&mut feeds, &slots, &[M; USERS], Screen::Half, &now);
    let lives = |i: usize| {
        let v = all[i].get(ff::LIVES).unwrap();
        v.shown.then(|| v.text.clone())
    };
    assert_eq!(lives(0).as_deref(), Some("3"));
    assert_eq!(lives(1).as_deref(), Some("2"));
    assert_eq!(all[2], ff::hidden());
    // User 1 reaches its last life: the banner is its alone.
    let hit = Mode {
        lives: Lives::Each(vec![(0, 3), (2, 1)]),
        ..sample_mode()
    };
    let now = Some(Mode::decode(&hit.encode()));
    let all = tick_all(&mut feeds, &slots, &[M; USERS], Screen::Half, &now);
    assert!(!all[0].get(ff::BANNER).unwrap().shown);
    assert_eq!(all[1].get(ff::BANNER).unwrap().text, "LAST LIFE");
    assert_eq!(all[1].get(ff::LIVES).unwrap().text, "1");
    assert_eq!(all[1].get(ff::LIVES).unwrap().motion, hud_kit_core::motion::Motion::Arrive);
}

/// A wave test seen from a biped: the banner and the enemies left as in
/// a match, and no lives line, whatever the blob's lives say (a test
/// charges none), and no last-life banner.
#[test]
fn a_test_shows_no_lives_line() {
    let before = Mode {
        stage: Stage::Intermission,
        left: 0,
        ..sample_mode()
    };
    let m = Mode {
        stage: Stage::Spawning,
        ..sample_mode()
    };
    let mut feed = Feed::default();
    feed.tick(Some(Ok(before.clone())), 0, Scope::Match, Screen::Full);
    let in_match = feed.tick(Some(Ok(m.clone())), 0, Scope::Match, Screen::Full);
    assert!(in_match.get(ff::LIVES).unwrap().shown, "a match shows its lives");
    assert_eq!(in_match.get(ff::BANNER).unwrap().text, "WAVE 3");
    let mut feed = Feed::default();
    feed.tick(Some(Ok(before)), 0, Scope::Biped, Screen::Full);
    let biped = feed.tick(Some(Ok(m.clone())), 0, Scope::Biped, Screen::Full);
    assert!(!biped.get(ff::LIVES).unwrap().shown, "a test charges no lives");
    assert_eq!(biped.get(ff::BANNER).unwrap().text, "WAVE 3");
    assert!(biped.get(ff::ENEMIES).unwrap().shown);
    // The last life is no banner in a test.
    let hit = Mode {
        lives: Lives::Shared(1),
        ..m.clone()
    };
    let later = feed.tick(Some(Ok(hit)), 0, Scope::Biped, Screen::Full);
    assert_ne!(later.get(ff::BANNER).unwrap().text, "LAST LIFE");
    // Every scope is the one layout.
    let hud = ff::hud();
    for scope in [Scope::Match, Scope::Biped, Scope::Monitor] {
        assert_eq!(view(&m, 0, scope).layout_problems(&hud), Vec::<String>::new(), "{scope:?}");
    }
}

/// A wave test seen from the Forge monitor: the banner shows and the
/// Firefight HUD's block does not; the monitor HUD's own pill counts the
/// enemies, and with no wave on (or no test) it shows nothing.
#[test]
fn a_monitor_sees_the_banner_and_the_enemies_pill() {
    use hud_kit_core::views::forge as monitor;
    let m = Mode {
        stage: Stage::Spawning,
        ..sample_mode()
    };
    let seen = view_on(&m, 0, Scope::Monitor, Screen::Full, Some("WAVE 3"));
    assert_eq!(seen.get(ff::BANNER).unwrap().text, "WAVE 3");
    assert!(seen.get(ff::BANNER).unwrap().shown);
    for id in [ff::LIVES, ff::LIVES_ICON, ff::ENEMIES, ff::WAVE, ff::ROUND, ff::SET, ff::ROUNDS[0], ff::WAVES[0], ff::SKULLS[0]] {
        assert!(!seen.get(id).unwrap().shown, "{id}: the monitor's own HUD has the count");
    }
    // The monitor HUD's pill takes the count while the wave is on.
    assert_eq!(enemies_left(&m), Some(9));
    let v = monitor::View {
        monitor: true,
        enemies: enemies_left(&m),
        ..monitor::View::default()
    };
    let drawn = monitor::values(&v, &monitor::Buttons::sample());
    assert_eq!(drawn.get(monitor::ENEMIES_COUNT).unwrap().text, "9");
    assert!(drawn.get(monitor::ENEMIES_PILL).unwrap().shown);
    let between = Mode {
        stage: Stage::Intermission,
        ..sample_mode()
    };
    assert_eq!(enemies_left(&between), None);
    // A scope follows the test and the monitor.
    assert_eq!(Scope::of(false, true), Scope::Match);
    assert_eq!(Scope::of(true, false), Scope::Biped);
    assert_eq!(Scope::of(true, true), Scope::Monitor);
}

// ---- blob v4, the layout and the banners (S6) ----

use super::banners::{self, Banner, Banners, EASE, HOLD};
use super::layout::{self, Screen};

/// Every size of blob: the lives kinds at every player count, with one
/// team and two, every flag, the widest numbers. All encode within the
/// channel's 63 bytes and read back.
#[test]
fn blob_v4_round_trips_at_every_size() {
    let mut most = 0;
    for endless in [false, true] {
        for teams in [None, Some(two_team_mode().teams.unwrap())] {
            if endless && teams.is_some() {
                continue;
            }
            let mut lives = vec![Lives::Shared(u16::MAX)];
            if teams.is_some() {
                lives = vec![Lives::Teams([u16::MAX, 0])];
            }
            for n in 0..=MAX_EACH as u8 {
                lives.push(Lives::Each((0..n).map(|s| (s, u16::MAX - u16::from(s))).collect()));
            }
            for lives in lives {
                for set in [0, if endless { 200 } else { 0 }] {
                    let m = Mode {
                        stage: if teams.is_some() { Stage::Draw } else { Stage::Fighting },
                        round: 11,
                        rounds: MAX_ROUNDS,
                        wave: 15,
                        waves: MAX_WAVES,
                        boss: true,
                        left: u16::MAX,
                        skulls: SKULL_BITS,
                        set,
                        endless,
                        bonus_left: u16::MAX,
                        total: u16::MAX,
                        score: if teams.is_some() { 0 } else { u32::MAX },
                        lives: lives.clone(),
                        teams,
                    };
                    let bytes = m.encode();
                    assert!(bytes.len() <= MAX_BLOB, "{} bytes: {m:?}", bytes.len());
                    assert_eq!(Mode::decode(&bytes), Ok(m), "{bytes:?}");
                    most = most.max(bytes.len());
                }
            }
        }
    }
    assert_eq!(most, 48, "the worst case");
    assert_eq!(VERSION, 4);
}

/// The states the layout is checked in: every stage, a boss wave, the
/// first and the last wave of a set, the lives at their extremes and
/// unshared, an endless set, a bonus round, a definition with more rounds
/// than pips, one skull on, three and every one, two teams, and the widest
/// numbers as pips and as words.
fn states() -> Vec<(String, Mode)> {
    let mut out = vec![("sample".to_owned(), sample_mode())];
    for stage in Stage::ALL {
        let base = if stage.two_teams_only() { two_team_mode() } else { sample_mode() };
        out.push((format!("{stage:?}"), Mode { stage, ..base }));
    }
    let wave = |m: Mode| Mode { stage: Stage::Fighting, ..m };
    for (name, m) in [
        ("boss", Mode { boss: true, ..sample_mode() }),
        ("last life", Mode { lives: Lives::Shared(1), ..sample_mode() }),
        ("no lives", Mode { lives: Lives::Shared(0), ..sample_mode() }),
        ("own lives", Mode { lives: Lives::Each(vec![(0, 3), (2, 1)]), ..sample_mode() }),
        ("endless", Mode { endless: true, set: 3, ..sample_mode() }),
        ("bonus", Mode { endless: true, set: 1, bonus_left: 1_523, total: 1_800, ..sample_mode() }),
        ("first wave", Mode { round: 0, wave: 0, ..sample_mode() }),
        ("last wave", Mode { round: 2, wave: 4, ..sample_mode() }),
        ("many rounds", Mode { round: 6, rounds: 12, ..sample_mode() }),
        ("one skull", Mode { skulls: skull_mask(&[Skull::Mythic]), ..sample_mode() }),
        (
            "three skulls",
            Mode { skulls: skull_mask(&[Skull::Famine, Skull::Ghost, Skull::Catch]), ..sample_mode() },
        ),
        ("skulls", Mode { skulls: SKULL_BITS, ..sample_mode() }),
        (
            "widest pips",
            Mode {
                endless: true,
                set: 255,
                left: u16::MAX,
                lives: Lives::Shared(u16::MAX),
                skulls: SKULL_BITS,
                ..sample_mode()
            },
        ),
        ("two teams", two_team_mode()),
        (
            "widest",
            Mode {
                endless: true,
                set: 255,
                round: 11,
                rounds: 12,
                wave: 15,
                waves: 16,
                left: u16::MAX,
                total: u16::MAX,
                score: u32::MAX,
                lives: Lives::Shared(u16::MAX),
                skulls: SKULL_BITS,
                ..sample_mode()
            },
        ),
        (
            "widest teams",
            Mode {
                skulls: SKULL_BITS,
                teams: Some(Teams { scores: [u32::MAX; 2], second: 0xFFFF }),
                ..two_team_mode()
            },
        ),
    ] {
        out.push((name.to_owned(), wave(m)));
    }
    out
}

/// Every state, on every screen, for every scope and several viewers,
/// with the longest banner up, passes the layout's checks.
#[test]
fn every_state_passes_the_layout_checks() {
    let longest = "X".repeat(layout::BANNER_CHARS);
    for (name, m) in states() {
        for screen in Screen::ALL {
            for scope in [Scope::Match, Scope::Biped, Scope::Monitor] {
                for local in [0, 1, 7] {
                    for banner in [None, Some(longest.as_str())] {
                        let l = layout::layout(&m, local, scope, screen, banner);
                        let bad = layout::check(screen, &l);
                        assert!(bad.is_empty(), "{name} {screen:?} {scope:?}: {bad:?}");
                    }
                }
            }
        }
    }
    // Every banner there is fits the width the check is made at.
    let names: Vec<Banner> = (0..32u8).filter_map(skull_name).map(Banner::Skull).collect();
    for b in names.iter().chain(&[
        Banner::Set(255), Banner::Round(12), Banner::Wave(16), Banner::BossWave,
        Banner::WaveClear, Banner::RoundComplete, Banner::SetComplete, Banner::BonusRound,
        Banner::BonusOver(0), Banner::BonusOver(2), Banner::BonusOver(u16::MAX),
        Banner::LastLife, Banner::Victory, Banner::GameOver, Banner::RedWins,
        Banner::BlueWins, Banner::Draw,
    ]) {
        assert!(b.text().chars().count() <= layout::BANNER_CHARS, "{}", b.text());
    }
    // The check does find a fault: an element moved onto the weapon, one a
    // line too low (on the plate's time left, on every screen), one where
    // the old score line was (on the variant's name), and one on the second
    // score row.
    let mut l = layout::layout(&sample_mode(), 0, M, Screen::Full, None);
    l[0].rect = Screen::Full.retail()[0].rect;
    assert!(layout::check(Screen::Full, &l).iter().any(|p| p.contains("retail weapon")));
    for screen in Screen::ALL {
        let mut l = layout::layout(&sample_mode(), 0, M, screen, None);
        l[0].rect.y += layout::LINE;
        let bad = layout::check(screen, &l);
        assert!(bad.iter().any(|p| p.contains("retail time_left")), "{screen:?}: {bad:?}");
        assert!(bad.iter().any(|p| p.contains("off its slot")), "{screen:?}: {bad:?}");
    }
    for (up, piece) in [(56, "retail variant_name"), (16, "retail other_player_score")] {
        let mut l = layout::layout(&sample_mode(), 0, M, Screen::Full, None);
        l[0].rect.y = 444 - up;
        let bad = layout::check(Screen::Full, &l);
        assert!(bad.iter().any(|p| p.contains(piece)), "{piece}: {bad:?}");
    }
    // Words wider than their slot are a fault too.
    let mut l = layout::layout(&sample_mode(), 0, M, Screen::Full, None);
    l[0].text = "1000".into();
    assert!(layout::check(Screen::Full, &l).iter().any(|p| p.contains("wider than its slot")));
    // The wave as words over its pips is a fault: the two share a place,
    // and only one of them shows.
    let mut l = layout::layout(&sample_mode(), 0, M, Screen::Full, None);
    assert!(layout::check(Screen::Full, &l).is_empty());
    l.iter_mut().find(|e| e.id == layout::WAVE).unwrap().shown = true;
    let bad = layout::check(Screen::Full, &l);
    assert!(bad.iter().any(|p| p.contains("overlaps ff.wave")), "{bad:?}");
}

/// No element, shown or hidden, overlaps Halo 2's weapon, grenades, tracker
/// or any widget of the score plate, in any state on any screen; and the
/// block does sit at the bottom right, over the plate, ending where the
/// plate's own text ends.
#[test]
fn no_element_overlaps_a_retail_rectangle() {
    for (name, m) in states() {
        for screen in Screen::ALL {
            let f = screen.frame();
            for e in layout::layout(&m, 0, M, screen, Some("ROUND COMPLETE")) {
                for p in screen.retail() {
                    assert!(!e.rect.overlaps(&p.rect), "{name} {screen:?}: {} on {}", e.id, p.name);
                }
                // Words end where the plate's do, a picture's cell a pixel
                // right of them, and nothing reaches below the plate's top.
                let end = match e.kind {
                    layout::Kind::Text => layout::END,
                    layout::Kind::Gauge => layout::CELL_END,
                    layout::Kind::Line => continue,
                };
                assert!(e.rect.right() <= f.right() - end, "{}", e.id);
                assert!(e.rect.bottom() <= f.bottom() - screen.plate_top(), "{}", e.id);
            }
        }
    }
    // The full-size block at 640x480: two lines, a line of the font apart,
    // under the skull row. Words end 6 short of the frame's right edge as
    // `Holdout` does on the plate; a picture's cell ends 5 short, its ink
    // a pixel inside it; the lives' count ends 2 left of its mark.
    let l = layout::layout(&sample_mode(), 0, M, Screen::Full, None);
    let at = |id: &str| l.iter().find(|e| e.id == id).unwrap().rect;
    assert_eq!(at(layout::LIVES).y, 444 - 91);
    assert_eq!(at(layout::ENEMIES).y, 444 - 91);
    assert_eq!(at(layout::WAVE).y, 444 - 112);
    assert_eq!(at(layout::ROUND).y, 444 - 112);
    assert_eq!(at(layout::SET).y, 444 - 112);
    assert_eq!(at(layout::SKULL_IDS[0]).bottom(), 444 - 112);
    assert_eq!(at(layout::WAVE).right(), 592 - 6);
    for id in [layout::LIVES_ICON, layout::WAVE_PIP_IDS[0], layout::SKULL_IDS[0]] {
        assert_eq!(at(id).right(), 592 - 5, "{id}");
    }
    assert_eq!(at(layout::LIVES).right(), at(layout::LIVES_ICON).x - 2);
    // A pip and the mark stand inside their line, over its capitals.
    let upper = at(layout::WAVE);
    let pip = at(layout::WAVE_PIP_IDS[0]);
    assert!(pip.y > upper.y && pip.bottom() < upper.bottom());
    let lower = at(layout::LIVES);
    let mark = at(layout::LIVES_ICON);
    assert!(mark.y > lower.y && mark.bottom() < lower.bottom());
    // Halo 2's own pieces at 640x480, as measured (lab run 0156, play-6).
    let piece = |name: &str| {
        Screen::Full.retail().into_iter().find(|p| p.name == name).unwrap().rect
    };
    assert_eq!(piece("weapon"), layout::Rect::new(489, 36, 103, 41));
    assert_eq!(piece("grenades"), layout::Rect::new(52, 36, 99, 19));
    assert_eq!(piece("tracker"), layout::Rect::new(47, 346, 84, 97));
    assert_eq!(piece("player_score"), layout::Rect::new(508, 410, 84, 16));
    assert_eq!(piece("other_player_score"), layout::Rect::new(508, 428, 84, 16));
    assert_eq!(piece("variant_name"), layout::Rect::new(442, 388, 144, 21));
    assert_eq!(piece("time_left"), layout::Rect::new(541, 374, 45, 21));
}

/// The block clears the measured plate with one score row (a player with
/// no rival: the row, the name over it) and with two (a rival's row under
/// it), and with the time left over the name in a game with a time limit,
/// in every state on every screen: nothing of the block reaches below the
/// plate's top or meets a piece of it. The second row is under the first,
/// so it adds nothing above; the lower line stands on the highest the
/// plate gets, so no game's plate reaches it.
#[test]
fn the_block_clears_the_plate_with_one_row_and_with_two() {
    use hud_kit_core::plate::{self, When};
    let cases: [(&str, fn(When) -> bool); 3] = [
        ("one row", |w: When| w == When::Always),
        ("two rows", |w: When| matches!(w, When::Always | When::Rival)),
        ("two rows and the time left", |w: When| w != When::Talking),
    ];
    for screen in Screen::ALL {
        let f = screen.frame();
        let retail = screen.retail();
        let rows = |keeps: fn(When) -> bool| {
            retail
                .iter()
                .filter(|p| keeps(p.when) && p.name.ends_with("player_emblem"))
                .map(|p| p.rect.y)
                .collect::<BTreeSet<_>>()
        };
        assert_eq!(rows(cases[0].1).len(), 1, "{screen:?}: one row");
        assert_eq!(rows(cases[1].1).len(), 2, "{screen:?}: a second row");
        for (what, keeps) in cases {
            let top = f.bottom() - plate::top(screen.mode(), keeps);
            let pieces: Vec<_> = retail.iter().filter(|p| keeps(p.when)).collect();
            for (name, m) in states() {
                for scope in [Scope::Match, Scope::Biped] {
                    for e in layout::layout(&m, 0, scope, screen, Some("ROUND COMPLETE")) {
                        if e.kind == layout::Kind::Line {
                            continue;
                        }
                        assert!(
                            e.rect.bottom() <= top,
                            "{name} {screen:?}, {what}: {} reaches into the plate",
                            e.id
                        );
                        for p in &pieces {
                            assert!(
                                !e.rect.overlaps(&p.rect),
                                "{name} {screen:?}, {what}: {} on {}",
                                e.id,
                                p.name
                            );
                        }
                    }
                }
            }
        }
        // The lower line stands on the plate's highest line.
        let lives = layout::slot(layout::LIVES, screen).unwrap();
        assert_eq!(lives.bottom(), f.bottom() - screen.plate_top(), "{screen:?}");
    }
    // The measured tops: the name's line with no time limit, the time
    // left's with one; a quarter has the scores' and the time left's.
    assert_eq!(plate::top(hud_kit_core::Mode::Full, cases[0].1), 56);
    assert_eq!(plate::top(hud_kit_core::Mode::Full, cases[1].1), 56);
    assert_eq!((Screen::Full.plate_top(), Screen::Half.plate_top()), (70, 70));
    assert_eq!(Screen::Quarter.plate_top(), 56);
}

/// The kit draws each element where the layout checks it
/// (`content/modes/huds/firefight.hud.yaml`), under the same id: a line's
/// offset is its right end and top from the frame's bottom right corner, a
/// picture's its cell's top left, in every screen mode, and a picture's
/// cell is its gauge's size; an element the layout does not make for a
/// screen has no place in the kit's either. A picture the layout shows is
/// the one the kit's value draws.
#[test]
fn the_kit_draws_each_element_in_the_layouts_slot() {
    use hud_kit_core::model::Kind;
    let hud = ff::hud();
    assert_eq!(layout::IDS, ff::IDS);
    for screen in Screen::ALL {
        let f = screen.frame();
        let l = layout::layout(&sample_mode(), 0, M, screen, None);
        for id in ff::IDS {
            if id == ff::BANNER {
                continue;
            }
            let kit = hud.element(id).unwrap();
            let ours = l.iter().find(|e| e.id == id);
            let want = ours.map(|e| {
                let x = if e.kind == layout::Kind::Text { e.rect.right() } else { e.rect.x };
                (x - f.right(), e.rect.y - f.bottom())
            });
            assert_eq!(kit.at.offset(screen.mode()), want, "{screen:?} {id}");
            if let Kind::Gauge { glyphs } = &kit.kind {
                let cell = layout::slot(id, screen).map(|r| (r.w, r.h));
                assert_eq!(cell, Some(glyphs.size), "{screen:?} {id}");
            }
        }
    }
    for id in [ff::LIVES, ff::ENEMIES, ff::WAVE, ff::ROUND, ff::SET] {
        assert_eq!(hud.element(id).unwrap().kind.longest(), layout::longest(id), "{id}");
    }
    assert_eq!(layout::SKULL, ff::SKULL_PICTURE);
    assert_eq!(layout::LINE, hud_kit_core::plate::LINE);
    // Three skulls on, an endless set: every picture the layout shows is
    // the unit the kit's value draws, and the kit shows no other.
    let m = Mode {
        skulls: skull_mask(&[Skull::Ghost, Skull::Catch, Skull::Famine]),
        endless: true,
        set: 1,
        ..sample_mode()
    };
    for (m, screen) in [(m.clone(), Screen::Full), (m, Screen::Quarter)] {
        let l = layout::layout(&m, 0, M, screen, None);
        let v = view_on(&m, 0, M, screen, None);
        let mut pictures = 0;
        for e in l.iter().filter(|e| e.kind == layout::Kind::Gauge) {
            let x = v.get(e.id).unwrap();
            assert_eq!(x.shown, e.shown, "{screen:?} {}", e.id);
            if !e.shown {
                continue;
            }
            let Kind::Gauge { glyphs } = &hud.element(e.id).unwrap().kind else {
                panic!("{}: a gauge", e.id);
            };
            assert_eq!(glyphs.unit(x.fill), glyphs.first + u16::from(e.step), "{screen:?} {}", e.id);
            pictures += 1;
        }
        // The lives' mark, three round pips, five wave pips, three skulls.
        assert_eq!(pictures, 1 + 3 + 5 + 3, "{screen:?}");
    }
}

/// The skulls on are one tidy row: lit badges of one size, packed from
/// the right in slot order with no gap for a skull that is off, ending
/// where the lines' pictures end, on every screen, with none, one, three
/// and every skull on. The row's places are fixed for the screen: they do
/// not move with the skulls on, the stage, the viewer or the scope, and do
/// not overlap one another.
#[test]
fn the_skulls_on_are_a_packed_row() {
    for screen in Screen::ALL {
        for (i, id) in layout::SKULL_IDS.into_iter().enumerate() {
            let want = layout::slot(id, screen).expect("a place on every screen");
            for (name, m) in states() {
                for scope in [Scope::Match, Scope::Biped, Scope::Monitor] {
                    let l = layout::layout(&m, 3, scope, screen, None);
                    let found = l.iter().find(|e| e.id == id);
                    assert_eq!(found.map(|e| e.rect), Some(want), "{name} {screen:?} place {i}");
                }
            }
            for other in &layout::SKULL_IDS[..i] {
                let b = layout::slot(other, screen).unwrap();
                assert!(!want.overlaps(&b), "{screen:?} {id} {other}");
            }
        }
    }
    // Full and half: 20 px cells from a pixel right of where the words
    // end, standing on the upper line. A quarter: a plate line lower.
    let r = layout::Rect::new;
    assert_eq!(layout::slot(layout::SKULL_IDS[2], Screen::Full), Some(r(592 - 5 - 40 - 20, 444 - 132, 20, 20)));
    assert_eq!(layout::slot(layout::SKULL_IDS[0], Screen::Half), Some(r(592 - 25, 222 - 132, 20, 20)));
    assert_eq!(layout::slot(layout::SKULL_IDS[0], Screen::Quarter), Some(r(296 - 25, 222 - 118, 20, 20)));
    // A badge is taller than the text's capitals (rows 5 to 16 of the
    // line, 11 pixels) and no taller than the line.
    assert_eq!((layout::SKULL, layout::LINE), (20, 21));
    // The slot each place shows, from the right.
    let row = |skulls: &[Skull], screen: Screen| -> Vec<Option<usize>> {
        let m = Mode { skulls: skull_mask(skulls), ..sample_mode() };
        layout::layout(&m, 0, M, screen, None)
            .iter()
            .filter(|e| layout::SKULL_IDS.contains(&e.id))
            .map(|e| e.shown.then(|| usize::from(e.step) - 1))
            .collect()
    };
    for screen in Screen::ALL {
        assert_eq!(row(&[], screen), [None; 7], "{screen:?}");
        assert_eq!(row(&[Skull::Mythic], screen), [Some(5), None, None, None, None, None, None]);
        // Famine, Ghost and Catch: slots 0, 1 and 4, with no gap.
        assert_eq!(
            row(&[Skull::Famine, Skull::Ghost, Skull::Catch], screen),
            [Some(0), Some(1), Some(4), None, None, None, None],
            "{screen:?}"
        );
        // Every Firefight skull: the six with a picture; Iron's slot has
        // no session skull.
        assert_eq!(
            row(&FIREFIGHT_SKULLS, screen),
            [Some(0), Some(1), Some(2), Some(3), Some(4), Some(5), None],
            "{screen:?}"
        );
    }
    // The three lit badges: one size, edge to edge, ending a pixel right
    // of the words as the pips and the lives' mark do.
    let three = Mode {
        skulls: skull_mask(&[Skull::Famine, Skull::Ghost, Skull::Catch]),
        ..sample_mode()
    };
    let all = |m: &Mode| layout::layout(m, 0, M, Screen::Full, None);
    let l = all(&three);
    let lit: Vec<_> = l
        .iter()
        .filter(|e| layout::SKULL_IDS.contains(&e.id) && e.shown)
        .map(|e| e.rect)
        .collect();
    assert_eq!(lit.len(), 3);
    assert_eq!(lit[0].right(), 592 - layout::CELL_END);
    assert!(lit.windows(2).all(|p| p[1].right() == p[0].x), "{lit:?}");
    assert!(lit.iter().all(|r| (r.w, r.h) == (20, 20)), "{lit:?}");
    // Switching skulls on shows the first places and changes nothing else.
    let off = all(&sample_mode());
    let two = Mode { skulls: skull_mask(&[Skull::Ghost, Skull::BlackEye]), ..sample_mode() };
    let on = all(&two);
    for (a, b) in off.iter().zip(&on) {
        assert_eq!(a.rect, b.rect, "{}", a.id);
        let lit = b.id == layout::SKULL_IDS[0] || b.id == layout::SKULL_IDS[1];
        assert_eq!(b.shown, lit || a.shown, "{}", a.id);
    }
}

fn name_of(i: u8) -> Option<&'static str> {
    (i == Skull::Catch as u8).then_some("Catch")
}

/// A set, its first round, a skull and the wave beginning on one tick queue
/// in that order, three seconds each, easing in and out; a newer tick's
/// events replace the queue; the ends stay up.
#[test]
fn banners_queue_set_round_skull_wave() {
    let before = Mode {
        stage: Stage::Intermission,
        endless: true,
        set: 0,
        round: 2,
        wave: 0,
        ..sample_mode()
    };
    let now = Mode {
        stage: Stage::Spawning,
        set: 1,
        round: 0,
        wave: 0,
        skulls: skull_mask(&[Skull::Catch]),
        ..before.clone()
    };
    let ev = banners::events(Some(&before), &now, 0, name_of);
    assert_eq!(
        ev,
        vec![Banner::Set(2), Banner::Round(1), Banner::Skull("Catch"), Banner::Wave(1)]
    );
    assert_eq!(
        ev.iter().map(Banner::text).collect::<Vec<_>>(),
        ["SET 2", "ROUND 1", "CATCH ON", "WAVE 1"]
    );
    let mut q = Banners::default();
    let mut seen = Vec::new();
    for t in 0..5 * HOLD {
        let shown = q.tick(if t == 0 { ev.clone() } else { Vec::new() });
        if let Some(s) = &shown {
            if seen.last().is_none_or(|(b, _): &(Banner, u16)| *b != s.banner) {
                seen.push((s.banner.clone(), t));
            }
            let age = t % HOLD;
            if (EASE..HOLD - EASE).contains(&age) {
                assert_eq!(s.alpha, 255, "{t}");
            }
            if age == 0 {
                assert_eq!(s.alpha, 0, "eases in from nothing");
            }
            if age == HOLD - 1 {
                assert!(s.alpha < 255, "runs out");
            }
        }
    }
    assert_eq!(
        seen,
        [
            (Banner::Set(2), 0),
            (Banner::Round(1), HOLD),
            (Banner::Skull("Catch"), 2 * HOLD),
            (Banner::Wave(1), 3 * HOLD),
        ]
    );
    // Gone after the last's three seconds.
    let mut q = Banners::default();
    q.tick(ev.clone());
    let last = (1..=4 * HOLD).map(|_| q.tick(Vec::new())).last().unwrap();
    assert_eq!(last, None);
    // A newer tick's events replace the older one's and its queue.
    let mut q = Banners::default();
    q.tick(ev);
    for _ in 0..10 {
        q.tick(Vec::new());
    }
    let s = q.tick(vec![Banner::Wave(2)]).unwrap();
    assert_eq!((s.banner, s.alpha), (Banner::Wave(2), 0));
    // An end stays until the match goes.
    let end = Mode { stage: Stage::Lost, ..sample_mode() };
    let ev = banners::events(Some(&sample_mode()), &end, 0, name_of);
    assert_eq!(ev, vec![Banner::GameOver]);
    let mut q = Banners::default();
    q.tick(ev);
    for _ in 0..10 * HOLD {
        q.tick(Vec::new());
    }
    assert_eq!(q.tick(Vec::new()).unwrap().alpha, 255);
    q.clear();
    assert_eq!(q.tick(Vec::new()), None);
    // None at a match's first blob and after the end.
    assert!(banners::events(None, &now, 0, name_of).is_empty());
    assert!(banners::events(Some(&end), &now, 0, name_of).is_empty());
}

/// The Firefight HUD's pictures are ours (`font::skulls`): each slot's
/// badge is the plate with the glyph of the skull the layout's slot names
/// lit on it (Iron, which has no session skull of ours yet, by its name
/// in the skull list); a badge, a pip and the lives' mark are each the
/// size the kit's gauge claims; and the served font gets every one.
#[test]
fn skull_pictures_come_from_our_strokes() {
    use super::layout::SKULL_SLOTS;
    use crate::skulls::ABOUT;
    // Iron's name in `ABOUT`, the skull of the HUD's seventh slot.
    const ABOUT_NAME_OF_IRON: &str = "Iron";
    use hud_kit_core::views::firefight::{
        LIFE_GLYPHS, Pip, SKULL_GLYPHS, SKULL_PICTURE, Step, pip_glyphs, skull_fill,
    };
    assert_eq!(font::skulls::SLOTS, SKULL_SLOTS.len());
    let alpha = |p: u16| p >> 12;
    let side = SKULL_PICTURE as u16;
    // The plate alone: a faint fill inside a rim at about half strength.
    let plate = SKULL_GLYPHS.picture(0.0).expect("the plate");
    assert_eq!((plate.width, plate.height), (side, side));
    assert_eq!(plate.pixels, font::skulls::draw(None));
    assert!(plate.pixels.iter().all(|p| alpha(*p) <= 8));
    for (slot, skull) in SKULL_SLOTS.iter().enumerate() {
        let index = font::skulls::SLOT_SKULLS[slot];
        match skull {
            Some(s) => assert_eq!(*s as usize, index, "slot {slot}"),
            None => assert_eq!(ABOUT_NAME_OF_IRON, ABOUT[index].name, "slot {slot} is Iron"),
        }
        assert!(font::strokes::glyph(index).is_some(), "slot {slot}: a glyph");
        let badge = SKULL_GLYPHS.picture(skull_fill(slot)).expect("the badge");
        assert_eq!((badge.width, badge.height), (side, side));
        assert_eq!(badge.pixels, font::skulls::draw(Some(slot)), "slot {slot}");
        // The glyph is lit on the plate: no texel is fainter than the
        // plate's, and the strokes are brighter than its rim.
        let mut lit = badge.pixels.iter().zip(&plate.pixels);
        assert!(lit.all(|(b, p)| alpha(*b) >= alpha(*p)), "slot {slot}");
        assert!(badge.pixels.iter().any(|p| alpha(*p) > 8), "slot {slot}");
    }
    assert_eq!(SKULL_GLYPHS.size, (20, 20));
    // A pip is the height of the text's capitals and the mark a row more.
    for (g, wide, tall) in [
        (pip_glyphs(Pip::Round), 10, 10),
        (pip_glyphs(Pip::Wave), 8, 10),
        (LIFE_GLYPHS, 12, 12),
    ] {
        assert_eq!(g.size, (wide, tall));
        for unit in g.units() {
            let p = font::skulls::picture(unit).expect("a picture");
            assert_eq!((p.width, p.height), (wide as u16, tall as u16), "U+{unit:04X}");
        }
    }
    // A font without them is served them, each once, in every file.
    let blank = {
        let mut data = vec![0; font::RECORDS_OFFSET + font::RECORD_LEN];
        let put = |data: &mut Vec<u8>, at: usize, n: u32| {
            data[at..at + 4].copy_from_slice(&n.to_le_bytes())
        };
        put(&mut data, font::HEADER_OFFSET, font::MAGIC);
        put(&mut data, font::HEADER_OFFSET + 4, 18);
        put(&mut data, font::HEADER_OFFSET + 0xc, 1);
        data
    };
    let served = crate::bot_mark::patch("maps\\fonts\\blank", &blank).unwrap();
    let f = font::Font::parse(&served).unwrap();
    // The plate and seven badges, three pictures a pip, the mark's two.
    assert_eq!(font::skulls::units().count(), 8 + 6 + 2);
    let size = |unit: u16| {
        assert!(font::ring::has_glyph(&f, unit), "U+{unit:04X}");
        let g = f.glyph(unit).unwrap();
        (g.record.width, g.record.height)
    };
    for unit in font::skulls::units() {
        let p = font::skulls::picture(unit).unwrap();
        assert_eq!(size(unit), (p.width, p.height), "U+{unit:04X}");
    }
    assert_eq!(size(font::skulls::unit(0)), (20, 20));
    assert_eq!(size(Pip::Round.unit(Step::Current)), (10, 10));
    assert_eq!(size(Pip::Wave.unit(Step::ToCome)), (8, 10));
    assert_eq!(size(font::skulls::life_unit(true)), (12, 12));
}
