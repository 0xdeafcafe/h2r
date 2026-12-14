use su    let only_world = |p: Panel| p == Panel::World;
    let placed = dock.place(AREA, &only_world, &follow);
    assert_eq!(placed.leaves.len(), 1);er::*;

const AREA: Area = Area::new(0.0, 0.0, 1600.0, 900.0);

fn everything(_: Panel) -> bool {
    true
}

fn follow(kind: Auto, _: Area) -> f32 {
    match kind {
        Auto::Main(_) => 0.75,
        Auto::Drawer => 0.64,
    }
}

fn leaf_of(placed: &Placed, panel: Panel) -> &Leaf {
    placed.leaves.iter().find(|l| l.panels.contains(&panel)).expect("the panel shows")
}

#[test]
fn every_panel_is_in_each_preset_once() {
    for preset in Preset::ALL {
        let dock = Dock::preset(preset);
        let mut docked = dock.docked();
        docked.sort();
        assert_eq!(docked, Panel::ALL.to_vec(), "{}", preset.id());
        assert!(dock.floats.is_empty());
    }
}

#[test]
fn panel_ids_read_back() {
    for p in Panel::ALL {
        assert_eq!(Panel::parse(p.id()), Some(p), "{}", p.label());
        assert!(!p.label().is_empty());
    }
    assert_eq!(Panel::parse("Outliner"), Some(Panel::Outliner));
    assert_eq!(Panel::parse("nope"), None);
}

#[test]
fn tags_moves_into_the_outliners_dock_and_sits_beside_it() {
    let mut dock = Dock::preset(Preset::Default);
    // Tags starts as a tab of the Outliner's dock.
    assert!(dock.neighbours(Panel::Outliner).contains(&Panel::Tags));
    let before = dock.place(AREA, &everything, &follow);
    assert_eq!(leaf_of(&before, Panel::Tags).rect, leaf_of(&before, Panel::Outliner).rect);

    assert!(dock.dock(Panel::Tags, Drop::Edge(Panel::Outliner, Side::Right)));
    let after = dock.place(AREA, &everything, &follow);
    let (outliner, tags) = (leaf_of(&after, Panel::Outliner), leaf_of(&after, Panel::Tags));
    assert_ne!(outliner.path, tags.path, "two places now");
    assert_eq!(tags.panels, vec![Panel::Tags]);
    assert!(tags.rect.x > outliner.rect.x, "Tags is at the Outliner's right");
    assert_eq!(tags.rect.y, outliner.rect.y);
    assert_eq!(tags.rect.h, outliner.rect.h);
    // Both stay inside the sidebar the Outliner was in.
    assert!(tags.rect.x + tags.rect.w <= AREA.w);
    assert!(outliner.rect.x > AREA.w * 0.5);
    assert!(!dock.neighbours(Panel::Outliner).contains(&Panel::Tags));
}

#[test]
fn a_panel_docks_under_a_tab_over_it_and_along_the_window() {
    let mut dock = Dock::preset(Preset::Default);
    assert!(dock.dock(Panel::Tags, Drop::Edge(Panel::Outliner, Side::Bottom)));
    let placed = dock.place(AREA, &everything, &follow);
    assert!(leaf_of(&placed, Panel::Tags).rect.y > leaf_of(&placed, Panel::Outliner).rect.y);
    assert!(dock.dock(Panel::Tags, Drop::Edge(Panel::Outliner, Side::Top)));
    let placed = dock.place(AREA, &everything, &follow);
    assert!(leaf_of(&placed, Panel::Tags).rect.y < leaf_of(&placed, Panel::Outliner).rect.y);
    assert!(dock.dock(Panel::Tags, Drop::Tab(Panel::World)));
    assert!(dock.neighbours(Panel::World).contains(&Panel::Tags));
    assert_eq!(dock.group_of(Panel::World).map(|g| g.panels[g.active]), Some(Panel::Tags));
    assert!(dock.dock(Panel::Tags, Drop::Window(Side::Left)));
    let placed = dock.place(AREA, &everything, &follow);
    let tags = leaf_of(&placed, Panel::Tags).rect;
    assert_eq!((tags.x, tags.h), (0.0, AREA.h));
    assert!(tags.w < AREA.w * 0.3);
    // Every panel is still there once.
    let mut docked = dock.docked();
    docked.sort();
    assert_eq!(docked, Panel::ALL.to_vec());
}

