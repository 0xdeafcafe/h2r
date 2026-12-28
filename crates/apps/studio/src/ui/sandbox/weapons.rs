//! Weapon pictures in the HUD designer. A fitting belongs to the weapon
//! and the HUD it is shown in. The pictures are generated and kept locally.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, MouseCursor, TextureId, Ui};

use crate::app::map_pack::Picture;
use crate::app::step_order::Steps;
use crate::app::{App, shortcuts::Command};
use crate::ui::kit::button::{self, Button};
use crate::ui::kit::card::picture;
use crate::ui::kit::easel::{Easel, EaselHit, Mark, View};
use crate::ui::kit::feedback;
use crate::ui::kit::field::{Change, Combo, Number, Vector, search};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{Row as KitRow, Rows};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words;
use crate::ui::kit::{bar, marks};
use crate::ui::shell::Cx;

const GAMES: [&str; 3] = ["Halo", "Halo 2", "Halo 3"];
const SOURCES: [&str; 3] = ["model", "game", "own"];
const SOURCE_NAMES: [&str; 3] = ["From its model", "From the game", "Own picture"];
const GLYPH: [usize; 2] = [36, 16];
const ROW_TEXTURES: &str = "sandbox-weapon-row/";
const INSET_TEXTURE: &str = "sandbox-weapon-inset";

pub(crate) use workspace::hud_design::Fit;

pub struct Row {
    pub label: String,
    pub game: usize,
    pub path: String,
    pub icon: Vec<u8>,
    pub review: bool,
}

type Weapon = (usize, String);
type Fits = [Fit; 3];

#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    weapon: Weapon,
    hud: usize,
}

struct Edit {
    target: Target,
    before: Fits,
    after: Fits,
}

struct Draft {
    target: Target,
    value: Fit,
}

#[derive(Default)]
pub(crate) struct Weapons {
    pub rows: Vec<Row>,
    pub selected: Option<usize>,
    /// The HUD's actual icon box in pixels, when known.
    pub panel: Option<[usize; 2]>,
    pub(super) fits: BTreeMap<Weapon, Fits>,
    /// `fits` as last read or saved.
    kept: BTreeMap<Weapon, Fits>,
    past: Steps<Edit>,
    typed: String,
    open: [Option<bool>; 3],
    pub(super) refused: Option<String>,
    glyphs: RowImages,
    inset: Option<InsetImage>,
    view: View,
    drag: Option<Drag>,
    number: Option<Draft>,
}

impl Weapons {
    pub(super) fn unsaved(&self) -> bool {
        self.fits != self.kept
    }

    pub(super) fn mark_saved(&mut self) {
        self.kept.clone_from(&self.fits);
    }

    pub(super) fn invalidate(&mut self) {
        self.inset=None;
    }

    fn row(&self) -> Option<&Row> {
        self.rows.get(self.selected?)
    }

    fn target(&self, hud: usize) -> Option<Target> {
        let row = self.row()?;
        Some(Target { weapon: (row.game, row.path.clone()), hud: hud.min(GAMES.len() - 1) })
    }

    fn committed(&self, target: &Target) -> Fit {
        self.fits.get(&target.weapon).map_or_else(Fit::default, |fits| fits[target.hud].clone())
    }

    fn fit(&self, target: &Target) -> Fit {
        self.drag
            .as_ref()
            .map(|drag| &drag.draft)
            .into_iter()
            .chain(self.number.as_ref())
            .find(|draft| draft.target == *target)
            .map_or_else(|| self.committed(target), |draft| draft.value.clone())
    }

    fn put(&mut self, weapon: Weapon, fits: Fits) {
        if fits.iter().all(|fit| *fit == Fit::default()) {
            self.fits.remove(&weapon);
        } else {
            self.fits.insert(weapon, fits);
        }
    }

    fn adjust(&mut self, target: Target, fit: Fit, merge: bool, number: impl FnOnce() -> u64) {
        self.drag = None;
        self.number = None;
        let before = self.fits.get(&target.weapon).cloned().unwrap_or_default();
        let mut after = before.clone();
        if fit.same || (before[target.hud].same && fit == Fit::default()) {
            after.fill(fit);
        } else {
            after.iter_mut().for_each(|fit| fit.same = false);
            after[target.hud] = fit;
        }
        if after == before {
            return;
        }
        self.put(target.weapon.clone(), after.clone());
        if merge && self.past.newest().is_some_and(|last| last.step.target == target) {
            if let Some(last) = self.past.join() {
                last.after = after;
                if last.after == last.before {
                    self.past.take(true);
                }
            }
        } else {
            self.past.push(Edit { target, before, after }, number());
        }
    }

