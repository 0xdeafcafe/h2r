use super::check::{Wrong, check};
use super::layout::{Boxed, lay};
use super::paths::between;
use super::*;

/// A menu with these actions: `to` a screen, or `act:` and a name.
fn menu(name: &str, actions: &[(&str, &str)]) -> ScreenDoc {
    let rows: String = actions
        .iter()
        .enumerate()
        .map(|(i, (text, to))| match to.strip_prefix("act:") {
            Some(act) => format!("    action.{i}:\n      text: \"{text}\"\n      act: {act}\n"),
            None => format!("    action.{i}:\n      text: \"{text}\"\n      open: {to}\n"),
        })
        .collect();
    let text = format!(
        "screen: {name}\nkind: list\nlayout: moved\nbacking: none\nstates:\n  centre:\n    focus: 0\n    point: [0, 0]\nwidgets:\n  title:\n    component: title\n    text: \"MENU\"\nfloating:\n  anchor: world\n  offset: [12, 0]\n  actions:\n{rows}"
    );
    ScreenDoc::parse(name, &text, data::design()).unwrap_or_else(|e| panic!("{e}"))
}

fn docs_of(list: Vec<ScreenDoc>) -> BTreeMap<String, ScreenDoc> {
    list.into_iter().map(|d| (d.screen.clone(), d)).collect()
}

/// Every screen of ours, and `links.yaml`, as they were built in.
fn built_in() -> BTreeMap<String, ScreenDoc> {
    let mut docs: BTreeMap<String, ScreenDoc> = data::names().into_iter().filter_map(|n| data::baked(n).map(|d| (n.to_owned(), (*d).clone()))).collect();
    let shared = data::links::parse_shared(&data::docs::installed().links).unwrap_or_else(|e| panic!("{e}"));
    docs.insert(SHARED.to_owned(), data::links::doc_of(&shared));
    docs
}

fn whole() -> Graph {
    Graph::of(&built_in())
}

fn id(g: &Graph, n: usize) -> &str {
    &g.screens[n].id
}

#[test]
fn every_link_of_ours_starts_and_ends_on_a_screen_there_is() {
    let g = whole();
    let ours = table::ours();
    for l in &ours.links {
        assert!(l.from == "*" || g.at(&l.from).is_some(), "no screen {}", l.from);
        assert!(matches!(l.to.as_str(), "back" | "stays" | "?") || g.at(&l.to).is_some(), "{} goes to {}", l.from, l.to);
    }
    for s in g.screens.iter().filter(|s| s.tag.is_none() && s.kind != Kind::Place) {
        assert_ne!(AREAS[s.area].0, "other", "{} has no area in ours.flow", s.id);
    }
}

#[test]
fn a_file_says_what_its_buttons_open_and_rust_what_they_do() {
    let g = Graph::of(&docs_of(vec![menu("invented.a", &[("Go", "invented.b"), ("Drop", "act:drop"), ("Lost", "invented.gone")]), menu("invented.b", &[("Close", "act:close")])]));
    let (a, b) = (g.at("invented.a").unwrap(), g.at("invented.b").unwrap());
    let links: Vec<&Link> = g.out(a).map(|(_, l)| l).collect();
    assert_eq!(links[0].to, To::Screen(b));
    assert_eq!((links[0].port(), links[0].how, links[0].fixed()), ("action.0", How::File, None));
    assert_eq!(links[1].to, To::Stays);
    assert!(links[1].fixed().is_some_and(|why| why.contains("Rust")));
    assert_eq!(links[2].to, To::Missing("invented.gone".to_owned()));
    assert_eq!(links[2].fixed(), None, "one that is lost can be sent somewhere");
    assert!(g.openers(b).any(|(_, l)| l.from == a));
    assert_eq!(AREAS[g.screens[a].area].0, UNOPENED, "nothing opens it");
}

