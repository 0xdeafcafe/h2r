//! The feature plan, built from the registration code boot runs.
//!
//! A clash (two features hooking one point the same way with no order
//! between them) makes boot refuse the plan and the game stop at launch.
//! These tests call [`register_core`](super::register_core) and
//! [`register_late`](super::register_late) with test inputs, add the
//! registrations `run_hosted_with_live` makes between and after them (the
//! Theater, the lab takeover, the host metrics, the light host's skips, the
//! return to the menu, the render aspect, Forge) and build the plan, so the
//! clash fails here. [`every_registration_site_in_boot_is_accounted_for`]
//! fails when boot gains a registration this file does not know.

use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) use super::profiles::{Case, registry};
use super::profiles::{registry_for_profile, registry_with_film};

/// Every switch that adds hooks, on (the native renderer, the engine leaves,
/// the sound table,
/// Forge, the actor capture, Firefight and the creature probe are on by
/// default; only the diagnostics and `impl.engine=on` are spelled out;
/// `rules`, on by default too, stays named).
pub(crate) const ALL_ON: &str = "impl.engine=on,render-timing,actor-net,firefight,rules";

impl Case {
    fn describe(&self) -> String {
        format!("{self:?}")
    }
}

/// Builds the plan for `case`; the refusal, if any, says which features clash.
fn plan(case: &Case) -> Result<hooks::Plan, String> {
    registry(case).build(&hooks::Base).map_err(|conflicts| {
        let c: Vec<String> = conflicts.iter().map(ToString::to_string).collect();
        format!(
            "feature plan refused: {}\n  for {}",
            c.join("; "),
            case.describe()
        )
    })
}

fn assert_builds(case: &Case) {
    if let Err(e) = plan(case) {
        panic!("{e}");
    }
}

#[test]
fn the_creature_probe_plan_keeps_admission_on_in_both_arms() {
    use crate::actor_net::creature::FEATURE;

    for (switches, enabled) in [
        (format!("{ALL_ON},-{FEATURE}"), false),
        (ALL_ON.to_owned(), true),
    ] {
        let mut case = Case::full(&switches);
        case.coop_live = true;
        let plan = plan(&case).unwrap();
        let installed = |id| {
            plan.chains
                .values()
                .any(|chain| chain.hooks().any(|hook| hook.feature == id))
        };

        assert!(installed(crate::replication_admission::FEATURE));
        assert_eq!(installed(FEATURE), enabled);
    }
}

#[test]
fn a_desktop_player_registers_only_the_films_render_groups() {
    use film::RenderHooks::{Desktop, Gpu, Slim};
    for profile in [Slim, Desktop, Gpu] {
        if !super::compiled_render_hooks().supports(profile) {
            continue;
        }
        let plan = registry_for_profile(&Case::none(ALL_ON), profile)
            .build(&hooks::Base)
            .unwrap();
        let ids: Vec<_> = plan.features.iter().map(|f| f.id).collect();
        assert_eq!(ids.contains(&"native-map-work"), profile == Gpu);
        assert_eq!(ids.contains(&"native-world"), profile == Gpu);
        assert_eq!(ids.contains(&"native-hud"), profile == Gpu);
        assert_eq!(ids.contains(&"native-scene-lists"), profile == Gpu);
        // The shared plan interleaves each game's registrations with its own.
        // Keep both the allocation order and the VM's checkpoint sections.
        for group in [
            &["intro-hold", "h1-recordings", "h1-passengers", "layout-guest-calls"][..],
            &[
                "h1-particle-physics", "h1-flag", "h1-glow", "h1-lightning",
                "h1-sound-promotion", "h1-conversations", "h1-command-atoms",
                "campaign-squad-pools", "ai-pools", "ai-order-areas", "hs-runtime",
                "h1-health", "h1-ai-control",
                "h1-script-builtins", "data-salts",
            ],
            &["h1-hud", "h1-hud-text"],
            &["h1-projectiles", "h1-scope-zoom"],
        ] {
            assert!(ids.windows(group.len()).any(|ids| ids == group), "{profile:?}: {group:?}");
        }
        for id in ["hs-runtime", "h1-script-builtins"] {
            let saved = plan.snapshot.iter().find(|f| f.id == id).unwrap();
            assert_eq!(saved.policy.name(), "section", "{profile:?}: {id}");
        }
        if profile == Slim {
            assert!(
                plan.chains
                    .values()
                    .flat_map(|c| c.hooks())
                    .all(|h| {
                        // The native simulation is on in every profile.
                        h.feature != "render-loop"
                            && (!h.feature.starts_with("native-") || h.feature.starts_with("native-simulation"))
                    })
            );
        }
    }
}

#[test]
fn actor_net_is_on_unless_switched_off_with_the_host_capture_and_the_client_puppets() {
    for (switches, enabled) in [("-actor-net", false), ("", true)] {
        let plan = plan(&Case::full(switches)).unwrap();
        let mut hooks: Vec<_> = plan
            .chains
            .values()
            .flat_map(|chain| {
                chain
                    .hooks()
                    .filter(|hook| hook.feature == "actor-net")
                    .map(move |hook| (chain.point.name, hook.kind().as_str()))
            })
            .collect();
        // The tick's hooks are tick rows (`hooks::tick`).
        hooks.extend(
            plan.tick_rows
                .iter()
                .filter(|row| row.feature == "actor-net")
                .map(|row| ("GAME_TICK", row.run.kind().as_str())),
        );
        hooks.sort_unstable();
        if enabled {
            assert_eq!(
                hooks,
                [
                    ("AI_DIALOGUE_ENQUEUE", "observe_after"),
                    ("AI_DIALOGUE_ENQUEUE", "observe_before"),
                    // The host capture's and the client's new-match resets.
                    ("GAME_ACTIVATE", "observe_after"),
                    ("GAME_ACTIVATE", "observe_after"),
                    // The client applies presentation before the tick; the
                    // host captures after it.
                    ("GAME_TICK", "before"),
                    ("GAME_TICK", "observe_after"),
                ]
            );
        } else {
            assert!(hooks.is_empty());
        }
    }
}

#[cfg(feature = "gpu")]
#[test]
fn lod_distance_requires_a_gpu_profile_and_a_drawing_view() {
    use film::RenderHooks::{Desktop, Gpu, Slim};
    for profile in [Slim, Desktop, Gpu] {
        for drawing in [false, true] {
            let mut case = Case::full("");
            case.drawing = drawing;
            let plan = registry_for_profile(&case, profile)
                .build(&hooks::Base)
                .unwrap();
            let enabled = profile == Gpu && drawing;
            assert_eq!(
                plan.features
                    .iter()
                    .any(|feature| feature.id == "lod-distance"),
                enabled
            );
            // The guest's chooser is deleted: nothing hooks MODEL_LOD.
            assert!(!plan
                .chains
                .values()
                .any(|chain| chain.point.name == "MODEL_LOD"));
        }
    }
    // Disabling the LOD feature drops its scene-record sizing; the guest's
    // chooser (MODEL_LOD) is gone either way.
    for (switches, enabled) in [
        ("", true),
        ("-lod-distance", false),
    ] {
        let plan = registry_for_profile(&Case::full(switches), Gpu)
            .build(&hooks::Base)
            .unwrap();
        assert!(!plan.chains.values().any(|chain| chain.point.name == "MODEL_LOD"));
        assert_eq!(
            plan.chains.values().any(|chain| chain.point.name == "RESET_SCENE_RECORDS"),
            enabled
        );
    }
}

/// Boot with nothing optional: no settings, no XAPI, default switches.
#[test]
fn the_plan_builds_with_default_switches() {
    assert_builds(&Case::none(""));
    assert_builds(&Case::full(""));
}

/// Every switch that adds hooks on (the census in a second build), with everything a test can supply.
#[test]
fn the_plan_builds_with_every_hook_switch_on() {
    assert_builds(&Case::none(ALL_ON));
    assert_builds(&Case::full(ALL_ON));
    assert_builds(&Case::full(&format!("{ALL_ON},render-census")));
    // Forge is on by default; `-forge` leaves it out.
    assert_builds(&Case::full(ALL_ON));
    assert_builds(&Case::full(&format!("{ALL_ON},-forge")));
    // The sound table on every run: every entry it answers, the
    // listeners' before first among the bots' map swap.
    assert_builds(&Case::none(ALL_ON));
}

/// The biggest plans a test can build, every switch on, leave at least a
/// sixteenth of the guest arena (`hooks::arena`) free, so a few more
/// features do not refuse boot. The default plan leaves more.
#[test]
fn the_biggest_plans_leave_room_in_the_guest_arena() {
    use hooks::arena::ARENA_SIZE;
    let forge = format!("{ALL_ON},forge");
    for switches in [ALL_ON, forge.as_str()] {
        let mut case = Case::full(switches);
        case.coop_live = true;
        let plan = plan(&case).unwrap();
        // The window-and-agent configuration boot installs after the plan's
        // other features (`registry`'s `configure_takeover`): the lab
        // takeover consent's dialog is in the plan and has its page of
        // guest memory (`lab_takeover::Driver`), so it is counted below.
        assert!(
            plan.features.iter().any(|f| f.id == "lab-takeover" && f.off.is_none()),
            "the lab takeover consent is not in the plan for {}",
            case.describe()
        );
        assert!(
            !plan.mappings(|a| a.feature == "lab-takeover").is_empty(),
            "the lab takeover consent has no guest memory for {}",
            case.describe()
        );
        let used = plan.arena_used();
        // The biggest users first, so a failure names what grew.
        let mut by_feature: Vec<(&str, u32)> = plan
            .features
            .iter()
            .map(|f| {
                let bytes = plan.mappings(|a| a.feature == f.id).iter().map(|m| m.len).sum();
                (f.id, bytes)
            })
            .filter(|&(_, bytes)| bytes > 0)
            .collect();
        by_feature.sort_by_key(|&(_, bytes)| std::cmp::Reverse(bytes));
        by_feature.truncate(12);
        assert!(
            used <= ARENA_SIZE / 16 * 15,
            "{used:#x} of the arena's {ARENA_SIZE:#x} bytes used, for {}; the biggest: {by_feature:x?}",
            case.describe()
        );
    }
}

/// The rules runtime is on by default, and `-rules` takes it out of the plan.
#[cfg(feature = "rules")]
#[test]
fn the_rules_runtime_is_planned_unless_turned_off() {
    let has = |switches: &str| {
        plan(&Case::full(switches))
            .unwrap()
            .features
            .iter()
            .any(|f| f.id == crate::rules::feature::FEATURE && f.off.is_none())
    };
    assert!(has(""));
    assert!(has("rules"));
    assert!(has(ALL_ON));
    assert!(!has("-rules"));
}

/// The rules runtime answers no retail engine's scoring or role-making
/// routine, on or off: a script game's engine object calls none of them
/// (`rules::engine_object`), so none is hooked by it.
#[cfg(feature = "rules")]
#[test]
fn the_rules_runtime_hooks_no_retail_scoring_site() {
    const SCORING: [&str; 4] = ["JUGGERNAUT_KILL", "JUGGERNAUT_TICK", "SCORE_ADD", "SLAYER_KILL"];
    for switches in ["rules", ALL_ON, "", "-rules"] {
        let plan = plan(&Case::full(switches)).unwrap();
        let hooked: Vec<_> = plan
            .chains
            .values()
            .filter(|chain| SCORING.contains(&chain.point.name))
            .flat_map(|chain| {
                chain
                    .hooks()
                    .filter(|hook| hook.feature == crate::rules::feature::FEATURE)
                    .map(move |hook| (chain.point.name, hook.kind().as_str()))
            })
            .collect();
        assert!(hooked.is_empty(), "{switches:?}: {hooked:?}");
    }
}

/// With the rules runtime on, the record clean-up, the wire codec, the
/// protocol map and the content category each have the runtime's
/// `before` (`rules::record`), and no other feature's; off, none is hooked.
#[cfg(feature = "rules")]
#[test]
fn the_rules_runtime_answers_the_record_paths_unless_turned_off() {
    const PATHS: [&str; 5] = [
        "VARIANT_CATEGORY",
        "VARIANT_CLEAN_UP",
        "VARIANT_DECODE",
        "VARIANT_ENCODE",
        "VARIANT_PROTOCOL",
    ];
    let hooks = |switches: &str| {
        let plan = plan(&Case::full(switches)).unwrap();
        let mut at: Vec<_> = plan
            .chains
            .values()
            .filter(|chain| PATHS.contains(&chain.point.name))
            .flat_map(|chain| {
                chain
                    .hooks()
                    .map(move |hook| (chain.point.name, hook.feature, hook.kind().as_str()))
            })
            .collect();
        at.sort_unstable();
        at
    };
    let want: Vec<_> = PATHS
        .iter()
        .map(|&p| (p, crate::rules::feature::FEATURE, "before"))
        .collect();
    assert_eq!(hooks("rules"), want);
    assert_eq!(hooks(""), want);
    assert!(hooks("-rules").is_empty());
}

/// With the rules runtime on, every game start puts the script index's
/// engine object in and moves a record that would score beside its engine
/// onto the script index (`GAME_ACTIVATE`, two `before`s in the last class)
/// and the
/// spawn gather's jump on the engine index has the runtime's `before`
/// (`rules::engine_object`); off, neither is hooked by it.
#[cfg(feature = "rules")]
#[test]
fn the_rules_runtime_puts_in_the_script_index_engine_object_unless_turned_off() {
    const POINTS: [&str; 2] = ["GAME_ACTIVATE", "SPAWN_TYPE_MASK"];
    let hooks = |switches: &str| {
        let plan = plan(&Case::full(switches)).unwrap();
        let mut at: Vec<_> = plan
            .chains
            .values()
            .filter(|chain| POINTS.contains(&chain.point.name))
            .flat_map(|chain| {
                chain
                    .hooks()
                    .filter(|hook| hook.feature == crate::rules::feature::FEATURE)
                    .map(move |hook| (chain.point.name, hook.kind().as_str()))
            })
            .collect();
        at.sort_unstable();
        at
    };
    let want = vec![
        ("GAME_ACTIVATE", "before"),
        ("GAME_ACTIVATE", "before"),
        ("GAME_ACTIVATE", "observe_after"),
        ("SPAWN_TYPE_MASK", "before"),
    ];
    assert_eq!(hooks("rules"), want);
    assert_eq!(hooks(""), want);
    assert!(hooks("-rules").is_empty());
    // The spawn gather's site and its resume are image entries.
    let entries: Vec<u32> = crate::image_entries().collect();
    assert!(entries.contains(&guest_layout::points::game_types::SPAWN_TYPE_MASK.base));
    assert!(entries.contains(&guest_layout::points::game_types::SPAWN_TYPE_MASK_SLAYER));
}

/// With the multiplayer skulls on, every AI skull reader's campaign gate
/// (`guest_layout::points::skull_gates`) has the feature's one `before`, and each
/// gate's site and fall-through are image entries; off, no gate is hooked.
#[test]
fn every_ai_skull_gate_has_the_multiplayer_skulls_before_unless_turned_off() {
    use guest_layout::points::skull_gates::GATES;
    let hooked = |switches: &str| {
        let plan = plan(&Case::full(switches)).unwrap();
        let mut at: Vec<u32> = plan
            .chains
            .values()
            .filter(|chain| GATES.iter().any(|g| std::ptr::eq(chain.point, &g.site)))
            .flat_map(|chain| {
                chain
                    .hooks()
                    .filter(|hook| hook.feature == crate::skulls_mp::FEATURE)
                    .map(move |hook| {
                        assert_eq!(hook.kind().as_str(), "before", "{}", chain.point.name);
                        chain.addr
                    })
            })
            .collect();
        at.sort_unstable();
        at
    };
    let mut want: Vec<u32> = GATES.iter().map(|g| g.site.base).collect();
    want.sort_unstable();
    assert_eq!(hooked(""), want);
    assert!(hooked("-skulls-mp").is_empty());
    let entries: Vec<u32> = crate::image_entries().collect();
    for g in &GATES {
        assert!(entries.contains(&g.site.base), "{}", g.site.name);
        assert!(entries.contains(&g.resume), "{}", g.site.name);
    }
}

