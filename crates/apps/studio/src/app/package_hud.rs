//! A HUD a package draws over the game's, in front on the HUD and menu
//! screen (docs/apps/studio/design/hud-ui.md, "A package's HUD"): its file
//! read and drawn again as it changes, the piece picked, and its edits.
//!
//! An edit writes the file at once, as every source of a package is
//! written (docs/apps/studio/benches.md, "One shape"), and Undo puts back
//! the text it had. A file changed by anything else starts its steps again,
//! so Undo never takes away what somebody else wrote.
//!
//! Its pieces are a list, as a block of a tag is one: one of them is always
//! picked, more can be, and what is done to pieces is done to them all.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
#[cfg(feature = "native")]
use std::time::{Duration, Instant, SystemTime};

use hud_edit::place::Frame;
use hud_edit::render::{Canvas, Picture, Placed};
use hud_edit::shapes::{Sheet, Window};
use hud_edit::{Mode, WidgetKey, WidgetKind, checks};
use hud_kit::layout::Profile;
use hud_kit::model::{Anchor, Art, Element, Font, Hud, HudRef, Justify, Kind, Origin};
use hud_kit::parts::{At, Use};
use hud_kit::{data, pieces, views};
use serde_json::{Value as Json, json};

use super::pieces::{Check, Front, Piece, SIZE, Sort, of_finding};
use super::{App, hud_kit as kit, shapes};

pub mod parts;

/// The layouts a HUD can be placed by, as the files name them.
pub const LAYOUTS: [&str; 3] = ["halo1", "halo2", "halo3"];
/// The fields that place a piece in each shape of the screen.
pub const PLACES: [&str; 3] = ["at.full", "at.half", "at.quarter"];
/// The corners as the file names them, by their number.
const ANCHORS: [(Anchor, &str); 5] = [
    (Anchor::TopRight, "top-right"),
    (Anchor::TopLeft, "top-left"),
    (Anchor::BottomLeft, "bottom-left"),
    (Anchor::BottomRight, "bottom-right"),
    (Anchor::Centre, "centre"),
];
/// Steps kept for a HUD.
const STEPS: usize = 200;
/// How long a file that could not be found is left before another look.
#[cfg(feature = "native")]
const AGAIN: Duration = Duration::from_secs(1);
/// Why the one that puts several together can't be changed.
const TOGETHER: &str = "It puts several HUDs together and has no file of its own";
const GAME_PLACES: &str = "The game places it where it places its own";
const NOT_IN_SHAPE: &str = "It is not drawn in this shape of the screen";

/// What a new piece is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NewPiece {
    /// One that copies nothing of the game's, by its name in [`kit::PLAIN`].
    Plain(&'static str),
    /// A picture (or a bar, `meter`) like `widget` of the game's HUD `hud`,
    /// the player's when that is empty.
    Like { hud: String, widget: String, meter: bool },
}

/// What is done to the HUD in front.
#[derive(Clone, Debug, PartialEq)]
pub enum PackageHudAction {
    Pick(Option<String>),
    /// Picks all of `all`, with the values of `on` shown.
    PickAll { on: String, all: Vec<String> },
    /// Copies the pieces, to be pasted in this HUD or another.
    Copy(Vec<String>),
    /// Puts what was copied before piece number `.0`.
    Paste(usize),
    /// Copies the pieces in place, after the last of them.
    Duplicate(Vec<String>),
    Delete(Vec<String>),
    /// Puts the pieces, or copies of them, before piece number `at`.
    Move { pieces: Vec<String>, at: usize, copies: bool },
    /// Makes a piece before piece number `.0`.
    Add(usize, NewPiece),
    /// Puts part `part` of the kit over the rest.
    AddPart { part: String, at: Option<At> },
    /// Moves the part a piece is of, in the shape of the screen shown. Steps
    /// with the same number are one.
    MovePart { piece: String, by: (i16, i16), run: Option<u64> },
    /// Puts every piece of the part a piece is of where the part has it.
    Straighten(String),
    /// Makes a part of the kit of the pieces `ids`, in place of the one of
    /// its name.
    MakePart { ids: Vec<String>, part: String, words: String, does: String },
    /// Sets fields of a piece as one step. Steps with the same number are
    /// one.
    Set { piece: String, fields: Vec<(String, Json)>, run: Option<u64> },
    /// Puts a piece back as it was when the HUD was first opened.
    PutBack(String),
    /// One of [`LAYOUTS`].
    Layout(usize),
    State(String),
}

/// A file as it was last read.
#[cfg(feature = "native")]
type Stamp = Option<(u64, Option<SystemTime>)>;

#[cfg(feature = "native")]
fn stamp(path: &Path) -> Stamp {
    std::fs::metadata(path).ok().map(|m| (m.len(), m.modified().ok()))
}

/// The HUD of a file.
#[derive(Clone)]
pub struct Read {
    pub hud: Hud,
    whys: Vec<(String, String)>,
    /// Where it is not as the pieces of the game it copies.
    departs: Vec<kit::Departure>,
    pub states: Vec<String>,
    fed: kit::Fed,
}

