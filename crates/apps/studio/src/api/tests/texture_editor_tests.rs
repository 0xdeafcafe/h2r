//! What `bitmap.*` does (docs/apps/studio/texture-editor.md) over the
//! invented textured map: its floor bitmap is 4 by 4 pixels of one
//! `A8R8G8B8` colour, (200, 60, 20, 255). The new adjustments, the live
//! preview, the selection's move, copy and paste as single undo steps, the
//! recent colours, the save cost and the save into a package.

use bitmap_edit::{LayerId, Rect};
use ::tags::PixelFormat;

use super::*;
use crate::app::pixels::Alpha;
use crate::app::texture_editor::{RECENT, image_bytes};
use crate::app::textures::{BitmapAction, Textures};

const FLOOR: &str = "c83c14ff";
const RED: &str = "ff0000ff";
const L0: LayerId = LayerId::new(0, 0, 0);

fn opened(t: &Temp) -> (Api, App) {
    let mut app = app(t);
    let mut api = Api::new();
    let map = t.path("textured.map");
    std::fs::write(&map, fixture::fixture_with_textured_bsp()).unwrap();
    call(
        &mut api,
        &mut app,
        m::SOURCE_OPEN,
        json!({"path": map.display().to_string()}),
    );
    // The canvas shows the floor, as it does before a selection or a
    // preview is made in the tab.
    let floor = app.resolve_bitmap("floor").unwrap();
    app.dispatch(Action::Bitmap(BitmapAction::Select { tag: floor, image: 0 }));
    (api, app)
}

fn px(api: &mut Api, app: &mut App, x: u32, y: u32) -> String {
    let r = call(
        api,
        app,
        m::BITMAP_PIXELS,
        json!({"bitmap": "floor", "rect": [x, y, 1, 1]}),
    );
    r["rgba"].as_str().unwrap().to_owned()
}

fn red_at(api: &mut Api, app: &mut App, x: u32, y: u32) {
    call(
        api,
        app,
        m::BITMAP_FILL,
        json!({"bitmap": "floor", "rect": [x, y, 1, 1], "color": [255, 0, 0, 255]}),
    );
}

#[test]
fn bitmap_adjust_takes_tint_blur_and_brightness_contrast() {
    let t = Temp::new("tex-adjust");
    let (mut api, mut app) = opened(&t);
    // White at full is the Rec. 601 grey of (200, 60, 20): 97.
    call(
        &mut api,
        &mut app,
        m::BITMAP_ADJUST,
        json!({"bitmap": "floor", "tint": {"color": "#ffffff", "amount": 1}}),
    );
    assert_eq!(px(&mut api, &mut app, 1, 1), "616161ff");
    // A blur of one colour keeps it; brightness of nothing keeps it.
    for p in [
        json!({"bitmap": "floor", "blur": {"radius": 2, "wrap": true}}),
        json!({"bitmap": "floor", "brightness_contrast": {}}),
        json!({"bitmap": "floor", "sharpen": {"amount": 3}}),
    ] {
        call(&mut api, &mut app, m::BITMAP_ADJUST, p);
        assert_eq!(px(&mut api, &mut app, 3, 0), "616161ff");
    }
    // One kind at a time, and each in range.
    for p in [
        json!({"bitmap": "floor"}),
        json!({"bitmap": "floor", "blur": {"radius": 1}, "invert": true}),
        json!({"bitmap": "floor", "blur": {}}),
        json!({"bitmap": "floor", "blur": {"radius": 65}}),
        json!({"bitmap": "floor", "tint": {"amount": 1}}),
        json!({"bitmap": "floor", "brightness_contrast": {"contrast": 1}}),
    ] {
        assert_eq!(
            code_of(api.call(&mut app, m::BITMAP_ADJUST, p.clone())),
            code::INVALID_PARAMS,
            "{p}"
        );
    }
}

