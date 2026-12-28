//! The local HUD picture, its piece placement and the weapon inset's anchor.

use std::cell::RefCell;
use std::sync::Arc;

use dear_imgui_rs::{Key, TextureId, Ui};
use hud_edit::place::{Rect, SCREEN};
use hud_edit::render::{Art, Canvas, Picture as HudPicture};
use hud_edit::{Hud, HudSession, HudState, Mode, Widget, WidgetKey, WidgetKind};
use scenario_edit::MapSource;
use tags::say::Say;
use workspace::sandbox_weapon_icon;

use super::names;
use crate::app::map_pack::Picture;
use crate::app::{App, pieces};
use crate::ui::kit::card::picture;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::flat::{Flat, Frame, Hit, Part, Tone, View};
use crate::ui::kit::keys;
use crate::ui::kit::layout::{Area, Pad, Stick};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::works::Works;
use crate::ui::shell::Cx;

const GAMES: [&str; 3] = ["halo1", "halo2", "halo3"];
/// The pieces that hold the picture of the weapon.
const PICTURES: [&str; 2] = ["h1_weapon_picture", "h3_weapon_picture"];
const NO_HUD: &str = "Open a level with this HUD installed";
const MOVE: &str = "Drag to move. Arrow keys move one pixel, or ten with Shift";
const FIXED_SIZE: &str = "The size comes from the piece’s art";

// There is one document per HUD and a separate, passive mixer picture.
// A document owns its hand state so changing HUDs does not carry a drag across.
thread_local! {
    static DOCUMENTS: RefCell<[Document; 3]> = RefCell::default();
    static MIXER: RefCell<Document> = RefCell::default();
    static SAMPLES: RefCell<Option<Samples>> = const { RefCell::new(None) };
}

struct Samples {
    source: MapSource,
    widget: Widget,
    states: [HudState; 4],
    pictures: [Option<Arc<Picture>>; 4],
}

pub(super) fn vital_samples(cx: &mut Cx<'_, '_>, states: [HudState; 4]) -> [Option<TextureId>; 4] {
    let desk = &mut cx.app.sandbox_design;
    let Some((key, session)) = desk.pick.zip(desk.sessions[desk.game].as_mut()) else {
        return [None; 4];
    };
    let Some(widget) = session.hud().and_then(|hud| hud.widget(key)).cloned() else {
        return [None; 4];
    };
    let source = session.source.clone();
    SAMPLES.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.as_ref().is_none_or(|old| old.source != source || old.widget != widget || old.states != states) {
            let pictures = std::array::from_fn(|i| vital_sample(&mut *session, key, &states[i]));
            *cache = Some(Samples { source, widget, states, pictures });
        }
        std::array::from_fn(|i| {
            let id = format!("sandbox-vital-sample-{i}");
            cache.as_ref()?.pictures[i].as_ref().and_then(|picture| cx.studio.map_list.picture(cx.gpu, &id, picture))
        })
    })
}

fn vital_sample(session: &mut HudSession, key: WidgetKey, state: &HudState) -> Option<Arc<Picture>> {
    let shot = session.draw_only(state, &|id| id == key)?;
    let rect = shot.placed.iter().find(|p| p.key == key)?.rect?;
    let canvas = shot.canvas;
    let centre = [(rect.x0 + rect.x1) * 0.5, (rect.y0 + rect.y1) * 0.5];
    let [width, height] = size::VITAL_SAMPLE;
    let aspect = width / height;
    let tall = rect.height().max(rect.width() / aspect) * 0.5 + space::edge();
    let wide = tall * aspect;
    let [x0, y0, x1, y1] = Rect {
        x0: centre[0] - wide,
        y0: centre[1] - tall,
        x1: centre[0] + wide,
        y1: centre[1] + tall,
    }.intersect(&Rect { x0: 0.0, y0: 0.0, x1: canvas.width as f32, y1: canvas.height as f32 })?.pixels();
    let [width, height] = [(x1 - x0) as u32, (y1 - y0) as u32];
    if width == 0 || height == 0 {
        return None;
    }
    let stride = canvas.width as usize * 4;
    let source = canvas.rgba.as_slice();
    let rgba = (y0 as usize..y1 as usize).flat_map(move |y| {
        let start = y * stride + x0 as usize * 4;
        source[start..start + width as usize * 4].iter().copied()
    }).collect();
    Some(Arc::new(Picture { width, height, rgba }))
}

#[derive(Default)]
struct Document {
    view: View,
    drag: Option<(WidgetKey, [f32; 4])>,
    drawing: Option<Drawing>,
    presented: Option<Presented>,
    last_frame: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Shape {
    cell: hud_edit::shapes::Cell,
    pinned: bool,
}

impl Shape {
    pub(super) fn of(app: &App, mode: Mode) -> Self {
        Self::new(app.menus.window(), mode, app.shapes.centred)
    }

