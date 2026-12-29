//! How a weapon is held in the headset, and its scope: the grip and the
//! sight file of each weapon in `content/vr`, edited as points on the gun
//! (docs/apps/studio/design/vr.md, "Weapons").

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use vr_grip::sight::VrSightDoc;
use vr_grip::{VrGripDoc, VrGripSupport};

use tags::object::Context;

use crate::app::in_hands::held::{self, Held};
use crate::app::App;
use crate::app::model_view::Orbit;
use crate::app::tag_browse::ShownMap;

/// A world unit is ten feet.
pub const CM_PER_UNIT: f32 = 304.8;
/// The furthest a point is set from the gun's root: twice the longest gun.
pub const FURTHEST: f32 = 1.0;
/// How soon a gun held by two hands follows them, when it is new to it.
const SETTLE_S: f32 = 0.045;

/// What the hold is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Point {
    #[default]
    Hand,
    Support,
    Shoulder,
    Muzzle,
    Eyepiece,
}

impl Point {
    pub const ALL: [Point; 5] = [Point::Hand, Point::Support, Point::Shoulder, Point::Muzzle, Point::Eyepiece];

    pub fn id(self) -> &'static str {
        match self {
            Self::Hand => "hand",
            Self::Support => "support",
            Self::Shoulder => "shoulder",
            Self::Muzzle => "muzzle",
            Self::Eyepiece => "eyepiece",
        }
    }

    pub fn parse(id: &str) -> Option<Point> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Hand => "Right hand",
            Self::Support => "Left hand",
            Self::Shoulder => "Stock",
            Self::Muzzle => "Muzzle",
            Self::Eyepiece => "Eyepiece",
        }
    }

    pub fn does(self) -> &'static str {
        match self {
            Self::Hand => "Where the controller in the right hand holds the gun. A solo game can apply this while the weapon is equipped",
            Self::Support => "Where the left palm takes the gun. The game reads it when a level loads",
            Self::Shoulder => "Where the stock meets the shoulder. The game reads it when a level loads",
            Self::Muzzle => "Where a shot leaves the gun. The game reads it when a level loads",
            Self::Eyepiece => "The end of the scope an eye looks into. It is in the game from its next build",
        }
    }

    /// Where it is, in the gun's own frame; `None` for a gun without one.
    pub fn at(self, docs: &Docs) -> Option<[f32; 3]> {
        let support = docs.grip.grip.support.as_ref();
        match self {
            Self::Hand => Some(docs.grip.grip.p),
            Self::Support => support.map(VrGripSupport::palm),
            Self::Shoulder => support.and_then(|s| s.shoulder),
            Self::Muzzle => docs.grip.barrel.tip,
            Self::Eyepiece => docs.sight.as_ref().map(|s| s.eyepiece.p),
        }
    }

    /// Put it at `p`. Whether the gun has one to put.
    pub fn put(self, docs: &mut Docs, p: [f32; 3]) -> bool {
        let p = p.map(|v| if v.is_finite() { v.clamp(-FURTHEST, FURTHEST) } else { 0.0 });
        let support = docs.grip.grip.support.as_mut();
        match self {
            Self::Hand => docs.grip.grip.p = p,
            // The retail palm is a measurement: what is edited is the way off it.
            Self::Support => match support {
                Some(s) => s.offset = std::array::from_fn(|i| p[i] - s.retail_palm[i]),
                None => return false,
            },
            Self::Shoulder => match support.and_then(|s| s.shoulder.as_mut()) {
                Some(s) => *s = p,
                None => return false,
            },
            Self::Muzzle => match &mut docs.grip.barrel.tip {
                Some(t) => *t = p,
                None => return false,
            },
            Self::Eyepiece => match &mut docs.sight {
                Some(s) => s.eyepiece.p = p,
                None => return false,
            },
        }
        true
    }
}

/// A number of the hold that is no point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Amount {
    Roll,
    Settle,
    Zoom,
    Lens,
    Engage,
    Release,
}

impl Amount {
    pub const ALL: [Amount; 6] = [Amount::Roll, Amount::Settle, Amount::Zoom, Amount::Lens, Amount::Engage, Amount::Release];