#[test]
fn a_preview_shows_the_adjustment_without_making_it() {
    let t = Temp::new("tex-preview");
    let (mut api, mut app) = opened(&t);
    let tint = json!({"color": [255, 255, 255], "amount": 1});
    let v = call(
        &mut api,
        &mut app,
        m::BITMAP_ADJUST_PREVIEW,
        json!({"bitmap": "floor", "tint": tint.clone()}),
    );
    assert_eq!(v["showing"], true);
    assert_eq!(v["kind"], "tint");
    assert_eq!(v["rect"], json!({"x": 0, "y": 0, "w": 4, "h": 4}));
    assert_eq!(v["before"], json!([200.0, 60.0, 20.0, 255.0]));
    assert_eq!(v["after"], json!([97.0, 97.0, 97.0, 255.0]));
    // Nothing is edited and there is nothing to undo; the canvas has it.
    assert_eq!(px(&mut api, &mut app, 0, 0), FLOOR);
    assert!(!app.textures.can_undo());
    assert!(!app.tool_dirty(crate::ToolKind::Textures));
    assert!(app.textures.preview.is_some());
    // Making it is one step, and the preview goes.
    call(
        &mut api,
        &mut app,
        m::BITMAP_ADJUST,
        json!({"bitmap": "floor", "tint": tint}),
    );
    assert_eq!(px(&mut api, &mut app, 0, 0), "616161ff");
    assert!(app.textures.preview.is_none());
    assert!(app.textures.can_undo());
    // Clear drops one without a bitmap named.
    call(
        &mut api,
        &mut app,
        m::BITMAP_ADJUST_PREVIEW,
        json!({"bitmap": "floor", "invert": true}),
    );
    let v = call(&mut api, &mut app, m::BITMAP_ADJUST_PREVIEW, json!({"clear": true}));
    assert_eq!(v["showing"], false);
    assert!(app.textures.preview.is_none());
}

#[test]
fn a_move_is_one_undo_step_and_the_selection_follows() {
    let t = Temp::new("tex-move");
    let (mut api, mut app) = opened(&t);
    red_at(&mut api, &mut app, 0, 0);
    app.textures.selection = Some(Rect::new(0, 0, 1, 1));
    let v = call(
        &mut api,
        &mut app,
        m::BITMAP_MOVE,
        json!({"bitmap": "floor", "rect": [0, 0, 1, 1], "by": [2, 1]}),
    );
    assert_eq!(v["moved_to"], json!({"x": 2, "y": 1, "w": 1, "h": 1}));
    assert_eq!(px(&mut api, &mut app, 2, 1), RED);
    assert_eq!(px(&mut api, &mut app, 0, 0), "00000000");
    assert_eq!(app.textures.selection, Some(Rect::new(2, 1, 1, 1)));
    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "bitmaps"}));
    assert_eq!(px(&mut api, &mut app, 0, 0), RED);
    assert_eq!(px(&mut api, &mut app, 2, 1), FLOOR);
    // `to` with `copy` leaves the source; a fill colour is where it was.
    call(
        &mut api,
        &mut app,
        m::BITMAP_MOVE,
        json!({"bitmap": "floor", "rect": [0, 0, 1, 1], "to": [3, 3], "copy": true}),
    );
    assert_eq!(px(&mut api, &mut app, 3, 3), RED);
    assert_eq!(px(&mut api, &mut app, 0, 0), RED);
    call(
        &mut api,
        &mut app,
        m::BITMAP_MOVE,
        json!({"bitmap": "floor", "rect": [0, 0, 1, 1], "by": [1, 0], "fill": "#00ff00"}),
    );
    assert_eq!(px(&mut api, &mut app, 0, 0), "00ff00ff");
    assert_eq!(px(&mut api, &mut app, 1, 0), RED);
    for p in [
        json!({"bitmap": "floor", "rect": [0, 0, 1, 1]}),
        json!({"bitmap": "floor", "rect": [0, 0, 1, 1], "by": [1, 0], "to": [1, 0]}),
        json!({"bitmap": "floor", "by": [1, 0]}),
    ] {
        assert_eq!(
            code_of(api.call(&mut app, m::BITMAP_MOVE, p.clone())),
            code::INVALID_PARAMS,
            "{p}"
        );
    }
}