    fn new(window: hud_edit::shapes::Window, mode: Mode, centred: bool) -> Self {
        let (cells, _) = hud_edit::shapes::cells(&[window], &[mode]);
        Self {
            cell: cells[0],
            pinned: !centred,
        }
    }

    pub(super) fn size(self) -> [f32; 2] {
        self.cell.size.map(|v| v as f32)
    }

    pub(super) fn draw(
        self,
        session: &mut HudSession,
        state: &HudState,
        before: bool,
    ) -> Option<HudPicture> {
        session.draw_window(state, self.cell.of, self.pinned, before)
    }
}

struct Drawing {
    shape: Shape,
    source: MapSource,
    huds: Vec<Hud>,
    state: HudState,
    say: Say,
    before: bool,
    weapons: bool,
    shot: HudPicture,
    parts: Vec<Piece>,
    slot: Option<WeaponSlot>,
}

struct Piece {
    key: WidgetKey,
    id: String,
    name: String,
    at: [f32; 4],
    drawn: bool,
}

struct Presented {
    background: Option<Arc<Picture>>,
    icon: Option<Vec<u8>>,
    picture: Arc<Picture>,
}

fn huds(session: &HudSession) -> impl Iterator<Item = &Hud> {
    session
        .hud()
        .into_iter()
        .chain(session.with.iter().filter_map(|&id| session.hud_by(id)))
}


fn edges(rect: Rect) -> [f32; 4] {
    [rect.x0, rect.y0, rect.x1, rect.y1]
}

impl Document {
    fn cancel_drag(&mut self) {
        self.drag = None;
        self.view = View::default();
    }

    fn read(
        &mut self,
        session: &mut HudSession,
        state: &HudState,
        shape: Shape,
        before: bool,
        weapons: bool,
    ) {
        if let Some(old) = &self.drawing {
            let same_layout = old.shape == shape
                && old.source == session.source
                && old.huds.first().map(|h| h.id) == session.current
                && old.state.mode == state.mode
                && old.before == before
                && old.weapons == weapons;
            if same_layout
                && old.state == *state
                && old.say == session.say()
                && old.huds.iter().eq(huds(session))
            {
                return;
            }
            // Flat addresses pieces by row. Cancel a hand if a new drawing can
            // change those rows, including a gate or an external piece edit.
            if !same_layout || self.drag.is_some() || self.view.drags() {
                self.cancel_drag();
            }
        }
        self.presented = None;
        self.drawing = Drawing::read(session, state, shape, before, weapons);
    }

