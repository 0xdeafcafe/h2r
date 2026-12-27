//! Wrap, while the model is looked at: one of its materials' pictures flat,
//! the faces that show it laid over it. A face that is picked on the
//! picture or on the model is lit on both; squares and the colours of how
//! far each face stretches the picture go on both too
//! (docs/apps/studio/design/model.md, "Wrap"). On the Shape bench the pane
//! is `shape::wrap`, which moves them.

use std::sync::Arc;

use bitmap_edit::unwrap::{Line, Look};
use dear_imgui_rs::Ui;
use map::TagId;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::Piece;

use super::parts::{short, thousands, words_in};
use super::{Bench, Desk, Facts};
use crate::app::map_pack::Picture;
use crate::app::model_view::bright;
use crate::app::model_view::laid::{Laid, Made, Sheet, Shown, Skinned, Tile};
use crate::app::{Action, Doc};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Tool;
use crate::ui::kit::easel::{Corners, Easel, Mark, View};
use crate::ui::kit::feedback;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::marks::Over;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::kit::unwrap::{self, Unwrapped, Ways};
use crate::ui::shell::Cx;

const MATERIAL_W: f32 = 150.0;
const PICTURE_W: f32 = 120.0;
/// The least the picture has.
const LEAST: f32 = 60.0;
/// A picture that can't be read is a square of this many pixels.
const BLANK: [u32; 2] = [256; 2];

/// Where a face is on the picture, and the sides round it on the model.
struct Marked {
    face: u32,
    whole: bool,
    /// It, or all of its piece, and where that lies.
    faces: Vec<u32>,
    lies: Vec<Corners>,
    on_picture: Vec<Line>,
    rim: Vec<[u32; 2]>,
}

/// The materials of the piece that is drawn.
struct Read {
    piece: Arc<Piece>,
    tags: u64,
    made: Vec<Made>,
}

/// The picture that is shown, and how it lies.
struct Shows {
    bitmap: Option<(TagId, usize)>,
    tile: Tile,
    material: u16,
    picture: Result<Arc<Picture>, String>,
    /// How much brighter that starts, and it as it is shown.
    usual: f32,
    solid: Option<(f32, Arc<Picture>)>,
    laid: Arc<Laid>,
}

impl Shows {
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

pub(super) struct Lay {
    view: View,
    pub ways: Ways,
    /// The frame its pane was last drawn in.
    drawn: Option<usize>,
    read: Option<Read>,
    /// The part the material was last taken from.
    part: Option<String>,
    material: Option<u16>,
    /// What the material uses the picture for.
    sheet: Option<String>,
    shows: Option<Shows>,
    /// The face that is picked, the one the pointer is on over the model,
    /// and the one it is on over the picture.
    picked: Option<u32>,
    here: Option<u32>,
    there: Option<u32>,
    marked: [Option<Marked>; 3],
    /// What is picked comes near on the model, once.
    pub near: Option<bool>,
    close: bool,
}

impl Default for Lay {
    fn default() -> Self {
        Self {
            view: View::default(),
            // A press on the model or on the picture is what the pane is for.
            ways: Ways { picks: true, ..Ways::default() },
            drawn: None,
            read: None,
            part: None,
            material: None,
            sheet: None,
            shows: None,
            picked: None,
            here: None,
            there: None,
            marked: [None, None, None],
            near: None,
            close: false,
        }
    }
}

/// The material to show: the one that is kept while the piece has it, else
/// the one with the most to it.
fn settled(kept: Option<u16>, made: &[Made]) -> Option<usize> {
    let kept = kept.and_then(|k| made.iter().position(|m| m.material == k));
    kept.or_else(|| made.iter().position(|m| !m.sheets.is_empty())).or_else(|| (!made.is_empty()).then_some(0))
}

/// The one of `sheets` that is used for `name`, else the first.
fn sheet_of<'a>(sheets: &'a [Sheet], name: Option<&str>) -> Option<&'a Sheet> {
    sheets.iter().find(|s| Some(s.name.as_str()) == name).or_else(|| sheets.first())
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

/// The line under the picture.
fn said(sheet: &Sheet, laid: &Laid, look: Look) -> String {
    let [w, h] = laid.size;
    let pieces = laid.pieces();
    let of = format!("{} faces in {} {}", thousands(laid.faces()), thousands(pieces), if pieces == 1 { "piece" } else { "pieces" });
    let look = match look {
        Look::Stretch => ". Red has wider pixels than usual here, blue has narrower ones",
        _ => "",
    };
    format!("{w} \u{d7} {h}. {}. {of}{look}", repeats(sheet.tile))
}