    pub fn id(self) -> &'static str {
        match self {
            Self::Roll => "roll_deg",
            Self::Settle => "settle_ms",
            Self::Zoom => "zoom",
            Self::Lens => "lens_cm",
            Self::Engage => "engage_cm",
            Self::Release => "release_cm",
        }
    }

    pub fn parse(id: &str) -> Option<Amount> {
        Self::ALL.into_iter().find(|a| a.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Roll => "Turn about the barrel",
            Self::Settle => "Follows the hands in",
            Self::Zoom => "Zoom",
            Self::Lens => "Lens, across its half",
            Self::Engage => "Open with an eye within",
            Self::Release => "Shut with it beyond",
        }
    }

    pub fn does(self) -> &'static str {
        match self {
            Self::Roll => "Turns the gun in the hand, about its own barrel",
            Self::Settle => "How long a gun in two hands takes to turn where they point. Longer is steadier",
            Self::Zoom => "How many times nearer things look through the scope",
            Self::Lens => "From the middle of the lens to its rim",
            Self::Engage => "The scope is clear with an eye this near its lens",
            Self::Release => "The scope is dark with the eye this far from it. Between the two it fades",
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Self::Roll => "\u{b0}",
            Self::Settle => "ms",
            Self::Zoom => "\u{d7}",
            Self::Lens | Self::Engage | Self::Release => "cm",
        }
    }

    pub fn ends(self) -> [f32; 2] {
        match self {
            Self::Roll => [-180.0, 180.0],
            Self::Settle => [0.0, 500.0],
            Self::Zoom => [1.1, 20.0],
            Self::Lens => [0.1, 10.0],
            Self::Engage | Self::Release => [0.5, 100.0],
        }
    }

    pub fn of(self, docs: &Docs) -> Option<f32> {
        let sight = docs.sight.as_ref();
        match self {
            Self::Roll => Some(docs.grip.barrel.roll_deg),
            Self::Settle => docs.grip.grip.support.as_ref().map(|s| s.settle_s * 1000.0),
            Self::Zoom => sight.map(|s| s.zoom),
            Self::Lens => sight.map(|s| s.eyepiece.radius_m * 100.0),
            Self::Engage => sight.map(|s| s.engage_m * 100.0),
            Self::Release => sight.map(|s| s.release_m * 100.0),
        }
    }

    /// Set it. Whether the gun has one to set.
    pub fn put(self, docs: &mut Docs, v: f32) -> bool {
        let [lo, hi] = self.ends();
        let v = if v.is_finite() { v.clamp(lo, hi) } else { lo };
        let sight = docs.sight.as_mut();
        let place = match self {
            Self::Roll => Some((&mut docs.grip.barrel.roll_deg, v)),
            Self::Settle => docs.grip.grip.support.as_mut().map(|s| (&mut s.settle_s, v / 1000.0)),
            Self::Zoom => sight.map(|s| (&mut s.zoom, v)),
            Self::Lens => sight.map(|s| (&mut s.eyepiece.radius_m, v / 100.0)),
            Self::Engage => sight.map(|s| (&mut s.engage_m, v / 100.0)),
            Self::Release => sight.map(|s| (&mut s.release_m, v / 100.0)),
        };
        place.map(|(p, v)| *p = v).is_some()
    }
}

/// A weapon's two files.
#[derive(Clone, Debug, PartialEq)]
pub struct Docs {
    pub grip: VrGripDoc,
    pub sight: Option<VrSightDoc>,
}

impl Docs {
    pub fn check(&self) -> Result<(), String> {
        self.grip.check()?;
        self.sight.as_ref().map_or(Ok(()), VrSightDoc::check)
    }

    pub fn two_hands(&self) -> bool {
        self.grip.grip.support.is_some()
    }
}

/// What a weapon is held with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    OneHand,
    TwoHands,
    /// Two hands, and its stock against the shoulder.
    Shoulder,
}

impl Way {
    pub const ALL: [Way; 3] = [Way::OneHand, Way::TwoHands, Way::Shoulder];

    pub fn of(docs: &Docs) -> Way {
        match &docs.grip.grip.support {
            None => Self::OneHand,
            Some(s) if s.shoulder.is_none() => Self::TwoHands,
            Some(_) => Self::Shoulder,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::OneHand => "one_hand",
            Self::TwoHands => "two_hands",
            Self::Shoulder => "shoulder",
        }
    }