    fn step(&mut self, undo: bool, clock: &std::sync::atomic::AtomicU64) -> bool {
        self.drag = None;
        self.number = None;
        let Some(taken) = self.past.take(undo) else {
            return false;
        };
        let edit = taken.step;
        let fits = if undo { &edit.before } else { &edit.after };
        self.put(edit.target.weapon.clone(), fits.clone());
        self.past.took(edit, taken.number, undo, clock);
        true
    }
}

pub(crate) fn fit(app: &App) -> Fit {
    fit_for(app,app.sandbox_design.game)
}

pub(super) fn fit_for(app:&App,game:usize)->Fit{
    let weapons = &app.sandbox_design.weapons;
    weapons.target(game).map_or_else(Fit::default, |target| weapons.fit(&target))
}

pub(crate) fn adjust(app: &mut App, fit: Fit, merge: bool) {
    let hud = app.sandbox_design.game;
    let weapons = &mut app.sandbox_design.weapons;
    let Some(target) = weapons.target(hud) else {
        return;
    };
    let clock = app.tags.step_clock();
    weapons.adjust(target, fit, merge, || crate::app::step_order::next_on(&clock));
}

pub(crate) fn can_undo(app: &App, undo: bool) -> bool {
    app.sandbox_design.weapons.past.can(undo)
}

pub(crate) fn undo(app: &mut App, undo: bool) -> bool {
    let clock = app.tags.step_clock();
    app.sandbox_design.weapons.step(undo, &clock)
}

pub(crate) fn pane(id: &str, cx: &mut Cx<'_, '_>) {
    match id {
        "weapons" => weapons_pane(cx),
        "picture" => {
            let ui = cx.ui;
            Area::here(ui, cx.room).scroll(ui, "sandbox-weapon-fitting", |column| {
                column.put(|_| picture_pane(cx));
                column.put(|_| super::art::picker(cx));
            });
        }
        _ => {}
    }
}

fn matches(row: &Row, game: usize, query: &str) -> bool {
    row.game == game && row.label.to_lowercase().contains(query)
}

/// Keep row textures across frames and release them when the list shrinks.
#[derive(Default)]
struct RowImages {
    count: usize,
    images: HashMap<usize, Arc<Picture>>,
}

impl RowImages {
    fn at(&mut self, index: usize, rgba: &[u8]) -> Option<Arc<Picture>> {
        if rgba.len() != GLYPH[0] * GLYPH[1] * 4 {
            return None;
        }
        let image = self.images.entry(index).or_insert_with(|| row_image(rgba));
        if image.rgba.as_slice() != rgba {
            *image = row_image(rgba);
        }
        Some(image.clone())
    }
}

fn row_image(rgba: &[u8]) -> Arc<Picture> {
    let [width, height] = GLYPH;
    Arc::new(Picture { width: width as u32, height: height as u32, rgba: rgba.to_vec() })
}

