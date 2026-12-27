//! Pictures of one name in one package (invented tags, no game data).
use std::fs;

use content::package::MapScope;

use super::*;
use crate::importer::{Importer, Options, PngImporter, into_package};
use crate::patches::{Patch, RawOp};

const MOSS: &str = r"walls\moss";
const OTHER: &str = r"floors\moss";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Dir {
    fn new(name: &str) -> Dir {
        let id = std::process::id();
        let dir = std::env::temp_dir().join(format!("h2-picture-names-{name}-{id}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sources")).unwrap();
        let manifest = "[package]\nformat = 1\nid = \"mine\"\nname = \"mine\"\n";
        fs::write(dir.join(MANIFEST_FILE), manifest).unwrap();
        Dir(dir)
    }

    fn names(&self) -> Names {
        Names::read(&self.0).unwrap()
    }

    /// The package adds a picture of one shade, at a PNG of its own.
    fn adds(&self, tag: &str, shade: u8) {
        let png = flat(shade).png().unwrap();
        let options = Options {
            tag: tag.into(),
            class: None,
        };
        let mut made = PngImporter
            .import("x.png".as_ref(), &png, &options)
            .unwrap();
        made.source = format!("bitmaps/{}.png", tag.replace('\\', "_"));
        into_package(&self.0, "mine", &made).unwrap();
    }

    fn patches(&self, all: &[(&str, &str, &str)]) {
        let list = all.iter().enumerate().map(|(n, (tag, level, name))| Patch {
            id: format!("p-{n}"),
            label: None,
            tag: format!("bitm:{tag}"),
            maps: only(level),
            on: true,
            block: Vec::new(),
            set: Vec::new(),
            raw: Some(RawOp {
                image: Some(0),
                source: source_path(name),
                inputs: Vec::new(),
                was: None,
            }),
            new: None,
            take: None,
        });
        let list: Vec<Patch> = list.collect();
        fs::write(self.0.join(patches::FILE), patches::text(&list).unwrap()).unwrap();
    }

    fn keeps(&self, files: Vec<(String, Vec<u8>)>) {
        for (file, bytes) in files {
            fs::write(self.0.join(file), bytes).unwrap();
        }
    }
}

fn flat(shade: u8) -> Doc {
    Doc::new(4, 4, [shade, shade, shade, 255].repeat(16)).unwrap()
}

fn only(level: &str) -> Maps {
    match level {
        "" => Maps::Scope(MapScope::All),
        level => Maps::Names(vec![level.to_owned()]),
    }
}

#[test]
fn a_picture_has_the_usual_name_until_another_has_it() {
    let d = Dir::new("usual");
    let every = only("");
    assert_eq!(d.names().for_patch(MOSS, 0, &every), "moss");
    assert_eq!(d.names().for_patch(MOSS, 2, &every), "moss.image2");
    assert_eq!(d.names().patch(MOSS, 0, None), None);

    d.keeps(flat(1).files_of("moss", MOSS).unwrap());
    d.patches(&[(MOSS, "", "moss")]);
    let names = d.names();
    assert_eq!(names.for_patch(MOSS, 0, &every), "moss");
    assert_eq!(names.for_patch(OTHER, 0, &every), "moss-2");
    assert_eq!(names.for_patch(OTHER, 1, &every), "moss.image1");
    assert_eq!(names.patch(OTHER, 0, None), None);

    // Each finds its own after that.
    d.keeps(flat(2).files_of("moss-2", OTHER).unwrap());
    d.patches(&[(MOSS, "", "moss"), (OTHER, "", "moss-2")]);
    let names = d.names();
    let name = |tag: &str| names.patch(tag, 0, None).unwrap().name;
    assert_eq!((name(MOSS), name(OTHER)), ("moss".into(), "moss-2".into()));
    assert_eq!(names.for_patch(OTHER, 0, &every), "moss-2");
    assert_eq!(names.for_patch(r"third\MOSS", 0, &every), "MOSS-3");
}

