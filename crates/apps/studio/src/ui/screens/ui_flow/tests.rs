use super::*;
use crate::app::ui_flow::To;

/// The view over ick's own screens, laid out.
fn view() -> FlowView {
    let mut flow = FlowView::default();
    flow.follow(&mut App::new());
    flow.lay();
    flow
}

fn node(flow: &FlowView, id: &str) -> u32 {
    node_of(flow.graph.at(id).unwrap())
}

#[test]
fn it_starts_at_the_main_menu_with_the_rest_folded() {
    let flow = view();
    assert!(flow.sheet.node(node(&flow, "game:6")).is_some_and(|n| n.ports.len() > 4));
    assert!(flow.sheet.node(node(&flow, "game:12")).is_none(), "in an area that is folded");
    assert!(flow.sheet.nodes.iter().any(|n| n.name == "Campaign" && matches!(what(n.id), What::Area(_))));
    assert!(flow.sheet.nodes.iter().any(|n| n.name == "Nothing opens these" && matches!(what(n.id), What::Area(_))));
    // Every line ends on a node that is there.
    for w in flow.sheet.wires() {
        assert!(flow.sheet.node(w.to.node).is_some() && flow.sheet.port(w.from).is_some());
    }
}

#[test]
fn a_screen_picked_elsewhere_unfolds_its_area() {
    let mut flow = view();
    let n = flow.graph.at("game:12").unwrap();
    flow.reveal(n);
    flow.lay();
    assert!(flow.sheet.node(node_of(n)).is_some());
    assert_eq!(flow.view.picked, BTreeSet::from([node_of(n)]));
}

#[test]
fn a_line_goes_only_where_the_button_can_be_sent() {
    let mut flow = view();
    flow.open = (0..AREAS.len()).collect();
    flow.old = true;
    flow.lay();
    let into = |id: &str| End { node: node(&flow, id), row: 0, gives: false };
    let out = |from: &str, port: &str| {
        let at = flow.graph.at(from).unwrap();
        let link = flow.graph.out(at).find(|(_, l)| l.port() == port).unwrap().0;
        flow.sheet.end(link).unwrap()
    };
    let ours = out("forge.menu", "waves");
    assert!(may(&flow.graph, &flow.sheet, ours, into("forge.settings")).is_ok_and(|(_, to)| to == "forge.settings"));
    assert!(may(&flow.graph, &flow.sheet, ours, into("game:6")).is_err_and(|why| why.contains("the game's")));
    assert!(may(&flow.graph, &flow.sheet, ours, into("mods")).is_err_and(|why| why.contains("a page of Forge")));
    // A row of ours on a screen of the game, and each branch of it.
    assert!(may(&flow.graph, &flow.sheet, out("game:186", "coop:guest"), into("coop")).is_ok());
    assert!(may(&flow.graph, &flow.sheet, out("game:6", "theater"), into("video")).is_ok());
    // Of the game's own, those that were read.
    let split = out("game:6", "row.2");
    for to in ["video", "game:19", "game:30"] {
        assert!(may(&flow.graph, &flow.sheet, split, into(to)).is_ok_and(|(_, id)| id == to), "{to}");
    }
    assert!(may(&flow.graph, &flow.sheet, split, into("game:12")).is_err_and(|why| why.contains("the press that opens it")));
    let original = flow.graph.out(flow.graph.at("game:6").unwrap()).find(|(_, l)| l.port() == "row.0").unwrap().0;
    assert!(sends(&flow.graph, original, flow.graph.at("video").unwrap()).is_err_and(|why| why.contains("campaign home")));
    assert!(may(&flow.graph, &flow.sheet, out("game:6", "campaign"), into("video")).is_ok());
    assert!(may(&flow.graph, &flow.sheet, out("game:186", "row.3"), into("video")).is_err_and(|why| why.contains("No tag holds it")));
}

