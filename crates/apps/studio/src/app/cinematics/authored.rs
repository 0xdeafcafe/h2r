//! Package cinematics (docs/apps/studio/cinematics.md, "Package
//! cinematics"): a cinematic authored in Studio is a package item, a
//! `cinematics/<map>/<script>.cine.yaml` document (`workspace::cinematic`),
//! not surgery on the map's decompiled scripts.
//!
//! The open map's documents are read from the edit target when the map
//! opens. Every edit changes them in memory as one step of the shared
//! camera keys' history ([`KeyHistory`], over the map's documents) and one
//! entry of the cinematic's history ([`super::history::Kind::Authored`]),
//! so the page's Undo and Cmd-Z take it back. A drag in World is one step
//! however many frames it moves. A document that differs from what the
//! package holds is a row of the unsaved-edits list; Save writes it to the
//! edit target as package source ([`App::cinematic_save`]).
//!
//! Each document is listed with the map's cutscenes, timed from the script
//! it compiles to ([`workspace::cinematic::Cinematic::compiled`]), and its
//! camera is the compiled camera points' ([`camera_points`]).

use std::collections::BTreeMap;
use std::path::Path;

use content::package::{Kind, Maps};
use hs::cinematic::level::CameraPoint;
use scenario_edit::geometry::Vec3;
use serde_json::{Value, json};
use ::workspace::cinematic::timeline::{Camera, Stand, What};
use ::workspace::cinematic::{self as cine, Change, Cinematic, Flag, Key, Point, Shot, Start, Title, Watching};

use super::{Facts, Landed, Refusal, Row, history, line};
use crate::app::App;
use crate::app::camera_keys::KeyHistory;
use crate::app::patch_store::SCRATCH;

/// What a new cinematic starts as. The ones with cameras place them from
/// the World view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Template {
    /// No points, no shots.
    Empty,
    /// One camera point at the view, held three seconds.
    #[default]
    Establishing,
    /// The view, then a second point to its left looking at what the view
    /// looks at: two shots, a cut between.
    TwoShot,
    /// A flag where the view looks and four points round it: a cut, then
    /// three travelled shots.
    Orbit,
}

impl Template {
    pub const ALL: [Template; 4] = [Template::Empty, Template::Establishing, Template::TwoShot, Template::Orbit];

    pub fn id(self) -> &'static str {
        match self {
            Template::Empty => "empty",
            Template::Establishing => "establishing",
            Template::TwoShot => "two-shot",
            Template::Orbit => "orbit",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Template::Empty => "Empty",
            Template::Establishing => "Establishing shot",
            Template::TwoShot => "Two shots",
            Template::Orbit => "Orbit",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Template::Empty => "No camera points or shots: add them on the page or in World.",
            Template::Establishing => "A camera point at the World view, held three seconds.",
            Template::TwoShot => "The World view, then a cut to a second angle on what it looks at.",
            Template::Orbit => "A flag where the World view looks and four points round it, the camera travelling between.",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.id() == s)
    }
}

/// What the side panel and the World gizmo edit in the shown document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Point(usize),
    Flag(usize),
    Title(usize),
    Shot(usize),
    /// A clip or a track of the timeline, by its id.
    Clip(u64),
    Track(u64),
}

/// The page's New cinematic form, while it is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewForm {
    pub title: String,
    pub template: Template,
}

/// One edit of a document.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    PointAdd { name: Option<String>, position: Vec3, orientation: Vec3 },
    PointSet { index: usize, position: Option<Vec3>, orientation: Option<Vec3> },
    PointRemove(usize),
    FlagAdd { name: Option<String>, position: Vec3, facing: [f32; 2] },
    FlagSet { index: usize, position: Option<Vec3>, facing: Option<[f32; 2]> },
    FlagRemove(usize),
    /// Edit title `index`, or add one (`None`).
    TitleSet { index: Option<usize>, name: Option<String>, text: Option<String>, tick: Option<u32>, seconds: Option<[f32; 3]> },
    TitleRemove(usize),
    /// Put `shot` after shot `after` (`None`: at the end).
    ShotAdd { after: Option<usize>, shot: Shot },
    ShotSet { index: usize, ticks: Option<u32>, travel: Option<u32> },
    /// Changes to the timeline, made together ([`line::change`]).
    Line(Vec<Change>),
    /// What the cinematic is called, what starts it, and the player and the
    /// screen meanwhile.
    About { title: Option<String>, start: Option<Start>, watching: Option<Watching> },
    /// An empty document as a template starts it, from a view at `eye`.
    Fill { template: Template, eye: Vec3, forward: Vec3 },
}

/// The open map's package cinematics.
#[derive(Default)]
pub struct Authored {
    /// The map they were read for.
    pub map: Option<String>,
    /// The packages they were read from, in the order they are looked in,
    /// and the one that holds each, by script in lower case.
    pub packages: Vec<String>,
    pub homes: BTreeMap<String, String>,
    /// The session revision they were read at: a reopened map reads again.
    pub rev: Option<u64>,
    /// The documents as edited.
    pub docs: Vec<Cinematic>,
    /// What the package holds, by script in lower case.
    pub saved: BTreeMap<String, Cinematic>,
    /// The documents before each edit and before the drag in progress.
    pub keys: KeyHistory<Cinematic>,
    pub picked: Option<Pick>,
    pub form: Option<NewForm>,
    /// What the page's text fields hold while typed, by field.
    pub typed: BTreeMap<String, String>,
    /// Why an item of the package did not read.
    pub issue: Option<String>,
}