impl Read {
    fn of(text: &str) -> Result<Self, String> {
        let hud = data::parse(text).map_err(|e| e.to_string())?;
        Ok(Self { whys: data::whys(text), departs: kit::departed(&hud), states: kit::state_names(&hud), fed: kit::fed(&hud), hud })
    }

    fn built_in(hud: Hud) -> Self {
        Self { whys: Vec::new(), departs: Vec::new(), states: kit::state_names(&hud), fed: kit::Fed::default(), hud }
    }

    /// No moment the package names gives it a value, so the game shows it
    /// only once the package's code does.
    pub fn waits(&self, piece: &str) -> bool {
        self.fed.waits.iter().any(|id| id == piece)
    }

    pub fn why(&self, piece: &str) -> Option<&str> {
        self.whys.iter().find(|(id, _)| id == piece).map(|(_, why)| why.as_str())
    }
}

struct Open {
    name: String,
    /// The one put together from others has no file.
    path: Option<PathBuf>,
    #[cfg(feature = "native")]
    stamp: Stamp,
    text: String,
    read: Result<Read, String>,
    /// The parts of the kit it has.
    uses: Vec<Use>,
    /// A new number each time the text is another.
    rev: u64,
    #[cfg(feature = "native")]
    looked: Instant,
}

impl Open {
    /// The file is as it was read.
    #[cfg(feature = "native")]
    fn same(&self) -> bool {
        match &self.path {
            Some(path) => self.stamp.is_some() && stamp(path) == self.stamp,
            None => self.read.is_ok() || self.looked.elapsed() < AGAIN,
        }
    }

    /// Nothing but this page writes the files it keeps.
    #[cfg(not(feature = "native"))]
    fn same(&self) -> bool {
        true
    }
}

/// What a drawing is of.
#[derive(Clone, PartialEq)]
struct Asked {
    name: String,
    rev: u64,
    layout: usize,
    state: String,
    mode: Mode,
    fonts: bool,
    /// Its pieces say which parts they are of.
    parts: u64,
}

/// The HUD drawn.
pub struct Drawn {
    pub rev: u64,
    pub shot: hud_kit::preview::Shot,
    /// It as the layout places it.
    placed: Hud,
}

type Shown = Option<(Asked, Result<Drawn, String>)>;

struct Step {
    from: String,
    to: String,
    run: Option<u64>,
    /// What it is called, when that is not what its text changed.
    called: Option<String>,
    /// The files it changed with this one.
    #[cfg(feature = "native")]
    with: Vec<Along>,
}

/// A file a step changes with its HUD. No text is no file.
#[cfg(feature = "native")]
#[derive(Clone)]
struct Along {
    path: PathBuf,
    from: Option<String>,
    to: Option<String>,
}

#[cfg(feature = "native")]
impl Along {
    fn put(&self, on: bool) -> std::io::Result<()> {
        let Some(text) = (if on { &self.to } else { &self.from }) else { return std::fs::remove_file(&self.path) };
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        kit::write(&self.path, text)
    }

    /// Changes all of them, or back with `on` off, or none of them.
    fn go(all: &[Self], on: bool) -> Result<(), String> {
        let as_it_was = |a: &&Self| std::fs::read_to_string(&a.path).ok() == *(if on { &a.from } else { &a.to });
        if let Some(a) = all.iter().find(|a| !as_it_was(a)) {
            return Err(format!("{} was changed since by something else", a.path.display()));
        }
        for (n, a) in all.iter().enumerate() {
            if let Err(e) = a.put(on) {
                let back: Vec<String> = all[..n].iter().filter_map(|b| b.put(!on).err().map(|e| format!("{}: {e}", b.path.display()))).collect();
                let more = if back.is_empty() { String::new() } else { format!(". Not put back: {}", back.join(", ")) };
                return Err(format!("{}: {e}{more}", a.path.display()));
            }
        }
        Ok(())
    }
}

struct History {
    /// It as it was when it was first opened.
    first: Read,
    /// The text it is known to have.
    now: String,
    past: Vec<Step>,
    future: Vec<Step>,
}

impl History {
    fn new(text: &str, first: Read) -> Self {
        Self { first, now: text.to_owned(), past: Vec::new(), future: Vec::new() }
    }

    /// `to` was written. A step with the number of the last one joins it.
    fn add(&mut self, to: &str, run: Option<u64>) {
        let from = std::mem::replace(&mut self.now, to.to_owned());
        self.future.clear();
        match self.past.last_mut().filter(|last| run.is_some() && last.run == run) {
            Some(last) => last.to = to.to_owned(),
            None => self.past.push(Step {
                from,
                to: to.to_owned(),
                run,
                called: None,
                #[cfg(feature = "native")]
                with: Vec::new(),
            }),
        }
        let over = self.past.len().saturating_sub(STEPS);
        self.past.drain(..over);
    }
}

