//! How a weapon is held in the headset, and its scope: the grip and the
//! sight file of each weapon in `content/vr`, edited as points on the gun
//! (docs/apps/studio/design/vr.md, "Hold").

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use vr_grip::sight::VrSightDoc;
use vr_grip::{VrGripDoc, VrGripSupport};

use crate::app::in_hands::held::{self, Held};
use crate::app::App;
use crate::app::model_view::Orbit;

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
            Self::Hand => "Where the controller in the right hand holds the gun. The game shows a change at once",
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
            Self::Settle => "How long a gun in two hands takes to turn to where they point. Longer is steadier and slower",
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
}

impl Hold {
    /// The weapons in `root`, and the first of them in front.
    pub(super) fn list(&mut self, root: &Path) {
        let ending = ".grip.yaml";
        let files = std::fs::read_dir(root.join("grips")).into_iter().flatten().flatten();
        self.names = files.filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(ending)?.to_owned())).collect();
        self.names.sort();
    }

    pub(super) fn choose(&mut self, root: &Path, name: &str) -> Result<(), String> {
        if !self.names.iter().any(|n| n == name) {
            return Err(format!("no weapon {name:?} has a grip in content/vr: {}", self.names.join(", ")));
        }
        if !self.open.contains_key(name) {
            let docs = read(root, name)?;
            self.open.insert(name.to_owned(), Open { saved: docs.clone(), docs });
        }
        self.weapon = Some(name.to_owned());
        if self.point.at(&self.open[name].docs).is_none() {
            self.point = Point::Hand;
        }
        Ok(())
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

    /// The gun, once it is read.
    pub fn held(&self) -> Option<&Arc<Held>> {
        match &self.model {
            Model::Ready { held, .. } => Some(held),
            _ => None,
        }
    }
}

/// `docs` held in two hands or one. The second hand starts where the game's
/// own left hand rests on the gun.
pub fn two_hands(docs: &Docs, on: bool, held: Option<&Held>) -> Result<Docs, String> {
    let mut to = docs.clone();
    if !on {
        to.grip.grip.support = None;
        return Ok(to);
    }
    if docs.two_hands() {
        return Ok(to);
    }
    let held = held.ok_or("The gun is not read yet, so where the left hand rests is not known")?;
    let palm = held.left_palm().ok_or("This level has no left hand on the gun to start from")?;
    to.grip.grip.support = Some(VrGripSupport { retail_palm: palm, offset: [0.0; 3], settle_s: SETTLE_S, shoulder: None });
    to.grip.barrel.tip.get_or_insert_with(|| held.front());
    Ok(to)
}

impl App {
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
