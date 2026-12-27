use super::*;
use crate::app::ui_flow::To;

/// The view over ick's own screens, laid out.
fn view() -> FlowView {
    let mut flow = FlowView::default();
    flow.follow(&mut App::new());
    flow.lay(&whole);
    flow
}

fn whole(words: &str) -> String {
    words.to_owned()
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
    let unopened = flow.sheet.groups.iter().find(|(a, _)| AREAS[*a].1 == "Nothing opens these").unwrap();
    assert!(unopened.1.iter().all(|n| flow.sheet.node(*n).is_some_and(|n| n.picture)) && unopened.1.len() > 10, "a group of its own, each with its picture");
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
    flow.lay(&whole);
    assert!(flow.sheet.node(node_of(n)).is_some());
    assert_eq!(flow.view.picked, BTreeSet::from([node_of(n)]));
}

#[test]
fn a_line_goes_only_where_the_button_can_be_sent() {
    let mut flow = view();
    flow.open = (0..AREAS.len()).collect();
    flow.old = true;
    flow.lay(&whole);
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
    assert!(may(&flow.graph, &flow.sheet, out("game:6", "row.0"), into("video")).is_err_and(|why| why.contains("campaign home")));
    assert!(may(&flow.graph, &flow.sheet, out("game:186", "row.3"), into("video")).is_err_and(|why| why.contains("No tag holds it")));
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
    flow.lay(&whole);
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
    let svg = export::svg(&flow.sheet);
    assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>\n"));
    assert_eq!(svg.matches("<path ").count(), flow.sheet.wires().len());
    assert_eq!(svg.matches("font-weight=\"bold\"").count(), flow.sheet.nodes.len());
    assert!(!svg.contains("NaN"));
    assert!(flow.graph.links.iter().any(|l| l.to == To::Unread));
}
