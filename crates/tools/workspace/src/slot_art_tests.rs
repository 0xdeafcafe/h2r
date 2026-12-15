//! One PNG into one material slot, on an invented map: a shader whose
//! slot 1 draws image 1 (4 by 2) of a retail bitmap. The PNG is made here;
//! no disc art.
use std::path::{Path, PathBuf};

use map::build::TagSet;
use tags::defs::{Defs, default_record, to_built};
use tags::{PixelFormat, TextureKind};

use super::*;
use crate::bitmap_images::tests::{png_bytes, retail};
use crate::build::build;
use crate::tests::{base, cc, edits, target};
use crate::{Loaded, check_package};

const PIC: &str = "invented\\ui\\pics";
const SHADER: &str = "invented\\shaders\\floor";

/// Slot 0 names no bitmap; slot 1 names `PIC` and draws its image 1.
const SETUP: &str = "- tag: 'shad:invented\\shaders\\floor'
  block:
    - {path: postprocess, op: add}
    - {path: 'postprocess[0].bitmaps', op: add}
    - {path: 'postprocess[0].bitmaps', op: add}
  set:
    - {path: 'postprocess[0].bitmaps[1].bitmap', value: 'bitm:invented\\ui\\pics'}
    - {path: 'postprocess[0].bitmaps[1].image', value: 1}
";

/// The retail map: a bitmap of two images (8 by 8, then 4 by 2) and the
/// shader above.
fn retail_map() -> TagSet {
    let mut set = base();
    set.add_group(cc(b"shad"), None, None);
    set.add_group(cc(b"bitm"), None, None);
    retail(&mut set, PIC, &[(8, 8), (4, 2)]);
    let def = Defs::builtin().group(cc(b"shad")).unwrap();
    let block = to_built(def, &default_record(def), &mut |_| None).unwrap();
    set.add_tag(cc(b"shad"), SHADER, map::build::TagPayload::Built(block))
        .unwrap();
    build(&mut set, &[edits("setup", &[], SETUP)], &target(), None).unwrap();
    set
}

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("h2-slot-art-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(content::package::MANIFEST_FILE),
            "[package]\nformat = 1\nid = \"mine\"\nname = \"mine\"\n",
        )
        .unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn picked(set: &TagSet, slot: usize) -> Result<SlotTarget, String> {
    pick(&facts_from_set(set, SHADER, slot)?).map_err(|e| e.to_string())
}

/// The package as a second install gets it: the manifest, the lock and the
/// files the manifest names, copied to a directory of its own.
fn export(from: &Path, to: &Path) {
    let loaded = Loaded::from_dir(from).unwrap();
    for name in [content::package::MANIFEST_FILE, content::package::LOCK_FILE] {
        std::fs::copy(from.join(name), to.join(name)).unwrap();
    }
    for name in loaded.files.keys() {
        let at = to.join(name);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, &loaded.files[name]).unwrap();
    }
}

fn slot_image(set: &TagSet) -> i64 {
    let facts = facts_from_set(set, SHADER, 1).unwrap();
    i64::from(facts.image)
}

#[test]
fn import_package_and_a_clean_rebuild_are_byte_equal() {
    let png = png_bytes(16, 16, 9);
    let retail_set = retail_map();
    assert_eq!(slot_image(&retail_set), 1);

    // The picker reads the slot: image 1 of the bitmap, 4 by 2.
    let t = picked(&retail_set, 1).unwrap();
    assert_eq!(
        (t.like, t.was, t.index, t.width, t.height, t.format),
        (1, 1, 2, 4, 2, PixelFormat::Argb8888)
    );

    // Import into a package, then build it onto the retail map.
    let mine = Dir::new("mine");
    let scope = content::package::Maps::Names(vec![target().name.to_owned()]);
    let written = into_package(&mine.0, "mine", &t, "My Art!", &png, scope.clone()).unwrap();
    assert_eq!(
        (written.art.as_str(), written.items),
        ("art/My_Art_.png", [0, 1])
    );
    let loaded = Loaded::from_dir(&mine.0).unwrap();
    assert!(loaded.package.manifest.items.iter().all(|i| i.maps == scope));
    assert!(check_package(&loaded).is_empty());
    let mut other = retail_map();
    build(
        &mut other,
        std::slice::from_ref(&loaded),
        &crate::Target { name: "another_map", ..target() },
        None,
    )
    .unwrap();
    assert_eq!(other, retail_set);
    let mut built = retail_map();
    let raws = built.raw.len();
    let report = build(&mut built, &[loaded], &target(), None).unwrap();
    assert_eq!(report.images.len(), 1);
    assert_eq!(
        (report.images[0].bitmap.as_str(), report.images[0].index),
        (PIC, 2)
    );
    // The slot draws the new image; the bitmap has it after the retail two.
    assert_eq!(slot_image(&built), 2);
    assert_eq!(
        facts_from_set(&built, SHADER, 1)
            .unwrap()
            .bitmap
            .unwrap()
            .images
            .len(),
        3
    );
    assert_eq!(built.raw.len(), raws + 1);
    assert_ne!(built, retail_set);

    // Export it, and rebuild on a second install's data dir over the same
    // retail map: the same tags and the same bytes.
    let theirs = Dir::new("theirs");
    export(&mine.0, &theirs.0);
    for name in [
        content::package::MANIFEST_FILE,
        content::package::LOCK_FILE,
        "art/My_Art_.png",
        "edits/My_Art_.yaml",
    ] {
        assert_eq!(
            std::fs::read(mine.0.join(name)).unwrap(),
            std::fs::read(theirs.0.join(name)).unwrap(),
            "{name}"
        );
    }
    let loaded = Loaded::from_dir(&theirs.0).unwrap();
    assert!(check_package(&loaded).is_empty());
    let mut rebuilt = retail_map();
    build(&mut rebuilt, &[loaded], &target(), None).unwrap();
    assert_eq!(rebuilt, built);
}