impl Authored {
    pub fn index(&self, name: &str) -> Option<usize> {
        self.docs.iter().position(|d| d.script.eq_ignore_ascii_case(name))
    }

    pub fn doc(&self, name: &str) -> Option<&Cinematic> {
        self.index(name).map(|i| &self.docs[i])
    }

    /// `doc` as the package holds it: for a new one, with nothing in it.
    pub fn kept(&self, doc: &Cinematic) -> Cinematic {
        let saved = self.saved.get(&doc.script.to_ascii_lowercase()).cloned();
        saved.unwrap_or_else(|| Cinematic { script: doc.script.clone(), ..Cinematic::new(&doc.title, &doc.map) })
    }

    /// Whether `doc` differs from what the package holds (a new one does).
    pub fn unsaved(&self, doc: &Cinematic) -> bool {
        self.saved.get(&doc.script.to_ascii_lowercase()) != Some(doc)
    }
}

/// The camera points `doc`'s script names: its own, then each animation
/// shot's samples.
pub fn camera_points(doc: &Cinematic) -> Vec<CameraPoint> {
    doc.compiled()
        .points
        .into_iter()
        .map(|p| CameraPoint { name: p.name, position: p.position, orientation: p.orientation })
        .collect()
}

/// `doc` as a row of the page, timed from its compiled script.
pub fn row(doc: &Cinematic, facts: &Facts) -> Result<Row, String> {
    let source = doc.compiled().source;
    let timeline = facts.with(&|_| false, |l| hs::cinematic::timeline_in(&source, &doc.script, l))?;
    Ok(Row {
        name: doc.script.clone(),
        kind: "static".into(),
        timeline,
        flags: doc.flags.iter().map(|f| f.name.clone()).collect(),
    })
}

/// The orientation (yaw, pitch, roll 0) that looks from `from` at `to`.
pub fn look_at(from: Vec3, to: Vec3) -> Vec3 {
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-6);
    [d[1].atan2(d[0]), (d[2] / len).clamp(-1.0, 1.0).asin(), 0.0]
}

/// The orientation of a view looking along `forward`.
fn looking(forward: Vec3) -> Vec3 {
    look_at([0.0; 3], forward)
}

/// How far over a camera point inside a hill its top is looked for, and how
/// high over the ground the point is put then, world units.
const HILL: f32 = 40.0;
const STANDS: f32 = 0.7;

/// Fill `doc` as `template` starts it, from a view at `eye` looking along
/// `forward`.
pub fn fill(doc: &mut Cinematic, template: Template, eye: Vec3, forward: Vec3) {
    let at = |d: f32| [eye[0] + forward[0] * d, eye[1] + forward[1] * d, eye[2] + forward[2] * d];
    let point = |name: &str, position: Vec3, orientation: Vec3| Point { name: name.into(), position, orientation };
    let cut = |point: &str, ticks: u32, travel: u32| Shot::Cut { point: point.into(), ticks, travel };
    match template {
        Template::Empty => {}
        Template::Establishing => {
            doc.points.push(point("wide", eye, looking(forward)));
            doc.shots.push(cut("wide", 90, 0));
        }
        Template::TwoShot => {
            let target = at(6.0);
            let yaw = looking(forward)[0];
            let side = [eye[0] - yaw.sin() * 6.0, eye[1] + yaw.cos() * 6.0, eye[2]];
            doc.points.push(point("a", eye, looking(forward)));
            doc.points.push(point("b", side, look_at(side, target)));
            doc.shots.push(cut("a", 75, 0));
            doc.shots.push(cut("b", 75, 0));
        }
        Template::Orbit => {
            let target = at(6.0);
            let yaw = looking(forward)[0];
            doc.flags.push(Flag { name: "center".into(), position: target, facing: [yaw, 0.0] });
            for k in 0..4 {
                let a = yaw + std::f32::consts::PI + k as f32 * std::f32::consts::FRAC_PI_2;
                let p = [target[0] + 6.0 * a.cos(), target[1] + 6.0 * a.sin(), eye[2]];
                let name = format!("orbit_{k}");
                doc.points.push(point(&name, p, look_at(p, target)));
                doc.shots.push(cut(&name, 60, if k == 0 { 0 } else { 60 }));
            }
        }
    }
}

/// What the side panel picks after `edit` landed at `at`: the thing it
/// added or changed; nothing after a removal.
pub fn pick_of(edit: &Edit, at: usize) -> Option<Pick> {
    match edit {
        Edit::PointAdd { .. } | Edit::PointSet { .. } => Some(Pick::Point(at)),
        Edit::FlagAdd { .. } | Edit::FlagSet { .. } => Some(Pick::Flag(at)),
        Edit::TitleSet { .. } => Some(Pick::Title(at)),
        Edit::ShotAdd { .. } | Edit::ShotSet { .. } => Some(Pick::Shot(at)),
        // The page picks what it made, by the ids.
        Edit::Line(_) | Edit::About { .. } | Edit::Fill { .. } => None,
        Edit::PointRemove(_) | Edit::FlagRemove(_) | Edit::TitleRemove(_) => None,
    }
}

fn params(why: impl Into<String>) -> Refusal {
    Refusal::Params(why.into())
}

fn finite(what: &str, v: &[f32]) -> Result<(), Refusal> {
    if v.iter().all(|x| x.is_finite()) { Ok(()) } else { Err(params(format!("{what}: {v:?} is not finite"))) }
}