#[test]
fn a_panel_cannot_dock_beside_itself_or_a_floating_panel() {
    let mut dock = Dock::preset(Preset::Default);
    assert!(!dock.dock(Panel::Tags, Drop::Tab(Panel::Tags)));
    dock.float(Panel::Outliner, Area::new(10.0, 10.0, 300.0, 400.0));
    assert!(!dock.dock(Panel::Tags, Drop::Edge(Panel::Outliner, Side::Left)));
    assert_eq!(dock.docked().len(), Panel::ALL.len() - 1);
}

#[test]
fn a_panel_floats_and_docks_back() {
    let mut dock = Dock::preset(Preset::Default);
    let rect = Area::new(100.0, 120.0, 320.0, 480.0);
    dock.float(Panel::Tags, rect);
    assert!(dock.is_floating(Panel::Tags) && !dock.is_docked(Panel::Tags));
    assert_eq!(dock.floats, vec![Float { panel: Panel::Tags, rect }]);
    dock.redock(Panel::Tags);
    assert!(dock.is_docked(Panel::Tags) && !dock.is_floating(Panel::Tags));
    assert!(dock.neighbours(Panel::Outliner).contains(&Panel::Tags));
}

#[test]
fn closing_keeps_the_place_and_opening_returns_to_it() {
    let mut dock = Dock::preset(Preset::Default);
    dock.close(Panel::Environment);
    let placed = dock.place(AREA, &everything, &follow);
    assert!(!leaf_of(&placed, Panel::Outliner).panels.contains(&Panel::Environment));
    dock.open(Panel::Environment);
    let placed = dock.place(AREA, &everything, &follow);
    let leaf = leaf_of(&placed, Panel::Environment);
    assert_eq!(leaf.active, Panel::Environment);
    assert!(leaf.panels.contains(&Panel::Outliner));
}

#[test]
fn a_place_with_nothing_to_show_gives_its_room_away() {
    let dock = Dock::preset(Preset::Default);
    // The drawers start closed: the dock above fills the window.
    let placed = dock.place(AREA, &everything, &follow);
    assert_eq!(leaf_of(&placed, Panel::World).rect.h, AREA.h);
    let mut open = dock.clone();
    open.open(Panel::Console);
    let placed = open.place(AREA, &everything, &follow);
    assert!(leaf_of(&placed, Panel::World).rect.h < AREA.h);
    assert_eq!(leaf_of(&placed, Panel::Console).panels, vec![Panel::Console]);
    // A panel that cannot draw now takes no room either.
    let only_world = |p: Panel| p == Panel::World;
    let placed = dock.place(AREA, &only_world, &follow);
    assert_eq!(placed.leaves.len(), 1);
    assert_eq!(placed.leaves[0].rect, AREA);
    assert!(placed.dividers.is_empty());
}

#[test]
fn a_divider_pins_the_share_it_was_dragged_to() {
    let mut dock = Dock::preset(Preset::Default);
    let placed = dock.place(AREA, &everything, &follow);
    let main = placed.dividers.iter().find(|d| d.axis == Axis::Across).expect("the main divider").clone();
    assert!(main.auto);
    assert_eq!(leaf_of(&placed, Panel::World).rect.w, ((AREA.w - GAP) * 0.75).round());
    dock.set_ratio(&main.path, 0.5);
    let placed = dock.place(AREA, &everything, &follow);
    assert_eq!(leaf_of(&placed, Panel::World).rect.w, ((AREA.w - GAP) * 0.5).round());
    assert!(!placed.dividers.iter().find(|d| d.path == main.path).unwrap().auto);
    dock.unpin(&main.path);
    let placed = dock.place(AREA, &everything, &follow);
    assert_eq!(leaf_of(&placed, Panel::World).rect.w, ((AREA.w - GAP) * 0.75).round());
}