/// The HUDs of packages that were opened, and the one in front.
pub struct PackageHuds {
    open: Option<Open>,
    /// The piece whose values show, and the others picked with it.
    picked: Option<String>,
    more: BTreeSet<String>,
    /// The pieces copied, as their files have them.
    copied: Vec<String>,
    /// One of [`LAYOUTS`].
    pub layout: usize,
    pub state: String,
    shown: Shown,
    before: Shown,
    histories: BTreeMap<String, History>,
    count: u64,
    library: parts::Library,
}

impl Default for PackageHuds {
    fn default() -> Self {
        Self {
            open: None,
            picked: None,
            more: BTreeSet::new(),
            copied: Vec::new(),
            layout: 1,
            state: String::new(),
            shown: None,
            before: None,
            histories: BTreeMap::new(),
            count: 0,
            library: parts::Library::default(),
        }
    }
}

impl PackageHuds {
    pub fn read(&self, name: &str) -> Option<&Read> {
        self.open.as_ref().filter(|o| o.name == name)?.read.as_ref().ok()
    }

    pub fn path(&self) -> Option<&Path> {
        self.open.as_ref()?.path.as_deref()
    }

    pub fn piece(&self, name: &str, piece: &str) -> Option<&Element> {
        self.read(name)?.hud.element(piece)
    }

    /// The piece whose values show: the first until another is picked.
    pub fn on(&self) -> Option<&'static str> {
        let hud = &self.open.as_ref()?.read.as_ref().ok()?.hud;
        let on = self.picked.as_deref().and_then(|id| hud.element(id));
        on.or(hud.elements.first()).map(|e| e.id)
    }

    /// Every piece picked, in the order of the file.
    pub fn all(&self) -> Vec<String> {
        let Some(Ok(read)) = self.open.as_ref().map(|o| &o.read) else { return Vec::new() };
        let on = self.on();
        read.hud.elements.iter().filter(|e| Some(e.id) == on || self.more.contains(e.id)).map(|e| e.id.to_owned()).collect()
    }

    fn pick(&mut self, on: Option<String>, all: impl IntoIterator<Item = String>) {
        self.picked = on;
        self.more = all.into_iter().collect();
    }

    /// How many pieces are copied.
    pub fn copied(&self) -> usize {
        self.copied.len()
    }

    /// The pieces that are in `to` and not in `from` are picked.
    fn pick_new(&mut self, from: &Hud, to: &Hud) {
        let new: Vec<String> = to.elements.iter().filter(|e| from.element(e.id).is_none()).map(|e| e.id.to_owned()).collect();
        if let Some(on) = new.first().cloned() {
            self.pick(Some(on), new);
        }
    }

    /// Lets go of the one that is open, whose file may be another now.
    #[cfg(not(feature = "native"))]
    pub(super) fn forget(&mut self) {
        self.open = None;
    }

    /// What the last call of [`App::package_draw`] drew.
    pub fn drawn(&self, before: bool) -> Option<Result<&Drawn, &str>> {
        let shown = if before { &self.before } else { &self.shown };
        shown.as_ref().map(|(_, drawn)| drawn.as_ref().map_err(String::as_str))
    }

    /// The HUD as it was when it was first opened.
    fn first(&self, name: &str) -> Option<&Read> {
        self.histories.get(name).map(|h| &h.first)
    }

    pub fn can(&self, name: &str) -> (bool, bool) {
        self.histories.get(name).map_or((false, false), |h| (!h.past.is_empty(), !h.future.is_empty()))
    }

    /// What each step of HUD `name` did, the next one first and at most
    /// `most`: its own name, or `did` of the file before and after it.
    pub fn steps(&self, name: &str, undo: bool, most: usize, did: impl Fn(&str, &str) -> String) -> Vec<String> {
        let stack = self.histories.get(name).map(|h| if undo { &h.past } else { &h.future });
        let steps = stack.into_iter().flat_map(|s| s.iter().rev()).take(most);
        steps.map(|s| s.called.clone().unwrap_or_else(|| did(&s.from, &s.to))).collect()
    }

    fn hold(&mut self, name: &str, path: Option<PathBuf>, text: String, read: Result<Read, String>) {
        self.count += 1;
        let uses = read.as_ref().map(|r| hud_kit::parts::uses(&r.hud, &self.library.all)).unwrap_or_default();
        self.open = Some(Open {
            name: name.to_owned(),
            #[cfg(feature = "native")]
            stamp: path.as_deref().and_then(stamp),
            path,
            text,
            read,
            uses,
            rev: self.count,
            #[cfg(feature = "native")]
            looked: Instant::now(),
        });
        let states = self.read(name).map(|r| r.states.clone()).unwrap_or_default();
        if !states.contains(&self.state) {
            self.state = states.into_iter().next().unwrap_or_default();
        }
    }
}

/// What the origin of a piece's place is in a shape of the screen.
fn origin(e: &Element, mode: Mode) -> Origin {
    if mode == Mode::Full { e.at.origin } else { e.at.split_origin.unwrap_or(e.at.origin) }
}

fn sort_of(kind: &Kind) -> Sort {
    match kind {
        Kind::Text { .. } => Sort::Text,
        Kind::Navpoint { .. } | Kind::WorldMark { .. } => Sort::Mark,
        k if k.is_lines() => Sort::Message,
        _ => Sort::Picture,
    }
}