#[test]
fn copy_cut_and_paste_are_the_windows_and_each_edit_is_one_step() {
    let t = Temp::new("tex-clip");
    let (mut api, mut app) = opened(&t);
    let tag = app.resolve_bitmap("floor").unwrap();
    red_at(&mut api, &mut app, 0, 0);
    app.textures.selection = Some(Rect::new(0, 0, 2, 1));
    app.dispatch(Action::Bitmap(BitmapAction::Copy { tag, layer: L0 }));
    let clip = app.textures.clipboard.clone().unwrap();
    assert_eq!((clip.width, clip.height), (2, 1));
    assert_eq!(&clip.rgba[..4], &[255, 0, 0, 255]);
    // A paste hanging off the edge lands what fits, unresampled, and the
    // selection is what landed.
    app.dispatch(Action::Bitmap(BitmapAction::Paste {
        tag,
        layer: L0,
        at: Some([3, 3]),
    }));
    assert_eq!(px(&mut api, &mut app, 3, 3), RED);
    assert_eq!(app.textures.selection, Some(Rect::new(3, 3, 1, 1)));
    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "bitmaps"}));
    assert_eq!(px(&mut api, &mut app, 3, 3), FLOOR);
    // Without a point it goes to the selection's top left.
    app.textures.selection = Some(Rect::new(1, 2, 3, 2));
    app.dispatch(Action::Bitmap(BitmapAction::Paste { tag, layer: L0, at: None }));
    assert_eq!(px(&mut api, &mut app, 1, 2), RED);
    assert_eq!(px(&mut api, &mut app, 2, 2), FLOOR);
    // Cut copies and clears to transparent, one step.
    app.textures.selection = Some(Rect::new(0, 0, 1, 1));
    app.dispatch(Action::Bitmap(BitmapAction::Cut { tag, layer: L0 }));
    assert_eq!(px(&mut api, &mut app, 0, 0), "00000000");
    assert_eq!(app.textures.clipboard.as_ref().unwrap().rgba, vec![255, 0, 0, 255]);
    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "bitmaps"}));
    assert_eq!(px(&mut api, &mut app, 0, 0), RED);
}

#[test]
fn recent_colours_put_the_newest_first_once() {
    let mut t = Textures::default();
    t.remember([1, 0, 0, 255]);
    t.remember([2, 0, 0, 255]);
    t.remember([1, 0, 0, 255]);
    assert_eq!(t.recent, vec![[1, 0, 0, 255], [2, 0, 0, 255]]);
    for i in 0..20u8 {
        t.remember([i, 9, 9, 255]);
    }
    assert_eq!(t.recent.len(), RECENT);
    assert_eq!(t.recent[0], [19, 9, 9, 255]);
}

#[test]
fn painting_and_filling_remember_their_colour() {
    let t = Temp::new("tex-recent");
    let (mut api, mut app) = opened(&t);
    red_at(&mut api, &mut app, 0, 0);
    call(
        &mut api,
        &mut app,
        m::BITMAP_PAINT,
        json!({"bitmap": "floor", "points": [[1.5, 1.5]], "color": "#0000ff", "size": 1}),
    );
    // The eraser takes no colour.
    call(
        &mut api,
        &mut app,
        m::BITMAP_PAINT,
        json!({"bitmap": "floor", "points": [[2.5, 2.5]], "erase": true, "size": 1}),
    );
    assert_eq!(app.textures.recent, vec![[0, 0, 255, 255], [255, 0, 0, 255]]);
}

#[test]
fn image_bytes_count_texels_blocks_mips_and_faces() {
    // DXT1 256 x 256 with its 8 mips: 8 bytes a 4 x 4 block, a block at
    // least for the last three levels.
    assert_eq!(
        image_bytes(256, 256, 1, 1, PixelFormat::Dxt1, 8),
        32768 + 8192 + 2048 + 512 + 128 + 32 + 8 + 8 + 8
    );
    assert_eq!(image_bytes(4, 4, 1, 1, PixelFormat::Argb8888, 0), 64);
    assert_eq!(image_bytes(2, 2, 1, 6, PixelFormat::A8, 0), 24);
    assert_eq!(image_bytes(8, 8, 1, 1, PixelFormat::Dxt5, 0), 64);
}

#[test]
fn the_save_cost_follows_the_size_and_format_asked() {
    let t = Temp::new("tex-cost");
    let (_api, mut app) = opened(&t);
    let tag = app.resolve_bitmap("floor").unwrap();
    let now = app.bitmap_save_cost(tag, 0, None).unwrap();
    assert_eq!(now.stored, now.asked);
    assert!(now.stored >= 64, "{now:?}");
    let want = ::assets::write::Reshape {
        width: 8,
        height: 8,
        format: PixelFormat::Dxt1,
    };
    let then = app.bitmap_save_cost(tag, 0, Some(want)).unwrap();
    assert_eq!(then.stored, now.stored);
    assert_eq!(then.asked, image_bytes(8, 8, 1, 1, PixelFormat::Dxt1, then.mips));
    // A DXT size that is not a power of two is refused, as the reshape is.
    let odd = ::assets::write::Reshape {
        width: 6,
        height: 6,
        format: PixelFormat::Dxt1,
    };
    assert!(app.bitmap_save_cost(tag, 0, Some(odd)).is_err());
}

