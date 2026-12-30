//! Smaller copies of a package's own picture and of the invented textured
//! map's floor (no game data).
use std::path::PathBuf;

use ::workspace::pixels::Brush;
use bitmap_edit::{Document, Place};
use content::package::{MANIFEST_FILE, Manifest};
use scenario_edit::fixture;
use tags::PixelFormat;

use super::*;
use crate::app::pixels::Pen;
use crate::app::{Doc as Shown, tag_api, tag_tests};

const MOSS: &str = r"bitm:halo2\user\mine-00000001\textures\moss";
const FLOOR: &str = r"bitm:levels\test\bitmaps\floor";
const GREY: [u8; 4] = [90, 100, 110, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Temp {
    fn new(name: &str) -> Temp {
        let id = std::process::id();
        let t = Temp(std::env::temp_dir().join(format!("h2s-picture-copies-{name}-{id}")));
        let _ = std::fs::remove_dir_all(&t.0);
        let dir = t.mine();
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = "[package]\nformat = 1\nid = \"mine\"\nname = \"mine\"\nspace = \"mine-00000001\"\n";
        std::fs::write(dir.join(MANIFEST_FILE), manifest).unwrap();
        t
    }

    fn mine(&self) -> PathBuf {
        self.0.join("data/packages/mine")
    }

    fn has(&self, file: &str) -> bool {
        self.mine().join(file).exists()
    }

    fn pixel(&self, file: &str, [x, y]: [usize; 2]) -> [u8; 4] {
        let png = std::fs::read(self.mine().join(file)).unwrap();
        let p = ::workspace::decode_png(&png).unwrap();
        let at = (y * usize::from(p.width) + x) * 4;
        p.rgba[at..at + 4].try_into().unwrap()
    }

    /// What the package's only item is built from beside its picture.
    fn inputs(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.mine().join(MANIFEST_FILE)).unwrap();
        let manifest = Manifest::from_toml(&text).unwrap();
        manifest.items[0].inputs.clone()
    }
}

/// A picture of one grey that the package adds, in front.
fn moss(name: &str, (w, h): (u32, u32)) -> (Temp, App, Shown) {
    let t = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    let rgba = GREY.repeat((w * h) as usize);
    let doc = app
        .own_picture_new("mine", r"textures\moss", (w, h), &rgba)
        .unwrap();
    app.own_picture_show(doc).unwrap();
    app.pixels.brush = Brush {
        size: 1.0,
        hardness: 1.0,
        color: RED,
    };
    (t, app, doc)
}

fn seen(app: &App, x: u32, y: u32) -> [u8; 4] {
    app.pixels.canvas().unwrap().pixel(x, y)
}

fn layers(app: &App) -> usize {
    app.pixels.doc.as_ref().unwrap().layers().len()
}

/// Covers the picture in front with `c`.
fn cover(app: &mut App, c: [u8; 4]) {
    app.picture_edit(None, |d: &mut Document| {
        let (w, h) = (d.width(), d.height());
        d.add_pixels("Cover", w, h, &c.repeat((w * h) as usize), Place::Top)
    })
    .unwrap();
}

#[test]
fn a_copy_is_painted_over_what_the_full_size_makes() {
    let (_t, mut app, doc) = moss("paints", (8, 8));
    assert_eq!(app.picture_copies(), 4);
    app.picture_copy_show(1).unwrap();
    let d = app.pixels.doc.as_ref().unwrap();
    assert_eq!((d.width(), d.height(), app.pixels.copy), (4, 4, 1));
    assert_eq!(
        (app.picture_whole(), app.picture_copies()),
        (Some((8, 8)), 4)
    );

    // What is made stays, whatever is done to it.
    let spoil = app.picture_edit(None, |d| {
        let id = d.nodes()[0].id;
        d.write_pixels(id, d.bounds(), &RED.repeat(16)).map(drop)
    });
    assert_eq!(spoil.unwrap_err(), STAYS);
    assert!(app.picture_edit(None, |d| d.resize(8, 8)).is_err());
    assert_eq!((seen(&app, 0, 0), layers(&app)), (GREY, 1));
    assert!(!app.doc_dirty(doc));

    // A stroke with no layer picked makes one.
    app.pixels_pen(Pen::Brush, &[[1.5, 1.5]]).unwrap();
    assert_eq!(
        (seen(&app, 1, 1), seen(&app, 2, 2), layers(&app)),
        (RED, GREY, 2)
    );
    assert!(app.doc_dirty(doc));
    app.undo_redo_doc(doc, true);
    assert_eq!(seen(&app, 1, 1), GREY);
    app.undo_redo_doc(doc, false);
    assert_eq!(seen(&app, 1, 1), RED);

    // The page asks for its picture each frame, and the copy stays.
    app.own_picture_show(doc).unwrap();
    assert_eq!(app.pixels.copy, 1);

    // It follows the full size, with its paint over that.
    app.picture_copy_show(0).unwrap();
    assert_eq!(
        seen(&app, 1, 1),
        GREY,
        "the full size has no paint of a copy"
    );
    cover(&mut app, GREEN);
    app.picture_copy_show(1).unwrap();
    assert_eq!((seen(&app, 1, 1), seen(&app, 2, 2)), (RED, GREEN));

    assert!(
        app.picture_copy_show(4)
            .unwrap_err()
            .contains("3 smaller copies")
    );
    assert_eq!(
        app.pixels.copy, 0,
        "the full size is in front after a wrong one"
    );
}

