use std::path::Path;

use super::*;

const MATCH: &str = r#"
map = "lockout"
game_type = "slayer"
time_limit_s = 300
score_limit = 25
team_play = true
seed = 7
max_ticks = 9000
pace = "x4"

[settings]
83 = 1

[[bot]]
name = "A1"
skill = "legendary"
team = 0
params = "tuning/aggr.toml"

[[bot]]
name = "B1"
team = 1
[bot.tuning]
aggression = 0.9
reaction = 5
"#;

fn no_files(_: &Path) -> Result<BotParams, String> {
    Err("no files here".into())
}

fn aggr(p: &Path) -> Result<BotParams, String> {
    assert_eq!(p, Path::new("tuning/aggr.toml"));
    Ok(BotParams {
        skill: Some("easy".into()),
        aggression: Some(0.8),
        reaction: Some(9),
        ..BotParams::default()
    })
}

#[test]
fn reads_a_match_file() {
    let c = parse_match(MATCH, false).unwrap();
    let m = resolve(c, &aggr).unwrap();
    assert_eq!(m.game_type, GameType::Slayer);
    assert_eq!(m.pace, Pace::Times(4.0));
    assert!(m.team_play);
    assert_eq!(
        m.variant,
        [
            (TIME_LIMIT_SETTING, 300),
            (2, 25),
            (TEAM_PLAY_SETTING, 1),
            (83, 1)
        ]
    );
    assert_eq!(m.bots.len(), 2);
    let a = &m.bots[0];
    assert_eq!((a.seat, a.name.as_str(), a.team), (0, "A1", Some(0)));
    // The bot's own skill wins over its file's.
    assert_eq!(a.skill, Skill::Legendary);
    assert_eq!(a.params.aggression, Some(0.8));
    assert_eq!(a.params.reaction, Some(9));
    let b = &m.bots[1];
    assert_eq!(b.skill, Skill::Normal);
    assert_eq!(b.params.reaction, Some(5));
    assert_eq!(b.params.skill.as_deref(), Some("normal"));
    assert_ne!(a.seed, b.seed);
    assert_eq!(a.seed, bot_seed(7, 0));
}

#[test]
fn json_too() {
    let c = parse_match(
        r#"{"map": "midship", "game_type": "CTF", "bot": [{"skill": "heroic"}, {}]}"#,
        true,
    )
    .unwrap();
    let m = resolve(c, &no_files).unwrap();
    assert_eq!(m.game_type, GameType::Ctf);
    assert_eq!(m.pace, Pace::Unpaced);
    assert_eq!(m.bots[1].name, "Clanker 1");
    // Free-for-all: no teams unless given.
    assert_eq!(m.bots[0].team, None);
    assert!(m.variant.is_empty());
}

#[test]
fn unknown_fields_are_refused() {
    assert!(parse_match("map = \"lockout\"\nmpa = 1\n", false).is_err());
    assert!(parse_match("map = \"lockout\"\n[[bot]]\nskil = \"easy\"\n", false).is_err());
    let e = parse_match(
        "map = \"x\"\n[[bot]]\n[bot.tuning]\nagression = 1.0\n",
        false,
    );
    assert!(e.is_err());
}

#[test]
fn every_problem_is_listed() {
    let c = parse_match(
        r#"
map = ""
game_type = "hide and seek"
pace = "warp"
max_ticks = 0
[settings]
200 = 1
x = 2
[[bot]]
skill = "godlike"
team = 9
params = "missing.toml"
[bot.tuning]
aggression = 2.0
fire_cone_deg = -1.0
burst = false
burst_on = 3
"#,
        false,
    )
    .unwrap();
    let e = resolve(c, &no_files).unwrap_err();
    for want in [
        "map: empty",
        "game_type",
        "pace",
        "max_ticks = 0",
        "settings.200",
        "settings.x",
        "godlike",
        "team 9",
        "params: no files here",
        "aggression = 2",
        "fire_cone_deg = -1",
        "burst = false",
    ] {
        assert!(e.contains(want), "{want:?} missing from:\n{e}");
    }
}

#[test]
fn every_seat_is_a_phantom_and_kind_local_is_refused() {
    // A match file may still name the only kind there is.
    let c = parse_match(
        "map = 'lockout'\n[[bot]]\nkind = 'phantom'\n[[bot]]\n",
        false,
    )
    .unwrap();
    let m = resolve(c, &no_files).unwrap();
    assert_eq!(m.bots.len(), 2);
    assert_eq!(m.resolved_json()["bot"][0]["kind"], "phantom");
    assert_eq!(m.resolved_json()["bot"][1]["kind"], "phantom");
    // `kind = "local"` is refused with a clear error.
    assert!(
        parse_match("map = 'lockout'\n[[bot]]\nkind = 'local'\n", false)
            .unwrap_err()
            .contains("local bots are gone")
    );
    let bad = parse_match("map = 'lockout'\n[[bot]]\nkind = 'guest'\n", false);
    assert!(bad.is_err());
}

#[test]
fn the_host_peer_leaves_room_for_fifteen_phantoms() {
    let c = parse_match(&format!("map='midship'\n{}", "[[bot]]\n".repeat(15)), false).unwrap();
    let m = resolve(c, &no_files).unwrap();
    assert_eq!(m.bots.len(), 15);
    let c = parse_match(&format!("map='midship'\n{}", "[[bot]]\n".repeat(16)), false).unwrap();
    assert!(
        resolve(c, &no_files)
            .unwrap_err()
            .contains("at most 15 phantoms")
    );
}

#[test]
fn bot_counts() {
    let none = parse_match("map = \"lockout\"\n", false).unwrap();
    assert!(
        resolve(none, &no_files)
            .unwrap_err()
            .contains("at least one bot")
    );
    let five = parse_match(
        &format!("map = \"lockout\"\n{}", "[[bot]]\n".repeat(5)),
        false,
    )
    .unwrap();
    assert_eq!(resolve(five, &no_files).unwrap().bots.len(), 5);
}

#[test]
fn team_play_fills_teams_and_needs_two() {
    let c = parse_match(
        "map = \"lockout\"\nteam_play = true\n[[bot]]\n[[bot]]\n[[bot]]\n[[bot]]\n",
        false,
    )
    .unwrap();
    let m = resolve(c, &no_files).unwrap();
    let teams: Vec<_> = m.bots.iter().map(|b| b.team).collect();
    assert_eq!(teams, [Some(0), Some(1), Some(0), Some(1)]);
    let one = parse_match(
        "map = \"lockout\"\nteam_play = true\n[[bot]]\nteam = 1\n[[bot]]\nteam = 1\n",
        false,
    )
    .unwrap();
    assert!(resolve(one, &no_files).unwrap_err().contains("one team"));
}

#[test]
fn settings_may_not_repeat_the_fields() {
    let c = parse_match(
        "map = \"lockout\"\ntime_limit_s = 60\n[settings]\n10 = 120\n[[bot]]\n",
        false,
    )
    .unwrap();
    assert!(resolve(c, &no_files).unwrap_err().contains("settings.10"));
}

