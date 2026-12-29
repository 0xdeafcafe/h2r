use super::*;

#[test]
fn the_record_round_trips_through_yaml() {
    let opts = Options {
        scale: Some(0.01),
        up: Some(Up::Z),
        max_picture: 512,
        ..Options::default()
    };
    let doc = Document::new("/home/me/room.glb", &opts);
    assert_eq!(doc.file, MESH);
    let back = Document::parse(&doc.to_yaml().unwrap()).unwrap();
    assert_eq!(back, doc);
    assert_eq!(back.options().unwrap(), opts);
}

#[test]
fn the_defaults_are_left_out_of_a_short_record() {
    let doc = Document::parse("origin: room.glb\n").unwrap();
    assert_eq!(doc.file, MESH);
    assert_eq!(doc.options().unwrap(), Options::default());
}

#[test]
fn a_bad_up_is_a_read_error() {
    let doc = Document::parse("origin: a.glb\nup: x\n").unwrap();
    assert!(matches!(doc.options(), Err(Error::Read(_))));
}

#[test]
fn an_unknown_key_is_refused() {
    assert!(matches!(
        Document::parse("origin: a.glb\nflip: true\n"),
        Err(Error::Read(_))
    ));
}
