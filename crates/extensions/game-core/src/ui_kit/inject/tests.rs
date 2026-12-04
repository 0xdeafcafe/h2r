//! Offline tests of the injected screens: a synthetic mainmenu whose UI
//! tags are invented here (every byte), the generated `wgit`s decoded with
//! our own decoders and checked as `h2 ui --all` checks a map.

use super::fixture::TEMPLATES;
use super::tag::{Template, screen_block};
use super::*;

#[test]
fn a_screen_id_and_a_tag_name_are_stable_and_distinct_from_retail() {
    assert_eq!(id_of(NAMES[0]), Some(ID_BASE));
    assert_eq!(tag_name("coop.friends"), "ui\\screens\\h2recomp\\coop_friends");
    for id in TEMPLATES {
        assert!(!is_injected_id(id));
    }
    assert_eq!(template::CONTROLS, 39);
    assert_eq!(template::INGAME, 200);
}

#[test]
fn an_animation_style_sets_the_pane_and_list_tracks() {
    let t = Template {
        id: 39,
        root: vec![0; 0x68],
        pane: Some(super::tag::PaneRaw {
            bytes: {
                let mut b = vec![0u8; 0x4c];
                b[2] = 5;
                b
            },
            list: Some(vec![0; 0x18]),
            bitmaps: vec![],
        }),
    };
    let wigl = super::tag::Wigl {
        animations: 30,
        skins: 10,
    };
    let entry = |animation, list| Entry {
        name: "t".into(),
        id: ID_BASE,
        tag: tag_name("t"),
        shape: Shape::List,
        list,
        animation,
    };
    // A slot past the collections is the template's own, as at run time.
    assert_eq!(tracks(TransitionStyle::Retail { pane: 31, rows: 2 }, 30), None);
    assert_eq!(tracks(TransitionStyle::Retail { pane: 23, rows: 24 }, 30), Some((23, 24)));
    assert_eq!(tracks(TransitionStyle::Off, 30), Some((0, 0)));
    assert_eq!(tracks(TransitionStyle::Default, 30), None);
    let b = screen_block(
        &entry(TransitionStyle::Retail { pane: 23, rows: 24 }, ListPlace::Controls),
        &t,
        &wigl,
    )
    .unwrap();
    let pane = match &b.fixups.iter().find(|f| f.offset == 0x20).unwrap().kind {
        map::build::FixupKind::Block { count: 1, child } => child,
        other => panic!("{other:?}"),
    };
    assert_eq!(&pane.bytes[2..4], 23u16.to_le_bytes());
    let list = match &pane.fixups.iter().find(|f| f.offset == 0x0c).unwrap().kind {
        map::build::FixupKind::Block { count: 1, child } => child,
        other => panic!("{other:?}"),
    };
    assert_eq!(&list.bytes[0xc..0xe], 24u16.to_le_bytes());
    // A skin the map lacks is a named error, not a quiet fallback.
    let far = ListPlace::Moved {
        skin: 10,
        anchor: [0, 0],
        bitmaps_left_of: 0,
        visible: 0,
    };
    let why = screen_block(&entry(TransitionStyle::Default, far), &t, &wigl).unwrap_err();
    assert!(why.contains("skin 10") && why.starts_with("t:"), "{why}");
    // A template with no pane cannot make one.
    let bare = Template { pane: None, ..t };
    assert!(
        screen_block(&entry(TransitionStyle::Off, ListPlace::Controls), &bare, &wigl)
            .unwrap_err()
            .contains("no pane")
    );
}

#[test]
fn the_kind_of_a_doc_picks_the_shape_and_the_template() {
    assert_eq!(entry("coop").unwrap().shape, Shape::List);
    assert_eq!(
        entry("kit.dialog").unwrap().shape,
        Shape::Dialog { base: 222 },
        "settings: Quick Options"
    );
    assert_eq!(entry("kit.dialog.large").unwrap().shape, Shape::Dialog { base: 240 });
    assert_eq!(entry("kit.picker").unwrap().shape, Shape::Dialog { base: 223 });
    assert_eq!(entry("coop").unwrap().templates(), vec![39, 200]);
    assert_eq!(entry("kit.picker").unwrap().templates(), vec![223]);
    assert!(entry("no such screen").unwrap_err().contains("NAMES"));
    // Only a list screen opens on its tag.
    assert_eq!(list_id("coop"), id_of("coop"));
    assert_eq!(list_id("kit.dialog"), None);
}
