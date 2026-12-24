//! `Registry::build` is pure: order, conflicts, missing points and
//! switches, with no runtime and no guest.

use guest_layout::points::{self, Point, Sig};
use hooks::{Base, BuildError, Conflict, Flow, Kind, Registry, Remap, Switches, from_fn};

fn noop_before(b: &mut hooks::Builder, p: &'static Point) {
    b.raw().before(p, "b", |_| Ok(Flow::Continue));
}

#[test]
fn two_tick_observers_share_one_chain() {
    // Lockstep's hash and Live telemetry's sample both on the game tick:
    // before the registry, the second refused (or displaced) the first.
    let mut r = Registry::new(Switches::defaults());
    r.add(&from_fn("lockstep", |b| {
        b.raw().observe_after(&points::AI_SQUADS_ALLOCATE, "hash", |_| {});
        Ok(())
    }))
    .unwrap();
    r.add(&from_fn("live-telemetry", |b| {
        b.raw().observe_after(&points::AI_SQUADS_ALLOCATE, "sample", |_| {});
        Ok(())
    }))
    .unwrap();
    let plan = r.build(&Base).unwrap();
    let chain = &plan.chains[&points::AI_SQUADS_ALLOCATE.base];
    let ids: Vec<_> = chain.observe_after.iter().map(|h| h.feature).collect();
    assert_eq!(ids, ["live-telemetry", "lockstep"], "observers by id");
    assert!(chain.shadow.is_some(), "something runs after the tick");
    assert_eq!(
        plan.text(),
        "feature lockstep: on\nfeature live-telemetry: on\n\
         0x00200930 AI_SQUADS_ALLOCATE: original -> observe_after [live-telemetry:sample, lockstep:hash]\n"
    );
}

#[test]
fn a_string_hook_and_the_rust_lookup_share_the_locale_point() {
    let mut r = Registry::new(Switches::defaults().with("impl.engine", true));
    r.add(&from_fn("layouts", |b| {
        noop_before(b, &points::LOCALE_FIND);
        Ok(())
    }))
    .unwrap();
    r.add(&hooks::leaves::EngineLeaves).unwrap();
    let plan = r.build(&Base).unwrap();
    let chain = &plan.chains[&points::LOCALE_FIND.base];
    assert_eq!(chain.before[0].feature, "layouts");
    assert_eq!(chain.implement.as_ref().unwrap().feature, "engine-leaves");
    assert!(chain.shadow.is_none(), "nothing after: no shadow");
    assert!(
        plan.warnings
            .iter()
            .any(|w| w.contains("LOCALE_FIND") && w.contains("hot"))
    );
    assert_eq!(plan.chains.len(), guest_layout::abi::OVERRIDES.len());
}

fn leaves(switches: &str) -> Vec<&'static str> {
    let mut r = Registry::new(Switches::parse(switches).unwrap());
    r.add(&hooks::leaves::EngineLeaves).unwrap();
    let plan = r.build(&Base).unwrap();
    plan.chains
        .values()
        .map(|c| c.implement.as_ref().unwrap().label)
        .collect()
}

#[test]
fn every_leaf_is_on_by_default() {
    assert_eq!(leaves("").len(), guest_layout::abi::OVERRIDES.len());
    assert_eq!(
        leaves("impl.engine.tags=off,impl.engine.datums=off"),
        ["locale_string_id_find", "locale_string_id_exists"]
    );
    assert_eq!(
        leaves("impl.engine.locale=off").len(),
        guest_layout::abi::OVERRIDES.len() - 2
    );
    assert!(leaves("impl.engine=off").is_empty());
    assert_eq!(leaves("impl.engine=on").len(), guest_layout::abi::OVERRIDES.len());
    let one = leaves("impl.engine=off,impl.engine.tags.tag_get_checked=on");
    assert_eq!(one, ["tag_get_checked"]);
    assert_eq!(
        leaves("impl.engine.tags=off,impl.engine.locale=off").len(),
        guest_layout::abi::OVERRIDES.len() - 4,
        "only the datums"
    );
}

fn strings(b: &mut hooks::Builder) -> Result<(), BuildError> {
    b.locale().source("ours", |id| (id == 7).then_some(0x1000));
    Ok(())
}

