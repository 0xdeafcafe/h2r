//! The Wrap bench: one of the model's materials' pictures flat, over the
//! whole height, with the faces that show it laid over it. What is picked or
//! under the pointer there, on the model or on the model in squares and
//! colours is lit in all three
//! (docs/apps/studio/design/model.md, "Wrap"). [`page`] is where they stand,
//! [`side`] what is said of what is picked, [`hand`] what a drag of it does.
//! The Shape bench has a pane of its own, `shape::wrap`, which moves corners.

mod hand;
mod page;
mod side;

use std::cell::OnceCell;
use std::sync::Arc;

use bitmap_edit::unwrap::{Line, Look};
use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};
use geometry_edit::mesh_edit::ModalKind;
use map::TagId;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::Piece;

use self::hand::{Drag, Grab, Grip, Moved};
use super::parts::{Draft, short, thousands};
use super::shape::typed;
use super::{Desk, Facts};
use crate::app::map_pack::Picture;
use crate::app::model_view::bright;
use crate::app::model_view::laid::held::{Held, Map};
use crate::app::model_view::laid::{Laid, Made, Sheet, Shown, Skinned, Survey, Tile};
use crate::app::model_view::wearers::Wearers;
use crate::app::model_view::wrap_edit::{Done, Named, WrapOp};
use crate::app::model_view::wrap_paint::Paint;
use crate::app::art_reads::{Got, MapKey, is_reading};
use crate::app::shader_users::Graph;
use crate::app::{Action, App, Doc};
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Tool, check};
use crate::ui::kit::easel::{Corners, Easel, Mark, View};
use crate::ui::kit::field::{Combo, Slider};
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::marks::Over;
use crate::ui::kit::{keys, tabs};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, mid, still, text};
use crate::ui::kit::unwrap::{Unwrapped, Ways};
use crate::ui::shell::Cx;

const HINT: &str = "Drag a piece on the picture to move it on every picture of the material, or press G, R or S to move, turn or size it. Tab goes to the next piece, N to the next thing wrong.";
const GRABS: &str = "X or Y keeps it to a line. Type a number, then click or Return. Escape takes it back.";
const MATERIAL_W: f32 = 150.0;
const PICTURE_W: f32 = 120.0;
/// More pictures than this are a list, not a switch.
const SWITCHED: usize = 4;
/// How far from the ends of the room the line between two pictures stays.
const LINE_ENDS: [f32; 2] = [0.04, 0.9];
/// How wide the slider for a brighter picture is.
const BRIGHTER_W: f32 = 104.0;
/// A picture that can't be read is a square of this many pixels.
const BLANK: [u32; 2] = [256; 2];
/// What the model wears, by the names on the switch.
const WEARING: [(&str, &str, Look); 3] = [
    ("Its pictures", "The pictures as they are. Q goes to the next", Look::Own),
    ("Squares", "Squares in the picture's place. Where they are not square it is pulled out of shape. Q", Look::Checker),
    ("Stretch", "Each face in a colour: red has wider pixels than usual here, blue has narrower ones. Q", Look::Stretch),
];

/// What a row of Check is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wrong {
    Far,
    Nowhere,
    Over,
    Shared,
    Outside,
}

const GRAB_KEYS: [(Key, ModalKind); 3] = [(Key::G, ModalKind::Move), (Key::R, ModalKind::Rotate), (Key::S, ModalKind::Scale)];

/// What of the wrap is picked, or under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Face(u32),
    Piece(u32),
    /// Every piece that wears the place of this one.
    Place(u32),
    Wrong(Wrong),
}

/// Something lit: its faces, where they lie, the lines round them there, and
/// the sides round them on the model once that was asked for.
struct Marked {
    faces: Vec<u32>,
    lies: Vec<Corners>,
    round: Vec<Line>,
    rim: Option<Vec<[u32; 2]>>,
}

/// A press on the picture that may become a drag.
#[derive(Clone, Copy)]
struct Press {
    drag: Drag,
    /// The piece it takes up then, when that is not the one that is held.
    lifts: Option<u32>,
}

/// The materials of the piece that is drawn.
struct Read {
    piece: Arc<Piece>,
    tags: u64,
    made: Vec<Made>,
}

/// A picture of the material, flat.
struct Flat {
    bitmap: Option<(TagId, usize)>,
    /// What was painted on it when it was read.
    rev: u64,
    picture: Result<Arc<Picture>, String>,
    /// How much brighter that starts, and it as it is shown.
    usual: f32,
    solid: Option<(f32, Arc<Picture>)>,
}

impl Flat {
    fn read(app: &App, sheet: Option<&Sheet>) -> Self {
        let bitmap = sheet.map(|s| (s.bitmap, s.image));
        let picture = bitmap.ok_or_else(|| "The material has no picture".to_owned());
        let read = |(id, image): (TagId, usize)| app.disc().read(("picture worn", (u64::from(id.0) << 16) | image as u64), || app.worn_picture(id, image));
        let picture = picture.and_then(read).map(Arc::new);
        let usual = picture.as_ref().map_or(1.0, |p| bright::usual(p));
        Self { bitmap, rev: Self::rev(app, sheet), picture, usual, solid: None }
    }

    /// Changes with what is painted on it. A stroke shows once it ends.
    fn rev(app: &App, sheet: Option<&Sheet>) -> u64 {
        sheet.map_or(0, |s| app.paint_rev(s.bitmap))
    }

    fn is(&self, app: &App, sheet: Option<&Sheet>) -> bool {
        if self.picture.as_ref().is_err_and(|why| is_reading(why)) {
            return false;
        }
        self.bitmap == sheet.map(|s| (s.bitmap, s.image)) && (app.textures.stroke.is_some() || self.rev == Self::rev(app, sheet))
    }

    fn size(&self) -> [u32; 2] {
        self.picture.as_ref().map_or(BLANK, |p| [p.width.max(1), p.height.max(1)])
    }

    /// The picture solid, and as bright as was asked for.
    fn solid(&mut self, bright: Option<f32>) -> Option<Arc<Picture>> {
        let picture = self.picture.as_ref().ok()?;
        let by = bright.unwrap_or(self.usual);
        if self.solid.as_ref().is_none_or(|(at, _)| *at != by) {
            self.solid = Some((by, Arc::new(bright::shown(picture, by))));
        }
        self.solid.as_ref().map(|(_, p)| p.clone())
    }
}

/// What is shown of a material, and how it lies.
struct Shows {
    material: u16,
    tile: Tile,
    flat: Flat,
    /// The picture under the line, with its name, while two are compared.
    under: Option<(String, Flat)>,
    laid: Arc<Laid>,
    survey: OnceCell<Survey>,
    cards: OnceCell<Vec<side::Cut>>,
}