#[test]
fn bitmap_save_writes_the_png_and_one_raw_patch_into_the_package() {
    let t = Temp::new("tex-save");
    let (mut api, mut app) = opened(&t);
    import_tests::package(&t.path("data/packages/mine"), "mine");
    red_at(&mut api, &mut app, 1, 2);
    let s = call(
        &mut api,
        &mut app,
        m::BITMAP_SAVE,
        json!({"bitmap": "floor", "package": "mine"}),
    );
    assert_eq!(s["package"], "mine");
    assert_eq!(s["source"], "sources/floor.png");
    assert_eq!((s["width"].clone(), s["height"].clone()), (json!(4), json!(4)));
    // The PNG is the layer as painted.
    let png = std::fs::read(t.path("data/packages/mine/sources/floor.png")).unwrap();
    let (w, h, rgba) = bitmap_edit::decode_png(&png).unwrap();
    assert_eq!((w, h), (4, 4));
    assert_eq!(&rgba[(2 * 4 + 1) * 4..(2 * 4 + 1) * 4 + 4], &[255, 0, 0, 255]);
    assert_eq!(&rgba[..4], &[200, 60, 20, 255]);
    let list = || {
        ::workspace::patches::parse(
            &std::fs::read_to_string(t.path("data/packages/mine/patches.yaml")).unwrap(),
        )
        .unwrap()
    };
    let l = list();
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].tag, "bitm:levels\\test\\bitmaps\\floor");
    let raw = l[0].raw.as_ref().unwrap();
    assert_eq!((raw.image, raw.source.as_str()), (Some(0), "sources/floor.png"));
    // A second save rewrites the PNG and keeps the patch.
    red_at(&mut api, &mut app, 0, 0);
    let again = call(
        &mut api,
        &mut app,
        m::BITMAP_SAVE,
        json!({"bitmap": "floor", "package": "mine"}),
    );
    assert_eq!(again["patch"], s["patch"]);
    assert_eq!(list().len(), 1);
    let png = std::fs::read(t.path("data/packages/mine/sources/floor.png")).unwrap();
    assert_eq!(&bitmap_edit::decode_png(&png).unwrap().2[..4], &[255, 0, 0, 255]);
    // Another image of the bitmap that is not there is refused.
    assert_eq!(
        code_of(api.call(&mut app, m::BITMAP_SAVE, json!({"bitmap": "floor", "image": 3}))),
        code::REFUSED
    );
}

/// An alpha that is a channel of its own hides no colour when the picture is
/// made another size; one that says how clear it is weighs it.
#[test]
fn a_new_size_weighs_colour_by_the_alpha_only_where_it_is_how_clear_it_is() {
    // Its usage blends by it, or it is its shine: half of each colour then,
    // in linear light.
    for (usage, want) in [(0, [0, 0, 255, 128]), (1, [188, 0, 188, 128])] {
        let (t, mut api, mut app, tag) = half_clear(&format!("tex-size-alpha-{usage}"));
        app.textures.open.get_mut(&tag).unwrap().usage = Some(usage);
        assert_eq!(saved_first(&t, &mut api, &mut app), want);
    }
    // What its document says comes first.
    let (t, mut api, mut app, tag) = half_clear("tex-size-alpha-doc");
    let name = app.textures.open[&tag].name.clone();
    app.picture_open(&format!("bitm:{name}"), L0, None).unwrap();
    for (alpha, want) in [(Alpha::Shine, [188, 0, 188, 128]), (Alpha::Clear, [0, 0, 255, 128])] {
        app.picture_alpha(alpha).unwrap();
        assert_eq!(saved_first(&t, &mut api, &mut app), want, "{alpha:?}");
    }
}