fn anchor_name(a: Anchor) -> &'static str {
    ANCHORS.iter().find(|(at, _)| *at == a).map_or("top-left", |(_, name)| name)
}

/// A field of a piece as the file has it, `null` where it has none.
pub fn field(e: &Element, why: Option<&str>, name: &str) -> Json {
    let place = |at: Option<(i16, i16)>| at.map_or(Json::Null, |(x, y)| json!([x, y]));
    match name {
        "at.anchor" => json!(anchor_name(e.at.anchor)),
        "at.full" => place(Some(e.at.full)),
        "at.half" => place(e.at.half),
        "at.quarter" => place(e.at.quarter),
        // As it is typed, not as a float is kept.
        "at.registration" => json!(e.at.registration.map(|v| (f64::from(v) * 1000.0).round() / 1000.0)),
        "longest" => json!(e.kind.longest()),
        "font" => match e.kind {
            Kind::Text { font: Font::Hud, .. } => json!("hud"),
            Kind::Text { font: Font::Lcd, .. } => json!("lcd"),
            _ => Json::Null,
        },
        "justify" => match e.kind {
            Kind::Text { justify: Justify::Start, .. } => json!("start"),
            Kind::Text { justify: Justify::Centre, .. } => json!("centre"),
            Kind::Text { justify: Justify::End, .. } => json!("end"),
            _ => Json::Null,
        },
        "art.name" => match e.kind.art() {
            Some(Art::Widget { name, .. }) => json!(name),
            _ => Json::Null,
        },
        "why" => json!(why),
        _ => Json::Null,
    }
}

/// Every field [`field`] knows: what putting a piece back sets.
const FIELDS: [&str; 10] = ["at.anchor", "at.full", "at.half", "at.quarter", "at.registration", "longest", "font", "justify", "art.name", "why"];

/// What an art is, in words.
pub fn art_words(art: &Art) -> String {
    match art {
        Art::StripMeter => "The game's bar".into(),
        Art::StripMeterEnd(_) => "The end of the game's bar".into(),
        Art::WaypointArrow => "The game's waypoint arrow".into(),
        Art::NavpointArrow => "The arrow over a place of the game".into(),
        Art::GrenadePill(_) => "A part of the grenade count's plate".into(),
        Art::Widget { hud: HudRef::Player, name } => format!("{name} of the player's HUD"),
        Art::Widget { hud: HudRef::Named(hud), name } => format!("{name} of {hud}"),
    }
}

/// What `job` finds of the pieces of `shot` that have a fixed place, as it
/// reads widgets. Each is named by its number among them.
fn found_in(shot: &hud_kit::preview::Shot, job: impl FnOnce(&Picture) -> Vec<checks::Finding>) -> Vec<Check> {
    let placed = shot.elements.iter().enumerate().filter(|(_, d)| !d.channel && !d.projected).map(|(index, d)| Placed {
        hud: 0,
        key: WidgetKey { kind: if d.text.is_some() { WidgetKind::Text } else { WidgetKind::Bitmap }, index },
        name: d.id.to_owned(),
        held: d.held,
        point: None,
        rect: d.rect,
        shown: d.shown,
        drawn: d.drawn,
        text: d.text.clone(),
        cover: d.cover.clone(),
        notes: Vec::new(),
    });
    // The checks read where the pieces are, not the pixels.
    let canvas = Canvas { width: 0, height: 0, rgba: Vec::new() };
    let picture = Picture { canvas, placed: placed.collect(), frame: shot.frame, fonts_found: true };
    let named = |_: usize, key: WidgetKey| shot.elements.get(key.index).map(|d| d.id.to_owned());
    job(&picture).iter().map(|f| of_finding(f, &named)).collect()
}

/// A departure from the piece it copies, in words.
fn departed(d: &kit::Departure) -> String {
    let what = if d.field == "at.anchor" { "It is held to" } else { "The point it hangs by is" };
    format!("{what} {}, and the piece it copies has {}", d.kit, d.template)
}

/// The fields that hold `e` to corner `to` and leave it where it is.
/// Nothing when no corner places it.
pub fn held_to(e: &Element, to: usize) -> Option<Vec<(String, Json)>> {
    let (_, name) = ANCHORS.get(to)?;
    if e.kind.is_channel() || Mode::ALL.iter().any(|m| origin(e, *m) != Origin::Anchor) {
        return None;
    }
    let mut out = vec![("at.anchor".to_owned(), json!(name))];
    for (mode, field) in Mode::ALL.into_iter().zip(PLACES) {
        let Some((x, y)) = e.at.offset(mode) else { continue };
        let frame = Frame::for_mode(mode);
        let from = frame.anchor_point(e.at.anchor as u16)?;
        let at = frame.anchor_point(to as u16)?;
        let on = |v: i16, i: usize| i64::from(v) + (from[i] - at[i]).round() as i64;
        out.push((field.to_owned(), json!([on(x, 0), on(y, 1)])));
    }
    Some(out)
}