/// Apply `edit` to `doc`: the index of what it added or changed. A point a
/// cut shot names, and a flag an animation anchors at, are not removed. The
/// document must still check.
pub fn apply(doc: &mut Cinematic, edit: &Edit) -> Result<usize, Refusal> {
    let no = |what: &str, i: usize, n: usize| params(format!("no {what} {i} (the cinematic has {n})"));
    if let Some((changes, at)) = line::older(doc, edit)? {
        line::change(doc, &changes)?;
        return Ok(at);
    }
    let at = match edit {
        Edit::PointAdd { name, position, orientation } => {
            finite("position", position)?;
            finite("orientation", orientation)?;
            let name = name.clone().unwrap_or_else(|| doc.free_name("cam"));
            doc.points.push(Point { name, position: *position, orientation: *orientation });
            doc.points.len() - 1
        }
        Edit::PointSet { index, position, orientation } => {
            let n = doc.points.len();
            let p = doc.points.get_mut(*index).ok_or_else(|| no("camera point", *index, n))?;
            if let Some(v) = position {
                finite("position", v)?;
                p.position = *v;
            }
            if let Some(v) = orientation {
                finite("orientation", v)?;
                p.orientation = *v;
            }
            *index
        }
        Edit::PointRemove(index) => {
            let n = doc.points.len();
            let name = doc.points.get(*index).ok_or_else(|| no("camera point", *index, n))?.name.clone();
            if let Some(s) = doc.shots.iter().position(|s| matches!(s, Shot::Cut { point, .. } if point.eq_ignore_ascii_case(&name))) {
                return Err(Refusal::Refused(format!("shot {s} cuts to {name}: change or undo that shot first")));
            }
            if let Some(clip) = doc.timeline.as_ref().and_then(|l| line::uses_point(l, &name)) {
                return Err(Refusal::Refused(format!("shot {clip} stands on {name}: change that shot first")));
            }
            doc.points.remove(*index);
            *index
        }
        Edit::FlagAdd { name, position, facing } => {
            finite("position", position)?;
            finite("facing", facing)?;
            let name = name.clone().unwrap_or_else(|| doc.free_name("flag"));
            doc.flags.push(Flag { name, position: *position, facing: *facing });
            doc.flags.len() - 1
        }
        Edit::FlagSet { index, position, facing } => {
            let n = doc.flags.len();
            let f = doc.flags.get_mut(*index).ok_or_else(|| no("cutscene flag", *index, n))?;
            if let Some(v) = position {
                finite("position", v)?;
                f.position = *v;
            }
            if let Some(v) = facing {
                finite("facing", v)?;
                f.facing = *v;
            }
            *index
        }
        Edit::FlagRemove(index) => {
            let n = doc.flags.len();
            let name = doc.flags.get(*index).ok_or_else(|| no("cutscene flag", *index, n))?.name.clone();
            let anchored = doc.shots.iter().position(
                |s| matches!(s, Shot::Animation { anchor: Some(a), .. } if a.eq_ignore_ascii_case(&name)),
            );
            if let Some(s) = anchored {
                return Err(Refusal::Refused(format!("shot {s} is anchored at {name}: undo that shot first")));
            }
            if let Some(clip) = doc.timeline.as_ref().and_then(|l| line::uses_flag(l, &name)) {
                return Err(Refusal::Refused(format!("{clip} is at {name}: change that first")));
            }
            doc.flags.remove(*index);
            *index
        }
        Edit::TitleSet { index, name, text, tick, seconds } => {
            let i = match index {
                Some(i) => {
                    if *i >= doc.titles.len() {
                        return Err(no("title", *i, doc.titles.len()));
                    }
                    *i
                }
                None => {
                    let name = doc.free_name("title");
                    doc.titles.push(Title { name, text: String::new(), tick: 0, seconds: [0.5, 2.0, 0.5] });
                    doc.titles.len() - 1
                }
            };
            let t = &mut doc.titles[i];
            if let Some(v) = name {
                t.name = v.clone();
            }
            if let Some(v) = text {
                t.text = v.clone();
            }
            if let Some(v) = tick {
                t.tick = *v;
            }
            if let Some(v) = seconds {
                t.seconds = *v;
            }
            i
        }
        Edit::TitleRemove(index) => {
            if *index >= doc.titles.len() {
                return Err(no("title", *index, doc.titles.len()));
            }
            doc.titles.remove(*index);
            *index
        }
        Edit::ShotAdd { after, shot } => {
            let at = match after {
                Some(a) if *a >= doc.shots.len() => return Err(no("shot", *a, doc.shots.len())),
                Some(a) => a + 1,
                None => doc.shots.len(),
            };
            doc.shots.insert(at, shot.clone());
            at
        }
        Edit::ShotSet { index, ticks, travel } => {
            let n = doc.shots.len();
            match doc.shots.get_mut(*index).ok_or_else(|| no("shot", *index, n))? {
                Shot::Cut { ticks: t, travel: v, .. } => {
                    if let Some(x) = ticks {
                        *t = *x;
                    }
                    if let Some(x) = travel {
                        *v = *x;
                    }
                }
                Shot::Animation { .. } if ticks.is_some() || travel.is_some() => {
                    return Err(params(format!("shot {index} is a camera animation: it lasts its keys")));
                }
                Shot::Animation { .. } => {}
            }
            *index
        }
        Edit::Line(changes) => {
            line::change(doc, changes)?;
            0
        }
        Edit::About { title, start, watching } => {
            if let Some(v) = title {
                doc.title = v.trim().to_owned();
            }
            if let Some(v) = start {
                doc.start = v.clone();
            }
            if let Some(v) = watching {
                doc.watching = *v;
            }
            0
        }
        Edit::Fill { template, eye, forward } => {
            if !empty(doc) {
                return Err(Refusal::Refused("it has something in it already".into()));
            }
            finite("eye", eye)?;
            finite("forward", forward)?;
            doc.timeline = None;
            fill(doc, *template, *eye, *forward);
            0
        }
    };
    doc.check().map_err(Refusal::Params)?;
    Ok(at)
}