impl Shows {
    fn survey(&self) -> &Survey {
        self.survey.get_or_init(|| self.laid.survey())
    }

    fn cards(&self) -> &[side::Cut] {
        self.cards.get_or_init(|| side::cards(&self.laid, self.survey()))
    }

    fn faces(&self, what: What) -> Vec<u32> {
        let pieces = |of: Vec<u32>| of.into_iter().flat_map(|p| self.laid.faces_in(p)).collect();
        match what {
            What::Face(n) => vec![n],
            What::Piece(p) => self.laid.faces_in(p),
            What::Place(p) => pieces(self.survey().there(p)),
            What::Wrong(Wrong::Far) => self.survey().far.clone(),
            What::Wrong(Wrong::Outside) => self.survey().outside.clone(),
            What::Wrong(Wrong::Over) => pieces(self.survey().over.iter().map(|(p, _)| *p).collect()),
            What::Wrong(Wrong::Nowhere) => self.survey().nowhere.clone(),
            What::Wrong(Wrong::Shared) => pieces(self.survey().rows.iter().filter(|r| r.there > 1).map(|r| r.piece).collect()),
        }
    }

    fn marked(&self, faces: Vec<u32>) -> Marked {
        Marked { lies: self.laid.lie(&faces), round: self.laid.rim_of(&faces), rim: None, faces }
    }

    /// The piece `what` is of, when it is of one.
    fn piece(&self, what: What) -> Option<u32> {
        match what {
            What::Face(n) => self.laid.piece_of(n),
            What::Piece(p) | What::Place(p) => Some(p),
            What::Wrong(_) => None,
        }
    }
}

/// The places what is lit has, in the order they are drawn: what else lies
/// where it does, what is picked, and what the pointer is on.
const SHARED: usize = 0;
const PICKED: usize = 1;
const LIT: usize = 2;

pub(super) struct Lay {
    view: View,
    pub ways: Ways,
    /// The frame it was last read in.
    drawn: Option<usize>,
    read: Option<Read>,
    /// The part the material was last taken from.
    part: Option<String>,
    material: Option<u16>,
    /// What the material uses the picture for.
    sheet: Option<String>,
    /// Another one shows under a line, where that stands, and whether it is
    /// held.
    compares: bool,
    line: f32,
    line_held: bool,
    shows: Option<Shows>,
    picked: Option<What>,
    /// What the pointer is on, as the last frame found it, and as this one
    /// does so far.
    lit: Option<What>,
    next: Option<What>,
    /// What [`Lay::marks`] are of.
    of: [Option<What>; 3],
    marks: [Option<Marked>; 3],
    /// What is picked comes near on the model, once.
    pub near: bool,
    /// How wide the flat picture is, once it was dragged, and how tall the
    /// upper model.
    wide: Option<f32>,
    tall: Option<f32>,
    /// The cards of pieces nothing is wrong with are left out, and more of
    /// them show than the first rows.
    wrong_only: bool,
    all: bool,
    /// The cards go to the piece that is picked, once.
    to_card: bool,
    /// The model it is of, and why how it lies can't be changed.
    tag: Option<TagId>,
    off: Option<String>,
    /// Why the last thing asked was not done.
    why: Option<String>,
    /// What was asked for and waits for the disc, and of which faces: it is
    /// asked for again.
    waits: Option<(Arc<Laid>, WrapOp, Vec<u32>)>,
    /// What becomes of the paint of what is moved.
    paint: Paint,
    /// Which material names which picture, of the map that is shown.
    graph: Option<(MapKey, Got<Graph>)>,
    /// Who else wears the pictures of a material, with the tags as they
    /// were.
    also: Option<((TagId, u16, u64), Wearers)>,
    /// The piece that is picked, or all that is, to take hold of, and
    /// whether there is room for it somewhere else.
    held: Option<Held>,
    own: OnceCell<bool>,
    press: Option<Press>,
    drag: Option<Drag>,
    /// What a key began.
    grab: Option<Grab>,
    /// The number that is typed or dragged.
    draft: Draft,
    /// What was changed last, by its names in the meshes, and what was
    /// picked of it: it is picked again once the model is drawn anew.
    kept: Option<(Vec<Named>, What)>,
    again: bool,
}

impl Default for Lay {
    fn default() -> Self {
        Self {
            view: View::default(),
            // A press on the model or on the picture picks what is there.
            ways: Ways { picks: true, ..Ways::default() },
            drawn: None,
            read: None,
            part: None,
            material: None,
            sheet: None,
            compares: false,
            line: 0.68,
            line_held: false,
            shows: None,
            picked: None,
            lit: None,
            next: None,
            of: [None; 3],
            marks: [None, None, None],
            near: false,
            wide: None,
            tall: None,
            wrong_only: false,
            all: false,
            to_card: false,
            tag: None,
            off: None,
            why: None,
            waits: None,
            paint: Paint::default(),
            graph: None,
            also: None,
            held: None,
            own: OnceCell::new(),
            press: None,
            drag: None,
            grab: None,
            draft: Draft::default(),
            kept: None,
            again: false,
        }
    }
}

/// The material to show: the one that is kept while the piece has it, else
/// the one with the most to it.
fn settled(kept: Option<u16>, made: &[Made]) -> Option<usize> {
    let kept = kept.and_then(|k| made.iter().position(|m| m.material == k));
    kept.or_else(|| made.iter().position(|m| !m.sheets.is_empty())).or_else(|| (!made.is_empty()).then_some(0))
}

/// Where in `sheets` the one that is used for `name` is, else the first.
fn place_of(sheets: &[Sheet], name: Option<&str>) -> usize {
    sheets.iter().position(|s| Some(s.name.as_str()) == name).unwrap_or(0)
}

/// The one of `sheets` that is used for `name`, else the first.
fn sheet_of<'a>(sheets: &'a [Sheet], name: Option<&str>) -> Option<&'a Sheet> {
    sheets.iter().find(|s| Some(s.name.as_str()) == name).or_else(|| sheets.first())
}

/// What the page calls the picture a material uses for `name`.
fn sheet_word(name: &str) -> &str {
    match name {
        "Base map" => "Colour",
        "Bump map" | "Normal map" => "Bumps",
        "Self-illumination map" => "Glow",
        _ => name.strip_suffix(" map").unwrap_or(name),
    }
}

/// The picture compared with the one of `sheets` at `on`: the next that lies
/// the same way.
fn other(sheets: &[Sheet], on: usize) -> Option<&Sheet> {
    let tile = sheets.get(on)?.tile;
    (1..sheets.len()).map(|by| &sheets[(on + by) % sheets.len()]).find(|s| s.tile.unwrap_or_default() == tile.unwrap_or_default())
}

