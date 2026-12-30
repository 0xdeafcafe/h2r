//! `game.load` and `game.levels` (docs/extensions/agent/agent-api.md, "Loading a
//! level"): queue any campaign mission or multiplayer map on the disc as
//! the next game, from the main menu or a running game.
//!
//! The level is resolved as `h2 play --level` resolves it
//! (`level_boot::resolve_in`: the disc's maps, then the campaigns installed
//! under the data root), and its options are built with the level boot's
//! steps (`level_boot::game_steps`), made by the agent's guest calls at the
//! next tick (`agent::sim::calls::Call::QueueGame`), the path
//! `maps.test.load` and `game.menu` take. A multiplayer map gets a local
//! game on the named game type's default variant (`VARIANT_DEFAULTS`'s
//! second argument, docs/formats/variants/community-gametypes.md). An installed
//! Firefight kit map (`level_boot::kit`) is a Firefight match unless a retail
//! game type is named: its variant record is the wave set's list entry's
//! (`community_variants::firefight_record`), written whole in place of the
//! default.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use agent::sim::calls::{self, Arg, Call, GameStep};
use agent::{Access, Agent, GameCtx};
use agent_proto::game_load::{self as wire, Level, Levels, LoadParams, Loaded, method};
use agent_proto::{RpcError, code};
use serde_json::{Value, json};

use crate::level_boot::{self, Difficulty, DiscLevel, Kind, Request};

/// Ticks `game.load` waits for the guest calls (one tick makes them).
const CALL_TICKS: u64 = 30;

fn invalid(msg: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, msg)
}

fn unavailable(msg: impl Into<String>) -> RpcError {
    RpcError::new(code::UNAVAILABLE, msg)
}

/// Why a game can't be queued in a session of simulation mode `sim_mode`
/// (`cheats::sim_mode`): a co-op or networked session runs one game for
/// every machine, so only this one would leave it.
pub fn session_refusal(sim_mode: Option<u32>) -> Option<&'static str> {
    match sim_mode {
        Some(2..=5) => Some(
            "a co-op or networked session: every machine plays its game; leave it first \
             (game.menu)",
        ),
        _ => None,
    }
}

/// A request checked and resolved: what `game.load` queues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub req: Request,
    /// The game type of a multiplayer map's default variant; `None` for a
    /// campaign mission and for a Firefight match (the request carries its
    /// variant record).
    pub game_type: Option<u32>,
    /// A Firefight match's wave set name.
    pub set: Option<String>,
}

/// The built-in wave sets a Firefight match on the kit of `base` can name:
/// the generic ones and that map's own.
fn sets_for(base: &str) -> Vec<&'static ::firefight::builtin::Variant> {
    ::firefight::builtin::variants()
        .iter()
        .filter(|w| w.map.is_none_or(|m| crate::lobby_start::same_map(base, m)))
        .collect()
}

/// The wave set `set` names among the sets `base`'s kit takes (the first
/// when `set` is none), any case.
fn pick_set(base: &str, set: Option<&str>) -> Result<&'static ::firefight::builtin::Variant, RpcError> {
    let sets = sets_for(base);
    let names = || sets.iter().map(|w| w.def.name.as_str()).collect::<Vec<_>>().join(", ");
    match set {
        None => sets.first().copied().ok_or_else(|| invalid("no wave set suits this map")),
        Some(s) => sets
            .iter()
            .find(|w| w.def.name.eq_ignore_ascii_case(s.trim()))
            .copied()
            .ok_or_else(|| invalid(format!("set {s:?}: one of {}", names()))),
    }
}

/// `req` made a Firefight match on wave set `wave`: its variant record is
/// the one the lobby's list entry carries.
fn firefight(req: &mut Request, wave: &::firefight::builtin::Variant) -> Result<(), RpcError> {
    let record = crate::community_variants::firefight_record(wave).map_err(invalid)?;
    req.set_variant(&variants::portable::export(&record))
        .map_err(|e| invalid(format!("{e:#}")))
}