#[test]
fn score_settings_follow_the_type() {
    for (t, id) in [
        ("slayer", 2),
        ("ctf", 1),
        ("oddball", 3),
        ("king", 4),
        ("juggernaut", 7),
        ("territories", 8),
        ("assault", 9),
    ] {
        let c = parse_match(
            &format!("map = \"x\"\ngame_type = \"{t}\"\nscore_limit = 3\n[[bot]]\n"),
            false,
        )
        .unwrap();
        assert_eq!(resolve(c, &no_files).unwrap().variant, [(id, 3)], "{t}");
    }
}

#[test]
fn game_types() {
    for (i, t) in GameType::ALL.iter().enumerate() {
        assert_eq!(t.list_index(), i as u32);
        assert_eq!(GameType::parse(t.name()), Ok(*t));
    }
    assert_eq!(GameType::parse("King of the Hill"), Ok(GameType::King));
    assert_eq!(GameType::parse("capture_the_flag"), Ok(GameType::Ctf));
    assert!(GameType::Ctf.objective());
    assert!(!GameType::Slayer.objective());
}

#[test]
fn overlay_takes_the_later() {
    let a = BotParams {
        skill: Some("easy".into()),
        reaction: Some(10),
        lead: Some(0.5),
        ..BotParams::default()
    };
    let b = BotParams {
        reaction: Some(4),
        caution: Some(0.1),
        ..BotParams::default()
    };
    let c = a.overlay(&b);
    assert_eq!(c.skill.as_deref(), Some("easy"));
    assert_eq!(c.reaction, Some(4));
    assert_eq!(c.lead, Some(0.5));
    assert_eq!(c.caution, Some(0.1));
}

#[test]
fn human_input_tuning_parses_overlays_and_rejects_out_of_range_values() {
    let base: BotParams = toml::from_str(
        "perception_ticks = 2\nmotor_ticks = 1\nbutton_sigma_ms = 4.5\n          stick_step = 0.45\nthumb_switch_ticks = 2\nphantom_ping_ms = 75.0\nphantom_jitter_ms = 3.0",
    ).unwrap();
    assert!(base.problems("base").is_empty());
    let over: BotParams = toml::from_str("motor_ticks = 3\nphantom_ping_ms = 0.0").unwrap();
    let got = base.overlay(&over);
    assert_eq!(got.motor_ticks, Some(3));
    assert_eq!(got.perception_ticks, Some(2));
    assert_eq!(got.phantom_ping_ms, Some(0.0));
    assert_eq!(got.button_sigma_ms, Some(4.5));
    assert_eq!(got.stick_step, Some(0.45));
    assert_eq!(got.thumb_switch_ticks, Some(2));
    assert_eq!(got.phantom_jitter_ms, Some(3.0));

    let bad: BotParams =
        toml::from_str("thumb_switch_ticks = 0\nstick_step = nan\nphantom_ping_ms = -1.0").unwrap();
    assert_eq!(bad.problems("bad").len(), 3);
}

#[test]
fn bot_seeds_spread() {
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..50 {
        for seat in 0..4 {
            assert!(seen.insert(bot_seed(seed, seat)));
        }
    }
    assert_eq!(bot_seed(3, 1), bot_seed(3, 1));
}

#[test]
fn resolved_json_is_self_contained() {
    let m = resolve(parse_match(MATCH, false).unwrap(), &aggr).unwrap();
    let v = m.resolved_json();
    assert_eq!(v["game_type"], "slayer");
    assert_eq!(
        v["bot"][0]["tuning"]["aggression"],
        serde_json::json!(0.8f32)
    );
    assert!(v["bot"][0].get("params").is_none());
    // And it reads back as a match.
    let again: MatchConfig = serde_json::from_value(v).unwrap();
    let m2 = resolve(again, &no_files).unwrap();
    assert_eq!(m2.bots, m.bots);
}

// ---- batches ----

const BATCH: &str = r#"
out = "results/x"
parallel = 3
match = "m.toml"
maps = ["lockout", "midship"]
seeds = [1, 2, 3]
[a]
name = "base"
[b]
name = "aggr"
params = "aggr.toml"
"#;

fn batch(text: &str, m: &str) -> Result<Batch, String> {
    let c: BatchConfig = toml::from_str(text).map_err(|e| e.to_string())?;
    let mc = parse_match(m, false)?;
    plan(c, mc, &aggr_any, &no_files, Path::new("/b"))
}

#[test]
fn phantom_batches_require_a_fresh_session_per_run() {
    let matched = "map = 'lockout'\n[[bot]]\n[[bot]]\n";
    assert!(batch(&format!("fork = false\n{BATCH}"), matched).is_ok());
    assert!(
        batch(&format!("fork = true\n{BATCH}"), matched)
            .unwrap_err()
            .contains("phantom bots require a fresh System Link session")
    );
}

fn aggr_any(_: &Path) -> Result<BotParams, String> {
    Ok(BotParams {
        aggression: Some(0.9),
        ..BotParams::default()
    })
}

#[test]
fn versus_splits_bots_between_arms() {
    let b = batch(
        BATCH,
        "map = \"lockout\"\nteam_play = true\n[[bot]]\n[[bot]]\n[[bot]]\n[[bot]]\n",
    )
    .unwrap();
    assert_eq!(b.mode, Mode::Versus);
    assert_eq!(b.out, Path::new("/b/results/x"));
    assert_eq!(b.runs.len(), 6);
    assert_eq!(b.runs[0].id, "lockout-s1");
    assert_eq!(b.runs[5].id, "midship-s3");
    let r = &b.runs[4];
    assert_eq!((r.map.as_str(), r.seed), ("midship", 2));
    assert_eq!(r.config.map, "midship");
    assert_eq!(r.config.seed, 2);
    let arms: Vec<_> = r
        .config
        .bots
        .iter()
        .map(|b| b.arm.clone().unwrap())
        .collect();
    assert_eq!(arms, ["base", "aggr", "base", "aggr"]);
    let teams: Vec<_> = r.config.bots.iter().map(|b| b.team).collect();
    assert_eq!(teams, [Some(0), Some(1), Some(0), Some(1)]);
    assert_eq!(
        r.config.bots[1].tuning.as_ref().unwrap().aggression,
        Some(0.9)
    );
    assert_eq!(r.config.bots[0].tuning.as_ref().unwrap().aggression, None);
}

#[test]
fn separate_runs_each_arm() {
    // Top-level keys come before the tables in TOML.
    let text = format!("mode = \"separate\"\n{BATCH}");
    let b = batch(&text, "map = \"lockout\"\n[[bot]]\n[[bot]]\n").unwrap();
    assert_eq!(b.mode, Mode::Separate);
    assert_eq!(b.runs.len(), 12);
    assert_eq!(b.runs[0].id, "lockout-s1-base");
    assert_eq!(b.runs[1].id, "lockout-s1-aggr");
    assert!(
        b.runs[1]
            .config
            .bots
            .iter()
            .all(|x| x.arm.as_deref() == Some("aggr"))
    );
}

#[test]
fn one_arm_is_a_plain_batch() {
    let b = batch(
        "out = \"o\"\nmatch = \"m.toml\"\nseeds = [4, 5]\n[a]\n",
        "map = \"lockout\"\nseed = 1\n[[bot]]\n[[bot]]\n",
    )
    .unwrap();
    assert_eq!(b.arms.len(), 1);
    assert_eq!(b.arms[0].name, "a");
    let ids: Vec<_> = b.runs.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["lockout-s4", "lockout-s5"]);
}