#[test]
fn main_menu_titles_and_branches_are_readable_in_the_tree_and_on_the_sheet() {
    let mut flow = view();
    flow.expanded.insert(flow.graph.at("game:6").unwrap());
    flow.old = true;
    flow.lay();
    for (id, title) in [("game:6", "Main menu"), ("game:30", "Players sign in")] {
        let screen = &flow.graph.screens[flow.graph.at(id).unwrap()];
        assert_eq!(crate::app::menus::places::name_of(&screen.front().unwrap()), title);
        assert_eq!(flow.sheet.node(node(&flow, id)).unwrap().name, title);
    }
    let menu = flow.sheet.node(node(&flow, "game:6")).unwrap();
    let live: Vec<_> = menu.ports.iter().map(|p| p.words.as_str()).filter(|w| w.starts_with("Xbox Live")).collect();
    assert_eq!(live, ["Xbox Live", "Xbox Live, sign in", "Xbox Live, offline"]);
    assert_eq!(menu.ports.iter().filter(|p| p.words == "Campaign").count(), 1);
    let campaign = &flow.graph.links[menu.ports[0].link.unwrap()];
    assert_eq!(campaign.port(), "campaign");
    assert_eq!(campaign.to, To::Screen(flow.graph.at("campaign-home").unwrap()));
}

#[test]
fn flow_lists_one_campaign_button_and_pressing_it_opens_campaign_home() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let size = [1440.0, 900.0];
    let mut h = Headless::new(size, 1.0).unwrap();
    let mut app = App::new();
    app.ui_screens.edit.ours.set_checkout(None);
    app.open_page("ui").unwrap();
    let frames = |h: &mut Headless, app: &mut App| {
        for _ in 0..4 {
            h.frame(app, 1.0 / 60.0).unwrap();
        }
    };
    frames(&mut h, &mut app);
    h.step(&mut app, &Step::Click("tools-menus>##menus-view-0".into(), Button::Left)).unwrap();
    let graph = app.ui_flow();
    let menu = graph.screens[graph.at("game:6").unwrap()].front().unwrap();
    app.dispatch(Action::Menus(MenusAction::Pick(menu.clone())));
    frames(&mut h, &mut app);
    assert!(h.scene.items.iter().any(|i| i.label.starts_with("Main menu###menu-flow-node-")));
    for issue in crate::layout_check::check(&h.scene.items, &h.scene.windows, size) {
        assert!(!(issue.window.contains("menu-flow-sheet") && issue.kind == crate::layout_check::Kind::Unreachable), "{}", issue.line());
    }
    let rows: Vec<_> = h.scene.items.iter().filter(|i| {
        i.label.starts_with("Campaign###flow-goes-")
    }).map(|i| i.label.clone()).collect();
    assert_eq!(rows.len(), 1, "{rows:?}");
    h.step(&mut app, &Step::Click(rows[0].clone(), Button::Left)).unwrap();
    frames(&mut h, &mut app);
    assert_eq!(app.menus.flow_button.as_deref(), Some("campaign"));
    assert!(h.scene.find("###flow-destination").is_ok());
    h.step(&mut app, &Step::Click("###flow-follow-side".into(), Button::Left)).unwrap();
    frames(&mut h, &mut app);
    assert_eq!(app.menus_picked(), Some(Front::Ours("campaign-home".into())));
    assert!(h.scene.items.iter().any(|i| i.label.starts_with("Campaign home###menu-flow-node-")));
    // The right button asks for the menu of what is under the pointer, not
    // of the sheet behind it: a screen's, then one of its buttons'.
    app.dispatch(Action::Menus(MenusAction::Pick(menu)));
    frames(&mut h, &mut app);
    for (on, row) in [("Main menu###menu-flow-node-", "###menu-flow-design"), ("Campaign###menu-flow-button-", "###menu-flow-send")] {
        // On its head: the middle of a screen is one of its buttons.
        let r = h.scene.items.iter().find(|i| i.label.starts_with(on)).unwrap().rect;
        h.step(&mut app, &Step::Click(format!("{},{}", (r[0] + r[2]) * 0.5, r[1] + 8.0), Button::Right)).unwrap();
        frames(&mut h, &mut app);
        let has = |row: &str| h.scene.items.iter().any(|i| i.label.ends_with(row));
        assert!(has(row) && !has("###menu-flow-unfold-all"), "{on}");
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
        frames(&mut h, &mut app);
    }
}

