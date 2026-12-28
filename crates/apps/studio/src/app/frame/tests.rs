//! The chain, the types and the chip, on the graph's invented tree of three
//! maps (`app::graph::tests`): rifle in alpha and beta; pixels (two copies)
//! in all three.
use super::*;
use crate::app::App;
use crate::app::graph::tests::{Temp, tree};

#[test]
fn objects_keeps_five_distinct_addresses_but_never_replays_a_reveal() {
    let mut home = TagsHome { objects: true, ..Default::default() };
    for name in ["a", "b", "c", "d", "e", "f", "b"] {
        home.remember_object(&format!("tag:weap:{name}"));
    }
    assert_eq!(home.recent_objects, ["tag:weap:b", "tag:weap:f", "tag:weap:e", "tag:weap:d", "tag:weap:c"]);
    home.show_object = Some("tag:weap:d".into());
    let restored = TagsHome::restore(&home.snapshot());
    home.show_object = None;
    assert_eq!(restored, home);
}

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
        ("weap", 'T', "Tag data"),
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

/// Every group the table of docs/apps/studio/benches.md names resolves to
/// its bench's type and destination, and one the table does not name is Tag
/// data. A `prt3` and a `deca` are Effects; `sky ` arrives as the hex
/// `fourcc_text` writes for a group with a space in it.
#[test]
fn every_group_of_the_bench_table_resolves_to_its_destination() {
    for (groups, mark, dest) in [
        (&["nhdt", "hudg"][..], 'U', "HUD"),
        (&["wgit", "wgtz", "wigl", "skin"][..], 'U', "Screen"),
        (&["unic"][..], 'N', "Strings"),
        (&["snd!", "lsnd", "udlg"][..], 'S', "Wave"),
        (&["jmad"][..], 'A', "Motion"),
        (
            &["effe", "prt3", "PRTM", "pmov", "cont", "deca", "lens", "MGS2", "tdtl", "egor"][..],
            'F',
            "Effect",
        ),
        (&["ltmp", "sky ", "fog ", "fpch", "ligh", "736b7920", "666f6720"][..], 'L', "Light"),
        (&["scnr", "sbsp"][..], 'L', "World"),
        (&["hlmt", "mode", "coll", "phmo"][..], 'M', "Model"),
        (&["weap", "part", "decs", "zzzz"][..], 'T', "Tag data"),
    ] {
        for g in groups {
            let t = NodeType::of_group(g);
            assert_eq!((t.mark, t.destination), (mark, dest), "{g:?}");
        }
    }
    // The same through an address, as the chain reads it.
    assert_eq!(NodeType::of(&tag("tag:sky :ui\\sky")), NodeType::LIGHT);
    assert_eq!(NodeType::of(&tag("hud:my-hud/trooper")), NodeType::HUD);
    assert_eq!(NodeType::of(&tag("screen:my-hud/lobby")), NodeType::SCREEN);
    assert_eq!(short_name(&tag("hud:my-hud/trooper")), "trooper");
    assert_eq!(short_name(&tag("screen:my-hud/lobby")), "lobby");
    assert_eq!(tag("hud:my-hud/trooper").to_string(), "hud:my-hud/trooper");
}

/// A type's own lenses are taken beside `primary` and a tag's four, and
/// on no other type.
#[test]
fn a_type_takes_its_own_lenses_and_no_others() {
    for (text, lens, ok) in [
        ("tag:snd!:sound\\line", "mouth", true),
        ("tag:snd!:sound\\line", "face", true),
        ("tag:udlg:dialog\\line", "mouth", true),
        ("tag:udlg:dialog\\line", "face", false),
        ("tag:bitm:objects\\pixels", "mouth", false),
        ("tag:mode:objects\\body", "rig", true),
        ("tag:hlmt:objects\\body", "rig", true),
        ("tag:jmad:objects\\body", "rig", true),
        ("tag:snd!:sound\\line", "rig", false),
        ("map:alpha", "light", true),
        ("tag:sbsp:levels\\alpha", "light", true),
        ("tag:ligh:levels\\lamp", "light", true),
        ("tag:weap:objects\\rifle", "light", false),
        ("tag:weap:objects\\rifle", "vr", true),
        ("tag:weap:objects\\rifle", "model", true),
        ("tag:vehi:objects\\car", "model", true),
        ("tag:vehi:objects\\car", "vr", false),
        ("tag:bitm:objects\\pixels", "model", false),
        ("tag:bitm:objects\\pixels", "vr", false),
        ("game:session", "vr", false),
        ("tag:scnr:levels\\alpha", "scripts", true),
        ("tag:scnr:levels\\alpha", "cinematics", true),
        ("tag:sbsp:levels\\alpha", "scripts", false),
        // The tag's four stay, the level's do not.
        ("tag:snd!:sound\\line", "bytes", true),
        ("map:alpha", "bytes", false),
        ("hud:my-hud/trooper", "light", false),
        ("hud:my-hud/trooper", "primary", true),
    ] {
        assert_eq!(lens_ok(&tag(text), lens), ok, "{text} {lens}");
    }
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
        "Edits go to br-tuning \u{b7} every map that uses it \u{b7} 2 of 2 maps"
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
        "pixels \u{b7} Bitmap\nobjects\\pixels\nOpens in: Pixels\nIn: 3 maps, 2 variants\n\
         Here: beta: holds it\nChanged by: nothing\nAn edit goes to: br-tuning, beta only"
    );
    assert_eq!(peek_rows(&p)[0], ("Opens in", "Pixels".to_owned()));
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