    pub fn parse(id: &str) -> Option<Way> {
        Self::ALL.into_iter().find(|w| w.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::OneHand => "One hand",
            Self::TwoHands => "Two hands",
            Self::Shoulder => "Shoulder",
        }
    }

    /// As the Edit menu names the change to it.
    pub fn step(self) -> &'static str {
        match self {
            Self::OneHand => "Hold it in one hand",
            Self::TwoHands => "Hold it in two hands",
            Self::Shoulder => "Hold it against the shoulder",
        }
    }
}

/// `other` held as `like` is: where the right hand is on it, its turn, how
/// soon it follows, and how far the left palm is from the game's own. The
/// ends of the gun and its scope are its own.
pub(super) fn held_like(like: &Docs, other: &Docs) -> Docs {
    let mut to = other.clone();
    to.grip.grip.p = like.grip.grip.p;
    to.grip.barrel.roll_deg = like.grip.barrel.roll_deg;
    if let (Some(to), Some(from)) = (&mut to.grip.grip.support, &like.grip.grip.support) {
        (to.offset, to.settle_s) = (from.offset, from.settle_s);
    }
    to
}

fn grip_path(root: &Path, name: &str) -> PathBuf {
    root.join("grips").join(format!("{name}.grip.yaml"))
}

fn sight_path(root: &Path, name: &str) -> PathBuf {
    root.join("sights").join(format!("{name}.sight.yaml"))
}

fn said(path: &Path) -> impl Fn(String) -> String {
    let path = path.display().to_string();
    move |why| format!("{path}: {why}")
}

fn text_of(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

pub(super) fn read(root: &Path, name: &str) -> Result<Docs, String> {
    let path = grip_path(root, name);
    let grip = workspace::vr_grip::parse(&text_of(&path)?).map_err(said(&path))?;
    let path = sight_path(root, name);
    let sight = path.is_file().then(|| text_of(&path).and_then(|t| workspace::vr_sight::parse(&t).map_err(said(&path)))).transpose()?;
    Ok(Docs { grip, sight })
}

/// A weapon opened: as it is, and as its files have it.
#[derive(Clone, Debug, PartialEq)]
pub struct Open {
    pub docs: Docs,
    pub saved: Docs,
}

impl Open {
    pub fn dirty(&self) -> bool {
        self.docs != self.saved
    }
}

/// The gun to draw, for one weapon of one level.
#[derive(Default)]
pub enum Model {
    #[default]
    None,
    Reading {
        of: (String, String),
        done: Receiver<Result<Held, String>>,
    },
    Ready {
        of: (String, String),
        held: Arc<Held>,
    },
    Failed {
        of: (String, String),
        why: String,
    },
}

impl Model {
    fn of(&self) -> Option<&(String, String)> {
        match self {
            Self::None => None,
            Self::Reading { of, .. } | Self::Ready { of, .. } | Self::Failed { of, .. } => Some(of),
        }
    }
}

impl std::fmt::Debug for Model {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match self {
            Self::None => "None",
            Self::Reading { .. } => "Reading",
            Self::Ready { .. } => "Ready",
            Self::Failed { .. } => "Failed",
        };
        write!(f, "{what}({:?})", self.of())
    }
}

#[derive(Debug, Default)]
pub struct Hold {
    /// The weapons that have a grip, by name.
    pub names: Vec<String>,
    /// The one in front.
    pub weapon: Option<String>,
    /// Every one opened: an edit stays when another comes in front.
    pub(super) open: BTreeMap<String, Open>,
    pub point: Point,
    /// How the gun is looked at; `None` from its left side.
    pub orbit: Option<Orbit>,
    pub model: Model,
    pub from: LookFrom,
    /// The movement that plays, and since when. It goes round.
    pub moves: Moves,
    pub moves_since: Option<Instant>,
    pub lacking: Lacking,
}

/// Where the gun is looked at from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LookFrom {
    #[default]
    Outside,
    /// The eye of who holds it, with its hands as the headset has them.
    Eye,
    /// As the original shows it in the first person.
    Original,
}