#[test]
fn batch_problems() {
    let e = batch(
        "out = \"o\"\nmatch = \"m.toml\"\nparallel = 0\nmode = \"both\"\nseeds = [1, 1]\n[a]\nname = \"x\"\n[b]\nname = \"x\"\n",
        "map = \"lockout\"\n[[bot]]\nparams = \"gone.toml\"\n",
    )
    .unwrap_err();
    for want in [
        "parallel = 0",
        "unknown mode",
        "both named",
        "versus needs",
        "bot 1: params",
        "share an id",
    ] {
        assert!(e.contains(want), "{want:?} missing from:\n{e}");
    }
}

#[test]
fn safe_names() {
    assert_eq!(safe("lockout"), "lockout");
    assert_eq!(safe("my map/1"), "my_map_1");
    assert_eq!(safe(""), "_");
}

/// The examples in docs/runtime/sim-examples stay valid.
#[test]
fn the_documented_examples_load() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/runtime/sim-examples");
    let m = load_match(&dir.join("lockout-2v2.toml")).unwrap();
    assert_eq!(m.bots.len(), 4);
    assert_eq!(m.bots[0].params.skill.as_deref(), Some("legendary"));
    assert_eq!(m.bots[3].params.aggression, Some(0.5));
    let b = load_batch(&dir.join("batch.toml")).unwrap();
    assert_eq!(b.runs.len(), 15);
    assert_eq!(b.arms[1].params.aggression, Some(0.95));
    let blue = &b.runs[0].config.bots[3];
    assert_eq!(blue.arm.as_deref(), Some("aggressive"));
    assert_eq!(blue.tuning.as_ref().unwrap().aggression, Some(0.95));
    for name in ["base.toml", "aggressive.toml"] {
        let p = BotParams::load(&dir.join("tuning").join(name)).unwrap();
        assert!(p.problems(name).is_empty(), "{name}");
    }
}

#[test]
fn light_host_corpus_expands_all_maps_modes_and_seeds() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/runtime/sim-examples/light-host-corpus.toml");
    let batch = load_batch(&path).unwrap();
    assert!(batch.config.audit);
    assert_eq!(batch.runs.len(), 23 * 7 * 3);
    for run in batch.runs {
        let match_ = resolve(run.config, &no_files).unwrap();
        assert_eq!(match_.bots.len(), 4);
        match match_.config.game_type.as_str() {
            "ctf" | "assault" => assert!(match_.team_play),
            "juggernaut" => assert!(!match_.team_play),
            _ => {}
        }
    }
}

#[test]
fn the_aim_model_is_code_or_net() {
    let p: BotParams = toml::from_str("aim_model = \"net\"").unwrap();
    assert_eq!(p.aim_model.as_deref(), Some("net"));
    assert!(p.problems("x").is_empty());
    let over = BotParams {
        aim_model: Some("code".into()),
        ..BotParams::default()
    };
    assert_eq!(p.overlay(&over).aim_model.as_deref(), Some("code"));
    assert_eq!(
        over.overlay(&BotParams::default()).aim_model,
        over.aim_model
    );
    let bad: BotParams = toml::from_str("aim_model = \"mlp\"").unwrap();
    let e = bad.problems("bot 1").join("\n");
    assert!(e.contains("bot 1: aim_model = \"mlp\": code or net"), "{e}");
    // Left out, it is not written back.
    assert!(
        !toml::to_string(&BotParams::default())
            .unwrap()
            .contains("aim_model")
    );
}

const ARMS: &str = "[a]\nname = \"code\"\n[a.tuning]\naim_model = \"code\"\n[b]\nname = \"net\"\n[b.tuning]\naim_model = \"net\"\n";
const TWO_V_TWO: &str = "map = \"midship\"\nteam_play = true\n[[bot]]\nname = \"R1\"\nskill = \"heroic\"\n[[bot]]\nname = \"B1\"\n[[bot]]\nname = \"R2\"\n[[bot]]\nname = \"B2\"\n";

#[test]
fn an_arm_swap_plays_each_arm_in_every_seat() {
    let text =
        format!("out = \"o\"\nmatch = \"m.toml\"\nseeds = [3, 4]\nmode = \"arm_swap\"\n{ARMS}");
    let b = batch(&text, TWO_V_TWO).unwrap();
    assert_eq!(b.mode, Mode::ArmSwap);
    assert_eq!(Mode::parse("arm_swap").unwrap().name(), "arm_swap");
    let ids: Vec<_> = b.runs.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "midship-s3",
            "midship-s3-swapped",
            "midship-s4",
            "midship-s4-swapped"
        ]
    );
    for pair in b.runs.as_chunks::<2>().0 {
        let (first, second) = (&pair[0].config, &pair[1].config);
        assert_eq!(first.arms_swapped, Some(false));
        assert_eq!(second.arms_swapped, Some(true));
        assert_eq!((&first.map, first.seed), (&second.map, second.seed));
        let arms = |c: &MatchConfig| -> Vec<String> {
            c.bots.iter().map(|b| b.arm.clone().unwrap()).collect()
        };
        assert_eq!(arms(first), ["code", "net", "code", "net"]);
        assert_eq!(arms(second), ["net", "code", "net", "code"]);
        let (a, b) = (
            resolve(first.clone(), &no_files).unwrap(),
            resolve(second.clone(), &no_files).unwrap(),
        );
        for (x, y) in a.bots.iter().zip(&b.bots) {
            // The same seat, name, team, skill and brain seed;
            // only the arm and what it tunes change.
            assert_eq!(
                (&x.name, x.seat, x.team, x.skill, x.seed),
                (&y.name, y.seat, y.team, y.skill, y.seed)
            );
            assert_ne!(x.arm, y.arm);
            assert_ne!(x.params.aim_model, y.params.aim_model);
            let model = if x.arm.as_deref() == Some("net") {
                "net"
            } else {
                "code"
            };
            assert_eq!(x.params.aim_model.as_deref(), Some(model));
        }
        // The legs write back and read as they were planned.
        for c in [first, second] {
            let back = parse_match(&toml::to_string(c).unwrap(), false).unwrap();
            assert_eq!(&back, c);
        }
    }
    // It needs both arms.
    let one = batch(
        "out = \"o\"\nmatch = \"m.toml\"\nmode = \"arm_swap\"\n[a]\n",
        TWO_V_TWO,
    )
    .unwrap_err();
    assert!(one.contains("arm_swap needs two arms"), "{one}");
    // The other modes leave the leg marker out.
    let plain = batch(
        &format!("out = \"o\"\nmatch = \"m.toml\"\n{ARMS}"),
        TWO_V_TWO,
    )
    .unwrap();
    assert_eq!(plain.runs[0].config.arms_swapped, None);
}

