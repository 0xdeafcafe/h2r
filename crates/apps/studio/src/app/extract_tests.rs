use super::*;

#[test]
fn a_tag_path_becomes_folders_under_the_output() {
    let out = Path::new("/tmp/out");
    assert_eq!(base_path(out, "objects\\weapons\\rifle\\rifle"), PathBuf::from("/tmp/out/objects/weapons/rifle/rifle"));
    assert_eq!(base_path(out, "..\\a:b\\c"), PathBuf::from("/tmp/out/a_b/c"));
    assert_eq!(with_suffix(Path::new("/x/rifle"), ".glb"), PathBuf::from("/x/rifle.glb"));
}

#[test]
fn options_read_from_json_keep_their_defaults_and_name_unknown_keys() {
    let o = Options::from_json(&json!({"flac": true, "up": "z", "units": "world", "animations": ["idle"], "variants": "all"})).unwrap();
    assert!(o.flac && o.sound_json);
    assert_eq!((o.up, o.units), (Up::Z, Units::World));
    assert_eq!(o.animations, Some(vec!["idle".to_owned()]));
    assert_eq!(o.variants, None);
    assert_eq!(Options::from_json(&o.json()).unwrap(), o, "json round-trips");
    let e = Options::from_json(&json!({"colour": 1})).unwrap_err();
    assert!(e.contains("colour") && e.contains("flac"), "{e}");
    assert!(Options::from_json(&json!({"up": "x"})).unwrap_err().contains("y, z"));
}

#[test]
fn the_default_frame_is_gltf_y_up_in_metres() {
    let o = Options::default();
    // Game Z up is glTF Y up; game +Y (left) is glTF -Z.
    assert_eq!(o.point([1.0, 2.0, 3.0]), [WORLD_UNIT_M, 3.0 * WORLD_UNIT_M, -2.0 * WORLD_UNIT_M]);
    let z = Options { up: Up::Z, units: Units::World, ..Options::default() };
    assert_eq!(z.point([1.0, 2.0, 3.0]), [1.0, 2.0, 3.0]);
}

#[test]
fn the_filter_takes_folder_words_and_kinds() {
    let item = |name: &str, kind| Item { tag: TagId(1), id: name.into(), name: name.into(), group: "snd!".into(), kind };
    let items = vec![item("sound\\weapons\\rifle\\fire", Kind::Sound), item("objects\\weapons\\rifle\\rifle", Kind::Model)];
    assert_eq!(filter(items.clone(), "weapons/rifle", &[]).len(), 2);
    assert_eq!(filter(items.clone(), "", &[Kind::Model]).len(), 1);
    assert_eq!(filter(items, "sound fire", &[Kind::Model]).len(), 0);
}