    fn texture(
        &mut self,
        cx: &mut Cx<'_, '_>,
        id: &str,
        background: Option<Arc<Picture>>,
        icon: Option<Vec<u8>>,
    ) -> Option<TextureId> {
        let shot = self.drawing.as_ref()?;
        if self
            .presented
            .as_ref()
            .is_none_or(|old| !same_picture(&old.background, &background) || old.icon != icon)
        {
            let mut canvas = shot.shot.canvas.clone();
            // Remove the old icon against the renderer's matte before putting
            // the new icon over the composited map and HUD.
            if let Some(slot) = shot.slot.as_ref().filter(|_| icon.is_some()) {
                slot.clear(&mut canvas);
            }
            if let Some(bg) = &background {
                put_background(&mut canvas, bg);
            }
            if let Some((slot, rgba)) = shot.slot.as_ref().zip(icon.as_deref()) {
                slot.paint(&mut canvas, rgba);
            }
            self.presented = Some(Presented {
                background,
                icon,
                picture: Arc::new(Picture {
                    width: canvas.width,
                    height: canvas.height,
                    rgba: canvas.rgba,
                }),
            });
        }
        cx.studio
            .map_list
            .picture(cx.gpu, id, &self.presented.as_ref()?.picture)
    }
}

impl Drawing {
    fn read(
        session: &mut HudSession,
        state: &HudState,
        shape: Shape,
        before: bool,
        weapons: bool,
    ) -> Option<Self> {
        let shot = shape.draw(session, state, before)?;
        let hud = session.hud()?;
        let parts = shot
            .placed
            .iter()
            .filter(|p| p.hud == 0)
            .filter_map(|p| {
                let at = p.rect.filter(|r| !r.is_empty()).map(edges)?;
                Some(Piece {
                    key: p.key,
                    id: pieces::id_of(p.key),
                    name: names::piece(hud, hud.widget(p.key)?),
                    at,
                    drawn: p.drawn,
                })
            })
            .collect();
        let slot = weapons
            .then(|| WeaponSlot::read(session, &shot, state.mode))
            .flatten();
        Some(Self {
            shape,
            source: session.source.clone(),
            huds: huds(session).cloned().collect(),
            state: state.clone(),
            say: session.say(),
            before,
            weapons,
            shot,
            parts,
            slot,
        })
    }
}

/// The open level supplies its picture. These locally available cards
/// are also used by the level picker and are never exported by the canvas.
pub(super) fn background(app: &App, session: &HudSession) -> Option<Arc<Picture>> {
    let (game, level) = session
        .name
        .split_once('/')
        .unwrap_or(("halo2", session.name.as_str()));
    app.campaign_level_picture(game, level)
}

fn same_picture(a: &Option<Arc<Picture>>, b: &Option<Arc<Picture>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

pub(super) fn put_background(canvas: &mut Canvas, background: &Picture) {
    let [bw, bh] = [background.width, background.height];
    if bw == 0 || bh == 0 || background.rgba.len() != bw as usize * bh as usize * 4 {
        return;
    }
    let [width, height] = [canvas.width as f32, canvas.height as f32];
    let scale = (width / bw as f32).max(height / bh as f32);
    let origin = [
        (bw as f32 - width / scale) * 0.5,
        (bh as f32 - height / scale) * 0.5,
    ];
    for y in 0..height as u32 {
        for x in 0..width as u32 {
            let i = ((y * canvas.width + x) * 4) as usize;
            // HudSession returns an opaque preview. Replace the exact matte
            // pixels and keep the preview's painted texels intact.
            if canvas.rgba[i..i + 4] == Canvas::behind(x, y) {
                let sx = ((x as f32 / scale + origin[0]) as u32).min(bw - 1);
                let sy = ((y as f32 / scale + origin[1]) as u32).min(bh - 1);
                let from = ((sy * bw + sx) * 4) as usize;
                canvas.rgba[i..i + 3].copy_from_slice(&background.rgba[from..from + 3]);
            }
        }
    }
}

pub(super) struct WeaponSlot {
    at: [i32; 4],
    /// A named sprite's texels or the pixels of the silhouette in a baked panel.
    old: Vec<OldPixel>,
}

struct OldPixel {
    at: [i32; 2],
    art: [u8; 4],
    plate: [u8; 4],
}

impl WeaponSlot {
    pub(super) fn read(session: &mut HudSession, shot: &HudPicture, mode: Mode) -> Option<Self> {
        let mut art = Art::new(scenario_edit::scene::resource_files(&session.source));
        // Prefer the dedicated image. Halo 2 carries its picture in one of
        // the weapon background's atlas sprites instead.
        for baked in [false, true] {
            for placed in shot.placed.iter().rev().filter(|p| p.drawn) {
                let name = placed.name.as_str();
                let candidate = if baked {
                    name.contains("background")
                } else {
                    PICTURES.contains(&name)
                };
                if !candidate {
                    continue;
                }
                let Some(hud) = huds(session).nth(placed.hud) else {
                    continue;
                };
                if baked
                    && !session
                        .entry(hud.id)
                        .is_some_and(|e| e.owners.iter().any(|o| o.group.0 == *b"weap"))
                {
                    continue;
                }
                let Some(widget) = hud.widget(placed.key) else {
                    continue;
                };
                let Some(bitmap) = widget.bitmap() else {
                    continue;
                };
                let (sequence, flags) = (widget.sequence(mode), widget.flags());
                let Some(rect) = placed.rect else { continue };
                let Ok(sprite) = art.sprite(session.map_mut(), bitmap, sequence) else {
                    continue;
                };
                let Some(rgba) = sprite.rgba else { continue };
                if let Some(slot) =
                    Self::from_sprite(rect, sprite.px.map(|v| v as usize), &rgba, flags, baked)
                {
                    return Some(slot);
                }
            }
        }
        None
    }

    fn from_sprite(
        rect: Rect,
        [w, h]: [usize; 2],
        rgba: &[u8],
        flags: u16,
        baked: bool,
    ) -> Option<Self> {
        let screen = [rect.width().round() as i32, rect.height().round() as i32];
        if w == 0
            || h == 0
            || rgba.len() != w.checked_mul(h)?.checked_mul(4)?
            || screen
                .iter()
                .zip(SCREEN)
                .any(|(&n, limit)| n <= 0 || n > limit as i32)
        {
            return None;
        }
        let found = if baked {
            Some(sandbox_weapon_icon::find(rgba, w, h)?)
        } else {
            None
        };
        let region = found.as_ref().map_or(
            sandbox_weapon_icon::Rect {
                x0: 0,
                y0: 0,
                x1: w,
                y1: h,
            },
            |f| f.rect,
        );
        let origin = [rect.x0.round() as i32, rect.y0.round() as i32];
        let sample = |n: i32, axis: usize, span: usize| {
            let texel =
                (((n as f64 + 0.5) * span as f64 / f64::from(screen[axis])) as usize).min(span - 1);
            if flags & (1 << axis) == 0 {
                texel
            } else {
                span - texel - 1
            }
        };
        let mut at = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        let mut old = Vec::new();
        let texel = |i| -> [u8; 4] { rgba[i * 4..][..4].try_into().expect("checked sprite size") };
        for y in 0..screen[1] {
            let sy = sample(y, 1, h);
            if !(region.y0..region.y1).contains(&sy) {
                continue;
            }
            let plate = found.as_ref().map_or([0; 4], |_| {
                // The blue channel carries the baked picture. Find the
                // nearest bare texel on this row for the panel's own opacity.
                (0..w)
                    .filter(|&x| x < region.x0 || x >= region.x1)
                    .filter(|&x| {
                        let p = texel(sy * w + x);
                        p[2] == 0 || p[3] == 0
                    })
                    .min_by_key(|&x| x.abs_diff(region.x0))
                    .map_or([0; 4], |x| texel(sy * w + x))
            });
            for x in 0..screen[0] {
                let sx = sample(x, 0, w);
                if !(region.x0..region.x1).contains(&sx) {
                    continue;
                }
                let [x, y] = [origin[0] + x, origin[1] + y];
                at = [
                    at[0].min(x),
                    at[1].min(y),
                    at[2].max(x + 1),
                    at[3].max(y + 1),
                ];
                let i = sy * w + sx;
                let art = texel(i);
                if art[3] != 0
                    && found
                        .as_ref()
                        .is_none_or(|f| f.pixels.binary_search(&i).is_ok())
                {
                    old.push(OldPixel {
                        at: [x, y],
                        art,
                        plate,
                    });
                }
            }
        }
        (at[0] < at[2] && at[1] < at[3]).then_some(Self { at, old })
    }

    pub(super) fn size(&self) -> [usize; 2] {
        [
            (self.at[2] - self.at[0]) as usize,
            (self.at[3] - self.at[1]) as usize,
        ]
    }

    pub(super) fn clear(&self, canvas: &mut Canvas) {
        for &OldPixel {
            at: [x, y],
            art,
            plate,
        } in &self.old
        {
            if x < 0 || x >= canvas.width as i32 || y < 0 || y >= canvas.height as i32 {
                continue;
            }
            let i = ((y as u32 * canvas.width + x as u32) * 4) as usize;
            let matte = Canvas::behind(x as u32, y as u32);
            let alpha = i32::from(art[3]);
            for (c, byte) in canvas.rgba[i..i + 3].iter_mut().enumerate() {
                let composited =
                    (i32::from(art[c]) * alpha + i32::from(matte[c]) * (255 - alpha)) / 255;
                let under = if alpha == 255 || i32::from(*byte) == composited {
                    i32::from(matte[c])
                } else {
                    ((i32::from(*byte) * 255 - i32::from(art[c]) * alpha + 127) / (255 - alpha))
                        .clamp(0, 255)
                };
                // The inverse of the byte blend can be off by a texel value.
                *byte = if under.abs_diff(i32::from(matte[c])) <= 2 {
                    matte[c]
                } else {
                    under as u8
                };
            }
            canvas.blend(x, y, plate);
        }
    }

    pub(super) fn paint(&self, canvas: &mut Canvas, rgba: &[u8]) {
        let [w, _] = self.size();
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            canvas.blend(
                self.at[0] + (i % w) as i32,
                self.at[1] + (i / w) as i32,
                [p[0], p[1], p[2], p[3]],
            );
        }
    }
}

fn draw_flat(
    ui: &Ui,
    room: [f32; 2],
    doc: &mut Document,
    texture: Option<TextureId>,
    pick: Option<WidgetKey>,
) -> Vec<Hit> {
    let Some(shot) = &doc.drawing else {
        return Flat {
            id: "sandbox-hud-missing",
            words: NO_HUD,
            size: SCREEN,
            ..Flat::default()
        }
        .show(ui, room, &mut doc.view);
    };
    let parts: Vec<_> = shot
        .parts
        .iter()
        .map(|p| {
            let moved = doc
                .drag
                .filter(|(key, _)| *key == p.key)
                .map_or(p.at, |(_, at)| at);
            Part {
                id: &p.id,
                name: &p.name,
                at: moved,
                does: MOVE,
                keeps: Some(FIXED_SIZE),
                stays: shot.before.then_some("Return to Now to edit the HUD"),
                tone: if p.drawn { Tone::Plain } else { Tone::Faint },
            }
        })
        .collect();
    let safe = Frame {
        name: "Safe area",
        below: None,
        at: edges(shot.shape.cell.frame(shot.shape.pinned)),
    };
    Flat {
        id: "sandbox-hud-design",
        picture: texture,
        words: "The HUD picture could not be drawn",
        size: shot.shape.size(),
        parts: &parts,
        picked: pick.and_then(|key| shot.parts.iter().position(|p| p.key == key)),
        frames: &[safe],
        ..Flat::default()
    }
    .show(ui, room, &mut doc.view)
}

fn offset_by((x, y): (i16, i16), by: [f32; 2]) -> (i16, i16) {
    (
        x.saturating_add(by[0].round() as i16),
        y.saturating_add(by[1].round() as i16),
    )
}

fn answer(
    session: &mut HudSession,
    doc: &mut Document,
    pick: &mut Option<WidgetKey>,
    hits: Vec<Hit>,
) -> Result<(), ()> {
    let Some(shot) = &doc.drawing else {
        return Ok(());
    };
    let mode = shot.state.mode;
    for hit in hits {
        let (part, by, merge) = match hit {
            Hit::Pick(part) => {
                *pick = part.and_then(|n| shot.parts.get(n)).map(|p| p.key);
                continue;
            }
            Hit::Put { part, at, done } if !shot.before => {
                let Some(piece) = shot.parts.get(part) else {
                    continue;
                };
                if !done {
                    doc.drag = Some((piece.key, at));
                    continue;
                }
                doc.drag = None;
                (part, [at[0] - piece.at[0], at[1] - piece.at[1]], false)
            }
            Hit::Nudge {
                part,
                by,
                sizes: false,
                again,
            } if !shot.before => (part, by.map(|v| v as f32), again),
            _ => continue,
        };
        let Some(piece) = shot.parts.get(part) else {
            continue;
        };
        let Some(widget) = session.hud().and_then(|h| h.widget(piece.key)) else {
            continue;
        };
        session
            .move_to(piece.key, mode, offset_by(widget.offset(mode), by), merge)
            .map_err(|_| ())?;
    }
    Ok(())
}

fn passive(
    ui: &Ui,
    area: Area,
    texture: Option<TextureId>,
    [pw, ph]: [f32; 2],
    why: &str,
    inset: f32,
) -> ([f32; 2], f32) {
    let inner = area.pad(Pad::all(inset));
    let scale = (inner.width() / pw).min(inner.height() / ph);
    let (at, foot) = inner.stick(Stick::Centre, [pw * scale, ph * scale]).corners();
    area.draw(ui, |area| {
        let (corner, end) = area.corners();
        picture::frame(ui, [corner, end], if texture.is_some() { crate::theme::VIEWPORT_BG } else { t::DOCUMENT }, None);
        if let Some(texture) = texture {
            picture::part(ui, texture, [at, foot], [[0.0; 2], [1.0; 2]], crate::theme::value_ink(crate::theme::IMAGE));
            picture::frame(ui, [at, foot], crate::theme::FLAT_BUTTON, Some(t::LINE));
        } else {
            feedback::picture_notice(
                ui,
                [corner[0], corner[1], area.width(), area.height()],
                why,
                feedback::PictureNotice::Waiting,
            );
        }
    });
    (at, scale)
}

pub(super) fn render(
    app: &App,
    game: usize,
    session: &mut HudSession,
    path: &std::path::Path,
) -> Result<(), String> {
    let state = &super::playback::state(app);
    let before = app.sandbox_design.picture_view == pieces::Show::Before;
    let mut shot = Shape::of(app, state.mode)
        .draw(session, state, before)
        .ok_or("No HUD to draw")?;
    if !before && app.sandbox_design.weapons.selected.is_some()
        && let Some(slot) = WeaponSlot::read(session, &shot, state.mode)
    {
        let [w, h] = slot.size();
        let pixels = super::icon_for(app, game, w, h)?;
        slot.clear(&mut shot.canvas);
        slot.paint(&mut shot.canvas, &pixels);
    }
    shot.canvas.write_png(path).map_err(|why| why.to_string())
}

pub(super) fn before(cx: &Cx<'_, '_>) -> bool {
    let ui = cx.ui;
    cx.app.sandbox_design.picture_view == pieces::Show::Before
        || (cx.focused
            && !ui.io().want_text_input()
            && ui.is_key_down(Key::B)
            && !ui.io().key_ctrl()
            && !ui.io().key_super()
            && !ui.io().key_alt())
}

/// The main document in Design or Weapons mode.
pub(crate) fn document(cx: &mut Cx<'_, '_>, weapons: bool) {
    let ui = cx.ui;
    let area = Area::here(ui, cx.room);
    if let Some(words) = super::opening::building(cx.app) {
        passive(ui, area, None, SCREEN, words, space::edge());
        return;
    }
    let game = cx.app.sandbox_design.game;
    if game >= GAMES.len() || cx.app.sandbox_design.sessions[game].is_none() {
        DOCUMENTS.with(|docs| {
            if let Some(doc) = docs.borrow_mut().get_mut(game) {
                *doc = Document::default();
            }
        });
        if weapons {
            cx.app.sandbox_design.weapons.panel = None;
        }
        passive(ui, area, None, SCREEN, NO_HUD, space::edge());
        return;
    }
    let state = super::playback::state(cx.app);
    let shape = Shape::of(cx.app, state.mode);
    let before = before(cx);
    let background = cx.app.sandbox_design.sessions[game]
        .as_ref()
        .and_then(|session| background(cx.app, session));
    let id = format!("sandbox-hud-document-{game}");
    DOCUMENTS.with(|docs| {
        let mut docs = docs.borrow_mut();
        let doc = &mut docs[game];
        if doc
            .last_frame
            .is_none_or(|last| last.saturating_add(1) < ui.frame_count())
            && (doc.drag.is_some() || doc.view.drags())
        {
            doc.cancel_drag();
        }
        doc.last_frame = Some(ui.frame_count());
        if let Some(session) = cx.app.sandbox_design.sessions[game].as_mut() {
            doc.read(
                session,
                &state,
                shape,
                before,
                weapons || cx.app.sandbox_design.weapons.selected.is_some(),
            );
        }
        if !before && cx.app.sandbox_design.picture_view.of_game() {
            doc.cancel_drag();
            if cx.app.sandbox_design.picture_view == pieces::Show::Difference {
                let icon = picture_icon(cx.app, doc);
                doc.texture(cx, &id, background, icon);
            }
            game_picture(cx, area, doc);
            return;
        }
        if weapons {
            weapon_picture(cx, doc, &id, background, area, shape);
        } else {
            if cx.focused {
                keys::here(|| {
                    vec![Works {
                        place: "HUD Design",
                        rows: [
                            ("Return, Tab", "Pick a piece"),
                            ("Arrows", "Move the picked piece"),
                            ("Shift+Arrows", "Move ten pixels"),
                            ("Escape", "Cancel the drag or clear the pick"),
                            ("B", "Show the original HUD"),
                            ("F", "Fit the picture"),
                            ("0", "Show at original size"),
                        ]
                        .map(|(key, does)| (key.into(), does.into()))
                        .into(),
                    }]
                });
            }
            let icon = picture_icon(cx.app, doc);
            let texture = doc.texture(cx, &id, background, icon);
            let mut pick = cx.app.sandbox_design.pick;
            doc.view.snaps = !cx.app.sandbox_design.free_drag;
            let hits = area.draw(ui, |area| draw_flat(ui, area.size(), doc, texture, pick)).unwrap_or_default();
            if doc.view.drags() || hits.iter().any(|hit| matches!(hit, Hit::Put { .. })) {
                // Keep the frame still until placement has finished.
                cx.app.sandbox_design.playback.playing = false;
            }
            if !hits.is_empty() {
                crate::perf::keep_drawing("HUD placement");
            }
            if let Some(session) = cx.app.sandbox_design.sessions[game].as_mut()
                && answer(session, doc, &mut pick, hits).is_err()
            {
                cx.app.error("The HUD piece could not be moved");
            }
            cx.app.sandbox_design.pick = pick;
        }
    });
}

/// Whether the panel of the weapon held has a place for its picture. Halo 2
/// draws it in the panel itself.
fn has_weapon_picture(app: &App) -> bool {
    let d = &app.sandbox_design;
    GAMES[d.game] == "halo2" || d.sessions[d.game].as_ref().is_none_or(|session| {
        huds(session).any(|hud| hud.widgets.iter().any(|widget| PICTURES.contains(&widget.name.as_str())))
    })
}

fn weapon_picture(
    cx: &mut Cx<'_, '_>,
    doc: &mut Document,
    id: &str,
    background: Option<Arc<Picture>>,
    area: Area,
    shape: Shape,
) {
    let [w, h] = shape.size();
    let slot = doc
        .drawing
        .as_ref()
        .and_then(|shot| shot.slot.as_ref())
        .filter(|slot| {
            let [x, y, right, bottom] = slot.at;
            x >= 0 && y >= 0 && right <= w as i32 && bottom <= h as i32
        });
    let at = slot.map(|slot| slot.at);
    let panel = slot.map(WeaponSlot::size);
    cx.app.sandbox_design.weapons.panel = panel;
    if doc.drawing.as_ref().is_some_and(|shot| shot.before) {
        let texture = doc.texture(cx, id, background, None);
        passive(cx.ui, area, texture, shape.size(), NO_HUD, space::edge());
        return;
    }
    let icon = panel.and_then(|[w, h]| {
        super::icon(cx.app, w, h)
            .ok()
            .filter(|p| p.len() == w * h * 4)
    });
    let no_icon = icon.is_none();
    let texture = doc.texture(cx, id, background, icon);
    let ui = cx.ui;
    let (corner, _) = area.corners();
    area.draw(ui, |area| {
        let (origin, scale) = passive(ui, area, texture, shape.size(), NO_HUD, space::edge());
        if let (Some(_), Some([x, y, right, bottom])) = (texture, at) {
            super::weapons::overlay(
                cx, area,
                [
                    origin[0] + x as f32 * scale,
                    origin[1] + y as f32 * scale,
                    (right - x) as f32 * scale,
                    (bottom - y) as f32 * scale,
                ],
            );
        }
    });
    if texture.is_some()
        && cx.app.sandbox_design.weapons.selected.is_some()
        && (at.is_none() || no_icon)
    {
        let words = if at.is_none() && !has_weapon_picture(cx.app) {
            ["This HUD was imported before weapons had pictures. Import Halo again in Games", "", "This HUD was imported before weapons had pictures. Import Halo 3 again in Games"][cx.app.sandbox_design.game]
        } else if at.is_none() {
            "No weapon picture is visible in this HUD state"
        } else {
            "The selected weapon picture is unavailable"
        };
        feedback::picture_toasts(
            ui,
            [corner[0], corner[1], area.width(), area.height()],
            [(words, Level::Info)],
        );
    }
}

/// The mixer's read-only HUD picture. Drawing uses the session's local art cache.
pub(crate) fn preview(cx: &mut Cx<'_, '_>, session: &mut HudSession, room: [f32; 2]) {
    let state = HudState { mode: Mode::Full, ..cx.app.hud.state.clone() };
    let shape = Shape::new(hud_edit::shapes::WINDOWS[1], state.mode, cx.app.shapes.centred);
    let background = background(cx.app, session);
    MIXER.with(|doc| {
        let mut doc = doc.borrow_mut();
        doc.read(session, &state, shape, false, false);
        let texture = doc.texture(cx, "sandbox-hud-mixer", background, None);
        passive(
            cx.ui,
            Area::here(cx.ui, room),
            texture,
            shape.size(),
            NO_HUD,
            0.0,
        );
    });
}

#[cfg(test)]
mod tests {
    use dear_imgui_rs::Condition;

    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};