#[test]
fn skills_are_an_axis_over_every_bot() {
    let text = format!(
        "out = \"o\"\nmatch = \"m.toml\"\nmaps = [\"midship\", \"lockout\"]\nseeds = [1, 2]\nskills = [\"easy\", \"Legendary\"]\n{ARMS}"
    );
    let b = batch(&text, TWO_V_TWO).unwrap();
    let ids: Vec<_> = b.runs.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "midship-easy-s1",
            "midship-easy-s2",
            "midship-legendary-s1",
            "midship-legendary-s2",
            "lockout-easy-s1",
            "lockout-easy-s2",
            "lockout-legendary-s1",
            "lockout-legendary-s2",
        ]
    );
    for r in &b.runs {
        let want = if r.id.contains("easy") {
            "easy"
        } else {
            "legendary"
        };
        let m = resolve(r.config.clone(), &no_files).unwrap();
        assert!(m.bots.iter().all(|b| b.skill.name() == want), "{}", r.id);
    }
    // Without the axis each bot keeps its own.
    let own = batch(
        &format!("out = \"o\"\nmatch = \"m.toml\"\n{ARMS}"),
        TWO_V_TWO,
    )
    .unwrap();
    let m = resolve(own.runs[0].config.clone(), &no_files).unwrap();
    let skills: Vec<_> = m.bots.iter().map(|b| b.skill.name()).collect();
    assert_eq!(skills, ["heroic", "normal", "normal", "normal"]);
    let e = batch(
        &format!("out = \"o\"\nmatch = \"m.toml\"\nskills = [\"mythic\"]\n{ARMS}"),
        TWO_V_TWO,
    )
    .unwrap_err();
    assert!(e.contains("skills:"), "{e}");
}

#[test]
fn game_types_and_skills_compose_with_arm_swaps() {
    let text = format!(
        r#"out = 'o'
match = 'm.toml'
maps = ['midship', 'lockout']
game_types = ['Capture the Flag', 'assault', 'juggernaut']
skills = ['easy', 'Heroic']
seeds = [3, 4]
mode = 'arm_swap'
{ARMS}"#
    );
    let base = r#"map = 'midship'
team_play = false
[[bot]]
team = 1
skill = 'legendary'
[[bot]]
team = 0
"#;
    let batch = batch(&text, base).unwrap();
    assert_eq!(batch.runs.len(), 2 * 3 * 2 * 2 * 2);
    let mut runs = batch.runs.into_iter();
    for map in ["midship", "lockout"] {
        for (game_type, team_play) in [("ctf", true), ("assault", true), ("juggernaut", false)] {
            for skill in ["easy", "heroic"] {
                for seed in [3, 4] {
                    for (swapped, suffix) in [(false, ""), (true, "-swapped")] {
                        let run = runs.next().unwrap();
                        assert_eq!(run.id, format!("{map}-{game_type}-{skill}-s{seed}{suffix}"));
                        let m = resolve(run.config, &no_files).unwrap();
                        assert_eq!(m.game_type.name(), game_type);
                        assert_eq!(m.team_play, team_play);
                        assert_eq!(m.config.arms_swapped, Some(swapped));
                        assert!(m.bots.iter().all(|b| b.skill.name() == skill));
                        let arms = if team_play ^ swapped {
                            ["net", "code"]
                        } else {
                            ["code", "net"]
                        };
                        assert_eq!(
                            m.bots
                                .iter()
                                .map(|b| b.arm.as_deref().unwrap())
                                .collect::<Vec<_>>(),
                            arms
                        );
                    }
                }
            }
        }
    }
}

/// The aim-model comparison in docs/runtime/sim-examples stays valid.
#[test]
fn the_aim_model_comparison_loads() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/runtime/sim-examples");
    let b = load_batch(&dir.join("aim-net-vs-code.toml")).unwrap();
    assert_eq!(b.mode, Mode::ArmSwap);
    assert_eq!(
        b.arms.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
        ["code", "net"]
    );
    // Two maps, four skills, five seeds, two legs.
    assert_eq!(b.runs.len(), 80);
    assert_eq!(b.runs[0].id, "halo2_midship-easy-s1");
    assert_eq!(b.runs[79].id, "halo2_lockout-legendary-s5-swapped");
    for r in &b.runs {
        let m = resolve(r.config.clone(), &no_files).unwrap();
        assert_eq!(m.bots.len(), 4);
        for model in ["code", "net"] {
            let on: Vec<_> = m
                .bots
                .iter()
                .filter(|b| b.params.aim_model.as_deref() == Some(model))
                .collect();
            // One team a model, and the arm named after it.
            assert_eq!(on.len(), 2, "{}", r.id);
            assert_eq!(on[0].team, on[1].team);
            assert!(on.iter().all(|b| b.arm.as_deref() == Some(model)));
        }
        // Apart from the aim model and the skill the arms are untuned.
        for bot in &m.bots {
            let plain = BotParams {
                skill: bot.params.skill.clone(),
                aim_model: bot.params.aim_model.clone(),
                ..BotParams::default()
            };
            assert_eq!(bot.params, plain);
        }
    }
}

#[test]
fn planned_runs_write_back_as_toml() {
    let b = batch(
        BATCH,
        "map = \"lockout\"\nteam_play = true\n[settings]\n83 = 1\n[[bot]]\nname = \"A\"\n[[bot]]\n",
    )
    .unwrap();
    for r in &b.runs {
        let text = toml::to_string(&r.config).unwrap();
        let back = parse_match(&text, false).unwrap();
        assert_eq!(back, r.config, "{text}");
        resolve(back, &no_files).unwrap();
    }
}

#[test]
fn bot_work_rates_overlay_per_field_and_validate_tick_limits() {
    let base: BotParams = toml::from_str("foot_plan_ticks = 6\nplayer_los_ticks = 3").unwrap();
    let overlay: BotParams = toml::from_str(
        "player_los_ticks = 1\nvehicle_lookahead_ticks = 2\nvehicle_plan_ticks = 30",
    )
    .unwrap();
    let merged = base.overlay(&overlay);
    assert_eq!(merged.foot_plan_ticks, Some(6));
    assert_eq!(merged.player_los_ticks, Some(1));
    assert_eq!(merged.vehicle_lookahead_ticks, Some(2));
    assert_eq!(merged.vehicle_plan_ticks, Some(30));
    assert!(merged.problems("bot").is_empty());

    let bad: BotParams = toml::from_str("foot_plan_ticks = 0\nvehicle_plan_ticks = 31").unwrap();
    assert_eq!(bad.problems("bot").len(), 2);
}

