use serde_json::json;

use super::*;
use crate::app::Action;
use crate::app::graph::Address;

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

impl Desk {
    fn act(&mut self, action: PackageHudAction) {
        self.app.dispatch(Action::PackageHud("tried".into(), action));
    }

    fn ids(&mut self) -> Vec<&'static str> {
        self.app.package_follow("tried").unwrap();
        self.app.package_huds.read("tried").unwrap().hud.elements.iter().map(|e| e.id).collect()
    }
}

fn own(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| (*id).to_owned()).collect()
}

#[test]
fn pieces_are_copied_deleted_and_put_in_another_order_with_undo() {
    let mut d = Desk::new("list");
    assert_eq!(d.ids(), ["tried.words", "tried.banner"]);
    assert_eq!(d.app.package_huds.on(), Some("tried.words"), "the first until another is picked");
    let both = own(&["tried.words", "tried.banner"]);
    d.act(PackageHudAction::PickAll { on: "tried.banner".into(), all: both.clone() });
    assert_eq!((d.app.package_huds.on(), d.app.package_huds.all()), (Some("tried.banner"), both.clone()));

    d.act(PackageHudAction::Duplicate(own(&["tried.words"])));
    assert_eq!(d.ids(), ["tried.words", "tried.words-2", "tried.banner"]);
    assert_eq!(d.app.package_huds.all(), ["tried.words-2"], "the copy is picked");
    assert!(d.piece("tried.words-2").changed && d.piece("tried.words-2").drawn);

    d.act(PackageHudAction::Move { pieces: own(&["tried.words"]), at: 3, copies: false });
    assert_eq!(d.ids(), ["tried.words-2", "tried.banner", "tried.words"]);
    d.act(PackageHudAction::Copy(both));
    d.act(PackageHudAction::Paste(0));
    assert_eq!(d.ids(), ["tried.banner-2", "tried.words-3", "tried.words-2", "tried.banner", "tried.words"]);
    d.act(PackageHudAction::Delete(own(&["tried.banner-2", "tried.words-3"])));
    assert_eq!(d.app.package_huds.all(), ["tried.words-2"], "the one in their place is picked");

    d.app.dispatch(Action::Undo);
    assert_eq!(d.app.package_huds.all(), ["tried.banner-2", "tried.words-3"], "what comes back is picked");
    for _ in 0..3 {
        d.app.dispatch(Action::Undo);
    }
    assert_eq!(d.text(), HUD, "each was one step, and the text is as it was");
}

#[test]
fn every_new_piece_is_drawn_and_named_after_the_others() {
    let mut d = Desk::new("new");
    for (at, (kind, _)) in kit::PLAIN.iter().enumerate() {
        d.act(PackageHudAction::Add(at, NewPiece::Plain(*kind)));
        let id = d.ids()[at];
        assert_eq!(id, format!("tried.{}", if *kind == "banner" { "banner-2" } else { *kind }));
        assert_eq!(d.app.package_huds.on(), Some(id));
        d.piece(id);
    }
    let hud = r"ui\hud\scoreboard".to_owned();
    let widget = kit::widgets_of(&HudRef::Named(r"ui\hud\scoreboard")).remove(0);
    d.act(PackageHudAction::Add(99, NewPiece::Like { hud, widget: widget.clone(), meter: false }));
    let id = *d.ids().last().unwrap();
    assert_eq!(id, format!("tried.{widget}"));
    assert!(d.piece(id).notes.is_empty(), "it is as the one it copies");
}

#[test]
fn a_hud_can_be_left_with_no_pieces() {
    let mut d = Desk::new("none");
    d.act(PackageHudAction::Delete(own(&["tried.words", "tried.banner"])));
    assert!(d.ids().is_empty());
    assert_eq!(d.app.package_huds.on(), None);
    let front = d.front();
    assert!(d.app.pieces(&front).is_some_and(|p| p.is_empty()), "{:?}", d.app.package_why());
    assert!(d.app.package_insert("tried", None, &[]).is_err(), "nothing is copied");
    d.app.dispatch(Action::Undo);
    assert_eq!(d.text(), HUD);
}

#[test]
fn a_piece_the_packages_code_does_not_know_is_said() {
    let text = data::BUILTIN.iter().find(|(name, _)| *name == "oddball").unwrap().1;
    let known = Read::of(text).unwrap();
    assert!(!known.hud.elements.iter().any(|e| known.waits(e.id)), "{:?}", known.fed);
    let (copied, ids) = pieces::put(text, 0, &pieces::take(text, &own(&["odd.time"])).unwrap()).unwrap();
    let read = Read::of(&copied).unwrap();
    assert!(read.waits(&ids[0]) && !read.waits("odd.time"));
    let gone = Read::of(&pieces::remove(text, &own(&["odd.time"])).unwrap()).unwrap();
    assert_eq!(gone.fed.lost, ["odd.time"]);
}

impl Desk {
    fn uses(&mut self, part: &str) -> Vec<Use> {
        self.app.package_follow("tried").unwrap();
        self.app.package_huds.uses().iter().filter(|u| u.part == part).cloned().collect()
    }
}