impl LookFrom {
    pub const ALL: [LookFrom; 3] = [LookFrom::Outside, LookFrom::Eye, LookFrom::Original];

    pub fn id(self) -> &'static str {
        match self {
            Self::Outside => "outside",
            Self::Eye => "eye",
            Self::Original => "original",
        }
    }

    pub fn parse(id: &str) -> Option<LookFrom> {
        Self::ALL.into_iter().find(|f| f.id() == id)
    }
}

/// What the hands do in the picture: the original's own movements.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Moves {
    #[default]
    Rest,
    Reload,
    Melee,
    Throw,
}

impl Moves {
    pub const ALL: [Moves; 4] = [Moves::Rest, Moves::Reload, Moves::Melee, Moves::Throw];

    pub fn id(self) -> &'static str {
        match self {
            Self::Rest => "rest",
            Self::Reload => "reload",
            Self::Melee => "melee",
            Self::Throw => "throw",
        }
    }

    pub fn parse(id: &str) -> Option<Moves> {
        Self::ALL.into_iter().find(|a| a.id() == id)
    }

    /// Its frames, or why it has none.
    pub fn of(self, held: &Held) -> Option<Result<&held::Moves, &str>> {
        let n = Self::ALL.iter().position(|m| *m == self)?.checked_sub(1)?;
        Some(held.moves[n].as_ref().map_err(String::as_str))
    }
}

/// The frame to show `since` it began, of `count` at thirty a second.
pub fn frame_at(since: Duration, count: usize) -> usize {
    (since.as_secs_f32() * 30.0) as usize % count.max(1)
}

impl Hold {
    /// The weapons in `root`, by name.
    pub(super) fn list(&mut self, root: &Path) {
        let ending = ".grip.yaml";
        let files = std::fs::read_dir(root.join("grips")).into_iter().flatten().flatten();
        self.names = files.filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(ending)?.to_owned())).collect();
        self.names.sort();
    }

    /// The weapon in hand before one is picked: the first of the page's list,
    /// not of the alphabet, which begins with the assault bomb.
    pub(super) fn first(&self) -> Option<&String> {
        self.names.iter().find(|n| *n == "magnum").or_else(|| self.names.first())
    }

    pub(super) fn choose(&mut self, root: &Path, name: &str) -> Result<(), String> {
        if !self.names.iter().any(|n| n == name) {
            return Err(format!("no weapon {name:?} has a grip in content/vr: {}", self.names.join(", ")));
        }
        let docs = self.load(root, name)?.clone();
        self.weapon = Some(name.to_owned());
        if self.point.at(&docs).is_none() {
            self.point = Point::Hand;
        }
        Ok(())
    }

    /// `name`'s docs, read from its files the first time.
    pub(super) fn load(&mut self, root: &Path, name: &str) -> Result<&Docs, String> {
        if !self.open.contains_key(name) {
            let docs = read(root, name)?;
            self.open.insert(name.to_owned(), Open { saved: docs.clone(), docs });
        }
        Ok(&self.open[name].docs)
    }

    /// The other weapons held the same way as the one in front, by name.
    pub(super) fn alike(&mut self, root: &Path) -> Vec<String> {
        let Some(way) = self.docs().map(Way::of) else { return Vec::new() };
        let others: Vec<String> = self.names.iter().filter(|n| Some(*n) != self.weapon.as_ref()).cloned().collect();
        others.into_iter().filter(|n| self.load(root, n).is_ok_and(|d| Way::of(d) == way)).collect()
    }

    /// The weapon in front.
    pub fn front(&self) -> Option<(&str, &Open)> {
        let name = self.weapon.as_deref()?;
        self.open.get(name).map(|o| (name, o))
    }

    pub fn docs(&self) -> Option<&Docs> {
        self.front().map(|(_, o)| &o.docs)
    }

    pub fn dirty(&self) -> impl Iterator<Item = &str> {
        self.open.iter().filter(|(_, o)| o.dirty()).map(|(n, _)| n.as_str())
    }

    /// Write a weapon's files that changed. A file somebody else changed
    /// since it was read is not written over.
    pub(super) fn save(&mut self, root: &Path, name: &str) -> Result<Vec<PathBuf>, String> {
        let open = self.open.get_mut(name).ok_or_else(|| format!("{name} is not open"))?;
        open.docs.check().map_err(|why| format!("{name}: {why}"))?;
        if read(root, name)? != open.saved {
            return Err(format!("{name}: its file changed on the disk since it was read. Discard takes the file's own"));
        }
        let mut wrote = Vec::new();
        let mut write = |path: PathBuf, text: String| {
            content::store::write_atomic(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
            wrote.push(path);
            Ok::<(), String>(())
        };
        if open.docs.grip != open.saved.grip {
            let path = grip_path(root, name);
            let text = workspace::vr_grip::render(&open.docs.grip, &text_of(&path)?)?;
            write(path, text)?;
            open.saved.grip = open.docs.grip.clone();
        }
        if let Some(sight) = open.docs.sight.as_ref().filter(|_| open.docs.sight != open.saved.sight) {
            let path = sight_path(root, name);
            let text = workspace::vr_sight::render(sight, &text_of(&path)?)?;
            write(path, text)?;
            open.saved.sight = open.docs.sight.clone();
        }
        Ok(wrote)
    }

    /// Play `moves` from its beginning, or nothing.
    pub fn play(&mut self, moves: Moves, now: Instant) {
        (self.moves, self.moves_since) = (moves, (moves != Moves::Rest).then_some(now));
    }

    /// The gun, once it is read.
    pub fn held(&self) -> Option<&Arc<Held>> {
        match &self.model {
            Model::Ready { held, .. } => Some(held),
            _ => None,
        }
    }
}

