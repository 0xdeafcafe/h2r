//! The screen over the invented textured map (no game data): its floor is
//! a picture 4 by 4 pixels of one colour.

use std::path::PathBuf;

use dear_imgui_rs::Key;
use scenario_edit::fixture;

use super::hand::Hold;
use super::*;
use crate::app::Action;
use crate::app::bitmap_preview::{Shape, Subject, wear_halves};
use crate::app::shell::LinkPage;
use crate::app::textures::BitmapAction;
use crate::app::{tag_api, tag_tests};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button as Mouse, Step};
use crate::ui::screens::parts::open_tag;

const FLOOR: &str = r"levels\test\bitmaps\floor";
/// The level's floor, which wears it.
const SURFACE: &str = r"sbsp:levels\test\floor#levels\test\shaders\floor";
const WAS: [u8; 4] = [200, 60, 20, 255];
const PAINT: [u8; 4] = [0x56, 0x63, 0x4a, 255];
const SHEET: &str = "screen-picture>###picture-sheet";
/// What wears the picture, in Wrap.
const WORN: &str = "screen-picture>###picture-wrap";

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-picture-screen-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn frames(h: &mut Headless, app: &mut App, n: usize) {
    for _ in 0..n {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn step(h: &mut Headless, app: &mut App, step: &Step) {
    h.step(app, step).unwrap_or_else(|e| panic!("{step:?}: {e}"));
}

fn click(h: &mut Headless, app: &mut App, on: &str) {
    step(h, app, &Step::Click(on.into(), Mouse::Left));
    frames(h, app, 2);
}

/// The map open with its floor in front, once it has read.
fn opened(dir: &Temp) -> (App, Headless) {
    opened_on(dir, fixture::fixture_with_textured_bsp(), FLOOR)
}

/// `map` open with its picture `name` in front, once it has read.
fn opened_on(dir: &Temp, map: Vec<u8>, name: &str) -> (App, Headless) {
    let (mut app, ..) = tag_tests::app_with_registry(&dir.0, map, tags::registry::Registry::builtin());
    // A full block grows, as it does for who opens a level: the tag tests turn
    // that off.
    app.session.set_allow_growth(true);
    app.tags.allow_growth = true;
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut actions = Vec::new();
    open_tag(&mut app, BITM, name, &mut actions);
    for action in actions {
        app.dispatch(action);
    }
    let tag = tag_api::find_tag(app.shown_tags(), &format!("bitm:{name}")).unwrap();
    assert_eq!(front(&app, app.front_page()), Some(Front::Picture(tag)));
    for _ in 0..200 {
        frames(&mut h, &mut app, 1);
        if h.scene.find(SHEET).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    frames(&mut h, &mut app, 3);
    (app, h)
}

fn shown(app: &App, at: [u32; 2]) -> [u8; 4] {
    app.pixels.canvas().unwrap().pixel(at[0], at[1])
}

/// The open map's own copy of the picture.
fn in_map(app: &App, at: [u32; 2]) -> [u8; 4] {
    let (id, _) = app.pixels.live.unwrap();
    app.textures.open[&id].bitmap.layer(app.pixels.at).unwrap().canvas.pixel(at[0], at[1])
}

fn names(app: &App) -> Vec<String> {
    app.pixels.doc.as_ref().unwrap().layers().iter().map(|n| n.name.clone()).collect()
}

/// Presses at `from`, goes to `to` and lets go.
fn drag(h: &mut Headless, app: &mut App, from: &str, to: &str) {
    for one in [Step::Move(from.into()), Step::Down, Step::Move(to.into()), Step::Up] {
        step(h, app, &one);
    }
    frames(h, app, 2);
}

/// Pixel (`x`, `y`) of the four by four picture, which is fitted 64 points
/// to a pixel in the middle of the sheet.
fn pixel(h: &Headless, x: f32, y: f32) -> String {
    let ([a, b, c, d], _) = h.scene.find(SHEET).unwrap();
    let mid = [(a + c) * 0.5, (b + d) * 0.5];
    format!("{},{}", mid[0] + (x + 0.5 - 2.0) * 64.0, mid[1] + (y + 0.5 - 2.0) * 64.0)
}

#[test]
fn a_picture_opens_with_its_tools_and_its_layers() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("opens");
    let (mut app, mut h) = opened(&dir);
    for part in [SHEET, "strip-picture>##picture-brush", "strip-picture>##picture-line", "strip-picture>##picture-colour-front", "tools-picture>##picture-grid", "pane-picture-layers>##layers-add"] {
        assert!(h.scene.find(part).is_ok(), "{part}");
    }
    assert_eq!((shown(&app, [0, 0]), names(&app).len()), (WAS, 1));

    click(&mut h, &mut app, "tools-picture>###picture-view-3");
    assert_eq!(front(&app, app.front_page()), None, "the tag's own fields are in front");
}

/// What an agent asks for before it takes a capture.
#[test]
fn the_view_is_picked_by_a_call_as_by_the_bar() {
    use studio_proto::method as m;
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("view-call");
    let (mut app, mut h) = opened(&dir);
    let mut api = crate::api::Api::new();
    let mut call = |app: &mut App, p: serde_json::Value| api.call(app, m::PIXELS_VIEW, p).unwrap();
    let was = call(&mut app, serde_json::json!({}));
    assert_eq!((&was["view"], &was["in_front"]), (&serde_json::json!("paint"), &serde_json::json!(true)));
    assert!(h.scene.find(WORN).is_err());

    call(&mut app, serde_json::json!({"view": "wrap", "look": "checker"}));
    frames(&mut h, &mut app, 3);
    assert!(h.scene.find(WORN).is_ok(), "what wears it is beside it");
    click(&mut h, &mut app, "screen-picture>##lies-checker");
    assert_eq!(call(&mut app, serde_json::json!({}))["look"], "own", "the page's own switch is the same one");

    click(&mut h, &mut app, "tools-picture>###picture-view-0");
    assert_eq!(call(&mut app, serde_json::json!({}))["view"], "paint");
    assert!(h.scene.find(WORN).is_err());

    // From the tag's fields it brings the page back.
    click(&mut h, &mut app, "tools-picture>###picture-view-3");
    assert_eq!(front(&app, app.front_page()), None);
    call(&mut app, serde_json::json!({"tag": format!("bitm:{FLOOR}"), "view": "wrap"}));
    frames(&mut h, &mut app, 3);
    assert!(h.scene.find(WORN).is_ok());
}

/// Paint has the picture alone, with what wears it, or that alone.
#[test]
fn paint_has_what_wears_the_picture_beside_it() {
    use crate::app::pixels::Sides;
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("sides");
    let (mut app, mut h) = opened(&dir);
    let seen = |h: &Headless| [SHEET, WORN].map(|part| h.scene.find(part).is_ok());
    assert_eq!(seen(&h), [true, false]);
    click(&mut h, &mut app, "tools-picture>###picture-sides-1");
    frames(&mut h, &mut app, 2);
    assert_eq!(seen(&h), [true, true]);
    assert!(h.scene.find("screen-picture>##lies-checker").is_err(), "how it lies is Wrap's");
    let sheet = h.scene.find(SHEET).unwrap().0;
    let ([a, b, c, d], _) = h.scene.find(WORN).unwrap();
    assert!(sheet[2] <= a, "the picture is at the left");
    let said = |h: &Headless| h.scene.items.iter().find_map(|i| i.label.strip_suffix("###picture-shared").map(str::to_owned));
    assert_eq!(said(&h).as_deref(), Some("Every dot is worn once"));
    step(&mut h, &mut app, &Step::Move(format!("{},{}", (a + c) * 0.5, (b + d) * 0.5)));
    frames(&mut h, &mut app, 2);
    assert_eq!(said(&h).as_deref(), Some("This dot is worn once"));

    // A stroke on either side goes into the picture, a step each.
    let painted = |app: &App| (0..16).filter(|n| shown(app, [n % 4, n / 4]) != WAS).count();
    let on = |x: f32| format!("{},{}", a + (c - a) * x, (b + d) * 0.5);
    drag(&mut h, &mut app, &on(0.48), &on(0.52));
    assert!(painted(&app) > 0);
    assert_eq!(names(&app)[1..], ["Paint"]);
    assert!(app.pixels_undo(false).unwrap());
    assert_eq!(painted(&app), 0);
    let mid = [(sheet[0] + sheet[2]) * 0.5, (sheet[1] + sheet[3]) * 0.5];
    drag(&mut h, &mut app, &format!("{},{}", mid[0] - 10.0, mid[1]), &format!("{},{}", mid[0] + 10.0, mid[1]));
    assert!(painted(&app) > 0);
    assert!(app.pixels_undo(false).unwrap());
    assert_eq!(painted(&app), 0);

    // Tab goes round the three while the pointer is on either of them.
    for next in [Sides::Model, Sides::Flat, Sides::Both] {
        let over = if h.scene.find(WORN).is_ok() { WORN } else { SHEET };
        step(&mut h, &mut app, &Step::Move(over.into()));
        step(&mut h, &mut app, &Step::Key(Key::Tab, 1));
        frames(&mut h, &mut app, 2);
        assert_eq!(app.pixels.page.sides(), next);
        assert_eq!(seen(&h), [next != Sides::Model, next != Sides::Flat]);
    }

    // Nothing moves by itself on it, so Space has nothing to stop.
    let runs = app.object_clock.runs();
    step(&mut h, &mut app, &Step::Key(Key::Space, 1));
    frames(&mut h, &mut app, 2);
    assert_eq!(app.object_clock.runs(), runs);
    assert!(!h.scene.items.iter().any(|i| i.label.contains("picture-runs")));

    // Wrap has its own.
    click(&mut h, &mut app, "tools-picture>###picture-view-1");
    click(&mut h, &mut app, "tools-picture>###picture-sides-0");
    frames(&mut h, &mut app, 2);
    assert_eq!(seen(&h), [true, false]);
    assert!(h.scene.find("screen-picture>##lies-checker").is_ok(), "its lines are over the picture still");
    click(&mut h, &mut app, "tools-picture>###picture-view-0");
    assert_eq!(app.pixels.page.sides(), Sides::Both);
}

/// A press puts a band on what wears the picture, a drag slides it, and what
/// is said of it goes to the layer.
#[test]
fn a_stripe_is_put_on_what_wears_the_picture_and_dragged_on_either() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("stripe");
    let (mut app, mut h) = opened(&dir);
    click(&mut h, &mut app, "tools-picture>###picture-sides-1");
    click(&mut h, &mut app, "strip-picture>##picture-stripe");
    frames(&mut h, &mut app, 3);
    let ([a, b, c, d], _) = h.scene.find(WORN).unwrap();
    let on = |x: f32, y: f32| format!("{},{}", a + (c - a) * x, b + (d - b) * y);
    let steps = |app: &App| app.pixels.doc.as_ref().unwrap().undo_len();
    let was = steps(&app);
    // Beside it nothing is put on: that turns it.
    drag(&mut h, &mut app, &on(0.02, 0.05), &on(0.1, 0.05));
    assert_eq!(names(&app).len(), 1);
    let yaw = app.bitmap_preview.orbit.yaw;
    drag(&mut h, &mut app, &on(0.48, 0.5), &on(0.52, 0.5));
    assert_eq!(app.bitmap_preview.orbit.yaw, yaw);
    assert_eq!(names(&app)[1..], ["Stripe"]);
    assert_eq!(steps(&app), was + 1, "a band and its first drag are one step");
    let (_, first) = app.stripe_picked().unwrap();
    assert_eq!(first.bands.len(), 1);
    let is = h.scene.items.iter().find(|i| i.label.ends_with("###picture-stripe-is")).map(|i| i.label.clone());
    assert_eq!(is.as_deref(), Some("One stripe, 1 piece###picture-stripe-is"));
    // The chip is over the picture: a press on it is not one on that.
    click(&mut h, &mut app, "screen-picture>###picture-stripe-is");
    assert_eq!(steps(&app), was + 1);

    // It is taken hold of where it was let go, and slid on the picture too.
    drag(&mut h, &mut app, &on(0.52, 0.5), &on(0.48, 0.5));
    let (_, second) = app.stripe_picked().unwrap();
    assert_eq!(second.bands.len(), 1, "it was on the band");
    assert_ne!(second.bands, first.bands);
    assert!(app.pixels_undo(false).unwrap());
    assert_eq!(app.stripe_picked().unwrap().1, first);

    // Escape puts back what a drag did.
    for one in [Step::Move(on(0.52, 0.5)), Step::Down, Step::Move(on(0.47, 0.5))] {
        step(&mut h, &mut app, &one);
    }
    assert_ne!(app.stripe_picked().unwrap().1, first);
    step(&mut h, &mut app, &Step::Key(Key::Escape, 1));
    step(&mut h, &mut app, &Step::Up);
    frames(&mut h, &mut app, 2);
    assert_eq!(app.stripe_picked().unwrap().1, first);

    // The tool's options are the layer's.
    click(&mut h, &mut app, "tools-picture>###stripe-around-0");
    frames(&mut h, &mut app, 2);
    let (id, flat) = app.stripe_picked().unwrap();
    assert_eq!(flat.around, bitmap_edit::Around::Flat);
    assert_eq!(flat.bands, first.bands);
    assert!(h.scene.find("pane-picture-layers>##stripe-width-is").is_ok(), "what it is stands under the layers");
    step(&mut h, &mut app, &Step::Move(SHEET.into()));
    step(&mut h, &mut app, &Step::Key(Key::RightBracket, 1));
    frames(&mut h, &mut app, 2);
    assert!(app.stripe_picked().unwrap().1.wide > flat.wide);

    // The brush makes it pixels.
    app.picture_edit(None, |d| d.clear(id)).unwrap();
    assert!(app.stripe_picked().is_none());
}

#[test]
fn the_status_says_how_much_paint_the_game_has_still_to_get() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("sending");
    let (mut app, _h) = opened(&dir);
    let live = |app: &App| Picture::default().status(app).cells.iter().find(|c| c.id == "live").map(|c| c.words.clone()).unwrap();
    let tag = app.pixels.live.unwrap().0;
    let row = |tag: u32, left: u64, effect: &str| serde_json::json!({"doc": "bitmaps", "effect": effect, "left_bytes": left, "target": {"bitmap": format!("{tag:#010x}"), "image": 0}});
    app.pairing.published = Some(serde_json::json!({"state": "connected"}));
    *app.pairing.pending = vec![row(tag.0, 300 << 10, "now"), row(tag.0 + 1, 99 << 10, "now")];
    assert_eq!((app.picture_sending(), live(&app).as_str()), (Some(300 << 10), "Sending 300 KB to the game"));

    *app.pairing.pending = vec![row(tag.0, 300 << 10, "reload")];
    assert!(app.picture_sending().is_none(), "it is held until the level loads again");
    *app.pairing.pending = vec![row(tag.0, 300 << 10, "now")];
    app.pairing.published = Some(serde_json::json!({"state": "connected", "edits_blocked": "View mode"}));
    assert!(app.picture_sending().is_none(), "nothing goes in View");
    app.pairing.pending.clear();
    app.pairing.published = Some(serde_json::json!({"state": "connected"}));
    assert!(!live(&app).starts_with("Sending"));
}