#[test]
fn a_part_is_put_in_moved_and_copied_whole_each_in_one_step() {
    let mut d = Desk::new("part");
    let front = d.front();
    let at = [540.0, 400.0];
    d.app.menus_use_part(&front, "icon-text", Some(at)).unwrap();
    let ids = own(&["tried.icon-text", "tried.icon-text.icon"]);
    assert_eq!(d.app.package_huds.all(), ids, "it is picked whole");
    let place = d.app.package_huds.piece("tried", "tried.icon-text").unwrap().at;
    assert_eq!(place.anchor, Anchor::BottomRight, "the nearest corner");
    assert!(place.half.is_some() && place.quarter.is_some());
    let (words, icon) = (d.piece(&ids[0]), d.piece(&ids[1]));
    assert!(words.part.is_some() && words.part == icon.part);
    let round = [words.at[0].min(icon.at[0]), words.at[1].min(icon.at[1]), words.at[2].max(icon.at[2]), words.at[3].max(icon.at[3])];
    for i in 0..2 {
        assert!(((round[i] + round[i + 2]) * 0.5 - at[i]).abs() <= 2.0, "{round:?} is round {at:?}");
    }

    let to = [icon.at[0] + 5.0, icon.at[1] - 3.0, icon.at[2] + 5.0, icon.at[3] - 3.0];
    let put = d.app.piece_put(&front, &icon, to, None, false).unwrap();
    d.app.dispatch(put);
    let now = d.app.package_huds.piece("tried", "tried.icon-text").unwrap().at;
    assert_eq!(now.full, (place.full.0 + 5, place.full.1 - 3), "the words go with the picture");
    assert_eq!(now.half, place.half, "in the shape shown alone");

    d.act(PackageHudAction::Duplicate(ids));
    assert_eq!(d.uses("icon-text").iter().map(|u| u.id.clone()).collect::<Vec<_>>(), ["tried.icon-text", "tried.icon-text-2"]);
    assert_eq!(d.app.package_huds.all(), ["tried.icon-text-2", "tried.icon-text-2.icon"]);
    for _ in 0..3 {
        d.app.dispatch(Action::Undo);
    }
    assert_eq!(d.text(), HUD);
}

#[test]
fn a_piece_that_left_its_part_is_said_and_put_back() {
    let mut d = Desk::new("drift");
    let front = d.front();
    d.app.menus_use_part(&front, "icon-text", None).unwrap();
    let was = d.app.package_huds.piece("tried", "tried.icon-text.icon").unwrap().at.full;
    let fields = [("at.full".to_owned(), json!([was.0 + 3, was.1]))];
    d.app.package_put("tried", "tried.icon-text.icon", &fields, None).unwrap();
    let on = d.uses("icon-text").remove(0);
    assert_eq!(on.drift.len(), 1);
    assert_eq!(parts::drift_words(&on.drift[0]), "3 pixels right");
    let said = d.app.piece_checks(&front);
    assert!(said.iter().any(|c| c.kind == "part" && !c.warning && c.pieces == ["tried.icon-text.icon"]), "{said:?}");
    d.act(PackageHudAction::Straighten("tried.icon-text".into()));
    assert!(d.uses("icon-text")[0].drift.is_empty());
}

#[test]
fn what_the_game_places_takes_no_place() {
    use crate::app::menus::parts::PartTo;
    let mut d = Desk::new("row");
    let front = d.front();
    for part in ["counter", "message"] {
        assert_eq!(d.app.menus_part_to(Some(&front), part, Some([300.0, 300.0])), Ok(PartTo::Hud(None)), "{part}");
        d.app.menus_use_part(&front, part, Some([300.0, 300.0])).unwrap();
        assert_eq!(d.uses(part).len(), 1, "{part}");
    }
    assert!(d.app.menus_part_to(Some(&front), "no-such", None).is_err());
    let all = Front::Package(views::superbounce_all::NAME.into());
    assert_eq!(d.app.menus_part_to(Some(&all), "line", None), Err(TOGETHER.to_owned()));
}

#[test]
fn every_part_has_a_picture() {
    let mut app = App::new();
    let fonts = app.kit_fonts();
    for part in app.hud_parts().iter() {
        assert!(app.draw_hud_part(&part.name));
        let drawn = app.package_huds.part_picture(&part.name, fonts).unwrap().as_ref();
        let picture = drawn.unwrap_or_else(|why| panic!("{}: {why}", part.name));
        assert_eq!(picture.rgba.len(), (picture.width * picture.height * 4) as usize);
        assert_eq!(picture.width * 3, picture.height * 4, "{}", part.name);
    }
}

#[test]
fn a_part_is_made_with_its_file_and_undo_takes_both_away() {
    let mut d = Desk::new("make");
    let file = d.dir.join("content/ui/hud-parts/note.hud.yaml");
    d.act(PackageHudAction::MakePart { ids: own(&["tried.words"]), part: "note".into(), words: "Note".into(), does: "a few words".into() });
    assert!(std::fs::read_to_string(&file).unwrap().starts_with("# Note: a few words\n"));
    assert!(d.app.hud_parts().iter().any(|p| p.name == "note"));
    assert_eq!(d.text(), HUD, "the HUD keeps its pieces");
    assert_eq!(d.app.edit_steps(true, 1), ["Make the part Note"]);
    d.app.dispatch(Action::Undo);
    assert!(!file.exists() && d.app.package_huds.part("note").is_none());
    d.app.dispatch(Action::Redo);
    assert!(file.exists() && d.app.package_huds.part("note").is_some());

    std::fs::write(&file, "somebody else's").unwrap();
    d.app.dispatch(Action::Undo);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "somebody else's", "Undo never takes away what somebody else wrote");
    d.app.hud_parts_again();
    assert!(d.app.package_huds.parts_why().is_some_and(|why| why.contains("note.hud.yaml")));
}
