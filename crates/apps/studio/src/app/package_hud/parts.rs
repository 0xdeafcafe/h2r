//! The parts of the kit in a package's HUD
//! (docs/apps/studio/design/hud-ui.md, "Parts"): which there are, where one
//! goes, the ones a HUD has, moved and copied whole, and a new one made of
//! its pieces.
//!
//! They are the ones ick comes with, and in their place those of the
//! checkout's `content/ui/hud-parts/`. The page has the first alone.

use std::collections::HashMap;
use std::sync::Arc;

use hud_edit::Mode;
use hud_edit::place::Frame;
use hud_kit::layout::Profile;
use hud_kit::model::{Anchor, Element, Hud, Kind, Origin};
use hud_kit::parts::{self, At, Change, Drift, Part, Use};
use hud_kit::{data, pieces, preview::Shot};

#[cfg(feature = "native")]
use super::{AGAIN, Along, Stamp, stamp};
use super::{ANCHORS, LAYOUTS, PackageHuds, kit, origin};
use crate::app::App;
use crate::app::map_pack::Picture;
use crate::app::pieces::room;

/// Where a checkout has them.
#[cfg(feature = "native")]
const FOLDER: &str = "content/ui/hud-parts";
#[cfg(feature = "native")]
const ENDS: &str = ".hud.yaml";
/// Where a part is drawn for its picture: under the middle, clear of the
/// reticle.
const SHOWN_AT: At = At { anchor: Some(Anchor::Centre), full: (0, 80), half: None, quarter: None };
/// The least of the HUD a part's picture shows, in its pixels.
const LEAST: f32 = 160.0;
const KEPT: &str = "The browser keeps HUDs, and no parts of its own. Studio on a computer makes them";

/// Round a part in each shape of the screen, in pixels from its corner.
type Boxes = [[f32; 4]; 3];

pub(super) struct Library {
    pub(super) all: Arc<Vec<Part>>,
    /// A new number each time one of them is another.
    pub(super) rev: u64,
    why: Option<String>,
    #[cfg(feature = "native")]
    looked: Option<std::time::Instant>,
    #[cfg(feature = "native")]
    seen: Vec<(std::path::PathBuf, Stamp)>,
    /// By the part, the corner, the layout and whether the game's fonts are
    /// there.
    boxes: HashMap<(String, u16, usize, bool), Boxes>,
    pictures: HashMap<(String, bool), Result<Arc<Picture>, String>>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            all: Arc::new(parts::builtin().to_vec()),
            rev: 0,
            why: None,
            #[cfg(feature = "native")]
            looked: None,
            #[cfg(feature = "native")]
            seen: Vec::new(),
            boxes: HashMap::new(),
            pictures: HashMap::new(),
        }
    }
}

#[cfg(feature = "native")]
impl Library {
    /// Reads the files of `folder`, unless they are as they were. Whether
    /// they are others.
    fn look(&mut self, folder: Option<std::path::PathBuf>) -> bool {
        self.looked = Some(std::time::Instant::now());
        let entries = folder.and_then(|folder| std::fs::read_dir(folder).ok());
        let paths = entries.into_iter().flatten().flatten().map(|e| e.path());
        let mut seen: Vec<_> = paths.filter(|p| p.to_string_lossy().ends_with(ENDS)).map(|p| (p.clone(), stamp(&p))).collect();
        seen.sort_by(|a, b| a.0.cmp(&b.0));
        if seen == self.seen {
            return false;
        }
        let mut all = parts::builtin().to_vec();
        let mut wrong = Vec::new();
        for (path, _) in &seen {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            let name = file.strip_suffix(ENDS).unwrap_or(&file);
            let read = std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|text| Part::parse(name, &text));
            let at = all.iter().position(|p| p.name == name);
            match (read, at) {
                (Ok(part), Some(n)) => all[n] = part,
                (Ok(part), None) => all.push(part),
                (Err(why), at) => {
                    if let Some(n) = at {
                        all.remove(n);
                    }
                    wrong.push(format!("{file} is not a part. {why}"));
                }
            }
        }
        self.all = Arc::new(all);
        self.rev += 1;
        self.why = (!wrong.is_empty()).then(|| wrong.join(". "));
        self.boxes.clear();
        self.pictures.clear();
        self.seen = seen;
        true
    }
}

impl PackageHuds {
    /// The parts the HUD in hand has.
    pub fn uses(&self) -> &[Use] {
        self.open.as_ref().map_or(&[], |open| &open.uses)
    }