#[test]
fn a_match_turns_the_bounce_practice_on_and_a_tuning_carries_the_bounce() {
    let text = r#"
map = "ascension"
game_type = "slayer"
time_limit_s = 900
score_limit = 50
team_play = false
seed = 1
max_ticks = 18000

[rules]
script = "superbounce"

[[bot]]
name = "Bouncer"
[bot.tuning]
aggression = 0.2
[bot.tuning.bounce]
drift = 0.3
still_ticks = 6
"#;
    let m = parse_match(text, false).unwrap();
    assert_eq!(m.rules.as_ref().unwrap().script, "superbounce");
    let t = m.bots[0].tuning.as_ref().unwrap();
    let b = t.bounce.as_ref().unwrap();
    assert_eq!(
        (b.drift, b.still_ticks, b.approach),
        (Some(0.3), Some(6), None)
    );
    assert!(t.problems("bot").is_empty());
    // Written back, it reads the same (the flag before the tables).
    let again = parse_match(&toml::to_string(&m).unwrap(), false).unwrap();
    assert_eq!(again, m);
    assert_eq!(parse_match(MATCH, false).unwrap().rules, None);

    // The arm's bounce over the bot's own, field by field.
    let own = BotParams {
        bounce: Some(BounceParams {
            drift: Some(0.1),
            approach: Some(1.0),
            ..BounceParams::default()
        }),
        ..BotParams::default()
    };
    let arm = BotParams {
        bounce: Some(BounceParams {
            drift: Some(0.25),
            ..BounceParams::default()
        }),
        ..BotParams::default()
    };
    let both = own.overlay(&arm).bounce.unwrap();
    assert_eq!((both.drift, both.approach), (Some(0.25), Some(1.0)));
    assert_eq!(own.overlay(&BotParams::default()).bounce, own.bounce);

    // Out of range, and a settling stick upside down.
    let bad = BotParams {
        bounce: Some(BounceParams {
            drift: Some(2.0),
            settle_min: Some(0.5),
            settle_max: Some(0.2),
            ..BounceParams::default()
        }),
        ..BotParams::default()
    };
    let p = bad.problems("arm a");
    assert!(p.iter().any(|s| s.contains("bounce.drift = 2")), "{p:?}");
    assert!(p.iter().any(|s| s.contains("settle_min")), "{p:?}");
    let mut b = BounceParams::default();
    assert!(b.set("nope", 1.0).unwrap_err().contains("no such field"));
    b.set("still_ticks", 7.6).unwrap();
    assert_eq!(b.get("still_ticks"), Some(8.0), "a whole field is rounded");
    assert!(
        parse_match(&text.replace("still_ticks = 6", "stil_ticks = 6"), false).is_err(),
        "a misspelt bounce field is refused"
    );
    for f in BOUNCE_FIELDS {
        assert!(f.min <= f.default && f.default <= f.max, "{}", f.name);
        assert!(!f.whole || f.default.fract() == 0.0, "{}", f.name);
    }
}

/// The bounce practice examples in docs/runtime/sim-examples stay valid.
#[test]
fn the_bounce_practice_examples_load() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/runtime/sim-examples");
    let m = load_match(&dir.join("superbounce-practice.toml")).unwrap();
    assert!(m.superbounce);
    assert_eq!(m.bots.len(), 4);
    assert_eq!(m.config.max_ticks, Some(18000));
    assert_eq!(m.config.render_every, 0);
    let base = m.bots[0].params.bounce.as_ref().unwrap();
    for f in BOUNCE_FIELDS {
        if let Some(v) = base.get(f.name) {
            assert_eq!(
                v as f32, f.default as f32,
                "bounce-base.toml's {} is the built-in value",
                f.name
            );
        }
    }
    let b = load_batch(&dir.join("superbounce-batch.toml")).unwrap();
    assert_eq!(b.runs.len(), 12);
    assert!(b.runs.iter().all(|r| r.config.plays_superbounce()));
    let maps: std::collections::BTreeSet<&str> = b.runs.iter().map(|r| r.map.as_str()).collect();
    assert_eq!(
        maps.into_iter().collect::<Vec<_>>(),
        ["ascension", "lockout", "midship", "zanzibar"]
    );
    let s = crate::sweep::load_sweep(&dir.join("superbounce-sweep.toml")).unwrap();
    assert_eq!(s.method, crate::sweep::Method::Coordinate);
    assert_eq!(s.batch, dir.join("superbounce-batch.toml"));
    assert_eq!(s.axes.len(), 6);
}

#[test]
fn a_drill_names_its_site_and_needs_the_practice() {
    let text = r#"
map = "ascension"
team_play = true

[rules]
script = "superbounce"

[drill]
site = [-10.62, 3.88, -3.19]

[[bot]]
name = "Bouncer"
"#;
    let c = parse_match(text, false).unwrap();
    let d = c.drill.unwrap();
    assert_eq!((d.site, d.start), ([-10.62, 3.88, -3.19], None));
    // Written back, it reads the same.
    assert_eq!(parse_match(&toml::to_string(&c).unwrap(), false).unwrap(), c);
    // Without the practice there is nothing to drill.
    let off = text.replace("script = \"superbounce\"", "script = \"siege\"");
    assert!(resolve(c, &no_files).is_ok());
    let e = resolve(parse_match(&off, false).unwrap(), &no_files).unwrap_err();
    assert!(e.contains("drill: needs [rules] script = \"superbounce\""), "{e}");
    // An unknown field is refused.
    assert!(parse_match(&text.replace("[drill]", "[drill]\nseat = 0"), false).is_err());
}

/// The ground-truth drill in docs/runtime/sim-examples stays valid.
#[test]
fn the_ground_truth_drill_loads() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/runtime/sim-examples");
    let m = load_match(&dir.join("superbounce-ground-truth.toml")).unwrap();
    assert!(m.superbounce);
    assert_eq!(m.bots.len(), 1);
    let d = m.config.drill.unwrap();
    assert_eq!((d.site, d.start), ([-10.62, 3.88, -3.19], None));
}

/// The seam drops example in docs/runtime/sim-examples stays valid.
#[test]
fn the_seam_drops_example_loads() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/runtime/sim-examples");
    let m = load_match(&dir.join("superbounce-drops.toml")).unwrap();
    assert!(!m.superbounce);
    assert_eq!(m.bots.len(), crate::drops::SEATS as usize);
    assert!(m.team_play);
    let d = m.config.drops.unwrap();
    let s = d.settings("ascension").unwrap();
    assert_eq!(s.heights, crate::drops::HEIGHTS.to_vec());
    assert_eq!(s.across.len(), 13);
    assert!(s.control.is_some());
}

/// The bounce search example in docs/runtime/sim-examples stays valid.
#[test]
fn the_bounce_search_example_loads() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/runtime/sim-examples");
    let m = load_match(&dir.join("ascension-bounces.toml")).unwrap();
    assert!(!m.superbounce);
    assert_eq!(m.config.map, "ascension");
    assert_eq!(m.bots.len(), crate::drops::SEATS as usize);
    assert!(m.team_play);
    let b = m.config.bounces.unwrap();
    assert_eq!(b.max_targets, Some(60));
    assert!(b.targets.is_scan());
    let s = b.settings().unwrap();
    assert_eq!(s.variants.len(), 3);
    // 60 sites: over 100,000 trials.
    assert!(60 * s.trials_per_site() > 100_000);
    // A file with both tables is refused by name.
    let both = "map = \"ascension\"\n[drops]\n[bounces]\n";
    let e = resolve(parse_match(both, false).unwrap(), &no_files).unwrap_err();
    assert!(e.contains("bounces: a [drill], a [train] or a [drops]"), "{e}");
}

#[test]
fn think_and_component_keys() {
    let ok = |extra: &str| {
        let text = format!("map = \"lockout\"\n{extra}\n[[bot]]\n");
        resolve(parse_match(&text, false).unwrap(), &no_files)
    };
    let m = ok("bot_threads = 3\nbot_pipeline = true\ncomponents = false").unwrap();
    assert_eq!(m.config.bot_threads, Some(BotThreads::Count(3)));
    assert_eq!(m.config.bot_pipeline, Some(true));
    assert_eq!(m.config.components, Some(false));
    let m = ok("bot_threads = \"Auto\"").unwrap();
    assert_eq!(m.config.bot_threads.unwrap().env_value(), "auto");
    assert_eq!(ok("").unwrap().config.bot_threads, None);
    assert!(ok("bot_threads = \"many\"").unwrap_err().contains("bot_threads"));
    assert!(ok("bot_threads = 99").unwrap_err().contains("at most 32"));
}