/// Whether `doc` has what `pick` names.
pub fn holds(doc: &Cinematic, pick: Pick) -> bool {
    match pick {
        Pick::Point(i) => i < doc.points.len(),
        Pick::Flag(i) => i < doc.flags.len(),
        Pick::Title(i) => i < doc.titles.len() || doc.timeline.is_some(),
        Pick::Shot(i) => i < doc.shots.len() || doc.timeline.is_some(),
        Pick::Clip(id) => doc.to_timeline().main.clip(id).is_ok(),
        Pick::Track(id) => doc.to_timeline().main.track(id).is_ok(),
    }
}

/// What the stage's gizmo takes hold of for `pick`: a shot's camera point,
/// and otherwise the thing itself.
pub fn standing(doc: &Cinematic, pick: Pick) -> Pick {
    let point = |name: &str| doc.points.iter().position(|p| p.name.eq_ignore_ascii_case(name));
    let named = match pick {
        Pick::Clip(id) => doc.to_timeline().main.clip(id).ok().and_then(|c| match &c.what {
            What::Camera(Camera { stand: Stand::Point { point: name }, .. }) => point(name),
            _ => None,
        }),
        Pick::Shot(i) => match doc.shots.get(i) {
            Some(Shot::Cut { point: name, .. }) => point(name),
            _ => None,
        },
        _ => None,
    };
    named.map_or(pick, Pick::Point)
}

/// Whether nothing happens in `doc` yet.
pub fn empty(doc: &Cinematic) -> bool {
    doc.shots.is_empty()
        && doc.titles.is_empty()
        && doc.timeline.as_ref().is_none_or(|l| l.main.content_end() == 0 && l.cast.is_empty())
}

/// The cinematics of a map in several packages.
#[derive(Default)]
struct Held {
    docs: Vec<Cinematic>,
    homes: BTreeMap<String, String>,
    issue: Option<String>,
}

/// The cinematics of `map` that `packages` hold. One script in two of them
/// is the later one's, as it is in the game.
fn read_packages(data: &Path, packages: &[String], map: &str) -> Held {
    let mut held = Held::default();
    let mut unread = Vec::new();
    for package in packages {
        let (docs, not) = match read_package(data, package, map) {
            Ok(read) => read,
            Err(why) => {
                unread.push(format!("{package}: {why}"));
                continue;
            }
        };
        unread.extend(not);
        for doc in docs {
            held.homes.insert(doc.script.to_ascii_lowercase(), package.clone());
            match held.docs.iter_mut().find(|d| d.script.eq_ignore_ascii_case(&doc.script)) {
                Some(had) => *had = doc,
                None => held.docs.push(doc),
            }
        }
    }
    held.issue = (!unread.is_empty()).then(|| unread.join("; "));
    held
}

/// The cinematics of `map` that `package` holds, and why any did not read.
fn read_package(data: &Path, package: &str, map: &str) -> Result<(Vec<Cinematic>, Vec<String>), String> {
    let (loaded, _) = crate::app::package_doc::loaded_local(data, package).map_err(|e| e.to_string())?;
    let mut docs = Vec::new();
    let mut unread = Vec::new();
    for item in &loaded.package.manifest.items {
        if item.kind != Kind::Cinematic || !item.maps.takes(map) {
            continue;
        }
        let source = item.source.clone().unwrap_or_default();
        let read = loaded
            .files
            .get(&source)
            .ok_or_else(|| "not in the package".to_owned())
            .and_then(|b| std::str::from_utf8(b).map_err(|e| e.to_string()))
            .and_then(Cinematic::parse);
        match read {
            Ok(doc) => docs.push(doc),
            Err(why) => unread.push(format!("{source}: {why}")),
        }
    }
    Ok((docs, unread))
}

impl App {
    /// The open map's name as the documents scope it.
    pub(super) fn cinematic_map(&self) -> Option<String> {
        self.loaded_map().or_else(|| self.session.map_name()).map(str::to_owned)
    }

    /// The packages the documents are read from: every one that is on, as the
    /// level's other edits are, and Unsorted. The one a save goes to is last,
    /// so a cinematic saved again is the one that shows.
    fn cinematic_packages(&self) -> Vec<String> {
        let mut out = self.stack_packages();
        if !out.iter().any(|p| p == SCRATCH) && crate::app::package_doc::local_dir(&self.data_root(), SCRATCH).is_ok() {
            out.insert(0, SCRATCH.to_owned());
        }
        let last = self.edit_target().unwrap_or_else(|| SCRATCH.to_owned());
        if let Some(at) = out.iter().position(|p| *p == last) {
            let last = out.remove(at);
            out.push(last);
        }
        out
    }