/// A peek closes on any click and on the pointer reaching another row or
/// chip; the pointer off every row, or still on the peeked one, keeps it.
#[test]
fn a_peek_closes_on_a_click_or_another_row() {
    let a = tag("tag:bitm:objects\\pixels");
    let b = tag("tag:weap:objects\\weapons\\rifle");
    assert!(peek_stays(&a, None, false));
    assert!(peek_stays(&a, Some(&a), false));
    assert!(!peek_stays(&a, Some(&b), false));
    assert!(!peek_stays(&a, None, true));
    assert!(!peek_stays(&a, Some(&a), true));
}

/// The card opens away from the nearer edges of the pointer, and says
/// nothing of a reach not read yet.
#[test]
fn a_peek_opens_beside_the_pointer_in_plain_words() {
    let (pos, size) = ([0.0, 30.0], [1440.0, 870.0]);
    assert_eq!(peek_corner([100.0, 100.0], pos, size), (false, false));
    assert_eq!(peek_corner([1300.0, 100.0], pos, size), (true, false));
    assert_eq!(peek_corner([100.0, 800.0], pos, size), (false, true));
    let unread = json!({"opens_in": "Tag data", "in": "reach not read yet", "changed_by": []});
    let labels: Vec<&str> = peek_rows(&unread).into_iter().map(|(l, _)| l).collect();
    assert_eq!(labels, ["Opens in", "Changed by"]);
    let nowhere = json!({"opens_in": "Tag data", "in": "not in the tree", "changed_by": []});
    assert_eq!(peek_rows(&nowhere)[1], ("In", "no map of the library".to_owned()));
}

/// The HUD and Screen benches open their tool's document, which comes to
/// the front: that keeps the chain on the link (`frame::brought_by`), where
/// another tool document coming forward goes back to Here.
#[test]
fn a_hud_or_screen_bench_keeps_its_link_when_its_tool_comes_forward() {
    use super::brought_by;
    use crate::app::Doc;
    let at = |a: &str| link(a, Scope::Everywhere);
    assert!(!brought_by(&at("tag:nhdt:ui\\hud\\masterchief"), Doc::Hud), "it has a tab of its own");
    assert!(brought_by(&at("hud:my-hud/trooper"), Doc::Hud));
    assert!(brought_by(&at("tag:wgit:ui\\screens\\main_menu"), Doc::Ui));
    assert!(brought_by(&at("screen:my-hud/lobby"), Doc::Ui));
    assert!(!brought_by(&at("tag:nhdt:ui\\hud\\masterchief"), Doc::Ui));
    assert!(!brought_by(&at("tag:weap:objects\\test\\blaster"), Doc::Hud));
    assert!(!brought_by(&at("tag:wgit:ui\\screens\\main_menu"), Doc::Rules));
}

/// A tag link restored at start, before the Index is in, waits for it:
/// nothing logged and the link tried again each frame, then shown (here,
/// with no source to read it from, the browse's own refusal) once the
/// Index is built. A tag no map holds is an error only then.
#[test]
fn a_restored_tag_link_waits_for_the_index() {
    let t = Temp::new("frame-restore-waits");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    tree(&app.tags_root());
    let errors = |app: &App| -> Vec<String> {
        app.log()
            .iter()
            .filter(|l| matches!(l.status, editor_core::Status::Error(_)))
            .map(|l| l.status.text().to_owned())
            .collect()
    };
    app.hold_index_building();
    app.frame.chain.hop(link("tag:weap:objects\\weapons\\rifle", Scope::Everywhere));
    for _ in 0..3 {
        app.sync_bench();
        assert_eq!(errors(&app), Vec::<String>::new(), "nothing is logged while the Index builds");
        assert_eq!(app.frame.synced, None, "the link is tried again next frame");
    }
    app.invalidate_index();
    app.start_index();
    app.wait_index();
    app.sync_bench();
    assert_eq!(app.frame.synced, Some(tag("tag:weap:objects\\weapons\\rifle")), "shown once the Index is in");
    assert!(!errors(&app).iter().any(|e| e.contains("no map holds it")), "{:?}", errors(&app));

    app.frame.chain.hop(link("tag:weap:objects\\weapons\\nope", Scope::Everywhere));
    app.sync_bench();
    assert!(errors(&app).iter().any(|e| e.contains("no map holds it")), "{:?}", errors(&app));
}

/// A dragged drawer height is kept with the other widths; none is the
/// default share.
#[test]
fn the_drawer_height_round_trips_with_the_widths() {
    let w = Widths { drawer: Some(240.0), ..Widths::default() };
    assert_eq!(Widths::restore(&w.snapshot()).drawer, Some(240.0));
    assert_eq!(Widths::restore(&Widths::default().snapshot()).drawer, None);
}

/// The side panel's fold and Home's tick are the user's: they
/// round-trip through the layout's file in a section of their own, and a
/// file without them keeps the side panel open and resumes the workspace.
#[test]
fn the_frames_settings_round_trip_through_the_ini() {
    let read = |text: &str| {
        let mut f = Frame::default();
        f.read_ini(text);
        (f.aside_folded, f.start_hidden)
    };
    for (aside_folded, start_hidden) in [(true, false), (false, true), (true, true), (false, false)] {
        let f = Frame { aside_folded, start_hidden, ..Frame::default() };
        assert_eq!(read(&format!("[Window][Tags]\nPos=0,0\n\n{}[Studio][Tags]\n", f.ini())), (aside_folded, start_hidden));
    }
    assert_eq!(read(""), (false, true));
    assert_eq!(read("[Studio][Tags]\nAsideFolded=1\nStartHidden=0\n"), (false, true), "only its own section counts");
}
