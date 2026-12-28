//! A picture of many: the row of them over the page, and the Frames pane
//! with what plays them, one run of them after the other, and the parts of
//! them it cuts out.

use std::collections::BTreeMap;
use std::sync::Arc;

use bitmap_edit::{Canvas, LayerId, Rect, resample};
use dear_imgui_rs::{Key, TextureId, Ui};
use map::TagId;

use super::layers::over_squares;
use crate::app::map_pack::Picture;
use crate::app::textures::{BitmapAction, OpenBitmap, SequenceInfo};
use crate::app::{Action, App};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{Number, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tile::{Layer, Small};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll, still};
use crate::ui::screens::parts::{opens, words_in};
use crate::ui::shell::Cx;

/// A small picture of the row, and the row.
const SIDE: f32 = 44.0;
pub(super) const ROW: f32 = SIDE + 2.0 * space::ICON;
const STEP: f32 = SIDE + space::ICON;
/// A small picture's pixels, a side at most.
const PIXELS: u32 = 96;

/// Every picture of a bitmap: its images, their sides and their slices.
pub(super) fn all(open: &OpenBitmap) -> Vec<LayerId> {
    open.images.iter().flat_map(|i| i.layers.iter().copied()).collect()
}

/// What one of them is called.
fn name(open: &OpenBitmap, at: LayerId) -> String {
    let info = open.images.get(at.image as usize);
    let part = match info.map(|i| i.kind.as_str()) {
        Some("Cube") => format!("Side {}", at.face + 1),
        Some("D3") => format!("Slice {}", at.slice + 1),
        _ => return format!("Picture {}", at.image + 1),
    };
    if open.images.len() > 1 { format!("Picture {}, {}", at.image + 1, part.to_lowercase()) } else { part }
}

/// Which of the tag's pictures is in front, in words, when it has many.
pub(super) fn said(app: &App, tag: TagId, at: LayerId) -> Option<String> {
    let open = app.textures.open.get(&tag)?;
    let all = all(open);
    let n = all.iter().position(|a| *a == at).filter(|_| all.len() > 1)?;
    Some(format!("{} of {}", name(open, at), all.len()))
}

/// A sprite's box in the picture's pixels, its near corner and its far one.
type Cut = [[f32; 2]; 2];

/// A change of a number or a name that is not let go yet.
#[derive(Clone, Debug, PartialEq)]
enum Draft {
    Name(usize, String),
    Range(usize, [f32; 2]),
    Sprite(usize, usize, SpriteDraft),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SpriteDraft {
    image: f32,
    /// Its corners, in shares of its picture: left, right, top, bottom.
    bounds: [f32; 4],
    middle: [f32; 2],
}

struct Kept {
    of: Canvas,
    picture: Arc<Picture>,
}

#[derive(Default)]
pub(super) struct Frames {
    small: BTreeMap<(LayerId, Option<[u32; 4]>), Kept>,
    /// How far along the row is.
    from: f32,
    /// The one that is in sight already.
    seen: Option<LayerId>,
    folded: BTreeMap<usize, bool>,
    /// The sprite picked: its sequence and its place there.
    picked: Option<(usize, usize)>,
    draft: Option<Draft>,
    /// How many pictures there were as one was asked for.
    asked: Option<usize>,
}

/// The part of `c` in `r`, no larger than a small picture, over squares.
fn small_of(c: &Canvas, r: Rect) -> Option<Arc<Picture>> {
    let (r, rgba) = c.read_rect(r);
    let most = r.w.max(r.h);
    if r.is_empty() || most == 0 {
        return None;
    }
    let [w, h] = [r.w, r.h].map(|s| (s * PIXELS.min(most) / most).max(1));
    let mut rgba = resample(&rgba, r.w, r.h, w, h).ok()?;
    over_squares(&mut rgba, w);
    Some(Arc::new(Picture { width: w, height: h, rgba }))
}

impl Frames {
    /// Another tag is in front.
    pub(super) fn other(&mut self, cx: &mut Cx<'_, '_>) {
        *self = Self::default();
        cx.studio.map_list.forget(cx.gpu, "picture-frame-");
    }

    /// The picture that is worked on: `at`, the one that was just added, or
    /// the first when it has gone.
    pub(super) fn follow(&mut self, app: &App, tag: TagId, at: LayerId) -> LayerId {
        let Some(open) = app.textures.open.get(&tag) else { return at };
        if self.asked.is_some_and(|n| open.images.len() > n) {
            self.asked = None;
            return LayerId::new(open.images.len() as u32 - 1, 0, 0);
        }
        if open.bitmap.layer(at).is_some() || open.images.is_empty() { at } else { all(open).first().copied().unwrap_or_default() }
    }

