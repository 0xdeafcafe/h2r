//! The importers' one signature (`crate::importer`): each importer on an
//! invented source, its refusals by name, and the write into a package.
//! The clips and pictures are invented here; no disc bytes.
use std::path::{Path, PathBuf};

use content::package::Kind;

use crate::import::DEFAULT_CLASS;
use crate::import_tests::{sines, wav_of};
use crate::importer::{
    ImportRefusal, Importer, Options, PngImporter, WavImporter, importer_for, into_package,
};
use crate::{Loaded, check_package};

/// A `w` by `h` RGB PNG of a gradient.
fn png_of(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        let px: Vec<u8> = (0..w * h)
            .flat_map(|i| [(i % 256) as u8, (i / 3 % 256) as u8, 7])
            .collect();
        writer.write_image_data(&px).unwrap();
    }
    out
}

fn options(tag: &str, class: Option<&str>) -> Options {
    Options {
        tag: tag.into(),
        class: class.map(str::to_owned),
    }
}

/// A new empty local package directory under the temp dir.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("h2-importer-{name}-{}", std::process::id()));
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

#[test]
fn the_wav_importer_makes_a_sound_item_and_says_what_the_build_writes() {
    let wav = wav_of(&sines(1, 44_100, 4410));
    let made = WavImporter
        .import(Path::new("boing.wav"), &wav, &options("sounds/boing", None))
        .unwrap();
    assert_eq!((made.key.group, made.key.path.as_str()), (map::FourCC(*b"snd!"), "sounds\\boing"));
    assert_eq!(made.kind, Kind::Sound);
    assert_eq!(made.source, "sounds/boing.wav");
    assert_eq!(made.bytes, wav);
    assert_eq!(made.sidecar, None);
    assert_eq!(made.summary["class"], DEFAULT_CLASS);
    assert_eq!(made.summary["rate"], 44_100);
    assert_eq!(made.summary["frames"], 4410);
    assert_eq!(made.summary["duration_ms"], 100);

    // A class makes the sidecar beside the WAV.
    let loud = WavImporter
        .import(
            Path::new("boing.wav"),
            &wav,
            &options("sounds\\boing", Some("weapon_fire")),
        )
        .unwrap();
    assert_eq!(
        loud.sidecar,
        Some(("sounds/boing.sound.yaml".into(), "class: weapon_fire\n".into()))
    );
    assert_eq!(loud.summary["mouth"], false);
    // A line somebody says has the mouth heard in it too.
    let said = WavImporter
        .import(Path::new("hello.wav"), &wav, &options("sounds\\hello", Some("mission_dialog")))
        .unwrap();
    assert_eq!(said.summary["mouth"], true);
    let doc = sound_edit::SoundDoc::from_yaml(&said.sidecar.unwrap().1).unwrap();
    assert_eq!(doc.class.as_deref(), Some("mission_dialog"));
    assert!(!doc.mouth.is_none());
}

#[test]
fn the_wav_importer_refuses_by_name() {
    let wav = wav_of(&sines(1, 22_050, 100));
    let refusal = |bytes: &[u8], o: Options| {
        WavImporter
            .import(Path::new("x.wav"), bytes, &o)
            .unwrap_err()
    };
    assert!(matches!(
        refusal(b"not a wav", options("s", None)),
        ImportRefusal::Refused(m) if m.contains("x.wav") && m.contains("RIFF")
    ));
    assert!(matches!(
        refusal(&wav, options("..\\s", None)),
        ImportRefusal::Params(m) if m.contains("not a tag path")
    ));
    assert!(matches!(
        refusal(&wav, options("", None)),
        ImportRefusal::Params(_)
    ));
    assert!(matches!(
        refusal(&wav, options("s", Some("nope"))),
        ImportRefusal::Params(m) if m.contains("weapon_fire")
    ));
}

#[test]
fn the_png_importer_makes_a_bitmap_item_of_the_pictures_size() {
    let png = png_of(8, 4);
    let made = PngImporter
        .import(Path::new("pic.png"), &png, &options("ui/pic", None))
        .unwrap();
    assert_eq!((made.key.group, made.key.path.as_str()), (map::FourCC(*b"bitm"), "ui\\pic"));
    assert_eq!(made.kind, Kind::Bitmap);
    assert_eq!(made.source, "bitmaps/pic.png");
    assert_eq!(made.bytes, png);
    assert_eq!(made.summary["width"], 8);
    assert_eq!(made.summary["height"], 4);
    // A row is padded to 64 bytes.
    assert_eq!(made.summary["bytes"], 64 * 4);
    assert_eq!(made.summary["format"], "argb8888");
    assert_eq!(made.summary["mips"], 1);

    let wall = PngImporter.import(Path::new("pic.png"), &png, &options("walls/pic", None)).unwrap();
    assert_eq!(wall.summary["mips"], 4);
    assert!(wall.summary["format"].as_str().unwrap().starts_with("dxt"));
}

#[test]
fn the_png_importer_refuses_by_name() {
    let err = PngImporter
        .import(Path::new("pic.png"), b"not a png", &options("ui\\pic", None))
        .unwrap_err();
    assert!(matches!(&err, ImportRefusal::Refused(m) if m.contains("pic.png")), "{err}");
    let err = PngImporter
        .import(Path::new("pic.png"), &png_of(2, 2), &options("\\rooted", None))
        .unwrap_err();
    assert!(matches!(err, ImportRefusal::Params(_)));
}

#[test]
fn a_file_goes_to_the_importer_its_extension_names() {
    assert_eq!(importer_for(Path::new("a/b.WAV")).map(Importer::name), Some("wav"));
    assert_eq!(importer_for(Path::new("b.png")).map(Importer::name), Some("png"));
    assert!(importer_for(Path::new("b.ogg")).is_none());
    assert_eq!(WavImporter.default_tag("boing"), "sounds\\boing");
    assert_eq!(PngImporter.default_tag("pic"), "bitmaps\\pic");
}

#[test]
fn into_package_writes_the_files_the_items_and_the_lock_and_refuses_a_repeat() {
    let dir = Dir::new("into");
    let wav = wav_of(&sines(2, 22_050, 300));
    let sound = WavImporter
        .import(Path::new("a.wav"), &wav, &options("sounds\\a", Some("ui")))
        .unwrap();
    assert_eq!(into_package(&dir.0, "mine", &sound), Ok(0));
    let pic = PngImporter
        .import(Path::new("p.png"), &png_of(4, 4), &options("ui\\p", None))
        .unwrap();
    // The sound added two items (the WAV, its sidecar).
    assert_eq!(into_package(&dir.0, "mine", &pic), Ok(2));

    let loaded = Loaded::from_dir(&dir.0).expect("the package reads");
    let kinds: Vec<Kind> = loaded.package.manifest.items.iter().map(|i| i.kind).collect();
    assert_eq!(kinds, [Kind::Sound, Kind::Data, Kind::Bitmap]);
    assert!(dir.0.join("sounds/a.wav").is_file());
    assert!(dir.0.join("sounds/a.sound.yaml").is_file());
    assert!(dir.0.join("bitmaps/p.png").is_file());
    assert!(dir.0.join(content::package::LOCK_FILE).is_file());
    assert_eq!(check_package(&loaded), vec![]);

    // The same tag again, and the same source file, are refused by name.
    let again = into_package(&dir.0, "mine", &pic).unwrap_err();
    assert!(matches!(&again, ImportRefusal::Refused(m) if m.contains("adds bitm:ui\\p already")), "{again}");
}