impl Lay {
    /// Its pane is in sight.
    pub(super) fn live(&self, ui: &Ui) -> bool {
        self.drawn.is_some_and(|at| at + 1 >= ui.frame_count())
    }

    /// A press on the model picks a face.
    pub(super) fn picks(&self, ui: &Ui, bench: Bench) -> bool {
        self.ways.picks && matches!(bench, Bench::Looks | Bench::Damage) && self.live(ui)
    }

    /// How the model is drawn instead, while squares or colours are asked
    /// for, and what tells one from another.
    pub(super) fn shown(&self, cx: &mut Cx<'_, '_>) -> Option<(String, Shown)> {
        let shows = self.shows.as_ref().filter(|_| self.ways.look != Look::Own && self.live(cx.ui))?;
        let laid = shows.laid.clone();
        let key = format!("{:?}|{}|{:?}|{:?}", self.ways.look, laid.material, laid.size, laid.tile);
        let squares = cx.app.bitmap_preview.checker(laid.size);
        Some((key, Shown { laid, look: self.ways.look, squares }))
    }

    /// The pointer is over `face` of the model, or over none.
    pub(super) fn over(&mut self, face: Option<(u32, u16)>) {
        self.here = face.map(|(face, _)| face);
    }

    /// Picks `face` of the model, whose material comes with it.
    pub(super) fn pick(&mut self, face: Option<(u32, u16)>, part: Option<&str>) {
        self.picked = face.map(|(face, _)| face);
        if let Some((_, material)) = face {
            self.material = Some(material);
        }
        // The part that was pressed with it does not bring its first one.
        self.part = part.map(str::to_owned);
    }

    /// What is lit on the model.
    pub(super) fn on_model(&mut self, ui: &Ui, over: &Over, on: &Skinned, camera: &Camera, aspect: f32) {
        if !self.live(ui) {
            return;
        }
        let faces = [self.picked, self.here, self.there];
        for (n, face) in faces.into_iter().enumerate() {
            let Some(face) = face else { continue };
            if let Some(m) = self.mark(n, face, Some(on)) {
                over.wash(&on.front(&m.faces, camera, aspect), if n == 0 { t::MESH_FACE } else { t::MESH_UNDER });
                over.lines(&on.seen(&m.rim, camera, aspect), if n == 0 { t::MARK } else { t::KEYFRAME }, true);
            }
        }
    }

    /// What to look at from near, or all of it, when that was asked for.
    pub(super) fn looks_at(&mut self, on: &Skinned) -> Option<Option<([f32; 3], [f32; 3])>> {
        let near = self.near.take()?;
        let faces = self.picked.filter(|_| near).map(|n| self.with(n));
        Some(faces.and_then(|f| on.bounds(&f)))
    }

    fn with(&self, face: u32) -> Vec<u32> {
        self.shows.as_ref().map_or_else(|| vec![face], |s| s.laid.with(face, self.ways.whole))
    }

    /// The lines of `face` in place `n`, found once. A face of another
    /// material has none on this picture.
    fn mark(&mut self, n: usize, face: u32, on: Option<&Skinned>) -> Option<&Marked> {
        let laid = &self.shows.as_ref()?.laid;
        let whole = self.ways.whole;
        let held = self.marked[n].as_ref().filter(|m| (m.face, m.whole) == (face, whole));
        if held.is_none_or(|m| m.rim.is_empty() && on.is_some()) {
            let faces = laid.with(face, whole);
            let rim = on.map(|on| on.rim(&faces)).unwrap_or_default();
            self.marked[n] = Some(Marked { face, whole, lies: laid.lie(&faces), on_picture: laid.round(face, whole), rim, faces });
        }
        self.marked[n].as_ref()
    }