/// With the Rust lookup on (the default) our strings need no hook: the
/// implementation serves them. Off, one bridge hook does.
#[test]
fn string_sources_are_served_by_the_rust_lookup_or_one_bridge_hook() {
    for (switches, native) in [("", true), ("impl.engine.locale=off", false)] {
        let mut r = Registry::new(Switches::parse(switches).unwrap());
        r.add(&from_fn("ui-strings", strings)).unwrap();
        r.add(&hooks::leaves::EngineLeaves).unwrap();
        let plan = r.build(&Base).unwrap();
        let chain = &plan.chains[&points::LOCALE_FIND.base];
        if native {
            assert!(chain.before.is_empty());
            assert_eq!(chain.implement.as_ref().unwrap().feature, "engine-leaves");
            assert_eq!(
                plan.locale,
                ["locale source ui-strings:ours (served by engine-leaves)"]
            );
        } else {
            assert_eq!(chain.before.len(), 1);
            assert_eq!(
                (chain.before[0].feature, chain.before[0].label),
                ("locale", "sources")
            );
            assert!(chain.implement.is_none());
            assert_eq!(
                plan.locale,
                ["locale source ui-strings:ours (served by the locale bridge)"]
            );
        }
    }
}

/// The order features are added in does not matter, and no sources means
/// no bridge.
#[test]
fn the_bridge_is_decided_after_every_feature_declared() {
    let mut r = Registry::new(Switches::parse("impl.engine=off").unwrap());
    r.add(&hooks::leaves::EngineLeaves).unwrap();
    r.add(&from_fn("ui-strings", strings)).unwrap();
    assert_eq!(r.build(&Base).unwrap().chains.len(), 1);
    let mut r = Registry::new(Switches::parse("impl.engine=off").unwrap());
    r.add(&hooks::leaves::EngineLeaves).unwrap();
    assert!(r.build(&Base).unwrap().chains.is_empty());
}

#[test]
fn two_implementations_are_refused_naming_both() {
    let mut r = Registry::new(Switches::defaults().with("impl.engine", true));
    r.add(&hooks::leaves::EngineLeaves).unwrap();
    r.add(&from_fn("my-locale", |b| {
        b.raw()
            .implement(&points::LOCALE_FIND, "mine", |_, _, _| unreachable!());
        Ok(())
    }))
    .unwrap();
    let Err(c) = r.build(&Base) else {
        panic!("built")
    };
    assert_eq!(
        c,
        [Conflict::TwoImplementations {
            point: "LOCALE_FIND",
            addr: 0x001a_02d0,
            a: "engine-leaves",
            b: "my-locale"
        }]
    );
    assert!(c[0].to_string().contains("engine-leaves and my-locale"));
}

#[test]
fn unordered_mutating_hooks_are_refused_and_an_order_resolves_them() {
    let build = |order_b: bool| {
        let mut r = Registry::new(Switches::defaults());
        r.add(&from_fn("a", |b| {
            noop_before(b, &points::AI_SQUADS_ALLOCATE);
            Ok(())
        }))
        .unwrap();
        r.add(&from_fn("b", move |b| {
            let h = b
                .raw()
                .before(&points::AI_SQUADS_ALLOCATE, "b", |_| Ok(Flow::Continue));
            if order_b {
                h.after_feature("a");
            }
            Ok(())
        }))
        .unwrap();
        r.build(&Base)
    };
    let Err(c) = build(false) else {
        panic!("built")
    };
    assert!(matches!(
        c[..],
        [Conflict::Unordered {
            kind: Kind::Before,
            a: "a",
            b: "b",
            ..
        }]
    ));
    let plan = build(true).unwrap();
    let ids: Vec<_> = plan.chains[&points::AI_SQUADS_ALLOCATE.base]
        .before
        .iter()
        .map(|h| h.feature)
        .collect();
    assert_eq!(ids, ["a", "b"]);
}