impl App {
    /// Has the HUD `name` in hand as its file is now.
    pub fn package_follow(&mut self, name: &str) -> Result<(), String> {
        self.hud_parts_look();
        if let Some(open) = self.package_huds.open.as_ref().filter(|o| o.name == name) {
            if open.same() {
                return open.read.as_ref().map(drop).map_err(Clone::clone);
            }
        } else {
            self.package_huds.pick(None, []);
        }
        if name == views::superbounce_all::NAME {
            use hud_kit::Describe;
            let read = Read::built_in(views::superbounce_all::All.hud());
            self.package_huds.hold(name, None, String::new(), Ok(read));
            return Ok(());
        }
        let (path, text, read) = match kit::found(self, name) {
            Ok((_, path, text)) => {
                let read = Read::of(&text);
                (Some(path), text, read)
            }
            Err(why) => (None, String::new(), Err(why)),
        };
        if let Ok(read) = &read {
            let huds = &mut self.package_huds;
            let history = huds.histories.entry(name.to_owned()).or_insert_with(|| History::new(&text, read.clone()));
            if history.now != text {
                // Somebody else wrote it.
                (history.past, history.future) = (Vec::new(), Vec::new());
                history.now = text.clone();
            }
        }
        let said = read.as_ref().map(drop).map_err(Clone::clone);
        self.package_huds.hold(name, path, text, read);
        said
    }

    /// The shape of the screen `name` is drawn in: the one put together
    /// from others has one.
    pub fn package_mode(&self, name: &str) -> Mode {
        if name == views::superbounce_all::NAME { Mode::Full } else { self.hud.state.mode }
    }

    /// Draws `name`, or as it was when it was first opened, unless it is
    /// drawn already. The number of the drawing.
    pub fn package_draw(&mut self, name: &str, before: bool) -> Option<u64> {
        self.package_follow(name).ok()?;
        let huds = &self.package_huds;
        let open = huds.open.as_ref()?;
        let asked = Asked {
            name: name.to_owned(),
            rev: if before { 0 } else { open.rev },
            layout: huds.layout.min(LAYOUTS.len() - 1),
            state: huds.state.clone(),
            mode: self.package_mode(name),
            fonts: self.kit_fonts(),
            parts: huds.parts_rev(),
        };
        let kept = if before { &huds.before } else { &huds.shown };
        let fresh = kept.as_ref().is_some_and(|(of, _)| *of == asked);
        if !fresh {
            let first = before.then(|| huds.first(name)).flatten();
            let read = first.or(open.read.as_ref().ok())?;
            let state = (!asked.state.is_empty()).then_some(asked.state.as_str());
            let drawing = Profile::named(LAYOUTS[asked.layout])
                .ok_or_else(|| "There is no such layout".to_owned())
                .and_then(|profile| kit::shoot(self, &read.hud, profile, asked.mode, state).map_err(kit::Why::words));
            let huds = &mut self.package_huds;
            huds.count += 1;
            let rev = huds.count;
            let drawn = drawing.map(|d| Drawn { rev, shot: d.shot, placed: d.hud });
            *(if before { &mut huds.before } else { &mut huds.shown }) = Some((asked, drawn));
        }
        self.package_huds.drawn(before)?.ok().map(|d| d.rev)
    }

    /// Why `name` is not drawn.
    pub fn package_why(&self) -> Option<&str> {
        let huds = &self.package_huds;
        let read = huds.open.as_ref().and_then(|o| o.read.as_ref().err()).map(String::as_str);
        read.or_else(|| huds.drawn(false)?.err())
    }