/// `p` checked and resolved: an installed Firefight kit by `kit`, else a
/// level by `resolve` (`level_boot::resolve_in` in the game). On a kit,
/// no `variant` or `"firefight"` is a Firefight match; a retail game type
/// plays on the kit map as on any other.
pub fn plan(
    p: &LoadParams,
    kit: impl FnOnce(&str) -> Option<level_boot::Kit>,
    resolve: impl FnOnce(&str, Difficulty) -> anyhow::Result<Request>,
) -> Result<Plan, RpcError> {
    if p.scenario.trim().is_empty() {
        return Err(invalid("scenario: a map name or scenario path (game.levels lists them)"));
    }
    let difficulty = p
        .difficulty
        .as_deref()
        .map(Difficulty::parse)
        .transpose()
        .map_err(|e| invalid(format!("difficulty: {e}")))?
        .unwrap_or_default();
    let fight = p.variant.as_deref().is_some_and(|v| v.trim().eq_ignore_ascii_case(wire::FIREFIGHT));
    let game_type = p
        .variant
        .as_deref()
        .filter(|_| !fight)
        .map(|v| {
            wire::game_type(v).ok_or_else(|| {
                invalid(format!(
                    "variant {v:?}: one of {}, {}",
                    wire::GAME_TYPES.join(", "),
                    wire::FIREFIGHT
                ))
            })
        })
        .transpose()?;
    if let Some(k) = kit(&p.scenario) {
        let mut req = k.request;
        if p.difficulty.is_some() {
            return Err(invalid(format!(
                "{} is a multiplayer map: difficulty is for campaign missions",
                req.name
            )));
        }
        if p.variant.is_none() || fight {
            let wave = pick_set(&k.base, p.set.as_deref())?;
            firefight(&mut req, wave)?;
            return Ok(Plan { req, game_type: None, set: Some(wave.def.name.clone()) });
        }
        if p.set.is_some() {
            return Err(invalid("set: for a Firefight match (variant firefight)"));
        }
        return Ok(Plan {
            req,
            game_type: Some(game_type.unwrap_or(level_boot::GAME_TYPE_SLAYER)),
            set: None,
        });
    }
    if fight {
        return Err(invalid(format!(
            "variant firefight: {:?} is not an installed Firefight kit map (game.levels lists them under firefight)",
            p.scenario
        )));
    }
    if p.set.is_some() {
        return Err(invalid("set: for a Firefight match on a kit map (variant firefight)"));
    }
    let req = resolve(&p.scenario, difficulty).map_err(|e| invalid(format!("{e:#}")))?;
    match req.kind {
        Kind::Campaign if game_type.is_some() => Err(invalid(format!(
            "{} is a campaign mission: variant is for multiplayer maps",
            req.name
        ))),
        Kind::Multiplayer if p.difficulty.is_some() => Err(invalid(format!(
            "{} is a multiplayer map: difficulty is for campaign missions",
            req.name
        ))),
        Kind::Campaign => Ok(Plan { req, game_type: None, set: None }),
        Kind::Multiplayer => Ok(Plan {
            req,
            game_type: Some(game_type.unwrap_or(level_boot::GAME_TYPE_SLAYER)),
            set: None,
        }),
    }
}

/// The guest-call steps for `req`: the level boot's, with a multiplayer
/// map's default variant built for `game_type`. A request that carries a
/// variant record writes it instead, so there is no default to patch.
/// `None` when the options can't hold the request.
pub fn steps(req: &Request, game_type: Option<u32>) -> Option<Vec<GameStep>> {
    let mut steps = level_boot::game_steps(req)?;
    if let Some(t) = game_type.filter(|_| req.variant.is_none()) {
        for s in &mut steps {
            if let GameStep::Call { target, args, .. } = s
                && *target == level_boot::VARIANT_DEFAULTS
                && let Some(a) = args.get_mut(1)
            {
                *a = Arg::Value(t);
            }
        }
    }
    Some(steps)
}

/// The disc's levels as `game.levels` lists them; the installed kits
/// (`firefight`) are filled by `install`, as they come with the map list.
pub fn levels(disc: &[DiscLevel]) -> Levels {
    let of = |k: Kind| {
        let mut v: Vec<Level> = disc
            .iter()
            .filter(|l| l.kind == k)
            .map(|l| Level {
                name: l.name.clone(),
                scenario: l.scenario.clone(),
            })
            .collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    };
    Levels {
        campaign: of(Kind::Campaign),
        multiplayer: of(Kind::Multiplayer),
        firefight: Vec::new(),
        difficulties: wire::DIFFICULTIES.iter().map(|s| (*s).into()).collect(),
        variants: wire::GAME_TYPES.iter().map(|s| (*s).into()).collect(),
        sets: ::firefight::builtin::variants().iter().map(|w| w.def.name.clone()).collect(),
    }
}