    /// Read the open map's documents from [`Self::cinematic_packages`], when another
    /// map than the one read is open, or the map was opened again. A
    /// re-read of the same opening (a compile's) keeps them as edited.
    pub(crate) fn cinematic_authored_read(&mut self) {
        let map = self.cinematic_map();
        let rev = self.session.is_open().then(|| self.session.world_rev());
        if self.cinematics.authored.map == map && self.cinematics.authored.rev == rev {
            return;
        }
        let mut a = Authored { map: map.clone(), rev, ..Authored::default() };
        if let Some(map) = &map {
            a.packages = self.cinematic_packages();
            let held = read_packages(&self.data_root(), &a.packages, map);
            a.saved = held.docs.iter().map(|d| (d.script.to_ascii_lowercase(), d.clone())).collect();
            (a.docs, a.homes, a.issue) = (held.docs, held.homes, held.issue);
        }
        self.cinematics.authored = a;
    }

    /// Put the documents' rows on the page in place of the ones they had,
    /// each timed from its compiled script. With the map's scripts
    /// unreadable the documents are still listed, and why the scripts are
    /// not is kept for `cinematic.list`. The shown cutscene stays when it
    /// is still there, else the first is shown.
    pub(crate) fn cinematic_authored_rows(&mut self) {
        let t = &mut self.cinematics;
        let mut fresh = Vec::new();
        let mut why = Vec::new();
        for d in &t.authored.docs {
            match row(d, &t.facts) {
                Ok(r) => fresh.push(r),
                Err(e) => why.push(format!("{}: {e}", d.script)),
            }
        }
        let names: Vec<String> = fresh.iter().map(|r| r.name.to_ascii_lowercase()).collect();
        match t.rows.take() {
            None => {}
            Some(Err(e)) if !fresh.is_empty() => {
                t.scripts_why = Some(e);
                t.rows = Some(Ok(fresh));
            }
            Some(Err(e)) => t.rows = Some(Err(e)),
            Some(Ok(mut rows)) => {
                rows.retain(|r| !t.authored_rows.contains(&r.name.to_ascii_lowercase()));
                if rows.is_empty() && fresh.is_empty() && let Some(e) = t.scripts_why.take() {
                    t.rows = Some(Err(e));
                } else {
                    rows.extend(fresh);
                    t.rows = Some(Ok(rows));
                }
            }
        }
        t.authored_rows = names;
        if !why.is_empty() {
            t.authored.issue = Some(why.join("; "));
        }
        if t.selected.is_some() && t.row().is_none() {
            t.selected = None;
        }
        if t.selected.is_none()
            && let Some(Ok(rows)) = &t.rows
        {
            t.selected = super::opens_on(rows).map(|r| r.name.clone());
            t.playhead = 0;
        }
        let picked_ok = match (t.authored.picked, t.selected.as_deref().and_then(|s| t.authored.doc(s))) {
            (Some(pick), Some(d)) => holds(d, pick),
            (None, _) => true,
            (Some(_), None) => false,
        };
        if !picked_ok {
            t.authored.picked = None;
        }
        self.cinematic_hold_playhead();
        self.cinematic_read_piece();
    }

    /// The document `name` names, else the shown one.
    pub(super) fn cinematic_authored_index(&mut self, name: Option<&str>) -> Result<usize, Refusal> {
        self.sync_cinematics();
        let a = &self.cinematics.authored;
        match name {
            Some(n) => a
                .index(n)
                .ok_or_else(|| params(format!("no package cinematic {n:?} (cinematic.list names them under authored; cine.new makes one)"))),
            None => {
                let shown = self.cinematics.selected.as_deref().ok_or_else(|| Refusal::Refused("no cutscene is shown".into()))?;
                a.index(shown).ok_or_else(|| {
                    Refusal::Refused(format!("{shown} is the map's own script, not a package cinematic: cine.new makes one"))
                })
            }
        }
    }

    /// Apply `edit` to the document `name` names (else the shown one) as one
    /// undo step: the index of what it added or changed.
    pub fn cinematic_author(&mut self, name: Option<&str>, edit: Edit) -> Result<usize, Refusal> {
        if matches!(edit, Edit::Fill { .. }) {
            let i = self.cinematic_authored_index(name)?;
            let mut filled = self.cinematics.authored.docs[i].clone();
            let at = apply(&mut filled, &edit)?;
            self.cinematic_lift(&mut filled);
            return self.cinematic_change(name, |doc| {
                *doc = filled;
                Ok(at)
            });
        }
        self.cinematic_change(name, |doc| apply(doc, &edit))
    }

    /// Makes `part` of document `name` as the package holds it, as one undo
    /// step.
    pub fn cinematic_put_back(&mut self, name: &str, part: &cine::differs::Part) -> Result<(), Refusal> {
        let i = self.cinematic_authored_index(Some(name))?;
        let a = &self.cinematics.authored;
        let saved = a.kept(&a.docs[i]);
        self.cinematic_change(Some(name), |doc| cine::differs::put_back(doc, &saved, part).map_err(Refusal::Refused))
    }

    /// Runs `f` on the document `name` names (else the shown one) as one
    /// undo step. One that fails, or changes nothing, is no step.
    pub(super) fn cinematic_change<T>(
        &mut self,
        name: Option<&str>,
        f: impl FnOnce(&mut Cinematic) -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        let i = self.cinematic_authored_index(name)?;
        let a = &mut self.cinematics.authored;
        let mut doc = a.docs[i].clone();
        let at = f(&mut doc)?;
        if doc == a.docs[i] {
            return Ok(at);
        }
        let before = a.docs.clone();
        a.docs[i] = doc;
        // A drag that had not ended is closed into this step.
        let before = a.keys.take_drag().unwrap_or(before);
        a.keys.record(before);
        self.cinematic_record(history::Kind::Authored);
        self.cinematic_authored_rows();
        Ok(at)
    }