    /// Why nothing of `name` can be changed.
    pub fn package_refusal(name: &str) -> Option<&'static str> {
        (name == views::superbounce_all::NAME).then_some(TOGETHER)
    }

    /// `name` in each of `windows` and `modes`, and its pieces in each.
    pub(super) fn package_sheet(&self, name: &str, windows: &[Window], modes: &[Mode], pinned: bool) -> Option<(Sheet, Vec<(Mode, Vec<Piece>)>)> {
        let huds = &self.package_huds;
        let read = huds.read(name)?;
        let state = (!huds.state.is_empty()).then_some(huds.state.as_str());
        let profile = Profile::named(LAYOUTS[huds.layout.min(LAYOUTS.len() - 1)])?;
        let all = kit::shoot_all(self, &read.hud, profile, modes, state).ok()?;
        let pieces = all.iter().map(|d| Some((d.shot.mode, self.pieces_in(name, &d.shot, &d.hud)?))).collect::<Option<_>>()?;
        Some((shapes::of_shots(windows, all.iter().map(|d| &d.shot), pinned), pieces))
    }

    pub(super) fn package_pieces(&self, name: &str) -> Option<Vec<Piece>> {
        let drawn = self.package_huds.drawn(false)?.ok()?;
        self.pieces_in(name, &drawn.shot, &drawn.placed)
    }

    /// The pieces of `name` as `shot` has them, which the layout puts where
    /// `placed` says.
    fn pieces_in(&self, name: &str, shot: &hud_kit::preview::Shot, placed: &Hud) -> Option<Vec<Piece>> {
        const EMPTY: f32 = 6.0;
        let huds = &self.package_huds;
        let read = huds.read(name)?;
        let first = huds.first(name);
        let mode = shot.mode;
        let piece = |d: &hud_kit::preview::Drawn| {
            let e = read.hud.element(d.id)?;
            let channel = e.kind.is_channel();
            let corner = shot.frame.anchor_point(e.at.anchor as u16).filter(|_| !channel && origin(e, mode) == Origin::Anchor);
            let offset = placed.element(d.id).and_then(|p| p.at.offset(mode));
            let held = corner.zip(offset).map(|(from, (x, y))| [from, [from[0] + f32::from(x), from[1] + f32::from(y)]]);
            let point = held.map_or([SIZE[0] * 0.5, SIZE[1] * 0.5], |[_, to]| to);
            let at = d.rect.as_ref().map_or([point[0] - EMPTY, point[1] - EMPTY, point[0] + EMPTY, point[1] + EMPTY], |r| [r.x0, r.y0, r.x1, r.y1]);
            let sort = sort_of(&e.kind);
            let stays = if channel { Some(GAME_PLACES) } else { offset.is_none().then_some(NOT_IN_SHAPE) };
            Some(Piece {
                id: e.id.to_owned(),
                name: e.id.to_owned(),
                sort,
                at: at.map(f32::round),
                drawn: d.drawn,
                changed: first.is_some_and(|f| f.hud.element(e.id) != Some(e) || f.why(e.id) != read.why(e.id)),
                stays,
                keeps: Some(if sort == Sort::Picture { "A picture is as big as its image" } else { "It is as big as its words" }),
                held,
                anchor: d.held,
                text: d.text.clone(),
                notes: read.departs.iter().filter(|x| x.element == e.id).map(departed).collect(),
                // Its first piece tells one of them from the others.
                part: huds.use_of(e.id).filter(|u| u.pieces.len() > 1).map(|u| u.pieces[0].to_owned()),
            })
        };
        Some(shot.elements.iter().filter_map(piece).collect())
    }

    /// Where a piece is not as the one it copies and nobody says why, and
    /// the pieces the package's code and the file do not both have. The rest
    /// of the kit's checks draw every state: `check.run`.
    pub(super) fn package_checks(&self, name: &str) -> Vec<Check> {
        let huds = &self.package_huds;
        let Some(read) = huds.read(name) else { return Vec::new() };
        let found = |d: &kit::Departure| Check { warning: true, kind: "departs".into(), text: format!("{}. Its file does not say why", departed(d)), pieces: vec![d.element.clone()], ..Check::default() };
        let departs = read.departs.iter().filter(|d| read.why(&d.element).is_none()).map(found);
        let note = |text: String, pieces: Vec<String>| Check { kind: "fed".into(), text, pieces, ..Check::default() };
        let waits = read.fed.waits.iter().map(|id| note(format!("{id} is drawn in the game once the package's code gives it a value"), vec![id.clone()]));
        let lost = read.fed.lost.iter().map(|id| note(format!("The package's code gives {id} a value, and no piece has that name"), Vec::new()));
        let drift = huds.uses().iter().flat_map(|u| &u.drift).map(|d| {
            let text = format!("{} is {} from where its part has it", d.piece, parts::drift_words(d));
            Check { kind: "part".into(), text, pieces: vec![d.piece.to_owned()], ..Check::default() }
        });
        let drawn = self.package_seen(checks::check);
        drawn.into_iter().chain(drift).chain(departs).chain(waits).chain(lost).collect()
    }

    /// What `job` finds of the drawing of the HUD shown, whose pieces it
    /// has as widgets.
    pub(super) fn package_seen(&self, job: impl FnOnce(&Picture) -> Vec<checks::Finding>) -> Vec<Check> {
        let shot = self.package_huds.drawn(false).and_then(Result::ok).map(|d| &d.shot);
        shot.map(|shot| found_in(shot, job)).unwrap_or_default()
    }

    /// What the checks find of the drawing of `name` in another part of a
    /// split screen.
    pub(super) fn package_checks_in(&self, name: &str, mode: Mode) -> Option<Vec<Check>> {
        let huds = &self.package_huds;
        let state = (!huds.state.is_empty()).then_some(huds.state.as_str());
        let profile = Profile::named(LAYOUTS[huds.layout.min(LAYOUTS.len() - 1)])?;
        let drawing = kit::shoot(self, &huds.read(name)?.hud, profile, mode, state).ok()?;
        Some(found_in(&drawing.shot, checks::check))
    }

    /// The fields that move `piece` by whole pixels.
    pub(super) fn package_moved(&self, name: &str, piece: &str, by: [f32; 2]) -> Option<(String, Json)> {
        let mode = self.package_mode(name);
        let (x, y) = self.package_huds.piece(name, piece)?.at.offset(mode)?;
        let on = |v: i16, by: f32| (i64::from(v) + by.round() as i64).clamp(i16::MIN.into(), i16::MAX.into());
        Some((PLACES[mode as usize].to_owned(), json!([on(x, by[0]), on(y, by[1])])))
    }

    /// A field of `piece` as it was when `name` was first opened.
    pub fn package_was(&self, name: &str, piece: &str, field_name: &str) -> Option<Json> {
        let first = self.package_huds.first(name)?;
        Some(field(first.hud.element(piece)?, first.why(piece), field_name))
    }

    pub fn package_act(&mut self, name: &str, action: PackageHudAction) -> Result<(), String> {
        self.menus.words_last &= matches!(action, PackageHudAction::Pick(_) | PackageHudAction::PickAll { .. });
        match action {
            PackageHudAction::Pick(piece) => self.package_huds.pick(piece, []),
            PackageHudAction::PickAll { on, all } => self.package_huds.pick(Some(on), all),
            PackageHudAction::Copy(ids) => self.package_huds.copied = self.package_take(name, &ids)?,
            PackageHudAction::Paste(at) => {
                let copied = self.package_huds.copied.clone();
                self.package_insert(name, Some(at), &copied).map(drop)?;
            }
            PackageHudAction::Duplicate(ids) => self.package_duplicate(name, &ids, None)?,
            PackageHudAction::Delete(ids) => self.package_delete(name, &ids)?,
            PackageHudAction::Move { pieces, at, copies: true } => self.package_duplicate(name, &pieces, Some(at))?,
            PackageHudAction::Move { pieces, at, copies: false } => self.package_move(name, &pieces, at)?,
            PackageHudAction::Add(at, what) => self.package_add(name, Some(at), &what).map(drop)?,
            PackageHudAction::AddPart { part, at } => self.package_add_part(name, &part, at)?,
            PackageHudAction::MovePart { piece, by, run } => self.package_move_part(name, &piece, by, run)?,
            PackageHudAction::Straighten(piece) => self.package_straighten(name, &piece)?,
            PackageHudAction::MakePart { ids, part, words, does } => self.package_make_part(name, &ids, &part, &words, &does)?,
            PackageHudAction::Layout(to) => self.package_huds.layout = to.min(LAYOUTS.len() - 1),
            PackageHudAction::State(to) => self.package_huds.state = to,
            PackageHudAction::Set { piece, fields, run } => self.package_put(name, &piece, &fields, run)?,
            PackageHudAction::PutBack(piece) => self.package_put_back(name, &piece)?,
        }
        Ok(())
    }

    /// Sets fields of `piece` in the file, as one step.
    pub fn package_put(&mut self, name: &str, piece: &str, fields: &[(String, Json)], run: Option<u64>) -> Result<(), String> {
        self.package_follow(name)?;
        let mut text = self.package_huds.open.as_ref().map(|o| o.text.clone()).unwrap_or_default();
        if let Some(why) = Self::package_refusal(name) {
            return Err(why.to_owned());
        }
        for (field, value) in fields {
            text = pieces::set(&text, piece, field, &value.to_string())?;
        }
        self.package_write(name, text, run)
    }

    /// Puts `piece` back as it was when `name` was first opened.
    pub fn package_put_back(&mut self, name: &str, piece: &str) -> Result<(), String> {
        self.package_follow(name)?;
        let huds = &self.package_huds;
        let (Some(first), Some(read)) = (huds.first(name), huds.read(name)) else { return Err("It could not be read".into()) };
        let (Some(was), Some(now)) = (first.hud.element(piece), read.hud.element(piece)) else {
            return Err(format!("{piece} was not in it when it was opened"));
        };
        let (old, new) = (first.why(piece), read.why(piece));
        let changed = FIELDS.into_iter().map(|f| (f, field(was, old, f), field(now, new, f))).filter(|(_, was, now)| was != now);
        let fields: Vec<_> = changed.map(|(f, was, _)| (f.to_owned(), was)).collect();
        self.package_put(name, piece, &fields, None)
    }

    /// The lines of pieces of `name`, for [`App::package_insert`].
    pub fn package_take(&mut self, name: &str, ids: &[String]) -> Result<Vec<String>, String> {
        let text = self.package_text(name)?;
        pieces::take(&text, ids)
    }

    /// The number of the piece after the last of `ids`.
    pub fn package_after(&self, name: &str, ids: &[String]) -> Option<usize> {
        let read = self.package_huds.read(name)?;
        read.hud.elements.iter().rposition(|e| ids.iter().any(|id| id == e.id)).map(|n| n + 1)
    }

    /// Puts pieces before piece number `at`, after the last when there is
    /// none, and picks them. The names they have there.
    pub fn package_insert(&mut self, name: &str, at: Option<usize>, copies: &[String]) -> Result<Vec<String>, String> {
        if copies.is_empty() {
            return Err("Nothing is copied".into());
        }
        let (text, ids) = pieces::put(&self.package_text(name)?, at.unwrap_or(usize::MAX), copies)?;
        self.package_write(name, text, None)?;
        self.package_huds.pick(ids.first().cloned(), ids.clone());
        Ok(ids)
    }

    /// Makes a piece, named after the others of its HUD.
    pub fn package_add(&mut self, name: &str, at: Option<usize>, what: &NewPiece) -> Result<String, String> {
        self.package_text(name)?;
        let first = self.package_huds.read(name).and_then(|r| r.hud.elements.first().map(|e| e.id));
        let stem = first.and_then(|id| id.split_once('.')).map_or(name, |(stem, _)| stem);
        let word = match what {
            NewPiece::Plain(word) => *word,
            NewPiece::Like { widget, .. } => widget.as_str(),
        };
        let piece = kit::piece_of(what, &format!("{stem}.{word}")).map_err(kit::Why::words)?;
        let ids = self.package_insert(name, at, &[piece])?;
        ids.into_iter().next().ok_or_else(|| "It was not made".into())
    }

    /// Takes pieces away, and picks the one that is then in their place.
    pub fn package_delete(&mut self, name: &str, ids: &[String]) -> Result<(), String> {
        let text = pieces::remove(&self.package_text(name)?, ids)?;
        let after = self.package_after(name, ids).unwrap_or(0);
        self.package_write(name, text, None)?;
        let left = self.package_huds.read(name).map_or(&[][..], |r| r.hud.elements.as_slice());
        let next = left.get(after.saturating_sub(ids.len())).or(left.last()).map(|e| e.id.to_owned());
        self.package_huds.pick(next, []);
        Ok(())
    }

    /// Puts pieces before piece number `at`, in the order they are in.
    pub fn package_move(&mut self, name: &str, ids: &[String], at: usize) -> Result<(), String> {
        let text = self.package_text(name)?;
        let elements = self.package_huds.read(name).map_or(&[][..], |r| r.hud.elements.as_slice());
        if let Some(id) = ids.iter().find(|id| !elements.iter().any(|e| e.id == **id)) {
            return Err(format!("{id} is not a piece of {name}"));
        }
        let goes = |n: usize| ids.iter().any(|id| id == elements[n].id);
        let at = at.min(elements.len());
        let mut order: Vec<usize> = (0..at).filter(|n| !goes(*n)).collect();
        order.extend((0..elements.len()).filter(|n| goes(*n)));
        order.extend((at..elements.len()).filter(|n| !goes(*n)));
        self.package_write(name, pieces::reorder(&text, &order)?, None)
    }

    /// The text of `name` as its file is now, when it can be changed.
    fn package_text(&mut self, name: &str) -> Result<String, String> {
        if let Some(why) = Self::package_refusal(name) {
            return Err(why.to_owned());
        }
        self.package_follow(name)?;
        self.package_huds.open.as_ref().map(|o| o.text.clone()).ok_or_else(|| "It is not open".into())
    }

    fn package_write(&mut self, name: &str, text: String, run: Option<u64>) -> Result<(), String> {
        let Some(open) = self.package_huds.open.as_ref() else { return Err("It is not open".into()) };
        if open.text == text {
            return Ok(());
        }
        self.package_commit(name, text, run)
    }

    /// Writes `text` as a step, though it be the same.
    fn package_commit(&mut self, name: &str, text: String, run: Option<u64>) -> Result<(), String> {
        let Some(open) = self.package_huds.open.as_ref() else { return Err("It is not open".into()) };
        let read = Read::of(&text)?;
        let path = open.path.clone().ok_or(TOGETHER)?;
        kit::write(&path, &text).map_err(|e| format!("{}: {e}", path.display()))?;
        if let Some(history) = self.package_huds.histories.get_mut(name) {
            history.add(&text, run);
        }
        self.package_huds.hold(name, Some(path), text, Ok(read));
        Ok(())
    }

    /// Takes a step back, or takes it again.
    pub fn package_step(&mut self, name: &str, undo: bool) -> Result<bool, String> {
        self.package_follow(name)?;
        let huds = &mut self.package_huds;
        let was = huds.read(name).map(|r| r.hud.clone());
        let Some(path) = huds.path().map(Path::to_path_buf) else { return Ok(false) };
        let Some(history) = huds.histories.get_mut(name) else { return Ok(false) };
        let Some(step) = (if undo { history.past.last() } else { history.future.last() }) else { return Ok(false) };
        let text = if undo { step.from.clone() } else { step.to.clone() };
        let read = Read::of(&text)?;
        #[cfg(feature = "native")]
        let with = step.with.clone();
        #[cfg(feature = "native")]
        Along::go(&with, !undo)?;
        if let Err(e) = kit::write(&path, &text) {
            #[cfg(feature = "native")]
            Along::go(&with, undo)?;
            return Err(format!("{}: {e}", path.display()));
        }
        history.now = text.clone();
        if undo {
            history.future.extend(history.past.pop());
        } else {
            history.past.extend(history.future.pop());
        }
        let now = read.hud.clone();
        huds.hold(name, Some(path), text, Ok(read));
        if let Some(was) = was {
            huds.pick_new(&was, &now);
        }
        #[cfg(feature = "native")]
        if !with.is_empty() {
            self.hud_parts_again();
        }
        Ok(true)
    }
}

#[cfg(test)]
#[path = "package_hud_tests.rs"]
mod tests;