#[test]
fn a_copy_s_steps_stay_when_the_full_size_changes() {
    let (_t, mut app, _) = moss("steps", (8, 8));
    app.picture_copy_show(1).unwrap();
    app.pixels_pen(Pen::Brush, &[[1.5, 1.5]]).unwrap();
    app.pixels_pen(Pen::Brush, &[[2.5, 2.5]]).unwrap();
    app.pixels_undo(false).unwrap();
    app.picture_copy_show(0).unwrap();
    cover(&mut app, GREEN);
    app.picture_copy_show(1).unwrap();
    let two = |app: &App| [seen(app, 1, 1), seen(app, 2, 2)];
    assert_eq!(two(&app), [RED, GREEN]);
    assert!(app.pixels_undo(true).unwrap());
    assert_eq!(two(&app), [RED, RED]);
    assert!(app.pixels_undo(false).unwrap() && app.pixels_undo(false).unwrap());
    assert_eq!(two(&app), [GREEN, GREEN]);
}

#[test]
fn a_save_writes_the_copies_that_have_paint() {
    let (t, mut app, doc) = moss("saves", (16, 16));
    app.picture_copy_show(2).unwrap();
    app.save_own_picture(doc);
    assert_eq!(t.inputs(), [""; 0], "nothing is painted on it");

    app.pixels_pen(Pen::Brush, &[[0.5, 1.5]]).unwrap();
    app.save_own_picture(doc);
    assert_eq!(t.inputs(), ["bitmaps/moss.copy2.png"]);
    assert_eq!(t.pixel("bitmaps/moss.copy2.png", [0, 1]), RED);
    assert_eq!(t.pixel("bitmaps/moss.png", [0, 1]), GREY);
    assert!(!app.doc_dirty(doc));
    assert_eq!(
        (app.pixels.copy, seen(&app, 0, 1)),
        (2, RED),
        "it is in front still"
    );

    // Read again, its paint is a layer over what is made.
    app.pixels.forget(MOSS);
    app.own_picture_show(doc).unwrap();
    app.picture_copy_show(2).unwrap();
    assert_eq!((seen(&app, 0, 1), layers(&app)), (RED, 2));
    assert!(!app.doc_dirty(doc));

    // A save of the full size makes it again under the paint.
    app.picture_copy_show(0).unwrap();
    cover(&mut app, GREEN);
    app.save_own_picture(doc);
    assert_eq!(t.pixel("bitmaps/moss.copy2.png", [0, 1]), RED);
    assert_eq!(t.pixel("bitmaps/moss.copy2.png", [1, 1]), GREEN);

    // With no paint it is made by the game's own rule again.
    app.picture_copy_show(2).unwrap();
    app.picture_edit(None, |d| d.remove(d.nodes()[1].id))
        .unwrap();
    app.save_own_picture(doc);
    assert_eq!(t.inputs(), [""; 0]);
    assert!(!t.has("bitmaps/moss.copy2.png") && !t.has("sources/moss.copy2.pixels.json"));
}

