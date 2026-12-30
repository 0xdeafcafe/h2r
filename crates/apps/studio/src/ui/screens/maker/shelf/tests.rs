//! The shelf's controls over real local packages and a staged image.

use std::fs;

use crate::app::graph::tests::Temp;
use crate::app::package_doc;
use crate::app::shell::{LinkPage, Page};
use crate::app::{App, Doc};
use crate::asset_maker::Route;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};

const MOSS: &str = "moss###maker-shelf-picture-0";
const RETICLE: &str = "reticle###maker-shelf-picture-0";
const OPEN_PACKAGE: &str = "###maker-shelf-package";
const OPEN: &str = "###menu-maker-shelf-open";
const BLANK: &str = "###menu-maker-shelf-blank";

fn fixture(test: &str) -> (Temp, App) {
    let t = Temp::new(test);
    let data = t.path("data");
    let mut app = App::new();
    app.set_data_root(data.clone());
    package_doc::new(&data, "mine", "My pictures").unwrap();
    package_doc::new(&data, "other", "Other pictures").unwrap();
    app.own_picture_new("mine", r"textures\moss", (16, 8), &[127; 16 * 8 * 4]).unwrap();
    app.own_picture_new("other", r"ui\icons\reticle", (32, 16), &[191; 32 * 16 * 4]).unwrap();
    let draft = t.path("draft.png");
    fs::write(&draft, bitmap_edit::encode_png(8, 8, &[63; 8 * 8 * 4]).unwrap()).unwrap();
    app.stage_picture(&draft).unwrap();
    app.new_asset.form.package = "mine".to_owned();
    make(&mut app);
    (t, app)
}

fn make(app: &mut App) {
    app.open_page("make").unwrap();
    app.maker.ui.route = Route::File;
}

fn frames(h: &mut Headless, app: &mut App) {
    h.studio.shell.reveal(app, "pictures");
    for _ in 0..4 {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str, button: Button) {
    h.step(app, &Step::Click(part.to_owned(), button)).unwrap();
}

#[test]
fn a_wide_picture_keeps_its_shape_in_the_square_row_icon() {
    let (_t, app) = fixture("make-shelf-icon");
    let destination = super::Destination::read(&app.package_set(), "mine").unwrap();
    let pictures = destination.pictures.unwrap();
    pictures[0].read_preview();
    let preview = pictures[0].preview().unwrap();
    assert_eq!(preview.size, [16, 8]);
    let icon = &preview.thumbnail;
    assert_eq!([icon.width, icon.height], crate::ui::kit::tokens::size::PACKAGE_THUMB.map(|side| (side * 2.0) as u32));
    let filled = icon.rgba.chunks_exact(4).filter(|pixel| pixel[3] != 0).count();
    assert_eq!(filled * 2, (icon.width * icon.height) as usize);
}

#[test]
fn changing_destination_switches_pictures_and_opening_preserves_the_draft() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let (t, mut app) = fixture("make-shelf-open");
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let manifest = t.path("data/packages/other/package.toml");
    let before = fs::read(&manifest).unwrap();
    let draft = app.new_asset.staged.clone().unwrap();
    let name = app.new_asset.form.name.clone();
    frames(&mut h, &mut app);
    let (picture, _) = h.scene.find(MOSS).unwrap();
    let (open, _) = h.scene.find(OPEN_PACKAGE).unwrap();
    assert!(picture[2] <= open[0], "the package action has its own column");
    assert!(picture[1] < open[3] && open[1] < picture[3], "the action sits beside the pictures");
    assert!(h.scene.find(RETICLE).is_err());
    press(&mut h, &mut app, MOSS, Button::Left);
    let pic = app.front_doc().and_then(|doc| app.own_picture(doc)).unwrap();
    assert_eq!(pic.tag, r"bitm:halo2\user\my-pictures-00000001\textures\moss");
    assert_eq!(pic.package, "mine");
    make(&mut app);

    // A package can be the destination even while it is switched off.
    package_doc::enable(&app.data_root(), "other", false).unwrap();
    app.packages_changed();
    app.new_asset.form.package = "other".to_owned();
    frames(&mut h, &mut app);
    assert!(h.scene.find(MOSS).is_err());
    assert!(h.scene.find(RETICLE).is_ok());

    press(&mut h, &mut app, RETICLE, Button::Right);
    assert!(h.scene.find(BLANK).is_ok());
    assert_eq!(fs::read(&manifest).unwrap(), before);
    press(&mut h, &mut app, OPEN, Button::Left);
    let pic = app.front_doc().and_then(|doc| app.own_picture(doc)).unwrap();
    assert_eq!(pic.package, "other");
    assert_eq!(pic.tag, r"bitm:halo2\user\other-pictures-00000001\ui\icons\reticle");

    make(&mut app);
    frames(&mut h, &mut app);
    press(&mut h, &mut app, OPEN_PACKAGE, Button::Left);
    assert_eq!(app.front_doc(), Some(Doc::Package));
    assert_eq!(app.package_document.id(), Some("other"));
    assert_eq!(fs::read(&manifest).unwrap(), before);
    let still = app.new_asset.staged.as_ref().unwrap();
    assert_eq!(still.revision, draft.revision);
    assert_eq!(still.rgba, draft.rgba);
    assert_eq!(app.new_asset.form.name, name);
}

#[test]
fn use_size_and_type_writes_a_blank_only_when_the_menu_action_is_picked() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let (t, mut app) = fixture("make-shelf-blank");
    app.new_asset.form.package = "other".to_owned();
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    frames(&mut h, &mut app);
    let dir = t.path("data/packages/other");
    let manifest = dir.join("package.toml");
    let source = dir.join("bitmaps/reticle.png");
    let before = fs::read(&manifest).unwrap();
    let original = fs::read(&source).unwrap();
    // A loose file with the proposed name must also be left alone.
    let taken = dir.join("bitmaps/reticle_blank.png");
    fs::write(&taken, &original).unwrap();
    press(&mut h, &mut app, RETICLE, Button::Right);
    assert_eq!(app.front_page(), Page::Link(LinkPage::Make));
    assert_eq!(fs::read(&manifest).unwrap(), before);

    press(&mut h, &mut app, BLANK, Button::Left);
    let blank = app.front_doc().and_then(|doc| app.own_picture(doc)).unwrap();
    assert_eq!(blank.package, "other");
    assert_eq!(blank.tag, r"bitm:halo2\user\other-pictures-00000001\ui\icons\reticle_blank_2");
    let image = ::workspace::decode_png(&fs::read(dir.join(blank.source)).unwrap()).unwrap();
    assert_eq!((image.width, image.height), (32, 16));
    assert!(image.rgba.iter().all(|&channel| channel == 0));
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(fs::read(&taken).unwrap(), original);
    let form = &app.new_asset.form;
    assert_eq!(form.name, "draft");
    assert_eq!(form.package, "other");
    assert_eq!(crate::app::new_asset::KINDS[form.kind].id, "texture");

    make(&mut app);
    frames(&mut h, &mut app);
    assert!(h.scene.find("reticle_blank_2###maker-shelf-picture-1").is_ok());
}
