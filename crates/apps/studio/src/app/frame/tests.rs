//! The chain, the types and the chip, on the graph's invented tree of three
//! maps (`app::graph::tests`): rifle in alpha and beta; pixels (two copies)
//! in all three.
use super::*;
use crate::app::App;
use crate::app::graph::tests::{Temp, tree};

fn tag(text: &str) -> Address {
    Address::parse(text).unwrap()
}

fn link(text: &str, scope: Scope) -> Link {
    Link { address: tag(text), lens: "primary".into(), selection: None, scope }
}

fn index(t: &Temp) -> std::sync::Arc<Index> {
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    tree(&app.tags_root());
    app.start_index();
    app.wait_index();
    app.index().expect("the Index is built")
}

#[test]
fn a_group_has_one_type_and_one_destination() {
    for (g, mark, dest) in [
        ("bitm", 'B', "Pixels"),
        ("weap", 'T', "Fields"),
        ("hlmt", 'M', "Model"),
        ("shad", 'H', "Material"),
        ("snd!", 'S', "Wave"),
        ("jmad", 'A', "Motion"),
        ("effe", 'F', "Effect"),
        ("wgit", 'U', "Screen"),
        ("scnr", 'L', "World"),
    ] {
        let t = NodeType::of_group(g);
        assert_eq!((t.mark, t.destination), (mark, dest), "{g}");
    }
    // The same type whatever address names it.
    let by_map_copy = NodeType::of(&tag("tag:bitm:a\\b@alpha"));
    let by_part = NodeType::of(&tag("tag:bitm:a\\b#image/0"));
    assert_eq!(by_map_copy, NodeType::BITMAP);
    assert_eq!(by_part, NodeType::BITMAP);
    assert_eq!(NodeType::of(&tag("map:alpha")), NodeType::LEVEL);
    assert_eq!(NodeType::of(&tag("pkg:br-tuning")), NodeType::PACKAGE);
}

#[test]
fn a_hop_adds_a_link_back_keeps_them_and_a_new_hop_drops_the_forward_ones() {
    let mut c = Chain::default();
    assert!(!c.can_back());
    assert!(c.back(None).is_err());
    c.hop(link("tag:weap:objects\\weapons\\rifle", Scope::Everywhere));
    c.hop(link("tag:bitm:objects\\pixels", Scope::Everywhere));
    assert_eq!((c.links.len(), c.cursor), (2, Some(1)));

    c.back(None).unwrap();
    assert_eq!(c.cursor, Some(0));
    assert!(c.can_forward());
    assert_eq!(c.links.len(), 2, "back closes nothing");
    c.back(Some(None)).unwrap();
    assert_eq!(c.cursor, None, "Here");
    assert!(c.back(None).is_err());
    c.forward().unwrap();
    c.forward().unwrap();
    assert_eq!(c.cursor, Some(1));
    assert!(c.forward().is_err());

    // A hop from a link behind the end drops the links past it.
    c.back(None).unwrap();
    c.hop(link("map:gamma", Scope::Everywhere));
    assert_eq!(
        c.links.iter().map(|l| l.address.to_string()).collect::<Vec<_>>(),
        ["tag:weap:objects\\weapons\\rifle", "map:gamma"]
    );
    assert_eq!(c.cursor, Some(1));
    // A link at or past the cursor is not behind it.
    assert!(c.back(Some(Some(1))).is_err());
}

#[test]
fn the_same_address_updates_the_bench_in_place() {
    let mut c = Chain::default();
    assert!(c.hop(link("tag:bitm:objects\\pixels", Scope::Everywhere)));
    let mut again = link("tag:bitm:objects\\pixels", Scope::Everywhere);
    again.lens = "bytes".into();
    assert!(!c.hop(again));
    assert_eq!((c.links.len(), c.links[0].lens.as_str()), (1, "bytes"));
}

#[test]
fn the_scope_of_a_hop_follows_where_it_started() {
    let mut c = Chain::default();
    // From the repository, with no level: everywhere.
    assert_eq!(scope_for(&c, None, None), Scope::Everywhere);
    // From a level: that level only; the ask wins either way.
    assert_eq!(scope_for(&c, Some("lockout"), None), Scope::Level("lockout".into()));
    assert_eq!(scope_for(&c, Some("lockout"), Some("repository")), Scope::Everywhere);
    // A hop from a level-scoped bench stays that level's.
    c.hop(link("tag:weap:objects\\weapons\\rifle", Scope::Level("lockout".into())));
    assert_eq!(scope_for(&c, Some("midship"), None), Scope::Level("lockout".into()));
}