#[test]
fn order_classes_and_after_feature_sort_the_chain() {
    let mut r = Registry::new(Switches::defaults());
    for (id, first, after) in [
        ("z", true, None),
        ("m", false, Some("y")),
        ("y", false, None),
    ] {
        r.add(&from_fn(id, move |b| {
            let h = b.raw().observe_after(&points::AI_SQUADS_ALLOCATE, "o", |_| {});
            let h = if first { h.first() } else { h };
            if let Some(a) = after {
                h.after_feature(a);
            }
            Ok(())
        }))
        .unwrap();
    }
    let plan = r.build(&Base).unwrap();
    let ids: Vec<_> = plan.chains[&points::AI_SQUADS_ALLOCATE.base]
        .observe_after
        .iter()
        .map(|h| h.feature)
        .collect();
    assert_eq!(ids, ["z", "y", "m"]);
}

#[test]
fn a_cycle_is_refused() {
    let mut r = Registry::new(Switches::defaults());
    for (id, after) in [("a", "b"), ("b", "a")] {
        r.add(&from_fn(id, move |b| {
            b.raw()
                .observe_after(&points::AI_SQUADS_ALLOCATE, "o", |_| {})
                .after_feature(after);
            Ok(())
        }))
        .unwrap();
    }
    let Err(c) = r.build(&Base) else {
        panic!("built")
    };
    assert!(matches!(&c[..], [Conflict::Cycle { features, .. }] if features.len() == 2));
}

#[test]
fn a_before_on_an_opaque_point_is_refused() {
    let mut r = Registry::new(Switches::defaults());
    r.add(&from_fn("x", |b| {
        noop_before(b, &points::PLAYER_KILLED);
        Ok(())
    }))
    .unwrap();
    assert_eq!(
        r.build(&Base).err().unwrap(),
        [Conflict::BeforeOnOpaque {
            point: "PLAYER_KILLED",
            feature: "x"
        }]
    );
}

static ALIAS: Point = Point::new(
    "TICK_AGAIN",
    0x0020_0930,
    Sig::Opaque,
    "docs/hooking/hooks/feature-engine.md",
);

#[test]
fn one_address_with_two_names_is_refused() {
    let mut r = Registry::new(Switches::defaults());
    r.add(&from_fn("x", |b| {
        b.raw().observe_after(&points::AI_SQUADS_ALLOCATE, "t", |_| {});
        b.raw().observe_after(&ALIAS, "t", |_| {});
        Ok(())
    }))
    .unwrap();
    assert!(matches!(
        r.build(&Base).err().unwrap()[..],
        [Conflict::TwoNames {
            a: "AI_SQUADS_ALLOCATE",
            b: "TICK_AGAIN",
            ..
        }]
    ));
}

/// A second copy of AI_SQUADS_ALLOCATE, as a `const` inlined into another crate is:
/// the same point at a different address in memory.
static TICK_COPY: Point = Point::new(
    "AI_SQUADS_ALLOCATE",
    0x0020_0930,
    Sig::Opaque,
    "docs/retail/engine-map/README.md",
);

#[test]
fn copies_of_one_point_share_its_chain() {
    let mut r = Registry::new(Switches::defaults());
    r.add(&from_fn("x", |b| {
        b.raw().observe_after(&points::AI_SQUADS_ALLOCATE, "t", |_| {});
        b.raw().observe_after(&TICK_COPY, "u", |_| {});
        Ok(())
    }))
    .unwrap();
    let plan = r.build(&Base).unwrap();
    assert_eq!(plan.chains[&points::AI_SQUADS_ALLOCATE.base].observe_after.len(), 2);
}

#[test]
fn duplicate_ids_are_refused() {
    let mut r = Registry::new(Switches::defaults());
    r.add(&from_fn("x", |_| Ok(()))).unwrap();
    r.add(&from_fn("x", |_| Ok(()))).unwrap();
    assert_eq!(
        r.build(&Base).err().unwrap(),
        [Conflict::DuplicateFeature("x")]
    );
}

/// A feature with no switch, for [`a_feature_that_is_always_on_refuses_its_switch`].
struct Always;

impl hooks::Feature for Always {
    fn manifest(&self) -> hooks::Manifest {
        hooks::Manifest::new("always", "a part of the game")
            .doc("docs/x.md")
            .always_on()
    }
    fn build(&self, b: &mut hooks::Builder) -> Result<(), BuildError> {
        b.raw().observe_after(&points::AI_SQUADS_ALLOCATE, "t", |_| {});
        Ok(())
    }
}

