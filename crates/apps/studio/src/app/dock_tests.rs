use super::*;

const AREA: Area = Area::new(0.0, 0.0, 1600.0, 900.0);

fn everything(_: Panel) -> bool {
    true
}

/// The World in front, the Inspector beside it.
fn fronts(region: Region) -> Option<Panel> {
    match region {
        Region::Library => Some(Panel::Library),
        Region::Main => Some(Panel::World),
        Region::Side => Some(Panel::Bench),
        Region::Drawer => None,
    }
}

fn place(dock: &Dock) -> Placed {
    dock.place(AREA, &everything, &fronts, 0.75, 0.0)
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
    assert_eq!(Panel::Review.region(), Region::Drawer, "Review is one of the window's own");
    assert_eq!(Panel::parse("imports"), None, "Imports is a page of the strip, not a panel");
}

#[test]
fn the_main_region_never_hides() {
    assert!(!Panel::World.closable() && !Panel::Library.closable());
    assert!(Panel::Bench.closable() && Panel::Outliner.closable() && Panel::Console.closable());
}

#[test]
fn the_default_is_main_beside_the_side_panel_over_the_full_height() {
    let placed = place(&Dock::default());
    let (main, side) = (leaf(&placed, Region::Main), leaf(&placed, Region::Side));
    assert_eq!(main.active, Panel::World);
    assert_eq!(side.active, Panel::Bench);
    assert!(main.rect.x < side.rect.x, "the side panel at the right");
    assert_eq!(main.rect.w + GAP + side.rect.w, AREA.w);
    assert_eq!((main.rect.h, side.rect.h), (AREA.h, AREA.h));
    assert_eq!(placed.dividers.iter().map(|d| d.cut).collect::<Vec<_>>(), [Cut::Side]);
    assert_eq!(placed.leaves.len(), 2, "no float, and nothing of the window's own");
}

#[test]
fn the_side_panel_moves_to_the_left_and_back() {
    let mut dock = Dock::default();
    dock.mirror_main();
    assert_eq!(dock.side, Side::Left);
    let placed = place(&dock);
    assert!(leaf(&placed, Region::Side).rect.x < leaf(&placed, Region::Main).rect.x);
    assert_eq!(leaf(&placed, Region::Side).rect.x, AREA.x);
    dock.mirror_main();
    assert_eq!(dock, Dock::default());
}

#[test]
fn a_hidden_side_panel_gives_its_room_to_the_main_region_and_comes_back() {
    let mut dock = Dock { side_hidden: true, ..Dock::default() };
    let placed = place(&dock);
    assert!(placed.leaves.iter().all(|l| l.region != Region::Side));
    assert_eq!(leaf(&placed, Region::Main).rect, AREA);
    assert!(placed.dividers.is_empty());
    dock.side_hidden = false;
    assert!(place(&dock).leaves.iter().any(|l| l.region == Region::Side));
}

#[test]
fn a_region_with_nothing_to_show_gives_its_room_away() {
    let dock = Dock::default();
    let placed = dock.place(AREA, &|p| p.region() != Region::Main, &fronts, 0.75, 0.0);
    assert_eq!(leaf(&placed, Region::Side).rect, AREA);
    // A main region whose only panel cannot show takes no room.
    let placed = dock.place(AREA, &|p| p != Panel::World, &fronts, 0.75, 0.0);
    assert!(placed.leaves.iter().all(|l| l.region != Region::Main));
}

#[test]
fn a_dragged_side_width_holds_within_bounds_until_it_follows_the_window() {
    let mut dock = Dock::default();
    let auto = leaf(&place(&dock), Region::Side).rect.w;
    assert_eq!(auto, ((AREA.w - GAP) * 0.25).round());
    dock.set_side_width(500.0);
    assert_eq!(leaf(&place(&dock), Region::Side).rect.w, 500.0);
    dock.set_side_width(5000.0);
    assert_eq!(leaf(&place(&dock), Region::Side).rect.w, AREA.w - GAP - SIDE_MIN);
    dock.set_side_width(f32::NAN);
    assert_eq!(dock.side_width, Some(5000.0), "a width that is not one changes nothing");
    dock.follow_window();
    assert_eq!(leaf(&place(&dock), Region::Side).rect.w, auto);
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

/// Each of the window's own panes is a panel too, for `layout.set` and
/// `shell.panel`.
#[test]
fn every_pane_at_the_foot_is_a_panel() {
    for d in Drawer::ALL {
        assert_eq!(Panel::of_drawer(d).region(), Region::Drawer);
        assert_eq!(Panel::of_drawer(d).drawer(), Some(d));
    }
}

#[test]
fn the_library_takes_the_left_edge_and_the_page_keeps_the_rest() {
    let dock = Dock::default();
    let placed = dock.place(AREA, &everything, &fronts, 0.75, 280.0);
    let (lib, main) = (leaf(&placed, Region::Library), leaf(&placed, Region::Main));
    assert_eq!((lib.rect.x, lib.rect.w, lib.active), (AREA.x, 280.0, Panel::Library));
    assert_eq!(lib.rect.h, AREA.h);
    assert!(main.rect.x >= lib.rect.x + lib.rect.w + GAP);
    assert!(placed.dividers.iter().any(|d| d.cut == Cut::Library));
    // Folded to its strip it has no divider.
    let strip = dock.place(AREA, &everything, &fronts, 0.75, crate::app::frame::LibraryState::STRIP);
    assert!(strip.dividers.iter().all(|d| d.cut != Cut::Library));
}
