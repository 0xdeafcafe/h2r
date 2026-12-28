//! The Wrap bench: one of the model's materials' pictures flat, over the
//! whole height, with the faces that show it laid over it. What is picked or
//! under the pointer there, on the model or on the model in squares and
//! colours is lit in all three
//! (docs/apps/studio/design/model.md, "Wrap"). [`page`] is where they stand,
//! [`side`] what is said of what is picked, [`pick`] what a press picks and
//! [`hand`] what a drag of it does.

mod hand;
mod page;
mod pick;
mod side;

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use bitmap_edit::density;
use bitmap_edit::unwrap::{Line, Look};
use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};
use geometry_edit::mesh_edit::ModalKind;
use map::TagId;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::Piece;

use self::hand::{Boxed, Drag, Grab, Grip, Hold, Moved};
use self::pick::{MODES, Several, Under};
use super::parts::{Draft, short, thousands};

use super::{Desk, Facts};
use crate::app::map_pack::Picture;
use crate::app::model_view::bright;
use crate::app::model_view::laid::held::{Held, Map};
use crate::app::model_view::laid::points::{Loose, Mode, Spot};
use crate::app::model_view::laid::points::project::Seen;
use crate::app::model_view::laid::{Laid, Made, Met, Sheet, Shown, Skinned, Survey, Tile, faces_of, most_worn, others};
use crate::app::model_view::wearers::Wearers;
use crate::app::model_view::wrap_edit::{Done, Fits, Named, PINNED, WrapOp};
use crate::app::model_view::wrap_paint::Paint;
use crate::app::model_view::bench::Wearing;
use crate::app::art_reads::{Got, MapKey, is_reading};
use crate::app::frame::plural;
use crate::app::shader_users::Graph;
use crate::app::{Action, App};
use crate::app::shell::Dest;
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Tool};
use crate::ui::kit::drag::{self, Cargo};
use crate::ui::kit::easel::{Corners, Easel, Mark, View};
use crate::ui::kit::field::{Combo, Slider};
use crate::ui::kit::form::Settings;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::marks::Over;
use crate::ui::kit::{keys, run, tabs, tips, words};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::disabled;
use crate::ui::kit::unwrap::{Unwrapped, Ways};
use crate::ui::shell::Cx;

const HINT: &str = "Pick a face on either side and it lights on the other. Drag a piece to move it on the picture.";
const HINT_EDGE: &str = "Drag an edge on the picture, or press G, R or S. C cuts the piece along what is picked, Shift and C joins it to what is beside it on the model. Shift and a press adds.";
const HINT_LOOSE: &str = "Drag what is picked on the picture, or press G, R or S. Shift and a press adds, a drag beside it all goes round some. F frames the selection.";
const PLANNED: &str = "The outlines are where the pieces would go. Return keeps them, Escape leaves it all as it is.";
const OFFERED: &str = "The pieces don't fit at their size. Return gives them a picture of their own and packs them there, Escape leaves it all as it is.";
const OFFERED_SMALL: &str = "The pieces don't fit at their size. The pane has what can be done, Escape leaves it all as it is.";
const GRABS: &str = "X or Y keeps it to a line. Type a number, then click or Return. Escape takes it back.";
/// Why one point is not turned.
const ONE_POINT: &str = "One point has no size. Pick two or more to turn or size them";
/// How far from the ends of the room the line between two pictures stays.
const LINE_ENDS: [f32; 2] = [0.04, 0.9];
/// A picture that can't be read is a square of this many pixels.
const BLANK: [u32; 2] = [256; 2];
/// What the model wears, by the names on the switch.
const WEARING: [(&str, &str, Look); 3] = [
    ("Its pictures", "The pictures as they are. Q goes to the next", Look::Own),
    ("Squares", "Squares in the picture's place. Where they are not square it is pulled out of shape. Q", Look::Checker),
    ("Stretch", "Each face in a colour: red has wider pixels than usual here, blue has narrower ones. Q", Look::Stretch),
];

fn wearing_words(sheets: usize) -> [(&'static str, &'static str); 3] {
    let mut words = WEARING.map(|(name, tip, _)| (name, tip));
    if sheets == 1 {
        words[0].0 = "Its picture";
    }
    words
}

/// What a row of Check is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wrong {
    Far,
    Nowhere,
    Over,
    Shared,
    Outside,
}

const NO_MATERIAL: &str = "Nothing it shows has a material";

/// What of the wrap is picked, or under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    /// By its place in the points of what is laid out.
    Point(u32),
    Edge([u32; 2]),
    Face(u32),
    Piece(u32),
    /// What [`Shows::several`] has, by how often that was picked anew.
    Several(u32),
    /// Every piece that wears the place of this one.
    Place(u32),
    Wrong(Wrong),
}

/// Something lit: its faces, where they lie and the lines round them there,
/// with the edges and the points that are lit by themselves.
#[derive(Default)]
struct Marked {
    faces: Vec<u32>,
    lies: Vec<Corners>,
    round: Vec<Line>,
    dots: Vec<[f32; 2]>,
    /// The edges and the points by a face they are of.
    sides: Vec<(u32, [u8; 2])>,
    points: Vec<(u32, [u8; 2])>,
    /// The sides round it on the model and its points there, once that was
    /// asked for.
    rim: Option<[Vec<[u32; 2]>; 2]>,
}

impl Marked {
    /// Its faces, or those its edges and points are of.
    fn near(&self) -> Vec<u32> {
        self.faces.iter().copied().chain(self.sides.iter().chain(&self.points).map(|(n, _)| *n)).collect()
    }
}

/// A press on the picture that may become a drag.
#[derive(Clone, Copy)]
struct Press {
    drag: Drag,
    /// What it takes up then, when that is not what is held.
    lifts: Option<What>,
}

/// What was changed last, by its names in the meshes, and what was picked of
/// it: it is picked again once the model is drawn anew.
struct Kept {
    names: Vec<Named>,
    was: What,
    /// Where that lies, when it was moved by itself.
    spots: Option<(Mode, Vec<Vec<Spot>>)>,
}

/// A change of the wrap that is asked for, with all it takes.
enum Asked {
    /// Of these points.
    Pin(BTreeSet<u32>),
    /// Along these edges.
    Cut(BTreeSet<[u32; 2]>),
    Join(BTreeSet<[u32; 2]>),
    /// These points go there by themselves.
    Points(Vec<u32>, Map),
    /// These faces, as they are seen from there.
    Seen(Vec<u32>, Seen),
    /// Of these faces.
    Faces(Vec<u32>, WrapOp),
}

/// What it is asked of, and where what is picked one by one lies then.
struct Change {
    laid: Arc<Laid>,
    what: Asked,
    spots: Option<(Mode, Vec<Vec<Spot>>)>,
}

/// What was asked for and waits for bytes of the disc, which only a page has
/// to.
enum Waits {
    Change(Change),
    /// Every piece packed, once it is known whether they fit.
    Pack,
    /// Pictures of its own for this material, and whether its pieces are
    /// packed there then.
    Own(Option<u16>, bool),
    /// The other model of this weapon laid as the one that shows is.
    Match(TagId),
    /// This picture worn by a material where it wears another.
    Wear(u16, String, TagId),
}

/// The materials of the piece that is drawn.
struct Read {
    piece: Arc<Piece>,
    tags: u64,
    made: Vec<Made>,
    /// How many faces each material is on.
    faces: HashMap<u16, usize>,
    /// The one most of the piece is made of.
    most: Option<u16>,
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
    /// What is picked one by one ([`What::Several`]).
    several: Several,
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
            What::Point(_) | What::Edge(_) => Vec::new(),
            What::Several(_) => self.several.picks.faces.iter().copied().collect(),
            What::Face(n) => vec![n],
            What::Piece(p) => self.laid.faces_in(p),
            What::Place(p) => pieces(self.survey().there(p)),
            What::Wrong(Wrong::Far) => self.survey().far.clone(),
            What::Wrong(Wrong::Outside) => self.survey().outside.clone(),
            What::Wrong(Wrong::Over) => pieces(self.survey().over.iter().map(|(p, _)| *p).collect()),
            What::Wrong(Wrong::Nowhere) => self.survey().nowhere.clone(),
            What::Wrong(Wrong::Shared) => pieces(self.survey().rows.iter().filter(|r| r.there > 1 || self.survey().sides.contains(&r.place)).map(|r| r.piece).collect()),
        }
    }

    fn marked(&self, faces: Vec<u32>) -> Option<Marked> {
        (!faces.is_empty()).then(|| Marked { lies: self.laid.lie(&faces), round: self.laid.rim_of(&faces), faces, ..Marked::default() })
    }

    /// What lies elsewhere and is the same part of the model as `what`: the
    /// faces that wear its place, or the edges it can be joined with.
    fn shares(&self, what: What) -> Option<Marked> {
        let sides: Vec<[u32; 2]> = match what {
            What::Edge(s) => vec![s],
            What::Several(_) => self.several.picks.sides.iter().copied().collect(),
            _ => Vec::new(),
        };
        if sides.is_empty() {
            return self.marked(self.laid.sharing(&self.faces(what)));
        }
        let all = self.laid.points();
        let there: Vec<[u32; 2]> = sides.iter().filter_map(|s| self.laid.across(*s)).collect();
        (!there.is_empty()).then(|| Marked {
            round: there.iter().map(|s| all.side(*s)).collect(),
            sides: there.iter().filter_map(|s| all.on_face(*s)).collect(),
            ..Marked::default()
        })
    }

    /// `what` lit: its faces, or its edges or points alone.
    fn lights(&self, what: What) -> Option<Marked> {
        let picks = &self.several.picks;
        let (points, sides): (Vec<u32>, Vec<[u32; 2]>) = match what {
            What::Point(p) => (vec![p], Vec::new()),
            What::Edge(s) => (Vec::new(), vec![s]),
            What::Several(_) => (picks.points.iter().copied().collect(), picks.sides.iter().copied().collect()),
            _ => (Vec::new(), Vec::new()),
        };
        if points.is_empty() && sides.is_empty() {
            return self.marked(self.faces(what));
        }
        let all = self.laid.points();
        Some(Marked {
            round: sides.iter().map(|s| all.side(*s)).collect(),
            dots: points.iter().map(|p| all.at[*p as usize]).collect(),
            sides: sides.iter().filter_map(|s| all.on_face(*s)).collect(),
            points: points.iter().filter_map(|p| all.on_face([*p; 2])).collect(),
            ..Marked::default()
        })
    }

    /// The pieces `what` is of.
    fn whole(&self, what: What) -> Vec<u32> {
        match what {
            What::Several(_) => self.several.pieces.iter().flat_map(|p| self.laid.faces_in(*p)).collect(),
            // A face is taken hold of with all that hangs together with it.
            What::Face(_) => self.piece(what).map_or_else(|| self.faces(what), |p| self.laid.faces_in(p)),
            _ => self.faces(what),
        }
    }

    /// The points that `what` is moved by, when it is not whole pieces.
    fn loose(&self, what: What) -> Option<Loose> {
        let (picks, whole) = (&self.several.picks, self.whole(what));
        if matches!(what, What::Several(_)) && picks.mode != Mode::Piece && picks.faces.len() < whole.len() {
            return self.laid.loose(&self.laid.points_of(picks));
        }
        // Pinned points stay, so the rest of it goes without them.
        let pinned = self.laid.pins.iter().any(|(n, _)| whole.contains(n));
        pinned.then(|| self.laid.loose(&self.laid.points_of(&self.laid.picks(Mode::Face, whole))))?
    }

    /// The piece `what` is of, when it is of one.
    fn piece(&self, what: What) -> Option<u32> {
        match what {
            What::Face(n) => self.laid.piece_of(n),
            What::Piece(p) | What::Place(p) => Some(p),
            What::Several(_) => self.several.pieces.first().copied().filter(|_| self.several.pieces.len() == 1),
            What::Point(_) | What::Edge(_) | What::Wrong(_) => None,
        }
    }
}