/// The game has no pixels of a compressed picture's copies under one block,
/// so those are not painted on, and what was painted on one while it was kept
/// whole is said and stays.
#[test]
fn a_compressed_picture_takes_no_paint_under_one_block() {
    const LAYERS: &str = "sources/moss.copy2.pixels.json";
    let (t, mut app, doc) = moss("blocks", (8, 8));
    let refused = |app: &mut App| app.picture_copy_show(2).unwrap_err();
    // 8 and 4, and it counts 2 and 1.
    assert_eq!((app.picture_copies(), app.picture_copies_kept()), (4, 2));
    assert_eq!(app.picture_copy_why(1), None);
    assert_eq!(app.picture_copy_why(3), Some(UNDER_A_BLOCK));
    assert_eq!(refused(&mut app), UNDER_A_BLOCK);
    assert_eq!((app.pixels.copy, app.picture_unseen_paint()), (0, None));

    // Kept whole, every copy is painted on.
    let whole = Stored {
        format: Some(PixelFormat::Argb8888),
        copies: true,
        ..Stored::WHOLE
    };
    app.own_picture_keep(MOSS, Some(whole)).unwrap();
    assert_eq!((app.picture_copies(), app.picture_copies_kept()), (4, 4));
    app.picture_copy_show(2).unwrap();
    app.pixels_pen(Pen::Brush, &[[0.5, 1.5]]).unwrap();
    app.save_own_picture(doc);
    let png = "bitmaps/moss.copy2.png";
    assert!(t.inputs().iter().any(|f| f == png) && t.has(LAYERS));
    assert_eq!(app.picture_unseen_paint(), None);

    // Compressed again, the paint is out of the game and not gone.
    app.own_picture_keep(MOSS, None).unwrap();
    assert_eq!(app.pixels.copy, 0, "it is in front no more");
    assert_eq!(refused(&mut app), UNDER_A_BLOCK);
    assert_eq!(
        (t.inputs().len(), t.has(png), t.has(LAYERS)),
        (0, false, true)
    );
    app.pixels.forget(MOSS);
    app.own_picture_show(doc).unwrap();
    let said = app.picture_unseen_paint().unwrap();
    assert!(
        said.contains("the copy of 2 by 2") && said.contains(UNDER_A_BLOCK),
        "{said}"
    );
    app.own_picture_keep(MOSS, Some(whole)).unwrap();
    app.picture_copy_show(2).unwrap();
    assert_eq!(seen(&app, 0, 1), RED);
    assert!(t.inputs().iter().any(|f| f == png));
}

/// A package made before has such a copy as a PNG alone: it is said, and a
/// save has it as a layer.
#[test]
fn a_png_under_one_block_becomes_a_layer() {
    let (t, mut app, doc) = moss("blocks-png", (8, 8));
    let png = bitmap_edit::encode_png(2, 2, &RED.repeat(4)).unwrap();
    std::fs::write(t.mine().join("bitmaps/moss.copy2.png"), png).unwrap();
    app.packages_changed();
    assert!(app.picture_unseen_paint().unwrap().contains("2 by 2"));
    cover(&mut app, GREEN);
    app.save_own_picture(doc);
    assert_eq!(
        (t.inputs().len(), t.has("bitmaps/moss.copy2.png")),
        (0, false)
    );
    assert!(t.has("sources/moss.copy2.pixels.json"));
    assert!(app.picture_unseen_paint().unwrap().contains("2 by 2"));
}

#[test]
fn a_picture_is_kept_another_way_and_the_usual_way_again() {
    let (t, mut app, _) = moss("keeps", (8, 8));
    let kept = app.own_kept().unwrap();
    assert_eq!((kept.format, kept.copies), (PixelFormat::Dxt1, 3));
    app.picture_copy_show(1).unwrap();
    app.pixels_pen(Pen::Brush, &[[1.5, 1.5]]).unwrap();

    let way = Stored {
        format: Some(PixelFormat::Argb8888),
        copies: false,
        ..Stored::WHOLE
    };
    let kept = app.own_picture_keep(MOSS, Some(way)).unwrap();
    assert_eq!(
        (kept.format, kept.copies, kept.bytes >= 8 * 8 * 4),
        (PixelFormat::Argb8888, 0, true)
    );
    assert_eq!(t.inputs(), ["bitmaps/moss.stored.toml"]);
    assert_eq!((app.picture_copies(), app.pixels.copy), (1, 0));
    assert_eq!(app.own_stored().unwrap(), (way, true));
    // What was painted on a copy is there when they are kept again.
    app.own_picture_keep(MOSS, None).unwrap();
    assert!(!t.has("bitmaps/moss.stored.toml"));
    assert_eq!(app.picture_copies(), 4);
    app.picture_copy_show(1).unwrap();
    assert_eq!(seen(&app, 1, 1), RED);
}