    fn session() -> HudSession {
        let (bytes, hud, ..) = hud_edit::fixture::build();
        let source = MapSource {
            bytes: Some(Arc::from(bytes)),
            ..MapSource::file("hudtest.map")
        };
        let mut session = HudSession::open_with(source, "hudtest", None).unwrap();
        session.select(hud).unwrap();
        session
    }

    #[test]
    fn mouse_drag_and_shift_arrow_move_the_drawn_piece_and_undo_separately() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([730.0, 575.0], 1.0).unwrap();
        let mut session = session();
        let state = HudState::default();
        let mut doc = Document::default();
        let mut pick = None;
        let room = [672.0, 512.0];
        doc.view.snaps = false;
        let mut frame = |h: &mut Headless| {
            h.draw(|ui| {
                crate::ui::kit::begin_frame(ui);
                ui.window("HUD canvas test")
                    .position([0.0; 2], Condition::Always)
                    .size([720.0, 565.0], Condition::Always)
                    .build(|| {
                        doc.read(
                            &mut session,
                            &state,
                            Shape::new(hud_edit::shapes::WINDOWS[0], state.mode, false),
                            false,
                            false,
                        );
                        let hits = draw_flat(ui, room, &mut doc, None, pick);
                        answer(&mut session, &mut doc, &mut pick, hits).unwrap();
                    });
                crate::ui::kit::end_frame(ui);
            })
            .unwrap();
            let item = crate::probe::items()
                .into_iter()
                .find(|p| p.label.ends_with("###sandbox-hud-design-bitmap:0"))
                .unwrap();
            (
                [item.rect[0], item.rect[1]],
                pick,
                session.history().count(),
            )
        };
        let (start, _, _) = frame(&mut h);
        let down = [start[0] + 8.0, start[1] + 5.0];
        let to = [down[0] + 17.0, down[1] - 11.0];
        h.mouse(down, false);
        frame(&mut h);
        h.mouse(down, true);
        let (_, picked, _) = frame(&mut h);
        let key = WidgetKey {
            kind: WidgetKind::Bitmap,
            index: 0,
        };
        assert_eq!(picked, Some(key));
        h.mouse(to, true);
        assert_eq!(frame(&mut h).2, 0, "a drag proposal is not an edit");
        h.mouse(to, false);
        assert_eq!(frame(&mut h).2, 1);
        let at = frame(&mut h).0;
        assert_eq!(at, [start[0] + 17.0, start[1] - 11.0]);

