use super::*;

const AREA: Area = Area::new(0.0, 0.0, 1600.0, 900.0);

fn everything(_: Panel) -> bool {
    true
}

/// The World in front, the Inspector beside it, the drawer on Problems.
fn fronts(region: Region) -> Option<Panel> {
    match region {
        Region::Library => Some(Panel::Library),
        Region::Main => Some(Panel::World),
        Region::Side => Some(Panel::Bench),
        Region::Drawer => Some(Panel::Problems),
    }
}

fn no_drawer(region: Region) -> Option<Panel> {
    if region == Region::Drawer { None } else { fronts(region) }
}

fn place(dock: &Dock, front: &dyn Fn(Region) -> Option<Panel>) -> Placed {
    dock.place(AREA, &everything, front, 0.75, 300.0, 0.0)
}

fn leaf(placed: &Placed, region: Region) -> &Leaf {
    placed.leaves.iter().find(|l| l.region == region).expect("the region shows")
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
fn every_panel_sits_in_one_region() {
    let mut all: Vec<Panel> = Region::ALL.into_iter().flat_map(|r| r.panels().iter().copied()).collect();
    all.sort();
    assert_eq!(all, Panel::ALL.to_vec());
    for r in Region::ALL {
        assert!(r.panels().iter().all(|p| p.region() == r), "{}", r.id());
    }
    assert_eq!(Panel::Bench.region(), Region::Side);
    assert_eq!(Panel::Library.region(), Region::Library, "the tag library has a region of its own");
    assert_eq!(Panel::Review.region(), Region::Drawer, "Review is one of the drawer's five");
    assert_eq!(Panel::parse("imports"), None, "Imports is a page of the strip, not a panel");
}

#[test]
fn the_main_region_never_hides() {
    assert!(!Panel::World.closable() && !Panel::Library.closable());
    assert!(Panel::Bench.closable() && Panel::Outliner.closable() && Panel::Console.closable());
}

#[test]
fn the_default_is_main_beside_the_side_panel_over_the_drawer() {
    let placed = place(&Dock::default(), &fronts);
    let (main, side, drawer) = (leaf(&placed, Region::Main), leaf(&placed, Region::Side), leaf(&placed, Region::Drawer));
    assert_eq!(main.active, Panel::World);
    assert_eq!(side.active, Panel::Bench);
    assert_eq!(drawer.panels, [Panel::Problems], "the drawer holds its front panel only");
    assert!(main.rect.x < side.rect.x, "the side panel at the right");
    assert_eq!(main.rect.w + GAP + side.rect.w, AREA.w);
    assert_eq!(drawer.rect.w, AREA.w, "the drawer runs under both");
    assert_eq!(drawer.rect.h, 300.0);
    assert!(main.rect.y + main.rect.h < drawer.rect.y);
    assert_eq!(placed.dividers.len(), 2);
    assert_eq!(placed.leaves.len(), 3, "three regions, no float");
}

#[test]
fn the_drawer_shows_only_when_a_panel_is_named() {
    let placed = place(&Dock::default(), &no_drawer);
    assert!(placed.leaves.iter().all(|l| l.region != Region::Drawer));
    assert_eq!(leaf(&placed, Region::Main).rect.h, AREA.h);
    assert!(placed.dividers.iter().all(|d| d.cut == Cut::Side));
}

#[test]
fn the_side_panel_moves_to_the_left_and_back() {
    let mut dock = Dock::default();
    dock.mirror_main();
    assert_eq!(dock.side, Side::Left);
    let placed = place(&dock, &no_drawer);
    assert!(leaf(&placed, Region::Side).rect.x < leaf(&placed, Region::Main).rect.x);
    assert_eq!(leaf(&placed, Region::Side).rect.x, AREA.x);
    dock.mirror_main();
    assert_eq!(dock, Dock::default());
}

#[test]
fn a_hidden_side_panel_gives_its_room_to_the_main_region_and_comes_back() {
    let mut dock = Dock { side_hidden: true, ..Dock::default() };
    let placed = place(&dock, &no_drawer);
    assert!(placed.leaves.iter().all(|l| l.region != Region::Side));
    assert_eq!(leaf(&placed, Region::Main).rect, AREA);
    assert!(placed.dividers.is_empty());
    dock.side_hidden = false;
    assert!(place(&dock, &no_drawer).leaves.iter().any(|l| l.region == Region::Side));
}

#[test]
fn a_region_with_nothing_to_show_gives_its_room_away() {
    let dock = Dock::default();
    let placed = dock.place(AREA, &|p| p.region() != Region::Main, &no_drawer, 0.75, 300.0, 0.0);
    assert_eq!(leaf(&placed, Region::Side).rect, AREA);
    // A main region whose only panel cannot show takes no room.
    let placed = dock.place(AREA, &|p| p != Panel::World, &no_drawer, 0.75, 300.0, 0.0);
    assert!(placed.leaves.iter().all(|l| l.region != Region::Main));
}

#[test]
fn a_dragged_side_width_holds_within_bounds_until_it_follows_the_window() {
    let mut dock = Dock::default();
    let auto = leaf(&place(&dock, &no_drawer), Region::Side).rect.w;
    assert_eq!(auto, ((AREA.w - GAP) * 0.25).round());
    dock.set_side_width(500.0);
    assert_eq!(leaf(&place(&dock, &no_drawer), Region::Side).rect.w, 500.0);
    dock.set_side_width(5000.0);
    assert_eq!(leaf(&place(&dock, &no_drawer), Region::Side).rect.w, AREA.w - GAP - SIDE_MIN);
    dock.set_side_width(f32::NAN);
    assert_eq!(dock.side_width, Some(5000.0), "a width that is not one changes nothing");
    dock.follow_window();
    assert_eq!(leaf(&place(&dock, &no_drawer), Region::Side).rect.w, auto);
}

#[test]
fn a_saved_layout_restores_as_it_was() {
    let dock = Dock { side: Side::Left, side_hidden: true, side_width: Some(410.0) };
    assert_eq!(Dock::restore(&dock.snapshot()), dock);
    assert_eq!(Dock::restore(&Dock::default().snapshot()), Dock::default());
}

#[test]
fn a_layout_kept_before_the_regions_were_fixed_gives_the_default() {
    // A tree of splits with a floating panel, as the session kept it.
    let old = json!({
        "root": {
            "axis": "down", "ratio": 0.64, "auto": "drawer", "pinned": false,
            "a": {"axis": "across", "ratio": 0.3, "auto": null, "pinned": true,
                  "a": {"tabs": ["library", "world"], "active": "library"},
                  "b": {"tabs": ["inspector", "outliner"], "active": "inspector"}},
            "b": {"tabs": ["imports"], "active": "imports"}
        },
        "floats": [{"panel": "geometry", "rect": [30.0, 40.0, 320.0, 480.0]}],
        "closed": ["console", "world"]
    });
    assert_eq!(Dock::restore(&old), Dock::default());
    for junk in [json!(null), json!(7), json!({"side": "middle"}), json!({"side": 3})] {
        assert_eq!(Dock::restore(&junk), Dock::default(), "{junk}");
    }
    let bad_width = Dock::restore(&json!({"side": "left", "side_width": -4.0}));
    assert_eq!(bad_width, Dock { side: Side::Left, ..Dock::default() });
}

/// The Review panel is a tab of the drawer: under the page and the side
/// panel, never over a column of either.
#[test]
fn the_review_panel_sits_in_the_drawer_under_the_page() {
    assert_eq!(Panel::Review.region(), Region::Drawer);
    assert_eq!(Panel::Review.drawer(), Some(Drawer::Review));
    assert_eq!(Panel::of_drawer(Drawer::Review), Panel::Review);
    let review = |region: Region| if region == Region::Drawer { Some(Panel::Review) } else { fronts(region) };
    let placed = place(&Dock::default(), &review);
    let drawer = leaf(&placed, Region::Drawer);
    assert_eq!(drawer.active, Panel::Review);
    for page in [leaf(&placed, Region::Main), leaf(&placed, Region::Side)] {
        let (a, b) = (drawer.rect, page.rect);
        let across = a.x < b.x + b.w && b.x < a.x + a.w;
        let down = a.y < b.y + b.h && b.y < a.y + a.h;
        assert!(!(across && down), "the Review panel {a:?} covers {b:?}");
    }
}

#[test]
fn the_library_takes_the_left_edge_above_the_drawer_and_the_page_keeps_the_rest() {
    let dock = Dock::default();
    let placed = dock.place(AREA, &everything, &fronts, 0.75, 300.0, 280.0);
    let (lib, main, drawer) = (leaf(&placed, Region::Library), leaf(&placed, Region::Main), leaf(&placed, Region::Drawer));
    assert_eq!((lib.rect.x, lib.rect.w, lib.active), (AREA.x, 280.0, Panel::Library));
    assert!(lib.rect.y + lib.rect.h < drawer.rect.y, "the drawer runs under the sidebar");
    assert_eq!(drawer.rect.w, AREA.w);
    assert!(main.rect.x >= lib.rect.x + lib.rect.w + GAP);
    assert!(placed.dividers.iter().any(|d| d.cut == Cut::Library));
    // Folded to its strip it has no divider.
    let strip = dock.place(AREA, &everything, &fronts, 0.75, 300.0, crate::app::frame::LibraryState::STRIP);
    assert!(strip.dividers.iter().all(|d| d.cut != Cut::Library));
}