#[test]
fn the_detail_key_is_full_or_training() {
    let ok = |extra: &str| {
        let text = format!("map = \"lockout\"\n{extra}\n[[bot]]\n");
        resolve(parse_match(&text, false).unwrap(), &no_files)
    };
    // Unset is full, as before the key existed.
    assert_eq!(ok("").unwrap().config.detail(), Detail::Full);
    assert_eq!(ok("").unwrap().config.detail, None);
    assert_eq!(ok("detail = \"full\"").unwrap().config.detail(), Detail::Full);
    let m = ok("detail = \"Training\"").unwrap();
    assert_eq!(m.config.detail(), Detail::Training);
    // The run's own report says which it was, by name.
    assert_eq!(m.resolved_json()["detail"], "training");
    assert!(ok("").unwrap().resolved_json().get("detail").is_none());
    assert!(
        ok("detail = \"sparse\"")
            .unwrap_err()
            .contains("\"full\", \"training\" or \"spatial\"")
    );
    // A training report has no components to ask for.
    assert!(
        ok("detail = \"training\"\ncomponents = true")
            .unwrap_err()
            .contains("no components")
    );
    assert!(ok("detail = \"training\"\ncomponents = false").is_ok());
    assert_eq!(Detail::parse(" TRAINING ").unwrap().name(), "training");
}

#[test]
fn a_spatial_run_keeps_the_training_tally_and_traces() {
    let ok = |extra: &str| {
        let text = format!("map = \"lockout\"\n{extra}\n[[bot]]\n");
        resolve(parse_match(&text, false).unwrap(), &no_files)
    };
    let m = ok("detail = \"spatial\"").unwrap();
    assert_eq!(m.config.detail(), Detail::Spatial);
    assert_eq!(m.resolved_json()["detail"], "spatial");
    assert_eq!(Detail::Spatial.tally(), Detail::Training);
    assert_eq!(Detail::Full.tally(), Detail::Full);
    assert!(Detail::Spatial.traces());
    assert!(!Detail::Training.traces() && !Detail::Full.traces());
    // Its tally is a training one: no components to ask for.
    assert!(
        ok("detail = \"spatial\"\ncomponents = true")
            .unwrap_err()
            .contains("no components")
    );
    let b = batch(
        &format!("detail = \"spatial\"\n{BATCH}"),
        "map = 'lockout'\n[[bot]]\n[[bot]]\n",
    )
    .unwrap();
    assert!(b.runs.iter().all(|r| r.config.detail() == Detail::Spatial));
}

#[test]
fn a_batch_detail_applies_to_every_run_over_the_match_files() {
    let matched = "map = 'lockout'\ndetail = 'full'\n[[bot]]\n[[bot]]\n";
    let b = batch(BATCH, matched).unwrap();
    assert!(b.runs.iter().all(|r| r.config.detail.as_deref() == Some("full")));
    let b = batch(&format!("detail = \"training\"\n{BATCH}"), matched).unwrap();
    assert!(!b.runs.is_empty());
    assert!(b.runs.iter().all(|r| r.config.detail() == Detail::Training));
    let e = batch(&format!("detail = \"nope\"\n{BATCH}"), matched).unwrap_err();
    assert!(e.contains("detail"), "{e}");
}

// ---- Firefight (docs/live/sim-bench/sim.md, "Firefight") ----

fn firefight(text: &str) -> Result<Match, String> {
    resolve(parse_match(text, false).unwrap(), &no_files)
}

fn teams_of(m: &Match) -> Vec<Option<u8>> {
    m.bots.iter().map(|b| b.team).collect()
}

#[test]
fn a_firefight_match_toml_parses() {
    let m = firefight(
        r#"
map = "firefight-beavercreek"
game_type = "Firefight"
[firefight]
set = "Last Stand"
difficulty = "legendary"
lives = 5
skulls = false
[[bot]]
[[bot]]
"#,
    )
    .unwrap();
    // A Slayer game with team play on and no time limit.
    assert_eq!(m.game_type, GameType::Slayer);
    assert!(m.team_play);
    assert!(m.variant.contains(&(TIME_LIMIT_SETTING, 0)));
    assert!(m.variant.contains(&(TEAM_PLAY_SETTING, 1)));
    // No score to win either: Slayer's limit would end the match at the
    // first points the director credits.
    assert!(m.variant.contains(&(GameType::Slayer.score_setting(), 0)));
    let e = firefight("map = 'x'\ngame_type = 'firefight'\nscore_limit = 50\n[[bot]]\n").unwrap_err();
    assert!(e.contains("score_limit"), "{e}");
    let f = m.firefight.unwrap();
    assert_eq!(f.set, crate::firefight::Set::LastStand);
    assert_eq!((f.teams, f.lives, f.skulls), (1, Some(5), false));
    // One team: every bot on team 0.
    assert_eq!(teams_of(&m), [Some(0), Some(0)]);
    // The game reads these choices when the match starts.
    use crate::firefight::Choice::{Bool, Int};
    assert_eq!(
        f.settings(),
        [
            ("firefight.enabled", Bool(true)),
            ("firefight.waveset", Int(2)),
            ("firefight.difficulty", Int(3)),
            ("firefight.lives", Int(5)),
            ("firefight.skulls", Bool(false)),
            ("firefight.teams", Int(0)),
        ]
    );
    // The report says what was played.
    let j = m.resolved_json();
    assert_eq!(j["game_type"], "firefight");
    assert_eq!(j["firefight"]["set"], "last_stand");
    assert_eq!(j["firefight"]["teams"], 1);
    // The defaults: Holdout, Normal, the set's own lives and teams.
    let d = firefight("map = 'x'\ngame_type = 'firefight'\n[[bot]]\n").unwrap();
    let f = d.firefight.unwrap();
    assert_eq!(f.set, crate::firefight::Set::Holdout);
    assert_eq!(f.difficulty, crate::firefight::Difficulty::Normal);
    assert_eq!((f.teams, f.lives, f.skulls), (1, None, true));
    // Crossfire has two teams of its own; a table may play any set as two.
    let c = firefight(
        "map = 'x'\ngame_type = 'firefight'\n[firefight]\nset = 'crossfire'\n[[bot]]\n",
    );
    assert_eq!(c.unwrap().firefight.unwrap().teams, 2);
    let two = firefight("map = 'x'\ngame_type = 'firefight'\n[firefight]\nteams = 2\n[[bot]]\n");
    let f = two.unwrap().firefight.unwrap();
    assert_eq!(f.teams, 2);
    assert!(f.settings().contains(&("firefight.teams", Int(2))));
    // Every problem with the table is listed, and a table needs the type.
    let e = firefight(
        "map = 'x'\ngame_type = 'firefight'\nteam_play = false\nrules = { script = 'superbounce' }\n\
         [firefight]\nset = 'endless'\ndifficulty = 'mythic'\nteams = 3\nlives = 4\n[[bot]]\n",
    )
    .unwrap_err();
    for want in [
        "team_play = false",
        "superbounce: not in a Firefight match",
        "firefight.set",
        "firefight.difficulty",
        "firefight.teams = 3",
        "firefight.lives = 4",
    ] {
        assert!(e.contains(want), "{want:?} missing from:\n{e}");
    }
    let e = firefight("map = 'x'\n[firefight]\nset = 'holdout'\n[[bot]]\n").unwrap_err();
    assert!(e.contains("needs game_type"), "{e}");
    assert!(parse_match("map = 'x'\n[firefight]\nwaves = 3\n", false).is_err());
}