/// Who else wears the pictures of a material, and why it can't be given its
/// own.
type Also = (Wearers, Option<String>);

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
    /// The material another bench asked for, once.
    pub goes_to: Option<u16>,
    /// What the material uses the picture for.
    sheet: Option<String>,
    /// Another one shows under a line, where that stands, and whether it is
    /// held.
    compares: bool,
    line: f32,
    line_held: bool,
    shows: Option<Shows>,
    /// What a press picks, what is picked, and how often several were.
    mode: Mode,
    picked: Option<What>,
    count: u32,
    /// A press on another material, until that is laid out.
    met: Option<(Met, bool)>,
    /// The current press on the model is the second of a double click.
    model_double: Option<u32>,
    model_box: Option<([f32; 2], bool)>,
    /// What the pointer is on, as the last frame found it, and as this one
    /// does so far.
    lit: Option<What>,
    next: Option<What>,
    /// The face of the material the pointer is on, in the same way.
    on_face: Option<u32>,
    next_face: Option<u32>,
    /// How sharp Even out makes a piece, the usual being 1.
    pub sharp: f32,
    /// What [`Lay::marks`] are of.
    of: [Option<What>; 3],
    marks: [Option<Marked>; 3],
    /// What is picked comes near on the model, once.
    pub near: bool,
    frame_sheet: bool,
    /// How wide the flat picture is, once it was dragged, and how tall the
    /// upper model.
    wide: Option<f32>,
    tall: Option<f32>,
    /// The cards of pieces nothing is wrong with are left out, and more of
    /// them show than the first rows.
    wrong_only: bool,
    card_order: side::CardOrder,
    footer: bool,
    place_open: bool,
    hands: Option<bool>,
    weapon: bool,
    twice: bool,
    compare_model: Option<bool>,
    all: bool,
    /// The cards go to the piece that is picked, once.
    to_card: bool,
    /// The model it is of, and why how it lies can't be changed.
    tag: Option<TagId>,
    off: Option<String>,
    /// Why the last thing asked was not done.
    why: Option<String>,
    /// What was asked for and waits for the disc: it is asked for again.
    waits: Option<Waits>,
    /// What becomes of the paint of what is moved.
    paint: Paint,
    /// Which material names which picture, of the map that is shown.
    graph: Option<(MapKey, Got<Graph>)>,
    /// Who else wears the pictures of a material, and why it can't be given
    /// its own, with the tags as they were.
    also: Option<((TagId, u16, u64), Also)>,
    /// The piece that is picked, or all that is, to take hold of, and
    /// whether there is room for it somewhere else.
    held: Option<Held>,
    own: OnceCell<bool>,
    /// Those of its points that are picked, when that is not all of it.
    loose: Option<Loose>,
    press: Option<Press>,
    drag: Option<Drag>,
    /// Where a box round some of it began, and whether it was dragged yet.
    boxed: Option<([f32; 2], bool)>,
    /// The lines round every piece where Even out would lay it, until that is
    /// kept or left, and what it is done to.
    plan: Option<(Vec<Line>, String, bool)>,
    /// How wide the pieces come out, when Pack was asked for and has to make
    /// them smaller: until it is said what is to be done.
    offer: Option<Fits>,
    /// The model and the material that got pictures of its own, for its
    /// pieces to be packed on once they are laid out there.
    packs: Option<(TagId, u16)>,
    /// Escape took back what the button that is held did.
    spent: bool,
    /// What a key began.
    grab: Option<Grab>,
    /// The number that is typed or dragged.
    draft: Draft,
    kept: Option<Kept>,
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
            goes_to: None,
            sheet: None,
            compares: false,
            line: 0.68,
            line_held: false,
            shows: None,
            mode: Mode::default(),
            picked: None,
            count: 0,
            met: None,
            model_double: None,
            model_box: None,
            lit: None,
            next: None,
            on_face: None,
            next_face: None,
            sharp: 1.0,
            of: [None; 3],
            marks: [None, None, None],
            near: false,
            frame_sheet: false,
            wide: None,
            tall: None,
            wrong_only: false,
            card_order: side::CardOrder::default(),
            footer: false,
            place_open: true,
            hands: None,
            weapon: false,
            twice: false,
            compare_model: None,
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
            loose: None,
            press: None,
            drag: None,
            boxed: None,
            plan: None,
            offer: None,
            packs: None,
            spent: false,
            grab: None,
            draft: Draft::default(),
            kept: None,
            again: false,
        }
    }
}

/// The material to show: the one that is kept while the piece has it, else
/// the first with a picture.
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