#[test]
fn bumps_are_kept_by_the_games_list_or_whole() {
    const BUMPS: &str = r"bitm:halo2\user\mine-00000001\textures\moss_bump";
    let numbers = Stored {
        format: Some(PixelFormat::P8Bump),
        copies: true,
        ..Stored::WHOLE
    };
    let (_t, mut app, _) = moss("no-bumps", (8, 8));
    let why = app.own_picture_keep(MOSS, Some(numbers)).unwrap_err();
    assert!(why.contains("only bumps"), "{why}");
    assert!(app.bumps_by_number().is_none() && app.bitmap_both_ways([64, 32]).is_err());

    let (t, mut app) = (Temp::new("bumps"), App::new());
    app.set_data_root(t.0.join("data"));
    app.session.scene_palette = None;
    let leans = [200, 128, 200, 255].repeat(64);
    let doc = app
        .own_picture_new("mine", r"textures\moss_bump", (8, 8), &leans)
        .unwrap();
    app.own_picture_show(doc).unwrap();
    // With no disc open they are whole, and it says why.
    let kept = app.own_kept().unwrap();
    assert_eq!((kept.format, kept.copies), (PixelFormat::Argb8888, 3));
    let why = app.bumps_by_number().unwrap().unwrap_err();
    assert!(why.contains("no disc is open"), "{why}");
    assert_eq!(app.bitmap_both_ways([64, 32]).unwrap_err(), why);

    let mut words = [0xff80_80ff_u32; 256];
    words[20] = 0xffda_80da;
    app.session.scene_palette = Some(words.into());
    assert_eq!(app.own_stored().unwrap(), (numbers, false));
    let kept = app.own_kept().unwrap();
    assert_eq!((kept.format, kept.copies), (PixelFormat::P8Bump, 3));
    // One ball leans the nearest way in the list, the other as painted.
    let pair = app.bitmap_both_ways([64, 32]).unwrap();
    assert_eq!((pair.width, pair.height), (64, 32));
    let differs = pair.rgba.chunks_exact(64 * 4).any(|row| {
        let (left, right) = row.split_at(32 * 4);
        left != right
    });
    assert!(differs);
    let tall = app.bitmap_both_ways([32, 64]).unwrap();
    assert_eq!((tall.width, tall.height), (32, 64));

    let whole = Stored {
        format: Some(PixelFormat::Argb8888),
        ..numbers
    };
    let kept = app.own_picture_keep(BUMPS, Some(whole)).unwrap();
    assert_eq!((kept.format, kept.copies), (PixelFormat::Argb8888, 3));
    assert_eq!(t.inputs(), ["bitmaps/moss_bump.stored.toml"]);
    app.own_picture_keep(BUMPS, Some(numbers)).unwrap();
    assert_eq!(t.inputs(), [""; 0], "it is the usual way");
}

#[test]
fn a_side_that_is_no_power_of_two_is_kept_whole() {
    let (t, mut app, _) = moss("uneven", (6, 4));
    assert_eq!(app.own_stored().unwrap(), (Stored::WHOLE, false));
    assert_eq!(app.picture_copies(), 1);
    assert_eq!(
        app.picture_copy_show(1).unwrap_err(),
        "this picture has no smaller copies"
    );
    let way = Stored {
        format: Some(PixelFormat::Dxt1),
        copies: false,
        ..Stored::WHOLE
    };
    let why = app.own_picture_keep(MOSS, Some(way)).unwrap_err();
    assert!(why.contains("cannot be compressed"), "{why}");
    assert_eq!(t.inputs(), [""; 0]);
}