    /// One frame of a drag in the shown document (a point moved, a clip made
    /// longer): the whole drag is one undo step, closed by
    /// [`Self::cinematic_author_end`].
    pub fn cinematic_author_drag(&mut self, edit: Edit) -> Result<(), Refusal> {
        let i = self.cinematic_authored_index(None)?;
        let a = &mut self.cinematics.authored;
        let mut doc = a.docs[i].clone();
        apply(&mut doc, &edit)?;
        if doc == a.docs[i] {
            return Ok(());
        }
        let before = a.docs.clone();
        a.keys.drag(&before);
        a.docs[i] = doc;
        // The picture and the bars go with a drag on the timeline.
        if matches!(edit, Edit::Line(_)) {
            self.cinematic_authored_rows();
        }
        Ok(())
    }

    /// Close the drag in progress as one undo step; `false` when none runs.
    pub fn cinematic_author_end(&mut self) -> bool {
        let a = &mut self.cinematics.authored;
        let docs = a.docs.clone();
        match a.keys.end(&docs) {
            None => false,
            Some(moved) => {
                if moved {
                    self.cinematic_record(history::Kind::Authored);
                    self.cinematic_authored_rows();
                }
                true
            }
        }
    }

    /// Undo (or, with `redo`, redo) the last document edit; `false` when
    /// there is none.
    pub fn cinematic_authored_step(&mut self, redo: bool) -> Result<bool, Refusal> {
        self.cinematic_author_end();
        let a = &mut self.cinematics.authored;
        let Some(target) = a.keys.peek(redo).cloned() else {
            return Ok(false);
        };
        let was = std::mem::replace(&mut a.docs, target);
        a.keys.stepped(redo, was);
        self.cinematics.history.stepped(history::Kind::Authored, redo);
        self.cinematic_authored_rows();
        Ok(true)
    }

    /// A new package cinematic for the open map, named after `title` (a
    /// number added when a script or another cinematic has the name), as
    /// `template` starts it from the World view, shown on the page. One
    /// undo step; unsaved until [`Self::cinematic_save`].
    pub fn cinematic_new(&mut self, title: &str, template: Template, map: Option<&str>) -> Result<String, Refusal> {
        self.sync_cinematics();
        if let Some(m) = map
            && let Some(open) = self.cinematic_map()
            && !m.eq_ignore_ascii_case(&open)
        {
            return Err(Refusal::Refused(format!("a new cinematic is for the open map, {open}, not {m}")));
        }
        let mut doc = self.cinematic_blank(title)?;
        let camera = *self.session.camera();
        fill(&mut doc, template, camera.eye(), camera.forward());
        self.cinematic_lift(&mut doc);
        doc.check().map_err(Refusal::Params)?;
        let name = doc.script.clone();
        let a = &mut self.cinematics.authored;
        let before = a.docs.clone();
        a.docs.push(doc);
        a.keys.record(before);
        a.form = None;
        a.picked = None;
        self.cinematic_record(history::Kind::Authored);
        self.cinematic_authored_rows();
        self.cinematic_select(&name)?;
        Ok(name)
    }

    /// Bring the camera points a template put inside a hill up over it, as
    /// high as somebody stands, still looking at what they looked at.
    fn cinematic_lift(&self, doc: &mut Cinematic) {
        for p in &mut doc.points {
            // Under a hill there can be more of the level: a base goes down
            // into its own, so what is below a point tells nothing by itself.
            let nothing_below = self.session.ground_below(p.position).is_none();
            let above = [p.position[0], p.position[1], p.position[2] + HILL];
            let top = || self.session.ground_below(above).filter(|_| nothing_below);
            let Some(ground) = self.session.ground_over(p.position).or_else(top) else { continue };
            let [yaw, pitch, _] = p.orientation;
            let far = 6.0 * std::f32::consts::SQRT_2;
            let target: Vec3 = std::array::from_fn(|k| {
                p.position[k] + far * [yaw.cos() * pitch.cos(), yaw.sin() * pitch.cos(), pitch.sin()][k]
            });
            p.position[2] = ground[2] + STANDS;
            p.orientation = look_at(p.position, target);
        }
    }

    /// An empty document for the open map, with the game's black bars, named
    /// after `title` with a script name nothing has.
    pub(super) fn cinematic_blank(&mut self, title: &str) -> Result<Cinematic, Refusal> {
        let open = self
            .cinematic_map()
            .filter(|_| self.session.is_open())
            .ok_or_else(|| Refusal::Refused("open a map to make a cinematic for it".into()))?;
        if title.trim().is_empty() {
            return Err(params("title: a cinematic needs a title"));
        }
        let mut doc = Cinematic::new(title, &open);
        let scripts = self.script_names();
        let taken = |n: &str, a: &Authored| {
            scripts.iter().any(|s| s.eq_ignore_ascii_case(n)) || a.index(n).is_some()
        };
        let stem = doc.script.clone();
        let mut k = 2;
        while taken(&doc.script, &self.cinematics.authored) {
            let suffix = format!("_{k}");
            doc.script = format!("{}{suffix}", stem.chars().take(cine::SCRIPT_MAX - suffix.len()).collect::<String>());
            k += 1;
        }
        doc.watching.bars = true;
        Ok(doc)
    }