#[test]
fn the_games_links_say_why_they_stay() {
    let g = whole();
    let live = g.at("game:186").unwrap();
    let download = g.out(live).map(|(_, l)| l).find(|l| l.port() == "row.3").unwrap();
    let why = download.fixed().unwrap();
    assert!(why.contains(&download.at) && why.contains("No tag holds it"), "{why}");
    for rust in g.links.iter().filter(|l| l.how == How::Rust) {
        let why = rust.fixed().unwrap();
        assert!(why.contains(&rust.at) && why.contains(rust.stays.unwrap().words()), "{why}");
    }
}

/// Each button of the game's that was read is one line of the map: with no
/// package it goes where the game sends it, and it can be sent elsewhere or
/// says why not.
#[test]
fn the_buttons_of_the_game_that_were_read_can_be_sent_or_say_why_not() {
    let g = whole();
    let mut can = 0;
    for b in &game_links::BUTTONS {
        let from = g.at(b.screen).unwrap();
        let lines: Vec<&Link> = g.out(from).map(|(_, l)| l).filter(|l| l.port() == b.id).collect();
        assert_eq!(lines.len(), 1, "{} {}", b.screen, b.id);
        assert_eq!((&lines[0].to, lines[0].how, lines[0].was), (&g.to(b.opens), How::Code, None), "{} {}", b.screen, b.id);
        match b.call {
            Ok(_) => can += usize::from(lines[0].fixed().is_none()),
            Err(why) => assert_eq!(lines[0].fixed().as_deref(), Some(why)),
        }
    }
    assert_eq!(can, 7);
}

#[test]
fn a_button_of_the_game_goes_elsewhere_while_a_package_says_so() {
    let mut docs = built_in();
    docs.insert(SENT.to_owned(), data::links::doc_named(SENT, &data::links::SharedLinks::new()));
    let site = Site::Game("game:6 row.2".to_owned());
    let line = |docs: &BTreeMap<String, ScreenDoc>| {
        let g = Graph::of(docs);
        let from = g.at("game:6").unwrap();
        let l = g.out(from).map(|(_, l)| l).find(|l| l.port() == "row.2").unwrap().clone();
        let to = if let To::Screen(n) = l.to { id(&g, n).to_owned() } else { String::new() };
        (to, l.how, l.was, l.fixed())
    };
    assert_eq!(line(&docs), ("game:30".to_owned(), How::Code, None, None));
    let sent = docs.get_mut(SENT).unwrap();
    assert!(sites::set(sent, &site, "campaigns").unwrap_err().contains("the saved games"));
    assert!(sites::set(sent, &Site::Game("game:186 row.0".to_owned()), "video").unwrap_err().contains("party"));
    assert!(sent.links.is_empty());
    sites::set(sent, &site, "video").unwrap();
    assert_eq!(line(&docs), ("video".to_owned(), How::File, Some("game:30"), None));
    // Back where the game sends it, the package says nothing of it.
    let sent = docs.get_mut(SENT).unwrap();
    sites::set(sent, &site, "game:30").unwrap();
    assert!(sent.links.is_empty());
    assert_eq!(line(&docs), ("game:30".to_owned(), How::Code, None, None));
}

/// The links that left Rust are each in a file, can be sent elsewhere, and
/// may go where they go now.
#[test]
fn every_link_of_a_file_can_go_where_it_goes() {
    let g = whole();
    for (name, doc) in built_in() {
        for (id, link) in &doc.links {
            let shown = id.rsplit(' ').next().unwrap();
            let there = g.links.iter().filter(|l| l.at == path_of(&name) && l.port().split(':').next() == Some(shown) && l.site.is_some());
            assert!(there.count() > link.when.len(), "{name} {id}");
        }
        for opens in sites::of(&doc).iter().filter(|o| sites::stays(o).is_none()) {
            assert_eq!(sites::takes(&name, &opens.site, &opens.to), Ok(()), "{name} {}", opens.site.id());
        }
    }
}