#[test]
fn a_copy_of_a_level_s_picture_goes_into_its_patch() {
    let t = Temp::new("level");
    let src = fixture::fixture_with_textured_bsp();
    let (mut app, ..) =
        tag_tests::app_with_registry(&t.0, src, tags::registry::Registry::builtin());
    app.packages_changed();
    let at = LayerId::default();
    app.picture_open(FLOOR, at, None).unwrap();
    let id = tag_api::find_tag(app.shown_tags(), FLOOR).unwrap();
    assert_eq!(app.picture_copies(), 1, "the invented one has none");
    let image = &mut app.textures.open.get_mut(&id).unwrap().images[0];
    image.source.as_mut().unwrap().mip_count = 2;
    assert_eq!(app.picture_copies(), 3);

    app.picture_copy_show(1).unwrap();
    assert!(app.pixels.live.is_none() && app.copy_of_bitmap(id));
    let was = seen(&app, 0, 0);
    app.pixels.brush = Brush {
        size: 1.0,
        hardness: 1.0,
        color: RED,
    };
    app.pixels_pen(Pen::Brush, &[[0.5, 0.5]]).unwrap();
    assert!(app.picture_show(id, FLOOR, at) && app.picture_dirty(id));
    assert_eq!((app.pixels.copy, seen(&app, 0, 0)), (1, RED));
    // The running game is sent it.
    #[cfg(feature = "native")]
    {
        let sent = app.painted_copies(id);
        let first = sent
            .iter()
            .map(|c| (c.image, c.copy, c.size, c.rgba[..4].to_vec()));
        assert_eq!(first.collect::<Vec<_>>(), [(0, 1, [2, 2], RED.to_vec())]);
    }
    #[cfg(feature = "native")]
    let rev = format!("{:?}", app.copies_rev());
    // The tab's undo is the copy's.
    assert_eq!(app.doc_can(Shown::Tag(id)), (true, false));
    app.undo_redo_doc(Shown::Tag(id), true);
    assert_eq!(seen(&app, 0, 0), was);
    #[cfg(feature = "native")]
    {
        assert!(app.painted_copies(id).is_empty());
        assert_ne!(format!("{:?}", app.copies_rev()), rev);
    }
    app.undo_redo_doc(Shown::Tag(id), false);

    // To be compressed, it has no copy of 2 by 2, and this one is in front.
    let ask = assets::write::Reshape {
        width: 4,
        height: 4,
        format: PixelFormat::Dxt1,
    };
    app.textures.reshape.insert((id, 0), ask);
    let refused = app.pixels_pen(Pen::Brush, &[[1.5, 1.5]]);
    assert_eq!(refused.unwrap_err(), UNDER_A_BLOCK);
    assert_eq!(
        app.picture_edit(None, |_| Ok(())).unwrap_err(),
        UNDER_A_BLOCK
    );
    assert!(app.picture_unseen_paint().unwrap().contains("2 by 2"));
    app.textures.reshape.clear();
    assert_eq!(
        (app.picture_unseen_paint(), app.picture_copies_kept()),
        (None, 3)
    );

    let (package, patch) = app.pixels_save(Some("mine"), None).unwrap();
    let list = app.patches_read(&package).unwrap();
    let raw = list
        .iter()
        .find(|p| p.id == patch)
        .and_then(|p| p.raw.as_ref())
        .unwrap();
    assert_eq!(
        (raw.source.as_str(), raw.image),
        ("sources/floor.png", Some(0))
    );
    assert_eq!(raw.inputs, ["sources/floor.copy1.png"]);
    assert_eq!(t.pixel("sources/floor.copy1.png", [0, 0]), RED);
    assert_eq!(t.pixel("sources/floor.png", [0, 0]), was);
    assert_eq!(app.pixels.copy, 1);
    assert!(!app.pixels.is_edited(FLOOR));

    // A cube's are made, and nobody paints on them.
    app.picture_copy_show(0).unwrap();
    app.textures.open.get_mut(&id).unwrap().images[0].kind = "Cube".to_owned();
    assert!(
        app.picture_copy_show(1)
            .unwrap_err()
            .contains("a cube of six sides")
    );
}

#[test]
fn a_format_that_was_asked_for_goes_into_the_patch_and_stays() {
    let t = Temp::new("format");
    let src = fixture::fixture_with_textured_bsp();
    let (mut app, ..) =
        tag_tests::app_with_registry(&t.0, src, tags::registry::Registry::builtin());
    app.packages_changed();
    app.picture_open(FLOOR, LayerId::default(), None).unwrap();
    let id = tag_api::find_tag(app.shown_tags(), FLOOR).unwrap();
    let format = PixelFormat::Dxt1;
    let ask = assets::write::Reshape {
        width: 4,
        height: 4,
        format,
    };
    app.textures.reshape.insert((id, 0), ask);
    cover(&mut app, GREEN);
    let inputs = |app: &mut App| {
        let (package, patch) = app.pixels_save(Some("mine"), None).unwrap();
        let list = app.patches_read(&package).unwrap();
        list.iter()
            .find(|p| p.id == patch)
            .unwrap()
            .raw
            .as_ref()
            .unwrap()
            .inputs
            .clone()
    };
    assert_eq!(inputs(&mut app), ["sources/floor.stored.toml"]);
    // Nothing asked in another session leaves what the package says.
    app.textures.reshape.clear();
    assert_eq!(inputs(&mut app), ["sources/floor.stored.toml"]);
    // Asked for and taken back, it is as the level has it.
    app.textures.asked.insert((id, 0));
    assert_eq!(inputs(&mut app), [""; 0]);
    assert!(!t.has("sources/floor.stored.toml"));
}