/// With Firefight on, the AI's multiplayer gate in
/// `ai_initialize_for_new_map` (`guest_layout::points::ai_gates`) has the
/// feature's one `before`, so a kit map's AI is initialised and squads can
/// be placed; the gate's site and its target are image entries. Off, the
/// gate is not hooked and a multiplayer map's AI stays off as in retail.
#[test]
fn a_firefight_map_initialises_its_ai_unless_firefight_is_off() {
    use guest_layout::points::ai_gates::{AI_NEW_MAP_INITIALISE, AI_NEW_MAP_MULTIPLAYER};
    let hooked = |switches: &str| {
        let plan = plan(&Case::full(switches)).unwrap();
        plan.chains
            .values()
            // The point is a `const`: each use is its own copy, so it is
            // matched by name and address, not by pointer.
            .filter(|chain| {
                chain.point.name == AI_NEW_MAP_MULTIPLAYER.name
                    && chain.point.base == AI_NEW_MAP_MULTIPLAYER.base
            })
            .flat_map(|chain| {
                chain
                    .hooks()
                    .filter(|hook| hook.feature == crate::firefight::feature::FEATURE)
                    .map(|hook| hook.kind().as_str())
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(hooked(""), ["before"]);
    assert!(hooked("-firefight").is_empty());
    let entries: Vec<u32> = crate::image_entries().collect();
    assert!(entries.contains(&AI_NEW_MAP_MULTIPLAYER.base));
    assert!(entries.contains(&AI_NEW_MAP_INITIALISE));
}

/// The features `run_hosted_with_live` adds around `register_core` and
/// `register_late`, present in the full case's plan.
#[test]
fn the_full_case_plans_every_feature_boot_adds_outside_the_registration_functions() {
    let full = plan(&Case::full("")).unwrap();
    let ids: Vec<_> = full.features.iter().map(|f| f.id).collect();
    #[allow(unused_mut)]
    let mut expected = vec![
        // `Theater::install`, before the core registrations.
        "theater-texts",
        "theater-link",
        "theater-pause-menu",
        "theater-pause-driver",
        // `join_link::install` with a Live HLE (in `register_core`).
        "live-join-link",
        // `AgentGlue::configure_takeover` with a window and player input.
        "lab-takeover",
        "lab-takeover-dialog",
        "lab-takeover-alongside-dialog",
        "lab-running-dialog",
        // `host_metrics::install` with an agent.
        "host-metrics",
    ];
    #[cfg(feature = "gpu")]
    expected.extend([
        // `render_aspect::install` with a drawing device.
        "render-aspect",
        // `return_to_menu::ReturnToMenu` on a window with no lockstep run.
        crate::return_to_menu::ID,
    ]);
    let missing: Vec<_> = expected
        .iter()
        .copied()
        .filter(|id| !ids.contains(id))
        .collect();
    assert!(
        missing.is_empty(),
        "the full case leaves out {missing:?}; planned: {ids:?}"
    );

    // The light host's registrations, and Forge, on by default.
    let mut light = Case::full("");
    light.light = true;
    let light = plan(&light).unwrap();
    assert!(
        light
            .features
            .iter()
            .any(|f| f.id == sim_bridge::sim_frame::ID)
    );
    let forge = plan(&Case::full("")).unwrap();
    assert!(forge.features.iter().any(|f| f.id == "forge"));
    let no_forge = plan(&Case::full("-forge")).unwrap();
    assert!(!no_forge.features.iter().any(|f| f.id == "forge"));
}

/// The headless host draws nothing (docs/live/live-server/dedicated-host/dedicated-host.md, "Light
/// host"): its plan has no render frame step, and every entry a guest frame
/// reaches a view or a present through is replaced by Rust, so no guest
/// render code runs on it.
#[test]
fn a_host_plan_reaches_no_guest_view_entry() {
    use guest_layout::points;
    let mut case = Case::full("");
    case.light = true;
    case.takeover = false;
    case.host_lobby = true;
    case.telemetry = false;
    let plan = plan(&case).unwrap();
    assert!(plan.is_on(sim_bridge::sim_frame::ID));
    assert!(!plan.is_on("render-frame"), "the render frame step is not on a host");
    assert!(
        !plan.features.iter().any(|f| f.id == "native-hud" || f.id == "frame-scene"),
        "no native renderer feature on a host"
    );
    let entries = [
        &points::RENDER_FRAME,
        &points::RENDER_GAME_VIEWS,
        &points::RENDER_OUTSIDE_VIEW,
        &points::RENDER_LOOP_VIEW,
        &points::RENDER_SIDE_VIEW,
        &points::RENDER_PRESENT,
    ];
    let replaced = plan.replaced(&entries.iter().map(|p| p.base).collect());
    for p in entries {
        assert!(replaced.contains_key(&p.base), "{} still runs its guest body on a host", p.name);
        let chain = plan.chains.get(&p.base).expect("a chain");
        let by = chain.implement.as_ref().map(|h| h.feature);
        assert_eq!(by, Some(sim_bridge::sim_frame::ID), "{} is not the host frame's", p.name);
    }
}

/// Theater playback draws through one_frame whatever the film's render
/// hook profile is, so its HUD and UI producers are in the plan for each.
#[cfg(feature = "gpu")]
#[test]
fn a_playback_plan_has_the_hud_features_for_every_render_hook_profile() {
    use film::RenderHooks::{Desktop, Gpu, Slim};
    for profile in [Slim, Desktop, Gpu] {
        if !super::compiled_render_hooks().supports(profile) {
            continue;
        }
        let mut case = Case::full("");
        case.replaying = true;
        let plan = registry_for_profile(&case, profile)
            .build(&hooks::Base)
            .unwrap_or_else(|c| panic!("{profile:?}: the plan refused: {} conflicts", c.len()));
        assert!(plan.is_on("render-frame"), "{profile:?}");
        assert!(plan.is_on("native-hud"), "{profile:?}: no HUD for the frame step's one_frame");
        assert!(plan.is_on(render_bridge::scene_step::ID), "{profile:?}: no scene seal");
        // A live player with a slim profile keeps its hooks off.
        let mut live = Case::full("");
        live.replaying = false;
        let live = registry_for_profile(&live, profile).build(&hooks::Base).unwrap();
        assert_eq!(live.is_on("native-hud"), profile == Gpu, "{profile:?}");
    }
}

#[cfg(feature = "gpu")]
#[test]
fn campaign_loading_keeps_every_entry_when_the_hud_is_off() {
    use film::RenderHooks::{Desktop, Gpu, Slim};
    use guest_layout::points as p;

    let entries = [
        &p::UI_LOADING_WIDGET_LOAD,
        &p::UI_LOADING_WIDGET_CONSTRUCT,
        &p::UI_LOADING_WIDGET_LOADER,
        &p::UI_LOADING_WIDGET_INIT,
        &p::UI_LOADING_WIDGET_UPDATE,
        &p::UI_LOADING_ERROR_ACK,
        &p::UI_LOADING_WIDGET_DISPOSE,
        &p::UI_LOADING_START,
        &p::UI_LOADING_CLOSE,
        &p::UI_LOADING_MUSIC,
        &p::UI_LOADING_PROGRESS,
        &p::UI_LOADING_DRAW,
        &p::CACHE_PROGRESS_DRAW,
    ];
    for profile in [Slim, Desktop, Gpu] {
        for replaying in [false, true] {
            let case = Case { replaying, ..Case::full("") };
            let plan = registry_for_profile(&case, profile).build(&hooks::Base).unwrap();
            assert!(plan.features.iter().any(|f| {
                f.id == "campaign-loading" && f.off.is_none() && f.presentation_only
            }));
            assert!(plan.snapshot.iter().any(|f| {
                f.id == "campaign-loading" && matches!(f.policy, hooks::SnapshotPolicy::Stateless)
            }));
            for point in entries {
                let implementation = plan.chains[&point.base].implement.as_ref().unwrap();
                assert_eq!(implementation.feature, "campaign-loading", "{}", point.name);
                assert!(implementation.replaces_guest(), "{}", point.name);
            }
        }
    }
    let light = Case { light: true, ..Case::none("") };
    assert!(!plan(&light).unwrap().is_on("campaign-loading"));
}

/// The arena, sim-extension and frame-guard features each declare a snapshot
/// policy, frame-guard before it reads its switch, so `state.save` is not
/// refused as "not audited for snapshots" with the switch off or on.
#[test]
fn the_arena_sim_ext_and_frame_guard_features_are_audited_for_snapshots() {
    for switches in ["", "impl.sim.frame-guard=on"] {
        let plan = plan(&Case::full(switches)).unwrap();
        for id in ["tag-arena", "map-list-slots", "sim-ext", "frame-guard"] {
            let Some(f) = plan.snapshot.iter().find(|f| f.id == id) else {
                continue;
            };
            assert!(
                !matches!(f.policy, hooks::SnapshotPolicy::Unaudited),
                "{id} is unaudited with {switches:?}"
            );
        }
        assert!(plan.snapshot.iter().any(|f| f.id == "tag-arena"), "tag-arena is always on");
        assert!(
            plan.snapshot.iter().any(|f| f.id == "map-list-slots"),
            "map-list-slots is always on"
        );
        assert!(
            plan.snapshot_blockers()
                .iter()
                .all(|(id, _)| !["tag-arena", "sim-ext", "frame-guard"].contains(id)),
            "idle, none of the three blocks a snapshot"
        );
    }
}

/// The feature set `h2 serve --system-link --host-light` plans with
/// `H2_HOST_LOBBY=1`: the core and late registrations, the light skips and
/// `sim-frame`, the host metrics and the dedicated lobby. A production boot
/// refused this plan (the lobby and the map select both hook the game tick
/// with no order) while every other plan test passed, because none added the
/// lobby. Every switch set, with and without Live, settings, a VFS and bots.
#[test]
fn the_light_host_with_the_dedicated_lobby_plans_with_no_refusal() {
    let mut failures = Vec::new();
    for switches in ["", ALL_ON] {
        for bits in 0u32..(1 << 4) {
            let mut case = Case::full(switches);
            case.light = true;
            case.takeover = false;
            case.host_lobby = true;
            case.live = bits & 1 != 0;
            case.settings = bits & 2 != 0;
            case.vfs = bits & 4 != 0;
            case.xapi = bits & 8 != 0;
            if let Err(e) = plan(&case) {
                failures.push(e);
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} cases refused:\n{}",
        failures.len(),
        dedup(failures).join("\n")
    );
    let mut case = Case::full("");
    case.light = true;
    case.takeover = false;
    case.host_lobby = true;
    let planned = plan(&case).unwrap();
    // map-select installs only once boot prepared the map catalogue, a
    // process-wide set this test does not make: it would leak into the
    // other plan tests, whose small guest arena it fills.
    {
        let id = "host-lobby";
        assert!(
            planned.features.iter().any(|f| f.id == id),
            "the light host plan has no {id}"
        );
    }
}

/// The match files `h2 sim run` takes, each planned as a sim run plans it:
/// the light host with the sim's features (`sim-metrics` with its tick hooks,
/// the drills', drops' and bounces' calls queue) beside every other
/// feature a game has. A pair that hooks one point in one class with no
/// order between them (grunt-carry and sim-metrics at `GAME_TICK` was one)
/// refuses here, not at `h2 sim run`.
#[test]
fn every_sim_example_plans_with_every_feature_a_game_has() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/runtime/sim-examples");
    let files = [
        "studio-spike.toml",
        "lockout-2v2.toml",
        "ascension-bounces.toml",
        "superbounce-drops.toml",
        "superbounce-ground-truth.toml",
        "superbounce-train-match.toml",
    ];
    let mut failures = Vec::new();
    for file in files {
        for switches in ["", ALL_ON] {
            for agent in [false, true] {
                let mut case = Case::full(switches);
                case.light = true;
                case.takeover = false;
                case.agent = agent;
                case.sim = Some(dir.join(file));
                match plan(&case) {
                    Ok(planned) => assert!(
                        planned.features.iter().any(|f| f.id == "sim-metrics"),
                        "{file}: the plan has no sim-metrics"
                    ),
                    Err(e) => failures.push(format!("{file}: {e}")),
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", dedup(failures).join("\n"));
}

/// Where boot registers features outside `register_core` and
/// `register_late` (`lib.rs`, `run_hosted_with_live`), with the plan test
/// that covers each, or why none can. Boot's `&mut features` and
/// `features.add(` sites are counted below: a new one fails the count, and
/// the fix is a row here and, if a test can build it without a disc, a
/// step in `registry_for_profile`.
const BOOT_SITES: &[(&str, &str)] = &[
    (
        "campaign_cache::configure",
        "not covered: its limit features are private; the multiplayer one is always added, the campaign one only when a map outgrows retail's cache slot",
    ),
    ("Theater::install", "Case::theater"),
    (
        "editor_bots::host::install",
        "not covered: an editor level with --bots hosts a loopback System Link lobby (game::editor_bots tests cover its seating)",
    ),
    (
        "register_core_film",
        "registry_for_profile (a film's session is not covered: it needs a recording)",
    ),
    ("render_aspect::install", "Case::drawing (gpu)"),
    ("plan::register_render_stream", "every case but Case::light"),
    ("register_late_for_profile", "registry_for_profile"),
    (
        "forge_glue::install",
        "Case::full, and `-forge` in the full-case plan test",
    ),
    ("AgentGlue::configure_takeover", "Case::takeover"),
    ("vr_headset::install", "Case::takeover"),
    (
        "dsound_glue::add_loop_agent_method",
        "not covered: needs the audio device (agent-audio)",
    ),
    ("register_viewer_skips", "Case::light"),
    ("host_metrics::install", "Case::agent"),
    ("host_lobby::install", "Case::host_lobby"),
    (
        "Sim::install_with_audio",
        "Case::sim (the sim examples' match files; its sim-audio arm and film playback not covered)",
    ),
    (
        "Attract::install",
        "not covered: its constructor is crate-private to game and needs the bink HLE",
    ),
    (
        "plan::register_sim",
        "its SimNative in every case (the registry helper adds it); its LightmapStore not covered: the store reads the running map's lightmap files",
    ),
    ("SimFrame", "Case::light"),
    (
        "RenderFrame",
        "every gpu case that is not Case::light (the registry helper adds it)",
    ),
    ("ReturnToMenu", "Case::drawing (gpu)"),
    (
        "host audit",
        "not covered: needs the generated module and the running stamp",
    ),
    ("theater::Observer", "registry_with_film"),
    ("film camera hooks", "not covered: needs a film session"),
];

/// Counts the registration call sites in boot's `lib.rs`.
#[test]
fn every_registration_site_in_boot_is_accounted_for() {
    let source = include_str!("../lib.rs");
    let code: String = source
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .flat_map(str::chars)
        .filter(|c| !c.is_whitespace())
        .collect();
    let sites = code.matches("&mutfeatures").count() + code.matches("features.add(").count();
    assert_eq!(
        sites,
        BOOT_SITES.len(),
        "boot's lib.rs registers features at {sites} places and BOOT_SITES lists {}; \
         add the new one to BOOT_SITES, and to registry_for_profile when a test can build it",
        BOOT_SITES.len()
    );
}

/// The optional pieces a case can supply, as one bit each: the first nine
/// (a settings store, XAPI, a VFS, telemetry, the level boot, an agent, the
/// lockstep harness, the co-op probe, signed-in co-op) then the Theater,
/// Live, the lab takeover and the light host.
const OPTIONAL_PIECES: u32 = 13;

/// How many pieces together a clash may need. Two features clash over a
/// point, and each is made by one piece or a pair of them, so three covers
/// a clash that needs a third piece present or absent as well.
const CLASH_STRENGTH: u32 = 3;

/// Rows of on/off for `pieces` pieces such that every choice of `strength`
/// pieces takes each of its `2^strength` on/off values in some row (a
/// covering array). Greedy, from the all-off row, every candidate row scored
/// per round: `O(rows * 2^pieces * C(pieces, strength))`, deterministic.
fn covering_rows(pieces: u32, strength: u32) -> Vec<u32> {
    let all = 1u32 << pieces;
    let groups: Vec<u32> = (0..all).filter(|m| m.count_ones() == strength).collect();
    // `covered[g][v]`: group g has shown the values `v` (a subset of its mask).
    let mut covered = vec![vec![false; all as usize]; groups.len()];
    let mut missing = groups.len() * (1 << strength);
    let mut rows = Vec::new();
    let mut next = Some(0);
    while missing > 0 {
        let row = next.take().unwrap_or_else(|| {
            (0..all)
                .max_by_key(|row| {
                    groups
                        .iter()
                        .enumerate()
                        .filter(|(g, mask)| !covered[*g][(row & **mask) as usize])
                        .count()
                })
                .expect("at least one candidate row")
        });
        for (g, mask) in groups.iter().enumerate() {
            let seen = &mut covered[g][(row & mask) as usize];
            if !*seen {
                *seen = true;
                missing -= 1;
            }
        }
        rows.push(row);
    }
    rows
}

/// The case for a row of [`OPTIONAL_PIECES`] bits.
fn case_for_row(switches: &str, row: u32) -> Case {
    let on = |n: u32| row & (1 << n) != 0;
    let first = Case {
        settings: on(0),
        #[cfg(feature = "gpu")]
        drawing: true,
        xapi: on(1),
        vfs: on(2),
        telemetry: on(3),
        level: on(4),
        agent: on(5),
        lockstep: on(6),
        coop_probe: on(7),
        coop_live: on(8),
        ..Case::none(switches)
    };
    with_second_group(&first, row >> 9)
}

/// The cases the sweep builds for `switches`: each covering row.
fn sweep_cases_for(switches: &str) -> Vec<Case> {
    covering_rows(OPTIONAL_PIECES, CLASH_STRENGTH)
        .into_iter()
        .map(|row| case_for_row(switches, row))
        .collect()
}

/// The cases the sweep builds: the covering rows under each switch set.
fn sweep_cases() -> Vec<Case> {
    let forge = format!("{ALL_ON},forge");
    ["", ALL_ON, forge.as_str()]
        .into_iter()
        .flat_map(sweep_cases_for)
        .collect()
}

/// Builds each case's plan with `plan`; the distinct refusals.
fn refusals(cases: &[Case], plan: impl Fn(&Case) -> Result<hooks::Plan, String>) -> Vec<String> {
    dedup(cases.iter().filter_map(|case| plan(case).err()).collect())
}

/// Every piece alone, and every three of them together on and off, with the
/// default switches and with every hook switch on: skulls and the Halo 1
/// options (a settings store), bots and the Clankers page (XAPI), map slots
/// and our skulls' map reads (a VFS), telemetry, the level boot, our cheats
/// (an agent), the lockstep harness and the co-op probe, the Theater, Live,
/// the lab takeover and the light host.
///
/// A clash comes from a feature one piece adds meeting a feature another
/// adds, so a covering array over the pieces ([`covering_rows`]) finds what
/// the full product of 2^13 does, in a few dozen builds instead of
/// thousands. [`the_sweep_finds_a_clash_that_needs_two_or_three_pieces`]
/// proves it finds one.
#[test]
fn the_plan_builds_with_every_combination_of_optional_features() {
    let failures = refusals(&sweep_cases(), plan);
    assert!(
        failures.is_empty(),
        "{} distinct refusals:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// A feature that hooks a made-up point with a `before` and no order, or
/// names that point's address as another name, so two of them clash.
struct Clasher(&'static str, &'static hooks::points::Point);

static CLASH_POINT: hooks::points::Point = hooks::points::Point::new(
    "TEST_CLASH",
    0x00ff_e000,
    hooks::points::Sig::Fn {
        args: &[],
        ret: None,
        pop: 0,
    },
    "docs/hooking/hooks/feature-engine.md",
);
static CLASH_ALIAS: hooks::points::Point = hooks::points::Point::new(
    "TEST_CLASH_ALIAS",
    0x00ff_e000,
    hooks::points::Sig::Opaque,
    "docs/hooking/hooks/feature-engine.md",
);

impl hooks::Feature for Clasher {
    fn manifest(&self) -> hooks::Manifest {
        hooks::Manifest::new(self.0, "test")
    }
    fn build(&self, b: &mut hooks::Builder) -> Result<(), hooks::BuildError> {
        b.raw()
            .before(self.1, self.0, |_| Ok(hooks::Flow::Continue));
        Ok(())
    }
}

/// `case`'s plan with two [`Clasher`]s added when `when` holds of it.
fn plan_with_clash(
    case: &Case,
    when: impl Fn(&Case) -> bool,
    second: &'static hooks::points::Point,
) -> Result<hooks::Plan, String> {
    let mut features = registry(case);
    if when(case) {
        features.add(&Clasher("clash-a", &CLASH_POINT)).unwrap();
        features.add(&Clasher("clash-b", second)).unwrap();
    }
    features.build(&hooks::Base).map_err(|conflicts| {
        let c: Vec<String> = conflicts.iter().map(ToString::to_string).collect();
        format!("feature plan refused: {}", c.join("; "))
    })
}

#[test]
fn the_sweep_finds_a_clash_that_needs_two_or_three_pieces() {
    let cases = sweep_cases_for(ALL_ON);
    // Nothing injected: the sweep is clean (the test above).
    assert!(refusals(&cases, |c| plan_with_clash(c, |_| false, &CLASH_POINT)).is_empty());
    // Two features both hooking a point before, no order, when a VFS and the
    // co-op probe are both present.
    let two = refusals(&cases, |c| {
        plan_with_clash(c, |c| c.vfs && c.coop_probe, &CLASH_POINT)
    });
    assert!(
        two.iter().any(|r| r.contains(
            "clash-a and clash-b both hook it before with no order between them"
        )),
        "{two:?}"
    );
    // Two names for one address, when telemetry, the level boot and a light
    // host are all present (three pieces).
    let three = refusals(&cases, |c| {
        plan_with_clash(c, |c| c.telemetry && c.level && c.light, &CLASH_ALIAS)
    });
    assert!(
        three.iter().any(|r| r.contains("is named both")),
        "{three:?}"
    );
    // And when the pieces are absent together: no XAPI, no agent, no Live.
    let absent = refusals(&cases, |c| {
        plan_with_clash(c, |c| !c.xapi && !c.agent && !c.live && c.theater, &CLASH_POINT)
    });
    assert!(!absent.is_empty(), "a clash needing three absences went unseen");
}

#[test]
fn a_covering_array_covers_every_choice_of_pieces() {
    let rows = covering_rows(8, 3);
    for mask in (0u32..1 << 8).filter(|m| m.count_ones() == 3) {
        let mut seen = std::collections::BTreeSet::new();
        for row in &rows {
            seen.insert(row & mask);
        }
        assert_eq!(seen.len(), 8, "mask {mask:#b} lacks some values");
    }
    assert!(rows.len() < 40, "{} rows for 8 pieces", rows.len());
}

/// `case` with the second group's bits: the Theater, Live, the takeover and
/// the light host.
fn with_second_group(case: &Case, bits: u32) -> Case {
    Case {
        theater: bits & 1 != 0,
        live: bits & 2 != 0,
        takeover: bits & 4 != 0,
        light: bits & 8 != 0,
        ..case.clone()
    }
}

/// The distinct first lines of the refusals, so one clash reads once.
fn dedup(failures: Vec<String>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for f in failures {
        let head = f.lines().next().unwrap_or_default().to_owned();
        if !seen.contains(&head) {
            seen.push(head);
        }
    }
    seen
}

#[test]
fn the_lobby_copy_boost_is_on_for_light_hosts_unless_switched_off() {
    for (light, spec, on) in [
        (false, "", false),
        (true, "", true),
        (true, "-map-copy.lobby", false),
        (true, "map-copy.lobby=off", false),
        (false, "map-copy.lobby", true),
    ] {
        let switches = super::profile_switches(hooks::Switches::parse(spec).unwrap(), light);
        assert_eq!(
            switches.feature(crate::map_copy::LOBBY, false),
            on,
            "{light} {spec}"
        );
    }
}

#[test]
fn native_subsystems_install_on_every_profile() {
    use guest_layout::points::{COLLISION_LOCATION, OBJECT_FUNCTION_VALUE, SIM_ANIMATION_STREAM};
    let runtime = runtime::Runtime::new(runtime::Guest::new(), runtime::Dispatch::default());
    let points = [
        &SIM_ANIMATION_STREAM,
        &COLLISION_LOCATION,
        &OBJECT_FUNCTION_VALUE,
    ];
    // Animation, collision and the object update always run in Rust: no
    // profile or switch removes them.
    for light in [false, true] {
        let switches = super::profile_switches(hooks::Switches::parse("").unwrap(), light);
        let mut registry = hooks::Registry::new(switches);
        registry
            .add(&sim_bridge::sim_native::SimNative::new(&runtime))
            .unwrap();
        let plan = registry.build(&hooks::Base).unwrap();
        assert_eq!(
            points.map(|p| plan
                .chains
                .get(&p.base)
                .is_some_and(|c| c.implement.is_some())),
            [true; 3],
            "{light}"
        );
    }
}

#[test]
fn level_water_follows_the_map_lifecycle_in_every_profile() {
    use guest_layout::points::{
        GAME_DISPOSE_MAP, GAME_STATE_RESTORE, GAME_STATE_REVERT, STRUCTURE_BSP_ACTIVATE,
        STRUCTURE_BSP_DEACTIVATE,
    };

    for (profile, case) in super::profiles::profile_cases() {
        let plan = plan(&case).unwrap();
        for point in [
            &STRUCTURE_BSP_ACTIVATE,
            &STRUCTURE_BSP_DEACTIVATE,
            &GAME_DISPOSE_MAP,
            &GAME_STATE_REVERT,
            &GAME_STATE_RESTORE,
        ] {
            let observed = plan.chains.get(&point.base).is_some_and(|chain| {
                chain.observe_after.iter().any(|hook| hook.feature == "level-water")
            });
            assert!(observed, "{profile}: missing water observer at {}", point.name);
        }
    }
}

#[test]
fn viewer_skips_follow_the_light_profile_and_independent_switches() {
    use guest_layout::points::PREDICT_RESOURCES;
    // The seats' prediction walk owns the point (sim-bridge/src/sim_seats.rs):
    // no viewer skip hooks it.
    for (light, spec, predicted) in [
        (false, "", false),
        (false, "impl.sim=on", false),
        (true, "", false),
        (true, "-impl.sim", false),
    ] {
        let mut registry = hooks::Registry::new(hooks::Switches::parse(spec).unwrap());
        super::register_viewer_skips(&mut registry, light).unwrap();
        let plan = registry.build(&hooks::Base).unwrap();
        assert_eq!(plan.chains.contains_key(&PREDICT_RESOURCES.base), predicted, "{light} {spec}");
    }
}

/// A player session's recording: by default (`auto`) into the film
/// library `dir/name`, or with `--film` to the film `dir/name`.
fn recording(dir: &Path, name: &str, auto: bool) -> Arc<crate::theater::Session> {
    let opts = crate::RunOpts {
        disc: PathBuf::new(),
        data_root: dir.to_owned(),
        max_slices: 1,
        xapi: true,
        transfers_per_slice: 5000,
        stopgaps: true,
        trace: None,
        d3d: true,
        bink: true,
        dsound: true,
        movies: crate::movies_glue::Movies::Off,
    };
    let facts = crate::theater::Facts {
        stamp: "fixture".into(),
        title_id: 2,
        epoch: 0,
        light: false,
        bots: false,
        address: "127.0.0.1:3074".into(),
        live_service: true,
        telemetry_hooks: live_proto::film::TelemetryHooks::UNIFIED,
        render_hooks: super::compiled_render_hooks(),
        player_features: auto,
    };
    crate::theater::Session::open(Some(dir.join(name)), None, facts, b"xbe", &opts)
        .unwrap()
        .unwrap()
}

fn on_features(registry: hooks::Registry) -> std::collections::BTreeSet<&'static str> {
    registry
        .build(&hooks::Base)
        .unwrap()
        .features
        .iter()
        .filter(|f| f.off.is_none())
        .map(|f| f.id)
        .collect()
}

/// A recording session with the in-game Theater plans exactly one feature
/// with the film observer's id; the Theater's screens once took it too and
/// every autorecorded game failed its plan.
#[test]
fn a_recording_with_the_theater_plans_one_film_observer() {
    let dir = std::env::temp_dir().join(format!("h2-registration-observer-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let case = Case::full("");
    assert!(case.theater);
    let profile = super::compiled_render_hooks();
    let auto = recording(&dir, "auto.h2film", true);
    let plan = registry_with_film(&case, profile, Some(auto))
        .build(&hooks::Base)
        .map_err(|conflicts| {
            conflicts
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        })
        .unwrap();
    let observers: Vec<_> = plan
        .features
        .iter()
        .filter(|f| f.id == crate::theater::OBSERVER_FEATURE)
        .collect();
    assert_eq!(observers.len(), 1);
    assert!(observers[0].off.is_none(), "{:?}", observers[0].off);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A default recording turns nothing off: Live session links, the Custom
/// Game Browser advertisements, co-op over Live and the rest of a signed-in
/// session's features are planned as with no film. A film the player asked
/// for keeps its old rule and plans neither the links nor the
/// advertisements, on recording and playback alike.
#[test]
fn a_default_recording_plans_every_feature_a_session_without_a_film_plans() {
    let dir = std::env::temp_dir().join(format!("h2-registration-film-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let case = Case { coop_live: true, ..Case::full("") };
    let profile = super::compiled_render_hooks();
    let without = on_features(registry_for_profile(&case, profile));
    assert!(without.contains("live-join-link") && without.contains("live-browser-ads"));

    let auto = recording(&dir, "auto.h2film", true);
    assert!(auto.player_features());
    let with_auto = on_features(registry_with_film(&case, profile, Some(auto)));
    let missing: Vec<_> = without.difference(&with_auto).collect();
    assert!(missing.is_empty(), "a default recording turned off {missing:?}");

    let explicit = recording(&dir, "explicit.h2film", false);
    assert!(!explicit.player_features());
    let with_explicit = on_features(registry_with_film(&case, profile, Some(explicit)));
    assert!(!with_explicit.contains("live-join-link"));
    assert!(!with_explicit.contains("live-browser-ads"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What a film's hook check compares (`theater::compatibility`'s hook
/// digest), by name rather than placed address: the features on, their
/// hooks by point and kind, their guest allocations and entries. Features
/// that only draw are left out, as the check leaves them out.
fn simulation_hooks(registry: hooks::Registry) -> std::collections::BTreeSet<String> {
    let plan = registry.build(&hooks::Base).unwrap();
    let counted = |id: &str| {
        plan.features
            .iter()
            .any(|f| f.id == id && f.off.is_none() && !f.presentation_only)
    };
    let mut rows = std::collections::BTreeSet::new();
    for feature in plan.features.iter().filter(|f| counted(f.id)) {
        rows.insert(format!("feature {}", feature.id));
    }
    for chain in plan.chains.values() {
        for hook in chain.hooks().filter(|h| counted(h.feature)) {
            rows.insert(format!(
                "hook {} {} {}",
                chain.point.name,
                hook.feature,
                hook.kind().as_str()
            ));
        }
    }
    for alloc in plan.allocs.iter().filter(|a| !a.presentation_only && counted(a.feature)) {
        rows.insert(format!("allocation {} {}", alloc.feature, alloc.len));
    }
    for entry in plan.entries.iter().filter(|e| counted(e.feature)) {
        rows.insert(format!("entry {}", entry.feature));
    }
    rows
}

/// A default recording's replay installs the recording's hooks, so Theater
/// can play it: boot's film decisions (`non_player` for the Custom Game
/// Browser's filters, `local_forge` for Forge) follow the film's header,
/// never whether this boot records or plays back. The replay side is
/// Theater's playback child (`replaying`) holding a film whose header keeps
/// the player features, as a default recording's replay does
/// (`theater::autorecord`'s tests open one). A film the player named plans
/// neither Forge nor the filters, on either side.
#[test]
fn a_default_recordings_replay_installs_the_recordings_hooks() {
    let dir = std::env::temp_dir().join(format!("h2-registration-replay-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let case = Case { coop_live: true, ..Case::full("") };
    let replay = Case { replaying: true, ..case.clone() };
    let profile = super::compiled_render_hooks();
    for (name, auto) in [("auto.h2film", true), ("explicit.h2film", false)] {
        let film = recording(&dir, name, auto);
        assert_eq!(film.player_features(), auto);
        let recorded = registry_with_film(&case, profile, Some(Arc::clone(&film)));
        let forge = on_features(recorded).contains("forge");
        assert_eq!(forge, auto, "{name}: Forge planned while recording");
        let recorded = simulation_hooks(registry_with_film(&case, profile, Some(Arc::clone(&film))));
        let replayed = simulation_hooks(registry_with_film(&replay, profile, Some(film)));
        let only_recorded: Vec<_> = recorded.difference(&replayed).collect();
        let only_replayed: Vec<_> = replayed.difference(&recorded).collect();
        assert!(
            only_recorded.is_empty() && only_replayed.is_empty(),
            "{name}: recorded but not replayed {only_recorded:?}; replayed but not recorded {only_replayed:?}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The film's hook digest (`theater::hook_digest`) of `registry`'s plan,
/// every address placed as install places it on a full image.
fn hook_digest(registry: hooks::Registry) -> String {
    let plan = registry.build(&hooks::Base).unwrap();
    let placed = plan
        .chains
        .values()
        .flat_map(|c| [Some(c.addr), c.shadow])
        .flatten()
        .chain(plan.entries.iter().map(|e| e.addr))
        .collect();
    let installed = hooks::Installed { placed, ..Default::default() };
    crate::theater::hook_digest(&plan, &installed)
}

/// `h2 play` records in a window that takes lab requests; `h2 theater
/// play` replays it in Theater's window or with none (`--render-every 0`).
/// Each replay's digest is the recording's, or the replay refuses the
/// film ("Installed simulation hooks differ from the film"): the lab
/// takeover's dialog was planned only in a window that takes requests, so
/// every replay of a windowed recording refused it.
#[test]
fn a_recording_and_its_replays_have_one_hook_digest() {
    let dir = std::env::temp_dir().join(format!("h2-registration-digest-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let profile = super::compiled_render_hooks();
    let play = Case { coop_live: true, ..Case::full("") };
    assert!(play.takeover && play.xapi);
    let window = Case { replaying: true, ..play.clone() };
    let no_window = Case { takeover: false, ..window.clone() };
    for (name, auto) in [("auto.h2film", true), ("explicit.h2film", false)] {
        let film = recording(&dir, name, auto);
        let digest = |case: &Case| hook_digest(registry_with_film(case, profile, Some(Arc::clone(&film))));
        let recorded = digest(&play);
        assert_eq!(digest(&window), recorded, "{name}: Theater's window");
        assert_eq!(digest(&no_window), recorded, "{name}: no window");
        assert!(on_features(registry_with_film(&window, profile, Some(Arc::clone(&film)))).contains("lab-takeover"));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Pads plan the lab takeover's dialog; only a player's window that is not
/// a replay takes a lab's request.
#[test]
fn the_lab_takeover_plans_with_pads_and_accepts_in_the_players_window() {
    use super::{Takeover, TakeoverInputs, lab_takeover};
    let play = TakeoverInputs {
        window: true,
        d3d: true,
        xapi: true,
        lockstep: false,
        host_light: false,
        sim: false,
        replaying: false,
    };
    assert_eq!(lab_takeover(play), Takeover { plan: true, accept: true });
    for replay in [
        TakeoverInputs { replaying: true, ..play },
        TakeoverInputs { replaying: true, window: false, ..play },
        TakeoverInputs { window: false, ..play },
    ] {
        assert_eq!(lab_takeover(replay), Takeover { plan: true, accept: false }, "{replay:?}");
    }
    for off in [
        TakeoverInputs { xapi: false, ..play },
        TakeoverInputs { d3d: false, ..play },
        TakeoverInputs { lockstep: true, ..play },
        TakeoverInputs { host_light: true, ..play },
        TakeoverInputs { sim: true, ..play },
    ] {
        assert_eq!(lab_takeover(off), Takeover { plan: false, accept: false }, "{off:?}");
    }
}

#[test]
fn the_films_header_not_the_boot_decides_forge_and_the_non_player_features() {
    let dir = std::env::temp_dir().join(format!("h2-registration-decide-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let on = hooks::Switches::parse("").unwrap();
    let auto = recording(&dir, "auto.h2film", true);
    let named = recording(&dir, "named.h2film", false);
    for replaying in [false, true] {
        assert!(!super::non_player(Some(&*auto), replaying, false, false));
        assert!(super::non_player(Some(&*named), replaying, false, false));
        assert!(super::local_forge(&on, Some(&*auto), replaying, false, false));
        assert!(!super::local_forge(&on, Some(&*named), replaying, false, false));
    }
    // With no film, Theater's child and hosts are the non-player boots.
    assert!(!super::non_player(None, false, false, false));
    assert!(super::non_player(None, true, false, false));
    assert!(super::non_player(Some(&*auto), false, true, false));
    assert!(super::non_player(Some(&*auto), false, false, true));
    assert!(super::local_forge(&on, None, false, false, false));
    assert!(!super::local_forge(&on, None, true, false, false));
    assert!(!super::local_forge(&on, Some(&*auto), false, true, false));
    assert!(!super::local_forge(&on, Some(&*auto), false, false, true));
    let off = hooks::Switches::parse("-forge").unwrap();
    assert!(!super::local_forge(&off, Some(&*auto), false, false, false));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The features with a hook at `point` in `registry`'s plan, switched on.
fn hooked_at(registry: hooks::Registry, point: &str) -> Vec<&'static str> {
    let plan = registry.build(&hooks::Base).unwrap();
    let mut ids: Vec<_> = plan.chains
        .values()
        .filter(|chain| chain.point.name == point)
        .flat_map(|chain| chain.hooks().map(|hook| hook.feature))
        .filter(|id| plan.features.iter().any(|f| f.id == *id && f.off.is_none()))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// The features whose render rows the frame step runs at its entry and
/// its exit (`At::FrameStart`, `At::FrameEnd`): the render-private stores
/// that enter and leave there. Both ends, or the feature is left out.
fn framed_by(registry: hooks::Registry) -> Vec<&'static str> {
    use hooks::render_rows::At;
    let plan = registry.build(&hooks::Base).unwrap();
    let on = |id: &str| plan.features.iter().any(|f| f.id == id && f.off.is_none());
    let at = |at: At, id: &str| plan.render_rows.iter().any(|r| r.at == at && r.feature == id);
    let mut ids: Vec<_> = plan
        .render_rows
        .iter()
        .map(|r| r.feature)
        .filter(|id| on(id) && at(At::FrameStart, id) && at(At::FrameEnd, id))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// A default play (autorecorded, signed in to Live, in a window) fits the
/// guest camera to the window and renders on the private random stream:
/// neither the film nor the Live HLE turns either off. Lockstep keeps the
/// retail camera and takes the private stream (docs/engine/native-render/post/high-resolution.md,
/// "Widescreen projection" and "Determinism").
#[cfg(feature = "gpu")]
#[test]
fn a_default_play_fits_the_guest_camera_and_renders_on_its_own_stream() {
    let dir = std::env::temp_dir().join(format!("h2-registration-lens-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let profile = super::compiled_render_hooks();
    let play = Case { coop_live: true, ..Case::full("") };
    assert!(play.live && play.drawing);
    let auto = recording(&dir, "auto.h2film", true);
    let registry = || registry_with_film(&play, profile, Some(Arc::clone(&auto)));
    assert_eq!(hooked_at(registry(), "VIEW_PROJECTION_TERMS"), ["render-aspect"]);
    assert!(framed_by(registry()).contains(&crate::render_rng::ID));

    let lockstep = Case { lockstep: true, ..play.clone() };
    assert!(hooked_at(registry_for_profile(&lockstep, profile), "VIEW_PROJECTION_TERMS").is_empty());
    assert!(framed_by(registry_for_profile(&lockstep, profile)).contains(&crate::render_rng::ID));
    // The render's arena scratch is its own copy in every rendering
    // session too (docs/engine/sim-bridge/sim-render-split.md, slice 8).
    for case in [&play, &lockstep] {
        assert!(framed_by(registry_for_profile(case, profile)).contains(&crate::render_scratch::ID));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The scene executor (docs/runtime/second-executor.md, "The scene
/// thread") runs the frame step's views in a default play: their chain is
/// the frame step's alone, so its name is on the allow list. And the hooks
/// that still keep `RENDER_FRAME`'s chain off it, each with why: a ratchet,
/// the list only shrinks as each one leaves the chain
/// (docs/engine/sim-bridge/sim-render-split.md, "The scene thread").
#[cfg(feature = "desktop-runtime")]
#[test]
fn the_scene_thread_runs_the_views_and_render_frames_chain_holds_only_the_frame_step() {
    let profile = super::compiled_render_hooks();
    let play = Case { coop_live: true, ..Case::full("") };
    let plan = registry_for_profile(&play, profile).build(&hooks::Base).unwrap();
    let on = |id: &str| plan.features.iter().any(|f| f.id == id && f.off.is_none());
    let chain = |name: &str| plan.chains.values().find(|c| c.point.name == name).unwrap();
    let views = chain("RENDER_GAME_VIEWS").override_name();
    assert!(render_bridge::scene_executor::allows(&views), "{views}");
    let frame = chain("RENDER_FRAME");
    assert!(
        !frame.needs_shadow(),
        "nothing after the body: {:?}",
        frame.after.iter().chain(&frame.observe_after).map(|h| h.feature).collect::<Vec<_>>()
    );
    let refused: Vec<_> = frame
        .render_thread()
        .err()
        .unwrap_or_default()
        .into_iter()
        .filter(|(h, _)| on(h.feature))
        .map(|(h, _)| format!("{}: {}", h.feature, h.label))
        .collect();
    assert_eq!(refused, ["render-frame: render: the frame step"]);
    // The moved features, each where it was relative to the frame step:
    // the rumble item runs just before it, the sound service just after.
    let at = |point: &str, kind: hooks::Kind, feature: &str, label: &str| {
        plan.chains
            .values()
            .filter(|c| c.point.name == point)
            .any(|c| c.hooks().any(|h| h.kind() == kind && h.feature == feature && h.label == label))
    };
    use hooks::Kind::{ObserveAfter, ObserveBefore};
    assert!(at("LOOP_RUMBLE", ObserveAfter, "bots", "phantom pads"));
    assert!(at("SOUND_UPDATE", ObserveBefore, "return-to-menu", "hand back to the main menu's frames"));
    assert!(at("SOUND_UPDATE", ObserveAfter, "map-slots", "drop outdated map slots"));
    // The seal is the last row at the frame step's exit, after the stores' leave rows.
    let exit: Vec<_> = plan.render_rows.iter().filter(|r| r.at == hooks::render_rows::At::FrameEnd).collect();
    assert_eq!(exit.last().map(|r| (r.feature, r.label)), Some(("frame-scene", "frame_scene_seal")));
}

/// Every rendering session holds the flare state in the render's store,
/// lockstep and replays included, so its bytes in the arena are the
/// simulation's alone (docs/engine/sim-bridge/sim-render-split.md, slice 6).
#[test]
fn every_rendering_session_keeps_the_flare_state_out_of_the_arena() {
    let profile = super::compiled_render_hooks();
    let play = Case { coop_live: true, ..Case::full("") };
    let lockstep = Case { lockstep: true, ..play.clone() };
    let replay = Case { replaying: true, ..play.clone() };
    for case in [&play, &lockstep, &replay] {
        assert!(framed_by(registry_for_profile(case, profile)).contains(&crate::flare_store::ID));
    }
}

/// Every rendering session times the main loop's items for the frame
/// ledger (docs/extensions/agent/agent-api-sim.md, "Frame rows").
#[test]
fn every_rendering_session_times_the_main_loops_items() {
    let profile = super::compiled_render_hooks();
    let play = Case { coop_live: true, ..Case::full("") };
    let lockstep = Case { lockstep: true, ..play.clone() };
    for case in [&play, &lockstep] {
        assert!(hooked_at(registry_for_profile(case, profile), "SOUND_UPDATE").contains(&crate::frame_items::ID));
    }
}

/// A recording and its replay register the render stream alike, so the
/// film's simulation hooks match whatever window either had.
#[test]
fn a_replay_renders_on_the_stream_its_recording_did() {
    let profile = super::compiled_render_hooks();
    let play = Case { coop_live: true, ..Case::full("") };
    let replay = Case { replaying: true, ..play.clone() };
    for case in [&play, &replay] {
        assert!(framed_by(registry_for_profile(case, profile)).contains(&crate::render_rng::ID));
    }
}

/// The lift's replaced list (docs/recompiler/emit/lift-pruning.md): the ported
/// Controls row text replaces its entry in every profile.
#[test]
fn the_controls_row_text_is_replaced_in_every_profile() {
    let entry = guest_layout::points::CONTROLS_ROW_TEXT.base;
    let replaced = super::replaced_entries(&[entry, guest_layout::points::TEXT_SET.base].into_iter().collect());
    assert_eq!(replaced.keys().copied().collect::<Vec<_>>(), [entry]);
    // The build's list names the feature and keeps what the port calls.
    let lift = super::lift_replaced();
    let root = &lift.entries[&entry];
    assert_eq!((root.point.as_str(), root.feature.as_str()), ("CONTROLS_ROW_TEXT", crate::controls_text::ID));
    assert!(lift.calls.contains(&guest_layout::points::TEXT_SET.base), "{:x?}", lift.calls);
}

#[test]
fn every_guest_call_list_is_declared_in_a_boot_plan() {
    // The lift uses the union of the default window, playback and host
    // plans. Also exercise features selected only by explicit switches.
    let mut plans = super::profiles::profile_plans();
    plans.push(plan(&Case::full(ALL_ON)).unwrap());
    plans.push(
        plan(&Case {
            coop_probe: true,
            live: false,
            ..Case::full("")
        })
        .unwrap(),
    );

    // Installed campaigns are content-dependent and absent from the default profiles.
    let mut campaigns = hooks::Registry::new(hooks::Switches::defaults());
    campaigns
        .add(&crate::campaign_menu::Campaigns {
            state: Arc::new(crate::campaigns::State {
                built: Vec::new(),
                selection: Default::default(),
                progress: crate::campaigns::Progress::memory(),
                cards: Default::default(),
            }),
            picker: Arc::new(|| 0),
        })
        .unwrap();
    plans.push(campaigns.build(&hooks::Base).unwrap());

    // Map select is installed only after boot prepares a map catalogue.
    let mut maps = hooks::Registry::new(hooks::Switches::defaults());
    maps.add(&crate::map_select::MapSelect {
        sel: Arc::default(),
        navigation: Arc::default(),
        slots: Arc::default(),
        live: None,
    })
    .unwrap();
    plans.push(maps.build(&hooks::Base).unwrap());

    // The Skulls page is added by the layout glue once the menus load.
    let mut skulls = hooks::Registry::new(hooks::Switches::defaults());
    let store = Arc::new(settings::Store::defaults(crate::setting_defs::ALL));
    skulls
        .add(&crate::skulls_screen::DifficultyPage {
            screen: Arc::new(crate::skulls_menu::SkullsScreen::new(Arc::clone(&store))),
            flow: Arc::default(),
            store,
        })
        .unwrap();
    plans.push(skulls.build(&hooks::Base).unwrap());

    let declared: std::collections::BTreeSet<u32> = plans
        .iter()
        .flat_map(|plan| plan.calls_guest.keys().copied())
        .collect();
    let level_boot = [("game::level_boot", crate::level_boot::GUEST_CALLS)];
    let lists = [
        &level_boot[..],
        engine::hs_runtime::BUILTIN_GUEST_CALLS,
        agent::sim::calls::GUEST_CALL_LISTS,
        game::GUEST_CALL_LISTS,
        h1_runtime::GUEST_CALL_LISTS,
        render_bridge::GUEST_CALL_LISTS,
        #[cfg(feature = "gpu")]
        render_bridge::GPU_GUEST_CALL_LISTS,
    ];
    for &(module, addresses) in lists
        .into_iter()
        .chain(sim_bridge::GUEST_CALL_GROUPS.iter().copied())
        .flatten()
    {
        for &address in addresses {
            assert!(
                declared.contains(&address),
                "{module} calls guest {address:#010x} without a plan declaration"
            );
        }
    }
}

/// A pruned module whose cut root's feature is switched off refuses the
/// boot, naming the point, the feature and `H2_LIFT_PRUNE=0`
/// (docs/recompiler/emit/lift-pruning.md, "Boot safety").
#[test]
fn a_pruned_root_whose_feature_is_off_refuses_the_boot_by_name() {
    let entry = guest_layout::points::CONTROLS_ROW_TEXT.base;
    let roots = [emit::pruned::Root {
        entry,
        point: "CONTROLS_ROW_TEXT".into(),
        feature: crate::controls_text::ID.into(),
    }];
    super::check_pruned(&roots, &plan(&Case::full("")).unwrap()).unwrap();
    let off = format!("-{}", crate::controls_text::ID);
    let err = super::check_pruned(&roots, &plan(&Case::full(&off)).unwrap()).unwrap_err().to_string();
    for want in ["CONTROLS_ROW_TEXT", crate::controls_text::ID, "H2_LIFT_PRUNE=0"] {
        assert!(err.contains(want), "{want}: {err}");
    }
    // Nothing cut, nothing to check.
    super::check_pruned(&[], &plan(&Case::full(&off)).unwrap()).unwrap();
}

/// The retail image's lift pruning through the real plan
/// (docs/recompiler/emit/lift-pruning.md, "Measuring the win"): how many entries
/// the profiles replace and what the keep walk leaves out. Prints the
/// numbers; needs the disc's `default.xbe` in `$H2_XBE`.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_retail_image_leaves_out_most_of_what_rust_replaces() {
    let data = std::fs::read(std::env::var_os("H2_XBE").expect("set H2_XBE")).unwrap();
    let x = xbe::Xbe::parse(&data).unwrap();
    let a = analyze::analyze(&x).unwrap();
    let mut replaced = super::lift_replaced();
    replaced.entries.retain(|addr, _| a.functions.contains_key(addr));
    replaced.declared.retain(|addr, _| a.functions.contains_key(addr));
    let cut = replaced.keep_audited(&x, &a);
    let keep = cut.keep;
    let bytes: u32 = keep.dropped.values().map(|d| d.bytes).sum();
    eprintln!(
        "lift pruning: {} replaced, {} functions of {} ({bytes} guest code bytes) left out",
        replaced.entries.len(),
        keep.dropped.len(),
        a.functions.len(),
    );
    // The standalone report has no Rust call or continuation sites.
    // Count the first reason for each body in the actual image's keep walk.
    let mut why = std::collections::BTreeMap::new();
    for reason in keep.why.values() {
        use analyze::prune::Why;
        let kind = match reason {
            Why::Found(_) => "discovered root",
            Why::Stored { .. } => "stored pointer",
            Why::Extra { .. } => "explicit root",
            Why::From { .. } => "control transfer",
            Why::Held { .. } => "address in code",
        };
        *why.entry(kind).or_insert(0usize) += 1;
    }
    assert_eq!(why.values().sum::<usize>(), keep.kept.len());
    eprintln!("retained bodies: {why:?}");
    eprint!("{}", analyze::prune::report_libraries(&cut.audit));
    assert!(replaced.entries.len() >= MIN_REPLACED, "{} replaced", replaced.entries.len());
    assert!(bytes >= MIN_DROPPED_BYTES, "{bytes} bytes left out");
}

/// Install the same byte-checked callbacks and hook chains as boot. Only
/// the unrelated image handlers are stand-ins. They must never execute.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn boot_hooks_wrap_the_native_callbacks_in_every_profile() {
    let bytes = std::fs::read(lifted::image::xbe_path().expect("set H2_XBE")).unwrap();
    let xbe = xbe::Xbe::parse(&bytes).unwrap();
    let roots: Vec<_> = super::lift_replaced().entries.into_values().collect();
    // MapSelect installs only after a map catalogue has been prepared.
    // Exercise its destructor observer without publishing a process-wide
    // catalogue or altering any of the three default plans.
    struct FreeObserver;
    impl hooks::Feature for FreeObserver {
        fn manifest(&self) -> hooks::Manifest {
            hooks::Manifest::new("test-map-free", "Map list lifetime")
        }

        fn build(&self, b: &mut hooks::Builder) -> Result<(), hooks::BuildError> {
            b.raw().observe_before(&guest_layout::points::MAP_SCREEN_FREE, "observe free", |_| {});
            Ok(())
        }
    }
    let mut maps = hooks::Registry::new(hooks::Switches::parse("").unwrap());
    maps.add(&FreeObserver).unwrap();
    let mut wrapped = std::collections::BTreeSet::new();
    let plans = super::profiles::profile_cases().into_iter().map(|(name, case)| (name, plan(&case).unwrap()));
    for (profile, plan) in plans.chain([("map list", maps.build(&hooks::Base).unwrap())]) {
        let mut d = runtime::Dispatch::default();
        crate::install_table_callbacks(&mut d, &xbe, &roots).unwrap();
        let callbacks: Vec<_> = plan.chains.keys().copied().filter(|&pc| d.override_name(pc).is_some()).collect();
        crate::expose_hooked_callbacks(&mut d, &roots, &plan).unwrap();
        for chain in plan.chains.values() {
            if callbacks.contains(&chain.addr) {
                assert!(!d.has_generated(chain.addr));
                assert_eq!(d.override_name(chain.addr), None, "{profile} at {:#x}", chain.addr);
                continue;
            }
            d.register_generated_rust(chain.addr, |_, _, _| unreachable!()).unwrap();
            for hook in chain.hooks() {
                for &site in hook.continuation_sites().1 {
                    if !d.has_resume(site) {
                        d.register_resume(site, chain.addr, site).unwrap();
                    }
                }
            }
        }
        let runtime = runtime::Runtime::new(runtime::Guest::new(), d);
        let installed = plan.install(&runtime).unwrap_or_else(|e| panic!("{profile}: {e}"));
        for pc in callbacks {
            assert!(runtime.resolve_original(pc).is_some(), "{profile} lost the body at {pc:#x}");
            assert!(installed.placed.contains(&pc), "{profile} lost the hook at {pc:#x}");
            wrapped.insert(pc);
        }
    }
    for point in [&guest_layout::points::AI_ORDER_CONTAINS, &guest_layout::points::MAP_SCREEN_FREE] {
        assert!(wrapped.contains(&point.base), "no profile exercised {}", point.name);
    }
}

/// Compare the exact input to both emitters with each table family removed
/// from the boot plan in turn, including its outgoing jumps.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn only_the_table_callbacks_leave_the_shared_image() {
    use crate::{constant_getters as getters, exception_callbacks as eh, static_initializers as statics};
    use crate::static_lifetime as crt;
    use crate::deleting;
    use crate::table_outputs as outputs;
    use eh::cleanups;
    use std::collections::BTreeSet;

    // Include the extra instruction entries the desktop and headless
    // emitters expose after discovery, even when the analysis cache hits.
    crate::register_image_entries();
    let bytes = std::fs::read(lifted::image::xbe_path().expect("set H2_XBE")).unwrap();
    let xbe = xbe::Xbe::parse(&bytes).unwrap();
    let (analysis, _) = recomp::analyze_cached(&xbe, None).unwrap();
    let mut plan = super::lift_replaced();
    plan.entries.retain(|entry, _| analysis.functions.contains_key(entry));
    plan.declared.retain(|entry, _| analysis.functions.contains_key(entry));
    let mut dispatch = runtime::Dispatch::default();
    crate::install_table_callbacks(&mut dispatch, &xbe, &[]).unwrap();
    let roots: Vec<_> = plan.entries.values().cloned().collect();
    let mut families: Vec<(&str, &str, Vec<u32>, Vec<u32>, u32)> = vec![
        (statics::FEATURE, statics::NAME, statics::entries().collect(), vec![], 78 * 11 + 197 * 17),
        (getters::FEATURE, getters::NAME, getters::ENTRIES.to_vec(), vec![], 213 * 6),
        (eh::FEATURE, eh::NAME, eh::entries().collect(), eh::targets().collect(), 5739),
        (cleanups::FEATURE, cleanups::NAME, cleanups::entries().collect(), cleanups::targets().collect(), 1461),
        (crt::FEATURE, crt::NAME, crt::entries().collect(), crt::targets().collect(), 3254),
        (outputs::FEATURE, outputs::NAME, outputs::ENTRIES.to_vec(), vec![], 2697),
        (deleting::FEATURE, deleting::NAME, deleting::entries().collect(), deleting::targets().collect(), 4833),
    ];
    // Check the independently measured number of entries and code bytes
    // for each family before replaying the graph one family at a time.
    let expected = [
        (crate::adjustor_thunks::FEATURE, 13, 104),
        (crate::cinfo_create::FEATURE, 29, 2219),
        (crate::cinfo_thunks::FEATURE, 41, 615),
        (crate::direct_tails::FEATURE, 31, 155),
        (crate::field_setters::FEATURE, 33, 552),
        (crate::scalar_returns::FEATURE, 39, 186),
        (crate::simple_methods::FEATURE, 30, 177),
        (crate::ui_constructors::FEATURE, 33, 1783),
        (crate::player_widget::FEATURE, 8, 137),
        (crate::cinfo_methods::FEATURE, 21, 1592),
        (crate::ui_lists::FEATURE, 18, 2675),
        (crate::behavior_queries::FEATURE, 33, 1291),
        (crate::havok_queries::FEATURE, 10, 1588),
        (crate::player_queries::FEATURE, 15, 2265),
        (crate::result_records::FEATURE, 25, 2084),
        (crate::session_members::FEATURE, 26, 1685),
        (crate::ui_controller::FEATURE, 28, 1312),
        (crate::unit_queries::FEATURE, 36, 3059),
        (crate::save_queries::FEATURE, 19, 1242),
        (crate::clump_queries::FEATURE, 16, 1469),
        (crate::object_queries::FEATURE, 10, 1277),
        (crate::screen_queries::FEATURE, 35, 3289),
        (crate::session_interface::FEATURE, 20, 1358),
        (crate::game_engine_queries::FEATURE, 32, 4197),
        (crate::sound_scalars::FEATURE, 14, 931),
        (crate::biped_queries::FEATURE, 25, 2221),
        (crate::animation_definitions::FEATURE, 16, 1578),
        (crate::effect_queries::FEATURE, 63, 2526),
        (crate::animation_readers::FEATURE, 4, 195),
        (crate::behavior_methods::FEATURE, 53, 4365),
        (crate::object_methods::FEATURE, 21, 2698),
        (crate::interface_methods::FEATURE, 48, 5391),
        (crate::sound_methods::FEATURE, 17, 2116),
        (crate::squad_queries::FEATURE, 18, 2310),
        (crate::actor_methods::FEATURE, 1, 365),
        (crate::havok_component::FEATURE, 30, 2957),
        (crate::gameplay_state::FEATURE, 29, 5366),
        (crate::animation_codecs::FEATURE, 14, 3972),
        (crate::unit_animation_methods::FEATURE, 34, 4547),
        (crate::widget_methods::FEATURE, 34, 4074),
        (crate::object_types::FEATURE, 35, 4639),
        (crate::pose_callbacks::FEATURE, 4, 844),
        (crate::sound_game_loops::FEATURE, 3, 2460),
        (crate::simulation_records::FEATURE, 28, 3075),
        (crate::havok_world_methods::FEATURE, 38, 3924),
        (crate::behavior_actions::FEATURE, 52, 4588),
        (crate::vehicle_weapon_methods::FEATURE, 20, 3496),
        (crate::level_records::FEATURE, 39, 3587),
        (crate::unit_actions::FEATURE, 13, 5624),
        (crate::multiplayer_rules::FEATURE, 61, 5820),
        (crate::behavior_decisions::FEATURE, 29, 4487),
        (crate::vehicle_weapon_math::FEATURE, 13, 5154),
        (crate::player_feedback::FEATURE, 16, 2512),
        (crate::simulation_lifecycle::FEATURE, 21, 3275),
        (crate::unit_motion_queries::FEATURE, 13, 2438),
        (crate::math_callbacks::FEATURE, 29, 7440),
        (crate::unit_float_actions::FEATURE, 8, 1797),
        (crate::havok_box_contacts::FEATURE, 32, 10748),
        (crate::interface_windows::FEATURE, 66, 4894),
        (crate::sound_channel_methods::FEATURE, 10, 1983),
        (crate::simulation_players::FEATURE, 43, 5967),
        (crate::unit_motion_actions::FEATURE, 4, 2684),
        (crate::math_x87::FEATURE, 22, 9879),
        (crate::script_runtime_methods::FEATURE, 33, 3192),
        (crate::effect_math::FEATURE, 13, 7612),
        (crate::string_methods::FEATURE, 17, 2090),
        (crate::actor_definitions::FEATURE, 36, 4498),
        (crate::observer_queries::FEATURE, 21, 2419),
        (crate::simulation_damage::FEATURE, 30, 4888),
        (crate::ai_frame_methods::FEATURE, 40, 6060),
        (crate::interface_network_views::FEATURE, 71, 4531),
        (crate::havok_shape_methods::FEATURE, 32, 4650),
        (crate::multiplayer_scoring::FEATURE, 16, 6237),
        (crate::behavior_math::FEATURE, 34, 4368),
        (crate::sound_spatial_methods::FEATURE, 5, 1713),
        (crate::ai_clump_math::FEATURE, 17, 1601),
        (crate::actor_motion_methods::FEATURE, 12, 2008),
        (crate::ai_position_methods::FEATURE, 12, 1447),
        (crate::ai_script_methods::FEATURE, 13, 1968),
        (crate::simulation_unit_methods::FEATURE, 45, 5176),
        (crate::ai_swarm_methods::FEATURE, 15, 3377),
        (crate::havok_base_methods::FEATURE, 45, 2619),
        (crate::actor_dispatch_methods::FEATURE, 22, 3220),
        (crate::menu_selection_methods::FEATURE, 50, 3011),
        (crate::effect_runtime_methods::FEATURE, 19, 3816),
        (crate::lobby_screen_methods::FEATURE, 78, 7823),
        (crate::simulation_actions::FEATURE, 37, 5212),
        (crate::havok_entity_methods::FEATURE, 19, 3191),
        (crate::action_dispatch_methods::FEATURE, 46, 6636),
        (crate::character_methods::FEATURE, 4, 418),
        (crate::team_picker_methods::FEATURE, 51, 4707),
        (crate::first_person_methods::FEATURE, 20, 4034),
        (crate::list_display_methods::FEATURE, 21, 1973),
        (crate::voice_state_methods::FEATURE, 57, 4451),
        (crate::behavior_transitions::FEATURE, 32, 7072),
        (crate::havok_motion_methods::FEATURE, 59, 9272),
        (crate::damage_math::FEATURE, 28, 4976),
        (crate::keyboard_methods::FEATURE, 37, 5385),
        (crate::biped_motion_methods::FEATURE, 2, 941),
        (crate::projectile_methods::FEATURE, 14, 3652),
        (crate::postgame_methods::FEATURE, 13, 5103),
        (crate::ai_orders_methods::FEATURE, 22, 6992),
        (crate::voice_chat_methods::FEATURE, 78, 7026),
        (crate::havok_agent_methods::FEATURE, 50, 11302),
        (crate::unit_script_methods::FEATURE, 9, 3077),
        (crate::settings_screen_methods::FEATURE, 68, 5009),
        (crate::render_submission_methods::FEATURE, 31, 3982),
        (crate::custom_menu_methods::FEATURE, 3, 267),
        (crate::actor_combat_methods::FEATURE, 18, 6035),
        (crate::simulation_world_methods::FEATURE, 21, 2650),
        (crate::voice_participant_methods::FEATURE, 47, 6524),
        (crate::voice_observer_methods::FEATURE, 8, 3706),
        (crate::render_pipeline_methods::FEATURE, 13, 3735),
        (crate::save_slot_methods::FEATURE, 42, 3953),
        (crate::player_control_methods::FEATURE, 32, 3213),
        (crate::widget_control_methods::FEATURE, 60, 4684),
        (crate::havok_constraint_methods::FEATURE, 35, 5609),
        (crate::player_configuration_methods::FEATURE, 29, 5280),
        (crate::controller_dialog_methods::FEATURE, 42, 4792),
        (crate::unit_inventory_methods::FEATURE, 21, 4234),
        (crate::recorded_animation_methods::FEATURE, 42, 2921),
        (crate::voice_stream_methods::FEATURE, 42, 2570),
        (crate::render_pass_methods::FEATURE, 14, 11220),
        (crate::offline_session_methods::FEATURE, 39, 3673),
        (crate::unit_action_motion::FEATURE, 22, 8625),
        (crate::game_engine_state_methods::FEATURE, 27, 4247),
        (crate::object_state_methods::FEATURE, 29, 3068),
        (crate::simulation_weapon_methods::FEATURE, 34, 6411),
        (crate::player_lifecycle_methods::FEATURE, 16, 3961),
        (crate::game_sound_methods::FEATURE, 33, 4224),
        (crate::havok_shape_agents::FEATURE, 87, 11586),
        (crate::actor_state_methods::FEATURE, 35, 4987),
        (crate::squad_state_methods::FEATURE, 25, 3866),
        (crate::behavior_state_methods::FEATURE, 11, 2833),
        (crate::ai_command_methods::FEATURE, 20, 2264),
        (crate::vehicle_state_methods::FEATURE, 18, 5061),
        (crate::sound_state_methods::FEATURE, 28, 3966),
        (crate::ai_script_state_methods::FEATURE, 24, 3394),
        (crate::profile_menu_methods::FEATURE, 75, 7294),
        (crate::unit_state_methods::FEATURE, 18, 3817),
        (crate::game_engine_rules_methods::FEATURE, 27, 5382),
        (crate::actor_steering_methods::FEATURE, 10, 4845),
        (crate::havok_phantom_methods::FEATURE, 56, 6634),
        (crate::object_lifecycle_methods::FEATURE, 13, 4691),
        (crate::world_state_methods::FEATURE, 20, 6259),
        (crate::player_state_methods::FEATURE, 12, 4546),
        (crate::impact_state_methods::FEATURE, 17, 3707),
        (crate::sound_update_methods::FEATURE, 12, 5540),
        (crate::sweep_state_methods::FEATURE, 22, 5030),
        (crate::text_display_methods::FEATURE, 51, 5377),
        (crate::havok_component_state_methods::FEATURE, 14, 4577),
        (crate::match_state_methods::FEATURE, 47, 8406),
        (crate::particle_state_methods::FEATURE, 40, 7748),
        (crate::ai_spatial_methods::FEATURE, 53, 28387),
        (crate::ai_script_runtime::FEATURE, 7, 1788),
        (crate::multiplayer_math::FEATURE, 14, 5563),
        (crate::simulation_view_methods::FEATURE, 10, 890),
        (crate::voice_dispatch_methods::FEATURE, 13, 581),
        (crate::physics_environment_methods::FEATURE, 10, 737),
        ("host:ui_destructor", 46, 1593),
        ("host:pause_screen_methods", 13, 756),
        ("host:screen_dialog_methods", 42, 2499),
        ("host:list_panes", 7, 239),
        ("host:screen_browser", 34, 2413),
        ("host:main_menu", 29, 1994),
        ("host:message_screens", 38, 2459),
        ("host:message_views", 36, 5301),
        ("host:screen_preferences", 37, 3229),
        ("host:screen_progress", 25, 5285),
        ("host:saved_game_screens", 37, 2685),
        ("host:screen_widgets", 32, 3368),
        ("host:simulation_boundary", 160, 12359),
        ("host:havok_convex_shape", 28, 3861),
        ("host:havok_simulation_island", 20, 3385),
        ("host:havok_world_listeners", 12, 1397),
        ("host:havok_stream_reader", 13, 991),
        ("host:havok_collections", 42, 3128),
        ("host:havok_constraints", 50, 5970),
        ("host:havok_shapes", 35, 6585),
        ("host:havok_world_objects", 28, 4311),
        ("host:havok_sphere_contacts", 55, 6073),
        ("host:havok_shape_queries", 24, 2111),
        ("host:havok_sphere_geometry", 13, 6780),
        ("host:havok_world_setup", 2, 2226),
        ("host:havok_io", 31, 2282),
        ("host:havok_math", 16, 1953),
        ("host:havok_memory", 6, 299),
        ("host:havok_stiff_spring", 7, 498),
        ("host:havok_hinge", 6, 1029),
        ("host:havok_broadphase", 2, 67),
        ("host:havok_prismatic", 7, 1462),
        ("host:havok_limited_hinge", 7, 1737),
        ("host:havok_clock", 4, 456),
        ("host:havok_stdio", 4, 556),
        ("host:havok_console", 2, 304),
        ("host:havok_debug_writer", 3, 155),
    ];
    assert_eq!(expected.len(), crate::CALLBACK_FAMILIES.len());
    for (feature, count, bytes) in expected {
        let family = crate::CALLBACK_FAMILIES.iter().find(|f| f.feature == feature).unwrap();
        assert_eq!(family.entries.len(), count, "{feature}");
        families.push((feature, family.name, family.entries.to_vec(), family.targets.to_vec(), bytes));
    }
    for (_, _, addresses, _, _) in &families {
        assert!(addresses.iter().all(|&addr| dispatch.override_name(addr).is_none()));
    }
    crate::install_table_callbacks(&mut dispatch, &xbe, &roots).unwrap();
    let lifted = |keep: &analyze::prune::Keep| {
        emit::lifted_entries(&analysis, Some(keep)).into_iter().collect::<BTreeSet<_>>()
    };
    // Each replay changes only the replacement plan. Decode instructions and
    // stored pointers once, then rerun the reachability walk for each plan.
    let mut graph = analyze::prune::Graph::build(&xbe, &analysis);
    let mut after = plan.keep_graph(&xbe, &graph).keep;
    // Restore only the section-based treatment of the link query. Its
    // callers and the other XNet roots must be identical in both images.
    {
        let link = super::profiles::XNET_LINK_STATUS;
        let mut baseline = plan.clone();
        let root = baseline.entries.remove(&link).unwrap();
        assert_eq!(root.feature, "host:live");
        assert!(baseline.declared.insert(link, root).is_none());
        let mut old = lifted(&baseline.keep_graph(&xbe, &graph).keep);
        assert!(old.remove(&link));
        assert_eq!(old, lifted(&after));
        assert_eq!(after.dropped[&link].bytes, 72);
    }
    // The ping query returns control to the Firefight Ghost gate. The
    // hook may select its fall-through even outside campaign.
    for entry in [0x000c_9869, 0x000c_986b] {
        assert!(after.kept.contains(&entry), "lost Ghost gate entry {entry:#x}");
    }

    // Treating three vertex attribute headers as pointers would keep
    // exactly the weapon method they happen to point inside. Check the
    // actual stores and replay only those edges on the same retail graph.
    {
        let stores = [
            (0x15ec0, 0x1609d, 6u32),
            (0x4e260, 0x4ea7b, 13),
            (0x224fd0, 0x22560a, 13),
        ];
        let mut numbers = analyze::prune::NOT_CODE_REFS.to_vec();
        for (writer, pc, attribute) in stores {
            let header = 0x0010_1a00 + 16 * attribute;
            let bytes = xbe.bytes_at(pc, 6).unwrap();
            assert_eq!(bytes[..2], [0xc7, 0x00]);
            assert_eq!(bytes[2..], header.to_le_bytes());
            let index = numbers.iter().position(|&pair| pair == (pc, header)).unwrap();
            numbers.swap_remove(index);
            assert_eq!(analysis.claim(header), Some(('I', Some(0x101a10))));
            assert!(!graph.functions[&writer].refs.contains(&header));
        }
        let baseline = analyze::prune::Graph::build_with(&xbe, &analysis, &numbers, true);
        let old = lifted(&plan.keep_graph(&xbe, &baseline).keep);
        let new = lifted(&after);
        assert!(new.is_subset(&old));
        assert_eq!(old.difference(&new).copied().collect::<Vec<_>>(), [0x101a10]);
    }

    // HalGrControlLoad writes a GPU register value equal to an interior
    // address in the last animation evaluator. Replay that one edge.
    {
        let (writer, target, evaluator) = (0x40203c, 0x28c3ff, 0x28c090);
        assert_eq!(xbe.bytes_at(0x402086, 10).unwrap(), &[0xc7, 0x83, 0xf4, 7, 0, 0, 0xff, 0xc3, 0x28, 0]);
        assert_eq!(xbe.bytes_at(0x4020d4, 12).unwrap(), &[0x8b, 0x83, 0xf4, 7, 0, 0, 0x89, 0x86, 0x80, 8, 0x40, 0]);
        assert_eq!(analysis.claim(target), Some(('I', Some(evaluator))));
        assert!(!graph.jump_targets.contains(&target));
        // Force the NV2A writer into both controls so this test isolates
        // the immediate even when desktop has no GPU startup route.
        assert!(!after.kept.contains(&writer));
        let mut control = plan.clone();
        control.calls.insert(writer);
        let native = control.keep_graph(&xbe, &graph).keep;
        assert!(native.kept.contains(&writer));
        assert!(!graph.functions[&writer].targets.contains(&target));
        // The instruction's owner enters the interior map when the
        // immediate is classified as a held reference.
        let prior = graph.interior.insert(target, evaluator);
        assert!(graph.functions.get_mut(&writer).unwrap().refs.insert(target));
        let old = lifted(&control.keep_graph(&xbe, &graph).keep);
        assert!(graph.functions.get_mut(&writer).unwrap().refs.remove(&target));
        if prior.is_none() {
            graph.interior.remove(&target);
        } else {
            assert_eq!(prior, Some(evaluator));
        }
        let new = lifted(&native);
        assert!(new.is_subset(&old));
        assert_eq!(old.difference(&new).copied().collect::<Vec<_>>(), [evaluator]);
        assert_eq!(after.dropped[&evaluator].bytes, 989);
    }

    // Both UI flows pass a pointer just past a POP ESI. Retaining the
    // preceding instruction alone would leave no callable entry at PUSH ESI.
    for (target, pushes) in guest_layout::points::FILE_ERROR_CALLBACKS.into_iter()
        .zip([[0x148cb9, 0x2ba933], [0x148aae, 0x2baa4a]])
    {
        for pc in pushes {
            let code = xbe.bytes_at(pc, 5).unwrap();
            assert_eq!(code[0], 0x68);
            assert_eq!(&code[1..], &target.to_le_bytes());
        }
        assert_eq!(xbe.bytes_at(target - 1, 2).unwrap(), &[0x5e, 0x56]);
        assert!(after.kept.contains(&target), "lost UI callback {target:#x}");
    }
    // A native method can pass a code pointer without calling it directly.
    // In particular, keep the UI loaders and array destructors handed to
    // guest code. All original held entries need a callable owner.
    for family in crate::CALLBACK_FAMILIES.iter() {
        for &entry in &family.entries {
            for target in &graph.functions[&entry].refs {
                if graph.functions.contains_key(target) {
                    assert!(
                        after.kept.contains(target) || plan.entries.contains_key(target),
                        "{}: {entry:#x} lost held entry {target:#x}", family.feature,
                    );
                }
            }
        }
    }
    // Replay the old stored-word policy. The two DSP constants must explain
    // the entire difference, including any private callees they retain.
    {
        let words = std::mem::take(&mut graph.dolby_only);
        let all_words = plan.keep_graph(&xbe, &graph).keep;
        graph.dolby_only = words;
        let mut baseline = plan.clone();
        let roots = [0x21c400, 0x220e00];
        for root in roots {
            assert!(graph.dolby_only.contains(&root));
            assert!(after.dropped.contains_key(&root), "unexpected DSP root {root:#x}");
        }
        baseline.calls.extend(roots);
        let restored = baseline.keep_graph(&xbe, &graph).keep;
        assert_eq!(all_words.kept, restored.kept);
        let old = lifted(&restored);
        let new = lifted(&after);
        assert!(new.is_subset(&old));
        let bytes: u32 = old.difference(&new).map(|a| after.dropped[a].bytes).sum();
        assert_eq!(old.len() - new.len(), 46);
        assert_eq!(bytes, 13_897);
        eprintln!("DSP data: {} -> {} lifted functions, {bytes} guest bytes removed", old.len(), new.len());
    }
    // The owner callbacks also reach the gain helpers through the sound
    // definition's scale bounds. Shared sound and voice code stays.
    {
        let mut baseline = plan.clone();
        let callbacks = super::prune_check::SOUND_OWNER_SLOTS.map(|(_, entry)| entry);
        for addr in callbacks {
            assert_eq!(baseline.entries.remove(&addr).unwrap().feature, "sim-sound-table");
        }
        let old = lifted(&baseline.keep_graph(&xbe, &graph).keep);
        let new = lifted(&after);
        let removed: BTreeSet<_> = old.difference(&new).copied().collect();
        let helpers = [
            0x21db80, 0x124fc0, 0x125010, 0x219910, 0x1251e0, 0x127010, 0x2195f0,
            0x218d70, 0x218de0,
        ];
        assert!(new.is_subset(&old));
        assert_eq!(removed, callbacks.into_iter().chain(helpers).collect());
        eprintln!("Sound owners: {} -> {} lifted functions", old.len(), new.len());
    }
    // Restore the alignment discoveries separately from the audio variants.
    {
        let mut baseline = plan.clone();
        let audit = baseline.gap_audit.as_mut().unwrap();
        let (original, variants, alignment) = super::profiles::gap_groups(audit.entries);
        let voice = &audit.entries[..original.len() + variants.len()];
        audit.entries = voice;
        let old = lifted(&baseline.keep_graph(&xbe, &graph).keep);
        let new = lifted(&after);
        let removed: BTreeSet<_> = old.difference(&new).copied().collect();
        assert!(new.is_subset(&old));
        // The extra roots at 36dee, 69bce and 20741e keep private
        // weather, simulation and vehicle callees alive. The fog code's
        // OR EAX,209140h at 3aa0a also looks like a reference inside
        // HS_NEW_MAP. Its entry is implemented by the script VM.
        let children = [
            0x12fa0, 0x1cbe0, 0x2b480, 0x36a40, 0x37260, 0x37a60, 0x38336,
            0x38349, 0x38390, 0x38450, 0x391f0, 0x396f7, 0x396f9, 0x39780,
            0x3a5c0, 0x4b3d0, 0x824d0, 0x131fc0, 0x207ab0, 0x2090a0, 0x2097c0,
        ];
        assert_eq!(plan.entries[&0x2090a0].feature, "hs-runtime");
        assert_eq!(xbe.bytes_at(0x3aa0a, 5).unwrap(), &[0x0d, 0x40, 0x91, 0x20, 0]);
        assert_eq!(removed, alignment.iter().copied().chain(children).collect());
        let bytes: u32 = removed.iter().map(|entry| after.dropped[entry].bytes).sum();
        assert_eq!(bytes, 37_067 + 17_159);
        eprintln!("Alignment: {} -> {} lifted functions, {bytes} guest bytes removed", old.len(), new.len());
        let hits = analyze::prune::gaps::scan(&xbe, &analysis, variants.iter().copied()).unwrap();
        assert!(hits.is_empty(), "references to audio kernels or their interiors: {hits:x?}");
        baseline.gap_audit.as_mut().unwrap().entries = original;
        let all = lifted(&baseline.keep_graph(&xbe, &graph).keep);
        assert!(old.is_subset(&all));
        let extra: BTreeSet<_> = all.difference(&old).copied().collect();
        assert_eq!(extra, variants.iter().copied().collect());
        let bytes: u32 = extra.iter().map(|entry| after.dropped[entry].bytes).sum();
        assert_eq!(bytes, 7_014);
        eprintln!("Audio kernels: {} -> {} lifted functions, {bytes} guest bytes removed", all.len(), old.len());
    }
    for (addr, name) in engine::hs_runtime::rust_evaluators() {
        if let Some(root) = plan.entries.get(&addr) {
            assert_ne!(root.feature, "?", "missing owner for {name} at {addr:#x}");
        }
    }
    // Each evaluator runs in the Rust VM. The overloaded commands and
    // the camera resource query must disappear without losing their callees.
    {
        let mut baseline = plan.clone();
        let evaluators = [
            0x2a1dd0, 0x2a6bc0, 0x2a6ce0, 0x2a6e00, 0x2a6f20, 0x2a7040, 0x2a7750, 0x2a8b40,
        ];
        for addr in evaluators {
            assert_eq!(baseline.entries.remove(&addr).unwrap().feature, "hs-runtime");
        }
        let old = lifted(&baseline.keep_graph(&xbe, &graph).keep);
        let new = lifted(&after);
        let removed: BTreeSet<_> = old.difference(&new).copied().collect();
        assert!(new.is_subset(&old));
        assert_eq!(removed, evaluators.into_iter().collect());
        eprintln!("HS evaluators: {} -> {} lifted functions", old.len(), new.len());
    }
    // Compare emitted bodies. The private vtables cross from DSOUND to
    // two adjustors in .text. Voice, USB and the WMA reader stay callable.
    {
        let mut baseline = plan.clone();
        for entry in statics::DIRECT_SOUND {
            assert_eq!(dispatch.override_name(entry), Some(statics::NAME));
            assert_eq!(baseline.entries.remove(&entry).unwrap().feature, statics::FEATURE);
        }
        for packet in dsound::register::XMO_ENTRIES {
            assert_eq!(baseline.entries.remove(&packet.va).unwrap().feature, "host:dsound");
        }
        let old = lifted(&baseline.keep_graph(&xbe, &graph).keep);
        let new = lifted(&after);
        let expected: BTreeSet<_> = old.iter().copied().filter(|&va| {
            matches!(va, 0x3321c5 | 0x3321cd) || xbe.section_containing(va).is_some_and(|s| s.name == "DSOUND")
        }).collect();
        let removed: BTreeSet<_> = old.difference(&new).copied().collect();
        assert!(new.is_subset(&old));
        assert_eq!(removed, expected);
        assert_eq!(removed.len(), 197);
        let bytes: u32 = removed.iter().map(|entry| after.dropped[entry].bytes).sum();
        assert_eq!(bytes, 21_393);
        eprintln!("DirectSound: {} -> {} lifted functions, {bytes} guest bytes removed", old.len(), new.len());
    }
    // Check the installed image first. Restoring even one evaluator can
    // make an otherwise missing guest caller or handler reachable again.
    let callable = |keep: &analyze::prune::Keep, plan: &emit::pruned::Replaced, target: u32| {
        // A stored callback can enter at a registered jump target. An
        // arbitrary instruction inside a retained function is insufficient.
        keep.kept.contains(&target) || plan.entries.contains_key(&target)
            || (graph.jump_targets.contains(&target)
                && graph.interior.get(&target).is_some_and(|owner| keep.kept.contains(owner)))
    };
    let mut differences = Vec::new();
    for (feature, _, _, targets, _) in &families {
        for &target in targets {
            if !callable(&after, &plan, target) {
                differences.push(format!("{feature} lost handler {target:#x} in the installed image"));
            }
        }
    }
    // The cache commands pass control to three native callbacks and
    // two retained leaves. The list builders need no guest calls.
    {
        let evaluators = [0x2a23c0, 0x2a2470, 0x2a28c0, 0x2a2910, 0x2a2970, 0x2a29b0, 0x2ab980, 0x2ac550];
        let new = lifted(&after);
        for entry in evaluators {
            assert_eq!(plan.entries.remove(&entry).unwrap().feature, "hs-runtime");
        }
        for entry in [0x2a03d0, 0x2a0470, 0x2a04f0] {
            assert_eq!(plan.entries[&entry].feature, crate::script_runtime_methods::FEATURE);
            assert!(!new.contains(&entry));
        }
        for entry in [0x16e5a0, 0x16e5e0] {
            assert!(plan.calls.contains(&entry) && new.contains(&entry), "lost prediction call {entry:#x}");
        }
        // The lightmap evaluator alone used to keep this leaf reachable.
        assert!(plan.calls.remove(&0x16e5a0));
        let before = plan.keep_graph(&xbe, &graph).keep;
        let old = lifted(&before);
        let removed: BTreeSet<_> = old.difference(&new).copied().collect();
        assert!(new.is_subset(&old));
        assert_eq!(removed, evaluators.into_iter().collect());
        assert_eq!(removed.iter().map(|pc| after.dropped[pc].bytes).sum::<u32>(), 532);
        // Keep both list evaluators restored for the family replays. They
        // supply the callers of 0x15e730 and the 0xbf950 / 0xbf8f0 walk.
        after = before;
    }
    // The thread executor alone calls the private script-call helper.
    // The only stored native addresses must be descriptor evaluate slots.
    {
        use engine::hs_update::EXECUTE;
        use hs::vm::Native;

        let mut expected = BTreeSet::from([EXECUTE, 0x209bf0]);
        for entry in Native::BY_ADDRESS.map(|(entry, _)| entry).into_iter().chain([EXECUTE]) {
            assert_eq!(plan.entries.remove(&entry).unwrap().feature, "hs-runtime");
            assert!(!plan.calls.contains(&entry), "guest call to {entry:#x}");
            expected.insert(entry);
        }
        let catalog = hs::Catalog::from_xbe(&xbe).unwrap();
        let slots: BTreeSet<_> = catalog.functions().iter()
            .filter(|f| Native::at(f.evaluate()).is_some())
            .map(|f| (f.descriptor() + 4, f.evaluate())).collect();
        assert_eq!(slots.len(), 28);
        let stored: BTreeSet<_> = graph.stored_at.iter()
            .filter_map(|(&at, &target)| expected.contains(&target).then_some((at, target))).collect();
        assert_eq!(stored, slots);
        for caller in &after.kept {
            let node = &graph.functions[caller];
            assert!(node.targets.is_disjoint(&expected) && node.refs.is_disjoint(&expected),
                "live reference to a VM body from {caller:#x}");
        }
        // Restore the tick driver's old guest root and replay the cut.
        plan.calls.insert(EXECUTE);
        let before = plan.keep_graph(&xbe, &graph).keep;
        let old = lifted(&before);
        let new = lifted(&after);
        assert!(new.is_subset(&old));
        let removed: BTreeSet<_> = old.difference(&new).copied().collect();
        assert_eq!(removed, expected);
        let bytes: u32 = removed.iter().map(|entry| after.dropped[entry].bytes).sum();
        assert_eq!(bytes, 5_505);
        // Parked evaluators still use expression, return, argument and global helpers.
        for entry in [0x2099f0, 0x209ae0, 0x209d50, 0x20a490] {
            assert!(new.contains(&entry), "missing HS helper {entry:#x}");
        }
        // Sleep, sleep_forever and wake call thread_by_script. Restore
        // their edges before measuring the AI script callbacks below.
        for caller in [0x208750, 0x2087e0, 0x208c40] {
            assert!(removed.contains(&caller));
            assert!(graph.functions[&caller].targets.contains(&0x209e70));
        }
        after = before;
    }
    // Replay the script evaluators before the callback families. Five
    // callbacks (shadow, vitality, weapon raise/lower and crouch prompt)
    // depend on these callers to appear in their own baseline images.
    {
        let evaluators = [
            0x2a1660, 0x2a16b0, 0x2a2010, 0x2a2ad0, 0x2a3bd0, 0x2a4440, 0x2a4490, 0x2a60f0,
            0x2a68d0, 0x2a7a00, 0x2a80c0, 0x2a95f0, 0x2aa430, 0x2aa6a0, 0x2aa8b0, 0x2ab140,
            0x2ab2f0, 0x2ab450, 0x2ab520, 0x2ab540, 0x2ab600, 0x2ab670, 0x2ab880, 0x2aba10,
            0x2aba60, 0x2abac0, 0x2abb00, 0x2abb50, 0x2abbc0, 0x2abc10, 0x2abca0, 0x2abd30,
            0x2abd80, 0x2abdd0, 0x2abe20, 0x2abe70, 0x2abf00, 0x2abf60, 0x2abfc0, 0x2ac020,
            0x2ac040, 0x2ac060, 0x2ac1f0, 0x2ac450, 0x2ac660, 0x2ac6b0, 0x2ac7a0, 0x2ac7f0,
            0x2ac840, 0x2ac890, 0x2ac8e0, 0x2ac930, 0x2ac980,
        ];
        let private_callees = [
            0x135180, 0x135210, 0x135290, 0x1352e0, 0x135330, 0x1353a0, 0x135450, 0x1354c0,
            0x135530, 0x1355b0, 0x135680, 0x135750, 0x135790, 0x135820, 0x146860, 0x2767f0,
            0x277620,
        ];
        for addr in evaluators {
            assert_eq!(plan.entries.remove(&addr).unwrap().feature, "hs-runtime");
        }
        let before = plan.keep_graph(&xbe, &graph).keep;
        let (old, new) = (lifted(&before), lifted(&after));
        assert!(new.is_subset(&old));
        let removed: BTreeSet<_> = old.difference(&new).copied().collect();
        assert_eq!(removed, evaluators.into_iter().chain(private_callees).collect());
        let bytes: u32 = removed.iter().map(|entry| after.dropped[entry].bytes).sum();
        assert_eq!(bytes, 6_242);
        after = before;
    }
    // Restore row 27 before replaying the registered families. Its map
    // initializer calls 0xc0040, which belongs to render_submission_methods.
    // The two widget helpers are private to the object callbacks.
    {
        use sim_objects::table::lifecycle::addr;
        let callbacks = [addr::NEW_MAP, addr::DISPOSE_MAP, addr::ACTIVATE_BSP, addr::DEACTIVATE_BSP];
        for pc in callbacks {
            assert_eq!(plan.entries.remove(&pc).unwrap().feature, "native-simulation-physics");
            assert!(dispatch.override_name(pc).is_none());
        }
        let before = plan.keep_graph(&xbe, &graph).keep;
        let (old, new) = (lifted(&before), lifted(&after));
        assert!(new.is_subset(&old));
        let removed: BTreeSet<_> = old.difference(&new).copied().collect();
        assert_eq!(removed, callbacks.into_iter().chain([0xd4890, 0xd48d0]).collect());
        assert_eq!(removed.iter().map(|pc| after.dropped[pc].bytes).sum::<u32>(), 961);
        after = before;
    }
    let mut calls = super::profiles::profile_calls(&super::profiles::profile_plans());
    // Preserve the executor root restored above across each replay.
    calls.insert(engine::hs_update::EXECUTE);
    // Each replay is independent of its assertions. Report every difference
    // together so a bad target cannot hide problems in the other families.
    while let Some((feature, name, addresses, targets, expected_bytes)) = families.pop() {
        for target in targets {
            if !callable(&after, &plan, target) {
                differences.push(format!("{feature} lost handler {target:#x} during replay"));
            }
        }
        for &entry in &addresses {
            assert_eq!(dispatch.override_name(entry), Some(name));
            assert!(dispatch.is_context_only(entry));
            assert_eq!(plan.entries.remove(&entry).unwrap().feature, feature);
        }
        plan.calls = calls.clone();
        for (_, _, _, targets, _) in &families {
            plan.calls.extend(targets.iter().copied().filter(|target| !plan.entries.contains_key(target)));
        }
        let before = plan.keep_graph(&xbe, &graph).keep;
        let (old, new) = (lifted(&before), lifted(&after));
        let removed: BTreeSet<_> = old.difference(&new).copied().collect();
        let mut expected = addresses.into_iter().collect::<BTreeSet<_>>();
        let mut expected_bytes = expected_bytes;
        // The native tree constructors retain the MOPP reference themselves.
        // The native teleporter update likewise computes its own netpoint.
        // These private callees leave with their callers without acquiring
        // callback registrations of their own.
        let private: Option<(u32, u32, &[u32])> = match feature {
            "host:havok_shape_queries" => Some((0x3009b0, 4, &[0x2df760, 0x2df7d0])),
            crate::multiplayer_math::FEATURE => Some((0x11c800, 53, &[0x19cf20])),
            _ => None,
        };
        if let Some((callee, bytes, callers)) = private {
            assert_eq!(graph.functions[&callee].bytes, bytes);
            for caller in callers {
                assert!(expected.contains(caller));
                assert!(graph.functions[caller].targets.contains(&callee));
            }
            assert!(expected.insert(callee));
        }
        // The payload functions take zlib and its two allocator callbacks along.
        if feature == "host:simulation_boundary" {
            let (start, end) = emit::pruned::ZLIB;
            let zlib: Vec<u32> = graph.functions.range(start..end).map(|(&entry, _)| entry).collect();
            assert_eq!(zlib.len(), 51);
            for entry in zlib.into_iter().chain([0x24f850, 0x24f880]) {
                assert!(expected.insert(entry));
                expected_bytes += graph.functions[&entry].bytes;
            }
        }
        // A callback can lose its last incoming edge when its Rust caller
        // becomes native. Pin these absent bodies and the exact secondary
        // roots independently of the registered entry count.
        let (absent, added): (&[u32], &[u32]) = match feature {
            crate::match_state_methods::FEATURE => (&[0x139030, 0x139090], &[]),
            crate::vehicle_weapon_math::FEATURE => (&[0xeec90], &[0x2053c0, 0x2054b0]),
            crate::unit_queries::FEATURE => (&[0xcc380], &[]),
            crate::simple_methods::FEATURE => (&[0x40b13b], &[]),
            _ => (&[], &[]),
        };
        for entry in absent {
            assert!(expected.remove(entry));
            assert!(!old.contains(entry) && !new.contains(entry));
            expected_bytes -= graph.functions[entry].bytes;
        }
        // Site fingerprints include trailing bytes outside the decoded graph.
        if feature == "host:simulation_boundary" {
            for (pc, excess) in [(0x632e0, 3), (0x6b800, 3), (0x6b890, 3), (0x8cc00, 6), (0x210e20, 3), (0x22ca70, 10), (0x214ed0, 22), (0x320cd1, 10)] {
                let site = sim_bridge::boundary::SITES.iter().find(|s| s.entry == pc).unwrap();
                assert_eq!(site.len as u32, graph.functions[&pc].bytes + excess);
                expected_bytes -= excess;
            }
        }
        if feature == crate::keyboard_methods::FEATURE {
            // The final lookup and epilogue are part of next_key's byte
            // fingerprint. Discovery gives this private tail its own row.
            let tail = 0x237f0e;
            let callers = graph.functions.iter()
                .filter_map(|(&entry, node)| node.targets.contains(&tail).then_some(entry))
                .collect::<Vec<_>>();
            assert_eq!(callers, [0x237e06]);
            assert!(!graph.stored.contains(&tail));
            assert_eq!(graph.functions[&tail].bytes, 28);
            assert!(expected.insert(tail));
            expected_bytes += 28;
        }
        let bytes: u32 = removed.iter().map(|entry| after.dropped[entry].bytes).sum();
        if removed != expected || !new.difference(&old).copied().eq(added.iter().copied()) || bytes != expected_bytes {
            let missing = expected.difference(&removed).collect::<Vec<_>>();
            let extra = removed.difference(&expected).collect::<Vec<_>>();
            let added = new.difference(&old).collect::<Vec<_>>();
            differences.push(format!(
                "{feature} removed {bytes} bytes (expected {expected_bytes}), missing {missing:x?}, extra {extra:x?}, added {added:x?}"
            ));
        }
        eprintln!("{feature}: {} -> {} lifted functions, {bytes} guest bytes removed", old.len(), new.len());
        after = before;
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// Writes the plan's replaced entries to `$H2_REPLACED_OUT`, one
/// `0xENTRY NAME` line each: the list `h2 analyze --prune-report --replaced
/// FILE [--why ADDR]` reads (docs/recompiler/emit/lift-pruning.md, "Reachability").
/// Needs no disc; entries the analyser does not find report as unknown.
#[test]
#[ignore = "writes the file named by $H2_REPLACED_OUT"]
fn the_replaced_list_is_written_for_the_prune_report() {
    let out = std::env::var_os("H2_REPLACED_OUT").expect("set H2_REPLACED_OUT");
    let text: String = super::lift_replaced()
        .entries
        .values()
        .map(|r| format!("{:#010x} {}\n", r.entry, r.point))
        .collect();
    std::fs::write(out, text).unwrap();
}

/// Writes the host's declared library entries to `$H2_DECLARED_OUT`, one
/// `0xENTRY NAME` line each: the file `h2 analyze --prune-report --libraries
/// --declared FILE` reads beside the `--replaced` list above.
#[test]
#[ignore = "writes the file named by $H2_DECLARED_OUT"]
fn the_declared_list_is_written_for_the_prune_report() {
    let out = std::env::var_os("H2_DECLARED_OUT").expect("set H2_DECLARED_OUT");
    let text: String = super::lift_replaced()
        .declared
        .values()
        .map(|r| format!("{:#010x} {}\n", r.entry, r.point))
        .collect();
    std::fs::write(out, text).unwrap();
}

/// Every declared entry names the layer that answers it, and the host's
/// answers include the Bink API, the D3D entries and XAPI's input.
#[test]
fn the_host_answers_name_their_layer() {
    let declared = super::host_answers();
    assert!(declared.values().all(|r| r.feature.starts_with(emit::pruned::HOST_PREFIX)), "{declared:?}");
    for (entry, who) in [(bink_hle::addr::BINK_OPEN, "bink"), (0x003f_a680, "d3d"), (0x0040_9b6c, "xapi"), (0x003e_ab06, "data")] {
        assert_eq!(declared[&entry].feature, format!("{}{who}", emit::pruned::HOST_PREFIX), "{entry:#x}");
    }
    // A host root is checked against the boot's switches, not its plan.
    let roots: Vec<_> = declared.values().cloned().collect();
    let host = super::HostAnswers { bink: true, d3d: true, dsound: true, xapi: true };
    super::check_host_answers(&roots, host).unwrap();
    let err = super::check_host_answers(&roots, super::HostAnswers { bink: false, ..host })
        .unwrap_err()
        .to_string();
    assert!(err.contains("BinkOpen") && err.contains("--no-bink") && err.contains("H2_LIFT_PRUNE=0"), "{err}");
    let err = super::check_host_answers(&roots, super::HostAnswers { dsound: false, ..host })
        .unwrap_err()
        .to_string();
    assert!(err.contains("DirectSoundCreate") && err.contains("WmaCreateDecoder") && err.contains("--no-dsound"), "{err}");
    super::check_pruned(&roots, &plan(&Case::full("")).unwrap()).unwrap();
}

#[test]
fn xnet_link_status_is_installed_with_and_without_live() {
    let link = super::profiles::XNET_LINK_STATUS;
    let lift = super::lift_replaced();
    assert_eq!(lift.entries[&link].point, "XNetGetEthernetLinkStatus");
    assert!(!lift.declared.contains_key(&link));
    let expected = Some("live_hle::XNetGetEthernetLinkStatus");
    let offline = runtime::Runtime::new(runtime::Guest::new(), runtime::Dispatch::default());
    crate::live_glue::install_offline(&offline).unwrap();
    offline.edit_dispatch(|dispatch| assert_eq!(dispatch.override_name(link), expected));

    let live = live_hle::Hle::new(live_hle::LiveConfig {
        enabled: true,
        server_url: Some("https://live.example".into()),
        ..Default::default()
    }).unwrap();
    let mut dispatch = runtime::Dispatch::default();
    live_hle::register(&mut dispatch, &live).unwrap();
    assert_eq!(dispatch.override_name(link), expected);
}

#[test]
fn audio_overrides_replace_individual_entries_in_every_profile() {
    let lift = super::lift_replaced();
    for (entry, name) in dsound::overrides::ENTRIES.iter().chain(dsound::register::XMO_ENTRIES).map(|e| (e.va, e.name))
        .chain(dsound::xwma::ENTRIES.map(|(entry, name, _)| (entry, name)))
        .chain(engine::voice_transform::KERNELS.map(|k| (k.entry, k.name)))
    {
        let root = &lift.entries[&entry];
        assert_eq!(root.feature, "host:dsound");
        assert_eq!(root.point, name);
        assert!(!lift.declared.contains_key(&entry));
    }
    assert!(lift.calls.contains(&dsound::xwma::INPUT_CALLBACK));
    #[cfg(feature = "local-io")]
    assert!(lift.calls.contains(&voice::hle::addr::ENGINE_DPC));
}

// The profile intersection counts hook points only. The retail image
// also includes host callbacks and table entries, so use separate floors.
// The exact per-family checks above catch losses within either total.
const MIN_SHARED_POINTS: usize = 1_364;
const MIN_REPLACED: usize = 4_000;
const MIN_DROPPED_BYTES: u32 = 1_400_000;

/// Every full replacement counts (docs/recompiler/emit/lift-pruning.md, "The
/// replaced list"): the render and sim pieces' implementations and the tick
/// driver's Rust phases are replaced in every profile, not only the
/// Controls row text. Needs no disc: every address a chain or a phase row
/// names is offered as a function entry.
#[test]
fn the_replacing_features_are_replaced_in_every_profile() {
    let plans = super::profiles::profile_plans();
    let entries: std::collections::BTreeSet<u32> = plans
        .iter()
        .flat_map(|p| p.chains.keys().copied().chain(p.replaced_at.keys().copied()))
        .collect();
    let replaced = super::replaced_entries(&entries);
    for ((name, _), plan) in super::profiles::profile_cases().iter().zip(&plans) {
        let local = plan.replaced(&entries);
        let specific: Vec<_> = local.iter().filter(|(addr, _)| !replaced.contains_key(*addr))
            .map(|(_, p)| p.name).collect();
        eprintln!("{name}: {} replacements, {} shared, outside the intersection: {specific:?}", local.len(), replaced.len());
    }
    assert!(replaced.len() >= MIN_SHARED_POINTS, "{} replaced: {:?}", replaced.len(), replaced.values().map(|p| p.name).collect::<Vec<_>>());
    // The runtime selects by address. Commands such as cs_fly_to have
    // separate evaluators for different argument lists.
    for (entry, name) in engine::hs_runtime::rust_evaluators() {
        assert!(replaced.contains_key(&entry), "{name} at {entry:#x}");
    }
    // The tick driver's Rust phases have no hook at their entries.
    // (`engine::sim_tick::SYSTEMS`' Rust rows: ai, scheduler, effects,
    // post_game, first_person, countdown_requests.)
    for entry in [0x001c_83c0, 0x0020_9310, 0x0017_6e40, 0x0015_ca10, 0x0016_5dc1, 0x0016_f200] {
        assert!(replaced.contains_key(&entry), "{entry:#x}");
    }
    // Pruned in every profile: the object walks are the tick driver's rows
    // (`replaces_guest_at`), the node matrices and function value typed
    // entries, the rest ports that finish in runner continuations.
    use guest_layout::points as p;
    for point in [
        &p::OBJECTS_PRE_PHYSICS,
        &p::OBJECTS_POST_PHYSICS,
        &p::OBJECTS_FINALIZE,
        &p::OBJECT_NODE_MATRICES,
        &p::OBJECT_FUNCTION_VALUE,
        &p::UNIT_CLAMP_DIRECTION,
        &p::UNIT_AIM_UPDATE,
        &p::FIRST_PERSON_POSE_UPDATE,
        &p::FIRST_PERSON_FILTER_UPDATE,
        &p::PARTICLE_SYSTEM_UPDATE,
        // The page pool (`sim_bridge::sim_page_pool`): Rust and render-bridge
        // still call these as guest calls, which the entries answer.
        &p::PAGE_POOL_NEW,
        &p::PAGE_POOL_RENUMBER,
        &p::PAGE_POOL_RELEASE_ALL,
        &p::PAGE_POOL_ALLOCATE,
        &p::PAGE_POOL_RELEASE,
        &p::PAGE_POOL_RESIZE,
    ] {
        assert_eq!(replaced.get(&point.base).map(|p| p.name), Some(point.name));
    }
    for (entry, name) in [
        (0x17c880, "CONTRAIL_RELEASE_CHAINS"),
        (0x247950, "PARTICLE_BIRTH"),
        (0x1792b0, "effect_step_events"),
    ] {
        assert_eq!(replaced.get(&entry).map(|p| p.name), Some(name));
    }
    for (entry, native) in hs::vm::Native::BY_ADDRESS {
        assert!(replaced.contains_key(&entry), "{native:?} at {entry:#x}");
    }
    assert!(replaced.contains_key(&engine::hs_update::EXECUTE));
    // What the bodies call stays out of the replaced list.
    assert!(!replaced.contains_key(&0x0019_6390));
}

/// The cache layer end is a whole Rust entry in all three image profiles;
/// its guest callouts remain roots and its retail return PCs are not roots.
#[test]
fn layer_end_is_replaced_with_runner_continuations_in_every_profile() {
    let entry = guest_layout::points::LAYER_END.base;
    let replaced = super::lift_replaced();
    assert!(replaced.entries.contains_key(&entry));
    for &target in engine::native_cache_flush::LAYER_END_CALLS {
        assert!(replaced.calls.contains(&target), "missing callout {target:#x}");
    }
    for site in [0x445f7, 0x445fd, 0x44647, 0x4464e] {
        assert!(!replaced.calls.contains(&site), "image resume {site:#x}");
    }
    for plan in super::profiles::profile_plans() {
        let hook = plan.chains[&entry].implement.as_ref().unwrap();
        assert!(hook.replaces_guest());
        assert_eq!(hook.continuation_sites(), (&[][..], &[][..]));
    }
}

/// A separate path into the old body must keep it lifted. Check all decoded
/// external references and aligned data words, not just its four return PCs.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn layer_end_has_no_external_interior_entries() {
    let data = std::fs::read(std::env::var_os("H2_XBE").expect("set H2_XBE")).unwrap();
    let x = xbe::Xbe::parse(&data).unwrap();
    let a = analyze::analyze(&x).unwrap();
    let graph = analyze::prune::Graph::build(&x, &a);
    let interior = 0x0004_45d1..0x0004_4663;
    let mut found = Vec::new();
    for (&owner, node) in &graph.functions {
        if owner == 0x0004_45d0 { continue; }
        for &target in node.targets.iter().chain(&node.refs) {
            if interior.contains(&target) {
                found.push(format!("{owner:#x} -> {target:#x}"));
            }
        }
    }
    for section in x.sections.iter().filter(|s| !analyze::is_code_section(s)) {
        for (i, bytes) in x.section_bytes(section).unwrap().as_chunks::<4>().0.iter().enumerate() {
            let target = u32::from_le_bytes(*bytes);
            if interior.contains(&target) {
                found.push(format!("data {:#x} -> {target:#x}", section.va + 4 * i as u32));
            }
        }
    }
    assert!(found.is_empty(), "layer-end interior references: {found:?}");
}

/// The present and the disc-error picture blit are replaced in every
/// profile. The blit has no hook: it is a `replaces_guest_at` declaration
/// (`render_unreached::LIST_BUILDERS`), and the present's Rust places the
/// picture itself (`render_frame::publish`).
#[test]
fn the_present_and_its_blit_are_replaced_in_every_profile() {
    use guest_layout::points::{RENDER_PRESENT, RENDER_PRESENT_BLIT};
    let replaced = super::lift_replaced();
    for point in [&RENDER_PRESENT, &RENDER_PRESENT_BLIT] {
        assert!(replaced.entries.contains_key(&point.base), "{} is kept in some profile", point.name);
    }
    for plan in super::profiles::profile_plans() {
        assert!(plan.chains[&RENDER_PRESENT.base].implement.as_ref().unwrap().replaces_guest());
        assert!(!plan.chains.contains_key(&RENDER_PRESENT_BLIT.base), "the blit has a hook: it is declared, not implemented");
    }
}

/// What can still enter the present `0x13f10` and its blit `0x13d80` from
/// outside, with the graph reading `NOT_CODE_REFS` as numbers: the present
/// by its four callers' calls, the blit by the present's one call and one
/// Bink coefficient word. Interior words in `.rdata` are numbers that equal
/// an instruction start (`prune::Graph::build`): they are not roots.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_present_and_its_blit_have_no_other_holders() {
    let data = std::fs::read(std::env::var_os("H2_XBE").expect("set H2_XBE")).unwrap();
    let x = xbe::Xbe::parse(&data).unwrap();
    let a = analyze::analyze(&x).unwrap();
    let graph = analyze::prune::Graph::build(&x, &a);
    let present = 0x0001_3f10..0x0001_41ba;
    let blit = 0x0001_3d80..0x0001_3f0f;
    let mut found = Vec::new();
    for (&owner, node) in &graph.functions {
        for &target in node.targets.iter().chain(&node.refs) {
            let (to, entry, inside) = if blit.contains(&target) {
                ("blit", 0x0001_3d80, &blit)
            } else if present.contains(&target) {
                ("present", 0x0001_3f10, &present)
            } else {
                continue;
            };
            if inside.contains(&owner) && owner != entry {
                continue;
            }
            found.push(format!("{owner:#x} -> {to} {target:#x}"));
        }
    }
    // The present's entry: the frame step and the frame loops call it (four
    // call sites, in at most four functions).
    let callers: Vec<&String> = found.iter().filter(|f| f.ends_with("present 0x13f10")).collect();
    let others: Vec<&String> = found.iter().filter(|f| !f.ends_with("present 0x13f10")).collect();
    assert!((1..=4).contains(&callers.len()), "present callers: {callers:?}");
    // The blit's only holder is the present itself.
    assert_eq!(others, ["0x13f10 -> blit 0x13d80"], "other holders: {others:?}");
    let words: Vec<u32> =
        graph.stored_at.iter().filter(|&(_, &v)| v == 0x0001_3d80 || v == 0x0001_3f10).map(|(&at, _)| at).collect();
    assert_eq!(words, [0x0043_c298], "stored words naming the entries");
    // The false holds are ignored: the actor record's `[reg+0x1409b..0x140d4]` operands (`NOT_CODE_REFS`).
    // Nothing else holds them: `others` above is every function that still does.
    assert!(graph.functions[&0x0027_2020].refs.iter().all(|v| !present.contains(v)));
}

/// The base-displacement rule (`analyze::prune::BASE_DISP_RULE`) changes the
/// image's kept set by exactly the present and its blit. The default
/// profile's replaced list is cut twice, with the rule off and on; every
/// function that leaves the kept set must be named in `EXPECTED`, or have
/// been first reached through one that is (the callees only the present
/// reached). Any other drop fails and is named with how the walk reached it.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_base_displacement_rule_drops_only_the_named_functions() {
    // The present and its blit: the rule removes the only holders (the
    // actor-record offsets that equal instruction starts in the present).
    const EXPECTED: &[(u32, &str)] = &[
        (0x0001_3f10, "RENDER_PRESENT: replaced in every profile; held only by actor-record offsets"),
        (0x0001_3d80, "RENDER_PRESENT_BLIT: called only by the present"),
        // Functions whose only hold was a field offset that equals an
        // instruction start inside them. No call, stored word or immediate
        // names them, so nothing runs them.
        (0x0001_dd20, "held only by `mov [esi+0x1dd44], ebx` (89 9e 44 dd 01 00 at 0x816a5), one of a run of field initialisers `[esi+0x1dd4c]`.. in the routine at 0x8166e"),
        (0x0002_e540, "held only by `mov byte [esi+0x2e85c], 1` (c6 86 5c e8 02 00 01 at 0x230cde), beside `mov byte [esi+0x6c], 1`, in the routine at 0x230c8d"),
    ];
    let data = std::fs::read(std::env::var_os("H2_XBE").expect("set H2_XBE")).unwrap();
    let x = xbe::Xbe::parse(&data).unwrap();
    // Match desktop discovery before filtering the plan. A plain analysis
    // omits the extra instruction entries registered by the image builder.
    crate::register_image_entries();
    let (a, _) = recomp::analyze_cached(&x, None).unwrap();
    let mut replaced = super::lift_replaced();
    replaced.entries.retain(|addr, _| a.functions.contains_key(addr));
    replaced.declared.retain(|addr, _| a.functions.contains_key(addr));
    let cut = |rule: bool| {
        let graph = analyze::prune::Graph::build_with(&x, &a, analyze::prune::NOT_CODE_REFS, rule);
        let entries: std::collections::BTreeSet<u32> = replaced.entries.keys().copied().collect();
        let libs = analyze::prune::libraries(&x);
        let in_library = |at: u32| libs.iter().any(|l| l.ranges.iter().any(|&(s, e)| (s..e).contains(&at)));
        let declared: std::collections::BTreeSet<u32> =
            replaced.declared.keys().copied().filter(|&at| in_library(at)).collect();
        let keep = analyze::prune::keep_libraries(&graph, &entries, &declared, &replaced.calls, emit::pruned::COLD, &libs).keep;
        (graph, keep)
    };
    let (_, before) = cut(false);
    let (graph, after) = cut(true);
    let counted: usize = graph.base_disp_dropped.values().map(|v| v.len()).sum();
    eprintln!(
        "base-displacement rule: {counted} displacements in {} functions read as numbers; kept {} -> {}",
        graph.base_disp_dropped.len(),
        before.kept.len(),
        after.kept.len(),
    );
    let left: Vec<u32> = before.kept.difference(&after.kept).copied().collect();
    // A function that leaves is explained when it is named, or when the walk
    // first reached it through a named function (the present's callees
    // that nothing else reaches).
    let through_named = |f: u32| {
        let mut at = f;
        while let Some(w) = before.why.get(&at) {
            match *w {
                analyze::prune::Why::From { caller, .. } | analyze::prune::Why::Held { caller, .. } => {
                    if EXPECTED.iter().any(|(e, _)| *e == caller) {
                        return true;
                    }
                    at = caller;
                }
                _ => return false,
            }
        }
        false
    };
    let unnamed: Vec<String> = left
        .iter()
        .filter(|&&f| !EXPECTED.iter().any(|(e, _)| *e == f) && !through_named(f))
        .map(|f| format!("{f:#x} ({})", analyze::prune::why(&graph, &before, *f)))
        .collect();
    assert!(unnamed.is_empty(), "the rule drops functions not named in EXPECTED: {unnamed:?}");
    // Each named function is out of the kept set with the rule: by the rule
    // itself, or (the blit) by its own declaration, which cuts it either way.
    for (entry, why) in EXPECTED {
        assert!(!after.kept.contains(entry), "{entry:#x} ({why}) is still kept");
    }
    assert!(after.kept.difference(&before.kept).next().is_none(), "the rule only removes");
    // The library displacement still resolves even with the retail GPU
    // interrupt path retired. Replay it with the interrupt handler rooted.
    assert!(graph.functions[&0x003f_f240].refs.contains(&0x0040_186c));
    assert_eq!(graph.interior[&0x0040_186c], 0x0040_1690);
    replaced.calls.insert(0x003f_f240);
    for addr in [0x0040_1690, 0x003f_9f00] {
        assert_eq!(replaced.entries.remove(&addr).unwrap().feature, "retired-xbox");
    }
    let replay = replaced.keep_graph(&x, &graph).keep;
    for f in [0x0040_1690, 0x0040_1230, 0x0040_11e0, 0x003f_9f00] {
        assert!(!after.kept.contains(&f), "{f:#x} still reached on desktop");
        assert!(replay.kept.contains(&f), "{f:#x} left the kept set: the rule reached a library section");
    }
}

/// The render front-end entries the GPU stages replace are replaced in the
/// host as well (`render_bridge::render_unreached`): one image serves every
/// profile, so an entry the host kept would keep its callers' tables and
/// callees in the lift. The loading screen's points are an exception (a host
/// runs their guest bodies in its tick), and so are the sites inside a
/// function: a seam there replaces a range of a function the host still
/// lifts, and no function entry goes with it.
#[cfg(feature = "gpu")]
#[test]
fn a_host_replaces_every_render_entry_a_window_does() {
    let plans = super::profiles::profile_plans();
    let (window, host) = (&plans[0], &plans[2]);
    let entries: std::collections::BTreeSet<u32> =
        plans.iter().flat_map(|p| p.chains.keys().copied().chain(p.replaced_at.keys().copied())).collect();
    let (in_window, in_host) = (window.replaced(&entries), host.replaced(&entries));
    let missing: Vec<String> = in_window
        .iter()
        .filter(|(addr, point)| {
            let loading = point.name.starts_with("UI_LOADING") && !matches!(point.name, "UI_LOADING_START" | "UI_LOADING_CLOSE");
            !in_host.contains_key(*addr)
                && !loading
                && point.name != "CACHE_PROGRESS_DRAW"
                && point.sig != guest_layout::points::Sig::Site
        })
        .map(|(addr, point)| format!("{} ({addr:#x})", point.name))
        .collect();
    assert!(missing.is_empty(), "replaced in a window, kept in a host: {missing:?}");
}

/// Every entry `render_unreached::ENTRIES` declares is one the window plan
/// replaces by a hook: the declaration names what the GPU stages already
/// answer, not a new claim.
#[cfg(feature = "gpu")]
#[test]
fn the_declared_render_entries_are_replaced_by_the_gpu_stages() {
    let plans = super::profiles::profile_plans();
    let entries: std::collections::BTreeSet<u32> =
        render_bridge::render_unreached::ENTRIES.iter().map(|p| p.base).collect();
    let in_window = plans[0].replaced(&entries);
    let missing: Vec<&str> = render_bridge::render_unreached::ENTRIES
        .iter()
        .filter(|p| !in_window.contains_key(&p.base))
        .map(|p| p.name)
        .collect();
    assert!(missing.is_empty(), "declared for a host, not replaced in a window: {missing:?}");
}

/// A hook's resume sites only land in its body when the hook is the chain's
/// implementation at the point's own entry (the install registers its
/// `implement_resumes` for no other), and no site belongs to two chains (the
/// second owner would take it from the first). Otherwise a return to the site
/// runs the lifted continuation, which the replaced body never set up.
#[test]
fn every_resume_site_belongs_to_one_implementation_at_its_entry() {
    for plan in super::profiles::profile_plans() {
        let mut owner: std::collections::BTreeMap<u32, &'static str> = Default::default();
        for chain in plan.chains.values() {
            for hook in chain.hooks() {
                let (resume, generated) = hook.continuation_sites();
                if resume.is_empty() && generated.is_empty() {
                    continue;
                }
                let is_implementation = chain.implement.as_ref().is_some_and(|i| std::ptr::eq(i, hook));
                assert!(
                    is_implementation && chain.addr == chain.point.base,
                    "{}: resume sites {resume:x?} / {generated:x?} on a hook that is not the implementation at the entry",
                    chain.point.name
                );
                for &site in resume {
                    assert_ne!(site, chain.point.base, "{}: site {site:#x} is the entry", chain.point.name);
                    if let Some(other) = owner.insert(site, chain.point.name) {
                        panic!("{site:#x} is a resume site of both {other} and {}", chain.point.name);
                    }
                }
            }
        }
    }
}

/// Every native continuation a profile's hooks resume at lies in a function
/// the lift keeps (docs/recompiler/emit/lift-pruning.md, "Boot safety"): otherwise
/// the install refuses with `requires image resume`. Needs `$H2_XBE`.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_hook_resume_site_is_in_a_kept_function() {
    let data = std::fs::read(std::env::var_os("H2_XBE").expect("set H2_XBE")).unwrap();
    let x = xbe::Xbe::parse(&data).unwrap();
    let a = analyze::analyze(&x).unwrap();
    let mut replaced = super::lift_replaced();
    replaced.entries.retain(|addr, _| a.functions.contains_key(addr));
    let keep = replaced.keep(&x, &a);
    let graph = analyze::prune::Graph::build(&x, &a);
    let mut missing = Vec::new();
    for plan in super::profiles::profile_plans() {
        for chain in plan.chains.values() {
            for hook in chain.hooks() {
                let (resume, generated) = hook.continuation_sites();
                for &site in resume.iter().chain(generated) {
                    let owner = graph.interior.get(&site).copied().or_else(|| graph.functions.range(..=site).next_back().map(|(&f, _)| f));
                    if !owner.is_some_and(|o| keep.kept.contains(&o)) {
                        missing.push(format!("{} {site:#x} in {:#x?}: {}", chain.point.name, owner, owner.map(|o| analyze::prune::why(&graph, &keep, o)).unwrap_or_default()));
                    }
                }
            }
        }
    }
    missing.sort();
    missing.dedup();
    assert!(missing.is_empty(), "resume sites in dropped code:\n{}", missing.join("\n"));
}

/// The census of guest entries Rust implements (docs/recompiler/emit/lift-pruning.md,
/// "The census"): one row per entry that an `implement` hook or a
/// `replaces_guest_at` declaration names in any boot profile, with the
/// state in each profile (window, Theater playback, headless host), whether
/// the lift drops it, and why not. Writes a TSV to `$H2_CENSUS_OUT`.
/// Needs `$H2_XBE`. Columns: entry, point, feature, label, window,
/// playback, host (each `absent`, `unmarked`, `resume`, `replaced`),
/// other hooks in the chain (before/after/observers), class, lift, why.
/// Classes: `replaced` (dropped from the lift), `kept-replaced` (marked in
/// every profile, still lifted: `why` names the holder), `unmarked`,
/// `resume` (a hook resumes inside the body), `profile` (replaced in some
/// profiles only), `interior` (the point is not a function entry).
/// A fallback arm inside an unmarked body is not visible here: read the
/// hook's source.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE and a file in $H2_CENSUS_OUT"]
fn census_of_rust_entries() {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fmt::Write as _;

    let data = std::fs::read(std::env::var_os("H2_XBE").expect("set H2_XBE")).unwrap();
    let out = std::env::var_os("H2_CENSUS_OUT").expect("set H2_CENSUS_OUT");
    let x = xbe::Xbe::parse(&data).unwrap();
    let a = analyze::analyze(&x).unwrap();
    let entries: BTreeSet<u32> = a.functions.keys().copied().collect();
    let mut replaced = super::lift_replaced();
    replaced.entries.retain(|addr, _| a.functions.contains_key(addr));
    let keep = replaced.keep(&x, &a);
    let graph = analyze::prune::Graph::build(&x, &a);

    #[derive(Default)]
    struct Row {
        name: &'static str,
        feature: &'static str,
        label: &'static str,
        states: [&'static str; 3],
        others: [usize; 3],
    }
    let mut rows: BTreeMap<u32, Row> = BTreeMap::new();
    for (i, plan) in super::profiles::profile_plans().iter().enumerate() {
        let here = plan.replaced(&entries);
        for chain in plan.chains.values() {
            let Some(hook) = chain.implement.as_ref() else { continue };
            let row = rows.entry(chain.addr).or_default();
            row.name = chain.point.name;
            row.feature = hook.feature;
            row.label = hook.label;
            row.others[i] = chain.hooks().count() - 1;
            row.states[i] = if here.contains_key(&chain.addr) {
                "replaced"
            } else if !hook.replaces_guest() {
                "unmarked"
            } else {
                "resume"
            };
        }
        for (&addr, &(point, feature)) in &plan.replaced_at {
            let row = rows.entry(addr).or_default();
            row.name = point.name;
            row.feature = feature;
            row.label = "replaces_guest_at";
            row.states[i] = if here.contains_key(&addr) { "replaced" } else { "unmarked" };
        }
    }
    let mut tsv = String::from("# entry\tpoint\tfeature\tlabel\twindow\tplayback\thost\tothers\tclass\tlift\twhy\n");
    for (&addr, row) in &rows {
        let states = row.states.map(|s| if s.is_empty() { "absent" } else { s });
        let all = states.iter().all(|&s| s == "replaced");
        let class = if !entries.contains(&addr) {
            "interior"
        } else if all {
            if keep.dropped.contains_key(&addr) { "replaced" } else { "kept-replaced" }
        } else if states.contains(&"unmarked") {
            "unmarked"
        } else if states.contains(&"resume") {
            "resume"
        } else {
            "profile"
        };
        let lift = if keep.dropped.contains_key(&addr) { "dropped" } else { "kept" };
        let why = if lift == "kept" { analyze::prune::why(&graph, &keep, addr).replace('\t', " ").replace('\n', " | ") } else { String::new() };
        let _ = writeln!(
            tsv,
            "{addr:#010x}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{class}\t{lift}\t{}",
            row.name,
            row.feature,
            row.label,
            states[0],
            states[1],
            states[2],
            row.others.iter().max().unwrap_or(&0),
            why.trim_end_matches(" | "),
        );
    }
    std::fs::write(out, tsv).unwrap();
}

/// The sim rig plans what the game that saved its fixture planned: the
/// inputs boot writes into the snapshot's build key come back as the same
/// case, and the rig's registry holds the same features as that case's
/// registry (docs/apps/boot/sim-rig.md). A game with no Live HLE arms no
/// co-op over Live, which the lift's `window` profile does.
#[test]
fn the_rig_plans_from_the_games_recorded_inputs() {
    let game = crate::plan_inputs::PlanInputs {
        switches: "render-timing=on".into(),
        settings: true,
        #[cfg(feature = "gpu")]
        drawing: true,
        xapi: true,
        vfs: true,
        level: true,
        agent: true,
        theater: true,
        takeover: true,
        ..Default::default()
    };
    let key = format!("switches {game}; features sim-native; host guest,kernel,features");
    let read = crate::plan_inputs::PlanInputs::from_build_key(&key).unwrap();
    assert_eq!(read, game);
    let case = Case::from_inputs(&read);
    assert_eq!(case.switches, "render-timing=on");
    assert!(case.settings && case.xapi && case.vfs && case.level && case.agent && case.theater);
    assert!(!case.live && !case.coop_live && !case.light && !case.replaying && !case.lockstep);
    let rt = Arc::new(runtime::Runtime::new(runtime::Guest::new(), runtime::Dispatch::default()));
    let rig = super::profiles::rig_registry(&rt, &read, None).unwrap();
    assert_eq!(on_features(rig), on_features(registry(&case)));
    let window = super::profiles::profile_cases().into_iter().find(|(n, _)| *n == "window").unwrap().1;
    assert_ne!(
        on_features(registry(&window)),
        on_features(registry(&case)),
        "the window profile is a superset of what this game planned"
    );
}

/// Replay the individual false holds, including cases with two different
/// sources for a single interior label. Other keeps must be identical.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn numbers_inside_the_configuration_insert_do_not_keep_it() {
    const INSERT: u32 = 0x0007_fe90;
    const RETRIEVE: u32 = 0x0008_0330;
    let entries = [0x17b60, 0x18560, 0x1bf50, 0x60fa0, INSERT, RETRIEVE];
    let owner = |value| match value {
        0x18000 => Some(0x17b60),
        0x186a0 => Some(0x18560),
        0x1c000 => Some(0x1bf50),
        0x61000 => Some(0x60fa0),
        0x7fe91..=0x8032f => Some(INSERT),
        0x80331..=0x8038e => Some(RETRIEVE),
        _ => None,
    };
    // (holding function, value)
    let holds: std::collections::BTreeSet<(u32, u32)> = [
        (0x0001_db90, 0x0001_86a0),
        (0x0001_e110, 0x0001_c000),
        (0x0012_b400, 0x0006_1000),
        (0x0032_9798, 0x0001_8000),
        (0x0040_3400, 0x0001_8000),
        (0x0001_9530, 0x0008_0000),
        (0x0001_d770, 0x0008_0000),
        (0x0005_3580, 0x0008_001f),
        (0x0005_3f50, 0x0008_001f),
        (0x0008_25e0, 0x0008_0000),
        (0x0008_2740, 0x0008_0000),
        (0x0008_62e0, 0x0008_0000),
        (0x0008_63ab, 0x0008_0000),
        (0x0008_6467, 0x0008_0000),
        (0x000b_bf40, 0x0008_0000),
        (0x000e_d800, 0x0008_0000),
        (0x0011_a570, 0x0008_0000),
        (0x0016_8a10, 0x0008_0000),
        (0x0016_b500, 0x0008_0000),
        (0x0018_21d0, 0x0008_001f),
        (0x0018_2800, 0x0008_001f),
        (0x0018_3910, 0x0008_001f),
        (0x0018_7b30, 0x0008_0000),
        (0x001c_5210, 0x0008_001f),
        (0x001d_2460, 0x0008_0000),
        (0x001d_48f0, 0x0008_001f),
        (0x001d_5120, 0x0008_001f),
        (0x001d_6630, 0x0008_0000),
        (0x0022_0b90, 0x0008_0000),
        (0x0032_116c, 0x0008_0000),
        (0x0032_11fe, 0x0008_0000),
        (0x0032_128c, 0x0008_0000),
        (0x0032_7fb0, 0x0008_0000),
        (0x0033_b9cd, 0x0008_0000),
        (0x0033_d985, 0x0008_0000),
        (0x003f_5240, 0x0008_0000),
        (0x003f_52f0, 0x0008_0320),
        (0x003f_5ba0, 0x0008_038c),
        (0x003f_76e0, 0x0008_0004),
        (0x003f_7870, 0x0008_0000),
        (0x003f_8320, 0x0008_0000),
        (0x003f_84d0, 0x0008_0000),
        (0x003f_8760, 0x0008_0200),
        (0x003f_a3d0, 0x0008_0288),
        (0x003f_b5a0, 0x0008_0000),
        (0x003f_f920, 0x0008_0318),
        (0x0040_0000, 0x0008_0288),
        (0x0040_0000, 0x0008_02a0),
        (0x0040_2898, 0x0008_0000),
        (0x0040_2898, 0x0008_0008),
        (0x0040_91cc, 0x0008_0000),
        (0x0040_9dda, 0x0008_0000),
    ]
    .into();

    crate::register_image_entries();
    let bytes = std::fs::read(lifted::image::xbe_path().expect("set H2_XBE")).unwrap();
    let xbe = xbe::Xbe::parse(&bytes).unwrap();
    let (analysis, _) = recomp::analyze_cached(&xbe, None).unwrap();
    let mut plan = super::lift_replaced();
    plan.entries.retain(|entry, _| analysis.functions.contains_key(entry));
    plan.declared.retain(|entry, _| analysis.functions.contains_key(entry));
    for entry in entries {
        assert!(plan.entries.contains_key(&entry), "{entry:#x} is not registered");
    }

    let mut numbers = analyze::prune::NOT_CODE_REFS.to_vec();
    let all = numbers.len();
    numbers.retain(|&(_, value)| owner(value).is_none());
    assert_eq!(all - numbers.len(), 59);
    let held = |graph: &analyze::prune::Graph| {
        graph
            .functions
            .iter()
            .flat_map(|(&holder, node)| {
                node.refs.iter().filter_map(move |&value| {
                    (owner(value)? != holder).then_some((holder, value))
                })
            })
            .collect::<std::collections::BTreeSet<_>>()
    };
    let baseline = analyze::prune::Graph::build_with(&xbe, &analysis, &numbers, true);
    let graph = analyze::prune::Graph::build(&xbe, &analysis);
    // Discovery also records these operands in functions absent from both
    // images. Leave their references intact. If a holder becomes live, it
    // needs a separate instruction audit before it can count as a number.
    let cold = std::collections::BTreeSet::from([
        (0x0da110, 0x80000), (0x1c2b10, 0x8001f), (0x1c3d30, 0x8001f),
        (0x3a174c, 0x80000), (0x3ca529, 0x186a0), (0x3cd1b4, 0x80000),
        (0x3cdbe1, 0x80000), (0x3d1db3, 0x80000), (0x3d3725, 0x80000),
        (0x3d5991, 0x80000), (0x3e0af0, 0x18000), (0x3e1a10, 0x80000),
        (0x3f7440, 0x80000), (0x3f7b30, 0x80000),
    ]);
    assert!(holds.is_disjoint(&cold));
    assert_eq!(held(&baseline), holds.union(&cold).copied().collect());
    assert_eq!(held(&graph), cold);
    for &(_, value) in &holds {
        assert_eq!(baseline.interior.get(&value), owner(value).as_ref(), "{value:#x}");
    }

    let old = plan.keep_graph(&xbe, &baseline).keep;
    let new = plan.keep_graph(&xbe, &graph).keep;
    for (holder, _) in cold {
        assert!(!old.kept.contains(&holder) && !new.kept.contains(&holder), "live holder {holder:#x}");
    }
    assert!(new.kept.is_subset(&old.kept));
    assert_eq!(old.kept.difference(&new.kept).copied().collect::<Vec<_>>(), entries);
    let lifted = |keep: &analyze::prune::Keep| {
        emit::lifted_entries(&analysis, Some(keep))
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
    };
    let (old, new) = (lifted(&old), lifted(&new));
    assert!(new.is_subset(&old));
    assert_eq!(old.difference(&new).copied().collect::<Vec<_>>(), entries);
}