/// `docs` held another way. The second hand starts where the game's own left
/// hand rests on the gun, and the stock at the gun's back end.
pub fn held_with(docs: &Docs, way: Way, held: Option<&Held>) -> Result<Docs, String> {
    let mut to = docs.clone();
    if way == Way::OneHand {
        to.grip.grip.support = None;
        return Ok(to);
    }
    let held = |what: &str| held.ok_or_else(|| format!("The gun is not read yet, so where {what} is not known"));
    if to.grip.grip.support.is_none() {
        let held = held("the left hand rests")?;
        let palm = held.left_palm().ok_or("This level has no left hand on the gun to start from")?;
        to.grip.grip.support = Some(VrGripSupport { retail_palm: palm, offset: [0.0; 3], settle_s: SETTLE_S, shoulder: None });
        to.grip.barrel.tip.get_or_insert_with(|| held.front());
    }
    if let Some(support) = &mut to.grip.grip.support {
        match way {
            Way::Shoulder if support.shoulder.is_none() => support.shoulder = Some(held("its stock ends")?.back()),
            Way::Shoulder => {}
            _ => support.shoulder = None,
        }
    }
    Ok(to)
}

/// Every `weap` tag of `map` that is held in the first person and that no
/// grip of `held` (tag paths) is for.
fn without(map: ShownMap, held: &[String]) -> Result<Vec<String>, String> {
    let (mut map, _) = map.open()?;
    let ctx = Context::read(&mut map).map_err(|e| e.to_string())?;
    let mut out: Vec<String> = held::weapons(&ctx).into_iter().filter(|tag| !held.iter().any(|h| h.eq_ignore_ascii_case(tag))).collect();
    out.sort();
    Ok(out)
}

/// The weapons of the open level that have no hold yet.
#[derive(Debug, Default)]
pub struct Lacking {
    /// The level they are of.
    of: Option<String>,
    read: Option<Receiver<Result<Vec<String>, String>>>,
    /// Tag paths; an error is why they are not known.
    pub tags: Option<Result<Vec<String>, String>>,
}

/// A new weapon's grip: held as the front one is, in one hand.
fn new_grip(tag: &str, like: &Docs) -> VrGripDoc {
    let mut grip = like.grip.clone();
    grip.weapon = tag.to_owned();
    grip.grip.support = None;
    grip.barrel.tip = None;
    grip.barrel.roll_deg = 0.0;
    grip
}

/// The package's file with the grip `name` in it, when it lacks it.
pub(super) fn in_package(text: &str, name: &str) -> Option<String> {
    let source = format!("grips/{name}.grip.yaml");
    (!text.contains(&source)).then(|| format!("{}\n\n[[item]]\nkind = \"vr-grip\"\nsource = \"{source}\"\nmaps = \"all\"\n", text.trim_end()))
}

