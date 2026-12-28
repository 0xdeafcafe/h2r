use super::*;
use crate::ui_kit::findings;
use crate::ui_kit::preview::From;
use crate::ui_kit::spec::ScreenSpec;
use crate::ui_kit::views;

/// A list in the left column, so the right one has room.
fn page() -> ScreenDoc {
    let text = "screen: t\nview: list\noptions:\n  place: left\nbacking: shell\nstates:\n  s:\n    focus: 0\nwidgets:\n  title:\n    text: \"T\"\nrows:\n  row.0:\n    kind: action\n    text: \"Row\"\n";
    ScreenDoc::parse("t", text, data::design()).unwrap_or_else(|e| panic!("{e}"))
}

fn found(doc: &ScreenDoc, spec: &ScreenSpec) -> Vec<findings::Found> {
    let from = From::Synthetic;
    let docs = std::collections::BTreeMap::from([(doc.screen.clone(), doc.clone())]);
    data::with_screens(&docs, || findings::of_state(&from, spec, &from.view(spec, "s").unwrap()).unwrap().findings)
}

/// The kit's own parts read, are written as they are read, and each draws
/// alone with nothing wrong.
#[test]
fn the_kits_parts_read_and_draw() {
    let text = &docs::installed().parts;
    let parts = Parts::parse(text, None).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(parts.to_yaml(None), *text, "a load and a save changed the file");
    for p in parts.all() {
        let doc = sample(&p.name).unwrap_or_else(|e| panic!("{}: {e}", p.name));
        let spec = views::spec_of(&doc, 0, false).unwrap();
        for piece in p.pieces.keys() {
            let id = format!("part.{piece}");
            assert!(p.pieces[piece].art.is_some() || spec.texts.iter().any(|t| t.id == id), "{}: no {id}", p.name);
        }
        let wrong: Vec<_> = found(&doc, &spec).into_iter().filter(|f| ["unsafe", "text_overlap", "cut_off"].contains(&f.kind.as_str())).collect();
        assert!(wrong.is_empty(), "{}: {wrong:?}", p.name);
    }
}

#[test]
fn a_part_is_put_on_moved_worded_and_taken_off() {
    let page = page();
    let (on, id) = page.with_part("fact", [39, 100]).unwrap();
    assert_eq!(id, "fact");
    let at = |d: &ScreenDoc, w: &str| d.placed.as_ref().unwrap().rect(w).unwrap();
    assert_eq!(at(&on, "fact.value"), [100, 169, 80, 259]);
    let spec = views::spec_of(&on, 0, false).unwrap();
    let says = |s: &ScreenSpec, id: &str| s.texts.iter().find(|t| t.id == id).map(|t| t.text.clone());
    assert_eq!(says(&spec, "fact.label").as_deref(), Some("Label"));
    // The file has one line for it, and reads back the same.
    let text = data::to_yaml(&on);
    assert!(text.contains("parts:\n  fact: { part: fact, at: [39, 100] }\n"), "{text}");
    assert!(!text.contains("fact.label"), "{text}");
    assert_eq!(ScreenDoc::parse("t", &text, data::design()).unwrap(), on);

    let (two, second) = on.with_part("fact", [39, 60]).unwrap();
    assert_eq!(second, "fact-2");
    let moved = two.with_part_at(&second, [39, 40]).unwrap();
    assert_eq!(at(&moved, "fact-2.label")[0], 40);
    let worded = moved.with_part_text(&second, "label", Some("Server")).unwrap();
    assert!(data::to_yaml(&worded).contains("fact-2: { part: fact, at: [39, 40], texts: { label: \"Server\" } }"));
    assert_eq!(worded.with_part_text(&second, "label", None).unwrap(), moved, "the part's own words come back");
    assert_eq!(moved.without_part(&second).unwrap(), on);
    assert_eq!(on.without_part(&id).unwrap(), page);
    assert_eq!((on.part_of("fact.label"), on.part_of("title"), on.part_of("fact")), (Some("fact"), None, Some("fact")));
}

/// Off the page is refused, and so is a screen or a view with no room; over
/// another piece is a finding that says where it could go.
#[test]
fn what_a_part_may_not_do() {
    let page = page();
    assert!(page.with_part("fact", [100, 100]).unwrap_err().contains("runs off the page"));
    assert!(page.with_part("fct", [39, 100]).unwrap_err().contains("one of fact, note"));
    let (on, id) = page.with_part("fact", [39, 100]).unwrap();
    assert!(on.with_part_text(&id, "worth", Some("9")).unwrap_err().contains("it has label, value"));
    assert!(on.without_part("other").is_err());
    let hand = "screen: t\nkind: list\nlayout: moved\nbacking: shell\nstates:\n  s:\n    focus: 0\nparts:\n  a: { part: fact, at: [0, 0] }\n";
    let e = ScreenDoc::parse("t", hand, data::design()).unwrap_err();
    assert!(e.to_string().contains("choose a view first"), "{e}");
    let twice = data::to_yaml(&on).replace("rows:\n", "  fact.label:\n    text: \"X\"\nrows:\n");
    let e = ScreenDoc::parse("t", &twice, data::design()).unwrap_err();
    assert!(e.what.contains("parts.fact.texts"), "{e}");

    let (over, _) = on.with_part("fact", [39, 100]).unwrap();
    let spec = views::spec_of(&over, 0, false).unwrap();
    let f = found(&over, &spec);
    let f = f.iter().find(|f| f.kind == "text_overlap").unwrap_or_else(|| panic!("no overlap: {f:?}"));
    assert!(!f.mends.is_empty(), "{f:?}");
}