fn weapons_pane(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let reading = super::opening::held(cx.app).map(str::to_owned);
    let opening = cx.app.sandbox_design.opening.is_some();
    let state = &mut cx.app.sandbox_design.weapons;
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    dock.search(|bar| search(
        ui, "sandbox-weapon-find", Tip::new("Find a weapon", "Filters the weapons by name"),
        "Find a weapon", &mut state.typed, bar.width(),
    ));
    let query = state.typed.trim().to_lowercase();
    if let Some(detail) = &state.refused {
        dock.top(size::TOOL, |head| {
            let note = words::fit(ui, "Could not hold this weapon", head.width() - 2.0 * space::icon());
            bar::stated(ui, "sandbox-weapon-refused",
                &Tip::new("Weapon unavailable", "The weapon could not be held for the preview").note(detail),
                &note,
            );
        });
    }
    if state.glyphs.count > state.rows.len() {
        for index in state.rows.len()..state.glyphs.count {
            cx.studio.map_list.forget(cx.gpu, &format!("{ROW_TEXTURES}{index}/"));
        }
        let count = state.rows.len();
        state.glyphs.images.retain(|index, _| *index < count);
    }
    state.glyphs.count = state.rows.len();

    let mut chosen = None;
    dock.rest().scroll(ui, "##sandbox-weapon-rows", |column| column.put(|width| Rows::default().within(ui, || {
        let mut any = false;
        for (game, title) in GAMES.into_iter().enumerate() {
            let mut rows = state.rows.iter().enumerate().filter(|(_, row)| matches(row, game, &query)).peekable();
            if rows.peek().is_none() {
                continue;
            }
            any = true;
            let selected = state.row().is_some_and(|row| row.game == game);
            let mut open = state.open[game].unwrap_or(game != 1 || selected) || !query.is_empty();
            form::band(ui, &format!("sandbox-weapons-game-{game}"), title, "", &mut open);
            if query.is_empty() {
                state.open[game] = Some(open);
            }
            if !open && query.is_empty() {
                continue;
            }
            for (index, row) in rows {
                let key = format!("{ROW_TEXTURES}{index}/");
                let texture = state.glyphs.at(index, &row.icon).and_then(|image| cx.studio.map_list.picture(cx.gpu, &key, &image));
                let note = if reading.as_deref() == Some(row.path.as_str()) {
                    "Reading"
                } else if row.review {
                    "Needs review"
                } else {
                    ""
                };
                let hit = glyph_row(ui, index, row, texture, state.selected == Some(index), cx.focused, note);
                if hit && (state.selected != Some(index) || state.refused.is_some()) {
                    chosen = Some(index);
                }
            }
        }
        if !any {
            let words = if state.rows.is_empty() && opening { "Reading the weapons" } else if state.rows.is_empty() { "No weapons available" } else { "No matching weapons" };
            feedback::empty(ui, "sandbox-weapons-empty", Icon::Weapon, words, "", None, [width, size::row() * 4.0]);
        }
    })));
    if let Some(index) = chosen {
        let refused = super::choose(cx.app, index).err();
        let state = &mut cx.app.sandbox_design.weapons;
        state.refused = refused;
        state.inset = None;
        state.drag = None;
        state.number = None;
    }
}

fn glyph_row(ui: &Ui, index: usize, row: &Row, texture: Option<TextureId>, selected: bool, focused: bool, note: &str) -> bool {
    let id = format!("sandbox-weapon-{index}");
    let mut item = KitRow::new(&id, &row.label)
        .list()
        .pitch(size::PROPERTY)
        .picture_in(texture, GLYPH.map(|n| n as f32))
        .icon(Icon::Weapon)
        .selected(selected, focused)
        .does("Holds this weapon in the HUD preview");
    if !note.is_empty() {
        item = item.note(note);
    }
    let hit = item.show(ui);
    hit.clicked || hit.opened
}

pub(super) fn picture_title(app: &App) -> Option<String> {
    Some(app.sandbox_design.weapons.row()?.label.clone())
}

fn picture_pane(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let hud = cx.app.sandbox_design.game;
    let state = &mut cx.app.sandbox_design.weapons;
    let Some(target) = state.target(hud) else {
        feedback::empty(ui, "sandbox-picture-empty", Icon::Picture, "Choose a weapon", "", None, cx.room);
        return;
    };
    if state.number.as_ref().is_some_and(|draft| draft.target != target) {
        state.number = None;
    }
    let mut value = state.fit(&target);
    let was = value.clone();
    picture_fields(ui, &mut value);

    let state = &mut cx.app.sandbox_design.weapons;
    let down = ui.is_mouse_down(MouseButton::Left);
    let cancelled = ui.is_key_pressed_with_repeat(Key::Escape, false) && state.number.is_some();
    let scrubbing = ui.is_mouse_dragging_with_threshold(MouseButton::Left, crate::ui::kit::number::SCRUB_SLOP);
    let settled = crate::ui::kit::number::number_settled();
    if cancelled {
        state.number = None;
    } else if down && !settled && (state.number.is_some() || (scrubbing && value != was)) {
        state.number = Some(Draft { target, value });
    } else if state.number.take().is_some() || value != was {
        adjust(cx.app, value, false);
    }
}