#[test]
fn a_stroke_goes_on_a_layer_of_its_own_and_into_the_level() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("stroke");
    let (mut app, mut h) = opened(&dir);
    let (a, b) = (pixel(&h, 1.0, 1.0), pixel(&h, 2.0, 1.0));
    drag(&mut h, &mut app, &a, &b);
    assert_eq!(names(&app)[1..], ["Paint"]);
    assert_eq!((shown(&app, [1, 1]), in_map(&app, [1, 1])), (PAINT, PAINT));
    let disc = &app.pixels.doc.as_ref().unwrap().layers()[0];
    assert_eq!(disc.canvas().unwrap().pixel(1, 1), WAS, "the disc's is as it was");

    // The next one goes on the same layer.
    drag(&mut h, &mut app, &b, &a);
    assert_eq!(names(&app).len(), 2);

    // Its eye hides it, in the level too.
    let id = app.pixels.doc.as_ref().unwrap().layers()[1].id;
    click(&mut h, &mut app, &format!("pane-picture-layers>##layer-{}-eye", id.0));
    assert_eq!((shown(&app, [1, 1]), in_map(&app, [1, 1])), (WAS, WAS));
    assert!(app.pixels_undo(false).unwrap());
    assert_eq!(in_map(&app, [1, 1]), PAINT);
}