/// A number with no more behind its point than it needs.
fn number(v: f32) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".to_owned() } else { s.to_owned() }
}

/// How often a picture repeats, in words.
fn repeats(tile: Option<Tile>) -> String {
    let Some(tile) = tile else { return "Its material doesn't say how often it repeats: shown as once".to_owned() };
    let times = |v: f32| if v == 1.0 { "once".to_owned() } else { format!("{} times", number(v)) };
    let [x, y] = tile.times;
    let mut out = if x == y { format!("Goes {} across and down", times(x)) } else { format!("Goes {} across and {} down", times(x), times(y)) };
    if tile.from != [0.0; 2] {
        out += &format!(", moved by {} and {}", number(tile.from[0]), number(tile.from[1]));
    }
    out
}

/// What a press on faces `there`, the ones that lie under the pointer, picks:
/// a face, then with another press its piece, then the next one there.
fn pressed(was: Option<What>, there: &[u32], piece_of: impl Fn(u32) -> Option<u32>) -> Option<What> {
    let first = *there.first()?;
    Some(match was {
        Some(What::Face(n)) if there.contains(&n) => piece_of(n).map_or(What::Face(n), What::Piece),
        Some(What::Piece(p)) => {
            let last = there.iter().rposition(|n| piece_of(*n) == Some(p));
            What::Face(last.map_or(first, |at| there[(at + 1) % there.len()]))
        }
        _ => What::Face(first),
    })
}

/// How many faces lie on one spot that a press can reach.
const DEEP: usize = 64;

impl Lay {
    /// Before anything of a frame draws.
    pub(super) fn begin(&mut self) {
        let next = self.next.take();
        if self.lit != next {
            self.lit = next;
            crate::perf::keep_drawing("a face pointed at");
        }
    }

    /// Its picture is in sight.
    fn live(&self, ui: &Ui) -> bool {
        self.drawn.is_some_and(|at| at + 1 >= ui.frame_count())
    }

    /// How the model is drawn instead, while squares or colours are asked
    /// for, and what tells one from another.
    pub(super) fn shown(&self, cx: &mut Cx<'_, '_>) -> Option<(String, Shown)> {
        if self.ways.look == Look::Own || !self.live(cx.ui) {
            return None;
        }
        self.both(cx).map(|(key, shown)| (format!("{:?}|{key}", self.ways.look), shown))
    }

    /// The same whatever it wears: for the model that is in both.
    pub(super) fn both(&self, cx: &mut Cx<'_, '_>) -> Option<(String, Shown)> {
        let laid = self.shows.as_ref()?.laid.clone();
        let key = format!("{}|{:?}|{:?}", laid.material, laid.size, laid.tile);
        let squares = cx.app.bitmap_preview.checker(laid.size);
        Some((key, Shown { laid, look: self.ways.look, squares }))
    }

    /// The pointer is over `face` of the model.
    pub(super) fn over(&mut self, face: Option<(u32, u16)>) {
        self.next = face.map(|(face, _)| What::Face(face)).or(self.next);
    }

    /// `face` of the model was pressed, whose material comes with it. A
    /// press on nothing lets go.
    pub(super) fn press(&mut self, face: Option<(u32, u16)>, part: Option<&str>) {
        // The click that ends a move picks nothing.
        if self.grabs() {
            return;
        }
        let there: Vec<u32> = face.iter().map(|(face, _)| *face).collect();
        let laid = self.shows.as_ref().map(|s| s.laid.clone());
        self.picked = pressed(self.picked, &there, |n| laid.as_ref()?.piece_of(n));
        if let Some((_, material)) = face {
            self.material = Some(material);
        }
        // The part that was pressed with it does not bring its first one.
        self.part = part.map(str::to_owned);
    }

    /// Finds the faces of all that is lit, when that is not what it was.
    fn refresh(&mut self) {
        let Some(shows) = &self.shows else { return self.let_go() };
        for (n, what) in [(PICKED, self.picked), (LIT, self.lit), (SHARED, self.lit.or(self.picked))] {
            if self.of[n] == what {
                continue;
            }
            self.of[n] = what;
            if n == PICKED {
                // A face is taken hold of with all that hangs together with it.
                let whole = what.map(|w| if let What::Face(_) = w { shows.piece(w).map_or(w, What::Piece) } else { w });
                self.held = whole.and_then(|w| shows.laid.hold(&shows.faces(w)));
                (self.own, self.why, self.grab) = (OnceCell::new(), None, None);
            }
            self.marks[n] = what.map(|w| shows.faces(w)).and_then(|faces| {
                let faces = if n == SHARED { shows.laid.sharing(&faces) } else { faces };
                (!faces.is_empty()).then(|| shows.marked(faces))
            });
        }
    }

    /// Nothing is lit or held until it is found anew.
    fn let_go(&mut self) {
        (self.of, self.marks) = ([None; 3], [None, None, None]);
        (self.held, self.press, self.drag, self.grab) = (None, None, None, None);
    }

    /// A key began something that is still under way.
    pub(super) fn grabs(&self) -> bool {
        self.grab.is_some()
    }

    /// Begins to move, turn or size what is held.
    fn begin_grab(&mut self, cx: &mut Cx<'_, '_>, kind: ModalKind) {
        self.refresh();
        let why = match &self.held {
            _ if self.off.is_some() => self.off.clone(),
            None => Some("Pick a piece first".to_owned()),
            Some(held) if !held.has_room() => Some("It has no place on the picture yet. Lay it flat first".to_owned()),
            Some(held) => {
                (self.press, self.drag, self.grab) = (None, None, Some(Grab::new(kind, held.ends)));
                None
            }
        };
        if let Some(why) = &why {
            cx.app.info(why.clone());
        }
        self.why = why;
    }

    /// The keys of what a key began: whether it is done, and whether it is
    /// taken back.
    fn grab_keys(ui: &Ui, grab: &mut Grab) -> (bool, bool) {
        for (axis, key) in [Key::X, Key::Y].into_iter().enumerate() {
            if ui.is_key_pressed_with_repeat(key, false) {
                grab.keep(axis);
            }
        }
        typed(ui, &mut grab.modal);
        // Another key of the three goes over to that.
        for (key, kind) in GRAB_KEYS {
            if ui.is_key_pressed_with_repeat(key, false) && grab.modal.kind != kind {
                grab.modal.kind = kind;
            }
        }
        let done = [Key::Enter, Key::KeypadEnter].iter().any(|k| ui.is_key_pressed_with_repeat(*k, false));
        let back = ui.is_key_pressed_with_repeat(Key::Escape, false) || ui.is_mouse_clicked(MouseButton::Right);
        (done || ui.is_mouse_released(MouseButton::Left), back)
    }