    fn picture(&mut self, cx: &mut Cx<'_, '_>, tag: TagId, at: LayerId, part: Option<Rect>) -> Option<TextureId> {
        let canvas = cx.app.textures.open.get(&tag)?.bitmap.layer(at)?.canvas.clone();
        let key = (at, part.map(|r| [r.x, r.y, r.w, r.h]));
        let same = |k: &&Kept| (k.of.width(), k.of.height()) == (canvas.width(), canvas.height()) && k.of.changed_rect(&canvas).is_empty();
        let picture = match self.small.get(&key).filter(same) {
            Some(kept) => Arc::clone(&kept.picture),
            None => {
                let picture = small_of(&canvas, part.unwrap_or_else(|| canvas.bounds()))?;
                self.small.insert(key, Kept { of: canvas, picture: Arc::clone(&picture) });
                picture
            }
        };
        let id = match part {
            None => format!("picture-frame-{at}"),
            Some(r) => format!("picture-frame-{at}-{}-{}-{}-{}", r.x, r.y, r.w, r.h),
        };
        cx.studio.map_list.picture(cx.gpu, &id, &picture)
    }

    /// The row of all of them over the page, `room` wide. The one asked for.
    pub(super) fn row(&mut self, cx: &mut Cx<'_, '_>, tag: TagId, now: LayerId, room: f32) -> Option<LayerId> {
        let ui = cx.ui;
        let list = all(cx.app.textures.open.get(&tag)?);
        let wide = list.len() as f32 * STEP - space::ICON;
        let sight = (room - 2.0 * space::EDGE).max(SIDE);
        let most = (wide - sight).max(0.0);
        let at = list.iter().position(|a| *a == now).unwrap_or(0);
        if self.seen != Some(now) {
            self.seen = Some(now);
            let x = at as f32 * STEP;
            self.from = self.from.clamp(x + SIDE - sight, x);
        }
        let mut to = None;
        still(ui, "##picture-frames", [room, ROW], || {
            if ui.is_window_hovered() {
                self.from -= (ui.io().mouse_wheel() + ui.io().mouse_wheel_h()) * STEP;
            }
            self.from = self.from.clamp(0.0, most);
            let [x, y] = ui.cursor_screen_pos();
            let first = (self.from / STEP).floor() as usize;
            let count = (sight / STEP).ceil() as usize + 1;
            for (n, id) in list.iter().copied().enumerate().skip(first).take(count) {
                let picture = self.picture(cx, tag, id, None);
                let Some(open) = cx.app.textures.open.get(&tag) else { return };
                let words = name(open, id);
                let size = open.bitmap.layer(id).map_or([1, 1], |l| [l.canvas.width(), l.canvas.height()]);
                let note = format!("{} \u{d7} {}", size[0], size[1]);
                ui.set_cursor_screen_pos([x + space::EDGE + n as f32 * STEP - self.from, y + space::ICON]);
                let tip = Tip::new(&words, "Works on this one. Left and Right go to the ones beside it").note(&note);
                let on = Small { id: &format!("frame-{n}"), tip, picture, size, on: id == now }.show(ui, SIDE);
                if on.clicked {
                    to = Some(id);
                }
                for (key, by) in [(Key::LeftArrow, -1), (Key::RightArrow, 1)] {
                    if on.key(ui, key) {
                        to = at.checked_add_signed(by).and_then(|n| list.get(n)).copied().or(to);
                    }
                }
            }
        });
        to
    }