fn picture_fields(ui: &Ui, fit: &mut Fit) {
    let defaults = Fit::default();
    let source = SOURCES.iter().position(|&id| id == fit.source).unwrap_or(0);
    let tip = Tip::new("Picture", "Chooses which picture this HUD shows").key(Bound::Focused("Return, Up, Down"));
    let id = "sandbox-picture-source";
    Property { id, tip, fixed: true, ..Property::default() }.show(ui, |width, _| {
        if let Some(index) = Combo::new(id, tip, SOURCE_NAMES[source], width).change(changed(fit.source != defaults.source)).choose(
            ui,
            &SOURCE_NAMES,
            source,
        ) {
            fit.source = SOURCES[index].to_owned();
        }
    });
    let number = |name, id, does, value: &mut f32, usual, ends, unit| {
        let tip = Tip::new(name, does).key(Bound::Focused("Return, Up, Down"));
        Property { id, tip, fixed: true, ..Property::default() }.show(ui, |width, _| {
            Number::new(id, tip, width).step(1.0, 0).ends(ends).unit(unit).usual(usual).change(changed(*value != usual)).show(ui, value);
        });
    };
    if fit.source=="model" { number("Turn", "sandbox-picture-turn", "Turns the model about its upright axis", &mut fit.turn, defaults.turn, [-180.0, 180.0], "°"); }
    number(
        "Size",
        "sandbox-picture-size",
        "Sets how much of the icon box the picture can fill",
        &mut fit.size,
        defaults.size,
        [1.0, 100.0],
        "%",
    );
    let mut place = fit.place.map(|v| v as f32);
    let id = "sandbox-picture-place";
    let tip = Tip::new("Place", "Moves the picture right and down in whole HUD pixels").key(Bound::Focused("Return, Up, Down"));
    Property { id, tip, fixed: true, ..Property::default() }.show(ui, |width, _| {
        if (Vector {
            id,
            width,
            speed: 1.0,
            decimals: 0,
            unit: "px",
            tip,
            steers: false,
            change: changed(fit.place != defaults.place),
            off: None,
        }).show(ui, &mut place).changed {
            fit.place = place.map(|v| v.round() as i32);
        }
    });
    if fit.source=="model" {number(
        "Lines",
        "sandbox-picture-lines",
        "Sets how dark the lines inside the picture are",
        &mut fit.lines,
        defaults.lines,
        [0.0, 100.0],
        "%",
    ); }

    let reset = Button::new("sandbox-picture-reset", "Reset", "Restores the default picture and fitting")
        .icon(Icon::Undo)
        .key(Bound::Focused("Return"));
    let width = reset.natural(ui);
    let same = Tip::new("Same in all three HUDs", "Uses this fitting in every HUD for this weapon").key(Bound::Focused("Space"));
    let room = ui.content_region_avail()[0];
    let same_width = ui.calc_text_size(same.name)[0] + size::CHECK + 2.0 * space::tab();
    let parts = [[same_width, size::button()], [width, size::button()]];
    let mut draw = |n, area: Area| {
        if n == 0 {
            let changed = fit.same != defaults.same;
            button::check(ui, "sandbox-picture-same", &same, &mut fit.same, changed, None);
        } else if reset.width(area.width()).off((*fit == defaults).then_some("The picture already has its default fitting")).show(ui) {
            *fit = defaults.clone();
        }
    };
    if room >= same_width + width + space::edge() {
        layout::across(ui, [room, size::button()], &[Len::REST, Len::Is(width)], space::edge(), draw);
    } else {
        layout::flow(ui, room, [space::edge(), space::FIELD], &parts, &mut draw);
    }
}

fn changed(on: bool) -> Change {
    if on { Change::Everywhere } else { Change::None }
}

struct InsetImage {
    target: Target,
    fit: Fit,
    size: [usize; 2],
    picture: Result<Arc<Picture>, String>,
}

fn inset_picture(cx: &mut Cx<'_, '_>, target: &Target, pixels: [usize; 2]) -> Result<(TextureId, Bounds), String> {
    let value = fit(cx.app);
    let cached = cx.app.sandbox_design.weapons.inset.as_ref();
    if !cached.is_some_and(|image| image.target == *target && image.fit == value && image.size == pixels) {
        let [w, h] = pixels;
        let image = super::icon(cx.app, w, h).and_then(|rgba| {
            if rgba.len() != w * h * 4 {
                return Err("The picture has the wrong number of pixels".into());
            }
            Ok(Arc::new(Picture { width: w as u32, height: h as u32, rgba }))
        });
        let state = &mut cx.app.sandbox_design.weapons;
        if !cached_view(&state.inset, target, pixels) {
            state.view = View::default();
            state.view.leave_arrows();
        }
        state.inset = Some(InsetImage { target: target.clone(), fit: value, size: pixels, picture: image });
    }
    let image = cx.app.sandbox_design.weapons.inset.as_ref().expect("inset cached").picture.as_ref().map_err(Clone::clone)?;
    let texture = cx.studio.map_list.picture(cx.gpu, INSET_TEXTURE, image).ok_or_else(|| "The picture could not be uploaded".to_owned())?;
    Ok((texture, Bounds::of(pixels, &image.rgba)))
}