/// One of the level's own, made larger: it is painted as fine as it is then,
/// the open map shows that at the size it has, and all of it is undone.
#[test]
fn a_larger_picture_is_painted_as_fine_and_the_map_s_copy_follows() {
    let t = Temp::new("larger");
    let src = fixture::fixture_with_textured_bsp();
    let (mut app, ..) =
        tag_tests::app_with_registry(&t.0, src, tags::registry::Registry::builtin());
    app.packages_changed();
    app.picture_open(FLOOR, LayerId::default(), None).unwrap();
    let id = tag_api::find_tag(app.shown_tags(), FLOOR).unwrap();
    let on_map = |app: &App| {
        let layer = app.textures.open[&id].bitmap.layer(LayerId::default());
        layer.unwrap().canvas.clone()
    };
    let was = on_map(&app);
    assert_eq!((was.width(), was.height()), (4, 4));

    app.picture_resize([8, 8]).unwrap();
    app.pixels.brush = Brush {
        size: 1.0,
        hardness: 1.0,
        color: RED,
    };
    app.pixels_pen(Pen::Brush, &[[7.5, 7.5]]).unwrap();
    assert_eq!(seen(&app, 7, 7), RED);
    assert_ne!(seen(&app, 6, 6), RED);
    let now = on_map(&app);
    assert_eq!((now.width(), now.height()), (4, 4));
    assert_ne!(now.pixel(3, 3), was.pixel(3, 3));

    // The map's save and a package's have it as large as it is painted.
    let wanted = app.textures.wanted(id, 0).unwrap();
    assert_eq!((wanted.width, wanted.height), (8, 8));
    assert_eq!(app.picture_saved_size(), Some([8, 8]));
    assert!(app.textures.edited(&app.textures.open[&id]));
    let cost = app.bitmap_save_cost(id, 0, None).unwrap();
    assert!(cost.asked > cost.stored);
    app.pixels_save(Some("mine"), None).unwrap();
    assert_eq!(t.pixel("sources/floor.png", [7, 7]), RED);

    assert!(app.pixels_undo(false).unwrap() && app.pixels_undo(false).unwrap());
    assert_eq!(app.picture_whole(), Some((4, 4)));
    assert_eq!(on_map(&app).to_rgba(), was.to_rgba());
    assert!(app.textures.wanted(id, 0).is_none());
    assert!(app.pixels_undo(true).unwrap());
    assert_eq!(app.picture_whole(), Some((8, 8)));
    assert!(app.textures.wanted(id, 0).is_some());
}

/// Faces of a model that moves take what they show with them in each layer,
/// as fine as it is painted, and that goes back and again with the step of
/// the mesh.
#[test]
fn a_picture_in_layers_goes_along_with_the_faces_that_show_it() {
    use crate::app::model_view::wrap_paint::Repainted;
    use bitmap_edit::carry::{Holds, Moved};
    let t = Temp::new("along");
    let src = fixture::fixture_with_textured_bsp();
    let (mut app, ..) =
        tag_tests::app_with_registry(&t.0, src, tags::registry::Registry::builtin());
    app.packages_changed();
    let at = LayerId::default();
    app.picture_open(FLOOR, at, None).unwrap();
    let id = tag_api::find_tag(app.shown_tags(), FLOOR).unwrap();
    app.picture_resize([8, 8]).unwrap();
    app.picture_edit(None, |d| {
        let mark = d.add_layer("mark", Place::Top)?;
        d.write_pixels(mark, bitmap_edit::Rect::new(0, 0, 1, 1), &RED)
    })
    .unwrap();
    let on_map = |app: &App| {
        let layer = app.textures.open[&id].bitmap.layer(at);
        layer.unwrap().canvas.to_rgba()
    };
    let painted = |app: &App| app.pixels.canvas().unwrap().to_rgba();
    let was = (painted(&app), on_map(&app));
    let steps = app.pixels.doc.as_ref().unwrap().undo_len();

    // The first quarter of it goes to the last.
    let faces = [[0, 1, 2], [0, 2, 3]].map(|t: [usize; 3]| {
        let corner = |n: usize| [[0.0, 0.0], [0.5, 0.0], [0.5, 0.5], [0.0, 0.5]][n];
        Moved {
            was: t.map(corner),
            now: t.map(|n| corner(n).map(|v: f32| v + 0.5)),
        }
    });
    assert!(app.picture_has_layers(FLOOR, at));
    let (made, kept) = app
        .picture_as_if(FLOOR, at, |d| d.carry(&faces, &[], 0, Holds::Colours))
        .unwrap();
    assert_eq!(kept, 0);
    assert_eq!((painted(&app), on_map(&app)), was, "nothing is done yet");
    let serial = 0x7000_0000;
    app.repaint_with(serial, vec![(id, at, Repainted::Layers(Box::new(made)))])
        .unwrap();
    let doc = app.pixels.doc.as_ref().unwrap();
    assert_eq!((doc.layers().len(), doc.undo_len()), (2, steps + 1));
    let mark = doc.layers()[1].canvas().unwrap();
    assert_eq!((mark.pixel(4, 4), mark.pixel(5, 5)), (RED, [0; 4]));
    assert_eq!(seen(&app, 4, 4), RED);
    assert_eq!(app.textures.step_serial(id), Some(serial));
    let now = (painted(&app), on_map(&app));
    assert_ne!(now.1, was.1, "the level shows it");

    app.carried_follow(serial, true);
    assert_eq!((painted(&app), on_map(&app)), was);
    app.carried_follow(serial, false);
    assert_eq!((painted(&app), on_map(&app)), now);
    app.pixels_follow();
    assert_eq!(layers(&app), 2, "no other tool painted it");
}