#[test]
fn firefight_bots_are_on_player_teams_only() {
    // One team: team 0 only, never the AI's team.
    let e = firefight(
        "map = 'x'\ngame_type = 'firefight'\n[[bot]]\nteam = 0\n[[bot]]\nteam = 1\n",
    )
    .unwrap_err();
    assert!(
        e.contains("bot 2: team 1: Firefight seats are on the player team 0"),
        "{e}"
    );
    // Two teams: 0 or 1; a third team is the AI's and never a seat.
    let e = firefight(
        "map = 'x'\ngame_type = 'firefight'\n[firefight]\nset = 'crossfire'\n\
         [[bot]]\nteam = 0\n[[bot]]\nteam = 1\n[[bot]]\nteam = 2\n",
    )
    .unwrap_err();
    assert!(
        e.contains("bot 3: team 2: Firefight seats are on the player teams 0..1"),
        "{e}"
    );
    // Every bot on team 0 is no problem in Firefight, unlike team Slayer.
    let m = firefight(
        "map = 'x'\ngame_type = 'firefight'\n[[bot]]\nteam = 0\n[[bot]]\nteam = 0\n",
    )
    .unwrap();
    assert_eq!(teams_of(&m), [Some(0), Some(0)]);
    // The documented examples: Holdout with two on team 0, Crossfire with
    // two on each team.
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/runtime/sim-examples");
    let one = load_match(&dir.join("firefight-beavercreek.toml")).unwrap();
    assert_eq!(one.config.map, "firefight-beavercreek");
    assert_eq!(one.firefight.unwrap().set, crate::firefight::Set::Holdout);
    assert_eq!(teams_of(&one), [Some(0), Some(0)]);
    let two = load_match(&dir.join("firefight-beavercreek-crossfire.toml")).unwrap();
    let f = two.firefight.unwrap();
    assert_eq!((f.set, f.teams), (crate::firefight::Set::Crossfire, 2));
    assert_eq!(teams_of(&two), [Some(0), Some(1), Some(0), Some(1)]);
}

#[test]
fn two_team_firefight_balances_omitted_teams() {
    // Omitted teams go to the team with fewer bots, the lower on a tie,
    // after the named ones.
    let m = firefight(
        "map = 'x'\ngame_type = 'firefight'\n[firefight]\nset = 'crossfire'\n\
         [[bot]]\nteam = 0\n[[bot]]\nteam = 0\n[[bot]]\n[[bot]]\n[[bot]]\n",
    )
    .unwrap();
    assert_eq!(teams_of(&m), [Some(0), Some(0), Some(1), Some(1), Some(0)]);
    let all = firefight(
        "map = 'x'\ngame_type = 'firefight'\n[firefight]\nteams = 2\n\
         [[bot]]\n[[bot]]\n[[bot]]\n[[bot]]\n",
    )
    .unwrap();
    assert_eq!(teams_of(&all), [Some(0), Some(1), Some(0), Some(1)]);
    // One team: every omitted bot is on team 0.
    let one = firefight("map = 'x'\ngame_type = 'firefight'\n[[bot]]\n[[bot]]\n[[bot]]\n").unwrap();
    assert_eq!(teams_of(&one), [Some(0), Some(0), Some(0)]);
}

/// The Firefight examples in docs/runtime/sim-examples stay valid: Holdout
/// with two Clankers on team 0, and Crossfire with two on each team.
#[test]
fn the_firefight_examples_load() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/runtime/sim-examples");
    let one = load_match(&dir.join("firefight-beavercreek.toml")).unwrap();
    let f = one.firefight.unwrap();
    assert_eq!((f.set, f.teams), (crate::firefight::Set::Holdout, 1));
    assert_eq!(teams_of(&one), [Some(0), Some(0)]);
    let two = load_match(&dir.join("firefight-beavercreek-crossfire.toml")).unwrap();
    let f = two.firefight.unwrap();
    assert_eq!((f.set, f.teams), (crate::firefight::Set::Crossfire, 2));
    assert!(two.team_play);
    assert_eq!(teams_of(&two), [Some(0), Some(1), Some(0), Some(1)]);
}

#[test]
fn the_report_has_rounds_and_score() {
    use crate::firefight::FirefightReport;
    use crate::metrics::TeamResult;
    // A match the director ended: its result as the host reported it.
    let ended = live_proto::firefight::FirefightEnded {
        tick: 9000,
        set: "Crossfire".into(),
        teams: 2,
        outcome: "team_won".into(),
        team: Some(1),
        scores: vec![1200, 1450],
        rounds_cleared: 2,
        sets_cleared: 0,
        lives_used: 7,
    };
    assert_eq!(
        serde_json::to_value(FirefightReport::ended(&ended)).unwrap(),
        serde_json::json!({
            "set": "Crossfire", "teams": 2, "ended": true, "outcome": "team_won", "team": 1,
            "rounds_cleared": 2, "scores": [1200, 1450], "lives_used": 7
        })
    );
    // A match a limit stopped: the player teams' scores as the game last
    // showed them, the AI's team left out, and no result.
    let m = firefight(
        "map = 'x'\ngame_type = 'firefight'\n[firefight]\nset = 'crossfire'\n[[bot]]\n[[bot]]\n",
    )
    .unwrap();
    let teams = [
        TeamResult { team: 1, score: 300 },
        TeamResult { team: 0, score: 500 },
        TeamResult { team: 2, score: 9 },
    ];
    let r = FirefightReport::unfinished(&m.firefight.unwrap(), &teams);
    assert!(!r.ended);
    assert_eq!(r.scores, [500, 300]);
    assert_eq!((r.set.as_str(), r.rounds_cleared), ("Crossfire", 0));
    let v = serde_json::to_value(&r).unwrap();
    assert!(v.get("outcome").is_none() && v.get("team").is_none());
}

const RULES_MATCH: &str = r#"
map = "zanzibar"
team_play = true

[rules]
script = "siege"
options = { round_count = 2, phase_time = 60, fast = true, loadout = "light" }

[[bot]]
name = "A"
team = 0

[[bot]]
name = "B"
team = 1
"#;

#[test]
fn a_rules_table_names_a_script_and_its_options() {
    let c = parse_match(RULES_MATCH, false).unwrap();
    let r = c.rules.as_ref().unwrap();
    assert_eq!(r.script, "siege");
    assert_eq!(r.options["round_count"], RuleOption::Int(2));
    assert_eq!(r.options["phase_time"], RuleOption::Int(60));
    assert_eq!(r.options["fast"], RuleOption::Bool(true));
    assert_eq!(r.options["loadout"], RuleOption::Name("light".into()));
    assert!(!r.is_path() && !r.is_superbounce());
    // Written back, it reads the same, and it is not the bounce practice.
    assert_eq!(parse_match(&toml::to_string(&c).unwrap(), false).unwrap(), c);
    let m = resolve(c, &no_files).unwrap();
    assert!(!m.superbounce);
    assert_eq!(m.config.rules.unwrap().script, "siege");
}

#[test]
fn the_superbounce_script_is_the_bounce_practice_in_any_case() {
    let text = RULES_MATCH.replace("\"siege\"", "\"Superbounce\"");
    let m = resolve(parse_match(&text, false).unwrap(), &no_files).unwrap();
    assert!(m.superbounce);
}