#[test]
fn the_preview_shows_a_stroke_while_it_is_painted() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("preview");
    let (mut app, mut h) = opened(&dir);
    let stage = "pane-picture-preview>###picture-preview";
    assert!(h.scene.find(stage).is_ok());
    let looks = |app: &mut App| {
        let shown = app.bitmap_preview([64, 64]).unwrap();
        (shown.subject.clone(), shown.picture.rgba.clone())
    };
    let (on, before) = looks(&mut app);
    assert_eq!(on, Subject::User(SURFACE.into()), "the level's floor wears it");
    let (a, b) = (pixel(&h, 0.0, 0.0), pixel(&h, 3.0, 3.0));
    for one in [Step::Move(a), Step::Down, Step::Move(b)] {
        step(&mut h, &mut app, &one);
    }
    let during = looks(&mut app).1;
    assert_ne!(during, before);
    step(&mut h, &mut app, &Step::Up);
    frames(&mut h, &mut app, 2);
    assert_eq!(looks(&mut app).1, during);

    // It is turned by a drag, and goes on a ball.
    let yaw = app.bitmap_preview.orbit.yaw;
    drag(&mut h, &mut app, stage, &format!("{stage}@40,0"));
    assert_ne!(app.bitmap_preview.orbit.yaw, yaw);
    app.bitmap_preview.pick(&format!("bitm:{FLOOR}"), Subject::Shape(Shape::Sphere));
    frames(&mut h, &mut app, 2);
    assert_eq!(looks(&mut app).0, Subject::Shape(Shape::Sphere));
}

#[test]
fn a_stroke_on_what_wears_it_goes_into_the_picture() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("wrap");
    let (mut app, mut h) = opened(&dir);
    click(&mut h, &mut app, "tools-picture>###picture-view-1");
    frames(&mut h, &mut app, 2);
    let stage = "screen-picture>###picture-wrap";
    let ([a, b, c, d], _) = h.scene.find(stage).unwrap();
    assert!(h.scene.find(SHEET).unwrap().0[2] <= a, "the picture is beside it");
    // The level's floor wears it, seen from above.
    let on = |x: f32, y: f32| format!("{},{}", a + (c - a) * x, b + (d - b) * y);
    drag(&mut h, &mut app, &on(0.48, 0.5), &on(0.52, 0.5));
    assert_eq!(names(&app)[1..], ["Paint"]);
    let painted = |app: &App| (0..16).any(|n| shown(app, [n % 4, n / 4]) != WAS);
    assert!(painted(&app));
    assert!(app.pixels_undo(false).unwrap());
    assert!(!painted(&app), "the stroke is one step");
    assert_eq!(names(&app).len(), 1, "with the layer that was made for it");
    assert!(app.pixels_undo(true).unwrap());
    assert!(painted(&app) && names(&app)[1..] == ["Paint"], "and is made again as one");
    assert!(app.pixels_undo(false).unwrap());

    // A line is painted when it is let go, and nothing turns.
    let yaw = app.bitmap_preview.orbit.yaw;
    click(&mut h, &mut app, "strip-picture>##picture-line");
    step(&mut h, &mut app, &Step::Move(on(0.48, 0.5)));
    step(&mut h, &mut app, &Step::Down);
    step(&mut h, &mut app, &Step::Move(on(0.52, 0.5)));
    assert!(!painted(&app));
    step(&mut h, &mut app, &Step::Up);
    frames(&mut h, &mut app, 2);
    assert!(painted(&app));
    assert_eq!(app.bitmap_preview.orbit.yaw, yaw);
    assert!(app.pixels_undo(false).unwrap());
    assert!(!painted(&app), "the line is one step");

    // The copy brush paints nothing until it is told where from.
    click(&mut h, &mut app, "strip-picture>##picture-copy");
    drag(&mut h, &mut app, &on(0.48, 0.5), &on(0.52, 0.5));
    assert!(!app.pixels.doc.as_ref().unwrap().picture().stroke_active());
    assert!(!painted(&app));
    click(&mut h, &mut app, "strip-picture>##picture-brush");

    // Beside it a drag turns it, and paints nothing.
    let yaw = app.bitmap_preview.orbit.yaw;
    drag(&mut h, &mut app, &on(0.02, 0.05), &on(0.2, 0.05));
    assert_ne!(app.bitmap_preview.orbit.yaw, yaw);
    assert!(!painted(&app));
}

/// The brush is wider than the picture, whose two halves are pieces of their
/// own: held to the piece it paints the half it began in, on either side.
#[test]
fn a_stroke_stays_inside_the_piece_it_began_in() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("piece");
    let (mut app, mut h) = opened(&dir);
    let halves = |app: &App| [0, 3].map(|x| shown(app, [x, 1]) != WAS);
    let (left, right) = (pixel(&h, 0.0, 1.0), pixel(&h, 3.0, 1.0));
    drag(&mut h, &mut app, &left, &left);
    assert_eq!(halves(&app), [true, true], "it is off to start");
    assert!(app.pixels_undo(false).unwrap());

    click(&mut h, &mut app, "tools-picture>##picture-piece");
    assert!(app.pixels.one_piece);
    for _ in 0..200 {
        frames(&mut h, &mut app, 1);
        if app.bitmap_skin().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    for (from, to, after) in [(&left, &right, [true, false]), (&right, &left, [false, true])] {
        wear_halves(&mut app);
        frames(&mut h, &mut app, 2);
        drag(&mut h, &mut app, from, to);
        assert_eq!(halves(&app), after);
        assert!(app.pixels_undo(false).unwrap());
        assert_eq!(halves(&app), [false, false]);
    }
    click(&mut h, &mut app, "tools-picture>##picture-piece");
    drag(&mut h, &mut app, &left, &right);
    assert_eq!(halves(&app), [true, true]);
}

/// Beside the picture stands what wears it, over a list of all that does.
/// A face picked on either is one that can be looked at.
#[test]
fn a_face_is_picked_on_the_picture_or_on_what_wears_it() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("faces");
    let (mut app, mut h) = opened(&dir);
    click(&mut h, &mut app, "tools-picture>###picture-view-1");
    frames(&mut h, &mut app, 2);
    let near = |app: &App| app.bitmap_preview.orbit.on.is_some();
    let look = "screen-picture>##picture-look-at";
    click(&mut h, &mut app, look);
    assert!(!near(&app), "there is nothing to look at yet");

    click(&mut h, &mut app, "screen-picture>##lies-pick");
    let ([a, b, c, d], _) = h.scene.find(SHEET).unwrap();
    click(&mut h, &mut app, &format!("{},{}", (a + c) * 0.5 + 12.0, (b + d) * 0.5 + 4.0));
    assert_eq!(names(&app).len(), 1, "it picks, and paints nothing");
    click(&mut h, &mut app, look);
    assert!(near(&app));
    click(&mut h, &mut app, look);
    assert!(!near(&app));

    // Beside the model nothing is picked; on it the face there is.
    let ([a, b, c, d], _) = h.scene.find("screen-picture>###picture-wrap").unwrap();
    let on = |x: f32, y: f32| format!("{},{}", a + (c - a) * x, b + (d - b) * y);
    click(&mut h, &mut app, &on(0.02, 0.05));
    click(&mut h, &mut app, look);
    assert!(!near(&app));
    click(&mut h, &mut app, &on(0.47, 0.5));
    click(&mut h, &mut app, look);
    assert!(near(&app));
    assert_eq!(names(&app).len(), 1);

}

/// Two weapons wear the one picture: both are under the page, beside where
/// the one that is on is seen, and a press on the other puts that on.
#[test]
fn all_that_wear_the_picture_are_beside_where_one_is_seen() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("worn-by");
    let name = r"objects\weapons\multiplayer\pogo\unsc\pogo_unsc";
    let (mut app, mut h) = opened_on(&dir, crate::api::models::tests::with_another(), name);
    let card = |n: usize| format!("pane-picture-seen>###picture-worn-{n}");
    let ground = "pane-picture-seen>###picture-seen-ground";
    for _ in 0..200 {
        frames(&mut h, &mut app, 1);
        if h.scene.find(&card(1)).is_ok() && h.scene.find(ground).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let [last, first] = [ground, &card(0)].map(|part| h.scene.find(part).unwrap().0);
    assert!(last[2] <= first[0], "{last:?} {first:?}");
    let tag = format!("bitm:{name}");
    let on = |app: &mut App| {
        let users = app.bitmap_users(&tag).unwrap();
        app.bitmap_preview_subject(&users)
    };
    let weapon = |name: &str| Subject::User(format!(r"weap:objects\weapons\multiplayer\pogo\unsc\{name}"));
    assert_eq!((on(&mut app), app.pixels.page.sides()), (weapon("pogo_unsc"), Sides::Flat));
    click(&mut h, &mut app, &card(1));
    frames(&mut h, &mut app, 2);
    assert_eq!((on(&mut app), app.pixels.page.sides()), (weapon("pogo_worn"), Sides::Both));
    let ways = app.bitmap_ways_now().unwrap();
    assert!(ways.path.ends_with("pogo_worn"), "the cards are of the one that is on");
}