    /// The part piece `id` of the HUD in hand is of.
    pub fn use_of(&self, id: &str) -> Option<&Use> {
        self.uses().iter().find(|u| u.pieces.iter().any(|p| *p == id))
    }

    pub fn part(&self, name: &str) -> Option<&Part> {
        parts::named(&self.library.all, name)
    }

    /// Changes when a part is another.
    pub fn parts_rev(&self) -> u64 {
        self.library.rev
    }

    /// The files of the checkout that are no parts, and why.
    pub fn parts_why(&self) -> Option<&str> {
        self.library.why.as_deref()
    }

    /// The picture of part `name`, if it was drawn.
    pub fn part_picture(&self, name: &str, fonts: bool) -> Option<&Result<Arc<Picture>, String>> {
        self.library.pictures.get(&(name.to_owned(), fonts))
    }

    #[cfg(feature = "native")]
    fn find_uses(&mut self) {
        let all = self.library.all.clone();
        if let Some(open) = &mut self.open {
            open.uses = open.read.as_ref().map(|r| parts::uses(&r.hud, &all)).unwrap_or_default();
        }
    }

    /// Of `ids`, the parts that are there whole, and the rest.
    fn split(&self, ids: &[String]) -> (Vec<Use>, Vec<String>) {
        let has = |id: &str| ids.iter().any(|i| i == id);
        let whole: Vec<Use> = self.uses().iter().filter(|u| u.pieces.len() > 1 && u.pieces.iter().all(|p| has(p))).cloned().collect();
        let rest = ids.iter().filter(|id| !whole.iter().any(|u| u.pieces.iter().any(|p| p == id))).cloned().collect();
        (whole, rest)
    }
}

/// Why no part is made here: in the browser.
pub fn parts_stay() -> Option<&'static str> {
    (!cfg!(feature = "native")).then_some(KEPT)
}

/// `drift` in words, after the piece's name.
pub fn drift_words(drift: &Drift) -> String {
    let (x, y) = drift.by;
    let pixels = |by: i16| if by.unsigned_abs() == 1 { "1 pixel".to_owned() } else { format!("{} pixels", by.unsigned_abs()) };
    let one = |by: i16, least: &str, most: &str| (by != 0).then(|| format!("{} {}", pixels(by), if by < 0 { least } else { most }));
    let by: Vec<String> = [one(x, "left", "right"), one(y, "up", "down")].into_iter().flatten().collect();
    let shape = match drift.mode {
        Mode::Full => "",
        Mode::Half => " with the screen in two",
        Mode::Quarter => " with the screen in four",
    };
    format!("{}{shape}", by.join(" and "))
}

/// The game says where `part` goes.
fn placed_by_game(part: &Part) -> bool {
    part.hud.elements.first().is_none_or(|e| e.kind.is_channel() || origin(e, Mode::Full) != Origin::Anchor)
}

/// A HUD of `part` alone.
fn alone(part: &Part, at: Option<&At>) -> Result<Hud, String> {
    let (text, id) = parts::put(&part.to_yaml(), 0, part, "alone", at)?;
    let mut hud = data::parse(&text).map_err(|e| e.to_string())?;
    hud.elements.retain(|e| e.id.strip_prefix(id.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('.')));
    // It has no moments: only a HUD of a package's code has.
    hud.name = "one-part";
    Ok(hud)
}

/// Round the pieces of `shot`, at their longest words.
fn round(shot: &Shot) -> Option<[f32; 4]> {
    let boxes = shot.elements.iter().filter_map(|d| d.reserved.or(d.rect)).map(|r| [r.x0, r.y0, r.x1, r.y1]);
    boxes.reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
}