    /// Who else wears the pictures of the material that shows, once that is
    /// read.
    fn others(&mut self, app: &mut App) -> Option<Result<&Wearers, &str>> {
        let map = app.art_map();
        if self.graph.as_ref().is_none_or(|(of, _)| *of != map) {
            self.also = None;
            self.graph = app.art_users().map(|got| (map, got));
        }
        let graph = match &self.graph.as_ref()?.1 {
            Ok(graph) => graph,
            Err(why) => return Some(Err(why.as_str())),
        };
        let read = self.read.as_ref()?;
        let made = read.made.iter().find(|m| Some(m.material) == self.material)?;
        let key = (read.piece.mode, made.material, read.tags);
        if self.also.as_ref().is_none_or(|(of, _)| *of != key) {
            let read = app.disc().read(("worn by others", u64::from(made.material)), || Ok(app.also_worn(graph, key.0, made)));
            self.also = Some((key, read.ok()?));
        }
        self.also.as_ref().map(|(_, also)| Ok(also))
    }

    /// What the line at the foot of the window says.
    pub(super) fn hint(&self) -> String {
        if self.grabs() {
            return GRABS.to_owned();
        }
        self.why.as_ref().or(self.off.as_ref()).map_or_else(|| HINT.to_owned(), |why| format!("{why}."))
    }

    /// Does `op` to what is picked, or says why not.
    fn change(&mut self, cx: &mut Cx<'_, '_>, op: WrapOp) {
        self.refresh();
        let (Some(tag), Some(shows)) = (self.tag, &self.shows) else { return };
        let laid = shows.laid.clone();
        let picked = self.marks[PICKED].as_ref().map(|m| m.faces.clone());
        let whole = self.held.as_ref().map(|h| h.parts.iter().flat_map(|p| p.faces.iter().copied()).collect());
        // Some of a piece can be laid out again without the rest of it.
        let faces: Vec<u32> = if op == WrapOp::Flat { picked } else { whole }.unwrap_or_default();
        self.does(cx.app, tag, laid, op, faces);
    }

    fn does(&mut self, app: &mut App, tag: TagId, laid: Arc<Laid>, op: WrapOp, faces: Vec<u32>) {
        self.waits = None;
        let done = match self.off.clone() {
            Some(off) => Err(off),
            None => app.wrap_edit(tag, &laid, &faces, op, self.paint),
        };
        match done {
            Err(why) if is_reading(&why) => {
                crate::perf::keep_drawing("faces moved");
                self.waits = Some((laid, op, faces));
            }
            Ok(Done { names, said }) => {
                self.why = None;
                if !said.is_empty() {
                    app.info(said.join(". "));
                }
                self.kept = self.picked.filter(|_| !names.is_empty()).map(|what| (names, what));
            }
            Err(why) => {
                app.info(why.clone());
                self.why = Some(why);
            }
        }
    }

    /// Picks what was changed last again: its faces have other numbers in
    /// the model as it is drawn now.
    fn pick_again(&mut self, cx: &mut Cx<'_, '_>, tag: TagId) {
        let Some((names, was)) = self.kept.take() else { return };
        let Some(shows) = &self.shows else { return };
        let Some(first) = cx.app.wrap_drawn(tag, &names).into_iter().find(|n| shows.laid.has(*n)) else { return };
        let Some(piece) = shows.laid.piece_of(first) else { return };
        let now = match was {
            What::Wrong(_) if !shows.faces(was).is_empty() => was,
            What::Place(_) => What::Place(piece),
            _ => What::Piece(piece),
        };
        (self.picked, self.kept) = (Some(now), Some((names, now)));
    }

    /// What is lit on the model.
    pub(super) fn on_model(&mut self, over: &Over, on: &Skinned, camera: &Camera, aspect: f32) {
        self.refresh();
        for (n, mark) in self.marks.iter_mut().enumerate() {
            let Some(mark) = mark else { continue };
            let rim = mark.rim.get_or_insert_with(|| on.rim(&mark.faces));
            over.wash(&on.front(&mark.faces, camera, aspect), [theme::faded(t::MESH_FACE, 0.5), t::MESH_FACE, t::MESH_UNDER][n]);
            let lines = on.seen(rim, camera, aspect);
            match n {
                SHARED => over.dashed(&lines, t::MARK),
                PICKED => over.lines(&lines, t::MARK, true),
                _ => over.lines(&lines, t::KEYFRAME, true),
            }
        }
    }

    /// What to look at from near, once that was asked for.
    pub(super) fn looks_at(&mut self, on: &Skinned) -> Option<([f32; 3], [f32; 3])> {
        if !std::mem::take(&mut self.near) {
            return None;
        }
        self.refresh();
        self.marks[PICKED].as_ref().and_then(|m| on.bounds(&m.faces))
    }

    /// What is picked, and what is said of it beside its name.
    pub(super) fn named(&self) -> Option<(String, String)> {
        let shows = self.shows.as_ref()?;
        let what = self.picked?;
        let faces = |n: usize| if n == 1 { "1 face".to_owned() } else { format!("{} faces", thousands(n)) };
        if let What::Wrong(wrong) = what {
            return Some((side::name_of(wrong).to_owned(), faces(shows.faces(what).len())));
        }
        let Some((n, row)) = shows.piece(what).and_then(|p| shows.survey().row(p)) else {
            return Some(("A face".to_owned(), "of another material".to_owned()));
        };
        let name = format!("Piece {}", n + 1);
        Some(match what {
            What::Face(_) => (name, format!("a face of its {}", thousands(row.faces))),
            What::Place(_) => (name, format!("and all that wear its place, {}", faces(shows.faces(what).len()))),
            _ => (name, faces(row.faces)),
        })
    }

    /// How often a mark on what is picked shows, when who else wears its
    /// place is to be said, and whether that is once.
    pub(super) fn also(&self) -> Option<(String, bool)> {
        let shows = self.shows.as_ref()?;
        let (_, row) = shows.survey().row(shows.piece(self.picked?)?)?;
        Some(match (row.there, row.round) {
            (0 | 1, 0 | 1) => ("Worn once, so a mark here shows once".to_owned(), true),
            (0 | 1, n) => (format!("Goes round {n} times, so a mark here shows {n} times"), false),
            (2, _) => ("One more piece wears the same place".to_owned(), false),
            (n, _) => (format!("{} more pieces wear the same place", n - 1), false),
        })
    }

    /// How much of the material is picked, for the status bar.
    pub(super) fn cell(&self) -> Option<String> {
        let shows = self.shows.as_ref()?;
        let all = thousands(shows.laid.faces());
        Some(match self.marks[PICKED].as_ref().filter(|_| self.picked.is_some()) {
            Some(m) => format!("{} of {all} faces", thousands(m.faces.len())),
            None => format!("{all} faces in {}", crate::app::frame::plural(shows.laid.pieces(), "piece", "pieces")),
        })
    }