#[test]
fn nothing_is_painted_under_the_squares() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("squares");
    let (mut app, mut h) = opened(&dir);
    click(&mut h, &mut app, "tools-picture>###picture-view-1");
    frames(&mut h, &mut app, 2);
    let ([a, b, c, d], _) = h.scene.find(SHEET).unwrap();
    let at = |x: f32| format!("{},{}", (a + c) * 0.5 + x, (b + d) * 0.5);
    click(&mut h, &mut app, "screen-picture>##lies-checker");
    drag(&mut h, &mut app, &at(-10.0), &at(10.0));
    assert_eq!(names(&app).len(), 1);
    click(&mut h, &mut app, "screen-picture>##lies-checker");
    drag(&mut h, &mut app, &at(-10.0), &at(10.0));
    assert_eq!(names(&app)[1..], ["Paint"]);
}

/// Four are made at once: one is stopped and asked for again, one is chosen
/// and is a layer with corners.
#[test]
fn pictures_are_made_four_at_a_time_and_one_becomes_a_layer() {
    use crate::imagegen::fake::FakeSource;
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("make");
    let (mut app, mut h) = opened(&dir);
    let (source, go) = FakeSource::gated();
    let asked = source.requests.clone();
    app.imagegen.set_root(dir.0.join("jobs"));
    app.imagegen.set_source(std::sync::Arc::new(source));
    click(&mut h, &mut app, "tools-picture>###picture-view-2");
    frames(&mut h, &mut app, 2);
    let make = "picture-make>make-four";
    assert!(h.scene.find(make).is_ok());
    click(&mut h, &mut app, make);
    assert!(app.imagegen.jobs().is_empty(), "it wants words");
    click(&mut h, &mut app, "picture-make>##make-words");
    step(&mut h, &mut app, &Step::Type("mossy rock".into()));
    let own = dir.0.join("own.png");
    std::fs::write(&own, bitmap_edit::encode_png(2, 2, &[10, 200, 30, 255].repeat(4)).unwrap()).unwrap();
    assert!(app.picture_drop(&own));
    frames(&mut h, &mut app, 4);
    assert_eq!(names(&app).len(), 1, "a file dropped here is not a layer");
    click(&mut h, &mut app, make);
    assert_eq!(app.imagegen.jobs().len(), 4);

    click(&mut h, &mut app, "picture-make>make-0-act");
    assert_eq!(app.imagegen.jobs()[0].error(), Some(&crate::imagegen::GenError::Stopped));
    for _ in 0..4 {
        go.send(()).unwrap();
    }
    let ids: Vec<u64> = app.imagegen.jobs().iter().map(|j| j.id).collect();
    for id in &ids[1..] {
        assert!(app.imagegen.wait(*id, std::time::Duration::from_secs(20)));
    }
    let sent = asked.lock().unwrap().clone();
    assert!(sent.iter().all(|r| r.prompt.contains("mossy rock") && r.size == Some((4, 4)) && r.references.len() == 1));

    // The stopped one is asked for once more.
    frames(&mut h, &mut app, 2);
    click(&mut h, &mut app, "picture-make>make-0-act");
    assert_eq!(app.imagegen.jobs().len(), 5);
    drop(go);
    assert!(app.imagegen.wait(ids[3] + 1, std::time::Duration::from_secs(20)));
    frames(&mut h, &mut app, 3);

    click(&mut h, &mut app, "picture-make>##make-1");
    frames(&mut h, &mut app, 2);
    assert_eq!(names(&app)[1..], ["Made"]);
    assert!(h.scene.find(SHEET).is_ok(), "the picture is in front again");
}

#[test]
fn a_fill_stays_in_the_box_that_is_selected() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("box");
    let (mut app, mut h) = opened(&dir);
    click(&mut h, &mut app, "strip-picture>##picture-box");
    let (a, b) = (pixel(&h, 0.0, 0.0), pixel(&h, 1.0, 1.0));
    drag(&mut h, &mut app, &a, &b);
    let covered = app.pixels.doc.as_ref().unwrap().picture().selection().unwrap().covered();
    assert_eq!((covered.x, covered.y, covered.w, covered.h), (0, 0, 2, 2));

    click(&mut h, &mut app, "strip-picture>##picture-fill");
    click(&mut h, &mut app, &a);
    assert_eq!((shown(&app, [1, 1]), shown(&app, [2, 1])), (PAINT, WAS));

    // A press with the box alone selects nothing again.
    click(&mut h, &mut app, "strip-picture>##picture-box");
    let beside = pixel(&h, 3.0, 3.0);
    click(&mut h, &mut app, &beside);
    assert!(app.pixels.doc.as_ref().unwrap().picture().selection().is_none());
}

#[test]
fn a_file_dropped_on_the_page_is_a_layer_with_corners() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("drop");
    let (mut app, mut h) = opened(&dir);
    let file = dir.0.join("moss.png");
    std::fs::write(&file, bitmap_edit::encode_png(2, 2, &[10, 200, 30, 255].repeat(4)).unwrap()).unwrap();
    assert!(app.picture_drop(&file));
    frames(&mut h, &mut app, 4);
    let moss = [10, 200, 30, 255];
    assert_eq!(names(&app)[1..], ["moss"]);
    assert_eq!((shown(&app, [1, 1]), shown(&app, [2, 2]), shown(&app, [0, 0])), (moss, moss, WAS), "in the middle, at its own size");

    // Its lower right corner goes out to the picture's.
    let (from, to) = (pixel(&h, 2.5, 2.5), pixel(&h, 3.5, 3.5));
    drag(&mut h, &mut app, &from, &to);
    assert!(shown(&app, [2, 2])[1] > 150);
    assert_eq!(names(&app).len(), 2, "it is one layer all along");
    step(&mut h, &mut app, &Step::Key(Key::Enter, 1));
    frames(&mut h, &mut app, 2);
    // All of it is one step.
    app.pixels_undo(false).unwrap();
    assert_eq!((names(&app).len(), shown(&app, [1, 1])), (1, WAS));
}

#[test]
fn a_mark_is_put_on_and_escape_takes_it_off() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("mark");
    let (mut app, mut h) = opened(&dir);
    click(&mut h, &mut app, "strip-picture>##picture-decal");
    let at = pixel(&h, 1.0, 1.0);
    click(&mut h, &mut app, &at);
    assert_eq!(names(&app)[1..], ["Number"]);
    step(&mut h, &mut app, &Step::Key(Key::Escape, 1));
    frames(&mut h, &mut app, 2);
    assert_eq!(names(&app).len(), 1);
}

#[test]
fn what_is_selected_is_copied_and_put_down_where_it_was() {
    let dir = Temp::new("copy-paste");
    let (mut app, ..) = tag_tests::app_with_registry(&dir.0, fixture::fixture_with_textured_bsp(), tags::registry::Registry::builtin());
    app.pixels_open(FLOOR, None).unwrap();
    let part = bitmap_edit::Select::Rectangle { rect: bitmap_edit::Rect::new(1, 1, 2, 1) };
    app.picture_edit(None, |d| d.select(&part, bitmap_edit::Combine::Replace, 0.0)).unwrap();
    let clip = bring::copied(&app).unwrap();
    assert_eq!((clip.width, clip.height, clip.rgba.clone()), (2, 1, WAS.repeat(2)));
    assert_eq!(bring::place(&app, &clip), Some([[1.0, 1.0], [3.0, 1.0], [3.0, 2.0], [1.0, 2.0]]));
}

#[test]
fn a_size_is_asked_for_and_put_back() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("size");
    let (mut app, mut h) = opened(&dir);
    let tag = app.pixels.live.unwrap().0;
    assert!(h.scene.find("pane-picture-layers>###picture-across").is_ok(), "the band is open");
    let size = BitmapAction::Reshape { tag, image: 0, width: Some(8), height: Some(8), format: None };
    app.dispatch(Action::Bitmap(size));
    frames(&mut h, &mut app, 2);
    let asked = app.textures.reshape[&(tag, 0)];
    assert_eq!((asked.width, asked.height), (8, 8));
    assert!(app.bitmap_save_cost(tag, 0, None).unwrap().asked > app.bitmap_save_cost(tag, 0, None).unwrap().stored);
    assert_eq!(shown(&app, [0, 0]), WAS, "it is painted at the size it has");
    let status = Picture { state: State::Open, ..Picture::default() }.status(&app);
    let size = status.cells.iter().find(|c| c.id == "size").map(|c| c.words.as_str());
    assert_eq!(size, Some("8 \u{d7} 8"), "the status bar says the size it is written in");
    // The page's own size is the one it is painted at.
    app.picture_resize([8, 8]).unwrap();
    frames(&mut h, &mut app, 2);
    assert_eq!((app.picture_whole(), app.picture_saved_size()), (Some((8, 8)), Some([8, 8])));
    assert!(!app.textures.reshape.contains_key(&(tag, 0)));
}