#[test]
fn a_feature_that_is_always_on_refuses_its_switch() {
    let mut r = Registry::new(Switches::defaults());
    assert_eq!(r.add(&Always), Ok(true));
    for spec in ["-always", "always=off"] {
        let mut r = Registry::new(Switches::parse(spec).unwrap());
        let e = r.add(&Always).unwrap_err();
        assert!(e.0.contains("always has no switch"), "{spec}: {e}");
        assert!(e.0.contains("docs/x.md"), "{spec}: {e}");
    }
    let mut r = Registry::new(Switches::parse("always=on").unwrap());
    assert_eq!(r.add(&Always), Ok(true), "on is what it is anyway");
}

#[test]
fn switched_off_and_failed_features_declare_nothing() {
    let mut r = Registry::new(Switches::parse("-quiet").unwrap());
    assert_eq!(
        r.add(&from_fn("quiet", |b| {
            b.raw().observe_after(&points::AI_SQUADS_ALLOCATE, "t", |_| {});
            Ok(())
        })),
        Ok(false)
    );
    assert!(
        r.add(&from_fn("broken", |b| {
            b.raw().observe_after(&points::AI_SQUADS_ALLOCATE, "t", |_| {});
            Err(BuildError("no config".into()))
        }))
        .is_err()
    );
    let plan = r.build(&Base).unwrap();
    assert!(plan.chains.is_empty());
    assert!(!plan.is_on("quiet") && !plan.is_on("broken"));
    assert!(
        plan.text()
            .contains("feature broken: off (build: no config)")
    );
}

#[test]
fn a_missing_point_turns_its_feature_off_or_drops_an_optional_hook() {
    let mut r = Registry::new(Switches::defaults());
    r.add(&from_fn("telemetry", |b| {
        b.game().on_start("start", |_| {});
        b.raw().observe_before(&points::WEAPON_FIRE, "fire", |_| {});
        Ok(())
    }))
    .unwrap();
    r.add(&from_fn("needs-tick", |b| {
        b.raw().observe_after(&points::AI_SQUADS_ALLOCATE, "t", |_| {});
        b.game().on_start("start", |_| {});
        Ok(())
    }))
    .unwrap();
    // This image has activation only.
    let plan = r
        .build(&Remap::new(&[(&points::GAME_ACTIVATE, 0x40_2000)]))
        .unwrap();
    assert!(plan.is_on("telemetry"));
    assert!(!plan.is_on("needs-tick"));
    let ids: Vec<_> = plan.chains[&0x40_2000]
        .observe_after
        .iter()
        .map(|h| h.feature)
        .collect();
    assert_eq!(ids, ["telemetry"]);
    assert!(
        plan.notes
            .iter()
            .any(|n| n.contains("fire dropped: WEAPON_FIRE"))
    );
    assert!(
        plan.notes
            .iter()
            .any(|n| n.contains("needs-tick: off: AI_SQUADS_ALLOCATE"))
    );
}

#[test]
fn guest_alloc_hands_out_arena_pages() {
    let mut r = Registry::new(Switches::defaults());
    let got = std::sync::Mutex::new(Vec::new());
    r.add(&from_fn("a", |b| {
        got.lock()
            .unwrap()
            .push(b.guest_alloc(0x10, runtime::guest::Permissions::RW)?);
        got.lock()
            .unwrap()
            .push(b.guest_alloc(0x2000, runtime::guest::Permissions::RW)?);
        Ok(())
    }))
    .unwrap();
    let plan = r.build(&Base).unwrap();
    let got = got.into_inner().unwrap();
    assert_eq!(
        got,
        [
            hooks::arena::ARENA_START,
            hooks::arena::ARENA_START + 0x1000
        ]
    );
    assert_eq!(plan.allocs.len(), 2);
}