    /// Write the document `name` names (else the shown one) to the save
    /// package (the edit target, else Unsorted) as package source: `cinematics/<map>/<script>.cine.yaml`, an
    /// item of kind `cinematic` scoped to its map.
    pub fn cinematic_save(&mut self, name: Option<&str>) -> Result<Value, Refusal> {
        let i = self.cinematic_authored_index(name)?;
        let package = self.save_package(None).map_err(Refusal::Refused)?;
        let doc = self.cinematics.authored.docs[i].clone();
        doc.check().map_err(Refusal::Params)?;
        let source = doc.source_path();
        crate::app::package_doc::put_item_file(
            &self.data_root(),
            &package,
            Kind::Cinematic,
            &source,
            Maps::Names(vec![doc.map.clone()]),
            &doc.to_yaml(),
        )
        .map_err(|e| Refusal::Refused(e.to_string()))?;
        let a = &mut self.cinematics.authored;
        a.saved.insert(doc.script.to_ascii_lowercase(), doc.clone());
        a.homes.insert(doc.script.to_ascii_lowercase(), package.clone());
        if !a.packages.contains(&package) {
            a.packages.push(package.clone());
        }
        self.refresh_package_document();
        Ok(json!({"name": doc.script, "package": package, "source": source, "saved": true}))
    }

    /// Put document `name` back as the package holds it (a new one goes).
    /// Not an undo step: the unsaved-edits list's Discard.
    pub fn cinematic_authored_revert(&mut self, name: &str) {
        let a = &mut self.cinematics.authored;
        let Some(i) = a.index(name) else {
            return;
        };
        match a.saved.get(&name.to_ascii_lowercase()) {
            Some(saved) => a.docs[i] = saved.clone(),
            None => {
                a.docs.remove(i);
            }
        }
        a.keys = KeyHistory::default();
        self.cinematic_authored_rows();
    }

    /// Files of package `package` were put back as an earlier save had them:
    /// a document that is shown as it was saved is shown as it is now, and
    /// one with edits of its own keeps them.
    pub(crate) fn cinematic_files_back(&mut self, package: &str, files: &[String]) {
        let ours = self.cinematics.authored.packages.iter().any(|p| p == package);
        if !ours || !files.iter().any(|f| f.ends_with(".cine.yaml")) {
            return;
        }
        let Some(map) = self.cinematics.authored.map.clone() else { return };
        let held = read_packages(&self.data_root(), &self.cinematics.authored.packages, &map);
        let a = &mut self.cinematics.authored;
        let edited: Vec<Cinematic> = a.docs.iter().filter(|d| a.unsaved(d)).cloned().collect();
        a.saved = held.docs.iter().map(|d| (d.script.to_ascii_lowercase(), d.clone())).collect();
        (a.docs, a.homes) = (held.docs, held.homes);
        for doc in edited {
            match a.index(&doc.script) {
                Some(i) => a.docs[i] = doc,
                None => a.docs.push(doc),
            }
        }
        a.issue = held.issue;
        a.keys = KeyHistory::default();
        self.cinematic_authored_rows();
    }

    /// The open map's documents that differ from the package: script and
    /// title. None for a map the page has not read.
    pub fn cinematic_authored_unsaved(&self) -> Vec<(String, String)> {
        let a = &self.cinematics.authored;
        if a.map.is_none() || a.map != self.cinematic_map() {
            return Vec::new();
        }
        a.docs.iter().filter(|d| a.unsaved(d)).map(|d| (d.script.clone(), d.title.clone())).collect()
    }

    /// Shot `shot` of package cinematic `name` (a set piece's shot, one a
    /// `camera_set` of the compiled script) made `ticks` long.
    pub(crate) fn cinematic_authored_retime(&mut self, name: &str, shot: usize, ticks: u32) -> Result<Landed, Refusal> {
        let index = self.cinematic_authored_shot(name, shot)?;
        self.cinematic_author(Some(name), Edit::ShotSet { index, ticks: Some(ticks), travel: None })?;
        Ok(Landed::Document)
    }

    /// Set piece shot `shot` of package cinematic `name` travelled to over
    /// `travel` ticks (a cut shot's; an animation's samples travel already).
    pub(crate) fn cinematic_authored_travel(&mut self, name: &str, shot: usize, travel: u32) -> Result<Landed, Refusal> {
        let index = self.cinematic_authored_shot(name, shot)?;
        self.cinematic_author(Some(name), Edit::ShotSet { index, ticks: None, travel: Some(travel) })?;
        Ok(Landed::Document)
    }

    /// A cut to `point` (one of the document's points) after set piece shot
    /// `after`, held `ticks`, travelled to over `travel`.
    pub(crate) fn cinematic_authored_add_shot(
        &mut self,
        name: &str,
        after: usize,
        point: &str,
        ticks: u32,
        travel: u32,
    ) -> Result<Landed, Refusal> {
        let doc = self.cinematics.authored.doc(name).ok_or_else(|| params(format!("no package cinematic {name:?}")))?;
        let point = doc
            .point(point)
            .map(|i| doc.points[i].name.clone())
            .ok_or_else(|| params(format!("no camera point {point:?} in {name} (cinematic.point.add adds one)")))?;
        let after = doc.compiled().shot_of.get(after).copied();
        self.cinematic_author(Some(name), Edit::ShotAdd { after, shot: Shot::Cut { point, ticks, travel } })?;
        Ok(Landed::Document)
    }

    /// The document shot set piece shot `shot` of `name` belongs to.
    fn cinematic_authored_shot(&self, name: &str, shot: usize) -> Result<usize, Refusal> {
        let doc = self.cinematics.authored.doc(name).ok_or_else(|| params(format!("no package cinematic {name:?}")))?;
        doc.compiled()
            .shot_of
            .get(shot)
            .copied()
            .ok_or_else(|| params(format!("no shot {shot} in {name}")))
    }