#[test]
fn a_part_of_a_run_is_dragged_by_its_corner() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("part");
    let (mut app, mut h) = opened(&dir);
    let tag = app.pixels.live.unwrap().0;
    let run = BitmapAction::AddSequence { tag, first: 0, count: 1, label: "burn".to_owned() };
    app.dispatch(Action::Bitmap(run));
    if app.textures.open[&tag].sequences().is_empty() {
        // The invented tag cannot grow: the pane says why.
        assert!(app.textures.open[&tag].parts.is_err());
        return;
    }
    app.dispatch(Action::Bitmap(BitmapAction::SetSprite { tag, sequence: 0, sprite: None, image: None, bounds: Some([0.0, 0.5, 0.0, 0.5]), registration: None }));
    click(&mut h, &mut app, "###picture-below-2");
    frames(&mut h, &mut app, 3);
    click(&mut h, &mut app, "pane-picture-frames>###frames-part-0-0");
    click(&mut h, &mut app, "strip-picture>##picture-move");
    let (from, to) = (pixel(&h, 1.5, 1.5), pixel(&h, 2.5, 3.5));
    drag(&mut h, &mut app, &from, &to);
    let v = app.textures.open[&tag].sprite(0, 0).unwrap();
    assert_eq!([v.left, v.right, v.top, v.bottom], [0.0, 0.75, 0.0, 1.0]);
    assert_eq!(names(&app).len(), 1, "no pixel went with it");
}

#[test]
fn a_layers_colours_change_in_one_step() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("colours");
    let (mut app, mut h) = opened(&dir);
    // The colour that paints opens the pane.
    click(&mut h, &mut app, "strip-picture>##picture-colour-front");
    frames(&mut h, &mut app, 3);
    let slider = "pane-picture-colour>##colour-saturation-is";
    let ([a, b, _, d], _) = h.scene.find(slider).unwrap();
    let left = format!("{},{}", a + 5.0, (b + d) * 0.5);
    drag(&mut h, &mut app, slider, &left);
    let [r, g, b, _] = shown(&app, [0, 0]);
    assert!(r == g && g == b, "no colour is left");
    assert_eq!(names(&app)[1..], ["New colours"], "the disc's is as it was");
    // Another slider goes on from there.
    let light = "pane-picture-colour>##colour-light-is";
    let ([_, y, x1, y1], _) = h.scene.find(light).unwrap();
    drag(&mut h, &mut app, light, &format!("{},{}", x1 - 60.0, (y + y1) * 0.5));
    assert_eq!(names(&app).len(), 2);
    app.pixels_undo(false).unwrap();
    assert_eq!((shown(&app, [0, 0]), names(&app).len()), (WAS, 1));
}

#[test]
fn a_smaller_copy_is_painted_on_a_layer_of_its_own() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("copy");
    let (mut app, mut h) = opened(&dir);
    let tag = app.pixels.live.unwrap().0;
    assert_eq!(tools::first_see(&app), See::Colour, "none of it is clear");
    let image = &mut app.textures.open.get_mut(&tag).unwrap().images[0];
    image.source.as_mut().unwrap().mip_count = 2;
    // One that an agent opens is what the page shows.
    app.picture_copy_show(1).unwrap();
    frames(&mut h, &mut app, 3);
    assert_eq!((app.pixels.copy, names(&app).len()), (1, 1));
    click(&mut h, &mut app, SHEET);
    assert_eq!((app.pixels.copy, names(&app).len()), (1, 2));
    assert!(app.pixels_undo(false).unwrap());
    app.picture_copy_show(0).unwrap();
    frames(&mut h, &mut app, 2);
    assert_eq!((names(&app).len(), in_map(&app, [1, 1])), (1, WAS), "the full size is as it was");
}

#[test]
fn a_smaller_copy_of_a_cube_is_only_looked_at() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("copy-cube");
    let (mut app, _h) = opened(&dir);
    let tag = app.pixels.live.unwrap().0;
    app.textures.open.get_mut(&tag).unwrap().images[0].kind = "Cube".to_owned();
    let screen = Picture { state: State::Open, copy: 1, ..Picture::default() };
    let tag = Front::Picture(tag);
    let why = screen.why_not(&app, tag).unwrap();
    assert!(why.contains("cube of six sides"), "{why}");
    assert_eq!(Picture { copy: 0, ..screen }.why_not(&app, tag), None);
}

#[test]
fn the_disc_s_picture_stays_and_what_is_lifted_from_it_moves() {
    let dir = Temp::new("move");
    let (mut app, ..) = tag_tests::app_with_registry(&dir.0, fixture::fixture_with_textured_bsp(), tags::registry::Registry::builtin());
    app.pixels_open(FLOOR, None).unwrap();
    let how = |app: &App| How { see: See::Colour, over: None, copy: 0, around: false, grid: false, mask: false, disc: is_disc(app), cut: None, lies: &[], picks: false, within: Within::Anywhere, off: None };
    let disc = how(&app);
    assert!(disc.disc);
    assert!(sheet::shift_layer(&mut app, &disc, None, [1.0, 0.0]).is_err());
    let part = bitmap_edit::Select::Rectangle { rect: bitmap_edit::Rect::new(0, 0, 1, 1) };
    app.picture_edit(None, |d| {
        let id = d.nodes()[0].id;
        d.write_pixels(id, bitmap_edit::Rect::new(0, 0, 1, 1), &PAINT)?;
        d.select(&part, bitmap_edit::Combine::Replace, 0.0)
    })
    .unwrap();
    // A drag of three frames is one move.
    for by in [1.0, 2.0, 3.0] {
        sheet::shift_layer(&mut app, &disc, Some(1), [by, 0.0]).unwrap();
    }
    assert_eq!(names(&app)[1..], ["Moved"]);
    assert_eq!([0, 1, 2, 3].map(|x| shown(&app, [x, 0])), [PAINT, WAS, WAS, PAINT]);
}

#[test]
fn words_are_a_layer_that_says_what_the_tool_does() {
    let dir = Temp::new("words");
    let (mut app, ..) = tag_tests::app_with_registry(&dir.0, fixture::fixture_with_textured_bsp(), tags::registry::Registry::builtin());
    app.pixels_open(FLOOR, None).unwrap();
    let mut hand = Hand { hold: Hold::Text, words: "Hog".to_owned(), letters: 6.0, ..Hand::default() };
    sheet::put_words(&mut app, &hand.text([0.0, 4.0]), None, None).unwrap();
    let (mut said, mut run) = (Said::default(), Run::default());
    tools::follow_words(&mut app, &mut hand, &mut said, &mut run);
    let words = |app: &App| app.pixels.doc.as_ref().unwrap().layers()[1].text.clone().unwrap();
    hand.words = "Tank".to_owned();
    tools::follow_words(&mut app, &mut hand, &mut said, &mut run);
    assert_eq!((words(&app).text.as_str(), words(&app).at), ("Tank", [0.0, 4.0]));
    // An undo gives the tool the words the layer has.
    app.pixels_undo(false).unwrap();
    tools::follow_words(&mut app, &mut hand, &mut said, &mut run);
    assert_eq!((hand.words.as_str(), words(&app).text.as_str()), ("Hog", "Hog"));
}

const NEW: &str = "screen-new-picture";

/// The New picture page over the open map, with a package of one's own.
fn beginning(dir: &Temp) -> (App, Headless) {
    let (mut app, ..) = tag_tests::app_with_registry(&dir.0, fixture::fixture_with_textured_bsp(), tags::registry::Registry::builtin());
    let mine = dir.0.join("data/packages/mine");
    std::fs::create_dir_all(&mine).unwrap();
    std::fs::write(mine.join("package.toml"), "[package]\nformat = 1\nid = \"mine\"\nname = \"mine\"\nspace = \"mine-00000001\"\n").unwrap();
    app.packages_changed();
    app.new_asset.form.package = "mine".to_owned();
    app.open_tool_page(LinkPage::NewPicture);
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    frames(&mut h, &mut app, 4);
    (app, h)
}