/// The floor with a red column that has no alpha beside a blue one that is
/// whole, and half its size asked for.
fn half_clear(name: &str) -> (Temp, Api, App, ::map::TagId) {
    let t = Temp::new(name);
    let (mut api, mut app) = opened(&t);
    import_tests::package(&t.path("data/packages/mine"), "mine");
    let tag = app.resolve_bitmap("floor").unwrap();
    for (x, color) in [(0, [255, 0, 0, 0]), (1, [0, 0, 255, 255])] {
        let fill = json!({"bitmap": "floor", "rect": [x, 0, 1, 4], "color": color});
        call(&mut api, &mut app, m::BITMAP_FILL, fill);
    }
    let half = json!({"bitmap": "floor", "width": 2, "height": 2, "format": "argb8888"});
    call(&mut api, &mut app, m::BITMAP_RESHAPE, half);
    (t, api, app, tag)
}

/// Saves the floor and answers the first pixel of what is written.
fn saved_first(t: &Temp, api: &mut Api, app: &mut App) -> [u8; 4] {
    call(api, app, m::BITMAP_SAVE, json!({"bitmap": "floor", "package": "mine"}));
    let png = std::fs::read(t.path("data/packages/mine/sources/floor.png")).unwrap();
    let (w, h, rgba) = bitmap_edit::decode_png(&png).unwrap();
    assert_eq!((w, h), (2, 2));
    <[u8; 4]>::try_from(&rgba[..4]).unwrap()
}

/// What another tool paints goes over the layers the package has, and none
/// of them is lost.
#[test]
fn a_bitmap_saved_over_a_layered_picture_keeps_its_layers() {
    let t = Temp::new("tex-over-layers");
    let (mut api, mut app) = opened(&t);
    import_tests::package(&t.path("data/packages/mine"), "mine");
    let tag = "bitm:levels\\test\\bitmaps\\floor";
    call(&mut api, &mut app, m::PIXELS_IMPORT, json!({"tag": tag}));
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "layer.add", "name": "paint"}));
    let dot = json!({"op": "brush", "points": [[2.5, 2.5]], "color": [0, 0, 255, 255], "size": 1, "hardness": 1});
    call(&mut api, &mut app, m::PIXELS_STROKE, dot);
    call(&mut api, &mut app, m::PIXELS_SAVE, json!({"package": "mine"}));
    red_at(&mut api, &mut app, 0, 0);
    call(&mut api, &mut app, m::BITMAP_SAVE, json!({"bitmap": "floor", "package": "mine"}));

    let mut fresh = App::new();
    fresh.set_data_root(t.path("data"));
    let mut api = Api::new();
    let v = call(&mut api, &mut fresh, m::PIXELS_IMPORT, json!({"tag": tag, "package": "mine"}));
    let names: Vec<&str> = v["layers"].as_array().unwrap().iter().filter_map(|l| l["name"].as_str()).collect();
    assert_eq!((names.len(), names[1]), (3, "paint"));
    let shown = fresh.pixels_doc().unwrap().composite();
    assert_eq!((&shown[..4], &shown[10 * 4..11 * 4]), (&[255, 0, 0, 255][..], &[0, 0, 255, 255][..]));
}

/// What a package has of a picture shows on a level that is opened again, as
/// what is saved: nothing to save and nothing to undo.
#[test]
fn a_saved_picture_is_on_the_level_when_it_is_opened_again() {
    let t = Temp::new("tex-laid-again");
    let (mut api, mut app) = opened(&t);
    import_tests::package(&t.path("data/packages/mine"), "mine");
    let tag = "bitm:levels\\test\\bitmaps\\floor";
    call(&mut api, &mut app, m::PIXELS_IMPORT, json!({"tag": tag}));
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "layer.add", "name": "paint"}));
    let dot = json!({"op": "brush", "points": [[2.5, 2.5]], "color": [0, 0, 255, 255], "size": 1, "hardness": 1});
    call(&mut api, &mut app, m::PIXELS_STROKE, dot);
    call(&mut api, &mut app, m::PIXELS_SAVE, json!({"package": "mine"}));
    let id = app.resolve_bitmap("floor").unwrap();
    let at = bitmap_edit::LayerId::default();
    let painted = app.textures.open[&id].bitmap.layer(at).unwrap().canvas.to_rgba();

    let (_api, mut again) = opened(&t);
    again.lay_saved_picture("mine", tag, at).unwrap();
    let bitmap = &again.textures.open[&id].bitmap;
    assert_eq!(bitmap.layer(at).unwrap().canvas.to_rgba(), painted);
    assert!(bitmap.is_edited() && !bitmap.can_undo());
    assert!(!again.picture_dirty(id), "it is what the package has");
}