    /// Reads what is shown of `piece`: its materials, and the picture of the
    /// one that is picked.
    fn follow(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &Desk, piece: &Arc<Piece>) {
        self.drawn = Some(cx.ui.frame_count());
        let tags = cx.app.shown_tags().rev();
        if self.read.as_ref().is_none_or(|r| r.tags != tags || !Arc::ptr_eq(&r.piece, piece)) {
            // Its triangles are numbered anew.
            if self.read.as_ref().is_none_or(|r| !Arc::ptr_eq(&r.piece, piece)) {
                (self.picked, self.lit, self.next) = (None, None, None);
                self.again = self.kept.is_some();
            }
            self.shows = None;
            let app = &*cx.app;
            // It waits for the disc, and is no error of its own.
            let made = app.disc().read(("materials worn", u64::from(piece.mode.0)), || Ok(app.model_materials(piece)));
            self.read = made.ok().map(|made| Read { piece: piece.clone(), tags, made });
        }
        if self.part != desk.part {
            let mut waits = false;
            let version = desk.part.as_ref().and_then(|p| piece.picked.iter().find(|(region, _)| region == p)).map(|(_, v)| v.clone());
            if let (Some(part), Some(version)) = (&desk.part, version) {
                let first = cx.app.model_part_shaders(f.tag, part, &version).first().map(|(m, _)| *m as u16);
                if first.is_some() {
                    self.material = first;
                }
                // In the browser the part's bytes may be on their way.
                waits = first.is_none() && cfg!(not(feature = "native"));
            }
            if !waits {
                self.part.clone_from(&desk.part);
            }
        }
        (self.tag, self.off) = (Some(f.tag), cx.app.wrap_off(f.tag));
        let Some(read) = &self.read else { return };
        let Some(made) = settled(self.material, &read.made).map(|n| &read.made[n]) else {
            self.shows = None;
            return;
        };
        self.material = Some(made.material);
        let on = place_of(&made.sheets, self.sheet.as_deref());
        let sheet = made.sheets.get(on);
        let under = other(&made.sheets, on).filter(|_| self.compares);
        let tile = sheet.and_then(|s| s.tile).unwrap_or_default();
        let was = self.shows.take();
        let same = |s: &Shows| (s.tile, s.material) == (tile, made.material);
        let (old, flat, below) = match was {
            Some(s) if same(&s) => {
                let Shows { flat, under, .. } = s;
                (Some((s.laid, s.survey, s.cards)), Some(flat), under)
            }
            _ => (None, None, None),
        };
        let flat = flat.filter(|f| f.is(cx.app, sheet)).unwrap_or_else(|| Flat::read(cx.app, sheet));
        let below = under.map(|s| {
            let held = below.filter(|(name, f)| *name == s.name && f.is(cx.app, Some(s)));
            held.unwrap_or_else(|| (s.name.clone(), Flat::read(cx.app, Some(s))))
        });
        // Another picture of the same size lies the same way.
        let old = old.filter(|(laid, ..)| laid.size == flat.size());
        if let Some((laid, survey, cards)) = old {
            self.shows = Some(Shows { material: made.material, tile, flat, under: below, laid, survey, cards });
        } else {
            let laid = Arc::new(Laid::new(piece, made.material, tile, flat.size()));
            // The pieces are numbered anew, the faces are not.
            self.picked = self.picked.filter(|w| matches!(w, What::Face(n) if laid.has(*n)));
            (self.lit, self.next) = (None, None);
            self.shows = Some(Shows { material: made.material, tile, flat, under: below, laid, survey: OnceCell::new(), cards: OnceCell::new() });
            self.let_go();
        }
        let on = self.shows.as_ref().map(|s| s.laid.clone());
        if let (Some((laid, op, faces)), Some(on)) = (self.waits.take(), on)
            && Arc::ptr_eq(&laid, &on)
        {
            self.does(cx.app, f.tag, laid, op, faces);
        }
        if std::mem::take(&mut self.again) {
            self.pick_again(cx, f.tag);
        } else if self.kept.as_ref().is_some_and(|(_, what)| self.picked != Some(*what)) {
            self.kept = None;
        }
    }

    /// The Shape bench's own pane is in sight, on `material`: the model
    /// shows how that one's picture lies.
    pub(super) fn beside(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &Desk, piece: Option<Arc<Piece>>, material: Option<u16>) {
        let (Some(piece), Some(material)) = (piece, material) else { return };
        if self.ways.look == Look::Own {
            return;
        }
        self.part.clone_from(&desk.part);
        self.material = Some(material);
        self.follow(cx, f, desk, &piece);
    }

    /// The picture that is flat, for what is cut out of it too.
    fn texture(&mut self, cx: &mut Cx<'_, '_>) -> Option<TextureId> {
        let bright = cx.app.model_view.wearing.bright;
        let solid = self.shows.as_mut()?.flat.solid(bright)?;
        cx.studio.map_list.picture(cx.gpu, "model-lay", &solid)
    }

    /// The one compared with it.
    fn texture_under(&mut self, cx: &mut Cx<'_, '_>) -> Option<TextureId> {
        let bright = cx.app.model_view.wearing.bright;
        let solid = self.shows.as_mut()?.under.as_mut()?.1.solid(bright)?;
        cx.studio.map_list.picture(cx.gpu, "model-under", &solid)
    }