#[test]
fn new_picture_starts_between_the_library_and_properties_with_only_brush_settings() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("new-layout");
    let (app, h) = beginning(&dir);
    assert!(app.library_open());
    let ([left, _, right, _], _) = h.scene.find("win:###screen-new-picture").unwrap();
    let ([first, _, last, _], _) = h.scene.find("###new-picture-way-0").unwrap();
    let ([properties, _, _, _], _) = h.scene.find("win:###pane-new-picture-about").unwrap();
    assert!(left >= size::LEFT.1[0] && right <= properties);
    assert!(((first + last) - (left + right)).abs() <= space::ICON);
    assert_eq!(last - first, size::EMPTY_WIDTH);
    for id in ["picture-size", "picture-flow", "picture-soft"] {
        assert!(h.scene.find(&format!("tools-new-picture>##{id}")).is_ok(), "{id}");
    }
    for id in ["picture-piece", "picture-mix", "picture-mirror", "picture-repeat"] {
        assert!(h.scene.find(&format!("tools-new-picture>##{id}")).is_err(), "{id}");
    }
}

#[test]
fn a_new_picture_is_painted_from_nothing_and_kept_in_its_package() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("new");
    let (mut app, mut h) = beginning(&dir);
    assert_eq!(app.new_asset.form.name, "new_picture", "it has a name to begin with");
    app.new_asset.form.name = "temple_moss".to_owned();
    frames(&mut h, &mut app, 2);
    click(&mut h, &mut app, &format!("{NEW}>new-picture-way-0"));
    frames(&mut h, &mut app, 3);
    assert_eq!(app.pixels.tag.as_deref(), Some(r"bitm:halo2\user\mine-00000001\textures\temple_moss"));
    let doc = app.visible_doc().unwrap();
    assert_eq!(app.doc_title(doc), "temple_moss");
    assert!(!app.link_page_open(LinkPage::NewPicture), "the page has done its work");
    assert_eq!(shown(&app, [0, 0]), [0; 4]);
    // It is painted as any picture is, and saved into its own item.
    let ([a, b, c, d], _) = h.scene.find(SHEET).unwrap();
    click(&mut h, &mut app, &format!("{},{}", (a + c) * 0.5, (b + d) * 0.5));
    assert!(app.doc_dirty(doc));
    app.dispatch(app.save_action().unwrap());
    assert!(!app.doc_dirty(doc));
    let own = app.own_picture(doc).unwrap();
    let png = std::fs::read(dir.0.join("data/packages/mine").join(own.source)).unwrap();
    assert!(::workspace::decode_png(&png).unwrap().rgba.chunks_exact(4).any(|p| p[3] > 0));

    // It is called something else, and stays in front.
    click(&mut h, &mut app, "pane-picture-layers>##picture-name");
    step(&mut h, &mut app, &Step::Type("_wet".into()));
    step(&mut h, &mut app, &Step::Key(Key::Enter, 1));
    frames(&mut h, &mut app, 3);
    let tag = app.own_picture(doc).unwrap().tag;
    assert!(tag.contains("_wet") && tag != own.tag, "{tag}");
    assert_eq!(app.pixels.tag.as_deref(), Some(tag.as_str()));
    assert!(h.scene.find(SHEET).is_ok() && !app.doc_dirty(doc));
}