#[test]
fn a_picture_changed_another_way_in_another_level_is_another_s() {
    let d = Dir::new("levels");
    d.keeps(flat(1).files_of("moss", MOSS).unwrap());
    d.patches(&[(MOSS, "lockout", "moss")]);
    let names = d.names();
    assert_eq!(names.for_patch(MOSS, 0, &only("lockout")), "moss");
    assert_eq!(names.for_patch(MOSS, 0, &only("midship")), "moss-2");
    assert_eq!(names.patch(MOSS, 0, Some("midship")), None);
    assert_eq!(names.patch(MOSS, 0, Some("lockout")).unwrap().name, "moss");

    // The last that changes a level is what the level has.
    d.patches(&[(MOSS, "", "moss"), (MOSS, "midship", "moss-2")]);
    let names = d.names();
    let name = |level| names.patch(MOSS, 0, Some(level)).unwrap().name;
    assert_eq!(
        (name("lockout"), name("midship")),
        ("moss".into(), "moss-2".into())
    );
}

/// Lists of layers with no tag in them, as they were written once.
#[test]
fn layers_that_name_no_picture_are_the_one_s_they_make() {
    let d = Dir::new("untold");
    d.keeps(flat(1).files("moss").unwrap());
    let orphan = d.names().patch(MOSS, 0, None).unwrap();
    assert!(orphan.ours && orphan.name == "moss");
    d.adds(MOSS, 7);
    // The only one of its name has them, whatever they show.
    assert!(d.names().item(MOSS).unwrap().ours);
    assert_eq!(d.names().for_item(MOSS), "moss");

    // One of two has the ones that make its PNG.
    d.adds(OTHER, 1);
    let names = d.names();
    assert!(!names.item(MOSS).unwrap().ours);
    assert!(names.item(OTHER).unwrap().ours);
    assert_eq!(names.for_item(MOSS), "moss-2");
    assert_eq!(names.for_item(OTHER), "moss");
    assert!(names.is_others("moss", MOSS) && !names.is_others("moss", OTHER));
    assert_eq!(names.unused(r"new\moss"), "moss-2");

    // A patch that is with them has its own PNG.
    d.keeps(vec![(source_path("moss"), flat(3).png().unwrap())]);
    d.patches(&[(r"game\moss", "", "moss")]);
    let names = d.names();
    let home = names.patch(r"game\moss", 0, None).unwrap();
    assert!(!home.ours && home.png == "sources/moss.png");
    assert_eq!(names.for_patch(r"game\moss", 0, &only("")), "moss-2");
}

#[test]
fn two_patches_of_one_file_part_when_one_is_saved() {
    let d = Dir::new("part");
    d.keeps(flat(1).files("moss").unwrap());
    d.patches(&[(MOSS, "", "moss"), (OTHER, "", "moss")]);
    let names = d.names();
    for tag in [MOSS, OTHER] {
        let home = names.patch(tag, 0, None).unwrap();
        assert!(home.ours && home.name == "moss", "{tag}");
        assert_eq!(names.for_patch(tag, 0, &only("")), "moss-2");
    }
}

#[test]
fn what_is_not_a_picture_s_layers_is_left() {
    let d = Dir::new("layers");
    let mut files = flat(1).files("moss").unwrap();
    files.extend(flat(1).files("moss.copy1").unwrap());
    files.extend(flat(1).files("moss-2").unwrap());
    d.keeps(files);
    let mut own = layer_files(&d.0, "moss");
    own.sort();
    assert_eq!(own, ["sources/moss.layer0.png", "sources/moss.pixels.json"]);
    let mut all = all_layer_files(&d.0, "moss");
    all.sort();
    let copy = [
        "sources/moss.copy1.layer0.png",
        "sources/moss.copy1.pixels.json",
    ];
    assert_eq!(
        all,
        [
            copy,
            ["sources/moss.layer0.png", "sources/moss.pixels.json"]
        ]
        .concat()
    );
}