#[test]
fn a_chip_reads_type_destination_reach_and_origin_before_the_click() {
    let t = Temp::new("frame-chip");
    let ix = index(&t);
    let c = chip(&tag("tag:bitm:objects\\pixels"), Some(&ix));
    assert_eq!(c["mark"], "B");
    assert_eq!(c["type"], "Bitmap");
    assert_eq!(c["name"], "pixels");
    assert_eq!(c["destination"], "Pixels");
    assert_eq!(c["reach"], json!({"maps": 3, "total": 3}));
    assert_eq!(c["origin"], "disc");
    assert_eq!(c["changed_by"], json!([]));
    assert_eq!(
        c["text"],
        "[B] pixels > Pixels  3 maps  disc  changed by: none"
    );
    // One map's copy reaches that map; the singular.
    let c = chip(&tag("tag:weap:objects\\weapons\\rifle@alpha"), Some(&ix));
    assert_eq!(c["reach_text"], "1 map");
    // Not in the tree, and no Index yet, say so.
    let c = chip(&tag("tag:weap:objects\\weapons\\nope"), Some(&ix));
    assert_eq!(c["reach"], Value::Null);
    assert_eq!(c["reach_text"], "not in the tree");
    let c = chip(&tag("tag:weap:objects\\weapons\\rifle"), None);
    assert_eq!(c["reach_text"], "reach not read yet");
}

#[test]
fn an_edit_from_a_level_is_scoped_to_it_and_from_the_repository_to_every_map() {
    let t = Temp::new("frame-strip");
    let ix = index(&t);
    let a = tag("tag:weap:objects\\weapons\\rifle");
    let s = edit_strip(&a, Some(&ix), &Scope::Level("alpha".into()), None).unwrap();
    assert_eq!(s["level_scoped"], true);
    assert_eq!((s["applies"].as_u64(), s["of"].as_u64()), (Some(1), Some(2)));
    assert_eq!(s["maps"], "This level: alpha");
    // No package chosen: the local `scratch` package.
    assert_eq!(s["package"], "scratch");
    let s = edit_strip(&a, Some(&ix), &Scope::Everywhere, Some("br-tuning")).unwrap();
    assert_eq!(s["level_scoped"], false);
    assert_eq!((s["applies"].as_u64(), s["of"].as_u64()), (Some(2), Some(2)));
    assert_eq!(s["package"], "br-tuning");
    assert_eq!(
        s["text"],
        "EDITS GO TO  package [br-tuning]  maps [Every map that has it]  2 of 2"
    );
    // A map has no edit strip.
    assert!(edit_strip(&tag("map:alpha"), Some(&ix), &Scope::Everywhere, None).is_none());
}

#[test]
fn a_peek_says_where_it_opens_what_reaches_it_and_what_an_edit_does() {
    let t = Temp::new("frame-peek");
    let ix = index(&t);
    let a = tag("tag:bitm:objects\\pixels");
    let p = peek(&a, Some(&ix), &Scope::Level("beta".into()), Some("br-tuning"), Some("beta"));
    assert_eq!(p["type"], "BITMAP");
    assert_eq!(p["opens_in"], "Pixels");
    assert_eq!(p["in"], "3 maps, 2 variants");
    assert_eq!(p["here"], json!({"map": "beta", "holds": true}));
    assert_eq!(p["edit"], "br-tuning, beta only");
    assert_eq!(
        peek_text(&p),
        "[B] BITMAP  pixels\nobjects\\pixels\nOpens in    Pixels\nIn          3 maps, 2 variants\n\
         Here        beta: holds it\nChanged by  nothing\nAn edit     goes to br-tuning, beta only"
    );
    assert_eq!(p["thumb"], true);
    assert_eq!(p["actions"], json!(["open", "pin", "where_used"]));
    // A level that lacks the tag.
    let p = peek(&a, Some(&ix), &Scope::Everywhere, None, Some("nowhere"));
    assert_eq!(p["here"], json!({"map": "nowhere", "holds": false}));
    assert_eq!(p["edit"], "scratch, every map that has it");
    // A rifle can be placed; with no level open Here is null.
    let p = peek(&tag("tag:weap:objects\\weapons\\rifle"), Some(&ix), &Scope::Everywhere, None, None);
    assert_eq!(p["here"], Value::Null);
    assert!(p["actions"].as_array().unwrap().contains(&json!("place")));
}