    /// The Frames pane. Answers the picture a row of it asked for.
    pub(super) fn pane(&mut self, cx: &mut Cx<'_, '_>, tag: TagId, now: LayerId) -> Option<LayerId> {
        let ui = cx.ui;
        let open = cx.app.textures.open.get(&tag)?;
        let off = open.parts.as_ref().err().map(|why| format!("Nothing can be added or changed: {why}"));
        let (runs, images) = (open.sequences(), open.images.len());
        let off = off.as_deref();
        self.finish(ui, cx.actions, tag);
        self.tools(cx, tag, now, &runs, images, off);
        let mut to = None;
        scroll(ui, "##picture-frames-rows", [cx.room[0], (cx.room[1] - size::PANE_TOOLS).max(1.0)], || {
            if let Some(why) = off {
                words_in(ui, why);
            }
            if runs.is_empty() {
                words_in(ui, if images > 1 { "Nothing here plays its pictures" } else { "One picture, that nothing plays" });
            }
            for run in &runs {
                to = self.run(cx, tag, run, images, off).or(to);
            }
        });
        to
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>, tag: TagId, now: LayerId, runs: &[SequenceInfo], images: usize, off: Option<&str>) {
        let ui = cx.ui;
        let flat = cx.app.textures.open.get(&tag).and_then(|o| o.images.get(now.image as usize)).is_some_and(|i| i.kind == "D2");
        let mut ask = None;
        bar::pane_tools(ui, cx.room[0], size::TOOL, |end| match end {
            End::Left => {
                let copy = Tool::new("frames-add", Icon::Add, "New picture", "Adds an empty picture like this one after the last").key(Bound::None);
                if copy.off(off.or((!flat).then_some("Only a flat picture can have another beside it"))).show(ui) {
                    self.asked = Some(images);
                    ask = Some(BitmapAction::AddImage { tag, from: Some(now.image as usize), width: None, height: None, format: None });
                }
                bar::next(ui);
                let run = Tool::new("frames-run", Icon::Playlist, "New run", "Adds a run that plays this picture alone, to start with").key(Bound::None);
                if run.off(off).show(ui) {
                    ask = Some(BitmapAction::AddSequence { tag, first: now.image as usize, count: 1, label: format!("run_{}", runs.len() + 1) });
                }
                bar::next(ui);
                let none = self.picked.is_none() && runs.is_empty();
                let part = Tool::new("frames-part", Icon::Marquee, "New part", "Cuts another part out of the pictures of the run").key(Bound::None);
                if part.off(off.or(none.then_some("Add a run first"))).show(ui) {
                    let run = self.picked.map_or(0, |(run, _)| run);
                    self.picked = Some((run, runs.get(run).map_or(0, |r| r.sprites)));
                    ask = Some(BitmapAction::SetSprite { tag, sequence: run, sprite: None, image: None, bounds: None, registration: None });
                }
            }
            End::Right => {
                let remove = Tool::new("frames-remove", Icon::Delete, "Delete", "Takes the picked part out of its run").key(Bound::None);
                if remove.off(off.or(self.picked.is_none().then_some("No part is picked"))).show(ui)
                    && let Some((sequence, sprite)) = self.picked.take()
                {
                    ask = Some(BitmapAction::RemoveSprite { tag, sequence, sprite });
                }
            }
        });
        cx.actions.extend(ask.map(Action::Bitmap));
    }

    /// Makes what was typed or dragged one step once it is let go.
    fn finish(&mut self, ui: &Ui, actions: &mut Vec<Action>, tag: TagId) {
        if ui.is_any_item_active() {
            return;
        }
        let action = match self.draft.take() {
            None => return,
            Some(Draft::Name(sequence, name)) => BitmapAction::SetSequence { tag, sequence, label: Some(name), first: None, count: None },
            Some(Draft::Range(sequence, [first, count])) => {
                BitmapAction::SetSequence { tag, sequence, label: None, first: Some((first - 1.0).max(0.0) as usize), count: Some(count.max(1.0) as u16) }
            }
            Some(Draft::Sprite(sequence, sprite, d)) => BitmapAction::SetSprite {
                tag,
                sequence,
                sprite: Some(sprite),
                image: Some((d.image - 1.0).max(0.0) as usize),
                bounds: Some(d.bounds),
                registration: Some(d.middle),
            },
        };
        actions.push(Action::Bitmap(action));
    }