/// Which of `sheets` the bar has room for: colour, bumps and glow. A material
/// can have more, such as a detail that repeats: those are in Preview settings.
fn on_bar(sheets: &[Sheet]) -> Vec<usize> {
    let of = |word: &&str| sheets.iter().position(|s| sheet_word(&s.name) == *word);
    ["Colour", "Bumps", "Glow"].iter().filter_map(of).collect()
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
        let face = self.next_face.take();
        if std::mem::replace(&mut self.on_face, face) != face {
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
        let each = cx.app.model_view.wearing.each();
        let key = format!("{}|{:?}|{:?}|{each}", laid.material, laid.size, laid.tile);
        let squares = cx.app.bitmap_preview.checker_each(laid.size, Some(each));
        Some((key, Shown { laid, look: self.ways.look, squares }))
    }

    /// The pointer is over a face of the model.
    pub(super) fn over(&mut self, met: Option<Met>) {
        let on = |met: Met| {
            let laid = &self.shows.as_ref()?.laid;
            Under::on_model(laid, met).first(laid, self.mode)
        };
        // One of another material is lit by itself.
        self.next = met.map(|met| on(met).unwrap_or(What::Face(met.face))).or(self.next);
        self.next_face = met.map(|met| met.face).or(self.next_face);
    }

    /// How sharp the face the pointer is on is, while the stretch shows.
    pub(super) fn density(&self) -> Option<String> {
        let (dots, wide) = self.shows.as_ref()?.laid.density(self.on_face?)?;
        Some(format!("{} dots to a unit, {:.1}× the usual", super::parts::tidy(dots), 1.0 / wide.max(1e-6)))
    }

    /// A face of the model was pressed, whose material comes with it. A
    /// press on nothing lets go, unless it `adds`.
    pub(super) fn model_click(&mut self, ui: &Ui, hit: &crate::ui::kit::stage::StageHit) -> Option<([f32; 2], bool)> {
        if hit.touch.pressed {
            self.model_double = (hit.touch.hovered && ui.is_mouse_double_clicked(MouseButton::Left))
                .then_some(hit.touch.id);
        }
        if !hit.touch.held {
            let double = self.model_double == Some(hit.touch.id);
            if double {
                self.model_double = None;
            }
            return hit.at.map(|at| (at, double));
        }
        None
    }

    pub(super) fn box_model(
        &mut self, ui: &Ui, hit: &crate::ui::kit::stage::StageHit, area: Area,
        on: &Skinned, camera: &Camera, aspect: f32,
    ) -> bool {
        let (corner, _) = area.corners();
        let mouse = ui.io().mouse_pos();
        let point = [0, 1].map(|i| ((mouse[i] - corner[i]) / area.size()[i].max(1.0)).clamp(0.0, 1.0));
        if hit.touch.pressed {
            self.model_box = (ui.io().key_shift() && !ui.io().key_alt() && !self.grabs()).then_some((point, false));
        }
        let Some((from, was_dragged)) = self.model_box else { return false };
        if hit.touch.held {
            let dragged = was_dragged || ui.is_mouse_dragging_with_threshold(MouseButton::Left, space::ICON);
            self.model_box = Some((from, dragged));
            if dragged {
                Over::new(corner, area.size()).boxed(from, point);
            }
            return true;
        }
        self.model_box = None;
        if was_dragged && ui.is_mouse_released(MouseButton::Left) {
            if let Some(laid) = self.shows.as_ref().map(|shows| &shows.laid) {
                let faces = on.front_in(laid.material, camera, aspect, [from, point]);
                self.have(laid.picks(self.mode, faces), true);
            }
            return true;
        }
        false
    }

    pub(super) fn press(&mut self, met: Option<Met>, adds: bool, whole: bool, part: Option<&str>) {
        // The click that ends a move picks nothing.
        if self.grabs() {
            return;
        }
        let laid = self.shows.as_ref().map(|s| s.laid.clone());
        match (met, laid) {
            (Some(met), Some(laid)) if laid.material == met.material => self.take_on_model(&laid, met, adds, whole),
            (Some(met), _) => (self.met, self.material, self.picked) = (Some((met, whole)), Some(met.material), None),
            (None, _) if adds => {}
            (None, _) => self.picked = None,
        }
        // The part that was pressed with it does not bring its first one.
        self.part = part.map(str::to_owned);
    }

    fn take_on_model(&mut self, laid: &Laid, met: Met, adds: bool, whole: bool) {
        if whole && let Some(piece) = laid.piece_of(met.face) {
            self.pick(Some(What::Piece(piece)), false);
        } else {
            self.take(&Under::on_model(laid, met), adds);
        }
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
                self.held = what.and_then(|w| shows.laid.hold(&shows.whole(w)));
                self.loose = what.and_then(|w| shows.loose(w));
                (self.own, self.why, self.grab, self.plan) = (OnceCell::new(), None, None, None);
            }
            self.marks[n] = what.and_then(|w| match n {
                SHARED => shows.shares(w),
                _ => shows.lights(w),
            });
        }
    }

    /// Nothing is lit or held until it is found anew.
    fn let_go(&mut self) {
        (self.of, self.marks) = ([None; 3], [None, None, None]);
        (self.held, self.loose, self.press, self.drag) = (None, None, None, None);
        (self.grab, self.boxed, self.plan, self.offer) = (None, None, None, None);
    }

    /// A key began something that is still under way.
    pub(super) fn grabs(&self) -> bool {
        self.grab.is_some()
    }

    /// Begins to move, turn or size what is held.
    fn begin_grab(&mut self, cx: &mut Cx<'_, '_>, kind: ModalKind) {
        self.refresh();
        let why = match Hold::of(&self.loose, &self.held) {
            _ if self.off.is_some() => self.off.clone(),
            None => Some("Pick something to take hold of first".to_owned()),
            Some(held) if !held.moves() => held.stays().map(str::to_owned),
            Some(held) if kind != ModalKind::Move && !held.spreads() => Some(ONE_POINT.to_owned()),
            Some(held) => {
                (self.press, self.drag, self.grab) = (None, None, Some(Grab::new(kind, held.ends())));
                None
            }
        };
        if let Some(why) = &why {
            cx.app.info(why.clone());
        }
        self.why = why;
    }


    /// Who else wears the pictures of the material that shows, and why it
    /// can't be given its own, once that is read.
    fn others(&mut self, app: &mut App) -> Option<Result<&Also, &str>> {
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
            let two = self.tag.and_then(|tag| app.other_model(tag));
            let read = app.disc().read(("worn by others", u64::from(made.material)), || {
                Ok((app.also_worn(graph, key.0, made), app.own_pictures_off(graph, key.0, two, made)))
            });
            self.also = Some((key, read.ok()?));
        }
        self.also.as_ref().map(|(_, also)| Ok(also))
    }

    /// Gives the material that shows pictures of its own, and `packs` its
    /// pieces on those.
    fn own_picture(&mut self, cx: &mut Cx<'_, '_>, packs: bool) {
        let Some((_, Ok(graph))) = &self.graph else { return };
        let Some(read) = &self.read else { return };
        let Some(made) = read.made.iter().find(|m| Some(m.material) == self.material) else { return };
        let two = self.tag.and_then(|tag| cx.app.other_model(tag));
        match cx.app.own_pictures(graph, read.piece.mode, two, made) {
            Ok(many) => {
                (self.why, self.packs) = (None, packs.then_some((read.piece.mode, made.material)));
                let on = if two.is_some() { "shows on the weapon's two models alone" } else { "shows on nothing else" };
                cx.app.info(format!("It has {} of its own now. What is painted on one {on}", plural(many, "picture", "pictures")));
            }
            Err(why) if is_reading(&why) => self.wait(Waits::Own(self.material, packs)),
            Err(why) => self.refuse(cx.app, why),
        }
    }

    /// Has `material` show picture `bitmap` where it shows the one called
    /// `name`. One step of Undo.
    fn put_on(&mut self, cx: &mut Cx<'_, '_>, material: u16, name: &str, bitmap: TagId) {
        let Some(made) = self.read.as_ref().and_then(|r| r.made.iter().find(|m| m.material == material)) else { return };
        let Some(sheet) = made.sheets.iter().find(|s| s.name == name) else {
            return self.refuse(cx.app, "Its material wears no picture there".to_owned());
        };
        match cx.app.wear_picture(made, sheet, bitmap) {
            Ok(()) => {
                self.why = None;
                let picture = cx.app.shown_tags().tag(bitmap).map(|t| short(&t.name).to_owned()).unwrap_or_default();
                cx.app.info(format!("{picture} is worn instead, by all with this material"));
            }
            Err(why) if is_reading(&why) => self.wait(Waits::Wear(material, name.to_owned(), bitmap)),
            Err(why) => self.refuse(cx.app, why),
        }
    }

    /// A picture let go of over the model: the material under the pointer
    /// wears it instead of the picture that shows. `met` is the face there.
    pub(super) fn dropped(&mut self, cx: &mut Cx<'_, '_>, area: Area, met: Option<Met>) {
        let (corner, end) = area.corners();
        let off = self.off.clone();
        let mut to = None;
        let landed = drag::land(cx.ui, corner, end, |c| {
            let Cargo::Tag { class, .. } = &c.what else { return None };
            if class != "bitm" {
                return Some(Err("Only a picture can be worn here".to_owned()));
            }
            if let Some(off) = off {
                return Some(Err(off));
            }
            let Some(met) = met else { return Some(Err("Let it go over the model".to_owned())) };
            let made = self.read.as_ref().and_then(|r| r.made.iter().find(|m| m.material == met.material));
            // Where the picture that shows is the material's own, that one.
            let name = self.sheet.as_deref().filter(|_| self.material == Some(met.material));
            let Some(sheet) = made.and_then(|m| sheet_of(&m.sheets, name)) else {
                return Some(Err("Its material wears no picture there".to_owned()));
            };
            let words = format!("Wears it as its {}", sheet_word(&sheet.name).to_lowercase());
            to = Some((met.material, sheet.name.clone()));
            Some(Ok(words))
        });
        let (Some(Cargo::Tag { path, .. }), Some((material, name))) = (landed.map(|c| c.what), to) else { return };
        match super::parts::find(cx.app.shown_tags(), &format!("bitm:{path}")).map(|t| t.id) {
            Some(bitmap) => self.put_on(cx, material, &name, bitmap),
            None => self.refuse(cx.app, format!("{} is not on the level", short(&path))),
        }
    }

    /// Why the pictures of its own that were offered can't be had, when they
    /// can't be yet or at all.
    fn own_off(&mut self, app: &mut App) -> Option<String> {
        match self.others(app) {
            Some(Ok((_, off))) => off.clone(),
            Some(Err(why)) => Some(format!("Who else wears its pictures can't be read: {why}")),
            None => Some("Finding who else wears its pictures".to_owned()),
        }
    }

    /// Takes the pictures of its own that were offered for the pieces to be
    /// packed on.
    fn pack_on_its_own(&mut self, cx: &mut Cx<'_, '_>) {
        if self.offer.is_none_or(|fits| fits.own.is_none()) {
            return;
        }
        match self.own_off(cx.app) {
            Some(why) => self.refuse(cx.app, why),
            None => {
                self.offer = None;
                self.own_picture(cx, true);
            }
        }
    }

    /// Lays the other model of weapon `tag` as this one is.
    fn match_other(&mut self, cx: &mut Cx<'_, '_>, tag: TagId) {
        match cx.app.wrap_match(tag) {
            Ok(said) => {
                self.why = None;
                cx.app.info(said.join(". "));
            }
            Err(why) if is_reading(&why) => self.wait(Waits::Match(tag)),
            Err(why) => self.refuse(cx.app, why),
        }
    }

    /// What the line at the foot of the window says.
    pub(super) fn hint(&self) -> String {
        if self.grabs() {
            return GRABS.to_owned();
        }
        if self.plan.is_some() {
            return PLANNED.to_owned();
        }
        if let Some(fits) = &self.offer {
            return if fits.own.is_some() { OFFERED } else { OFFERED_SMALL }.to_owned();
        }
        let usual = match self.mode {
            Mode::Piece if self.ways.look == Look::Stretch && (self.weapon || self.diagnostic()) => "Red is coarse, blue is sharp, white is the usual. Drag the line to see more of either.",
            Mode::Piece => HINT,
            Mode::Edge => HINT_EDGE,
            _ if self.weapon => "Pick a face on either side and it lights on the other. Double-click to pick the whole piece. 1 to 4 pick points, edges, faces or pieces.",
            _ => HINT_LOOSE,
        };
        self.why.as_ref().or(self.off.as_ref()).map_or_else(|| usual.to_owned(), |why| format!("{why}."))
    }

    /// The edges that are picked, or those round the faces that are: what is
    /// cut and joined.
    fn edges(&self) -> BTreeSet<[u32; 2]> {
        let Some((shows, What::Several(_))) = self.shows.as_ref().zip(self.picked) else { return BTreeSet::new() };
        let picks = &shows.several.picks;
        if picks.mode == Mode::Face { shows.laid.round(&picks.faces) } else { picks.sides.clone() }
    }

    /// The points of what is picked, or with nothing picked those that are
    /// pinned: what is pinned and unpinned.
    fn pins(&self) -> BTreeSet<u32> {
        let Some(shows) = &self.shows else { return BTreeSet::new() };
        let laid = &shows.laid;
        match self.picked {
            None => laid.pinned(),
            Some(What::Point(p)) => BTreeSet::from([p]),
            Some(What::Edge(side)) => BTreeSet::from(side),
            Some(What::Several(_)) => laid.points_of(&shows.several.picks),
            Some(what) => laid.points_of(&laid.picks(Mode::Face, shows.faces(what))),
        }
    }

    /// All of those are pinned.
    fn all_pinned(&self) -> bool {
        let pinned = self.shows.as_ref().filter(|s| !s.laid.pins.is_empty()).map(|s| s.laid.pinned());
        pinned.is_some_and(|all| self.pins().is_subset(&all))
    }

    /// Where Even out would lay every piece, to look at first.
    fn plan(&self, app: &mut App, all: bool) -> Result<(Vec<Line>, String, bool), String> {
        let shows = self.shows.as_ref().ok_or(NO_MATERIAL)?;
        let faces = self.picked.filter(|_| !all).map_or_else(Vec::new, |w| shows.whole(w));
        let mut lines = Vec::new();
        // Where the change itself will lay them.
        let wider = self.tag.map(|tag| app.laid_by_hidden(tag, &shows.laid)).transpose()?.flatten();
        for (held, map) in wider.as_ref().unwrap_or(&shows.laid).evened(&faces, self.sharp)? {
            let of: Vec<u32> = held.parts.iter().flat_map(|p| p.faces.iter().copied()).collect();
            lines.extend(shows.laid.rim_of(&of).into_iter().map(|l| l.map(|p| map.at(p))));
        }
        let picked: BTreeSet<u32> = faces.iter().filter_map(|n| shows.laid.piece_of(*n)).collect();
        let what = if picked.is_empty() { "every piece".to_owned() } else { plural(picked.len(), "piece", "pieces") };
        Ok((lines, format!("{what}, and all of them packed"), all))
    }

    /// Does `op` to what is picked, or says why not.
    fn change(&mut self, cx: &mut Cx<'_, '_>, op: WrapOp) {
        self.change_wrap(cx, op, false);
    }

    fn change_wrap(&mut self, cx: &mut Cx<'_, '_>, op: WrapOp, even_all: bool) {
        self.refresh();
        let plan = self.plan.take();
        // New sizes are looked at before they are kept.
        if plan.is_none() && matches!(op, WrapOp::Even(_)) && self.off.is_none() {
            match self.plan(cx.app, even_all) {
                Ok(plan) => (self.plan, self.why) = (Some(plan), None),
                Err(why) => {
                    cx.app.info(why.clone());
                    self.why = Some(why);
                }
            }
            return;
        }
        let (Some(tag), Some(shows)) = (self.tag, &self.shows) else { return };
        let laid = shows.laid.clone();
        // Smaller pieces are less sharp, so that is asked first.
        self.offer = None;
        if op == WrapOp::Pack && self.off.is_none() {
            match cx.app.pack_widths(tag, &laid) {
                Ok(fits) if fits.shrinks() => {
                    (self.offer, self.why) = (Some(fits), None);
                    return;
                }
                Ok(_) => {}
                Err(why) if is_reading(&why) => return self.wait(Waits::Pack),
                Err(why) => return self.refuse(cx.app, why),
            }
        }
        let picked = self.marks[PICKED].as_ref().map(|m| m.faces.clone()).filter(|f| !f.is_empty());
        let whole: Option<Vec<u32>> = self.held.as_ref().map(|h| h.parts.iter().flat_map(|p| p.faces.iter().copied()).collect());
        // A piece is straight once the edge that is picked is.
        let straightens = match self.alone() {
            Some(What::Edge(side)) if op == WrapOp::Straighten => Some(hand::straight(laid.points().side(side))),
            _ => None,
        };
        let op = straightens.map_or(op, WrapOp::Turn);
        // Points go by themselves, and the faces they are on stretch.
        let loose = self.loose.as_ref().filter(|_| straightens.is_none());
        let map = loose.map(|l| l.ends).or(self.held.as_ref().map(|h| h.ends)).and_then(|ends| op.map(ends));
        let alone = loose.zip(map).map(|(l, map)| (l.points.clone(), map));
        // Some of a piece can be laid out again without the rest of it.
        let faces = if matches!(op, WrapOp::Flat { .. } | WrapOp::Lay(_)) { picked.or(whole) } else { whole }.unwrap_or_default();
        let faces = if matches!(op, WrapOp::Even(_)) && plan.is_some_and(|(_, _, all)| all) { Vec::new() } else { faces };
        let several = matches!(self.picked, Some(What::Several(_)));
        let along = matches!(op, WrapOp::Cut | WrapOp::Join | WrapOp::Pin);
        let spots = map.or(along.then_some(Map::NONE)).filter(|_| several).map(|map| (shows.several.picks.mode, laid.spots(&shows.several.picks, &map)));
        let what = match (op, alone) {
            _ if straightens.is_some_and(|by| by.abs() < 0.05) => Err("The edge is straight already".to_owned()),
            _ if straightens.is_some() && laid.pins.iter().any(|(n, _)| faces.contains(n)) => Err(PINNED.to_owned()),
            (WrapOp::Pin, _) => Ok(Asked::Pin(self.pins())),
            (WrapOp::Cut, _) => Ok(Asked::Cut(self.edges())),
            (WrapOp::Join, _) => Ok(Asked::Join(self.edges())),
            (_, Some((points, map))) => Ok(Asked::Points(points, map)),
            (WrapOp::Lay(seen), None) => Ok(Asked::Seen(faces, seen)),
            (_, None) => Ok(Asked::Faces(faces, op)),
        };
        match self.off.clone().map_or(what, Err) {
            Ok(what) => self.does(cx.app, tag, Change { laid, what, spots }),
            Err(why) => self.refuse(cx.app, why),
        }
    }

    /// Why nothing lies here: its materials are not read yet, or it has none.
    fn bare(&self) -> [&'static str; 2] {
        if self.read.is_none() {
            return ["Reading its materials", "Its picture shows here with them"];
        }
        [NO_MATERIAL, "Pick a version of a part that draws something"]
    }

    /// Says why what was asked is not done.
    fn refuse(&mut self, app: &mut App, why: String) {
        app.info(why.clone());
        self.why = Some(why);
    }

    /// Has `asked` asked for again in the next frame.
    fn wait(&mut self, asked: Waits) {
        crate::perf::keep_drawing("the wrap");
        self.waits = Some(asked);
    }

    fn does(&mut self, app: &mut App, tag: TagId, change: Change) {
        self.waits = None;
        let laid = &change.laid;
        let done = match &change.what {
            Asked::Pin(points) => app.wrap_pin(tag, laid, points),
            Asked::Cut(sides) => app.wrap_cut(tag, laid, sides),
            Asked::Join(sides) => app.wrap_join(tag, laid, sides, self.paint),
            Asked::Points(points, map) => app.wrap_points(tag, laid, points, *map, self.paint),
            Asked::Seen(faces, seen) => app.wrap_seen(tag, laid, faces, *seen, self.paint),
            Asked::Faces(faces, op) => app.wrap_edit(tag, laid, faces, *op, self.paint),
        };
        match done {
            Err(why) if is_reading(&why) => self.wait(Waits::Change(change)),
            Ok(Done { names, said }) => {
                self.why = None;
                if !said.is_empty() {
                    app.info(said.join(". "));
                }
                self.kept = self.picked.filter(|_| !names.is_empty()).map(|was| Kept { names, was, spots: change.spots });
            }
            Err(why) => self.refuse(app, why),
        }
    }

    /// Picks what was changed last again: its faces have other numbers in
    /// the model as it is drawn now.
    fn pick_again(&mut self, cx: &mut Cx<'_, '_>, tag: TagId) {
        let Some(Kept { names, was, spots }) = self.kept.take() else { return };
        let Some(shows) = &self.shows else { return };
        let laid = shows.laid.clone();
        let there: Vec<u32> = cx.app.wrap_drawn(tag, &names).into_iter().filter(|n| laid.has(*n)).collect();
        let Some(piece) = there.first().and_then(|n| laid.piece_of(*n)) else { return };
        match (was, &spots) {
            (What::Several(_), Some((mode, spots))) => {
                let now = laid.at_spots(*mode, spots);
                self.have(if *mode == self.mode { now } else { laid.picked_as(&now, self.mode) }, false);
            }
            (What::Several(_), None) => self.have(laid.picks(self.mode, there), false),
            (What::Wrong(_), _) if !shows.faces(was).is_empty() => self.picked = Some(was),
            (What::Place(_), _) => self.picked = Some(What::Place(piece)),
            _ => self.pick(Some(What::Piece(piece)), false),
        }
        self.kept = self.picked.map(|was| Kept { names, was, spots });
    }

    /// What is lit on the model.
    pub(super) fn on_model(&mut self, over: &Over, on: &Skinned, camera: &Camera, aspect: f32) {
        self.refresh();
        for (n, mark) in self.marks.iter_mut().enumerate() {
            let Some(mark) = mark else { continue };
            let [rim, points] = mark.rim.get_or_insert_with(|| {
                let sides = on.sides(mark.sides.iter().copied());
                [on.rim(&mark.faces).into_iter().chain(sides).collect(), on.sides(mark.points.iter().copied())]
            });
            let dots: Vec<[f32; 2]> = on.seen(points, camera, aspect).into_iter().map(|[at, _]| at).collect();
            over.wash(&on.front(&mark.faces, camera, aspect), [theme::faded(t::MESH_FACE, 0.5), t::MESH_FACE, t::MESH_UNDER][n]);
            let lines = on.seen(rim, camera, aspect);
            match n {
                SHARED => over.dashed(&lines, t::MARK),
                PICKED => over.lines(&lines, t::MARK, true),
                _ => over.lines(&lines, t::KEYFRAME, true),
            }
            over.dots(&dots, if n == PICKED { t::MARK } else { t::KEYFRAME });
        }
    }

    /// What to look at from near, once that was asked for.
    pub(super) fn looks_at(&mut self, on: &Skinned) -> Option<([f32; 3], [f32; 3])> {
        if !std::mem::take(&mut self.near) {
            return None;
        }
        self.refresh();
        self.marks[PICKED].as_ref().and_then(|m| on.bounds(&m.near()))
    }

    /// What is picked, and what is said of it beside its name.
    pub(super) fn named(&self) -> Option<(String, String)> {
        let shows = self.shows.as_ref()?;
        let what = self.picked?;
        let faces = |n: usize| if n == 1 { "1 face".to_owned() } else { format!("{} faces", thousands(n)) };
        if let What::Wrong(wrong) = what {
            return Some((side::name_of(wrong).to_owned(), faces(shows.faces(what).len())));
        }
        let row = shows.piece(what).and_then(|p| shows.survey().row(p));
        if let What::Several(_) = what
            && shows.several.picks.mode != Mode::Piece
        {
            let of = row.map_or_else(|| plural(shows.several.pieces.len(), "piece", "pieces"), |(n, _)| format!("Piece {}", n + 1));
            return Some((shows.several.words(), format!("of {of}")));
        }
        if let What::Several(_) = what
            && row.is_none()
        {
            return Some((shows.several.words(), faces(shows.faces(what).len())));
        }
        let Some((n, row)) = row else {
            return Some(("A face".to_owned(), "of another material".to_owned()));
        };
        let name = format!("Piece {}", n + 1);
        let coverage = format!("{}, {}% of the picture", faces(row.faces), super::parts::tidy(row.covers * 100.0));
        Some(match what {
            What::Place(_) => (name, format!("and all that wear its place, {}", faces(shows.faces(what).len()))),
            _ => (name, coverage),
        })
    }

    /// What is said beside the pointer on the picture while the stretch
    /// shows: the piece there, and how sharp it is.
    fn say_piece(&self, ui: &Ui) {
        let Some(shows) = self.shows.as_ref().filter(|_| self.ways.look == Look::Stretch) else { return };
        let Some((n, row)) = self.next_face.and_then(|f| shows.laid.piece_of(f)).and_then(|p| shows.survey().row(p)) else { return };
        let of = if row.faces == 1 { "1 face".to_owned() } else { format!("{} faces", thousands(row.faces)) };
        let does = format!("{of}, {:.1}× the usual sharpness. {}.", row.sharp, density::dots(row.sharp));
        let here = self.next_face.and_then(|f| shows.laid.density(f));
        let note = here.map(|(dots, _)| format!("{} dots to a unit here", super::parts::tidy(dots))).unwrap_or_default();
        tips::over_mark(ui, &format!("lay-under-{n}"), Tip::new(&format!("Piece {}", n + 1), &does).note(&note));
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
        let alone = matches!(self.picked, Some(What::Several(_))) && matches!(shows.several.picks.mode, Mode::Point | Mode::Edge);
        Some(match self.marks[PICKED].as_ref().filter(|_| self.picked.is_some()) {
            Some(_) if alone => format!("{} picked", shows.several.words()),
            Some(m) => format!("{} of {all} faces", thousands(m.faces.len())),
            None => format!("{all} faces in {}", plural(shows.laid.pieces(), "piece", "pieces")),
        })
    }

    /// The faces of the model that wear the picture that shows, of whichever
    /// material.
    pub(super) fn wearing_faces(&self) -> Option<usize> {
        let picture = self.shows.as_ref()?.flat.bitmap?;
        let read = self.read.as_ref()?;
        let wear = read.made.iter().filter(|m| m.sheets.iter().any(|s| (s.bitmap, s.image) == picture));
        Some(wear.filter_map(|m| read.faces.get(&m.material)).sum())
    }

    /// Reads what is shown of `piece`: its materials, and the picture of the
    /// one that is picked.
    fn follow(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &Desk, piece: &Arc<Piece>) {
        self.drawn = Some(cx.ui.frame_count());
        let mut anew = false;
        let tags = cx.app.shown_tags().rev();
        if self.read.as_ref().is_none_or(|r| r.tags != tags || !Arc::ptr_eq(&r.piece, piece)) {
            // Its triangles are numbered anew.
            if self.read.as_ref().is_none_or(|r| !Arc::ptr_eq(&r.piece, piece)) {
                (self.picked, self.lit, self.next, self.shows) = (None, None, None, None);
                self.again = self.kept.is_some();
            }
            // Of a weapon's two models the other's faces go by other names,
            // and its materials by other numbers.
            let shader = self.read.as_ref().filter(|r| r.piece.mode != piece.mode).map(|r| r.made.iter().find(|m| Some(m.material) == self.material).map(|m| m.shader.clone()));
            // The same model lies as it did, but its pictures are read anew.
            if let Some(shows) = &mut self.shows {
                (shows.flat.bitmap, shows.under) = (None, None);
            }
            let app = &*cx.app;
            // In the browser it waits for the disc, and is no error of its
            // own: what was read before stays until this is in.
            let Ok(made) = app.disc().read(("materials worn", u64::from(piece.mode.0)), || Ok(app.model_materials(piece))) else { return };
            if let Some(shader) = shader {
                self.material = made.iter().find(|m| Some(&m.shader) == shader.as_ref()).map(|m| m.material);
                (self.kept, self.again) = (None, false);
            }
            let (faces, most) = (faces_of(piece), most_worn(piece, &made));
            (self.read, anew) = (Some(Read { faces, piece: piece.clone(), tags, made, most }), true);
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
        self.material = self.goes_to.take().or(self.material);
        (self.tag, self.off) = (Some(f.tag), cx.app.wrap_off(f.tag));
        let Some(read) = &self.read else { return };
        let has = |material: &u16| read.made.iter().any(|m| m.material == *material);
        self.material = self.material.filter(has).or(read.most);
        let Some(made) = settled(self.material, &read.made).map(|n| &read.made[n]) else {
            self.shows = None;
            return;
        };
        self.material = Some(made.material);
        let on = place_of(&made.sheets, self.sheet.as_deref());
        let sheet = made.sheets.get(on);
        let under = other(&made.sheets, on).filter(|_| self.compares);
        let tile = sheet.and_then(|s| s.tile).unwrap_or_default();
        let mut was = self.shows.take();
        let same = |s: &Shows| (s.tile, s.material) == (tile, made.material);
        // What is picked one by one is found again however it is laid out.
        let one_by_one = matches!(self.picked, Some(What::Several(_)));
        let several = was.as_mut().filter(|s| s.material == made.material).map(|s| (s.laid.clone(), std::mem::take(&mut s.several)));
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
        let [cuts, pins] = cx.app.wrap_cuts(f.tag, piece);
        let old = old.filter(|(laid, ..)| laid.size == flat.size() && laid.cuts == cuts);
        if let Some((laid, survey, cards)) = old {
            // Other materials can have come to its picture, or gone.
            let there = anew.then(|| others(piece, &read.made, made.material)).filter(|there| there != laid.others());
            let (laid, survey) = if laid.pins == pins && there.is_none() {
                (laid, survey)
            } else {
                // It lies as it did, so what is picked stays, and is taken
                // hold of anew.
                (self.of[PICKED], self.offer) = (None, None);
                let now = Laid::clone(&laid).with_pins(pins);
                match there {
                    Some(there) => (Arc::new(now.with_others(there)), OnceCell::new()),
                    None => (Arc::new(now), survey),
                }
            };
            let several = several.map(|(_, s)| s).unwrap_or_default();
            self.shows = Some(Shows { material: made.material, tile, flat, under: below, laid, survey, cards, several });
        } else {
            let there = others(piece, &read.made, made.material);
            let laid = Arc::new(Laid::cut(piece, made.material, tile, flat.size(), cuts).with_pins(pins).with_others(there));
            // The pieces and the points are numbered anew.
            (self.picked, self.lit, self.next) = (None, None, None);
            let now = several.filter(|_| one_by_one).map(|(old, Several { picks, .. })| {
                let by = [0, 1].map(|i| laid.size[i].max(1) as f32 / old.size[i].max(1) as f32);
                laid.at_spots(picks.mode, &old.spots(&picks, &Map::size([0.0; 2], by)))
            });
            self.shows = Some(Shows {
                material: made.material,
                tile,
                flat,
                under: below,
                laid,
                survey: OnceCell::new(),
                cards: OnceCell::new(),
                several: Several::default(),
            });
            self.let_go();
            if let Some(now) = now {
                self.have(now, false);
            }
        }
        if let Some((met, whole)) = self.met.take()
            && let Some(laid) = self.shows.as_ref().map(|s| s.laid.clone())
            && laid.material == met.material
        {
            self.take_on_model(&laid, met, false, whole);
        }
        if let Some(n) = cx.app.model_view.state_for(f.tag).piece_request.take()
            && let Some(rows) = self.shows.as_ref().map(|s| &s.survey().rows)
        {
            match rows.get(n - 1).map(|row| row.piece) {
                Some(piece) => self.picked = Some(What::Piece(piece)),
                None => {
                    let why = format!("Its picture has {} here, and no piece {n}", plural(rows.len(), "piece", "pieces"));
                    self.refuse(cx.app, why);
                }
            }
        }
        match self.waits.take() {
            // Of what is laid out otherwise by now it is not meant.
            Some(Waits::Change(change)) if self.shows.as_ref().is_some_and(|s| Arc::ptr_eq(&s.laid, &change.laid)) => self.does(cx.app, f.tag, change),
            Some(Waits::Pack) => self.change(cx, WrapOp::Pack),
            Some(Waits::Own(material, packs)) if material == self.material => self.own_picture(cx, packs),
            Some(Waits::Match(tag)) if tag == f.tag => self.match_other(cx, tag),
            Some(Waits::Wear(material, name, bitmap)) => self.put_on(cx, material, &name, bitmap),
            _ => {}
        }
        // It was said how wide they come out there.
        if anew && self.packs.take().is_some_and(|(mode, material)| mode == piece.mode && Some(material) == self.material) {
            self.change(cx, WrapOp::PackSmall);
        }
        if std::mem::take(&mut self.again) {
            self.pick_again(cx, f.tag);
        } else if self.kept.as_ref().is_some_and(|k| self.picked != Some(k.was)) {
            self.kept = None;
        }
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

    /// The model, material and ways of seeing the wrap.
    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(read) = self.read.as_ref().filter(|_| self.live(ui)) else { return };
        let Some(now) = settled(self.material, &read.made) else {
            return bar::word(ui, NO_MATERIAL);
        };
        let made = &read.made[now];
        let wearing = wearing_words(made.sheets.len());
        let on = WEARING.iter().position(|w| w.2 == self.ways.look).unwrap_or(0);
        let mut wear = None;
        let mut material = None;
        // The shared model toolbar keeps its view controls at the right.
        let light = if super::wrap_light(cx.room[0]) { super::PREVIEW_CONTROL + bar::next_width() } else { 0.0 };
        let reserve = Self::ends_width() + 4.0 * (size::TOOL + bar::next_width()) + light + space::edge();
        let has_room = |width| ui.content_region_avail()[0] >= reserve + width;
        let label_width = |words| ui.calc_text_size(words)[0] + 2.0 * space::icon();
        let wear_width = label_width("Wearing") + tabs::switch_width(ui, &wearing) + bar::gap_width() + size::TOOL;
        let weapon = self.weapon;
        if let Some(hands) = self.hands {
            if has_room(wear_width + label_width("Model") + tabs::switch_width(ui, &side::MODELS) + bar::gap_width()) {
                bar::word(ui, "Model");
                if let Some(n) = bar::centred(ui, size::field(), || tabs::switch(ui, "lay-hands", &side::MODELS, usize::from(!hands))) {
                    cx.app.model_view.state.show_hands(n == 0);
                }
                bar::gap(ui);
            }
        } else if (!weapon || read.made.len() > 1) && has_room(wear_width + label_width("Material") + size::WRAP_MATERIAL + bar::gap_width()) {
            let names: Vec<_> = read.made.iter().map(|m| if m.shader.is_empty() { "No material" } else { short(&m.shader) }).collect();
            let tip = Tip::new("Material", "The material whose texture is shown");
            bar::word(ui, "Material");
            let to = Combo::new("model-lay-material-bar", tip, names[now], size::WRAP_MATERIAL).icon(Icon::Material).bar().choose(ui, &names, now);
            material = to.map(|n| read.made[n].material);
            bar::gap(ui);
        }
        if has_room(wear_width) {
            bar::word(ui, "Wearing");
            wear = bar::centred(ui, size::field(), || tabs::switch(ui, "model-lay-wearing-bar", &wearing, on));
            bar::gap(ui);
        }
        let sheets = &made.sheets;
        let mut sheet = None;
        let barred = on_bar(sheets);
        if weapon && self.hands.is_none() && barred.len() > 1 {
            let opts: Vec<_> = barred.iter().map(|n| &sheets[*n]).map(|s| (sheet_word(&s.name), "Shows this picture on the sheet")).collect();
            let tip = Tip::new("Compare", "Two of them at once, with a line to drag between").key(Bound::Own("Shift+V"));
            let on = place_of(sheets, self.sheet.as_deref());
            let none = other(sheets, on).is_none().then_some("No other of its pictures lies the same way");
            let compare_width = (size::CHECK + space::tab() + ui.calc_text_size(tip.name)[0]).ceil();
            if has_room(label_width("Sheet") + tabs::switch_width(ui, &opts) + compare_width + 2.0 * bar::gap_width() + size::TOOL) {
                bar::word(ui, "Sheet");
                // One that is chosen in Preview settings alone is none of these.
                let at = barred.iter().position(|n| *n == on).unwrap_or(opts.len());
                sheet = bar::centred(ui, size::field(), || tabs::switch(ui, "model-lay-picture-bar", &opts, at)).map(|n| sheets[barred[n]].name.clone());
                bar::next(ui);
                let mut compare = self.compares && none.is_none();
                if bar::centred(ui, size::button(), || button::check(ui, "model-lay-compare-bar", &tip, &mut compare, false, none)) {
                    self.compares = compare;
                }
                bar::gap(ui);
            }
        }
        // The sheets come before the size of the squares, which the pictures
        // have no use for.
        if has_room(label_width("Each") + size::VALUE_ROW_INLINE + bar::gap_width() + size::TOOL) {
            bar::word(ui, "Each");
            {
                let off = (self.ways.look == Look::Own).then_some("The pictures have no squares. Press Squares or Stretch");
                let _off = disabled::off(ui, off);
                Self::checker_field(ui, &mut cx.app.model_view.wearing, size::VALUE_ROW_INLINE, true);
            }
            bar::gap(ui);
        }
        let selected = MODES.iter().position(|m| m.2 == self.mode).unwrap_or(0);
        let open = Tool::new("model-lay-pick", Icon::Face, "Pick", MODES[selected].1).more().show(ui);
        let mut mode = None;
        crate::ui::kit::button::fly_out(ui, "model-lay-pick", open, || {
            for (n, (words, does, ..)) in MODES.into_iter().enumerate() {
                let key = ["1", "2", "3", "4"][n];
                if crate::ui::kit::menu::MenuRow::from_label(&format!("{words}###model-lay-mode-{n}"))
                    .does(does).key(Bound::Own(key)).radio(n == selected).show(ui)
                {
                    mode = Some(n);
                }
            }
            if !weapon && crate::ui::kit::menu::MenuRow::new("model-lay-diagnostic", "Compare stretch and squares")
                .does("Splits the model between stretch and squares").check(self.diagnostic()).show(ui)
            {
                self.compare_model = Some(!self.diagnostic());
            }
        });
        if let Some(mode) = mode {
            self.go_to(MODES[mode].2);
        }
        if let Some(n) = wear {
            self.wear(cx, WEARING[n].2);
        }
        if let Some(name) = sheet {
            self.sheet = Some(name);
        }
        if let Some(material) = material {
            (self.material, self.picked) = (Some(material), None);
        }
    }

    /// The texture and how to see it, with the other preview settings.
    pub(super) fn settings(&mut self, cx: &mut Cx<'_, '_>, rows: &Settings) {
        let ui = cx.ui;
        let Some(read) = self.read.as_ref().filter(|_| self.live(ui)) else { return };
        let made = &read.made;
        let Some(now) = settled(self.material, made) else { return };
        let sheets = &made[now].sheets;
        if let Some(hands) = self.hands {
            let tip = Tip::new("Model", side::TWO).key(Bound::Own("H"));
            super::parts::property(ui, "lay-hands-row", tip, "", None, |_| {
                if let Some(n) = tabs::switch(ui, "lay-hands", &side::MODELS, usize::from(!hands)) {
                    cx.app.model_view.state.show_hands(n == 0);
                }
            });
        }
        if made.len() > 1 {
            let names: Vec<&str> = made.iter().map(|m| if m.shader.is_empty() { "No material" } else { short(&m.shader) }).collect();
            let tip = Tip::new("Material", "The material whose texture is shown");
            if let Some(n) = rows.show(ui, "Material", |width| {
                Combo::new("model-lay-material", tip, names[now], width).icon(Icon::Material).choose(ui, &names, now)
            }) {
                (self.material, self.picked) = (Some(made[n].material), None);
            }
        }
        let on = WEARING.iter().position(|w| w.2 == self.ways.look).unwrap_or(0);
        let tip = Tip::new("Wearing", "How the texture is shown on the model");
        let names = wearing_words(sheets.len()).map(|(word, _)| word);
        let wears = rows.show(ui, "Wearing", |width| Combo::new("model-lay-wearing", tip, names[on], width).choose(ui, &names, on));
        if self.ways.look != Look::Own {
            rows.show(ui, "Each", |width| Self::checker_field(ui, &mut cx.app.model_view.wearing, width, false));
        }
        if sheets.len() > 1 {
            let on = place_of(sheets, self.sheet.as_deref());
            let tip = Tip::new("Sheet", "Which of the material's pictures is flat at the right").key(Bound::Own("V"));
            let names: Vec<&str> = sheets.iter().map(|s| sheet_word(&s.name)).collect();
            if let Some(n) = rows.show(ui, "Sheet", |width| Combo::new("model-lay-picture", tip, names[on], width).choose(ui, &names, on)) {
                self.sheet = Some(sheets[n].name.clone());
            }
            let none = other(sheets, on).is_none().then_some("No other of its pictures lies the same way");
            let tip = Tip::new("Compare", "Two of them at once, with a line to drag between").key(Bound::Own("Shift+V"));
            let names = ["Off", "On"];
            let on = usize::from(self.compares && none.is_none());
            if let Some(n) = rows.show(ui, "Compare", |width| {
                Combo::new("model-lay-compare", tip, names[on], width).off(none).choose(ui, &names, on)
            }) {
                self.compares = n == 1;
            }
        }
        if !self.weapon && self.shows.as_ref().is_some_and(|s| s.flat.bitmap.is_some() && s.flat.picture.is_ok()) {
            rows.show(ui, "Brighter", |width| self.brighter(cx, width));
        }
        if let Some(n) = wears {
            self.wear(cx, WEARING[n].2);
        }
    }

    /// A weapon keeps its normal view above a second, split model.
    /// On other models the comparison fills the model view itself.
    pub(super) fn split_model(&self, ui: &Ui) -> bool {
        !self.weapon && self.diagnostic() && self.live(ui) && self.shows.is_some()
    }

    fn diagnostic(&self) -> bool {
        self.compare_model.unwrap_or(self.ways.look == Look::Stretch)
    }

    pub(super) fn shows_checker(&self) -> bool {
        self.ways.look != Look::Own
    }

    fn checker_field(ui: &Ui, wearing: &mut Wearing, width: f32, bar: bool) {
        let words = ["8", "16", "32", "64"];
        let on = Wearing::SQUARE_SIZES.iter().position(|&n| n == wearing.each()).unwrap_or(2);
        let tip = Tip::new("Each", "Dots to a square. [ and ] make the squares smaller or larger");
        let id = if bar { "model-lay-each-bar" } else { "model-lay-each" };
        let field = Combo::new(id, tip, words[on], width);
        let field = if bar { field.bar() } else { field };
        if let Some(n) = field.choose(ui, &words, on) {
            let _ = wearing.set_each(Wearing::SQUARE_SIZES[n]);
        }
    }

    fn wear(&mut self, cx: &mut Cx<'_, '_>, look: Look) {
        if self.ways.look != look {
            self.compare_model = None;
        }
        self.ways.look = look;
        cx.app.model_view.wearing.look = look;
    }

    /// How wide [`Lay::ends`] is.
    pub(super) fn ends_width() -> f32 {
        size::TOOL * 3.0 + bar::next_width() * 2.0 + bar::gap_width()
    }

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
        if let Some((bitmap, _)) = self.shows.as_ref().and_then(|s| s.flat.bitmap)
            && let Some(tag) = crate::app::edit_lines::tag_ref(cx.app.shown_tags(), bitmap)
        {
            cx.actions.push(Action::Go(Dest::Key(format!("tag:{tag}"))));
        }
    }

    /// What is picked comes to the middle of the picture, where that is not
    /// all in sight.
    fn go(&mut self) {
        self.refresh();
        let Some(mark) = &self.marks[PICKED] else { return };
        let ends: Vec<[f32; 2]> = mark.lies.iter().flatten().chain(mark.round.iter().flatten()).chain(&mark.dots).copied().collect();
        if !ends.is_empty() {
            self.view.reach([0, 1].map(|i| {
                let (lo, hi) = ends.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[i]), hi.max(p[i])));
                (lo + hi) * 0.5
            }));
        }
    }

    pub(super) fn frame_selection(&mut self) -> bool {
        self.refresh();
        if self.marks[PICKED].is_none() {
            self.view.fit();
            return false;
        }
        self.frame_sheet = true;
        self.near = true;
        true
    }

    /// Draws the picture flat in its view.
    fn flat(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        let ui = cx.ui;
        let (corner, _) = area.corners();
        let room = area.size();
        self.refresh();
        if std::mem::take(&mut self.frame_sheet) && let Some(mark) = &self.marks[PICKED] {
            let mut points = mark.lies.iter().flatten().chain(mark.round.iter().flatten()).chain(&mark.dots).copied();
            if let Some(first) = points.next() {
                let ends = points.fold([first; 2], |[lo, hi], point| [
                    [0, 1].map(|i| lo[i].min(point[i])),
                    [0, 1].map(|i| hi[i].max(point[i])),
                ]);
                self.view.fit_bounds(ends, room);
            }
        }
        let picture = self.texture(cx);
        let under = self.texture_under(cx);
        let Some(shows) = &self.shows else { return };
        let laid = &shows.laid;
        let each = cx.app.model_view.wearing.each();
        let checker = (self.ways.look == Look::Checker).then(|| cx.app.bitmap_preview.checker_each(laid.size, Some(each)));
        let checker = checker.and_then(|p| cx.studio.map_list.picture(cx.gpu, "model-lay-squares", &p));
        let of = |n: usize| self.marks[n].as_ref().map_or((&[][..], &[][..]), |m| (&m.round[..], &m.lies[..]));
        let dots = [PICKED, LIT].map(|n| self.marks[n].as_ref().map_or(&[][..], |m| &m.dots[..]));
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
        let tip = Tip::new("The picture", "A press picks what the switch at the top says. Double-click for the whole piece. Shift adds to it, and a drag from beside it all picks what is in the box");
        let easel = Easel { id: "model-lay-easel", tip, picture, size: laid.size, around: false, grid: None };
        let below = under.filter(|_| self.ways.look != Look::Checker).map(|picture| Mark::Under { picture, size: laid.size.map(|v| v as f32), from: self.line });
        // What is held goes with the pointer, and is moved when it is let go.
        let held = Hold::of(&self.loose, &self.held).filter(|h| self.off.is_none() && h.moves());
        let keys = hand::Held { shift: ui.io().key_shift(), alt: ui.io().key_alt() };
        let (ways, drag, mode) = (self.ways, self.drag, self.mode);
        let from = self.boxed.filter(|(_, out)| *out).map(|(from, _)| from);
        let mut grab = self.grab.take().filter(|_| held.is_some());
        let (done, back) = grab.as_mut().map_or((false, false), |g| g.keys(ui));
        let grabbed = grab.is_some();
        let (moved, boxed) = (OnceCell::new(), OnceCell::new());
        let pinned: Vec<[f32; 2]> = laid.pinned().iter().map(|p| laid.points().at[*p as usize]).collect();
        // Every point there is, to see what can be picked.
        let points = (mode == Mode::Point).then(|| Mark::Dots { at: &laid.points().at, ink: t::MESH_EDGE, picked: false });
        let lit_dots = |picked| [Mark::Dots { at: picked, ink: t::MARK, picked: true }, Mark::Dots { at: dots[1], ink: t::KEYFRAME, picked: true }];
        let hit = crate::ui::uv::sheet(ui, room, &mut self.view, easel, &pinned, |hit| {
            let mut marks: Vec<Mark<'_>> = below.into_iter().collect();
            if let Some(held) = held {
                let map = match &mut grab {
                    Some(g) => {
                        g.follow(hit.at, keys.shift);
                        g.map(held.ends())
                    }
                    None => drag.map_or(Map::NONE, |d| d.map(held.ends(), hit.at, keys)),
                };
                let moved: &Moved = moved.get_or_init(|| held.moved(picked, &map));
                let goes = grabbed || drag.is_some();
                let lies = if goes { Unwrapped { picked: &moved.round, picked_faces: &moved.faces, shares: &[], shares_round: &[], ..lies } } else { lies };
                marks.extend(lies.marks(&ways).into_iter().chain(points));
                marks.extend(lit_dots(if goes { &moved.dots[..] } else { dots[0] }));
                marks.push(Mark::Wires { lines: &moved.sides, ink: t::MARK });
                marks.extend(moved.handles.iter().map(|at| Mark::Corner { at: *at, held: false }));
            } else {
                marks.extend(lies.marks(&ways).into_iter().chain(points).chain(lit_dots(dots[0])));
            }
            if let Some((lines, _, _)) = &self.plan {
                marks.push(Mark::Rim { lines, ink: t::KEYFRAME, dashed: true });
            }
            if let Some(from) = from {
                let boxed: &Boxed = boxed.get_or_init(|| Boxed::new(from, hit.at));
                marks.push(Mark::Wash { faces: &boxed.faces, ink: t::MESH_UNDER });
                marks.push(Mark::Rim { lines: &boxed.sides, ink: t::KEYFRAME, dashed: true });
            }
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
        let there = if hit.touch.hovered { Under::on_picture(laid, mode, hit.at, hit.lies.zoom) } else { Under::default() };
        let first = there.first(laid, mode);
        self.next_face = there.faces.first().copied().or(self.next_face);
        if hit.touch.hovered && !hit.touch.held && !there.faces.is_empty() {
            self.say_piece(ui);
        }
        let on = match (self.picked, held) {
            (Some(What::Several(_)), _) => shows.several.has(&there),
            (_, Some(Hold::Pieces(h))) => there.faces.iter().any(|n| h.parts.iter().any(|p| p.faces.contains(n))),
            _ => false,
        };
        let fine = matches!(mode, Mode::Point | Mode::Edge);
        let grip = held.and_then(|h| hand::grip_of(h, &hit.lies, hit.at, on, first.is_some(), fine));
        let free = !hit.moving && !on_line && !self.line_held && !was_held && !grabbed;
        if hit.touch.pressed && free {
            // What is not picked is taken up by a drag, and with Shift the
            // drag goes round some more.
            let lifts = first.filter(|_| grip.is_none() && !keys.shift && self.off.is_none());
            let takes = grip.or(lifts.map(|_| Grip::Move));
            self.press = takes.map(|grip| Press { drag: Drag { grip, from: hit.at }, lifts });
            self.boxed = takes.is_none().then_some((hit.at, false));
        }
        let mut lifted = None;
        if hit.touch.held && ui.is_mouse_dragging(MouseButton::Left) {
            if let Some(press) = self.press.take() {
                (lifted, self.drag) = (press.lifts, Some(press.drag));
            }
            if let Some((_, out)) = &mut self.boxed {
                *out = true;
            }
        }
        let mut asked = None;
        let said = grab.as_ref().zip(held).map(|(g, h)| g.words(h.ends()));
        let said = said.or(self.plan.as_ref().map(|(_, what, _)| ("Even out".to_owned(), what.clone())));
        if let (Some(g), Some(held)) = (grab, held) {
            let map = g.map(held.ends());
            if done && !back {
                asked = (map != Map::NONE).then_some(WrapOp::By(map));
            } else if !back {
                self.grab = Some(g);
            }
        }
        let dragged = self.drag.is_some() || self.boxed.is_some_and(|(_, out)| out) || self.spent;
        let mut round = None;
        if !hit.touch.held {
            (self.press, self.spent) = (None, false);
            round = self.boxed.take().filter(|(_, out)| *out).map(|(from, _)| Boxed::new(from, hit.at).ends);
            if let (Some(drag), Some(held)) = (self.drag.take(), held) {
                let map = drag.map(held.ends(), hit.at, keys);
                asked = (map != Map::NONE).then_some(WrapOp::By(map)).or(asked);
            }
        }
        let mut pressed = false;
        if hit.touch.hovered && free && !dragged && !matches!(grip, Some(Grip::Size(_) | Grip::Turn)) {
            // What is picked stays what is lit there.
            self.next = self.alone().filter(|w| there.has(*w, laid)).or(first).or(self.next);
            pressed = hit.touch.clicked;
        }
        if let Some((name, _)) = shows.under.as_ref().filter(|_| below.is_some()) {
            over.level(ui, self.line, sheet_word(name), on_line || self.line_held);
        }
        let texel = (!self.weapon && hit.touch.hovered && hit.at.iter().zip(laid.size).all(|(at, dim)| *at >= 0.0 && *at < dim as f32)).then(|| hit.at.map(|p| p.floor() as u32));
        if let Some(what) = lifted {
            self.pick(Some(what), false);
        } else if let Some(ends) = round {
            self.pick_in(ends, keys.shift);
        } else if pressed {
            self.take(&there, keys.shift);
        }
        self.chips(cx, area, &over, said);
        if let Some([u, v]) = texel {
            let words = format!("{u}, {v}   {:.0}%", hit.lies.zoom * 100.0);
            let width = ui.calc_text_size(&words)[0].ceil() + 2.0 * space::WORD;
            let chip = area.inset(Stick::BottomRight, [width, size::CHIP], Pad::all(space::WORD));
            if chip.width() >= width && chip.height() >= size::CHIP {
                chip.overlay(ui, |chip| over.chip(ui, chip.corners().0, &words, t::DIM));
            }
        }
        if let Some(op) = asked {
            self.change(cx, op);
        }
    }

    /// What the picture is, or what is `said` of a move under way, and how
    /// bright it is shown.
    fn chips(&self, cx: &mut Cx<'_, '_>, area: Area, over: &Over, said: Option<(String, String)>) {
        let ui = cx.ui;
        let Some(shows) = &self.shows else { return };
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
        if !self.weapon || shows.flat.picture.is_err() {
            return;
        }
        self.bright_chip(cx, area);
    }

    /// The screen-only slider floats at the foot of the weapon sheet.
    fn bright_chip(&self, cx: &mut Cx<'_, '_>, area: Area) {
        let ui = cx.ui;
        let (name, note) = ("Brighter", "on screen only");
        let [name_w, note_w] = [name, note].map(|text| ui.calc_text_size(text)[0].ceil());
        let gap = space::word();
        let slider = size::VALUE_ROW_NUMBER;
        let inner = area.pad(Pad::all(space::edge()));
        let pad = Pad { right: space::FIELD, ..Pad::sides(gap, 0.0) };
        let bare = pad.left + pad.right;
        let labelled = bare + size::ICON + name_w + 2.0 * gap;
        let full = labelled + slider + gap + note_w;
        let has_note = inner.width() >= full;
        let has_label = inner.width() >= labelled + size::VALUE_ROW_BAR;
        let width = if has_note { full } else if has_label { labelled + slider } else { bare + slider };
        inner.stick(Stick::BottomLeft, [width, size::CHIP]).overlay_controls(ui, "##model-lay-brighter", |chip| {
            bar::glass(ui, chip.size());
            let mut row = Dock::new(ui, Area::here(ui, chip.size()).pad(pad));
            row.gap(gap);
            if has_label {
                row.cut(Edge::Left, Len::Is(size::ICON))
                    .stick(Stick::Left, [size::ICON, size::ICON])
                    .draw(ui, |icon| icon::draw(ui, Icon::Light, icon.corners().0));
                row.cut(Edge::Left, Len::Is(name_w))
                    .stick(Stick::Left, [name_w, ui.text_line_height()])
                    .draw(ui, |_| words::coloured(ui, t::TEXT, name));
            }
            if has_note {
                row.cut(Edge::Right, Len::Is(note_w))
                    .stick(Stick::Left, [note_w, ui.text_line_height()])
                    .draw(ui, |_| words::coloured(ui, t::DIM, note));
            }
            row.rest().stick(Stick::Left, [slider, size::field()])
                .draw(ui, |field| self.brighter(cx, field.width()));
        });
    }

    fn brighter(&self, cx: &mut Cx<'_, '_>, width: f32) {
        let Some(shows) = &self.shows else { return };
        let usual = shows.flat.usual;
        let wearing = &mut cx.app.model_view.wearing.bright;
        let mut by = wearing.unwrap_or(usual);
        let tip = Tip::new("Brighter", "Lifts a dark picture on screen. It is never saved. Twice gives what it starts with");
        let slider = Slider { id: "model-lay-bright", tip, width, ends: [1.0, bright::MOST], decimals: 1, unit: "×", usual, off: None };
        if slider.show(cx.ui, &mut by) {
            let by = (by * 10.0).round() / 10.0;
            *wearing = (by != usual).then_some(by);
        }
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
        if self.shows_checker() && !back {
            let step = i32::from(ui.is_key_pressed(Key::RightBracket)) - i32::from(ui.is_key_pressed(Key::LeftBracket));
            if step != 0 {
                let wearing = &mut cx.app.model_view.wearing;
                let on = Wearing::SQUARE_SIZES.iter().position(|&n| n == wearing.each()).unwrap_or(2);
                let to = on.saturating_add_signed(step as isize).min(Wearing::SQUARE_SIZES.len() - 1);
                let _ = wearing.set_each(Wearing::SQUARE_SIZES[to]);
            }
        }
        if ui.is_key_pressed(Key::V) {
            self.turn_over(back);
        }
        if ui.is_key_pressed_with_repeat(Key::H, false)
            && let Some(hands) = self.hands
        {
            cx.app.model_view.state.show_hands(!hands);
        }
        for (_, _, mode, key) in MODES {
            if ui.is_key_pressed_with_repeat(key, false) {
                self.go_to(mode);
            }
        }
        if ui.is_key_pressed(Key::Escape) {
            self.press = None;
            if self.plan.take().is_some() || self.offer.take().is_some() {
                // It is all left as it was, what is picked too.
            } else if self.drag.take().is_some() || self.boxed.take().is_some() {
                self.spent = true;
            } else {
                self.picked = None;
            }
        }
        if ui.is_key_pressed_with_repeat(Key::C, false) {
            self.change(cx, if back { WrapOp::Join } else { WrapOp::Cut });
        }
        if back && ui.is_key_pressed_with_repeat(Key::P, false) {
            self.change(cx, WrapOp::Pin);
        }
        if (self.plan.is_some() || self.offer.is_some()) && [Key::Enter, Key::KeypadEnter].iter().any(|k| ui.is_key_pressed_with_repeat(*k, false)) {
            if self.plan.is_some() {
                self.change(cx, WrapOp::Even(self.sharp));
            } else {
                self.pack_on_its_own(cx);
            }
        }
        if back && ui.is_key_pressed_with_repeat(Key::E, false) {
            self.change_wrap(cx, WrapOp::Even(self.sharp), true);
        }
        for (key, op) in [(Key::U, cx.app.model_view.wearing.flat()), (Key::P, WrapOp::Pack), (Key::E, WrapOp::Even(self.sharp))] {
            if ui.is_key_pressed(key) && !back {
                self.change(cx, op);
            }
        }
        for (key, kind) in run::KEYS {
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
            let piece = survey.rows[n].piece;
            self.pick(Some(What::Piece(piece)), false);
            self.to_card = true;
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
    fn the_bar_has_colour_bumps_and_glow_whatever_else_a_material_has() {
        let sheets = ["Base map", "Detail map", "Self-illumination map", "Bump map", "Second detail map"].map(sheet);
        assert_eq!(on_bar(&sheets), [0, 3, 2]);
        assert_eq!(on_bar(&sheets[..2]), [0]);
        assert!(on_bar(&[]).is_empty());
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