#[test]
fn a_branch_is_a_link_of_its_own() {
    let mut docs = built_in();
    let shared = docs.get_mut(SHARED).unwrap();
    let site = sites::find(shared, "game:186 coop:guest").unwrap().site;
    assert_eq!(site.on(), (Some("game:186"), "coop:guest"));
    assert!(sites::set(shared, &site, "video.no-such").is_err());
    sites::set(shared, &site, "mods").unwrap_err();
    sites::set(shared, &site, "coop").unwrap();
    let g = Graph::of(&docs);
    let live = g.at("game:186").unwrap();
    let to: Vec<(&str, &str)> = g.out(live).filter(|(_, l)| l.port().starts_with("coop")).filter_map(|(_, l)| if let To::Screen(n) = l.to { Some((l.words.as_str(), id(&g, n))) } else { None }).collect();
    assert_eq!(to, [("Co-op Campaign (guest)", "coop"), ("Co-op Campaign", "coop")]);
}

/// The object menu shows two pages, a property its own, and a settings row a
/// screen with a file.
#[test]
fn a_button_goes_only_where_the_game_can_open_the_screen() {
    let action = Site::Action("action.0".into());
    assert!(sites::takes("forge.object-actions", &action, "forge.properties").is_ok());
    assert!(sites::takes("forge.object-actions", &action, "forge.tools").is_err());
    assert!(sites::takes("invented.a", &action, "forge.tools").is_ok(), "one the game does not open");
    let row = Site::Row("row.1".into());
    assert!(sites::takes("firefight", &row, "clankers").is_ok());
    assert!(sites::takes("firefight", &row, "video").unwrap_err().contains("has none"));
    assert!(sites::takes("firefight", &row, "signin-code").is_err());
}

#[test]
fn the_shares_add_up() {
    let g = whole();
    let s = g.share();
    assert_eq!(s.links, g.links.len());
    assert_eq!(s.code + s.tag + s.rust + s.file + s.guess + s.unread, s.links);
    // Seven are the game's own, which a package can send elsewhere.
    assert!(s.editable >= 40 && s.editable <= s.file + 7, "{s:?}");
    assert_eq!(g.json()["links"].as_array().unwrap().len(), s.links);
}

#[test]
fn ways_come_shortest_first_and_go_through_a_screen_once() {
    let g = whole();
    let (from, to) = (g.at("game:6").unwrap(), g.at("game:12").unwrap());
    let found = between(&g, from, to, 30);
    assert!(!found.ways.is_empty() && found.ways.len() <= 30);
    assert!(found.ways.windows(2).all(|w| w[0].len() <= w[1].len()));
    for way in &found.ways {
        assert_eq!((way[0].from, way[way.len() - 1].to), (from, to));
        assert!(way.windows(2).all(|w| w[0].to == w[1].from));
        let mut seen: Vec<usize> = way.iter().map(|s| s.to).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), way.len(), "a screen twice");
        for step in way {
            match step.link {
                Some(n) => assert_eq!((g.links[n].from, &g.links[n].to), (step.from, &To::Screen(step.to))),
                None => assert!(g.goes_back(step.from) && g.openers(step.from).any(|(_, l)| l.from == step.to)),
            }
        }
    }
    assert!(between(&g, from, from, 30).ways.is_empty());
}

#[test]
fn ways_that_are_too_many_are_said_to_be() {
    let g = Graph::of(&docs_of(vec![menu("invented.a", &[("B", "invented.b"), ("C", "invented.c")]), menu("invented.b", &[("D", "invented.d")]), menu("invented.c", &[("D", "invented.d")]), menu("invented.d", &[("Close", "act:close")])]));
    let (a, d) = (g.at("invented.a").unwrap(), g.at("invented.d").unwrap());
    let all = between(&g, a, d, 10);
    assert_eq!((all.ways.len(), all.more), (2, false));
    let one = between(&g, a, d, 1);
    assert_eq!((one.ways.len(), one.more), (1, true));
    // Back from it, B goes to what opened it.
    let back = between(&g, d, a, 10);
    assert_eq!(back.ways.len(), 2);
    assert!(back.ways.iter().flatten().all(|s| s.link.is_none()));
}

