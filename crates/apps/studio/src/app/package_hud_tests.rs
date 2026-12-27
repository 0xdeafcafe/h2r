use serde_json::json;

use super::*;
use crate::app::Action;
use crate::app::graph::Address;
use crate::app::pieces::Front;

const HUD: &str = "\
# The top of the file stays.
name: tried
elements:
  - id: tried.words
    kind: text
    longest: \"Words\"
    at: {anchor: top-left, full: [10, 20]}
  - id: tried.banner
    kind: banner
    longest: \"DONE\"
";

/// An app with the HUD above in front, in a checkout of its own.
struct Desk {
    app: App,
    dir: PathBuf,
    file: PathBuf,
}

impl Desk {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2studio-package-hud-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let huds = dir.join("content/ui/huds");
        std::fs::create_dir_all(&huds).unwrap();
        std::fs::create_dir_all(dir.join("content/ui/screens")).unwrap();
        std::fs::write(dir.join("content/ui/package.toml"), include_str!("../../../../../content/ui/package.toml")).unwrap();
        let file = huds.join("tried.hud.yaml");
        std::fs::write(&file, HUD).unwrap();
        let mut app = App::new();
        app.ui_screens.edit.ours.set_checkout(Some(dir.clone()));
        let address = Address::Other { kind: "hud".into(), rest: "ui/tried".into() };
        app.hop_to(address, "primary");
        // A frame's start: the page it is on comes to the front.
        app.sync_bench();
        Self { app, dir, file }
    }

    fn text(&self) -> String {
        std::fs::read_to_string(&self.file).unwrap()
    }

    fn front(&self) -> Front {
        self.app.flat_front().expect("it is in front")
    }

    fn piece(&mut self, id: &str) -> Piece {
        let front = self.front();
        let pieces = self.app.pieces(&front).unwrap_or_else(|| panic!("{:?}", self.app.package_why()));
        pieces.iter().find(|p| p.id == id).expect("it has it").clone()
    }

    fn moved(&mut self, by: [f32; 2], run: Option<u64>) {
        let (front, p) = (self.front(), self.piece("tried.words"));
        let to = [p.at[0] + by[0], p.at[1] + by[1], p.at[2] + by[0], p.at[3] + by[1]];
        let put = self.app.piece_put(&front, &p, to, run, false).expect("it moves");
        self.app.dispatch(put);
    }

    fn full(&mut self) -> (i16, i16) {
        self.app.package_follow("tried").unwrap();
        self.app.package_huds.piece("tried", "tried.words").unwrap().at.full
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_move_is_written_and_a_drag_is_one_step() {
    let mut d = Desk::new("move");
    assert_eq!(d.front(), Front::Package("tried".into()));
    for _ in 0..3 {
        d.moved([2.0, -1.0], Some(4));
    }
    assert_eq!(d.full(), (16, 17));
    assert!(d.text().starts_with("# The top of the file stays."));
    assert!(d.piece("tried.words").changed);
    d.moved([1.0, 0.0], Some(5));
    d.app.dispatch(Action::Undo);
    assert_eq!(d.full(), (16, 17));
    d.app.dispatch(Action::Undo);
    assert_eq!(d.text(), HUD, "Undo puts back the very text");
    assert!(!d.app.can_undo(), "nothing behind it is taken instead");
    d.app.dispatch(Action::Redo);
    assert_eq!(d.full(), (16, 17));
}

#[test]
fn a_piece_goes_back_to_how_it_was_opened() {
    let mut d = Desk::new("back");
    d.moved([5.0, 5.0], None);
    let set = |field: &str, to: Json| PackageHudAction::Set { piece: "tried.words".into(), fields: vec![(field.into(), to)], run: None };
    d.app.dispatch(Action::PackageHud("tried".into(), set("justify", json!("end"))));
    d.app.dispatch(Action::PackageHud("tried".into(), set("at.half", json!([1, 2]))));
    let (front, piece) = (d.front(), d.piece("tried.words"));
    d.app.dispatch(App::piece_put_back(&front, &piece).unwrap());
    let piece = d.piece("tried.words");
    assert!(!piece.changed);
    assert_eq!(d.app.package_huds.piece("tried", "tried.words").unwrap().at.half, None);
}

#[test]
fn a_file_somebody_else_wrote_starts_its_steps_again() {
    let mut d = Desk::new("else");
    d.moved([5.0, 5.0], None);
    assert!(d.app.can_undo());
    std::fs::write(&d.file, HUD.replace("[10, 20]", "[100, 200]")).unwrap();
    assert_eq!(d.full(), (100, 200));
    assert!(!d.app.can_undo(), "a step would take their change away");
}

#[test]
fn what_the_file_refuses_leaves_it_as_it_was() {
    let mut d = Desk::new("refused");
    d.app.package_follow("tried").unwrap();
    let fields = [("at.anchor".to_owned(), json!("the middle"))];
    assert!(d.app.package_put("tried", "tried.words", &fields, None).is_err());
    assert_eq!(d.text(), HUD);
    std::fs::write(&d.file, "name: tried\nelements: 4\n").unwrap();
    let front = d.front();
    assert!(d.app.pieces(&front).is_none());
    assert!(d.app.package_why().is_some_and(|why| !why.is_empty()));
}

#[test]
fn what_the_game_places_and_what_is_not_in_a_shape_stay() {
    let mut d = Desk::new("stays");
    assert_eq!(d.piece("tried.banner").stays, Some(GAME_PLACES));
    assert_eq!(d.piece("tried.words").stays, None);
    d.app.hud.state.mode = Mode::Half;
    assert_eq!(d.piece("tried.words").stays, Some(NOT_IN_SHAPE));
}

#[test]
fn another_corner_leaves_it_where_it_is() {
    let mut d = Desk::new("corner");
    let was = d.piece("tried.words").at;
    for corner in 0..5 {
        let e = d.app.package_huds.piece("tried", "tried.words").unwrap().clone();
        let fields = held_to(&e, corner).unwrap();
        d.app.package_put("tried", "tried.words", &fields, None).unwrap();
        assert_eq!(d.piece("tried.words").at, was, "{corner}");
    }
    let banner = d.app.package_huds.piece("tried", "tried.banner").unwrap();
    assert_eq!(held_to(banner, 0), None);
}

#[test]
fn the_one_put_together_has_no_file_to_change() {
    let mut app = App::new();
    let name = views::superbounce_all::NAME;
    app.hud.state.mode = Mode::Quarter;
    assert!(app.package_draw(name, false).is_some(), "{:?}", app.package_why());
    assert!(!app.package_pieces(name).unwrap().is_empty());
    assert_eq!(app.package_put(name, "sb.arm", &[], None), Err(TOGETHER.to_owned()));
}

#[test]
fn every_field_that_is_put_back_is_one_that_is_read() {
    let hud = data::builtin("ctf");
    for e in &hud.elements {
        for name in ["at.anchor", "at.full", "at.registration"] {
            assert!(!field(e, None, name).is_null(), "{}: {name}", e.id);
        }
    }
    let known = |name: &&str| hud.elements.iter().any(|e| !field(e, Some("a reason"), name).is_null());
    let unknown: Vec<_> = FIELDS.into_iter().filter(|name| !known(name)).collect();
    assert!(unknown.iter().all(|n| *n == "art.name"), "{unknown:?}");
}