#[test]
fn the_picker_refuses_what_it_cannot_take_by_name() {
    let set = retail_map();
    let facts = facts_from_set(&set, SHADER, 1).unwrap();

    let why = |f: &SlotFacts| pick(f).unwrap_err().to_string();
    // A slot the shader lacks, and a slot that names no bitmap.
    let err = picked(&set, 2).unwrap_err();
    assert!(
        err.contains("2 bitmap slots") && err.contains("no slot 2"),
        "{err}"
    );
    let err = picked(&set, 0).unwrap_err();
    assert!(
        err.contains("slot 0") && err.contains("names no bitmap"),
        "{err}"
    );
    assert!(
        facts_from_set(&set, "invented\\nothing", 0)
            .unwrap_err()
            .contains("no shader")
    );

    // A cube, a format Studio does not write, a lower mip only.
    let mut f = facts.clone();
    f.bitmap.as_mut().unwrap().images[1].kind = TextureKind::Cube;
    let err = why(&f);
    assert!(
        err.contains("image 1") && err.contains(PIC) && err.contains("Cube"),
        "{err}"
    );

    let mut f = facts.clone();
    let odd = [PixelFormat::P8, PixelFormat::ArgbF32, PixelFormat::V8U8]
        .into_iter()
        .find(|p| !writable(*p))
        .expect("a format that is not written");
    f.bitmap.as_mut().unwrap().images[1].format = odd;
    let err = why(&f);
    assert!(
        err.contains("not a picture format") && err.contains(&format!("{odd:?}")),
        "{err}"
    );

    let mut f = facts.clone();
    f.bitmap.as_mut().unwrap().images[1].wire.lod_sizes[0] = 0;
    assert!(why(&f).contains("only a lower mip"), "{}", why(&f));

    // The engine wraps the image by the count: image 3 of 2 is image 1.
    let mut f = facts;
    f.image = 3;
    assert_eq!(pick(&f).unwrap().like, 1);
}

#[test]
fn a_second_art_for_one_bitmap_and_a_bad_png_are_refused_and_leave_nothing() {
    let set = retail_map();
    let t = picked(&set, 1).unwrap();
    let png = png_bytes(4, 2, 1);
    let dir = Dir::new("refuse");

    let err = into_package(&dir.0, "mine", &t, "a", b"not a png", Default::default()).unwrap_err();
    assert!(
        err.message().contains("the art") && err.message().contains("not a PNG"),
        "{err}"
    );
    assert!(!dir.0.join("art").exists() && !dir.0.join("edits").exists());

    into_package(&dir.0, "mine", &t, "a", &png, Default::default()).unwrap();
    let manifest = std::fs::read(dir.0.join(content::package::MANIFEST_FILE)).unwrap();
    let err = into_package(&dir.0, "mine", &t, "b", &png, Default::default()).unwrap_err();
    assert!(
        err.message().contains("adds images to") && err.message().contains(PIC),
        "{err}"
    );
    assert!(!dir.0.join("art/b.png").exists() && !dir.0.join("edits/b.yaml").exists());
    assert_eq!(
        std::fs::read(dir.0.join(content::package::MANIFEST_FILE)).unwrap(),
        manifest
    );
}

#[test]
fn the_preview_returns_both_images_at_the_mip_and_native_size() {
    let set = retail_map();
    let t = picked(&set, 1).unwrap();
    let before = Picture {
        width: 4,
        height: 2,
        rgba: vec![40; 4 * 2 * 4],
    };
    let png = png_bytes(16, 16, 9);

    // Native size, as a HUD bitmap draws.
    let p = preview(&t, &before, &png, 0).unwrap();
    assert_eq!(p.mip, 0);
    assert_eq!((p.before.width, p.before.height), (4, 2));
    assert_eq!((p.after.width, p.after.height), (4, 2));
    assert_eq!(p.before, before);
    assert_ne!(p.after.rgba, p.before.rgba);

    // The after image is the build's fit: the same pixels the build stores.
    let art = decode(&png).unwrap();
    let fitted = fit(
        &art.rgba,
        16,
        16,
        4,
        2,
        Some(PixelFormat::Argb8888),
        Alpha::Auto,
    )
    .unwrap();
    assert_eq!(p.after.rgba, fitted.rgba);
    assert_eq!(
        png_of(&p.after).map(|b| decode(&b).unwrap()),
        Ok(p.after.clone())
    );

    // A lower mip halves both; one the image does not store is refused.
    let mut deeper = t.clone();
    deeper.mips = 1;
    let p = preview(&deeper, &before, &png, 1).unwrap();
    assert_eq!((p.before.width, p.before.height), (2, 1));
    assert_eq!((p.after.width, p.after.height), (2, 1));
    assert!(preview(&t, &before, &png, 1).unwrap_err().contains("mip 1"));
    assert!(
        preview(
            &t,
            &Picture {
                width: 2,
                height: 2,
                rgba: vec![0; 16]
            },
            &png,
            0
        )
        .is_err()
    );
    assert_eq!(mip_for(&deeper, 4), 0);
    assert_eq!(mip_for(&deeper, 2), 1);
}