#[test]
fn inspecting_the_settings_button_keeps_its_source_and_shows_the_target() {
    let mut app = App::new();
    let mut flow = FlowView::default();
    let graph = app.ui_flow();
    let n = graph.at("game:19").unwrap();
    let from = graph.screens[n].front().unwrap();
    app.menus_pick(from.clone());
    app.menus.flow_button = Some("row.1".into());
    flow.follow(&mut app);
    flow.lay();
    assert_eq!(flow.source(), Some(n));
    assert_eq!(flow.view.picked, BTreeSet::from([node_of(n)]));
    let link = &graph.links[flow.edge.unwrap()];
    assert_eq!(link.to, To::Screen(graph.at("game:60").unwrap()));
    assert_eq!(flow.sheet.link(flow.view.wire.unwrap()), flow.edge);
    assert_eq!(app.menus_picked(), Some(from));
    assert!(flow.sheet.node(node_of(n)).unwrap().picture);
}

/// A button that is sent elsewhere is a file's from then on: it stays the one
/// that is picked.
#[test]
fn a_picked_button_of_the_game_stays_picked_as_it_is_sent() {
    let mut app = App::new();
    let mut flow = FlowView::default();
    flow.follow(&mut app);
    let of = |flow: &FlowView| {
        let at = flow.graph.at("game:6").unwrap();
        flow.graph.out(at).find(|(_, l)| l.port() == "row.2").unwrap().0
    };
    flow.edge = Some(of(&flow));
    app.menus.flow_button = Some("row.2".into());
    app.dispatch(Action::UiEdit(EditAction::SetOpen { screen: "game:6".to_owned(), id: "row.2".to_owned(), to: "video".to_owned() }));
    assert_eq!(app.ui_screens.edit.last_error, None);
    flow.follow(&mut app);
    let link = &flow.graph.links[flow.edge.unwrap()];
    assert_eq!((flow.edge, link.how, link.was), (Some(of(&flow)), How::File, Some("game:30")));
}

#[test]
fn a_line_is_known_as_the_canvas_knows_it() {
    let flow = view();
    for n in &flow.sheet.nodes {
        for (row, p) in n.ports.iter().enumerate().filter(|(_, p)| p.link.is_some() && p.to.is_some()) {
            let end = End { node: n.id, row, gives: true };
            assert_eq!(flow.sheet.link(flow.sheet.known(end).unwrap()), p.link);
        }
    }
}

#[test]
fn the_ways_between_two_screens_are_lit_and_told() {
    let mut flow = view();
    let (from, to) = (flow.graph.at("game:6").unwrap(), flow.graph.at("game:12").unwrap());
    flow.go(from, to);
    flow.lay();
    assert!(flow.picked());
    let route = flow.route.as_ref().unwrap();
    let trail = flow.trail(route, 0);
    assert!(trail.starts_with("Main menu \u{203a} "), "{trail}");
    assert_eq!(flow.view.picked.len(), route.found.ways[0].len() + 1);
    assert!(flow.view.picked.iter().all(|n| flow.sheet.node(*n).is_some()), "unfolded");
}

#[test]
fn the_picture_of_the_map_has_every_node_and_line() {
    let flow = view();
    let svg = export::svg(&flow.sheet, |words, _| words.to_owned());
    assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>\n"));
    assert_eq!(svg.matches("<path ").count(), flow.sheet.wires().len());
    assert_eq!(svg.matches("font-weight=\"bold\"").count(), flow.sheet.nodes.len());
    assert!(!svg.contains("NaN"));
    assert!(flow.graph.links.iter().any(|l| l.to == To::Unread));
}