#[test]
fn mirroring_puts_the_viewport_on_the_right() {
    let mut dock = Dock::preset(Preset::Default);
    assert!(!dock.mirrored());
    dock.mirror_main();
    assert!(dock.mirrored());
    let placed = dock.place(AREA, &everything, &follow);
    let (world, bench) = (leaf_of(&placed, Panel::World).rect, leaf_of(&placed, Panel::Bench).rect);
    assert!(world.x > bench.x);
    // The viewport keeps its share.
    assert_eq!(world.w, ((AREA.w - GAP) * 0.75).round());
    dock.mirror_main();
    assert!(!dock.mirrored());
}

#[test]
fn the_drawer_row_opens_one_tab_of_a_group() {
    let mut dock = Dock::preset(Preset::Default);
    assert_eq!(dock.front_drawer(), None);
    dock.set_drawer(Some(Drawer::Problems));
    assert_eq!(dock.front_drawer(), Some(Drawer::Problems));
    dock.set_drawer(Some(Drawer::Jobs));
    assert_eq!(dock.front_drawer(), Some(Drawer::Jobs));
    assert!(!dock.is_open(Panel::Problems), "the tab before it closed with its group");
    dock.set_drawer(None);
    assert_eq!(dock.front_drawer(), None);
    // Drawers in separate places stay open together.
    dock.dock(Panel::Console, Drop::Edge(Panel::Jobs, Side::Left));
    dock.set_drawer(Some(Drawer::Jobs));
    dock.set_drawer(Some(Drawer::Console));
    assert!(dock.is_open(Panel::Jobs) && dock.is_open(Panel::Console));
}

#[test]
fn a_saved_layout_restores_as_it_was() {
    let mut dock = Dock::preset(Preset::Mapping);
    dock.dock(Panel::Tags, Drop::Window(Side::Right));
    dock.dock(Panel::Playtest, Drop::Edge(Panel::World, Side::Bottom));
    dock.float(Panel::Geometry, Area::new(40.0, 60.0, 360.0, 500.0));
    dock.close(Panel::Siege);
    dock.open(Panel::Problems);
    let split = dock.place(AREA, &everything, &follow).dividers[0].path.clone();
    dock.set_ratio(&split, 0.4);
    let saved = dock.snapshot();
    let back = Dock::restore(&serde_json::from_str(&saved.to_string()).unwrap());
    assert_eq!(back, dock);
    assert_eq!(back.snapshot(), saved);
}

#[test]
fn a_layout_that_cannot_be_read_gives_the_default() {
    for bad in [Value::Null, json!({}), json!({"root": 3}), json!({"root": {"tabs": []}}), json!({"root": {"axis": "up"}})] {
        assert_eq!(Dock::restore(&bad), Dock::default(), "{bad}");
    }
}

#[test]
fn a_layout_missing_panels_gets_tools_beside_the_inspector_and_drawers_below() {
    let saved = json!({"root": {
        "axis": "across", "ratio": 0.5,
        "a": {"tabs": ["world", "inspector", "inspector", "ghost"], "active": "inspector"},
        "b": {"tabs": ["outliner"]},
    }});
    let dock = Dock::restore(&saved);
    let mut docked = dock.docked();
    docked.sort();
    assert_eq!(docked, Panel::ALL.to_vec());
    assert!(!dock.neighbours(Panel::Bench).contains(&Panel::Console));
    assert!(dock.neighbours(Panel::Bench).contains(&Panel::Tags));
    assert!(dock.neighbours(Panel::Console).contains(&Panel::Jobs));
    assert!(!dock.is_open(Panel::Console), "a drawer that was never opened stays closed");
    assert!(dock.is_open(Panel::Tags));
    assert_eq!(dock.group_of(Panel::Bench).map(|g| g.panels[g.active]), Some(Panel::Bench));
}