#[test]
fn an_icon_goes_on_the_page_or_in_words() {
    let page = page();
    let (on, id) = page.with_icon("person", &IconTo::Page([39, 100])).unwrap();
    assert_eq!(id, "person");
    let spec = views::spec_of(&on, 0, false).unwrap();
    assert_eq!(spec.art.len(), 2, "the bracket and the icon");
    assert_eq!(on.part_of("art.1"), Some("person"), "a drawn view numbers its pictures");
    assert_eq!(on.part_of("art.0"), None);
    assert_eq!(on.without_part(&id).unwrap(), page);
    assert!(data::to_yaml(&on).contains("person: { icon: person, at: [39, 100] }"));

    let row = |end| IconTo::Row { id: "row.0".into(), end };
    let ticked = page.with_icon("tick-on", &row(false)).unwrap().0;
    assert_eq!(ticked.rows["row.0"].text, "\u{2611} Row");
    assert_eq!(page.with_icon("tick-on", &row(true)).unwrap().0.rows["row.0"].text, "Row \u{2611}");
    assert!(page.with_icon("person", &row(false)).unwrap_err().contains("put it on the page"));
    assert!(page.with_icon("tick-on", &IconTo::Header).unwrap_err().contains("only a settings dialog"));
    let settings = data::require("clankers").unwrap();
    let (skull, at) = settings.with_icon("skull", &IconTo::Header).unwrap();
    assert_eq!((skull.settings.unwrap().icon.as_deref(), at.as_str()), (Some("skull"), "settings.icon"));
}

/// Pieces picked on any screen are a part that draws them as they lay.
#[test]
fn a_part_is_made_from_picked_pieces() {
    let doc = data::require("layout.list.table").unwrap();
    let ids: Vec<String> = ["panel.0", "panel.1", "art.1"].map(String::from).to_vec();
    let part = part_from(&doc, &ids, "map-line", "Map and a line").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(part.pieces.len(), 3);
    let corner = part.pieces.values().filter_map(|w| w.at).fold([i16::MAX, i16::MIN], |[x, y], [a, b]| [x.min(a), y.max(b)]);
    assert_eq!(corner, [0, 0]);
    let mut parts = Parts::default();
    parts.set(part.clone());
    let read = Parts::parse(&parts.to_yaml(None), None).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(read.get("map-line").map(|p| (**p).clone()), Some(part));
    for id in ["title", "legend", "row.0.label", "description"] {
        let e = part_from(&doc, &[id.to_string()], "p", "P").unwrap_err();
        assert!(e.contains("the screen's own"), "{e}");
    }
    assert!(part_from(&doc, &[], "p", "P").is_err());
    assert!(part_from(&doc, &ids, "Map Line", "P").unwrap_err().contains("small letters"));
}

/// A part changed shows every screen it changes before it is saved, and a
/// piece a screen words can't be taken away under it.
#[test]
fn a_changed_part_says_which_screens_it_changes() {
    let (on, id) = page().with_part("fact", [39, 100]).unwrap();
    let on = on.with_part_text(&id, "label", Some("Server")).unwrap();
    let docs = std::collections::BTreeMap::from([("t".to_string(), on.clone())]);
    data::with_screens(&docs, || {
        assert_eq!(used_by("fact"), ["t"]);
        let mut part = (*named("fact").unwrap()).clone();
        part.pieces.get_mut("value").unwrap().at = Some([126, 0]);
        let changed = changes(&part);
        assert_eq!(changed.len(), 1);
        let after = changed[0].after.as_ref().unwrap();
        let left = |d: &ScreenDoc| d.placed.as_ref().unwrap().rect("fact.value").unwrap()[1];
        assert_eq!((left(&changed[0].before), left(after)), (169, 165));
        part.pieces.shift_remove("label");
        assert!(changes(&part)[0].after.as_ref().unwrap_err().contains("no text \"label\""));
    });
}

/// A package's parts are its own by name, and are used beside the kit's.
#[test]
fn a_package_has_parts_of_its_own() {
    let text = "parts:\n  badge:\n    words: \"Badge\"\n    does: \"a name in white\"\n    pieces:\n      name:\n        component: text.emphasis\n        text: \"Name\"\n        at: [0, 0]\n        size: [80, 20]\n";
    let theirs = Parts::parse(text, Some("night-maps")).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(theirs.to_yaml(Some("night-maps")), text);
    let both = Arc::new((*active()).clone().with(theirs));
    with_parts(both, || {
        let (on, id) = page().with_part("night-maps/badge", [39, 100]).unwrap();
        assert_eq!(id, "badge");
        let yaml = data::to_yaml(&on);
        assert_eq!(ScreenDoc::parse("t", &yaml, data::design()).unwrap_or_else(|e| panic!("{e}\n{yaml}")), on);
    });
    let e = Parts::parse(&text.replace("[0, 0]", "[-4, 0]"), Some("night-maps")).unwrap_err();
    assert!(e.to_string().contains("night-maps/parts.yaml:9 parts.badge.pieces.name.at"), "{e}");
}