#[test]
fn a_rules_table_refuses_what_it_cannot_play() {
    // The old flag is gone, and an unknown field of the table is refused.
    assert!(parse_match("map = \"x\"\nsuperbounce = true\n", false).is_err());
    let bad = RULES_MATCH.replace("script = \"siege\"", "script = \"siege\"\nspeed = 3");
    assert!(parse_match(&bad, false).is_err());
    assert!(parse_match(&RULES_MATCH.replace("script = \"siege\"", ""), false).is_err());
    let empty = RULES_MATCH.replace("\"siege\"", "\"  \"");
    let e = resolve(parse_match(&empty, false).unwrap(), &no_files).unwrap_err();
    assert!(e.contains("rules: script is empty"), "{e}");
    let ff = RULES_MATCH.replace("team_play = true", "game_type = \"firefight\"");
    let e = resolve(parse_match(&ff, false).unwrap(), &no_files).unwrap_err();
    assert!(e.contains("rules: not in a Firefight match"), "{e}");
}

#[test]
fn a_script_file_is_read_relative_to_the_match_file() {
    let dir = std::env::temp_dir().join(format!("h2-sim-rules-path-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("m.toml");
    std::fs::write(&file, RULES_MATCH.replace("\"siege\"", "\"mine.rules\"")).unwrap();
    let m = load_match(&file);
    std::fs::remove_dir_all(&dir).unwrap();
    let r = m.unwrap().config.rules.unwrap();
    assert!(r.is_path());
    assert_eq!(Path::new(&r.script), dir.join("mine.rules"));
}

#[test]
fn the_siege_rounds_example_loads() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/runtime/sim-examples");
    let m = load_match(&dir.join("siege-zanzibar-rounds.toml")).unwrap();
    assert!(!m.superbounce);
    let r = m.config.rules.as_ref().unwrap();
    assert_eq!(r.script, "siege");
    assert_eq!(r.options["round_count"], RuleOption::Int(2));
    assert_eq!(r.options["phase_time"], RuleOption::Int(60));
    assert_eq!(m.bots.len(), 4);
    assert_eq!(teams_of(&m), [Some(0), Some(0), Some(1), Some(1)]);
}

// ---- sandboxes ----

#[test]
fn a_match_names_its_sandbox_and_a_bad_one_is_refused() {
    let m = resolve(
        parse_match("map = 'lockout'\nsandbox = 'Halo3'\n[[bot]]\n", false).unwrap(),
        &no_files,
    );
    assert!(m.is_ok());
    let e = parse_match("map = 'lockout'\nsandbox = 'halo4'\n[[bot]]\n", false)
        .and_then(|c| resolve(c, &no_files).map(|_| ()))
        .unwrap_err();
    assert!(e.contains("unknown sandbox"), "{e}");
    assert_eq!(parse_sandbox(" Native ").unwrap(), "native");
}

#[test]
fn a_batch_expands_maps_by_sandboxes_by_seeds() {
    let text = "out = 'r'\nmatch = 'm.toml'\nmaps = ['lockout', 'halo1_a10']\n\
                sandboxes = ['native', 'halo1', 'halo2', 'halo3']\nseeds = [1, 2]\n[a]\n";
    let b = batch(text, "map = 'lockout'\n[[bot]]\n[[bot]]\n").unwrap();
    assert_eq!(b.runs.len(), 2 * 4 * 2);
    assert_eq!(b.runs[0].id, "lockout-native-s1");
    assert_eq!(b.runs[0].config.sandbox.as_deref(), Some("native"));
    assert_eq!(b.runs[3].id, "lockout-halo1-s2");
    assert_eq!(b.runs[15].id, "halo1_a10-halo3-s2");
    assert_eq!(b.runs[15].config.sandbox.as_deref(), Some("halo3"));
    // No sandboxes axis: ids and the match's own sandbox stay as they were.
    let plain = batch(BATCH, "map = 'lockout'\nsandbox = 'halo1'\n[[bot]]\n[[bot]]\n").unwrap();
    assert_eq!(plain.runs[0].id, "lockout-s1");
    assert_eq!(plain.runs[0].config.sandbox.as_deref(), Some("halo1"));
    let bad = batch(
        "out = 'r'\nmatch = 'm.toml'\nsandboxes = ['halo9']\n[a]\n",
        "map = 'lockout'\n[[bot]]\n[[bot]]\n",
    )
    .unwrap_err();
    assert!(bad.contains("unknown sandbox"), "{bad}");
}

/// The every-map, every-sandbox batch in docs/runtime/sim-examples stays valid:
/// every map found, 4 sandboxes, 3 seeds, Slayer and CTF.
#[test]
fn the_all_maps_all_sandboxes_example_expands() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/runtime/sim-examples");
    let file = dir.join("all-maps-all-sandboxes.toml");
    // Only `h2 sim batch` can list the maps.
    assert!(load_batch(&file).unwrap_err().contains("h2 sim batch"));
    // 12 disc maps and 31 store levels: 43.
    let found: Vec<String> = (0..12)
        .map(|i| format!("disc{i}"))
        .chain((0..31).map(|i| format!("halo{}/lvl{i}", if i % 2 == 0 { 1 } else { 3 })))
        .collect();
    let b = load_batch_with(&file, &|| Ok(found.clone())).unwrap();
    assert!(b.config.acceptance);
    assert_eq!(b.config.maps, found);
    assert_eq!(b.config.sandboxes, ["native", "halo1", "halo2", "halo3"]);
    assert_eq!(b.runs.len(), 43 * 4 * 3 * 2);
    let ids: std::collections::HashSet<_> = b.runs.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids.len(), b.runs.len(), "every run id is its own");
    assert!(ids.contains("halo3_lvl1-ctf-halo1-s3"));
    assert!(ids.contains("disc0-slayer-native-s1"));
    let r = &b.runs[0];
    assert_eq!(r.config.bots.len(), 4);
    assert_eq!(r.config.time_limit_s, Some(120));
    let ctf = b.runs.iter().find(|r| r.id == "disc0-ctf-native-s1").unwrap();
    assert_eq!(ctf.config.team_play, Some(true));
}

#[test]
fn maps_may_be_one_string_and_all_mp_keeps_the_names_beside_it() {
    let one: BatchConfig = toml::from_str("out = 'r'\nmatch = 'm'\nmaps = 'lockout'\n[a]\n").unwrap();
    assert_eq!(one.maps, ["lockout"]);
    let mut maps = vec!["zanzibar".to_string(), "ALL-MP".to_string(), "lockout".to_string()];
    expand_maps(&mut maps, &|| Ok(vec!["lockout".into(), "halo3/guardian".into()])).unwrap();
    assert_eq!(maps, ["zanzibar", "lockout", "halo3/guardian"]);
    let mut plain = vec!["lockout".to_string()];
    expand_maps(&mut plain, &|| Err("not called".into())).unwrap();
    assert!(expand_maps(&mut vec![ALL_MP.into()], &|| Ok(vec![])).unwrap_err().contains("no multiplayer map"));
    // A plan that was never expanded says so.
    let e = batch("out = 'r'\nmatch = 'm.toml'\nmaps = 'all-mp'\n[a]\n", "map = 'lockout'\n[[bot]]\n[[bot]]\n").unwrap_err();
    assert!(e.contains("was not expanded"), "{e}");
}