fn cached_view(image: &Option<InsetImage>, target: &Target, pixels: [usize; 2]) -> bool {
    image.as_ref().is_some_and(|image| image.target == *target && image.size == pixels)
}

/// A picture's visible rectangle in its local pixel coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bounds {
    min: [f32; 2],
    max: [f32; 2],
}

impl Bounds {
    fn of([w, h]: [usize; 2], rgba: &[u8]) -> Self {
        let (mut min, mut max) = ([w, h], [0; 2]);
        for (i, pixel) in rgba.chunks_exact(4).enumerate() {
            if pixel[3] == 0 {
                continue;
            }
            let at = [i % w, i / w];
            for axis in 0..2 {
                min[axis] = min[axis].min(at[axis]);
                max[axis] = max[axis].max(at[axis] + 1);
            }
        }
        if max == [0; 2] {
            (min, max) = ([0; 2], [w, h]);
        }
        Self { min: min.map(|v| v as f32), max: max.map(|v| v as f32) }
    }

    fn corners(self) -> [[f32; 2]; 4] {
        [self.min, [self.max[0], self.min[1]], self.max, [self.min[0], self.max[1]]]
    }

    fn contains(self, at: [f32; 2]) -> bool {
        (0..2).all(|axis| (self.min[axis]..=self.max[axis]).contains(&at[axis]))
    }
}

#[derive(Clone, Copy)]
enum Handle {
    Move,
    Size([f32; 2]),
}

struct Drag {
    draft: Draft,
    start: Fit,
    pointer: [f32; 2],
    zoom: f32,
    handle: Handle,
    frame: usize,
}

impl Handle {
    fn value(self, start: &Fit, by: [f32; 2]) -> Fit {
        if by == [0.0; 2] {
            return start.clone();
        }
        let mut value = start.clone();
        match self {
            Self::Move => {
                value.place = [0, 1].map(|i| start.place[i].saturating_add(by[i].round() as i32));
            }
            Self::Size(diagonal) => {
                let along = (by[0] * diagonal[0] + by[1] * diagonal[1]) / (diagonal[0].powi(2) + diagonal[1].powi(2));
                value.size = (start.size * (1.0 + along)).round().clamp(1.0, 100.0);
            }
        }
        value
    }
}

fn inset_layout([x, y, w, h]: [f32; 4], window: [f32; 2], room: [f32; 2], pixels: [usize; 2]) -> ([f32; 2], [f32; 2]) {
    let [pw, ph] = pixels.map(|side| side as f32 * 8.0);
    let frame = [pw.min(room[0]), (ph + size::TOOL).min(room[1])];
    let below = y + h + size::STRIP;
    let top = if below + frame[1] <= window[1] + room[1] { below } else { y - frame[1] - size::STRIP };
    let keep = |v: f32, axis: usize| {
        v.clamp(window[axis], (window[axis] + room[axis] - frame[axis]).max(window[axis]))
    };
    ([keep(x + (w - frame[0]) * 0.5, 0), keep(top, 1)], frame)
}