/// What is painted is for the open level until every level is asked for. What
/// the package holds already goes with the choice.
#[test]
fn a_picture_is_changed_in_one_level_or_in_every_one() {
    use content::package::{MapScope, Maps};
    let t = Temp::new("levels");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.packages_changed();
    crate::app::package_doc::edit_target(&app.data_root(), Some("mine"), false).unwrap();
    app.show_level_for_test("lockout");
    let png = bitmap_edit::encode_png(4, 4, &GREY.repeat(16)).unwrap();
    app.pixels_import(FLOOR, &png, None).unwrap();
    let held = |app: &mut App| {
        let (package, _) = app.pixels_save(None, None).unwrap();
        assert_eq!(package, "mine");
        let list = app.patches_read(&package).unwrap();
        list.into_iter().map(|p| p.maps).collect::<Vec<_>>()
    };
    let only = Maps::Names(vec!["lockout".to_owned()]);
    let every = Maps::Scope(MapScope::All);
    let is = app.picture_changes(FLOOR).unwrap();
    assert_eq!(
        (is.everywhere, is.level.as_deref()),
        (false, Some("lockout"))
    );
    assert_eq!(held(&mut app), [only.clone()]);

    app.picture_change_in(FLOOR, true).unwrap();
    let now = app.patches_read("mine").unwrap();
    assert_eq!((now.len(), &now[0].maps), (1, &every));
    assert_eq!(held(&mut app), [every.clone()]);
    // With nothing chosen it goes on as the package has it.
    app.pixels.levels.clear();
    assert!(app.picture_changes(FLOOR).unwrap().everywhere);
    assert_eq!(held(&mut app), [every]);
    app.picture_change_in(FLOOR, false).unwrap();
    assert_eq!(held(&mut app), [only]);
}

/// The package's patches: each picture's file, with the levels it is for.
fn sources(app: &App, package: &str) -> Vec<(String, content::package::Maps)> {
    let list = app.patches_read(package).unwrap().into_iter();
    list.map(|p| (p.raw.unwrap().source, p.maps)).collect()
}

/// An empty package that takes the edits, and no level.
fn takes_edits(name: &str) -> (Temp, App) {
    let t = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.packages_changed();
    crate::app::package_doc::edit_target(&app.data_root(), Some("mine"), false).unwrap();
    (t, app)
}

fn grey_png() -> Vec<u8> {
    bitmap_edit::encode_png(4, 4, &GREY.repeat(16)).unwrap()
}

#[test]
fn two_pictures_of_one_name_are_kept_apart() {
    let (t, mut app) = takes_edits("one-name");
    let other = r"bitm:levels\other\bitmaps\floor";
    let own = r"bitm:halo2\user\mine-00000001\textures\floor";
    let doc = app
        .own_picture_new("mine", r"textures\floor", (4, 4), &GREY.repeat(16))
        .unwrap();
    app.own_picture_show(doc).unwrap();
    let blue = [0, 0, 255, 255];
    cover(&mut app, blue);
    app.save_own_picture(doc);
    for (tag, c) in [(FLOOR, RED), (other, GREEN)] {
        app.pixels_import(tag, &grey_png(), None).unwrap();
        cover(&mut app, c);
        app.pixels_save(None, None).unwrap();
        // Saved again it is where it was.
        app.pixels_save(None, None).unwrap();
    }
    let names: Vec<String> = sources(&app, "mine").into_iter().map(|s| s.0).collect();
    assert_eq!(names, ["sources/floor-2.png", "sources/floor-3.png"]);
    assert_eq!(t.pixel("sources/floor-2.png", [0, 0]), RED);
    assert_eq!(t.pixel("sources/floor-3.png", [0, 0]), GREEN);

    // Each opens as it was left, with its own layers.
    for (tag, c) in [(own, blue), (FLOOR, RED), (other, GREEN)] {
        app.pixels.forget(tag);
        app.picture_open(tag, LayerId::default(), None).unwrap();
        assert_eq!((seen(&app, 0, 0), layers(&app)), (c, 2), "{tag}");
    }
}