/// Small requests of several features, their entries and the return
/// shadows pack into shared pages, one protection per page, each page
/// mapped once.
#[test]
fn small_allocations_entries_and_shadows_share_pages() {
    use hooks::arena::{ALIGN, ARENA_START, PAGE};
    use runtime::guest::Permissions;
    let mut r = Registry::new(Switches::defaults());
    let got = std::sync::Mutex::new(Vec::new());
    for id in ["a", "b"] {
        r.add(&from_fn(id, |b| {
            let mut got = got.lock().unwrap();
            got.push(b.guest_alloc(8, Permissions::RW)?);
            got.push(b.entry("e", |_| unreachable!())?);
            got.push(b.entry("f", |_| unreachable!())?);
            b.raw().observe_after(&points::AI_SQUADS_ALLOCATE, "t", |_| {});
            Ok(())
        }))
        .unwrap();
    }
    r.add(&from_fn("c", |b| {
        b.game().on_end("e", |_| {});
        Ok(())
    }))
    .unwrap();
    let plan = r.build(&Base).unwrap();
    let got = got.into_inner().unwrap();
    let (rw, rx) = (ARENA_START, ARENA_START + PAGE);
    assert_eq!(
        got,
        [
            rw,
            rx,
            rx + hooks::ENTRY_STRIDE,
            rw + ALIGN,
            rx + 2 * hooks::ENTRY_STRIDE,
            rx + 3 * hooks::ENTRY_STRIDE,
        ]
    );
    // GAME_END and AI_SQUADS_ALLOCATE share one shadow page in address order.
    let shadow_page = ARENA_START + 2 * PAGE;
    let allocate = plan.chains[&points::AI_SQUADS_ALLOCATE.base].shadow.unwrap();
    let end = plan.chains[&points::GAME_END.base].shadow.unwrap();
    assert_eq!((end, allocate), (shadow_page, shadow_page + hooks::arena::SHADOW_STRIDE));
    let pages: Vec<_> = plan
        .mappings(|_| true)
        .into_iter()
        .map(|m| (m.addr, m.len, m.perms))
        .collect();
    assert_eq!(
        pages,
        [
            (rw, PAGE, Permissions::RW),
            (rx, PAGE, Permissions::RX),
            (shadow_page, PAGE, Permissions::RX),
        ]
    );
    assert_eq!(plan.arena_used(), 3 * PAGE);
    // A page whose only user is left out is not mapped; a shared one is.
    assert_eq!(plan.mappings(|a| a.feature != "a").len(), 3);
    assert_eq!(plan.mappings(|a| a.feature == "(plan)").len(), 1);
}

/// No room for a return shadow refuses the plan, naming every point left
/// without one in one conflict.
#[test]
fn a_full_arena_refuses_the_plan_naming_the_points() {
    use hooks::arena::ARENA_SIZE;
    let mut r = Registry::new(Switches::defaults());
    r.add(&from_fn("big", |b| {
        b.guest_alloc(ARENA_SIZE, runtime::guest::Permissions::RW)?;
        b.raw().observe_after(&points::AI_SQUADS_ALLOCATE, "t", |_| {});
        b.game().on_end("e", |_| {});
        Ok(())
    }))
    .unwrap();
    let c = r.build(&Base).err().unwrap();
    assert_eq!(
        c,
        [Conflict::ArenaFull {
            points: vec!["GAME_END", "AI_SQUADS_ALLOCATE"],
            used: ARENA_SIZE,
            size: ARENA_SIZE,
        }]
    );
    assert_eq!(
        c[0].to_string(),
        "guest arena full (0x34f000 of 0x34f000 bytes used): no return shadow for 2 hooked points: GAME_END, AI_SQUADS_ALLOCATE"
    );
}

/// A feature's request that does not fit is its build error, naming it.
#[test]
fn a_request_past_the_arena_names_the_feature() {
    use hooks::arena::ARENA_SIZE;
    let mut r = Registry::new(Switches::defaults());
    r.add(&from_fn("big", |b| {
        b.guest_alloc(ARENA_SIZE - 0x1000, runtime::guest::Permissions::RW)?;
        b.guest_alloc(8, runtime::guest::Permissions::RW)?;
        Ok(())
    }))
    .unwrap();
    let e = r
        .add(&from_fn("late", |b| {
            b.guest_alloc(8, runtime::guest::Permissions::RX)?;
            Ok(())
        }))
        .unwrap_err();
    assert_eq!(
        e.0,
        "guest arena full: late asked for 0x8 bytes with 0x0 of the arena's 0x34f000 left (hooks::arena)"
    );
}