    /// The bar's own: which picture, and what the model wears.
    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(read) = self.read.as_ref().filter(|_| self.live(ui)) else { return };
        let made = &read.made;
        let Some(now) = settled(self.material, made) else { return bar::word(ui, "Nothing it shows has a material") };
        let sheets = &made[now].sheets;
        if made.len() > 1 {
            let names: Vec<&str> = made.iter().map(|m| if m.shader.is_empty() { "No material" } else { short(&m.shader) }).collect();
            let tip = Tip::new("Material", "Which of its materials this is about. Picking a part or a face brings its own");
            if let Some(n) = Combo::new("model-lay-material", tip, names[now], MATERIAL_W).bar().icon(Icon::Material).choose(ui, &names, now) {
                (self.material, self.picked) = (Some(made[n].material), None);
            }
            bar::gap(ui);
        }
        let mut sheet = None;
        let mut wears = None;
        bar::word(ui, "Wearing");
        let on = WEARING.iter().position(|w| w.2 == self.ways.look).unwrap_or(0);
        if let Some(n) = tabs::switch(ui, "model-lay-wearing", &WEARING.map(|(word, does, _)| (word, does)), on) {
            wears = Some(WEARING[n].2);
        }
        if sheets.len() > 1 {
            bar::gap(ui);
            bar::word(ui, "Sheet");
            let on = place_of(sheets, self.sheet.as_deref());
            let does = "Which of the material's pictures is flat at the right. One wrap serves all of them. V goes to the next";
            let words: Vec<(&str, &str)> = sheets.iter().map(|s| (sheet_word(&s.name), does)).collect();
            let to = if words.len() <= SWITCHED {
                tabs::switch(ui, "model-lay-sheet", &words, on)
            } else {
                let names: Vec<&str> = words.iter().map(|w| w.0).collect();
                Combo::new("model-lay-picture", Tip::new("Sheet", does), names[on], PICTURE_W).bar().choose(ui, &names, on)
            };
            sheet = to.map(|n| sheets[n].name.clone());
            ui.same_line_with_spacing(0.0, space::WORD);
            let none = other(sheets, on).is_none().then_some("No other of its pictures lies the same way");
            let tip = Tip::new("Compare", "Two of them at once, with a line to drag between").key(Bound::Own("Shift+V"));
            let mut both = self.compares && none.is_none();
            if bar::centred(ui, size::CHECK, || check(ui, "model-lay-compare", &tip, &mut both, false, none)) {
                self.compares = both;
            }
        }
        self.sheet = sheet.or(self.sheet.take());
        if let Some(look) = wears {
            self.wear(cx, look);
        }
    }

    fn wear(&mut self, cx: &mut Cx<'_, '_>, look: Look) {
        self.ways.look = look;
        cx.app.model_view.wearing.look = look;
    }

    /// How wide [`Lay::ends`] is.
    pub(super) const ENDS_W: f32 = 3.0 * size::TOOL + 2.0 * bar::NEXT + bar::GAP;

    /// The bar's own at its right: the lines, and the picture itself.
    pub(super) fn ends(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if Tool::new("model-lay-lines", Icon::Mesh, "Outline", "The lines of its faces, over the picture").key(Bound::None).switch(self.ways.lines).show(ui) {
            self.ways.lines ^= true;
        }
        bar::next(ui);
        let does = "A line round every face. Off, round each piece that hangs together";
        if Tool::new("model-lay-every", Icon::Face, "Every face", does).key(Bound::None).switch(self.ways.every).show(ui) {
            self.ways.every ^= true;
            self.ways.lines |= self.ways.every;
        }
        bar::next(ui);
        let none = self.shows.as_ref().is_none_or(|s| s.flat.bitmap.is_none()).then_some("The material has no picture");
        if Tool::new("model-lay-open", Icon::Open, "Open the picture", "Opens it in a tab, to paint on or to change").key(Bound::Own("Cmd+Down")).off(none).show(ui) {
            self.open(cx);
        }
        bar::gap(ui);
    }

    fn open(&self, cx: &mut Cx<'_, '_>) {
        if let Some((bitmap, _)) = self.shows.as_ref().and_then(|s| s.flat.bitmap) {
            cx.actions.push(Action::OpenDoc(Doc::Tag(bitmap)));
        }
    }

    /// What is picked comes to the middle of the picture, where that is not
    /// all in sight.
    fn go(&mut self) {
        self.refresh();
        let Some(mark) = &self.marks[PICKED] else { return };
        let ends: Vec<[f32; 2]> = mark.lies.iter().flatten().copied().collect();
        if !ends.is_empty() {
            self.view.reach([0, 1].map(|i| {
                let (lo, hi) = ends.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[i]), hi.max(p[i])));
                (lo + hi) * 0.5
            }));
        }
    }

    /// Draws the picture flat over `room`, from the cursor on.
    fn flat(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        let ui = cx.ui;
        let corner = ui.cursor_screen_pos();
        self.refresh();
        let picture = self.texture(cx);
        let under = self.texture_under(cx);
        let Some(shows) = &self.shows else { return end_at(ui, [corner[0], corner[1] + room[1]]) };
        let laid = &shows.laid;
        let checker = (self.ways.look == Look::Checker).then(|| cx.app.bitmap_preview.checker(laid.size));
        let checker = checker.and_then(|p| cx.studio.map_list.picture(cx.gpu, "model-lay-squares", &p));
        let of = |n: usize| self.marks[n].as_ref().map_or((&[][..], &[][..]), |m| (&m.round[..], &m.lies[..]));
        let ((picked, picked_faces), (lit, lit_faces), (shares_round, shares)) = (of(PICKED), of(LIT), of(SHARED));
        let lies = Unwrapped {
            size: laid.size,
            faces: &laid.faces_round,
            pieces: &laid.pieces_round,
            stretched: &laid.stretched,
            checker,
            picked,
            lit,
            picked_faces,
            lit_faces,
            shares,
            shares_round,
        };
        let tip = Tip::new("The picture", "Its faces lie on it. Press one to pick it, again for its whole piece, and again for the next one there");
        let easel = Easel { id: "model-lay-easel", tip, picture, size: laid.size, around: false, grid: None };
        let below = under.filter(|_| self.ways.look != Look::Checker).map(|picture| Mark::Under { picture, size: laid.size.map(|v| v as f32), from: self.line });
        // What is held goes with the pointer, and is moved when it is let go.
        let held = self.held.as_ref().filter(|h| self.off.is_none() && h.has_room());
        let keys = hand::Held { shift: ui.io().key_shift(), alt: ui.io().key_alt() };
        let (ways, drag) = (self.ways, self.drag);
        let mut grab = self.grab.take().filter(|_| held.is_some());
        let (done, back) = grab.as_mut().map_or((false, false), |g| Self::grab_keys(ui, g));
        let grabbed = grab.is_some();
        let moved = OnceCell::new();
        let hit = easel.show(ui, room, &mut self.view, |hit| {
            let Some(held) = held else { return below.into_iter().chain(lies.marks(&ways)).collect() };
            let map = match &mut grab {
                Some(g) => {
                    g.follow(hit.at, keys.shift);
                    g.map(held.ends)
                }
                None => drag.map_or(Map::NONE, |d| d.map(held.ends, hit.at, keys)),
            };
            let moved: &Moved = moved.get_or_init(|| Moved::new(&held.corners, picked, held.ends, &map));
            let lies = if grabbed || drag.is_some() { Unwrapped { picked: &moved.round, picked_faces: &moved.faces, shares: &[], shares_round: &[], ..lies } } else { lies };
            let mut marks: Vec<Mark<'_>> = below.into_iter().chain(lies.marks(&ways)).collect();
            marks.push(Mark::Wires { lines: &moved.sides, ink: t::MARK });
            marks.extend(moved.handles.iter().map(|at| Mark::Corner { at: *at, held: false }));
            marks
        });
        let over = Over::new(corner, room);
        let mouse = ui.io().mouse_pos();
        let on_line = below.is_some() && hit.touch.hovered && over.on_level(self.line, mouse);
        let was_held = self.line_held;
        self.line_held = below.is_some() && hit.touch.held && !hit.moving && (was_held || hit.touch.pressed && on_line);
        if self.line_held {
            self.line = over.down(mouse).clamp(LINE_ENDS[0], LINE_ENDS[1]);
        }
        let there = if hit.touch.hovered { laid.all_at([0, 1].map(|i| hit.at[i] / laid.size[i].max(1) as f32), DEEP) } else { Vec::new() };
        let on = held.is_some_and(|h| there.iter().any(|n| h.parts.iter().any(|p| p.faces.contains(n))));
        let grip = held.and_then(|h| hand::grip(h.ends, &hit.lies, hit.at, on));
        let free = !hit.moving && !on_line && !self.line_held && !was_held && !grabbed;
        if hit.touch.pressed && free && self.off.is_none() {
            let lifts = there.first().filter(|_| grip.is_none()).and_then(|n| laid.piece_of(*n));
            let takes = grip.or(lifts.map(|_| Grip::Move));
            self.press = takes.map(|grip| Press { drag: Drag { grip, from: hit.at }, lifts });
        }
        if hit.touch.held && ui.is_mouse_dragging(MouseButton::Left)
            && let Some(press) = self.press.take()
        {
            self.picked = press.lifts.map(What::Piece).or(self.picked);
            self.drag = Some(press.drag);
        }
        let mut asked = None;
        let said = grab.as_ref().zip(held).map(|(g, h)| g.words(h.ends));
        if let (Some(g), Some(held)) = (grab, held) {
            let map = g.map(held.ends);
            if done && !back {
                asked = (map != Map::NONE).then_some(WrapOp::By(map));
            } else if !back {
                self.grab = Some(g);
            }
        }
        let dragged = self.drag.is_some();
        if !hit.touch.held {
            self.press = None;
            if let (Some(drag), Some(held)) = (self.drag.take(), held) {
                let map = drag.map(held.ends, hit.at, keys);
                asked = (map != Map::NONE).then_some(WrapOp::By(map)).or(asked);
            }
        }
        if hit.touch.hovered && free && !dragged && !matches!(grip, Some(Grip::Size(_) | Grip::Turn)) {
            // The one that is picked stays the one that is lit there.
            let now = match self.picked {
                Some(What::Face(n)) if there.contains(&n) => Some(n),
                _ => there.first().copied(),
            };
            self.next = now.map(What::Face).or(self.next);
            if hit.touch.clicked {
                self.picked = pressed(self.picked, &there, |n| laid.piece_of(n));
            }
        }
        if let Some((name, _)) = shows.under.as_ref().filter(|_| below.is_some()) {
            over.level(ui, self.line, sheet_word(name), on_line || self.line_held);
        }
        self.chips(cx, corner, room, said);
        if let Some(op) = asked {
            self.change(cx, op);
        }
        end_at(ui, [corner[0], corner[1] + room[1]]);
    }

    /// What the picture is, or what is `said` of a move under way, and how
    /// bright it is shown.
    fn chips(&self, cx: &mut Cx<'_, '_>, corner: [f32; 2], room: [f32; 2], said: Option<(String, String)>) {
        let ui = cx.ui;
        let Some(shows) = &self.shows else { return };
        let over = Over::new(corner, room);
        let [w, h] = shows.laid.size;
        let name = shows.flat.bitmap.and_then(|(id, _)| Some(short(&cx.app.shown_tags().tag(id)?.name).to_owned())).unwrap_or_else(|| "No picture".to_owned());
        let times = if shows.tile == Tile::default() { String::new() } else { format!(". {}", repeats(Some(shows.tile))) };
        match &shows.flat.picture {
            _ if said.is_some() => {
                let (what, by) = said.unwrap_or_default();
                over.title(ui, &what, &by);
            }
            Ok(_) => over.title(ui, &name, &format!("{w} by {h}{times}")),
            Err(why) => over.title(ui, &name, why),
        }
        if shows.flat.picture.is_err() {
            return;
        }
        let words = ["Brighter", "on screen only"];
        let [name_w, note_w] = words.map(|s| ui.calc_text_size(s)[0].ceil());
        let parts = [size::ICON, name_w, BRIGHTER_W, note_w];
        let wide = parts.iter().sum::<f32>() + 5.0 * space::WORD;
        ui.set_cursor_screen_pos([corner[0] + space::WORD, corner[1] + room[1] - size::TOOL - space::WORD]);
        still(ui, "##model-lay-brighter", [wide.min(room[0] - 2.0 * space::WORD), size::TOOL], || {
            let [x, y] = ui.cursor_screen_pos();
            bar::glass(ui, [wide, size::TOOL]);
            let mut at = x + space::WORD;
            icon::draw(ui, Icon::Light, [at, mid(y, size::TOOL, size::ICON)]);
            at += parts[0] + space::WORD;
            text(ui, &theme::paint(), at, y, size::TOOL, name_w + 1.0, t::TEXT, words[0]);
            at += parts[1] + space::WORD;
            ui.set_cursor_screen_pos([at, mid(y, size::TOOL, size::FIELD)]);
            let wearing = &mut cx.app.model_view.wearing.bright;
            let mut by = wearing.unwrap_or(shows.flat.usual);
            let tip = Tip::new("Brighter", "Lifts a dark picture on screen. It is never saved. Twice gives what it starts with");
            let slider = Slider { id: "model-lay-bright", tip, width: BRIGHTER_W, ends: [1.0, bright::MOST], decimals: 1, unit: "\u{d7}", usual: shows.flat.usual, off: None };
            if slider.show(ui, &mut by) {
                let by = (by * 10.0).round() / 10.0;
                *wearing = (by != shows.flat.usual).then_some(by);
            }
            at += parts[2] + space::WORD;
            text(ui, &theme::paint(), at, y, size::TOOL, note_w + 1.0, t::DIM, words[1]);
        });
    }

    /// The bench's own keys: the next look, piece and thing that is wrong.
    pub(super) fn keys(&mut self, cx: &mut Cx<'_, '_>, command: bool) {
        let ui = cx.ui;
        let back = ui.io().key_shift();
        if command {
            if ui.is_key_pressed(Key::DownArrow) {
                self.open(cx);
            }
            return;
        }
        if ui.is_key_pressed(Key::Q) {
            let on = WEARING.iter().position(|w| w.2 == self.ways.look).unwrap_or(0);
            self.wear(cx, WEARING[(on + 1) % WEARING.len()].2);
        }
        if ui.is_key_pressed(Key::V) {
            self.turn_over(back);
        }
        if ui.is_key_pressed(Key::Escape) {
            self.press = None;
            if self.drag.take().is_none() {
                self.picked = None;
            }
        }
        for (key, op) in [(Key::U, WrapOp::Flat), (Key::P, WrapOp::Pack)] {
            if ui.is_key_pressed(key) && !back {
                self.change(cx, op);
            }
        }
        for (key, kind) in GRAB_KEYS {
            if ui.is_key_pressed_with_repeat(key, false) && !back {
                self.begin_grab(cx, kind);
            }
        }
        if ui.is_key_pressed(Key::N) {
            self.step(back, true);
        }
    }

    /// Tab, while the document has the keyboard: the next piece, and not the
    /// next part of the window.
    pub(super) fn tab(&mut self, ui: &Ui) {
        if self.shows.is_some() {
            keys::hold_tab();
            if ui.is_key_pressed(Key::Tab) {
                self.step(ui.io().key_shift(), false);
            }
        }
    }

    /// The next of the material's pictures, or two of them at once.
    fn turn_over(&mut self, both: bool) {
        let made = self.read.as_ref().and_then(|r| r.made.iter().find(|m| Some(m.material) == self.material));
        let Some(sheets) = made.map(|m| &m.sheets).filter(|s| !s.is_empty()) else { return };
        let on = place_of(sheets, self.sheet.as_deref());
        if both {
            self.compares = !self.compares && other(sheets, on).is_some();
        } else {
            self.sheet = Some(sheets[(on + 1) % sheets.len()].name.clone());
        }
    }

    /// Picks the next piece, or the next one something is `wrong` with, in
    /// the order of their cards.
    fn step(&mut self, back: bool, wrong: bool) {
        let Some(shows) = &self.shows else { return };
        let survey = shows.survey();
        let now = self.picked.and_then(|w| shows.piece(w)).and_then(|p| survey.row(p)).map(|(n, _)| n);
        let of: Vec<bool> = shows.cards().iter().map(|c| !wrong || c.wrong).collect();
        if let Some(n) = next_of(now, &of, back) {
            (self.picked, self.to_card) = (Some(What::Piece(survey.rows[n].piece)), true);
            self.go();
        }
    }
}