    fn run(&mut self, cx: &mut Cx<'_, '_>, tag: TagId, run: &SequenceInfo, images: usize, off: Option<&str>) -> Option<LayerId> {
        let ui = cx.ui;
        let n = run.index;
        let title = if run.label.is_empty() { format!("Run {}", n + 1) } else { run.label.clone() };
        let folded = self.folded.entry(n).or_insert(n > 0);
        let mut shows = !*folded;
        let note = if run.count == 1 { "1 picture".to_owned() } else { format!("{} pictures", run.count) };
        opens(ui, &format!("frames-run-{n}"), &title, &note, &mut shows);
        *folded = !shows;
        if !shows {
            return None;
        }
        let mut typed = match &self.draft {
            Some(Draft::Name(k, name)) if *k == n => name.clone(),
            _ => run.label.clone(),
        };
        let (id, tip) = (format!("frames-name-{n}"), Tip::new("Name", "What plays it asks for it by this"));
        Property { id: &id, tip, off, ..Property::default() }.show(ui, |w, _| {
            if TextField::new(&format!("{id}-is"), tip, "A name", w).off(off).show(ui, &mut typed) {
                self.draft = Some(Draft::Name(n, typed.clone()));
            }
        });
        let mut range = match self.draft {
            Some(Draft::Range(k, range)) if k == n => range,
            _ => [f32::from(run.first) + 1.0, f32::from(run.count)],
        };
        let (id, tip) = (format!("frames-range-{n}"), Tip::new("Plays", "The first picture of it, and how many"));
        Property { id: &id, tip, off, ..Property::default() }.show(ui, |w, _| {
            let each = ((w - space::FIELD) * 0.5).floor();
            let ends = [("From", [1.0, images as f32]), ("How many", [1.0, images as f32])];
            bar::action_group_spaced(ui, space::FIELD, |row| {
                for (k, (name, ends)) in ends.into_iter().enumerate() {
                    row.item(each, |ui| {
                        let number = Number::new(["first", "count"][k], Tip::new(name, tip.does), each).ends(ends).step(0.1, 0).off(off);
                        let _id = ui.push_id(n as i32);
                        if number.show(ui, &mut range[k]) {
                            self.draft = Some(Draft::Range(n, range.map(f32::round)));
                        }
                    });
                }
            });
        });
        let mut to = None;
        for k in 0..run.sprites {
            to = self.sprite(cx, tag, (n, k)).or(to);
        }
        if let Some((_, k)) = self.picked.filter(|p| p.0 == n && p.1 < run.sprites) {
            self.sprite_fields(cx, tag, (n, k), images, off);
        }
        to
    }

    /// A part of a run, by its picture and its size.
    fn sprite(&mut self, cx: &mut Cx<'_, '_>, tag: TagId, at: (usize, usize)) -> Option<LayerId> {
        let ui = cx.ui;
        let v = cx.app.textures.open.get(&tag)?.sprite(at.0, at.1)?;
        let of = LayerId::new(u32::try_from(v.image).ok()?, 0, 0);
        let size = size_of(cx.app, tag, of)?;
        let [a, b] = in_pixels([v.left, v.right, v.top, v.bottom], size);
        let part = Rect::new(a[0].max(0.0) as u32, a[1].max(0.0) as u32, (b[0] - a[0]).max(1.0) as u32, (b[1] - a[1]).max(1.0) as u32);
        let picture = self.picture(cx, tag, of, Some(part));
        let (name, note) = (format!("Part {}", at.1 + 1), format!("Picture {}, {} \u{d7} {}", of.image + 1, part.w, part.h));
        let row = Layer {
            id: &format!("frames-part-{}-{}", at.0, at.1),
            tip: Tip::new(&name, "Shows it on its picture. The Move tool drags its corners there"),
            note: &note,
            share: "",
            picture,
            icon: Icon::Picture,
            selected: self.picked == Some(at),
            focused: cx.focused,
            shown: None,
        };
        let hit = row.show(ui);
        if hit.clicked {
            self.picked = Some(at);
        }
        hit.clicked.then_some(of)
    }