        h.hold(Key::ModShift, true);
        h.hold(Key::RightArrow, true);
        assert_eq!(frame(&mut h).2, 2);
        h.hold(Key::RightArrow, false);
        h.hold(Key::ModShift, false);
        assert_eq!(frame(&mut h).0, [at[0] + 10.0, at[1]]);
        drop(frame);
        assert_eq!(
            session
                .hud()
                .unwrap()
                .widget(key)
                .unwrap()
                .offset(Mode::Full),
            (27, -51)
        );
        session.undo().unwrap();
        assert_eq!(
            session
                .hud()
                .unwrap()
                .widget(key)
                .unwrap()
                .offset(Mode::Full),
            (17, -51)
        );
        session.undo().unwrap();
        assert_eq!(
            session
                .hud()
                .unwrap()
                .widget(key)
                .unwrap()
                .offset(Mode::Full),
            (0, -40)
        );
        assert!(!session.is_dirty());
    }

    #[test]
    fn cancelled_drag_leaves_no_edit() {
        let mut session = session();
        let mut doc = Document::default();
        doc.read(
            &mut session,
            &HudState::default(),
            Shape::new(hud_edit::shapes::WINDOWS[0], Mode::Full, false),
            false,
            false,
        );
        let was = doc.drawing.as_ref().unwrap().parts[0].at;
        let mut pick = None;
        answer(
            &mut session,
            &mut doc,
            &mut pick,
            vec![Hit::Put {
                part: 0,
                at: was.map(|v| v + 12.0),
                done: false,
            }],
        )
        .unwrap();
        assert!(doc.drag.is_some());
        answer(
            &mut session,
            &mut doc,
            &mut pick,
            vec![Hit::Put {
                part: 0,
                at: was,
                done: true,
            }],
        )
        .unwrap();
        assert!(doc.drag.is_none());
        assert!(!session.can_undo());
    }

    #[test]
    fn baked_weapon_slot_uses_the_silhouette_and_leaves_the_panel_edge() {
        let [w, h] = [14, 12];
        let mut sprite = vec![0; w * h * 4];
        let at = |x, y| (y * w + x) * 4;
        for y in 0..h {
            for x in 0..w {
                let c = if y == 0 {
                    [0, 0, 100, 145]
                } else {
                    [0, 0, 0, 100]
                };
                let i = at(x, y);
                sprite[i..i + 4].copy_from_slice(&c);
            }
        }
        for x in 4..8 {
            sprite[at(x, 5)..at(x, 5) + 4].copy_from_slice(&[0, 0, 250, 160]);
        }
        let rect = Rect {
            x0: 20.0,
            y0: 10.0,
            x1: 34.0,
            y1: 22.0,
        };
        let slot = WeaponSlot::from_sprite(rect, [w, h], &sprite, 0, true).unwrap();
        assert_eq!(slot.at, [24, 15, 28, 16]);
        let flipped = WeaponSlot::from_sprite(rect, [w, h], &sprite, 1, true).unwrap();
        assert_eq!(flipped.at, [26, 15, 30, 16]);

        let mut canvas = Canvas::backdrop();
        for y in 0..h {
            for x in 0..w {
                let p = sprite[at(x, y)..][..4].try_into().unwrap();
                canvas.blend(20 + x as i32, 10 + y as i32, p);
            }
        }
        let pixel = |x: usize, y: usize| (y * SCREEN[0] as usize + x) * 4;
        let edge = pixel(24, 10);
        let old_edge = canvas.rgba[edge..edge + 4].to_vec();
        slot.clear(&mut canvas);
        let old = pixel(24, 15);
        let bare = pixel(23, 15);
        assert_eq!(canvas.rgba[old..old + 4], canvas.rgba[bare..bare + 4]);
        slot.paint(
            &mut canvas,
            &[50, 100, 200, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        );
        assert_eq!(&canvas.rgba[old..old + 4], &[50, 100, 200, 255]);
        assert_eq!(&canvas.rgba[edge..edge + 4], &old_edge);
    }

    #[test]
    fn available_level_art_replaces_the_matte_and_the_preview_crops_to_its_viewport() {
        let shape = Shape::new(hud_edit::shapes::WINDOWS[0], Mode::Quarter, false);
        let mut canvas = shape
            .draw(
                &mut session(),
                &HudState {
                    mode: Mode::Quarter,
                    ..Default::default()
                },
                false,
            )
            .unwrap()
            .canvas;
        canvas.blend(1, 0, [99, 123, 194, 255]);
        let level = Picture {
            width: 1,
            height: 1,
            rgba: vec![11, 12, 13, 255],
        };
        put_background(&mut canvas, &level);
        let crop = canvas;
        assert_eq!([crop.width, crop.height], [320, 240]);
        assert_eq!(&crop.rgba[..8], &[11, 12, 13, 255, 99, 123, 194, 255]);
        assert_eq!(&crop.rgba[crop.rgba.len() - 4..], &[11, 12, 13, 255]);
    }
}