/// The next place after `now` that is one `of` those looked for, round the
/// end.
fn next_of(now: Option<usize>, of: &[bool], back: bool) -> Option<usize> {
    let n = of.len();
    let from = now.unwrap_or(if back { n } else { n.saturating_sub(1) });
    (1..=n).map(|by| if back { (from + n - by) % n } else { (from + by) % n }).find(|at| of[*at])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(name: &str) -> Sheet {
        Sheet { name: name.into(), bitmap: TagId(1), image: 0, tile: None }
    }

    #[test]
    fn a_kept_material_stays_while_the_model_has_it() {
        let made = |material, sheets: &[&str]| Made { material, shader: String::new(), sheets: sheets.iter().map(|n| sheet(n)).collect() };
        let all = [made(0, &[]), made(3, &["Base map"]), made(5, &["Base map"])];
        assert_eq!(settled(Some(5), &all), Some(2));
        assert_eq!(settled(Some(4), &all), Some(1), "one with a picture comes before one with none");
        assert_eq!(settled(None, &all[..1]), Some(0));
        assert_eq!(settled(Some(1), &[]), None);
    }

    #[test]
    fn a_picture_is_kept_by_what_it_is_for() {
        let sheets = [sheet("Base map"), sheet("Detail map")];
        let name = |s: Option<&Sheet>| s.map(|s| s.name.clone());
        assert_eq!(name(sheet_of(&sheets, Some("Detail map"))).as_deref(), Some("Detail map"));
        assert_eq!(name(sheet_of(&sheets, Some("Bump map"))).as_deref(), Some("Base map"));
        assert_eq!(sheet_of(&[], None), None);
    }

    #[test]
    fn two_pictures_are_compared_that_lie_the_same_way() {
        let detail = Sheet { tile: Some(Tile { times: [4.0; 2], from: [0.0; 2] }), ..sheet("Detail map") };
        let sheets = [sheet("Base map"), detail, sheet("Bump map")];
        assert_eq!(other(&sheets, 0).map(|s| s.name.as_str()), Some("Bump map"));
        assert_eq!(other(&sheets, 2).map(|s| s.name.as_str()), Some("Base map"));
        assert!(other(&sheets, 1).is_none(), "nothing else lies as the detail does");
        assert!(other(&sheets[..1], 0).is_none() && other(&[], 0).is_none());
        assert_eq!(["Base map", "Bump map", "Self-illumination map", "Detail map", "Picture"].map(sheet_word), ["Colour", "Bumps", "Glow", "Detail", "Picture"]);
    }

    #[test]
    fn a_press_goes_from_a_face_to_its_piece_and_to_the_next_there() {
        // Faces 1 and 2 are of piece 7, and 5 of piece 8, all on one spot.
        let of = |n: u32| Some(if n < 5 { 7 } else { 8 });
        let there = [1, 2, 5];
        let mut now = None;
        let mut seen = Vec::new();
        for _ in 0..5 {
            now = pressed(now, &there, of);
            seen.push(now.unwrap());
        }
        assert_eq!(seen, [What::Face(1), What::Piece(7), What::Face(5), What::Piece(8), What::Face(1)]);
        assert_eq!(pressed(now, &[], of), None, "beside it lets go");
        assert_eq!(pressed(Some(What::Piece(7)), &[1], of), Some(What::Face(1)), "alone there, back to the face");
    }

    #[test]
    fn the_next_piece_goes_round_and_only_to_those_looked_for() {
        let of = [true, false, true];
        assert_eq!([next_of(None, &of, false), next_of(Some(0), &of, false), next_of(Some(2), &of, false)], [Some(0), Some(2), Some(0)]);
        assert_eq!([next_of(None, &of, true), next_of(Some(0), &of, true)], [Some(2), Some(2)]);
        assert_eq!(next_of(None, &[], false), None);
        assert_eq!(next_of(Some(1), &[false; 3], false), None);
    }

    #[test]
    fn how_often_it_repeats_is_said_in_words() {
        let tile = |x, y, from| Some(Tile { times: [x, y], from });
        assert_eq!(repeats(tile(1.0, 1.0, [0.0; 2])), "Goes once across and down");
        assert_eq!(repeats(tile(4.0, 2.5, [0.0; 2])), "Goes 4 times across and 2.5 times down");
        assert_eq!(repeats(tile(1.0, 3.0, [0.25, 0.0])), "Goes once across and 3 times down, moved by 0.25 and 0");
        assert!(repeats(None).contains("doesn't say"));
        assert_eq!((number(-0.0001), number(10.0)), ("0".to_owned(), "10".to_owned()));
    }
}