#[test]
fn imports_stays_below_the_workspace_in_old_and_rearranged_layouts() {
    for (saved, open) in [
        (json!({"root":{"tabs":["world","inspector"]}}), false),
        (json!({"root":{"tabs":["world","inspector","imports"],"active":"imports"}}), true),
        (json!({"root":{"tabs":["world","inspector","imports"]},"closed":["imports"]}), false),
        (json!({"root":{"tabs":["world","inspector"]},"floats":[{"panel":"imports","rect":[20,40,400,300]}]}), true),
    ] {
        let mut dock = Dock::restore(&saved);
        assert_eq!(dock.is_open(Panel::Imports), open, "{saved}");
        assert!(!dock.is_floating(Panel::Imports));
        assert_eq!(dock.neighbours(Panel::Imports), vec![Panel::Imports]);
        dock.set_drawer(Some(Drawer::Imports));
        assert_eq!(dock.front_drawer(), Some(Drawer::Imports));
        let before = dock.snapshot();
        assert!(!dock.dock(Panel::Imports, Drop::Tab(Panel::Bench)));
        assert!(!dock.dock(Panel::Bench, Drop::Edge(Panel::Imports, Side::Left)));
        dock.float(Panel::Imports, AREA);
        assert_eq!(dock.snapshot(), before);
        assert!(dock.dock(Panel::Tags, Drop::Window(Side::Left)));
        let placed = dock.place(AREA, &everything, &follow);
        let imports = leaf_of(&placed, Panel::Imports).rect;
        assert_eq!((imports.x, imports.w), (AREA.x, AREA.w));
        assert!((imports.y + imports.h - AREA.h).abs() < 1.0);
        for above in [Panel::Tags, Panel::Bench] {
            let rect = leaf_of(&placed, above).rect;
            assert!(rect.y + rect.h <= imports.y);
        }
        assert_eq!(Dock::restore(&dock.snapshot()), dock);
        dock.set_drawer(Some(Drawer::Problems));
        assert!(!dock.is_open(Panel::Imports));
    }
}

#[test]
fn the_mapping_preset_has_the_outliner_and_tags_at_the_right() {
    let dock = Dock::preset(Preset::Mapping);
    let placed = dock.place(AREA, &everything, &follow);
    let (world, outliner, tags) =
        (leaf_of(&placed, Panel::World).rect, leaf_of(&placed, Panel::Outliner).rect, leaf_of(&placed, Panel::Tags).rect);
    assert!(world.w > AREA.w * 0.6);
    assert!(outliner.x > world.x && tags.x == outliner.x);
    assert!(tags.y > outliner.y);
}

#[test]
fn the_world_never_closes() {
    assert!(!Panel::World.closable());
    assert!(Panel::ALL.into_iter().filter(|p| *p != Panel::World).all(Panel::closable));
    let mut dock = Dock::preset(Preset::Default);
    dock.close(Panel::World);
    assert!(dock.is_open(Panel::World));
    assert!(!dock.closed.contains(&Panel::World));
    // Floating, it still does not close.
    dock.float(Panel::World, Area::new(10.0, 10.0, 400.0, 300.0));
    dock.close(Panel::World);
    assert!(dock.is_open(Panel::World));
    // A stale "closed" in the field still shows it.
    dock.closed.insert(Panel::World);
    assert!(dock.is_open(Panel::World));
    let placed = Dock::preset(Preset::Default).place(AREA, &everything, &follow);
    assert!(placed.leaves.iter().any(|l| l.panels.contains(&Panel::World)));
}

#[test]
fn a_stale_closed_world_in_a_kept_layout_reopens() {
    let mut snapshot = Dock::preset(Preset::Default).snapshot();
    snapshot["closed"] = json!(["world", "console"]);
    let dock = Dock::restore(&snapshot);
    assert!(dock.is_open(Panel::World));
    assert!(!dock.closed.contains(&Panel::World));
    assert!(!dock.is_open(Panel::Console));
    let only_world = |p: Panel| p == Panel::World;
    let placed = dock.place(AREA, &only_world, &follow);
    assert_eq!(placed.leaves.len(), 1);
}