#[test]
fn the_checks_find_the_lost_the_unopened_and_the_unread() {
    let g = Graph::of(&docs_of(vec![menu("invented.a", &[("Lost", "invented.gone")])]));
    let found = check(&g);
    let a = g.at("invented.a").unwrap();
    assert!(found.iter().any(|f| f.what == Wrong::Missing && f.screen == a && f.text.contains("invented.gone")));
    assert!(found.iter().any(|f| f.what == Wrong::Unreached && f.screen == a && f.text.contains("no screen, press or moment")));
    let unread = found.iter().filter(|f| f.what == Wrong::Unread).count();
    assert_eq!(unread, g.share().unread);
    assert!(found.windows(2).all(|w| w[0].what <= w[1].what), "the worst first");
}

/// The game's screens nothing opens, as they were read. One more or one less
/// is news: a link was found, or one was lost.
#[test]
fn the_games_unopened_screens_are_the_ones_that_were_read() {
    let g = whole();
    let mut numbers: Vec<u32> = check(&g).iter().filter(|f| f.what == Wrong::Unreached).filter_map(|f| id(&g, f.screen).strip_prefix("game:")?.parse().ok()).collect();
    numbers.sort_unstable();
    assert_eq!(numbers, [1, 2, 17, 32, 33, 35, 48, 53, 184, 212, 239, 241]);
    assert!(numbers.iter().all(|n| AREAS[g.screens[g.at(&format!("game:{n}")).unwrap()].area].0 == UNOPENED));
}

#[test]
fn a_button_is_sent_to_another_screen_and_one_that_opens_nothing_is_not() {
    let mut doc = menu("invented.a", &[("Go", "invented.b"), ("Drop", "act:drop")]);
    let site = sites::find(&doc, "action.0").unwrap().site;
    sites::set(&mut doc, &site, "invented.c").unwrap();
    assert_eq!(sites::find(&doc, "action.0").unwrap().to, "invented.c");
    assert!(sites::find(&doc, "action.1").is_none(), "Rust does it");
    assert!(sites::set(&mut doc, &Site::Action("action.7".into()), "invented.c").is_err());
    assert!(sites::takes("forge.properties", &Site::Prop("prop.0".into()), "forge.tools").is_err(), "a property has a page of its own");
}

#[test]
fn areas_lie_from_left_to_right_and_nothing_overlaps() {
    let size = [148.0, 200.0];
    let mut nodes: Vec<Boxed> = (0..12).map(|n| Boxed { id: n, area: 3, depth: Some(2 + n as usize % 2), size }).collect();
    nodes.push(Boxed { id: 20, area: 0, depth: Some(0), size });
    nodes.push(Boxed { id: 21, area: 2, depth: Some(1), size });
    nodes.push(Boxed { id: 22, area: 14, depth: None, size });
    let at = lay(&nodes);
    assert_eq!(at.len(), nodes.len());
    assert!(at[&20][0] < at[&21][0] && at[&21][0] < at[&0][0]);
    assert!(at[&22][0] == at[&20][0] && at[&22][1] > at[&20][1], "what nothing opens is under the start");
    let apart = |a: [f32; 2], b: [f32; 2]| (0..2).any(|i| (a[i] - b[i]).abs() >= size[i]);
    let places: Vec<[f32; 2]> = at.values().copied().collect();
    assert!((0..places.len()).all(|i| (0..i).all(|j| apart(places[i], places[j]))));
    assert!(lay(&[]).is_empty());
}

#[test]
fn a_new_screen_is_named_after_its_title() {
    assert_eq!(named_new("forge.object-actions", "My page!"), "forge.my-page");
    assert_eq!(named_new("game:6", " Two  words "), "screen.two-words");
}

#[test]
fn a_picked_screen_and_its_place_in_the_graph_are_one() {
    let g = whole();
    for (n, s) in g.screens.iter().enumerate() {
        match s.front() {
            Some(front) => assert_eq!(g.find(&front), Some(n), "{}", s.id),
            None => assert!(s.shut().is_some(), "{}", s.id),
        }
    }
    assert_eq!(g.find(&Front::Hud("invented".into())), None);
}