#[test]
fn a_picture_changed_two_ways_in_two_levels_is_two_pictures() {
    use content::package::Maps;
    let (t, mut app) = takes_edits("two-levels");
    let only = |l: &str| Maps::Names(vec![l.to_owned()]);
    app.pixels_import(FLOOR, &grey_png(), None).unwrap();
    cover(&mut app, RED);
    app.pixels_save(None, Some(only("lockout"))).unwrap();
    cover(&mut app, GREEN);
    app.pixels_save(None, Some(only("midship"))).unwrap();
    let both = [
        ("sources/floor.png".to_owned(), only("lockout")),
        ("sources/floor-2.png".to_owned(), only("midship")),
    ];
    assert_eq!(sources(&app, "mine"), both);
    assert_eq!(t.pixel("sources/floor.png", [0, 0]), RED);
    assert_eq!(t.pixel("sources/floor-2.png", [0, 0]), GREEN);
    for (level, c) in [("lockout", RED), ("midship", GREEN)] {
        app.show_level_for_test(level);
        app.pixels.forget(FLOOR);
        app.picture_open(FLOOR, LayerId::default(), None).unwrap();
        assert_eq!(seen(&app, 0, 0), c, "{level}");
    }
}

/// One that another tool saved has no layers, and is what the package says.
#[test]
fn a_picture_saved_flat_opens_as_it_was_saved() {
    let (t, mut app) = takes_edits("flat");
    app.pixels_import(FLOOR, &grey_png(), None).unwrap();
    cover(&mut app, RED);
    app.pixels_save(None, None).unwrap();
    std::fs::remove_file(t.mine().join("sources/floor.pixels.json")).unwrap();
    app.pixels.forget(FLOOR);
    app.picture_open(FLOOR, LayerId::default(), None).unwrap();
    assert_eq!((seen(&app, 0, 0), layers(&app)), (RED, 1));
}

/// The bytes the files of `package` have, those of `mine` in it.
fn same_files(t: &Temp, package: &str, files: &[&str]) -> bool {
    let read = |package: &str, file: &str| {
        std::fs::read(t.0.join("data/packages").join(package).join(file)).ok()
    };
    files.iter().all(|f| {
        let mine = read("mine", f);
        mine.is_some() && mine == read(package, f)
    })
}

/// A picture of the package that takes the edits, with paint on its first
/// smaller copy, saved and closed.
fn painted_copy(name: &str) -> (Temp, App) {
    let (t, mut app) = takes_edits(name);
    for id in ["other", "third"] {
        crate::app::package_doc::new(&app.data_root(), id, id).unwrap();
    }
    app.packages_changed();
    let png = bitmap_edit::encode_png(8, 8, &GREY.repeat(64)).unwrap();
    app.pixels_import(FLOOR, &png, None).unwrap();
    app.picture_copy_show(1).unwrap();
    app.pixels.brush = Brush {
        size: 1.0,
        hardness: 1.0,
        color: RED,
    };
    app.pixels_pen(Pen::Brush, &[[1.5, 1.5]]).unwrap();
    app.pixels_save(None, None).unwrap();
    app.pixels.forget(FLOOR);
    (t, app)
}

const COPY: [&str; 3] = [
    "sources/floor.copy1.png",
    "sources/floor.copy1.pixels.json",
    "sources/floor.copy1.layer1.png",
];

#[test]
fn a_save_into_another_package_takes_the_copies_that_were_not_opened() {
    let (t, mut app) = painted_copy("another");
    app.picture_open(FLOOR, LayerId::default(), None).unwrap();
    app.pixels_save(Some("other"), None).unwrap();
    assert!(same_files(&t, "other", &COPY));
    let list = app.patches_read("other").unwrap();
    assert_eq!(list[0].raw.as_ref().unwrap().inputs, [COPY[0]]);

    // So it does when a copy was all that was open.
    app.pixels.forget(FLOOR);
    app.picture_open_copy(FLOOR, LayerId::default(), 2, None)
        .unwrap();
    app.pixels_save(Some("third"), None).unwrap();
    assert!(same_files(&t, "third", &COPY));
    assert_eq!(app.pixels.copy, 2);
}

#[test]
fn a_change_that_is_moved_takes_its_copies_and_its_layers() {
    use crate::app::changes_rows::RowKey;
    let (t, mut app) = painted_copy("moved");
    let id = app.patches_read("mine").unwrap()[0].id.clone();
    let row = [RowKey::Patch(id)];
    let moved = app.move_rows("mine", "other", &row).unwrap();
    assert_eq!((moved.rows, moved.left.len()), (1, 0), "{moved:?}");
    assert!(same_files(&t, "other", &COPY));
    assert!(same_files(&t, "other", &["sources/floor.pixels.json"]));
}