/// The file name of a weapon's tag.
fn file_name(tag: &str) -> String {
    tag.rsplit('\\').next().unwrap_or(tag).to_ascii_lowercase().replace(' ', "_")
}

impl App {
    /// Read which weapons of the open level have no hold, if it is not known.
    pub fn vr_lacking(&mut self) {
        let level = self.shown_map_name().map(str::to_owned);
        let lacking = &mut self.vr_desk.hold.lacking;
        if let Some(read) = &lacking.read {
            match read.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => lacking.tags = Some(Err("the read stopped".into())),
                Ok(tags) => lacking.tags = Some(tags),
            }
            lacking.read = None;
        }
        if lacking.of == level {
            return;
        }
        let Some(root) = self.vr_desk.root().map(Path::to_owned) else { return };
        let map = self.shown_map();
        let hold = &mut self.vr_desk.hold;
        hold.lacking = Lacking { of: level, ..Lacking::default() };
        let Ok(map) = map else { return };
        let held: Vec<String> = hold.names.iter().filter_map(|n| read(&root, n).ok()).map(|d| d.grip.weapon).collect();
        let (tx, done) = mpsc::channel();
        let read = move || {
            let _ = tx.send(without(map, &held));
            crate::api::server::wake();
        };
        let _ = std::thread::Builder::new().name("vr-without-read".into()).spawn(read);
        hold.lacking.read = Some(done);
    }

    /// Give the weapon of the tag at path `tag` a hold of its own, begun
    /// from the one in front, and bring it in front. Its name.
    pub fn vr_new_hold(&mut self, tag: &str) -> Result<String, String> {
        let root = self.vr_desk.root().ok_or("there is no content/vr to edit")?.to_owned();
        let like = self.vr_desk.hold.docs().ok_or("no weapon is open to begin from")?;
        let (grip, name) = (new_grip(tag, like), file_name(tag));
        let path = grip_path(&root, &name);
        if path.exists() {
            return Err(format!("{} is there already", path.display()));
        }
        let head = format!("# How the {} is held, begun on Studio's VR page.\n", name.replace('_', " "));
        let text = workspace::vr_grip::render(&grip, &head)?;
        content::store::write_atomic(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
        // The package is what puts it into the game.
        let package = root.join("package.toml");
        if package.is_file() {
            let text = text_of(&package)?;
            if let Some(text) = in_package(&text, &name) {
                content::store::write_atomic(&package, text.as_bytes()).map_err(|e| format!("{}: {e}", package.display()))?;
            }
        }
        let desk = &mut self.vr_desk;
        desk.hold.list(&root);
        desk.hold.lacking = Lacking::default();
        desk.choose_weapon(&name)?;
        Ok(name)
    }

    /// Read the gun in front from the open level, if it is not here.
    pub fn vr_hold_model(&mut self) {
        let Some(tag) = self.vr_desk.hold.docs().map(|d| d.grip.weapon.clone()) else { return };
        let level = self.shown_map_name().unwrap_or_default().to_owned();
        let of = (tag, level);
        let model = &mut self.vr_desk.hold.model;
        if let Model::Reading { of: reading, done } = model {
            let result = match done.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err("the read stopped".to_owned()),
                Ok(result) => result,
            };
            let of = std::mem::take(reading);
            *model = match result {
                Ok(held) => Model::Ready { of, held: Arc::new(held) },
                Err(why) => Model::Failed { of, why },
            };
        }
        if self.vr_desk.hold.model.of() == Some(&of) {
            return;
        }
        let map = match self.shown_map() {
            Ok(map) => map,
            Err(_) => {
                let why = "Open a level that has this weapon to see it held".to_owned();
                self.vr_desk.hold.model = Model::Failed { of, why };
                return;
            }
        };
        let (tx, done) = mpsc::channel();
        let weapon = of.0.clone();
        let read = move || {
            let _ = tx.send(held::read(map, &weapon));
            crate::api::server::wake();
        };
        // A thread that cannot start drops the sender, and the read says so.
        let _ = std::thread::Builder::new().name("vr-hold-read".into()).spawn(read);
        self.vr_desk.hold.model = Model::Reading { of, done };
    }
}