/// The installed Firefight kit maps as `game.levels` lists them.
fn kit_levels() -> Vec<Level> {
    level_boot::kit_names()
        .into_iter()
        .map(|(name, scenario)| Level { name, scenario })
        .collect()
}

fn params<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, RpcError> {
    let v = if v.is_null() { json!({}) } else { v };
    serde_json::from_value(v).map_err(|e| invalid(e.to_string()))
}

/// Why the level queued as `name` cannot be loaded, once the level backend
/// has refused it (`sandbox::active`): in place of a wait on the main menu,
/// where the game goes when a level's file does not open.
fn load_refusal(sandbox: &vfs::level_map::ActiveSandbox, name: &str) -> Option<String> {
    let why = sandbox.unserved(name)?;
    Some(format!("{name} cannot be loaded: {why}"))
}

/// Why `scenario`, a level's name or path, cannot be loaded while it is still
/// to come to this device. It goes before the others from now on.
fn coming_refusal(scenario: &str) -> Option<String> {
    let name = scenario
        .rsplit(['/', '\\'])
        .next()?
        .trim_end_matches(".map");
    let comes = crate::maps_coming::refused(name)?;
    Some(if comes {
        format!("{name} is still downloading to this device. It comes before the others now")
    } else {
        format!("{name} is not on this device yet, and no computer sends it: press Play in ick")
    })
}

