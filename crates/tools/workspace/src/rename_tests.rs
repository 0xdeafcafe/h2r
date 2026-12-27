use std::fs;
use std::path::PathBuf;

use super::*;
use crate::importer::{Importer, Options, PngImporter, into_package};
use crate::pixels::Doc;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("h2-rename-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("edits")).unwrap();
        fs::write(dir.join(MANIFEST_FILE), "[package]\nformat = 1\nid = \"mine\"\nname = \"mine\"\n").unwrap();
        Dir(dir)
    }

    fn text(&self, file: &str) -> String {
        fs::read_to_string(self.0.join(file)).unwrap()
    }

    fn picture(&self, tag: &str) -> usize {
        let png = Doc::new(4, 4, vec![7; 64]).unwrap().png().unwrap();
        let made = PngImporter.import("x.png".as_ref(), &png, &Options { tag: tag.into(), class: None }).unwrap();
        into_package(&self.0, "mine", &made).unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn only_the_whole_path_is_the_name() {
    let to = |text: &str| renamed(text, r"a\moss", r"a\fern");
    assert_eq!(to(r"value: bitm:a\moss, from: x").as_deref(), Some(r"value: bitm:a\fern, from: x"));
    assert_eq!(to("v: bitm:a\\moss # was\n").as_deref(), Some("v: bitm:a\\fern # was\n"));
    assert_eq!(to(r#"{"v": "tag:bitm:a\\moss"}"#).as_deref(), Some(r#"{"v": "tag:bitm:a\\fern"}"#));
    for other in [r"bitm:a\moss_wet", r"bitm:a\moss wall", r"bitm:a\moss\b", r"shad:a\moss", r"bitm:b\a\moss"] {
        assert_eq!(to(other), None, "{other}");
    }
    assert!(names(r"'bitm:a\moss'", r"a\moss"));
}

#[test]
fn what_names_a_picture_follows_its_new_name() {
    let d = Dir::new("follows");
    let n = d.picture(r"walls\moss");
    let layers = Doc::new(4, 4, vec![9; 64]).unwrap().files("moss").unwrap();
    fs::create_dir_all(d.0.join("sources")).unwrap();
    for (file, bytes) in &layers {
        fs::write(d.0.join(file), bytes).unwrap();
    }
    // Any file of the package that names it.
    fs::write(d.0.join("edits/a.yaml"), "- value: 'bitm:walls\\moss'\n- value: 'bitm:walls\\moss_wet'\n").unwrap();
    let mut toml = d.text(MANIFEST_FILE);
    toml += "\n[[item]]\nkind = \"data\"\nsource = \"edits/a.yaml\"\n";
    fs::write(d.0.join(MANIFEST_FILE), toml).unwrap();

    let done = rename_picture(&d.0, n, "walls/fern").unwrap();
    assert_eq!((done.tag.as_str(), done.source.as_str()), (r"walls\fern", "bitmaps/fern.png"));
    assert_eq!(done.named, ["edits/a.yaml"]);
    assert_eq!(d.text("edits/a.yaml"), "- value: 'bitm:walls\\fern'\n- value: 'bitm:walls\\moss_wet'\n");
    let read = |file: &str| fs::read(d.0.join(file)).ok();
    assert!(Doc::load("fern", &read).unwrap().is_some(), "the layers are its own still");
    assert!(Doc::load("moss", &read).unwrap().is_none());
    assert!(read("bitmaps/moss.png").is_none() && read("sources/moss.layer0.png").is_none());
    let loaded = crate::Loaded::from_dir(&d.0).unwrap();
    assert_eq!(loaded.package.lock.to_toml(), d.text(LOCK_FILE));

    // To another folder nothing moves.
    let done = rename_picture(&d.0, n, r"floors\fern").unwrap();
    assert_eq!(done.source, "bitmaps/fern.png");
}

#[test]
fn layers_follow_to_a_folder_and_past_another_picture_of_that_name() {
    let d = Dir::new("layers");
    let (a, b) = (d.picture(r"walls\moss"), d.picture(r"walls\fern"));
    fs::create_dir_all(d.0.join("sources")).unwrap();
    let keep = |shade: u8, name: &str, tag: &str| {
        for (file, bytes) in Doc::new(4, 4, vec![shade; 64]).unwrap().files_of(name, tag).unwrap().into_iter().skip(1) {
            fs::write(d.0.join(file), bytes).unwrap();
        }
    };
    keep(9, "moss", r"bitm:walls\moss");
    keep(8, "fern", r"bitm:walls\fern");
    let kept = |tag: &str| {
        let home = Names::read(&d.0).unwrap().item(tag).unwrap();
        let read = |file: &str| fs::read(d.0.join(file)).ok();
        let doc = Doc::load(&home.name, &read).unwrap().unwrap();
        (home.name, home.ours, doc.composite()[0])
    };
    rename_picture(&d.0, a, r"floors\moss").unwrap();
    assert_eq!(kept(r"floors\moss"), ("moss".into(), true, 9));
    rename_picture(&d.0, a, r"floors\fern").unwrap();
    assert_eq!(kept(r"floors\fern"), ("fern-2".into(), true, 9));
    assert_eq!(kept(r"walls\fern"), ("fern".into(), true, 8));
    assert!(!d.0.join("sources/moss.pixels.json").exists());
    rename_picture(&d.0, b, r"walls\ivy").unwrap();
    assert_eq!(kept(r"walls\ivy"), ("ivy".into(), true, 8));
    assert_eq!(kept(r"floors\fern").0, "fern-2");
}

#[test]
fn a_name_that_is_taken_changes_nothing() {
    let d = Dir::new("taken");
    let (a, _) = (d.picture(r"walls\moss"), d.picture(r"walls\fern"));
    let was = d.text(MANIFEST_FILE);
    assert!(rename_picture(&d.0, a, r"walls\fern").is_err());
    assert!(rename_picture(&d.0, a, r"..\fern").is_err());
    assert!(rename_picture(&d.0, 9, r"walls\ivy").is_err());
    assert_eq!(d.text(MANIFEST_FILE), was);
    // A PNG of that name in another folder of tags is another file.
    let done = rename_picture(&d.0, a, r"floors\fern").unwrap();
    assert_eq!(done.source, "bitmaps/fern-2.png");
    assert!(d.0.join("bitmaps/fern.png").exists());
}