    /// Reads what is shown of `piece`: its materials, and the picture of the
    /// one that is picked.
    pub(super) fn follow(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &Desk, piece: &Arc<Piece>) {
        self.drawn = Some(cx.ui.frame_count());
        let tags = cx.app.shown_tags().rev();
        if self.read.as_ref().is_none_or(|r| r.tags != tags || !Arc::ptr_eq(&r.piece, piece)) {
            // Its triangles are numbered anew.
            if self.read.as_ref().is_none_or(|r| !Arc::ptr_eq(&r.piece, piece)) {
                (self.picked, self.here, self.there) = (None, None, None);
            }
            self.shows = None;
            self.read = Some(Read { piece: piece.clone(), tags, made: cx.app.model_materials(piece) });
        }
        if self.part != desk.part {
            self.part.clone_from(&desk.part);
            let version = desk.part.as_ref().and_then(|p| piece.picked.iter().find(|(region, _)| region == p)).map(|(_, v)| v.clone());
            if let (Some(part), Some(version)) = (&desk.part, version) {
                let first = cx.app.model_part_shaders(f.tag, part, &version).first().map(|(m, _)| *m as u16);
                if first.is_some() {
                    self.material = first;
                }
            }
        }
        let Some(read) = &self.read else { return };
        let Some(made) = settled(self.material, &read.made).map(|n| &read.made[n]) else {
            self.shows = None;
            return;
        };
        self.material = Some(made.material);
        let sheet = sheet_of(&made.sheets, self.sheet.as_deref());
        let (bitmap, tile) = (sheet.map(|s| (s.bitmap, s.image)), sheet.and_then(|s| s.tile).unwrap_or_default());
        if self.shows.as_ref().is_none_or(|s| (s.bitmap, s.tile, s.material) != (bitmap, tile, made.material)) {
            let picture = bitmap.ok_or_else(|| "The material has no picture".to_owned());
            let picture = picture.and_then(|(id, image)| cx.app.bitmap_picture(id, image)).map(Arc::new);
            let across = picture.as_ref().map_or(BLANK, |p| [p.width.max(1), p.height.max(1)]);
            let laid = Arc::new(Laid::new(piece, made.material, tile, across));
            self.picked = self.picked.filter(|n| laid.has(*n));
            self.marked = [None, None, None];
            let usual = picture.as_ref().map_or(1.0, |p| bright::usual(p));
            self.shows = Some(Shows { bitmap, tile, material: made.material, picture, usual, solid: None, laid });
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

    /// Draws the pane.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &Desk, piece: Option<Arc<Piece>>) {
        let (ui, room) = (cx.ui, cx.room);
        let Some(piece) = piece else {
            feedback::empty(ui, "model-lay-none", Icon::Picture, "The model is not drawn yet", "What it is made of shows here", None, room);
            return;
        };
        self.follow(cx, f, desk, &piece);
        let made = self.read.as_ref().map(|r| r.made.clone()).unwrap_or_default();
        let Some(now) = settled(self.material, &made) else {
            feedback::empty(ui, "model-lay-bare", Icon::Picture, "Nothing it shows has a material", "Pick a version of a part that draws something", None, room);
            return;
        };
        let [x, y] = ui.cursor_screen_pos();
        self.tools(cx, room[0], &made, now);
        ui.set_cursor_screen_pos([x, y + size::PANE_TOOLS]);
        let sheet = sheet_of(&made[now].sheets, self.sheet.as_deref()).cloned();
        self.easel(cx, [room[0], (room[1] - size::PANE_TOOLS - size::ROW).max(LEAST)]);
        let Some(shows) = &self.shows else { return };
        match (&sheet, &shows.picture) {
            (Some(sheet), Ok(_)) => words_in(ui, &said(sheet, &shows.laid, self.ways.look)),
            (_, Err(why)) => words_in(ui, &format!("{why}. How its faces lie is as it would be on a square")),
            _ => {}
        }
    }

    /// The row over it: which picture, how it is looked at, and the picture
    /// itself.
    fn tools(&mut self, cx: &mut Cx<'_, '_>, width: f32, made: &[Made], now: usize) {
        let ui = cx.ui;
        let sheets = &made[now].sheets;
        let on = sheets.iter().position(|s| Some(s.name.as_str()) == self.sheet.as_deref()).unwrap_or(0);
        let right = 2.0 * size::TOOL + bar::NEXT;
        bar::pane_tools(ui, width, right, |end| match end {
            End::Left => {
                let names: Vec<&str> = made.iter().map(|m| if m.shader.is_empty() { "No material" } else { short(&m.shader) }).collect();
                let tip = Tip::new("Material", "Which of its materials this is about. Picking a part or a face brings its own");
                if let Some(n) = Combo::new("model-lay-material", tip, names[now], MATERIAL_W).bar().icon(Icon::Material).choose(ui, &names, now) {
                    (self.material, self.picked) = (Some(made[n].material), None);
                }
                bar::next(ui);
                let names: Vec<&str> = sheets.iter().map(|s| s.name.as_str()).collect();
                let none = names.is_empty().then_some("The material has no picture");
                let tip = Tip::new("Picture", "Which of the material's pictures. A model has one place on a picture for each corner, and all of them use it");
                if let Some(n) = Combo::new("model-lay-picture", tip, names.get(on).copied().unwrap_or("None"), PICTURE_W).bar().off(none).choose(ui, &names, on) {
                    self.sheet = Some(sheets[n].name.clone());
                }
                bar::gap(ui);
                unwrap::tools(ui, &mut self.ways, None);
                bar::gap(ui);
                unwrap::pick_tools(ui, &mut self.ways, None);
            }
            End::Right => {
                let none = (self.picked.is_none() && !self.close).then_some("Pick a face first");
                let tip = "Brings the picked face near, on the picture and on the model. Off shows all of it";
                if Tool::new("model-lay-near", Icon::Fit, "Look at it", tip).key(Bound::None).switch(self.close).off(none).show(ui) {
                    self.close = !self.close;
                    self.near = Some(self.close);
                    self.go();
                }
                bar::next(ui);
                let bitmap = sheets.get(on).map(|s| s.bitmap);
                let none = bitmap.is_none().then_some("The material has no picture");
                if Tool::new("model-lay-open", Icon::Open, "Open the picture", "Opens it in a tab, to paint on or to change").key(Bound::None).off(none).show(ui)
                    && let Some(bitmap) = bitmap
                {
                    cx.actions.push(Action::OpenDoc(Doc::Tag(bitmap)));
                }
            }
        });
    }

    /// The picked face in the middle of the picture, or all of the picture.
    fn go(&mut self) {
        let face = self.picked.filter(|_| self.close);
        let Some(lines) = face.and_then(|n| self.mark(0, n, None)).map(|m| m.on_picture.clone()) else {
            return self.view.fit();
        };
        let ends: Vec<[f32; 2]> = lines.into_iter().flatten().collect();
        if !ends.is_empty() {
            self.view.go([0, 1].map(|i| {
                let (lo, hi) = ends.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[i]), hi.max(p[i])));
                (lo + hi) * 0.5
            }));
        }
    }

    fn easel(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        let ui = cx.ui;
        let on = |m: Option<&Marked>| m.map(|m| (m.on_picture.clone(), m.lies.clone())).unwrap_or_default();
        let (picked, picked_faces) = self.picked.map(|n| on(self.mark(0, n, None))).unwrap_or_default();
        let (mut lit, mut lit_faces) = self.here.map(|n| on(self.mark(1, n, None))).unwrap_or_default();
        let (there, there_faces) = self.there.map(|n| on(self.mark(2, n, None))).unwrap_or_default();
        lit.extend(there);
        lit_faces.extend(there_faces);
        let bright = cx.app.model_view.wearing.bright;
        let Some(shows) = &mut self.shows else { return };
        let picture = shows.solid(bright).and_then(|p| cx.studio.map_list.picture(cx.gpu, "model-lay", &p));
        let laid = &shows.laid;
        let checker = (self.ways.look == Look::Checker).then(|| cx.app.bitmap_preview.checker(laid.size));
        let checker = checker.and_then(|p| cx.studio.map_list.picture(cx.gpu, "model-lay-squares", &p));
        let lies = Unwrapped { size: laid.size, faces: &laid.faces_round, pieces: &laid.pieces_round, stretched: &laid.stretched, checker, picked: &picked, lit: &lit, picked_faces: &picked_faces, lit_faces: &lit_faces, ..Unwrapped::default() };
        let tip = Tip::new("The picture", "Its faces lie on it. Press one to see it on the model too, again for the next one there");
        let easel = Easel { id: "model-lay-easel", tip, picture, size: laid.size, around: false, grid: None };
        let marks: Vec<Mark<'_>> = lies.marks(&self.ways);
        let hit = easel.show(ui, room, &mut self.view, |_| marks);
        let looks = self.ways.picks && hit.touch.hovered && !hit.moving;
        self.there = laid.next_at(hit.at, None).filter(|_| looks);
        if looks && hit.touch.clicked {
            self.picked = laid.next_at(hit.at, self.picked);
        }
    }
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
    fn how_often_it_repeats_is_said_in_words() {
        let tile = |x, y, from| Some(Tile { times: [x, y], from });
        assert_eq!(repeats(tile(1.0, 1.0, [0.0; 2])), "Goes once across and down");
        assert_eq!(repeats(tile(4.0, 2.5, [0.0; 2])), "Goes 4 times across and 2.5 times down");
        assert_eq!(repeats(tile(1.0, 3.0, [0.25, 0.0])), "Goes once across and 3 times down, moved by 0.25 and 0");
        assert!(repeats(None).contains("doesn't say"));
        assert_eq!((number(-0.0001), number(10.0)), ("0".to_owned(), "10".to_owned()));
    }
}