/// Registers `game.load`, `game.levels` and `game.coming` on `agent`. `calls` is the
/// agent's guest-call queue; without it `game.load` answers unavailable.
pub fn install(agent: &Agent, calls: Option<calls::Shared>, disc: &Path, data_root: &Path) {
    let disc: Arc<PathBuf> = Arc::new(disc.to_owned());
    let data_root: Arc<PathBuf> = Arc::new(data_root.to_owned());

    // The disc doesn't change while the game runs, so it is read once. A
    // device that a computer still sends maps to gets more of them.
    let cache: Arc<OnceLock<Result<Levels, String>>> = Arc::default();
    let d = Arc::clone(&disc);
    agent.add_method(method::LEVELS, Access::Read, move |_| {
        let read = || {
            level_boot::disc_levels(&d)
                .map(|l| levels(&l))
                .map_err(|e| format!("{e:#}"))
        };
        let here = if crate::maps_coming::linked() {
            read()
        } else {
            cache.get_or_init(read).clone()
        };
        here.map(|mut l| {
            l.firefight = kit_levels();
            serde_json::to_value(l).expect("serialises")
        })
        .map_err(unavailable)
    });

    agent.add_method(method::COMING, Access::Read, |_| {
        Ok(serde_json::to_value(crate::maps_coming::answer()).expect("serialises"))
    });

    agent.add_game_method(method::LOAD, Access::Act, move |v, ctx| {
        let p: LoadParams = params(v)?;
        let mut sim_mode = None;
        if !ctx
            .reader
            .with_guest(&mut |g| sim_mode = crate::cheats::sim_mode(&*g))
        {
            return Err(unavailable("guest memory unavailable"));
        }
        if let Some(why) = session_refusal(sim_mode) {
            return Err(unavailable(why));
        }
        let q = calls.clone().ok_or_else(|| {
            unavailable(
                "the game's own functions aren't reachable here: the agent-calls feature isn't \
                 installed",
            )
        })?;
        if let Some(why) = coming_refusal(&p.scenario) {
            return Err(unavailable(why));
        }
        let Plan { req, game_type, set } = plan(&p, level_boot::kit, |name, difficulty| {
            level_boot::resolve_in(disc.as_path(), Some(data_root.as_path()), name, difficulty)
        })?;
        let steps = steps(&req, game_type).ok_or_else(|| {
            invalid(format!("{}: the path is longer than the options hold", req.scenario))
        })?;
        // What the open that follows says, not an earlier one.
        let sandbox = crate::sandbox::active();
        sandbox.forget_unserved(&req.name);
        let ticket = calls::submit(&q, Call::QueueGame { steps }).map_err(unavailable)?;
        let (asked, level) = (sandbox.clone(), req.name.clone());
        ctx.watch_load(&req.name, Box::new(move || load_refusal(&asked, &level)));
        eprintln!("game.load: queueing {} ({}, {})", req.name, req.scenario, req.game());
        let (kind, difficulty, variant) = match req.kind {
            Kind::Campaign => ("campaign", Some(req.difficulty.to_string()), None),
            Kind::Multiplayer => (
                "multiplayer",
                None,
                if set.is_some() {
                    Some(wire::FIREFIGHT.to_owned())
                } else {
                    game_type
                        .and_then(|t| wire::GAME_TYPES.get(t as usize))
                        .map(|s| (*s).to_owned())
                },
            ),
        };
        let (name, scenario) = (req.name.clone(), req.scenario.clone());
        ctx.defer(
            CALL_TICKS,
            Box::new(move |_: &mut GameCtx<'_>| {
                let out = ticket.outcome()?;
                if let Some(why) = load_refusal(&sandbox, &name) {
                    return Some(Err(unavailable(why)));
                }
                Some(out.map(|v| {
                    json!(Loaded {
                        name: name.clone(),
                        scenario: scenario.clone(),
                        kind: kind.into(),
                        difficulty: difficulty.clone(),
                        variant: variant.clone(),
                        set: set.clone(),
                        check: v["check"].as_bool().unwrap_or(false),
                        queued: v["queued"].as_bool().unwrap_or(false),
                    })
                }))
            }),
        );
        Ok(Value::Null)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_still_to_come_is_refused_and_goes_first() {
        use crate::maps_coming::{tell, tests, wants};
        let _alone = tests::alone();
        assert_eq!(coming_refusal("zanzibar"), None);
        tell(tests::coming(&["zanzibar"]));
        assert_eq!(coming_refusal("lockout"), None);
        let why = coming_refusal("scenarios\\multi\\zanzibar\\zanzibar").unwrap();
        assert!(why.starts_with("zanzibar is still downloading"), "{why}");
        assert_eq!(wants().picked, ["zanzibar"]);
    }

    fn lockout() -> Request {
        Request {
            name: "lockout".into(),
            scenario: "scenarios\\multi\\lockout\\lockout".into(),
            campaign: u32::MAX,
            map: 3,
            difficulty: Difficulty::default(),
            kind: Kind::Multiplayer,
            variant: None,
            options: None,
        }
    }

    fn mombasa(d: Difficulty) -> Request {
        Request {
            name: "03a_oldmombasa".into(),
            scenario: "scenarios\\solo\\03a_oldmombasa\\03a_oldmombasa".into(),
            campaign: 0,
            map: 3,
            difficulty: d,
            kind: Kind::Campaign,
            variant: None,
            options: None,
        }
    }

    fn load(scenario: &str, difficulty: Option<&str>, variant: Option<&str>) -> LoadParams {
        LoadParams {
            scenario: scenario.into(),
            difficulty: difficulty.map(Into::into),
            variant: variant.map(Into::into),
            set: None,
        }
    }

    #[test]
    fn a_campaign_mission_takes_a_difficulty_and_a_map_a_variant() {
        let Plan { req: r, game_type: t, .. } = plan(&load("03a_oldmombasa", Some("Legendary"), None), |_| None, |n, d| {
            assert_eq!(n, "03a_oldmombasa");
            Ok(mombasa(d))
        })
        .unwrap();
        assert_eq!((r.difficulty, t), (Difficulty::Legendary, None));
        let Plan { game_type: t, .. } = plan(&load("lockout", None, None), |_| None, |_, _| Ok(lockout())).unwrap();
        assert_eq!(t, Some(level_boot::GAME_TYPE_SLAYER));
        let Plan { game_type: t, .. } = plan(&load("lockout", None, Some("CTF")), |_| None, |_, _| Ok(lockout())).unwrap();
        assert_eq!(t, Some(4));
    }

    #[test]
    fn mismatched_or_unknown_params_are_refused_before_anything_is_queued() {
        let e = |p: LoadParams, r: Request| plan(&p, |_| None, |_, _| Ok(r)).unwrap_err().code;
        assert_eq!(e(load("lockout", Some("heroic"), None), lockout()), code::INVALID_PARAMS);
        assert_eq!(
            e(load("03a_oldmombasa", None, Some("slayer")), mombasa(Difficulty::Normal)),
            code::INVALID_PARAMS
        );
        assert_eq!(e(load("lockout", Some("mythic"), None), lockout()), code::INVALID_PARAMS);
        assert_eq!(e(load("lockout", None, Some("race")), lockout()), code::INVALID_PARAMS);
        assert_eq!(e(load(" ", None, None), lockout()), code::INVALID_PARAMS);
        let err = plan(&load("nowhere", None, None), |_| None, |_, _| {
            Err(anyhow::anyhow!("no level \"nowhere\"; the disc has: ..."))
        })
        .unwrap_err();
        assert_eq!(err.code, code::INVALID_PARAMS);
        assert!(err.message.contains("the disc has"), "{err:?}");
    }

    #[test]
    fn a_maps_steps_build_the_named_game_types_variant() {
        let variant_arg = |steps: &[GameStep]| {
            steps.iter().find_map(|s| match s {
                GameStep::Call { target, args, .. } if *target == level_boot::VARIANT_DEFAULTS => {
                    Some(args.clone())
                }
                _ => None,
            })
        };
        let base = level_boot::game_steps(&lockout()).unwrap();
        let s = steps(&lockout(), Some(4)).unwrap();
        assert_eq!(s.len(), base.len());
        assert_eq!(
            variant_arg(&s).unwrap(),
            vec![Arg::Options(level_boot::OPT_VARIANT), Arg::Value(4)]
        );
        assert_eq!(steps(&lockout(), Some(0)).unwrap(), base);
        // A campaign mission has no variant step; its steps are the boot's.
        let m = mombasa(Difficulty::Heroic);
        assert_eq!(steps(&m, None).unwrap(), level_boot::game_steps(&m).unwrap());
        assert!(variant_arg(&steps(&m, None).unwrap()).is_none());
    }

    #[test]
    fn a_level_the_backend_refused_is_named_with_its_reason() {
        let sandbox = vfs::level_map::ActiveSandbox::default();
        assert_eq!(load_refusal(&sandbox, "lockout"), None);
        sandbox.note_unserved("native", "lockout", r"maps\lockout.map", "missing tag");
        sandbox.note_unserved("native", "halo1/a30", r"maps\halo1_a30.map", "no room");
        assert_eq!(load_refusal(&sandbox, "lockout").as_deref(), Some("lockout cannot be loaded: missing tag"));
        assert_eq!(load_refusal(&sandbox, "halo1_a30").as_deref(), Some("halo1_a30 cannot be loaded: no room"));
        assert_eq!(load_refusal(&sandbox, "midship"), None);
        sandbox.forget_unserved("lockout");
        assert_eq!(load_refusal(&sandbox, "lockout"), None);
    }

    #[test]
    fn co_op_and_networked_sessions_refuse_a_load() {
        for m in [None, Some(0), Some(1)] {
            assert_eq!(session_refusal(m), None, "{m:?}");
        }
        for m in 2..=5 {
            assert!(session_refusal(Some(m)).is_some(), "{m}");
        }
    }

    #[test]
    fn levels_are_listed_by_kind_and_name() {
        let disc = [
            DiscLevel { name: "zanzibar".into(), scenario: "z".into(), kind: Kind::Multiplayer },
            DiscLevel { name: "01a_tutorial".into(), scenario: "t".into(), kind: Kind::Campaign },
            DiscLevel { name: "ascension".into(), scenario: "a".into(), kind: Kind::Multiplayer },
        ];
        let l = levels(&disc);
        let names = |v: &[Level]| v.iter().map(|l| l.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&l.campaign), ["01a_tutorial"]);
        assert_eq!(names(&l.multiplayer), ["ascension", "zanzibar"]);
        assert_eq!(l.variants[4], "ctf");
        assert_eq!(l.difficulties, ["easy", "normal", "heroic", "legendary"]);
    }

    fn kit_for(base: &'static str) -> impl FnOnce(&str) -> Option<level_boot::Kit> {
        move |name| {
            (name == "firefight-coagulation").then(|| level_boot::Kit {
                request: Request {
                    name: "m-00000007".into(),
                    scenario: "t:\\$C\\00000007\\m-00000007".into(),
                    campaign: u32::MAX,
                    map: 7,
                    difficulty: Difficulty::Normal,
                    kind: Kind::Multiplayer,
                    variant: None,
                    options: None,
                },
                base: base.into(),
            })
        }
    }

    fn fight(variant: Option<&str>, set: Option<&str>) -> LoadParams {
        LoadParams { set: set.map(Into::into), ..load("firefight-coagulation", None, variant) }
    }

    fn no_disc(_: &str, _: Difficulty) -> anyhow::Result<Request> {
        Err(anyhow::anyhow!("not on the disc"))
    }

    fn calls_variant_defaults(steps: &[GameStep]) -> bool {
        steps
            .iter()
            .any(|s| matches!(s, GameStep::Call { target, .. } if *target == level_boot::VARIANT_DEFAULTS))
    }

    #[test]
    fn a_kit_map_starts_firefight_with_the_wave_sets_record() {
        let first = &::firefight::builtin::variants()[0];
        for p in [
            fight(None, None),
            fight(Some("firefight"), None),
            fight(Some(" Firefight "), Some(&first.def.name.to_ascii_lowercase())),
        ] {
            let plan = plan(&p, kit_for("Coagulation"), no_disc).unwrap();
            assert_eq!(plan.set.as_deref(), Some(first.def.name.as_str()), "{p:?}");
            assert_eq!(plan.game_type, None);
            let s = steps(&plan.req, plan.game_type).unwrap();
            assert!(!calls_variant_defaults(&s), "{p:?}");
            let bytes = s
                .iter()
                .find_map(|s| match s {
                    GameStep::Write { offset, bytes } if *offset == level_boot::OPT_VARIANT => {
                        Some(bytes.clone())
                    }
                    _ => None,
                })
                .expect("the variant record is written");
            let record = variants::GameVariant::from_bytes(&bytes).unwrap();
            let script = variants::ext::Ext::in_effect(record.ext_block()).script;
            assert_eq!(script.mode, variants::ext::Mode::Firefight);
            assert_eq!(script.prefix, first.prefix);
        }
    }

    #[test]
    fn firefight_params_that_cannot_hold_are_refused_naming_the_choices() {
        let refused = |p: LoadParams, kit: bool| {
            let e = if kit {
                plan(&p, kit_for("Coagulation"), no_disc)
            } else {
                plan(&p, |_| None, |_, _| Ok(lockout()))
            }
            .unwrap_err();
            assert_eq!(e.code, code::INVALID_PARAMS, "{p:?}");
            e.message
        };
        // Firefight on a map that is not a kit.
        assert!(refused(load("lockout", None, Some("firefight")), false).contains("game.levels"));
        // An unknown set names the valid ones.
        let m = refused(fight(None, Some("no-such-set")), true);
        assert!(m.contains(&::firefight::builtin::variants()[0].def.name), "{m}");
        // A set without Firefight.
        let p = LoadParams { set: Some("holdout".into()), ..load("lockout", None, None) };
        refused(p, false);
        refused(fight(Some("slayer"), Some("holdout")), true);
        // A wave set of another map's kit.
        if let Some(w) = ::firefight::builtin::variants().iter().find(|w| w.map.is_some()) {
            let p = fight(None, Some(&w.def.name));
            let e = plan(&p, kit_for("Not That Map"), no_disc).unwrap_err();
            assert_eq!(e.code, code::INVALID_PARAMS);
        }
        // Difficulty is for campaign missions.
        let p = LoadParams { difficulty: Some("heroic".into()), ..fight(None, None) };
        refused(p, true);
        // An unknown game type names the retail ones and Firefight.
        assert!(refused(fight(Some("race"), None), true).contains("firefight"));
    }

    #[test]
    fn a_retail_game_type_on_a_kit_map_keeps_its_default_variant_call() {
        let plan = plan(&fight(Some("ctf"), None), kit_for("Coagulation"), no_disc).unwrap();
        assert_eq!((plan.game_type, plan.set.as_deref(), plan.req.variant.is_none()), (Some(4), None, true));
        let s = steps(&plan.req, plan.game_type).unwrap();
        assert!(calls_variant_defaults(&s));
        let plan = super::plan(&fight(Some("slayer"), None), kit_for("Coagulation"), no_disc).unwrap();
        assert_eq!(plan.game_type, Some(level_boot::GAME_TYPE_SLAYER));
    }

    #[test]
    fn levels_list_the_firefight_sets() {
        let l = levels(&[]);
        assert!(l.firefight.is_empty());
        assert_eq!(l.sets.first(), Some(&::firefight::builtin::variants()[0].def.name));
    }
}