/// The icon rect is the HUD panel's screen-space x, y, width and height.
/// Call while the HUD picture is the current window.
pub(super) fn overlay(cx: &mut Cx<'_, '_>, stage: Area, rect: [f32; 4]) {
    let ui = cx.ui;
    let hud = cx.app.sandbox_design.game;
    let state = &mut cx.app.sandbox_design.weapons;
    let Some(target) = state.target(hud) else {
        return;
    };
    if rect.iter().any(|v| !v.is_finite()) || rect[2] <= 0.0 || rect[3] <= 0.0 {
        return;
    }
    if state.drag.as_ref().is_some_and(|drag| drag.draft.target != target || drag.frame.saturating_add(1) < ui.frame_count()) {
        state.drag = None;
    }
    let pixels = state.panel.filter(|[w, h]| *w > 0 && *h > 0 && *w <= 512 && *h <= 512).unwrap_or(GLYPH);
    let [x, y, w, h] = rect;
    let inset = stage.pad(Pad::all(space::edge()));
    let (window, _) = inset.corners();
    let (at, frame) = inset_layout(rect, window, inset.size(), pixels);
    let inset = inset.pad(Pad { left: at[0] - window[0], top: at[1] - window[1], ..Pad::default() })
        .stick(Stick::TopLeft, frame);
    let (at, foot) = inset.corners();

    picture::frame(ui, [[x - 2.0, y - 2.0], [x + w + 2.0, y + h + 2.0]], crate::theme::FLAT_BUTTON, Some(t::STAGE_GOLD));
    let centre = x + w * 0.5;
    let tether = if at[1] >= y + h {
        Some([y + h, at[1]])
    } else if foot[1] <= y {
        Some([y, foot[1]])
    } else {
        None
    };
    if let Some(ends) = tether.filter(|_| (at[0]..=foot[0]).contains(&centre)) {
        let (origin, _) = stage.corners();
        let size = stage.size();
        let local = |p: [f32; 2]| Some([0, 1].map(|i| (p[i] - origin[i]) / size[i].max(1.0)));
        marks::Over::new(origin, size).trace(&ends.map(|y| local([centre, y])), t::STAGE_GOLD, false);
    }
    let image = inset_picture(cx, &target, pixels);
    picture::frame(ui, [at, foot], t::POPUP, None);
    let tip = Tip::new("Weapon picture inset", "Drag the picture to move it or drag a corner to resize it")
        .key(Bound::Focused("Arrows, Page Up, Page Down"));
    let mut dock = Dock::new(ui, inset);
    let head = dock.cut(Edge::Top, Len::Is(size::TOOL)).pad(Pad::sides(space::icon(), 0.0));
    head.draw(ui, |head| {
        let words = words::fit(ui, &format!("{} × {} px", pixels[0], pixels[1]), head.width() - 2.0 * space::icon());
        bar::stated(ui, "sandbox-picture-inset-pixels", &tip, &words);
    });
    dock.fill(|canvas| match image {
        Ok((texture, bounds)) => {
            let view = &mut cx.app.sandbox_design.weapons.view;
            let hit = inset_canvas(ui, canvas.size(), view, texture, pixels, bounds, &tip);
            let zoom = format!("{}×", hit.lies.zoom);
            let width = ui.calc_text_size(&zoom)[0].ceil();
            head.stick(Stick::Right, [width, ui.text_line_height()]).draw(ui, |_| words::readout(ui, &zoom, None));
            steer_inset(cx.app, ui, target, bounds, hit);
        }
        Err(detail) => {
            let on = crate::ui::kit::touch::touch(
                ui,
                "###sandbox-picture-unavailable",
                canvas.size(),
                &Tip::new("Picture unavailable", "The selected source could not provide a picture").note(&detail),
            );
            picture::unavailable_at(ui, [on.min, on.max], 1.0, "Picture unavailable", "Try another picture source");
        }
    });
    picture::frame(ui, [at, foot], crate::theme::FLAT_BUTTON, Some(t::LINK));
}

fn inset_canvas(
    ui: &Ui,
    room: [f32; 2],
    view: &mut View,
    texture: TextureId,
    pixels: [usize; 2],
    bounds: Bounds,
    tip: &Tip<'_>,
) -> EaselHit {
    let corners = bounds.corners();
    let edges: Vec<_> = (0..4).map(|i| [corners[i], corners[(i + 1) % 4]]).collect();
    let easel =
        Easel { id: "sandbox-picture-inset", tip: *tip, picture: Some(texture), size: pixels.map(|v| v as u32), around: false, grid: None };
    easel.show(ui, room, view, |hit| {
        let mut marks = vec![Mark::Rim { lines: &edges, ink: t::STAGE_LINK, dashed: false }];
        marks.extend(corners.into_iter().map(|at| Mark::Corner { at, held: hit.touch.held && hit.lies.on_corner(at, hit.at) }));
        marks
    })
}