    fn sprite_fields(&mut self, cx: &mut Cx<'_, '_>, tag: TagId, at: (usize, usize), images: usize, off: Option<&str>) {
        let ui = cx.ui;
        let Some(v) = cx.app.textures.open.get(&tag).and_then(|o| o.sprite(at.0, at.1)) else { return };
        let was = SpriteDraft { image: f32::from(v.image) + 1.0, bounds: [v.left, v.right, v.top, v.bottom], middle: v.registration };
        let mut now = match self.draft {
            Some(Draft::Sprite(run, k, d)) if (run, k) == at => d,
            _ => was,
        };
        let Some(size) = size_of(cx.app, tag, LayerId::new((now.image - 1.0).max(0.0) as u32, 0, 0)) else { return };
        let before = now;
        let tip = Tip::new("Picture", "Which picture it is cut from");
        Property { id: "part-picture", tip, off, ..Property::default() }.show(ui, |w, _| {
            Number::new("part-picture-is", tip, w).ends([1.0, images as f32]).step(0.1, 0).off(off).show(ui, &mut now.image);
        });
        now.image = now.image.round();
        let mut pair = |id: &str, name: &str, does: &str, names: [&str; 2], v: &mut [f32; 2], decimals: usize| {
            let tip = Tip::new(name, does);
            Property { id, tip, off, ..Property::default() }.show(ui, |w, _| {
                let each = ((w - space::FIELD) * 0.5).floor();
                bar::action_group_spaced(ui, space::FIELD, |row| {
                    for (k, (name, value)) in names.into_iter().zip(v.iter_mut()).enumerate() {
                        row.item(each, |ui| Number::new(&format!("{id}-{k}"), Tip::new(name, does), each).step(if decimals == 0 { 1.0 } else { 0.01 }, decimals).off(off).show(ui, value));
                    }
                });
            });
        };
        let [mut a, mut b] = in_pixels(now.bounds, size);
        let boxed = [a, b];
        pair("part-from", "From", "Its top left corner, in pixels across and down", ["Across", "Down"], &mut a, 0);
        pair("part-to", "To", "Its lower right corner, in pixels across and down", ["Across", "Down"], &mut b, 0);
        if [a, b] != boxed {
            now.bounds = in_shares([a, b], size);
        }
        pair("part-middle", "Middle", "What stays put as the parts change, in shares of the part across and down", ["Across", "Down"], &mut now.middle, 2);
        if now != before {
            self.draft = Some(Draft::Sprite(at.0, at.1, now));
        }
        let [x, y] = ui.cursor_screen_pos();
        end_at(ui, [x, y + space::ICON]);
    }

    /// The box of the picked part, when picture `now` is the one it is of.
    pub(super) fn cut(&self, app: &App, tag: TagId, now: LayerId) -> Option<Cut> {
        let (run, k) = self.picked?;
        let v = app.textures.open.get(&tag)?.sprite(run, k)?;
        let bounds = match self.draft {
            Some(Draft::Sprite(r, s, d)) if (r, s) == (run, k) => d.bounds,
            _ => [v.left, v.right, v.top, v.bottom],
        };
        let here = u32::try_from(v.image).is_ok_and(|i| i == now.image);
        here.then(|| size_of(app, tag, now)).flatten().map(|size| in_pixels(bounds, size))
    }

    /// Puts the picked part's box where it was dragged.
    pub(super) fn cut_to(&self, app: &App, tag: TagId, now: LayerId, to: Cut) -> Option<Action> {
        let (sequence, sprite) = self.picked?;
        let bounds = Some(in_shares(to, size_of(app, tag, now)?));
        Some(Action::Bitmap(BitmapAction::SetSprite { tag, sequence, sprite: Some(sprite), image: None, bounds, registration: None }))
    }
}

fn size_of(app: &App, tag: TagId, at: LayerId) -> Option<[f32; 2]> {
    let c = &app.textures.open.get(&tag)?.bitmap.layer(at)?.canvas;
    Some([c.width() as f32, c.height() as f32])
}

/// Left, right, top and bottom as shares, in whole pixels.
fn in_pixels([l, r, t, b]: [f32; 4], [w, h]: [f32; 2]) -> Cut {
    [[l * w, t * h], [r * w, b * h]].map(|p| p.map(f32::round))
}

fn in_shares([a, b]: Cut, [w, h]: [f32; 2]) -> [f32; 4] {
    let (x, y) = ([a[0], b[0]], [a[1], b[1]]);
    let share = |v: f32, side: f32| (v / side.max(1.0)).clamp(0.0, 1.0);
    [share(x[0].min(x[1]), w), share(x[0].max(x[1]), w), share(y[0].min(y[1]), h), share(y[0].max(y[1]), h)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_goes_to_shares_and_back() {
        let bounds = in_shares([[48.0, 8.0], [16.0, 40.0]], [64.0, 64.0]);
        assert_eq!(bounds, [0.25, 0.75, 0.125, 0.625], "whichever corner was dragged past the other");
        assert_eq!(in_pixels(bounds, [64.0, 64.0]), [[16.0, 8.0], [48.0, 40.0]]);
        assert_eq!(in_shares([[-9.0, 0.0], [90.0, 64.0]], [64.0, 64.0]), [0.0, 1.0, 0.0, 1.0]);
    }

    #[test]
    fn a_small_picture_keeps_its_shape() {
        let c = Canvas::new(256, 64, [200, 10, 10, 255]).unwrap();
        let small = small_of(&c, c.bounds()).unwrap();
        assert_eq!((small.width, small.height), (96, 24));
        assert_eq!(small_of(&c, Rect::new(8, 8, 4, 2)).map(|p| (p.width, p.height)), Some((4, 2)));
    }
}