/// `render-timing` is off unless switched on, and on it observes each
/// render stage on both sides with no conflict.
#[test]
fn render_timing_is_off_by_default_and_observes_every_stage() {
    use render_bridge::render_timing::RenderTiming;
    let mut r = Registry::new(Switches::defaults());
    assert!(!r.add(&RenderTiming::new()).unwrap());
    let text = r.build(&hooks::Base).unwrap().text();
    assert_eq!(text, "feature render-timing: off (switched off)\n");

    let mut r = Registry::new(Switches::parse("render-timing").unwrap());
    assert!(r.add(&RenderTiming::new()).unwrap());
    let plan = r.build(&hooks::Base).unwrap();
    assert_eq!(plan.chains.len(), 2);
    for point in [&points::RENDER_FRAME, &points::RENDER_GAME_VIEWS] {
        assert!(plan.chains[&point.base].shadow.is_some());
    }
    use hooks::render_rows::At;
    let places = plan.render_rows.iter().map(|row| row.at).collect::<Vec<_>>();
    assert_eq!(places, [At::Start, At::View, At::ViewEnd, At::End]);
}

/// The replaced list (docs/recompiler/emit/lift-pruning.md, "The replaced list").
mod replaced {
    use std::collections::BTreeSet;

    use guest_layout::points::{self, Point};
    use hooks::{Base, Flow, Plan, Registry, Remap, Switches, from_fn, replaced_in_every};

    fn port(b: &mut hooks::Builder, p: &'static Point) {
        b.raw()
            .implement(p, "port", |_, _, _| unreachable!("never run"))
            .replaces_guest();
    }