/// The kit's weapon, in a level with nobody in it.
#[test]
fn a_weapon_is_under_the_page_everywhere_it_is_seen_and_a_press_paints_on_it_there() {
    use crate::app::in_hands::seen::Way;
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("seen");
    let name = r"objects\weapons\multiplayer\pogo\unsc\pogo_unsc";
    let (mut app, mut h) = opened_on(&dir, crate::api::models::tests::with_first_person(), name);
    let card = |way: &str| format!("pane-picture-seen>###picture-seen-{way}");
    for _ in 0..200 {
        frames(&mut h, &mut app, 1);
        if h.scene.find(&card("ground")).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    for way in Way::ALL {
        assert!(h.scene.find(&card(way.id())).is_ok(), "{way:?}");
    }
    let way = |app: &mut App| {
        let users = app.bitmap_users(&format!("bitm:{name}")).unwrap();
        app.bitmap_way(&users)
    };
    assert_eq!((way(&mut app), app.pixels.page.sides()), (Some(Way::Ground), Sides::Flat));
    click(&mut h, &mut app, &card("hands"));
    assert_eq!((way(&mut app), app.pixels.page.sides()), (Some(Way::Hands), Sides::Both));
    assert!(h.scene.find(WORN).is_ok());
    // It says it changes this level alone, until its box is off.
    let tag = format!("bitm:{name}");
    assert!(app.loaded_map().is_none() || !app.picture_changes(&tag).unwrap().everywhere);
    if app.loaded_map().is_some() {
        click(&mut h, &mut app, "pane-picture-seen>###picture-seen-only");
        assert!(app.picture_changes(&tag).unwrap().everywhere);
    }
    // Nobody is there to hold it.
    click(&mut h, &mut app, &card("held"));
    assert_eq!(way(&mut app), Some(Way::Hands));
    // Over the model, 3 is its third way.
    step(&mut h, &mut app, &Step::Move(WORN.into()));
    frames(&mut h, &mut app, 2);
    step(&mut h, &mut app, &Step::Key(Key::Key3, 1));
    frames(&mut h, &mut app, 2);
    assert_eq!(way(&mut app), Some(Way::Ground));
}

/// The kit's weapon with nothing for the first person: it is in your hands as
/// it lies, and the button goes to where that is set up.
#[test]
fn a_weapon_with_no_arms_says_so_and_goes_to_where_they_are_set_up() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("seen-bare");
    let name = r"objects\weapons\multiplayer\pogo\unsc\pogo_unsc";
    let (mut app, mut h) = opened_on(&dir, crate::api::models::tests::with_a_holder(), name);
    let button = "pane-picture-seen>###picture-seen-set-up";
    for _ in 0..200 {
        frames(&mut h, &mut app, 1);
        if h.scene.find(button).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let ways = app.bitmap_ways_now().unwrap();
    use crate::app::in_hands::seen::Way;
    assert_eq!(Way::ALL.map(|w| ways.title(w)), ["In your hands", "Held by Tartarus", "On the ground", "From far"]);
    let weapon = ways.object;
    // By its corner: one with a button under it takes a press less far down.
    let card = |id: &str| {
        let ([x, y, _, _], _) = h.scene.find(&format!("pane-picture-seen>###picture-seen-{id}")).unwrap();
        [x, y]
    };
    let before = |a: [f32; 2], b: [f32; 2]| a[1] < b[1] || (a[1] == b[1] && a[0] < b[0]);
    assert!(before(card("held"), card("ground")) && before(card("ground"), card("hands")));
    // Nothing of who holds it reads, so his card is off and brings nothing.
    assert!(ways.way(Way::Held).is_err());
    click(&mut h, &mut app, "pane-picture-seen>###picture-seen-held");
    assert!(h.scene.find(WORN).is_err());
    click(&mut h, &mut app, "pane-picture-seen>###picture-seen-ground");
    // The numbers follow the cards: 1 is his, which is refused.
    for (key, expected) in [(Key::Key3, Way::Hands), (Key::Key2, Way::Ground), (Key::Key1, Way::Ground)] {
        step(&mut h, &mut app, &Step::Move(WORN.into()));
        frames(&mut h, &mut app, 2);
        step(&mut h, &mut app, &Step::Key(key, 1));
        frames(&mut h, &mut app, 3);
        let users = app.bitmap_users(&format!("bitm:{name}")).unwrap();
        assert_eq!(app.bitmap_way(&users), Some(expected), "wrong card for {key:?}");
    }
    click(&mut h, &mut app, button);
    frames(&mut h, &mut app, 2);
    assert_eq!(app.front_doc(), Some(crate::app::Doc::Tag(weapon)));
    assert!(app.as_fields(weapon));
    assert_eq!(app.nav_location().path.as_deref(), Some("first_person"));
}

/// The level's floor, which glows.
const GLOW: &str = r"levels\test\bitmaps\floor_lightmap";

/// The brush goes from the picture of the colour to that of the glow, in the
/// same tab, and back to what was painted.
#[test]
fn the_brush_paints_the_colour_or_the_glow_of_one_thing() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("paint-on");
    let (mut app, mut h) = opened_on(&dir, fixture::fixture_with_glow(), FLOOR);
    let on = |n: usize| format!("tools-picture>###picture-paint-on-{n}");
    for _ in 0..200 {
        frames(&mut h, &mut app, 1);
        if h.scene.find(&on(1)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(h.scene.find(&on(1)).is_ok() && h.scene.find(&on(2)).is_err(), "it has no bumps");
    let (from, to) = (pixel(&h, 0.0, 0.0), pixel(&h, 1.0, 0.0));
    drag(&mut h, &mut app, &from, &to);
    assert_eq!(names(&app)[1..], ["Paint"]);

    let tabs = app.tabs().len();
    click(&mut h, &mut app, &on(1));
    frames(&mut h, &mut app, 3);
    let front_is = |app: &App| app.pixels.tag.clone().unwrap();
    assert_eq!((front_is(&app), app.tabs().len()), (format!("bitm:{GLOW}"), tabs));
    assert_eq!((shown(&app, [0, 0]), names(&app).len()), (fixture::GLOW_RGBA, 1));
    let floor = app.bitmap_users(&front_is(&app)).unwrap();
    assert_eq!(app.bitmap_preview_subject(&floor), Subject::User(SURFACE.to_owned()));
    let made = app.picture_material_now().unwrap();
    assert_eq!(made.on, Some(PaintOn::Glow));
    assert_eq!(painted(&app, &made).as_deref(), Some("1 layer of yours on Colour"));

    click(&mut h, &mut app, &on(0));
    frames(&mut h, &mut app, 3);
    assert_eq!((front_is(&app), names(&app).len()), (format!("bitm:{FLOOR}"), 2));
    let made = app.picture_material_now().unwrap();
    assert_eq!(painted(&app, &made), None, "nothing else of it is painted");
    step(&mut h, &mut app, &Step::Move(from.clone()));
    for (key, tag) in [(Key::L, GLOW), (Key::C, FLOOR)] {
        step(&mut h, &mut app, &Step::Key(key, 1));
        frames(&mut h, &mut app, 4);
        assert_eq!(front_is(&app), format!("bitm:{tag}"));
    }
    assert_eq!((app.tabs().len(), names(&app).len()), (tabs, 2));
}

/// On bumps the brush says what stands out: in white and black, on a layer
/// that leans what is under it, which the level has as the game keeps it.
#[test]
fn the_brush_presses_into_the_bumps_of_a_thing() {
    const BUMPS: &str = r"levels\test\bitmaps\floor_lightmap";
    const LEANS: [u8; 4] = [218, 128, 218, 255];
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("paint-bumps");
    let (mut app, mut h) = opened_on(&dir, fixture::fixture_with_bumps(), FLOOR);
    let mut words = [0xff80_80ff_u32; 256];
    words[usize::from(fixture::BUMP_NUMBER)] = 0xffda_80da;
    app.session.scene_palette = Some(words.into());
    let on = |n: usize| format!("tools-picture>###picture-paint-on-{n}");
    for _ in 0..200 {
        frames(&mut h, &mut app, 1);
        if h.scene.find(&on(1)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    click(&mut h, &mut app, &on(1));
    frames(&mut h, &mut app, 3);
    assert_eq!(app.pixels.tag, Some(format!("bitm:{BUMPS}")));
    assert_eq!(app.picture_material_now().unwrap().on, Some(PaintOn::Bumps));
    assert_eq!((shown(&app, [0, 0]), names(&app).len()), (LEANS, 1), "what its numbers stand for");
    // The two ways it is kept are looked at beside each other, until it is
    // put on something again.
    let both = "##picture-layers>###picture-both-on";
    assert!(app.bumps_by_number().is_some_and(|by| by.is_ok()));
    let in_view = |h: &Headless| {
        let (_, [x, y]) = h.scene.find(both).unwrap();
        let [left, top, right, bottom] = h.scene.windows.iter()
            .find(|window| window.name.contains("##picture-layers"))
            .expect("the Layers scroll pane").inner;
        (left..right).contains(&x) && (top..bottom).contains(&y)
    };
    for _ in 0..8 {
        if in_view(&h) {
            break;
        }
        step(&mut h, &mut app, &Step::Move("win:##picture-layers".into()));
        step(&mut h, &mut app, &Step::Wheel(-3.0));
    }
    assert!(in_view(&h), "Show both can be reached in the Layers pane");
    click(&mut h, &mut app, both);
    assert!(app.bitmap_preview.both);
    assert!(app.bitmap_both_ways([64, 32]).is_ok());
    frames(&mut h, &mut app, 2);
    click(&mut h, &mut app, both);
    assert!(!app.bitmap_preview.both);

    // The brush covers the four by four of it: level all over.
    let (from, to) = (pixel(&h, 0.0, 0.0), pixel(&h, 1.0, 0.0));
    drag(&mut h, &mut app, &from, &to);
    let paint = app.pixels.doc.as_ref().unwrap().layers()[1].clone();
    assert!(paint.relief && paint.canvas().unwrap().pixel(1, 1) == [255; 4], "white to start");
    assert_eq!(shown(&app, [1, 1]), LEANS);
    app.picture_edit(None, |d| d.write_pixels(paint.id, bitmap_edit::Rect::new(2, 0, 2, 4), &[0; 32])).unwrap();
    assert!(shown(&app, [1, 1])[0] > LEANS[0] && shown(&app, [0, 1]) == LEANS, "it goes down to the right");
    assert_eq!(in_map(&app, [1, 1]), shown(&app, [1, 1]));

    click(&mut h, &mut app, &on(0));
    frames(&mut h, &mut app, 3);
    let (from, to) = (pixel(&h, 0.0, 0.0), pixel(&h, 1.0, 0.0));
    drag(&mut h, &mut app, &from, &to);
    assert_eq!(shown(&app, [0, 0]), PAINT, "its colour is painted in the colour in hand");

    // Asked to, a stroke here sinks in there, and is taken back as one.
    assert!(app.pixels_undo(false).unwrap());
    app.pixels.press = true;
    drag(&mut h, &mut app, &from, &to);
    let there = |app: &App| app.picture_layers(&format!("bitm:{BUMPS}"), 0);
    assert_eq!(app.pixels.tag, Some(format!("bitm:{FLOOR}")));
    assert_eq!(there(&app), 2);
    assert!(app.pixels_undo(false).unwrap());
    assert_eq!(there(&app), 1);
    step(&mut h, &mut app, &Step::Move(from.clone()));
    for (key, path) in [(Key::U, BUMPS), (Key::C, FLOOR)] {
        step(&mut h, &mut app, &Step::Key(key, 1));
        frames(&mut h, &mut app, 4);
        assert_eq!(app.pixels.tag, Some(format!("bitm:{path}")));
        assert_eq!(there(&app), 1, "switching sheets changed the number of relief layers");
    }
}

/// How it glows is under the layers of the glow, and what is dragged there
/// stands the clock of every picture; what else the material is made of is
/// opened from there.
#[test]
fn the_glow_is_changed_under_its_layers() {
    use shader_edit::instance::{GlowEdit, Swing};
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("glow");
    let (mut app, mut h) = opened_on(&dir, fixture::fixture_with_glow(), FLOOR);
    app.bitmap_users(&format!("bitm:{FLOOR}")).unwrap();
    app.picture_paint_on(PaintOn::Glow).unwrap();
    frames(&mut h, &mut app, 4);
    let part = |id: &str| format!("pane-picture-layers>##{id}");
    let there = |h: &Headless, id: &str| h.scene.items.iter().any(|i| i.label.contains(id));
    assert!(there(&h, "picture-glow-swing-in") && !there(&h, "picture-glow-seconds-in"), "it stays as it is");
    let original = app.picture_material_now().unwrap().glow.clone().unwrap();
    app.picture_glow(&GlowEdit::Swing(Swing::Gently), None).unwrap();
    app.picture_glow(&GlowEdit::Seconds(8.0), None).unwrap();
    frames(&mut h, &mut app, 4);
    let made = app.picture_material_now().unwrap();
    assert_eq!(made.disc_glow(), Some(&original));
    assert_ne!(made.glow.as_ref(), made.disc_glow());
    assert!(there(&h, "picture-glow-seconds-in"));
    let bar = "pane-picture-layers>##picture-glow-bar-in";
    h.into_sight(&mut app, "pane-picture-layers", bar);
    let ([a, b, c, d], _) = h.scene.find(bar).unwrap();
    let at = |share: f32| format!("{},{}", a + (c - a) * share, (b + d) * 0.5);
    drag(&mut h, &mut app, &at(0.1), &at(0.5));
    assert!(!app.object_clock.runs());
    assert!((app.object_clock.now() - 4.0).abs() < 0.2, "{}", app.object_clock.now());

    h.into_sight(&mut app, "pane-picture-layers", &part("picture-under-0-open"));
    click(&mut h, &mut app, &part("picture-under-0-open"));
    frames(&mut h, &mut app, 3);
    assert_eq!(app.pixels.tag, Some(format!("bitm:{FLOOR}")));
    assert!(!there(&h, "picture-glow-swing-in"));
}

/// The mark at a row's end says that it was changed, and a press on it puts
/// that back alone.
#[test]
fn what_is_changed_of_the_material_is_marked_and_goes_back() {
    use shader_edit::instance::{GlowEdit, GlowPart, Swing};
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("glow-marks");
    let (mut app, mut h) = opened_on(&dir, fixture::fixture_with_glow(), FLOOR);
    app.bitmap_users(&format!("bitm:{FLOOR}")).unwrap();
    app.picture_paint_on(PaintOn::Glow).unwrap();
    frames(&mut h, &mut app, 4);
    let made = |app: &mut App| app.picture_material_now().unwrap();
    let first = GlowPart::Colour(0);
    let was = made(&mut app);
    assert!(was.glow_was(first).is_none() && was.under_was(0).is_none());
    let mark = |id: &str| format!("pane-picture-layers>##{id}-mark");
    // The pane is longer than the window: its foot is come to with the wheel.
    let put_back = |h: &mut Headless, app: &mut App, mark: &str| {
        h.into_sight(app, "pane-picture-layers", mark);
        click(h, app, mark);
    };

    app.picture_glow(&GlowEdit::Colour { n: 0, rgb: 0x12_3456 }, None).unwrap();
    frames(&mut h, &mut app, 3);
    assert_eq!(made(&mut app).glow_was(first), was.glow.as_ref());
    put_back(&mut h, &mut app, &mark("picture-glow-0"));
    assert_eq!(made(&mut app).glow, was.glow);

    app.picture_glow(&GlowEdit::Swing(Swing::Gently), None).unwrap();
    frames(&mut h, &mut app, 3);
    let now = made(&mut app);
    assert!(now.glow_was(GlowPart::Swing).is_some() && now.glow_was(first).is_none());
    put_back(&mut h, &mut app, &mark("picture-glow-swings"));
    assert_eq!(made(&mut app).glow, was.glow);

    app.picture_put_under(0, None).unwrap();
    frames(&mut h, &mut app, 3);
    assert_eq!(made(&mut app).under_was(0), Some(Some(FLOOR)));
    put_back(&mut h, &mut app, &mark("picture-under-0"));
    assert_eq!(made(&mut app).pictures, was.pictures);
    assert_eq!(made(&mut app).under_was(0), None);
}

/// Where the bar has no room for their words, what a stroke keeps to and
/// where it sinks in are tools of it.
#[test]
fn a_narrow_page_keeps_the_choices_of_a_stroke_on_its_bar() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("narrow");
    let (mut app, mut h) = opened_on(&dir, fixture::fixture_with_bumps(), FLOOR);
    app.bitmap_users(&format!("bitm:{FLOOR}")).unwrap();
    h.resize([2200.0, 900.0]);
    frames(&mut h, &mut app, 4);
    for id in ["piece", "press"] {
        assert!(h.scene.find(&format!("tools-picture>###picture-{id}")).is_ok(), "{id} has its words");
    }
    // Too narrow for the words, with room for every tool.
    h.resize([1680.0, 900.0]);
    frames(&mut h, &mut app, 4);
    assert!(h.scene.find("tools-picture>###picture-piece").is_err());
    for (id, on) in [("piece", (true, false)), ("press", (true, true))] {
        click(&mut h, &mut app, &format!("tools-picture>##picture-{id}"));
        assert_eq!((app.pixels.one_piece, app.pixels.press), on);
    }
}

/// The floor is the level's own: it is seen in one place.
#[test]
fn what_only_the_level_wears_has_no_other_ways() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("seen-floor");
    let (app, h) = opened(&dir);
    assert!(!app.bitmap_has_ways());
    assert!(h.scene.find("pane-picture-seen").is_err());
}

#[test]
fn a_new_picture_begins_from_the_game_s_size_or_from_a_file() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("new-from");
    let (mut app, mut h) = beginning(&dir);
    click(&mut h, &mut app, &format!("{NEW}>new-picture-way-1"));
    let tag = tag_api::find_tag(app.shown_tags(), &format!("bitm:{FLOOR}")).unwrap();
    click(&mut h, &mut app, &format!("pick-{:x}", tag.0));
    frames(&mut h, &mut app, 3);
    assert_eq!(app.pixels.tag.as_deref(), Some(r"bitm:halo2\user\mine-00000001\textures\floor"));
    let d = app.pixels.doc.as_ref().unwrap();
    assert_eq!((d.width(), d.height()), (4, 4));
    assert_eq!(shown(&app, [0, 0]), [0; 4], "none of the disc's pixels go into a package");
    // A file dropped here stays a preview until Keep.
    app.open_tool_page(LinkPage::NewPicture);
    frames(&mut h, &mut app, 3);
    let file = dir.0.join("Red Rust.png");
    std::fs::write(&file, bitmap_edit::encode_png(2, 1, &PAINT.repeat(2)).unwrap()).unwrap();
    assert!(app.picture_drop(&file));
    frames(&mut h, &mut app, 4);
    assert_eq!(app.new_asset.staged.as_ref().unwrap().file, "Red Rust.png");
    assert_eq!(app.pixels.tag.as_deref(), Some(r"bitm:halo2\user\mine-00000001\textures\floor"));
    click(&mut h, &mut app, "pane-new-picture-about>##staged-keep");
    assert!(app.new_asset.staged.is_none());
    assert_eq!(app.pixels.tag.as_deref(), Some(r"bitm:halo2\user\mine-00000001\textures\red_rust"));
    assert_eq!(shown(&app, [1, 0]), PAINT);
}

#[test]
fn one_that_is_to_be_made_opens_on_make_with_its_words() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("new-make");
    let (mut app, mut h) = beginning(&dir);
    app.new_asset.form.prompt = "wet moss on stone".to_owned();
    click(&mut h, &mut app, &format!("{NEW}>new-picture-way-3"));
    frames(&mut h, &mut app, 3);
    assert!(h.scene.find("picture-make>make-four").is_ok());
    assert!(app.pixels.make_from.is_none(), "Make has taken the words");
}