fn steer_inset(app: &mut App, ui: &Ui, target: Target, bounds: Bounds, hit: EaselHit) {
    let state = &mut app.sandbox_design.weapons;
    let corners = bounds.corners();
    let corner = corners
        .iter()
        .enumerate()
        .filter(|(_, at)| hit.lies.on_corner(**at, hit.at))
        .min_by(|(_, a), (_, b)| {
            let distance = |p: &[f32; 2]| (p[0] - hit.at[0]).hypot(p[1] - hit.at[1]);
            distance(a).total_cmp(&distance(b))
        })
        .map(|(i, _)| i);
    let handle = corner
        .map(|i| Handle::Size([0, 1].map(|axis| corners[i][axis] - corners[(i + 2) % 4][axis])))
        .or_else(|| bounds.contains(hit.at).then_some(Handle::Move));
    if hit.touch.pressed && !hit.moving {
        if let Some(handle) = handle {
            let start = state.committed(&target);
            state.drag = Some(Drag {
                draft: Draft { target: target.clone(), value: start.clone() },
                start,
                pointer: ui.io().mouse_pos(),
                zoom: hit.lies.zoom,
                handle,
                frame: ui.frame_count(),
            });
        }
    }
    if let Some(handle) = state.drag.as_ref().map(|drag| drag.handle).or(handle).filter(|_| hit.touch.hovered || state.drag.is_some()) {
        let cursor = match handle {
            Handle::Move => MouseCursor::ResizeAll,
            Handle::Size([x, y]) if x * y > 0.0 => MouseCursor::ResizeNWSE,
            Handle::Size(_) => MouseCursor::ResizeNESW,
        };
        ui.set_mouse_cursor(Some(cursor));
    }
    if let Some(drag) = state.drag.as_mut() {
        if ui.is_key_pressed_with_repeat(Key::Escape, false) || hit.moving {
            state.drag = None;
            crate::ui::interact::consume_escape();
        } else {
            let p = ui.io().mouse_pos();
            let delta = [0, 1].map(|i| (p[i] - drag.pointer[i]) / drag.zoom);
            if delta.iter().all(|v| v.is_finite()) {
                drag.draft.value = drag.handle.value(&drag.start, delta);
            }
            drag.frame = ui.frame_count();
            if !ui.is_mouse_down(MouseButton::Left) {
                let value = drag.draft.value.clone();
                adjust(app, value, false);
            }
        }
        return;
    }

    let along = [
        i32::from(hit.touch.key(ui, Key::RightArrow)) - i32::from(hit.touch.key(ui, Key::LeftArrow)),
        i32::from(hit.touch.key(ui, Key::DownArrow)) - i32::from(hit.touch.key(ui, Key::UpArrow)),
    ];
    let scale = i32::from(hit.touch.key(ui, Key::PageUp)) - i32::from(hit.touch.key(ui, Key::PageDown));
    if along != [0; 2] || scale != 0 {
        let mut value = fit(app);
        let step = if ui.io().key_shift() { 10 } else { 1 };
        value.place = [0, 1].map(|i| value.place[i].saturating_add(along[i] * step));
        value.size = (value.size + (scale * step) as f32).clamp(1.0, 100.0);
        adjust(app, value, false);
    }
    if let Some(_menu) = menu::context(ui, "sandbox-picture-inset", &hit.touch) {
        for (id, name, command, going_back) in
            [("undo", "Undo fitting", Command::Undo, true), ("redo", "Redo fitting", Command::Redo, false)]
        {
            if MenuRow::new(&format!("sandbox-picture-{id}"), name)
                .does("Steps through the weapon fittings")
                .key(Bound::Shell(command))
                .off((!can_undo(app, going_back)).then_some("There is no fitting to take back or do again"))
                .show(ui)
            {
                undo(app, going_back);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU64;

    use dear_imgui_rs::Condition;

    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};

    fn weapon(path: &str, game: usize) -> Row {
        Row { label: "Assault rifle".into(), game, path: path.into(), icon: vec![], review: false }
    }

    #[test]
    fn fittings_follow_weapon_identity_and_hud() {
        let mut app = App::new();
        app.sandbox_design.weapons.rows = vec![weapon("rifle", 0), weapon("rifle", 2)];
        app.sandbox_design.weapons.selected = Some(0);
        app.sandbox_design.game = 1;
        let turned = Fit { turn: 15.0, ..Fit::default() };
        adjust(&mut app, turned.clone(), false);
        app.sandbox_design.weapons.rows.swap(0, 1);
        assert_eq!(fit(&app), Fit::default());
        app.sandbox_design.weapons.selected = Some(1);
        assert_eq!(fit(&app), turned);
        app.sandbox_design.game = 0;
        assert_eq!(fit(&app), Fit::default());
    }

    #[test]
    fn sharing_a_fit_undoes_all_three_together_and_redoes_them() {
        let state = &mut Weapons::default();
        let clock = AtomicU64::default();
        let target = Target { weapon: (0, "rifle".into()), hud: 1 };
        let number = || crate::app::step_order::next_on(&clock);
        state.adjust(Target { hud: 2, ..target.clone() }, Fit { turn: -30.0, ..Fit::default() }, false, number);
        let place = Fit { place: [4, -2], ..Fit::default() };
        state.adjust(target.clone(), place.clone(), false, number);

        let shared = Fit { same: true, ..place.clone() };
        state.adjust(target.clone(), shared.clone(), false, number);
        for hud in 0..3 {
            assert_eq!(state.committed(&Target { hud, ..target.clone() }), shared);
        }
        assert!(state.step(true, &clock));
        assert_eq!(state.committed(&target), place);
        assert_eq!(state.committed(&Target { hud: 2, ..target.clone() }).turn, -30.0);
        assert!(state.step(false, &clock));
        assert_eq!(state.committed(&Target { hud: 0, ..target }), shared);
    }

    #[test]
    fn merged_adjustments_return_to_the_start_in_one_step() {
        let mut app = App::new();
        app.sandbox_design.weapons.rows.push(weapon("rifle", 0));
        app.sandbox_design.weapons.selected = Some(0);
        for (i, size) in [93.0, 78.0, 81.0].into_iter().enumerate() {
            adjust(&mut app, Fit { size, ..Fit::default() }, i > 0);
        }
        assert!(undo(&mut app, true));
        assert_eq!(fit(&app), Fit::default());
        assert!(!can_undo(&app, true));
        assert!(undo(&mut app, false));
        assert_eq!(fit(&app).size, 81.0);
    }

    #[test]
    fn movement_uses_whole_pixels_and_corner_sizes_stay_inside_the_panel() {
        let start = Fit { size: 60.0, place: [2, 4], ..Fit::default() };
        assert_eq!(Handle::Move.value(&start, [1.8, -3.1]).place, [4, 1]);
        assert_eq!(Handle::Size([8.0, 4.0]).value(&start, [4.0, 2.0]).size, 90.0);
        assert_eq!(Handle::Size([-8.0, 4.0]).value(&start, [-12.0, 6.0]).size, 100.0);
        assert_eq!(Handle::Size([8.0, 4.0]).value(&start, [-12.0, -6.0]).size, 1.0);
    }

    #[test]
    fn the_inset_uses_visible_pixels_and_stays_within_its_window() {
        let mut rgba = [0; 4 * 3 * 4];
        rgba[(4 + 1) * 4 + 3] = 220;
        rgba[(8 + 2) * 4 + 3] = 1;
        assert_eq!(Bounds::of([4, 3], &rgba), Bounds { min: [1.0, 1.0], max: [3.0, 3.0] });

        let (at, frame) = inset_layout([480.0, 380.0, 30.0, 14.0], [20.0, 30.0], [510.0, 390.0], GLYPH);
        assert!(at[0] + frame[0] <= 530.0 && at[1] + frame[1] < 380.0);
    }

    #[test]
    fn a_picture_reset_restores_the_fields_when_pressed() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut headless = Headless::new([560.0, 320.0], 1.0).unwrap();
        let mut app = App::new();
        app.sandbox_design.weapons.rows.push(weapon("rifle", 0));
        app.sandbox_design.weapons.selected = Some(0);
        let original = Fit { source: "game".into(), size: 40.0, place: [3, 5], same: true, ..Fit::default() };
        adjust(&mut app, original.clone(), false);
        let draw = |h: &mut Headless, app: &mut App| {
            h.draw(|ui| {
                ui.window("Picture").position([0.0, 0.0], Condition::Always).size([550.0, 310.0], Condition::Always).build(|| {
                    let before = fit(app);
                    let mut after = before.clone();
                    picture_fields(ui, &mut after);
                    if before != after {
                        adjust(app, after, false);
                    }
                });
            })
            .unwrap();
            crate::probe::items()
        };
        let items = draw(&mut headless, &mut app);
        let reset = items.iter().find(|item| item.label.ends_with("###sandbox-picture-reset")).unwrap();
        let at = [0, 1].map(|i| (reset.rect[i] + reset.rect[i + 2]) * 0.5);
        for down in [false, true, false] {
            headless.mouse(at, down);
            draw(&mut headless, &mut app);
        }
        let after = draw(&mut headless, &mut app);
        assert_eq!(fit(&app), Fit::default());
        assert!(after.iter().any(|item| item.label == "From its model###sandbox-picture-source"));
        assert!(undo(&mut app, true));
        assert_eq!(fit(&app), original);
        let after = draw(&mut headless, &mut app);
        assert!(after.iter().any(|item| item.label == "From the game###sandbox-picture-source"));
    }
}