    fn entries(ps: &[&'static Point]) -> BTreeSet<u32> {
        ps.iter().map(|p| p.base).collect()
    }

    fn names(plan: &Plan, ps: &[&'static Point]) -> Vec<&'static str> {
        plan.replaced(&entries(ps)).values().map(|p| p.name).collect()
    }

    static ALL: [&Point; 4] = [
        &points::CONTROLS_ROW_TEXT,
        &points::CONTROLS_ROW_CHOSEN,
        &points::ITEM_TEXT,
        &points::TEXT_SET,
    ];

    #[test]
    fn only_a_marked_implementation_replaces_its_entry() {
        let mut r = Registry::new(Switches::defaults());
        // Marked, with a refusing `before` and a wrapper around it: they
        // wrap the port, not the guest body.
        r.add(&from_fn("port", |b| {
            port(b, &points::CONTROLS_ROW_TEXT);
            Ok(())
        }))
        .unwrap();
        r.add(&from_fn("rows", |b| {
            b.raw()
                .before(&points::CONTROLS_ROW_TEXT, "refuses", |_| Ok(Flow::Continue));
            b.raw().after(&points::CONTROLS_ROW_TEXT, "done", |_| Ok(()));
            Ok(())
        }))
        .unwrap();
        // A refusing arm alone: the body runs when it refuses.
        r.add(&from_fn("refusing", |b| {
            b.raw()
                .before(&points::CONTROLS_ROW_CHOSEN, "model", |_| Ok(Flow::Continue));
            Ok(())
        }))
        .unwrap();
        // A compare arm: the body runs and the result is checked after it.
        r.add(&from_fn("compare", |b| {
            b.raw().before(&points::ITEM_TEXT, "sample", |_| Ok(Flow::Continue));
            b.raw().after(&points::ITEM_TEXT, "check", |_| Ok(()));
            Ok(())
        }))
        .unwrap();
        // An implementation that is not marked: kept, the default is safe.
        r.add(&from_fn("unmarked", |b| {
            b.raw()
                .implement(&points::TEXT_SET, "port", |_, _, _| unreachable!("never run"));
            Ok(())
        }))
        .unwrap();
        let plan = r.build(&Base).unwrap();
        assert_eq!(names(&plan, &ALL), ["CONTROLS_ROW_TEXT"]);
        // Not a function entry the analyser found: kept.
        assert!(plan.replaced(&entries(&ALL[1..])).is_empty());
    }

    #[test]
    fn observers_alone_keep_the_body() {
        let mut r = Registry::new(Switches::defaults());
        r.add(&from_fn("wrap", |b| {
            b.raw()
                .observe_before(&points::CONTROLS_ROW_TEXT, "seen", |_| {});
            b.raw()
                .observe_after(&points::CONTROLS_ROW_TEXT, "seen after", |_| {});
            Ok(())
        }))
        .unwrap();
        let plan = r.build(&Base).unwrap();
        assert!(names(&plan, &ALL).is_empty());
    }

    #[test]
    fn a_marked_implementation_that_resumes_generated_code_is_kept() {
        static SITES: [u32; 1] = [0x002c_8600];
        let mut r = Registry::new(Switches::defaults());
        r.add(&from_fn("port", |b| {
            b.raw()
                .implement(&points::CONTROLS_ROW_TEXT, "port", |_, _, _| unreachable!("never run"))
                .replaces_guest()
                .generated_resumes(&SITES);
            Ok(())
        }))
        .unwrap();
        let plan = r.build(&Base).unwrap();
        assert!(names(&plan, &ALL).is_empty());
    }

    #[test]
    fn the_mark_on_anything_but_an_implementation_refuses_the_feature() {
        let mut r = Registry::new(Switches::defaults());
        let err = r
            .add(&from_fn("bad", |b| {
                b.raw()
                    .before(&points::CONTROLS_ROW_TEXT, "model", |_| Ok(Flow::Continue))
                    .replaces_guest();
                Ok(())
            }))
            .unwrap_err();
        assert!(err.0.contains("replaces_guest"), "{err}");
        let plan = r.build(&Base).unwrap();
        assert!(plan.chains.is_empty(), "a refused feature contributes nothing");
        assert!(!plan.is_on("bad"));
    }

    #[test]
    fn a_switch_that_turns_the_feature_off_removes_its_entry() {
        let build = |switches: &str| {
            let mut r = Registry::new(Switches::parse(switches).unwrap());
            r.add(&from_fn("port", |b| {
                port(b, &points::CONTROLS_ROW_TEXT);
                Ok(())
            }))
            .unwrap();
            r.build(&Base).unwrap()
        };
        assert_eq!(names(&build(""), &ALL), ["CONTROLS_ROW_TEXT"]);
        assert!(names(&build("-port"), &ALL).is_empty());
    }

    #[test]
    fn an_entry_replaced_in_one_profile_and_not_another_stays() {
        let profile = |both: bool| {
            let mut r = Registry::new(Switches::defaults());
            r.add(&from_fn("port", move |b| {
                port(b, &points::CONTROLS_ROW_TEXT);
                if both {
                    port(b, &points::CONTROLS_ROW_CHOSEN);
                }
                Ok(())
            }))
            .unwrap();
            r.build(&Base).unwrap()
        };
        let (window, host) = (profile(true), profile(false));
        assert_eq!(names(&window, &ALL), ["CONTROLS_ROW_TEXT", "CONTROLS_ROW_CHOSEN"]);
        let every: Vec<_> = replaced_in_every([&window, &host], &entries(&ALL))
            .values()
            .map(|p| p.name)
            .collect();
        assert_eq!(every, ["CONTROLS_ROW_TEXT"]);
        assert!(replaced_in_every([] as [&Plan; 0], &entries(&ALL)).is_empty());
    }

    #[test]
    fn guest_declarations_keep_overloads_and_fold_repeated_addresses() {
        let mut r = Registry::new(Switches::defaults());
        r.add(&from_fn("overloads", |b| {
            for addr in [0x1100, 0x1200, 0x1100] {
                b.calls_guest_at(addr, "read");
                b.replaces_guest_at(addr + 0x1000, "write");
            }
            Ok(())
        })).unwrap();
        let plan = r.build(&Base).unwrap();
        assert_eq!(plan.calls_by_feature, [("overloads", 0x1100), ("overloads", 0x1200)]);
        assert_eq!(plan.replaced_at.keys().copied().collect::<Vec<_>>(), [0x2100, 0x2200]);
    }

    #[test]
    fn called_guest_functions_are_in_the_plan_and_a_missing_one_turns_the_feature_off() {
        let feature = from_fn("caller", |b| {
            b.calls_guest(&points::ITEM_TEXT);
            b.calls_guest(&points::TEXT_SET);
            b.calls_guest(&points::ITEM_TEXT);
            Ok(())
        });
        let mut r = Registry::new(Switches::defaults());
        r.add(&feature).unwrap();
        let plan = r.build(&Base).unwrap();
        assert_eq!(
            plan.calls_guest.keys().copied().collect::<Vec<_>>(),
            [points::ITEM_TEXT.base, points::TEXT_SET.base]
        );

        let mut r = Registry::new(Switches::parse("-caller").unwrap());
        r.add(&feature).unwrap();
        assert!(r.build(&Base).unwrap().calls_guest.is_empty());

        let mut r = Registry::new(Switches::defaults());
        r.add(&feature).unwrap();
        let plan = r
            .build(&Remap::new(&[(&points::ITEM_TEXT, 0x1000)]))
            .unwrap();
        assert!(!plan.is_on("caller"));
        assert!(plan.calls_guest.is_empty());
    }
}

/// A game's plan with features `a` and `b` asking for the given lengths.
fn alloc_plan(pins: Option<Vec<hooks::arena::Pin>>, a: &[u32], b: &[u32]) -> hooks::Plan {
    const RW: runtime::guest::Permissions = runtime::guest::Permissions::RW;
    let mut r = Registry::new(Switches::defaults());
    if let Some(pins) = pins {
        r.pin_layout(pins);
    }
    for (id, lens) in [("a", a.to_vec()), ("b", b.to_vec())] {
        r.add(&from_fn(id, move |bld| {
            for &len in &lens {
                bld.guest_alloc(len, RW)?;
            }
            Ok(())
        }))
        .unwrap();
    }
    r.build(&Base).unwrap()
}

#[test]
fn a_pinned_layout_places_each_feature_where_the_game_did() {
    let game = alloc_plan(None, &[0x10, 0x3000], &[0x20, 0x20]);
    let table = game.alloc_table();
    // The rig's features ask in the same order: same addresses.
    let rig = alloc_plan(Some(table.clone()), &[0x10, 0x3000], &[0x20, 0x20]);
    assert_eq!(rig.allocs, game.allocs);
    assert!(hooks::arena::pin_differences(&table, &rig.allocs).is_empty());
    // A feature that asks for something more no longer moves the others:
    // b keeps its addresses.
    let moved = alloc_plan(Some(table.clone()), &[0x10, 0x3000, 0x5000], &[0x20, 0x20]);
    let b = |p: &hooks::Plan| p.allocs.iter().filter(|x| x.feature == "b").map(|x| x.addr).collect::<Vec<_>>();
    assert_eq!(b(&moved), b(&game));
}

#[test]
fn a_pinned_layout_names_missing_and_unrecorded_allocations() {
    let table = alloc_plan(None, &[0x10, 0x3000], &[0x20]).alloc_table();
    let lacks = alloc_plan(Some(table.clone()), &[0x10], &[0x20]);
    let diff = hooks::arena::pin_differences(&table, &lacks.allocs);
    assert_eq!(diff.len(), 1, "{diff:?}");
    assert!(diff[0].contains("feature a lacks an allocation (0x3000 bytes"), "{diff:?}");

    // One the record lacks is placed past every recorded page.
    let extra = alloc_plan(Some(table.clone()), &[0x10, 0x3000], &[0x20, 0x40]);
    let diff = hooks::arena::pin_differences(&table, &extra.allocs);
    assert_eq!(diff.len(), 1, "{diff:?}");
    assert!(diff[0].contains("feature b has an allocation (0x40 bytes"), "{diff:?}");
    let top = table.iter().map(|p| p.addr + p.len).max().unwrap();
    let new = extra.allocs.iter().find(|x| x.feature == "b" && x.len == 0x40).unwrap();
    assert!(new.addr >= top, "{:#x} under {top:#x}", new.addr);

    // A resized one is both: the recorded one lacked, the new one placed.
    let resized = alloc_plan(Some(table.clone()), &[0x10, 0x4000], &[0x20]);
    let diff = hooks::arena::pin_differences(&table, &resized.allocs);
    assert_eq!(diff.len(), 2, "{diff:?}");
}