/// The 4 by 3 of `shot` round `on`.
fn cut(shot: &Shot, on: [f32; 4]) -> Picture {
    let [whole_w, whole_h] = [shot.canvas.width, shot.canvas.height];
    let wide = (on[2] - on[0] + 32.0).max((on[3] - on[1] + 24.0) * 4.0 / 3.0).clamp(LEAST, whole_w as f32);
    let width = wide.round() as u32 / 4 * 4;
    let height = (width / 4 * 3).min(whole_h);
    let from = |middle: f32, size: u32, most: u32| (middle - size as f32 * 0.5).round().clamp(0.0, (most - size) as f32) as u32;
    let (x, y) = (from((on[0] + on[2]) * 0.5, width, whole_w), from((on[1] + on[3]) * 0.5, height, whole_h));
    let line = |row: u32| {
        let at = ((row * whole_w + x) * 4) as usize;
        &shot.canvas.rgba[at..at + (width * 4) as usize]
    };
    Picture { width, height, rgba: (y..y + height).flat_map(|row| line(row).iter().copied()).collect() }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The parts a HUD is made of, as their files are now.
    pub fn hud_parts(&mut self) -> Arc<Vec<Part>> {
        self.hud_parts_look();
        self.package_huds.library.all.clone()
    }

    /// Reads the parts of the checkout, when it is time to look again.
    pub(super) fn hud_parts_look(&mut self) {
        #[cfg(feature = "native")]
        {
            if self.package_huds.library.looked.is_some_and(|at| at.elapsed() < AGAIN) {
                return;
            }
            let folder = kit::checkout(self).ok().map(|checkout| checkout.join(FOLDER));
            if self.package_huds.library.look(folder) {
                self.package_huds.find_uses();
            }
        }
    }

    /// Has the picture of part `name` drawn. Whether there is a part.
    pub fn draw_hud_part(&mut self, name: &str) -> bool {
        let Some(part) = self.package_huds.part(name).cloned() else { return false };
        let key = (name.to_owned(), self.kit_fonts());
        if self.package_huds.library.pictures.contains_key(&key) {
            return true;
        }
        let draw = || -> Result<Arc<Picture>, String> {
            let profile = Profile::named(LAYOUTS[1]).ok_or("There is no such layout")?;
            let hud = alone(&part, (!placed_by_game(&part)).then_some(&SHOWN_AT))?;
            let shot = kit::shoot(self, &hud, profile, Mode::Full, None).map_err(kit::Why::words)?.shot;
            let on = round(&shot).ok_or("None of it has a place")?;
            Ok(Arc::new(cut(&shot, on)))
        };
        let drawn = draw();
        self.package_huds.library.pictures.insert(key, drawn);
        true
    }

    /// Round `part` held to `anchor`, in each shape of the screen.
    fn part_boxes(&mut self, part: &Part, anchor: Anchor) -> Result<Boxes, String> {
        let layout = self.package_huds.layout.min(LAYOUTS.len() - 1);
        let key = (part.name.clone(), anchor as u16, layout, self.kit_fonts());
        if let Some(boxes) = self.package_huds.library.boxes.get(&key) {
            return Ok(*boxes);
        }
        let at = At { anchor: Some(anchor), full: (0, 0), half: Some((0, 0)), quarter: Some((0, 0)) };
        let profile = Profile::named(LAYOUTS[layout]).ok_or("There is no such layout")?;
        let all = kit::shoot_all(self, &alone(part, Some(&at))?, profile, &Mode::ALL, None).map_err(kit::Why::words)?;
        let mut boxes = Boxes::default();
        for drawing in &all {
            let from = drawing.shot.frame.anchor_point(anchor as u16).unwrap_or_default();
            if let Some(b) = round(&drawing.shot) {
                boxes[drawing.shot.mode as usize] = [b[0] - from[0], b[1] - from[1], b[2] - from[0], b[3] - from[1]];
            }
        }
        self.package_huds.library.boxes.insert(key, boxes);
        Ok(boxes)
    }

    /// How large `part` is, in the shape of the screen shown. None for one
    /// the game places.
    pub(crate) fn hud_part_size(&mut self, part: &Part) -> Result<Option<[f32; 2]>, String> {
        if placed_by_game(part) {
            return Ok(None);
        }
        let b = self.part_boxes(part, Anchor::TopLeft)?[self.hud.state.mode as usize];
        Ok(Some([b[2] - b[0], b[3] - b[1]]))
    }

    /// Where `part` goes in HUD `name` with its middle at `at` in pixels of
    /// the picture, or in a free place: held to the nearest corner, and in
    /// the other shapes of the screen as far from it as they are smaller.
    /// None for a part the game places.
    pub(crate) fn package_part_at(&mut self, name: &str, part: &Part, at: Option<[f32; 2]>) -> Result<Option<At>, String> {
        if placed_by_game(part) {
            return Ok(None);
        }
        let mode = self.package_mode(name);
        let frame = Frame::for_mode(mode);
        let middle = match at {
            Some(at) => at,
            None => {
                let b = self.part_boxes(part, Anchor::TopLeft)?[mode as usize];
                let size = [b[2] - b[0], b[3] - b[1]];
                let r = frame.rect();
                self.package_draw(name, false);
                let there = self.package_pieces(name).unwrap_or_default();
                let free = room(size, &there, [r.x0, r.y0, r.x1, r.y1]);
                free.map_or([(r.x0 + r.x1) * 0.5, (r.y0 + r.y1) * 0.5], |[x, y]| [x + size[0] * 0.5, y + size[1] * 0.5])
            }
        };
        let far = |anchor: Anchor| frame.anchor_point(anchor as u16).map_or(f32::MAX, |p| (p[0] - middle[0]).hypot(p[1] - middle[1]));
        let corners = ANCHORS.iter().map(|(anchor, _)| *anchor);
        let anchor = corners.min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or(Anchor::TopLeft);
        let boxes = self.part_boxes(part, anchor)?;
        let size = |of: Mode| {
            let r = Frame::for_mode(of).rect();
            [r.x1 - r.x0, r.y1 - r.y0]
        };
        // Inside the frame of `of`, `to` from the corner.
        let within = |of: Mode, to: [f32; 2]| {
            let (r, b) = (Frame::for_mode(of).rect(), boxes[of as usize]);
            let from = Frame::for_mode(of).anchor_point(anchor as u16).unwrap_or_default();
            let on = |v: f32, least: f32, most: f32| v.min(most).max(least).round() as i16;
            (on(to[0], r.x0 - from[0] - b[0], r.x1 - from[0] - b[2]), on(to[1], r.y0 - from[1] - b[1], r.y1 - from[1] - b[3]))
        };
        let (b, from) = (boxes[mode as usize], frame.anchor_point(anchor as u16).unwrap_or_default());
        let here = [middle[0] - from[0] - (b[0] + b[2]) * 0.5, middle[1] - from[1] - (b[1] + b[3]) * 0.5];
        let to = |of: Mode| {
            let ([w, h], [on_w, on_h]) = (size(of), size(mode));
            within(of, [here[0] * w / on_w, here[1] * h / on_h])
        };
        Ok(Some(At { anchor: Some(anchor), full: to(Mode::Full), half: Some(to(Mode::Half)), quarter: Some(to(Mode::Quarter)) }))
    }

    /// Puts part `part` in HUD `name` over the rest, and picks its pieces.
    pub fn package_add_part(&mut self, name: &str, part: &str, at: Option<At>) -> Result<(), String> {
        let text = self.package_text(name)?;
        let part = self.package_huds.part(part).cloned().ok_or_else(|| format!("there is no part {part:?}"))?;
        let first = self.package_huds.read(name).and_then(|r| r.hud.elements.first().map(|e| e.id));
        let stem = first.and_then(|id| id.split_once('.')).map_or(name, |(stem, _)| stem);
        let (text, _) = parts::put(&text, usize::MAX, &part, &format!("{stem}.{}", part.name), at.as_ref())?;
        self.package_write_new(name, text)
    }

    /// Copies the pieces `ids` before piece number `at`, after the last of
    /// them when there is none: a part that is whole stays one.
    pub(super) fn package_duplicate(&mut self, name: &str, ids: &[String], at: Option<usize>) -> Result<(), String> {
        let mut text = self.package_text(name)?;
        let (whole, rest) = self.package_huds.split(ids);
        if whole.is_empty() && rest.is_empty() {
            return Err("Nothing is picked".into());
        }
        let mut at = at.or_else(|| self.package_after(name, ids)).unwrap_or(usize::MAX);
        if !rest.is_empty() {
            let copies = pieces::take(&text, &rest)?;
            text = pieces::put(&text, at, &copies)?.0;
            at = at.saturating_add(copies.len());
        }
        for u in &whole {
            text = parts::again(&text, at, u)?.0;
            at = at.saturating_add(u.pieces.len());
        }
        self.package_write_new(name, text)
    }

    /// Writes `text` as one step and picks the pieces it has more.
    fn package_write_new(&mut self, name: &str, text: String) -> Result<(), String> {
        let was = self.package_huds.read(name).map(|r| r.hud.clone());
        self.package_write(name, text, None)?;
        let now = self.package_huds.read(name).map(|r| r.hud.clone());
        if let (Some(was), Some(now)) = (was, now) {
            self.package_huds.pick_new(&was, &now);
        }
        Ok(())
    }

    /// Moves the part piece `piece` is of, in the shape of the screen shown.
    pub(super) fn package_move_part(&mut self, name: &str, piece: &str, by: (i16, i16), run: Option<u64>) -> Result<(), String> {
        let text = self.package_text(name)?;
        let mode = self.package_mode(name);
        let of = self.package_huds.use_of(piece).ok_or_else(|| format!("{piece} is of no part"))?;
        let text = parts::moved(&text, of, mode, by)?;
        self.package_write(name, text, run)
    }

    /// Puts every piece of the part `piece` is of where the part has it.
    pub(super) fn package_straighten(&mut self, name: &str, piece: &str) -> Result<(), String> {
        let text = self.package_text(name)?;
        let of = self.package_huds.use_of(piece).ok_or_else(|| format!("{piece} is of no part"))?;
        let text = parts::straight(&text, of)?;
        self.package_write(name, text, None)
    }

    /// The pieces of `name` a part can be made of: what stands in the world
    /// is on no part of the screen.
    pub(crate) fn package_part_pieces(&mut self, name: &str) -> Vec<&'static str> {
        if Self::package_refusal(name).is_some() || self.package_follow(name).is_err() {
            return Vec::new();
        }
        let goes = |e: &&Element| !matches!(e.kind, Kind::Navpoint { .. } | Kind::WorldMark { .. });
        self.package_huds.read(name).map(|r| r.hud.elements.iter().filter(goes).map(|e| e.id).collect()).unwrap_or_default()
    }

    /// The part `ids` of `name` make, and what it makes of the HUDs that
    /// have the one of its name, each by its file.
    pub fn package_part_made(&mut self, name: &str, ids: &[String], part: &str, words: &str, does: &str) -> Result<(Part, Vec<Change>), String> {
        #[cfg(not(feature = "native"))]
        {
            let _ = (name, ids, part, words, does);
            Err(KEPT.into())
        }
        #[cfg(feature = "native")]
        {
            let text = self.package_text(name)?;
            let made = parts::part_from(&text, ids, part, words, does)?;
            let checkout = kit::checkout(self).map_err(kit::Why::words)?;
            let files: Vec<(String, String)> = kit::files(&checkout).into_iter().map(|f| (f.path.display().to_string(), f.text)).collect();
            let files: Vec<(&str, &str)> = files.iter().map(|(path, text)| (path.as_str(), text.as_str())).collect();
            let changes = parts::changes(&files, &self.hud_parts(), &made);
            Ok((made, changes))
        }
    }

    /// Makes that part, and changes those HUDs, as one step of `name`.
    pub(super) fn package_make_part(&mut self, name: &str, ids: &[String], part: &str, words: &str, does: &str) -> Result<(), String> {
        #[cfg(not(feature = "native"))]
        {
            self.package_part_made(name, ids, part, words, does).map(drop)
        }
        #[cfg(feature = "native")]
        {
            let (made, changes) = self.package_part_made(name, ids, part, words, does)?;
            if self.package_huds.part(part) == Some(&made) {
                return Err("The kit has this very part".into());
            }
            let path = kit::checkout(self).map_err(kit::Why::words)?.join(FOLDER).join(format!("{part}{ENDS}"));
            let mut with = vec![Along { from: std::fs::read_to_string(&path).ok(), to: Some(made.to_yaml()), path }];
            let mut text = self.package_text(name)?;
            for change in changes {
                let after = change.after.map_err(|why| format!("{} can't have it. {why}", change.hud))?;
                let path = std::path::PathBuf::from(change.hud);
                if self.package_huds.path() == Some(path.as_path()) {
                    text = after;
                } else {
                    with.push(Along { path, from: Some(change.before), to: Some(after) });
                }
            }
            Along::go(&with, true)?;
            if let Err(why) = self.package_commit(name, text, None) {
                Along::go(&with, false)?;
                return Err(why);
            }
            if let Some(step) = self.package_huds.histories.get_mut(name).and_then(|h| h.past.last_mut()) {
                (step.with, step.called) = (with, Some(format!("make the part {words}")));
            }
            self.hud_parts_again();
            Ok(())
        }
    }

    /// Looks at the parts of the checkout now.
    #[cfg(feature = "native")]
    pub(super) fn hud_parts_again(&mut self) {
        self.package_huds.library.looked = None;
        self.hud_parts_look();
    }

    /// The HUDs that have part `name`.
    pub fn hud_part_uses(&mut self, name: &str) -> Vec<String> {
        let all = self.hud_parts();
        let files = kit::checkout(self).map(|checkout| kit::files(&checkout)).unwrap_or_default();
        let named: Vec<(&str, &str)> = files.iter().filter_map(|f| Some((data::parse(&f.text).ok()?.name, f.text.as_str()))).collect();
        let mut has = parts::used_by(&named, &all, name);
        has.sort();
        has
    }
}