#[test]
fn comparing_without_a_pack_leaves_the_picture_and_its_layers_alone() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("compare-without-pack");
    let (mut app, mut h) = opened(&dir);
    app.upscale = crate::upscale::Upscale::at(dir.0.clone());
    let layers = names(&app);
    let original = in_map(&app, [0, 0]);
    click(&mut h, &mut app, "tools-picture>###picture-view-4");
    assert_eq!(app.upscale_showing(), Some((false, 1.0 / 3.0)));
    let [base, twice, four] = app.upscale_samples(None).unwrap();
    assert_eq!(base.unwrap().width, 4);
    assert!(twice.is_none() && four.is_none());
    assert!(h.scene.find("screen-picture>###upscale-compare").is_ok());
    assert!(h.scene.find("pane-picture-upscale-queue").is_ok());
    click(&mut h, &mut app, "tools-picture>###upscale-skip");
    assert!(app.upscale.excluded(FLOOR));
    assert!(crate::upscale::Upscale::at(dir.0.clone()).excluded(FLOOR));
    click(&mut h, &mut app, "pane-picture-upscale-queue>###upscale-undo");
    assert!(!app.upscale.excluded(FLOOR));
    click(&mut h, &mut app, "tools-picture>###upscale-mode-0");
    let size = h.scene.find("tools-picture>###upscale-size").unwrap().0;
    let zoom = h.scene.find("tools-picture>###upscale-zoom").unwrap().0;
    click(&mut h, &mut app, "tools-picture>###upscale-mode-1");
    assert_eq!(h.scene.find("tools-picture>###upscale-size").unwrap().0, size, "off beside Compare, and in its place");
    assert_eq!(h.scene.find("tools-picture>###upscale-zoom").unwrap().0, zoom);
    assert!(h.scene.find(SHEET).is_err());
    app.upscale_view(Some(true), 0.25);
    frames(&mut h, &mut app, 2);
    assert_eq!(app.upscale_showing(), Some((true, 0.25)));
    click(&mut h, &mut app, "tools-picture>##picture-upscale-views");
    click(&mut h, &mut app, "###picture-view-0");
    assert_eq!(app.upscale_showing(), None);
    assert!(h.scene.find(SHEET).is_ok());
    assert_eq!(names(&app), layers);
    assert_eq!(in_map(&app, [0, 0]), original);
}
