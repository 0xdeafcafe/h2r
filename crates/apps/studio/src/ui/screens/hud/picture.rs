//! The picture: what is drawn as it is now, as it was before any edit, as
//! the game shows it, or how the two differ. On the first its pieces are
//! picked, moved and sized.

use std::sync::Arc;

use dear_imgui_rs::TextureId;
use hud_edit::place::Frame;

use super::over::{self, Ground, Rule};
use super::{COPIES, DELETES, Desk, Facts, shape, typing};
#[cfg(feature = "native")]
use crate::app::picture_actions::Subject;
use crate::app::art_reads::READING;
use crate::app::map_pack::Picture;
use crate::app::menus::{MenusAction, measure};
use crate::app::pieces::{Front, Piece, SIZE, Show, Sort, key_of};
use crate::app::shapes::Sheet;
use crate::app::ui_screens::edit::EditAction;
use crate::app::ui_screens::scene::Step;
use crate::app::{Action, App, Pick};
use crate::ui::kit::bar;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::flat::{self, Flat, Hit, Part, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens as t;
use crate::ui::kit::tokens::{size, space};
use crate::ui::picture_actions;
use crate::ui::screens::menus;
use crate::ui::screens::parts::{on_glass, open_tag};
use crate::ui::shell::Cx;

/// What the GPU has the picture as.
const KEY: &str = "hud-picture";
const SHEET: &str = "hud-shapes";
const LAYERS: &str = "hud-layers";
/// Why a piece is not moved while the layers stand apart.
const APART: &str = "The layers stand apart. Put them back together to move it";
const MENU: &str = "##hud-piece-menu";

#[derive(Default)]
pub(super) struct Canvas {
    pub view: flat::View,
    /// What was looked at of every shape, while one is shown, or of the one
    /// while every shape is.
    other: flat::View,
    every: bool,
    /// The shape of the window the piece picked was last pressed in.
    window: usize,
    /// The drawing on the GPU, by what it is of and its number.
    shown: Option<((Front, Show, u64), Arc<Picture>)>,
    /// How the layers are looked at while they stand apart.
    layers: flat::View,
    /// A drag has sent its first step.
    dragging: bool,
    /// Parts of the menu's 3D scene are still to come.
    waits: bool,
    backdrop_note: Option<String>,
    /// The words that are typed over the picture.
    typing: typing::Typing,
}

/// What stands in the document, or why nothing does.
struct Drawn {
    picture: Option<TextureId>,
    why: String,
    size: [f32; 2],
}

fn frame_of(app: &mut App, front: &Front) -> (&'static str, [f32; 4]) {
    if front.is_hud() {
        let r = Frame::for_mode(app.flat_mode(front)).rect();
        return ("Where the HUD is held", [r.x0, r.y0, r.x1, r.y1]);
    }
    ("Every television shows this much", app.menu_safe())
}

/// What kind of thing `p` is, and the words it draws.
fn does(p: &Piece) -> String {
    match (&p.text, p.sort.words().0) {
        (Some(text), kind) => format!("{kind}. {}", text.split_whitespace().collect::<Vec<_>>().join(" ")),
        (None, kind) => kind.to_owned(),
    }
}

/// What the line round `p` says: a check under the mouse (`hot`) is about
/// it, the checks warn of it, or the state does not draw it. The checks are
/// of the shape shown (`now`).
fn tone(f: &Facts, hot: &[String], p: &Piece, now: bool) -> Tone {
    if hot.contains(&p.id) {
        Tone::Lit
    } else if now && f.checks.iter().any(|c| c.warning && c.pieces.contains(&p.id)) {
        Tone::Wrong
    } else if p.part.is_some() && f.piece().is_some_and(|on| on.id != p.id && on.part == p.part) {
        // The rest of the part that is picked goes with it.
        Tone::Lit
    } else if !p.drawn {
        Tone::Faint
    } else {
        Tone::Plain
    }
}

/// Where the pieces of the HUDs drawn with this one are.
fn beside(app: &mut App, front: &Front) -> Vec<[f32; 4]> {
    let shot = if matches!(front, Front::Hud(_)) { app.hud.shot() } else { None };
    let placed = shot.into_iter().flat_map(|s| &s.picture.placed);
    placed.filter(|p| p.hud != 0 && p.shown).filter_map(|p| p.rect).map(|r| [r.x0, r.y0, r.x1, r.y1]).collect()
}

/// A part of the sheet of every shape: which cell, which of its pieces, and
/// what the picture calls it and says of it.
struct InCell {
    cell: usize,
    spot: usize,
    id: String,
    does: String,
}

/// `hit` on the sheet as one on the picture of one shape. Nothing for a
/// drag in a cell that is not of the shape shown yet.
fn in_one(sheet: &Sheet, all: &[InCell], pieces: &[Piece], now: hud_edit::Mode, hit: Hit) -> Option<Hit> {
    let of = |n: usize| {
        let part = all.get(n)?;
        let cell = &sheet.cells[part.cell];
        let spot = &cell.spots[part.spot];
        Some((cell, spot, pieces.iter().position(|p| p.id == spot.piece.id)?))
    };
    Some(match hit {
        Hit::Pick(Some(n)) => Hit::Pick(Some(of(n)?.2)),
        Hit::Menu(Some(n)) => Hit::Menu(Some(of(n)?.2)),
        Hit::Open(n) => Hit::Open(of(n)?.2),
        Hit::Nudge { part, by, sizes, again } => Hit::Nudge { part: of(part)?.2, by, sizes, again },
        Hit::Put { part, at, done } => {
            let (cell, spot, part) = of(part)?;
            if cell.mode != now {
                return None;
            }
            Hit::Put { part, at: spot.back(at), done }
        }
        Hit::Pick(None) | Hit::Menu(None) | Hit::Widen { .. } | Hit::Wrong(_) => hit,
    })
}

impl Canvas {
    /// Keep a place to look from for one shape and another for them all.
    fn turn(&mut self, every: bool) {
        if self.every != every {
            self.every = every;
            std::mem::swap(&mut self.view, &mut self.other);
            self.view.snaps = self.other.snaps;
            self.other.edge = false;
        }
    }

    /// Every shape at once. The piece picked is taken hold of in the cell
    /// it was pressed in, whose shape is then the one shown.
    fn sheet(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, sheet: &Arc<Sheet>) {
        let now = cx.app.flat_mode(&f.front);
        let home = sheet.cell(self.window, now).unwrap_or(0);
        let named = |cell: usize, spot: usize| {
            let p = &sheet.cells[cell].spots[spot].piece;
            InCell { cell, spot, id: format!("{cell}-{}", p.id), does: format!("{}, {}", does(p), sheet.cells[cell].name) }
        };
        let all: Vec<InCell> = sheet.cells.iter().enumerate().flat_map(|(c, cell)| (0..cell.spots.len()).map(move |s| (c, s))).map(|(c, s)| named(c, s)).collect();
        let spot = |part: &InCell| &sheet.cells[part.cell].spots[part.spot];
        let hot = std::mem::take(&mut desk.hot);
        let parts: Vec<Part<'_>> = all
            .iter()
            .map(|part| {
                let (at, p) = (spot(part).at(), &spot(part).piece);
                let tone = tone(f, &hot, p, sheet.cells[part.cell].mode == now);
                Part { id: &part.id, name: &p.name, does: &part.does, at, stays: f.off().or(p.stays), keeps: f.off().or(p.keeps), tone }
            })
            .collect();
        let safe = cx.app.menus.safe;
        // Among several each says which it is, with its safe area or without.
        let marked = sheet.cells.iter().filter(|_| safe || self.every);
        let frames: Vec<flat::Frame<'_>> = marked.map(|c| flat::Frame { name: &c.name, at: if safe { c.frame } else { c.whole }, below: Some(c.whole) }).collect();
        let picked = f.piece().and_then(|p| all.iter().position(|part| part.cell == home && spot(part).piece.id == p.id));
        let rule = over::measures(cx, &self.view).then(|| {
            let mine = |part: &InCell| part.cell == home;
            let under = self.view.over().filter(|n| cx.ui.io().key_alt() && Some(*n) != picked).and_then(|n| all.get(n)).filter(|part| mine(part));
            let screen = sheet.cells[home].whole;
            let ground = Ground {
                at: picked.map(|n| spot(&all[n]).at()),
                others: all.iter().enumerate().filter(|(n, part)| mine(part) && Some(*n) != picked && spot(part).piece.drawn).map(|(_, part)| spot(part).at()).collect(),
                to: under.map(|part| spot(part).at()),
                screen,
                middle: over::middle(screen, now),
                moved: picked.map_or([0.0; 2], |n| spot(&all[n]).moved()),
            };
            Rule::of(cx.app, f, &ground)
        });
        let distances = rule.as_ref().map(Rule::distances).unwrap_or_default();
        // The checks are of the part of a split screen that is shown.
        let marks = over::marks(&f.checks, |check| {
            let first = check.pieces.first()?;
            Some(sheet.cells[home].spots.iter().find(|s| s.piece.id == *first)?.moved())
        });
        let wrongs = over::wrongs(&marks, &f.checks);
        let picture = if self.every && matches!(&f.front, Front::Hud(_)) {
            self.level_ground(cx).and_then(|source| cx.app.hud_sheet_on_still(sheet, source))
        } else {
            self.over_still(cx, &f.front, [sheet.picture.width, sheet.picture.height], Show::Now)
        };
        let flat = Flat {
            id: SHEET,
            picture: cx.studio.map_list.picture(cx.gpu, SHEET, picture.as_ref().unwrap_or(&sheet.picture)),
            words: "It could not be drawn",
            size: sheet.size(),
            parts: &parts,
            picked,
            frames: &frames,
            outlines: desk.outlines,
            beside: &[],
            held: picked.and_then(|n| spot(&all[n]).held()),
            wrongs: &wrongs,
            measure: rule.as_ref().map(|r| r.measure(&distances)),
        };
        self.typing.at = picked.map(|n| spot(&all[n]).at());
        for hit in flat.show(cx.ui, cx.room, &mut self.view) {
            if let Hit::Pick(Some(n)) | Hit::Menu(Some(n)) = hit
                && let Some(cell) = all.get(n).map(|part| &sheet.cells[part.cell])
            {
                self.window = cell.window;
                if f.shapes() {
                    shape(cx, cell.mode);
                }
            }
            if let Hit::Wrong(n) = hit {
                over::press(cx, f, desk, marks[n].check);
            } else if let Some(hit) = in_one(sheet, &all, &f.pieces, now, hit) {
                self.answer(cx, f, desk, hit);
            }
        }
    }

    /// Our own drawing `show`, on the GPU.
    fn ours(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, show: Show) -> Option<TextureId> {
        if let Some(picture) = self.over_still(cx, &f.front, SIZE.map(|v| v as u32), show) {
            return cx.studio.map_list.picture(cx.gpu, KEY, &picture);
        }
        let before = show == Show::Before;
        let of = |rev: u64, width: u32, height: u32, rgba: &[u8], kept: &mut Option<((Front, Show, u64), Arc<Picture>)>| {
            if kept.as_ref().is_none_or(|((front, at, n), _)| (*at, *n) != (show, rev) || *front != f.front) {
                *kept = Some(((f.front.clone(), show, rev), Arc::new(Picture { width, height, rgba: rgba.to_vec() })));
            }
        };
        if let Front::Package(name) = &f.front {
            cx.app.package_draw(name, before);
            let drawn = cx.app.package_huds.drawn(before)?.ok()?;
            let c = &drawn.shot.canvas;
            of(drawn.rev, c.width, c.height, &c.rgba, &mut self.shown);
        } else if f.front.is_hud() {
            let shot = if before { cx.app.hud.before() } else { cx.app.hud.shot() }?;
            let c = &shot.picture.canvas;
            of(shot.rev, c.width, c.height, &c.rgba, &mut self.shown);
        } else {
            let shot = if before { cx.app.ui_screens.before() } else { cx.app.ui_screens.shot() }?;
            let c = &shot.canvas;
            of(shot.rev, c.width, c.height, &c.rgba, &mut self.shown);
        }
        let (_, picture) = self.shown.as_ref()?;
        cx.studio.map_list.picture(cx.gpu, KEY, picture)
    }

    fn over_still(&mut self, cx: &mut Cx<'_, '_>, front: &Front, size: [u32; 2], show: Show) -> Option<Arc<Picture>> {
        if !matches!(front, Front::Hud(_)) {
            return None;
        }
        if show == Show::Now && let Some(game) = cx.app.hud_on_game(front, size) {
            return Some(game);
        }
        let source = self.level_ground(cx)?;
        cx.app.hud_on_still(front, size, source, show == Show::Before)
    }

    fn level_ground(&mut self, cx: &mut Cx<'_, '_>) -> Option<Arc<Picture>> {
        let (source, note) = cx.app.hud_design_ground(cx.gpu);
        self.backdrop_note = note;
        source
    }

    fn drawn(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, show: Show) -> Drawn {
        if !show.of_game() {
            let picture = self.ours(cx, f, show);
            let why = if cx.app.flat_reads(&f.front) { READING } else { "It could not be drawn" };
            return Drawn { picture, why: why.into(), size: SIZE };
        }
        match cx.app.board.taken() {
            None => Drawn { picture: None, why: "The game is taking its picture".into(), size: SIZE },
            Some(Err(why)) => Drawn { picture: None, why: why.clone(), size: SIZE },
            Some(Ok(taken)) => {
                let picture = cx.studio.map_list.picture(cx.gpu, KEY, &taken.picture);
                let wide = taken.picture.width as f32 / taken.picture.height.max(1) as f32;
                Drawn { picture, why: "The picture could not be shown".into(), size: [(SIZE[1] * wide).round(), SIZE[1]] }
            }
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, area: Area) {
        let ui = cx.ui;
        let (corner, _) = area.corners();
        self.backdrop_note = None;
        // One part of a menu's 3D scene a frame, so the window keeps moving.
        self.waits = f.front.is_menu() && cx.app.menu_scene_step() != Step::Done;
        if self.waits {
            crate::perf::keep_drawing("menu scene");
        }
        let show = if desk.peek { Show::Before } else { cx.app.board.show };
        if let Some(p) = desk.type_over.take().and_then(|id| f.pieces.iter().find(|p| p.id == id))
            && (cx.app.menus.apart || !self.typing.open(cx, f, p))
        {
            desk.type_it = true;
            cx.show_pane("properties");
        }
        if show == Show::Now && cx.app.menus.apart {
            self.apart(cx, f, desk);
            self.context(cx, f, desk);
            return crate::ui::kit::touch::end_at(ui, corner);
        }
        let sheet = if desk.peek { None } else { cx.app.flat_shapes(&f.front) };
        self.turn(sheet.is_some() && cx.app.shapes_shown());
        self.view.edge = !self.every && show == Show::Now;
        if let Some(sheet) = sheet {
            self.sheet(cx, f, desk, &sheet);
            self.context(cx, f, desk);
            self.typing.draw(cx, f, &self.view, corner);
            self.says(cx, f, corner, show);
            return crate::ui::kit::touch::end_at(ui, corner);
        }
        let drawn = self.drawn(cx, f, show);
        let live = show == Show::Now;
        let words: Vec<String> = f.pieces.iter().map(does).collect();
        let hot = std::mem::take(&mut desk.hot);
        let beside = if live { beside(cx.app, &f.front) } else { Vec::new() };
        let parts: Vec<Part<'_>> = f
            .pieces
            .iter()
            .zip(&words)
            .map(|(p, does)| Part { id: &p.id, name: &p.name, does, at: p.at, stays: f.off().or(p.stays), keeps: f.off().or(p.keeps), tone: tone(f, &hot, p, true) })
            .collect();
        let (name, at) = frame_of(cx.app, &f.front);
        let frames = [flat::Frame { name, at, below: Some([0.0, 0.0, drawn.size[0], drawn.size[1]]) }];
        let rule = (live && over::measures(cx, &self.view)).then(|| {
            let under = self.view.over().filter(|n| ui.io().key_alt() && Some(*n) != f.picked).and_then(|n| f.pieces.get(n));
            let ground = Ground {
                at: f.piece().map(|p| p.at),
                others: f.pieces.iter().enumerate().filter(|(n, p)| Some(*n) != f.picked && p.drawn).map(|(_, p)| p.at).collect(),
                to: under.map(|p| p.at),
                screen: measure::screen(&f.front, cx.app.flat_mode(&f.front)),
                middle: [0.0; 2],
                moved: [0.0; 2],
            };
            Rule::of(cx.app, f, &ground)
        });
        let distances = rule.as_ref().map(Rule::distances).unwrap_or_default();
        let marks = if live { over::marks(&f.checks, |_| Some([0.0; 2])) } else { Vec::new() };
        let wrongs = over::wrongs(&marks, &f.checks);
        let sheet = Flat {
            id: "hud",
            picture: drawn.picture,
            words: &drawn.why,
            size: drawn.size,
            parts: if live { &parts } else { &[] },
            picked: f.picked.filter(|_| live),
            frames: if show.of_game() || !cx.app.menus.safe { &[] } else { &frames },
            outlines: desk.outlines,
            beside: &beside,
            held: f.piece().and_then(|p| p.held).filter(|_| live),
            wrongs: &wrongs,
            measure: rule.as_ref().map(|r| r.measure(&distances)),
        };
        self.typing.at = f.piece().map(|p| p.at);
        let hits = sheet.show(ui, cx.room, &mut self.view);
        for hit in hits {
            match hit {
                Hit::Wrong(n) => over::press(cx, f, desk, marks[n].check),
                hit => self.answer(cx, f, desk, hit),
            }
        }
        if live {
            self.land(cx, f, corner);
        }
        self.context(cx, f, desk);
        self.typing.draw(cx, f, &self.view, corner);
        self.says(cx, f, corner, show);
        crate::ui::kit::touch::end_at(ui, corner);
    }

    /// What is carried from the Kit goes where the pointer is: an icon on the
    /// piece there, the smallest where several are.
    fn land(&self, cx: &mut Cx<'_, '_>, f: &Facts, corner: [f32; 2]) {
        let [x, y] = cx.ui.io().mouse_pos();
        let area = |p: &Piece| (p.at[2] - p.at[0]) * (p.at[3] - p.at[1]);
        let under = f.pieces.iter().filter(|p| {
            let (a, b) = self.view.on_screen(corner, cx.room, &p.at);
            p.drawn && (a[0]..b[0]).contains(&x) && (a[1]..b[1]).contains(&y)
        });
        let over = under.min_by(|a, b| area(a).total_cmp(&area(b))).map(|p| p.id.clone());
        let (a, b) = self.view.on_screen(corner, cx.room, &[0.0, 0.0, SIZE[0], SIZE[1]]);
        let at = [(x - a[0]) / (b[0] - a[0]).max(1.0) * SIZE[0], (y - a[1]) / (b[1] - a[1]).max(1.0) * SIZE[1]];
        menus::kit::land(cx, &f.front, over, at, corner, &self.view);
    }

    /// The layers apart from each other, the lowest at the left foot. Its
    /// pieces are picked there, and moved in the picture.
    fn apart(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk) {
        let Some((layers, stack)) = cx.app.menus_apart(&f.front).zip(cx.app.menus_stack(&f.front)) else {
            let why = if cx.app.flat_reads(&f.front) { READING } else { "It has nothing to draw" };
            Flat { id: LAYERS, words: why, size: SIZE, ..Flat::default() }.show(cx.ui, cx.room, &mut self.layers);
            return;
        };
        let hot = std::mem::take(&mut desk.hot);
        let near = |n: usize| {
            let on = f.picked.filter(|on| stack.over[*on].contains(&n) || stack.under[*on].contains(&n));
            if on.is_some() { Tone::Lit } else { tone(f, &hot, &f.pieces[n], true) }
        };
        let all: Vec<(usize, [f32; 4], String)> = layers.parts.iter().filter(|(n, _)| *n < f.pieces.len()).map(|(n, at)| (*n, *at, super::tree::covers(&f.pieces, &stack, *n))).collect();
        let parts: Vec<Part<'_>> = all
            .iter()
            .map(|(n, at, does)| Part { id: &f.pieces[*n].id, name: &f.pieces[*n].name, does, at: *at, stays: Some(APART), keeps: Some(APART), tone: near(*n) })
            .collect();
        let names: Vec<String> = (0..layers.sheets.len()).map(|n| format!("Layer {}", n + 1)).collect();
        let frames: Vec<flat::Frame<'_>> = names.iter().zip(&layers.sheets).map(|(name, at)| flat::Frame { name, at: *at, below: None }).collect();
        let flat = Flat {
            id: LAYERS,
            picture: cx.studio.map_list.picture(cx.gpu, LAYERS, &layers.picture),
            words: "It could not be drawn",
            size: [layers.picture.width as f32, layers.picture.height as f32],
            parts: &parts,
            picked: f.picked.and_then(|on| all.iter().position(|(n, ..)| *n == on)),
            frames: &frames,
            outlines: desk.outlines,
            ..Flat::default()
        };
        for hit in flat.show(cx.ui, cx.room, &mut self.layers) {
            let of = |n: usize| all[n].0;
            match hit {
                Hit::Pick(to) => desk.pick(cx, f, to.map(of)),
                Hit::Menu(on) => self.answer(cx, f, desk, Hit::Menu(on.map(of))),
                Hit::Open(_) => {
                    desk.type_it = true;
                    cx.show_pane("properties");
                }
                _ => {}
            }
        }
    }

    /// Fits the picture that is shown.
    pub(super) fn fit(&mut self, app: &App) {
        if app.menus.apart { self.layers.fit() } else { self.view.fit() }
    }

    pub(super) fn whole(&mut self, app: &App) {
        if app.menus.apart { self.layers.whole() } else { self.view.whole() }
    }

    fn answer(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, hit: Hit) {
        match hit {
            Hit::Wrong(_) => {}
            // One of a package's is always picked, as in its list.
            Hit::Pick(None) if matches!(f.front, Front::Package(_)) => {}
            Hit::Pick(to) => {
                desk.pick(cx, f, to);
            }
            Hit::Put { part, at, done } => {
                let run = desk.step(self.dragging);
                let put = f.pieces.get(part).and_then(|p| cx.app.piece_put(&f.front, p, at, run, self.dragging));
                self.dragging = !done && (self.dragging || put.is_some());
                cx.actions.extend(put);
                if done && f.front.is_menu() {
                    cx.actions.push(Action::UiEdit(EditAction::Seal));
                }
            }
            Hit::Nudge { part, by, sizes, again } => {
                let Some(p) = f.pieces.get(part) else { return };
                let by = by.map(|v| v as f32);
                let mut at = p.at;
                for i in 0..2 {
                    at[i + 2] += by[i];
                    if !sizes {
                        at[i] += by[i];
                    }
                    at[i + 2] = at[i + 2].max(at[i] + 1.0);
                }
                let run = desk.step(again);
                cx.actions.extend(cx.app.piece_put(&f.front, p, at, run, again));
            }
            Hit::Open(part) => {
                let Some(p) = f.pieces.get(part) else { return };
                if self.typing.open(cx, f, p) {
                    return;
                }
                match bitmap_of(cx.app, &f.front, p) {
                    Some(path) => open_tag(cx.app, map::FourCC(*b"bitm"), &path, cx.actions),
                    None => {
                        desk.type_it = true;
                        cx.show_pane("properties");
                    }
                }
            }
            Hit::Menu(_) => menu::open_here(cx.ui, MENU),
            // The window is a player's twice over where each has a quarter.
            Hit::Widen { to, .. } => {
                let across = if cx.app.flat_mode(&f.front) == hud_edit::Mode::Quarter { 2.0 } else { 1.0 };
                cx.actions.push(Action::Menus(MenusAction::Own((to * across) as u32)));
            }
        }
    }

    /// The menu of the piece picked, and that of a fault.
    fn context(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk) {
        let ui = cx.ui;
        over::offer(cx, f, desk);
        let Some(_menu) = menu::here(ui, MENU) else { return };
        let Some(p) = f.piece() else {
            if MenuRow::new("hud-menu-fit", "Fit the picture").does("Shows the whole picture").icon(Icon::Fit).key(Bound::Own("F")).show(ui) {
                self.view.fit();
            }
            return;
        };
        if p.text.is_some() && MenuRow::new("hud-menu-type", "Change its words").does("Types them where they stand").icon(Icon::Text).key(Bound::Own("Return")).show(ui) {
            self.typing.open(cx, f, p);
        }
        if MenuRow::new("hud-menu-copy", "Copy it").does(COPIES).icon(Icon::Duplicate).key(Bound::Own("Cmd+D")).off(f.fixed(false)).show(ui) {
            desk.copy(cx, f, false);
        }
        if let (Front::Hud(_), Some(key)) = (&f.front, key_of(&p.id)) {
            let w = cx.app.hud.session.as_ref().and_then(|s| s.hud()?.widget(key)).cloned();
            menu::sub(ui, "hud-menu-hold", "Hold it to", "Counts its place from another corner, and leaves it where it is", f.off(), || {
                for (n, corner) in super::values::CORNERS.iter().enumerate() {
                    let fields = w.as_ref().and_then(|w| crate::app::hud_doc::held_to(w, n as u16));
                    let on = w.as_ref().is_some_and(|w| usize::from(w.anchor()) == n);
                    let off = fields.is_none().then_some("The game does not place it by a corner");
                    if MenuRow::new(&format!("hud-hold-{n}"), corner).does("Leaves it where it is").radio(on).off(off).show(ui)
                        && let Some(fields) = fields
                    {
                        cx.actions.push(Action::HudPut(key, fields, format!("{} held to the {}", p.name, corner.to_lowercase()), None));
                    }
                }
            });
        }
        let off = f.off().or((!p.changed).then_some("It is as it was"));
        if let Front::Package(name) = &f.front {
            super::package::holds(cx, name, p, f.off());
            super::package::back(cx, name, p, f.off());
        } else if MenuRow::new("hud-menu-back", "Put it back").does("Makes the piece as it was before any edit").icon(Icon::Undo).off(off).show(ui) {
            cx.actions.extend(App::piece_put_back(&f.front, p));
        }
        maker(cx, &f.front, p, true);
        menu::rule(ui);
        if MenuRow::new("hud-menu-delete", "Delete").does(DELETES).icon(Icon::Delete).key(Bound::Own("Delete")).danger().off(f.fixed(true)).show(ui) {
            desk.copy(cx, f, true);
        }
    }

    /// What is to be known of the picture, on glass at its corner.
    fn says(&self, cx: &mut Cx<'_, '_>, f: &Facts, corner: [f32; 2], show: Show) {
        let at = corner.map(|v| v + space::ICON);
        let say = |level: Option<Level>, words: &str| on_glass(cx.ui, "hud-says", at, level, &[(words, t::TEXT)]);
        let hud = f.front.is_hud();
        match show {
            Show::Before => {
                if let Some(note) = &self.backdrop_note {
                    say(None, &format!("Before any edit · {note}"));
                } else {
                    say(None, "Before any edit");
                }
            }
            Show::Now if self.every && matches!(f.front, Front::Menu(_)) => {
                say(None, "The game draws the background out to the edges. It is not drawn here");
            }
            Show::Now => {
                let no_fonts = if matches!(f.front, Front::Package(_)) {
                    !cx.app.kit_fonts()
                } else if hud { cx.app.hud.shot().is_some_and(|s| !s.picture.fonts_found) } else { cx.app.ui_screens.shot().is_some_and(|s| !s.from_disc) };
                if self.waits {
                    say(None, "Its 3D scene is loading");
                } else if cx.app.flat_reads(&f.front) {
                    say(None, READING);
                } else if matches!(f.front, Front::Hud(_)) && !self.every && cx.app.board.backdrop_pending() {
                    say(None, "Taking a picture without the game's HUD");
                } else if let Some(note) = &self.backdrop_note {
                    say(None, note);
                } else if no_fonts {
                    say(Some(Level::Warning), if hud { "The disc's fonts were not found: texts are boxes" } else { "Drawn without the disc: its pictures and fonts are stand-ins" });
                }
            }
            Show::Game | Show::Difference => {
                let rev = cx.app.flat_rev(&f.front);
                let Some(Ok(taken)) = cx.app.board.taken() else { return };
                let old = rev.is_some_and(|rev| rev != taken.rev);
                let differs = taken.differs.filter(|_| show == Show::Difference).map(|(n, all)| format!("{n} pixels differ, {:.1} %", n as f64 * 100.0 / all.max(1) as f64));
                match (differs, old) {
                    (_, true) => say(Some(Level::Warning), "Taken before the last change. Press it above to take another"),
                    (Some(words), _) => say(None, &words),
                    _ => {}
                }
            }
        }
    }
}

pub(super) fn maker(cx: &mut Cx<'_, '_>, front: &Front, piece: &Piece, context: bool) {
    let menu_bitmap = front.is_menu().then(|| cx.app.ui_screens.widget_bitmap(&piece.id)).flatten();
    if piece.sort != Sort::Picture && menu_bitmap.is_none() {
        return;
    }
    #[cfg(feature = "native")]
    let (subject, off) = {
        let subject = if front.is_menu() {
            menu_bitmap.map(|(bitmap, image)| {
                Subject::Target(cx.app.bitmap_maker_target(&bitmap, image))
            })
        } else {
            cx.app.hud_maker_subject(front, &piece.id)
        };
        let off = subject.is_none().then_some(if cx.app.hud.own().is_some() {
            "Open the HUD's map to make this picture"
        } else {
            "This piece has no bitmap tag"
        });
        (subject, off)
    };
    #[cfg(not(feature = "native"))]
    let off = None;
    let picked = if context {
        menu::rule(cx.ui);
        picture_actions::choices(cx.ui, off)
    } else {
        bar::gap(cx.ui);
        picture_actions::chooser(cx.ui, "hud-picture-maker", size::TOOL, off).0
    };
    #[cfg(feature = "native")]
    if let (Some(update), Some(subject)) = (picked, subject) {
        cx.actions.push(Action::OpenPictureMaker { subject, update });
    }
    #[cfg(not(feature = "native"))]
    let _ = picked;
}

/// The bitmap `p` draws, by its tag's name.
pub(super) fn bitmap_of(app: &mut App, front: &Front, p: &Piece) -> Option<String> {
    image_of(app, front, p).map(|(path, _)| path)
}

/// The bitmap `p` draws and which image of it. A HUD's piece has one for each
/// shape of the screen, so it answers the first.
fn image_of(app: &mut App, front: &Front, p: &Piece) -> Option<(String, usize)> {
    // The tags of a map the page has open for itself have no page.
    if matches!(front, Front::Package(_)) || (matches!(front, Front::Hud(_)) && app.hud.own().is_some()) {
        return None;
    }
    if front.is_menu() {
        return app.ui_screens.widget_bitmap(&p.id);
    }
    let bitmap = app.hud.session.as_ref()?.hud()?.widget(key_of(&p.id)?)?.bitmap()?;
    app.shown_tags().tag(bitmap).map(|t| (t.name.clone(), 0))
}

/// The state a menu is shown in, and what else it can be shown in.
pub(super) fn states(app: &App) -> (Option<String>, Vec<String>) {
    match &app.ui_screens.pick {
        Some(Pick::Native { screen, state }) => {
            let all = app.ui_screens.all().into_iter().find(|(name, _)| name == screen);
            (Some(state.clone()), all.map(|(_, states)| states).unwrap_or_default())
        }
        Some(Pick::Retail { tag, sample }) => {
            let samples = crate::app::screen_kit::ui_kit::preview::retail_sample::variants(tag).unwrap_or_default();
            (sample.clone(), samples.into_iter().map(str::to_owned).collect())
        }
        None => (None, Vec::new()),
    }
}