    /// A camera animation shot from the JMA at `file` (its camera node,
    /// `node` or the one named for the camera, in `marker`'s frame when one
    /// is named), one key a tick at 30 a second, put after document shot
    /// `after` (else at the end), anchored at flag `anchor` when named. The
    /// file is read with `jma::camera_track::camera_frames`, the camera
    /// track import's reader.
    pub fn cinematic_shot_import(
        &mut self,
        name: Option<&str>,
        file: &Path,
        node: Option<String>,
        marker: Option<String>,
        anchor: Option<String>,
        after: Option<usize>,
    ) -> Result<Value, Refusal> {
        let text = hostfs::read_to_string(file).map_err(|e| Refusal::Refused(format!("{}: {e}", file.display())))?;
        let parsed = jma::parse(&text).map_err(|e| Refusal::Refused(format!("{}: {e}", file.display())))?;
        let options = jma::camera_track::ImportOptions { node, marker, ..Default::default() };
        let read = jma::camera_track::camera_frames(&parsed, &options).map_err(Refusal::Refused)?;
        let rate = u64::from(parsed.frame_rate.max(1));
        let frames = read.poses.len();
        let ticks = ((frames as u64 - 1) * 30 / rate + 1) as usize;
        if ticks > cine::KEYS_MAX {
            return Err(params(format!("{}: {ticks} ticks is past one shot's {}", file.display(), cine::KEYS_MAX)));
        }
        let keys: Vec<Key> = (0..ticks)
            .map(|t| {
                let f = (((t as u64) * rate + 15) / 30).min(frames as u64 - 1) as usize;
                let (position, rotation) = read.poses[f];
                Key { position, orientation: jma::camera_track::yaw_pitch_roll(rotation) }
            })
            .collect();
        let source = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let shot = Shot::Animation { source: source.clone(), anchor: anchor.clone(), keys };
        let at = self.cinematic_author(name, Edit::ShotAdd { after, shot })?;
        Ok(json!({
            "shot": at,
            "ticks": ticks,
            "source": source,
            "anchor": anchor,
            "frames": frames,
            "frame_rate": rate,
            "node": read.node,
            "marker": read.marker,
            "conjugated": read.conjugated,
        }))
    }
}

/// `doc` as `cine.read` and `cinematic.list` answer it.
pub fn doc_json(a: &Authored, doc: &Cinematic) -> Value {
    let shots: Vec<Value> = doc
        .shots
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let start = doc.shot_start(i);
            match s {
                Shot::Cut { point, ticks, travel } => {
                    json!({"index": i, "kind": "cut", "point": point, "ticks": ticks, "travel": travel, "start": start})
                }
                Shot::Animation { source, anchor, keys } => json!({
                    "index": i, "kind": "animation", "source": source, "anchor": anchor,
                    "ticks": keys.len(), "start": start,
                }),
            }
        })
        .collect();
    json!({
        "name": doc.script,
        "title": doc.title,
        "map": doc.map,
        "source": doc.source_path(),
        "package": a.homes.get(&doc.script.to_ascii_lowercase()),
        "saved": !a.unsaved(doc),
        "ticks": doc.ticks(),
        "points": doc.points.iter().enumerate().map(|(i, p)| json!({"index": i, "name": p.name, "position": p.position, "orientation": p.orientation})).collect::<Vec<_>>(),
        "flags": doc.flags.iter().enumerate().map(|(i, f)| json!({"index": i, "name": f.name, "position": f.position, "facing": f.facing})).collect::<Vec<_>>(),
        "titles": doc.titles.iter().enumerate().map(|(i, t)| json!({"index": i, "name": t.name, "text": t.text, "tick": t.tick, "seconds": t.seconds})).collect::<Vec<_>>(),
        "shots": shots,
        "start": doc.start,
        "watching": doc.watching,
        "timeline": doc.timeline,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_template_checks_and_places_its_cameras_from_the_view() {
        for t in Template::ALL {
            let mut doc = Cinematic::new("Intro", "example");
            fill(&mut doc, t, [1.0, 2.0, 3.0], [1.0, 0.0, 0.0]);
            doc.check().unwrap_or_else(|e| panic!("{}: {e}", t.id()));
            assert_eq!(Template::parse(t.id()), Some(t));
        }
        let mut doc = Cinematic::new("Intro", "example");
        fill(&mut doc, Template::TwoShot, [0.0; 3], [1.0, 0.0, 0.0]);
        // The second angle stands to the left and looks back at the target.
        assert_eq!(doc.points[1].position, [0.0, 6.0, 0.0]);
        let yaw = doc.points[1].orientation[0];
        assert!((yaw + std::f32::consts::FRAC_PI_4).abs() < 1e-5, "{yaw}");
    }

    #[test]
    fn a_point_a_shot_cuts_to_is_not_removed() {
        let mut doc = Cinematic::new("Intro", "example");
        fill(&mut doc, Template::Establishing, [0.0; 3], [1.0, 0.0, 0.0]);
        assert!(matches!(apply(&mut doc, &Edit::PointRemove(0)), Err(Refusal::Refused(_))));
        let i = apply(&mut doc, &Edit::PointAdd { name: None, position: [1.0; 3], orientation: [0.0; 3] }).unwrap();
        assert_eq!(doc.points[i].name, "cam_0");
        apply(&mut doc, &Edit::PointRemove(i)).unwrap();
        assert_eq!(doc.points.len(), 1);
    }
}