fn picture_icon(app: &App, doc: &Document) -> Option<Vec<u8>> {
    let [w, h] = doc.drawing.as_ref().filter(|shot| !shot.before)?.slot.as_ref()?.size();
    super::icon(app, w, h).ok()
}

fn game_picture(cx: &mut Cx<'_, '_>, area: Area, doc: &Document) {
    let going = "The game is taking its picture";
    let view = cx.app.sandbox_design.picture_view;
    let capture = &mut cx.app.sandbox_design.game_picture;
    let picture = match capture.capture.as_ref() {
        Some(Ok(game)) if view == pieces::Show::Difference => {
            if let Some(draft) = doc.presented.as_ref().map(|presented| &presented.picture) {
                if capture.difference.as_ref().is_none_or(|old| {
                    !Arc::ptr_eq(&old.draft, draft) || !Arc::ptr_eq(&old.game, game)
                }) {
                    capture.difference = Some(super::game_picture::Difference::new(draft, game));
                }
                capture.difference.as_ref().map(|result| &result.picture)
            } else {
                None
            }
        }
        other => other,
    };
    match picture {
        Some(Ok(picture)) => {
            let texture = cx.studio.map_list.picture(cx.gpu, "sandbox-game-hud", picture);
            passive(cx.ui, area, texture, [picture.width as f32, picture.height as f32],
                "The game's picture could not be shown", space::edge());
        }
        Some(Err(why)) => {
            passive(cx.ui, area, None, SCREEN, why, space::edge());
        }
        None => {
            passive(cx.ui, area, None, SCREEN, going, space::edge());
        }
    }
}
