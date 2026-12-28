//! One large preview. The smaller views share its source images and camera
//! framing so picking a finish does not move the object under the pointer.

use super::*;
use crate::app::model_view::Orbit;
use crate::ui::kit::card;
use crate::ui::kit::easel::{Easel, View};
use crate::ui::kit::layout::{Dock, Edge, Len};
use crate::ui::kit::stage::Stage as Model;
use crate::ui::kit::tile::Small;
use crate::ui::screens::parts::texels;

#[derive(Default)]
pub(super) struct Stage {
    serial: Option<u64>,
    orbit: Orbit,
    flat: View,
    original: Option<(PathBuf, Option<Arc<Picture>>)>,
    images: HashMap<PathBuf, Option<Arc<Picture>>>,
    run: Option<u64>,
    part: Option<usize>,
    unavailable: bool,
}

impl Stage {
    pub(super) fn available(&self, d: &Draft) -> bool {
        self.serial != Some(d.serial) || !self.unavailable
    }

    fn prepare(&mut self, draft: &Draft) -> Option<Arc<Picture>> {
        if self.serial != Some(draft.serial) {
            *self = Self { serial: Some(draft.serial), ..Self::default() };
        }
        if self.run != draft.run || self.part != draft.part {
            self.images.clear();
            self.run = draft.run;
            self.part = draft.part;
        }
        let source = draft.original.as_ref().or_else(|| draft.references.first())?;
        if self.original.as_ref().is_none_or(|(path, _)| path != &source.path) {
            // The reference path holds only the picker's small preview.
            let decoded = picture_files::read(&source.bytes).ok().map(|p| {
                Arc::new(Picture { width: p.width, height: p.height, rgba: p.rgba })
            });
            self.original = Some((source.path.clone(), decoded));
        }
        self.original.as_ref()?.1.clone()
    }
}

fn pixels(ui: &Ui, room: [f32; 2]) -> [u32; 2] {
    let size = texels(ui, room);
    let scale = (1600.0 / size[0].max(size[1]) as f32).min(1.0);
    size.map(|n| ((n as f32 * scale).round() as u32).max(16))
}

impl References {
    pub(in crate::ui::screens::maker) fn draw(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        self.collect(cx.app);
        let ui = cx.ui;
        Area::here(ui, room).draw(ui, |area| self.draw_stage(cx, area));
    }

    fn draw_stage(&mut self, cx: &mut Cx<'_, '_>, room: Area) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, room);
        let pad = space::edge() + space::word();
        let strip = self.done().then(|| dock.cut(Edge::Bottom, Len::Is(size::LEVEL_PICTURE + pad + pad)));
        let stage = dock.rest();
        let front = super::super::has_keys(cx.app);
        let Some(d) = cx.app.maker.ui.picture.as_mut() else { return };
        if front { d.ready = false; }
        let source = self.stage.prepare(d);
        let original = d.original.as_ref().and(source.clone());
        let held = original.is_some() && ui.is_key_down(Key::Space) && super::super::free(ui);
        let before = held || d.before;
        let flat = d.flat || self.stage.unavailable;
        let part = d.part;
        let target = cx.app.make_picture_model_target();
        let path = self.preview(cx.app).filter(|_| !held);
        self.previewed = None;
        stage.draw(ui, |area| {
            self.preview_picture(cx, area, source, path, target.as_ref().filter(|_| !flat), part, before);
        });
        if self.running() && !stage.is_empty() {
            let stop = Button::new("maker-picture-stop", "Stop", "Stop this job and keep the request")
                .key(Bound::Panel(STOP));
            let ([x, y], _) = stage.corners();
            if feedback::picture_job(ui, [x, y, stage.width(), stage.height()], "Making pictures…", stop) {
                self.stop(cx.app);
            }
        } else if let Some(strip) = strip.filter(|_| self.done()) {
            let tag = target.as_ref().filter(|_| !self.stage.unavailable).map(|p| p.0.as_str());
            strip.draw(ui, |area| self.strip(cx, area, tag, original, before));
        }
    }

    fn preview_picture(
        &mut self,
        cx: &mut Cx<'_, '_>,
        area: Area,
        source: Option<Arc<Picture>>,
        path: Option<PathBuf>,
        model: Option<&(String, [u32; 2])>,
        part: Option<usize>,
        before: bool,
    ) {
        let selected = match path.as_deref() {
            Some(p) => read(&mut self.stage.images, p),
            None => source,
        };
        if let Some(pic) = selected {
            let visible = self.large(cx, pic, area.size(), model, part);
            if visible && !before && self.preview(cx.app) == path {
                self.previewed = path;
            }
        } else {
            let (title, hint) = if path.is_some() {
                ("Preview unavailable", "Make another picture to try again.")
            } else if self.running() {
                ("", "")
            } else {
                ("Start with words or a picture", "Describe what you want or drop a reference on the right.")
            };
            feedback::empty(cx.ui, "maker-picture-empty", Icon::Picture, title, hint, None, area.size());
        }
    }

    fn large(
        &mut self,
        cx: &mut Cx<'_, '_>,
        pic: Arc<Picture>,
        room: [f32; 2],
        target: Option<&(String, [u32; 2])>,
        part: Option<usize>,
    ) -> bool {
        let ui = cx.ui;
        if let Some((tag, dimensions)) = target {
            let size = pixels(ui, room);
            let orbit = self.stage.orbit;
            match cx.app.maker_model(tag, pic.clone(), size, orbit, part) {
                Ok(view) => {
                    let picture = view.as_ref().and_then(|v| cx.studio.map_list.picture(cx.gpu, "maker-main", v));
                    if view.is_none() {
                        crate::perf::keep_drawing("maker-model");
                    }
                    let hit = Model {
                        id: "maker-picture-model",
                        tip: Tip::new("On the model", "Click a part to change it. Drag to turn. Scroll to zoom."),
                        picture,
                        icon: Icon::Picture,
                        words: if view.is_none() { "Reading the model" } else { "" },
                        busy: false,
                    }.show(ui, room);
                    if hit.moved() {
                        let choosing = self.done() && (ui.is_key_down(Key::LeftArrow) || ui.is_key_down(Key::RightArrow));
                        self.stage.orbit.turn([if choosing { 0.0 } else { hit.turn[0] }, hit.turn[1]], hit.nearer);
                    }
                    if let Some(at) = hit.at.filter(|_| picture.is_some()) {
                        let point = [0, 1].map(|i| at[i] * size[i] as f32);
                        match cx.app.maker_pick_part(tag, *dimensions, size, orbit, point) {
                            Ok(Some(n)) if Some(n) != part => self.part(cx.app, Some(n)),
                            Err(why) => remember(cx.app, Err(why)),
                            _ => {}
                        }
                    }
                    return picture.is_some();
                }
                Err(_) => self.stage.unavailable = true,
            }
        }
        let picture = cx.studio.map_list.picture(cx.gpu, "maker-main", &pic);
        self.stage.flat.leave_arrows();
        Easel {
            id: "maker-picture-flat",
            tip: Tip::new("Flat picture", "Scroll to zoom and drag to move the picture"),
            picture,
            size: [pic.width, pic.height],
            around: false,
            grid: None,
        }.show(ui, room, &mut self.stage.flat, |_| Vec::new());
        picture.is_some()
    }

    fn strip(
        &mut self,
        cx: &mut Cx<'_, '_>,
        room: Area,
        tag: Option<&str>,
        original: Option<Arc<Picture>>,
        before: bool,
    ) {
        let ui = cx.ui;
        let kept = !self.result["kept"].is_null();
        let count = self.result["alternatives"].as_array().map_or(0, Vec::len);
        let more = count > 0 && !kept;
        let keep = Button::new("maker-picture-keep", if kept { "Kept" } else { "Keep" }, "Save this result as an undoable change")
            .key(Bound::Panel(KEEP_KEY)).tone(Tone::Primary).big();
        let again = Button::new("maker-picture-more", "More like this", "Add this finish to the references for the next Make")
            .key(Bound::Panel(MORE)).big();
        let gap = space::LEVEL_CARD_GAP;
        let buttons = if more { keep.natural(ui).max(again.natural(ui)) } else { keep.natural(ui) };
        let mut cells = Vec::new();
        if more {
            if original.is_some() {
                cells.extend([Len::REST, Len::Is(0.0)]);
            }
            cells.extend(std::iter::repeat_n(Len::REST, count));
        }
        let cards = if more { count + usize::from(original.is_some()) } else { 0 };
        let card_width = cards as f32 * card::CARD[0] + cells.len().saturating_sub(1) as f32 * gap;
        let action_gap = if more { gap + gap } else { 0.0 };
        let content = room.paint(t::PANE).pad(Pad::sides(gap, 0.0))
            .stick(Stick::Centre, [card_width + action_gap + buttons, size::LEVEL_PICTURE]);
        let mut dock = Dock::new(ui, content);
        let actions = dock.gap(action_gap).cut(Edge::Right, Len::Is(buttons));
        if more {
            let chosen = self.result["picked"].as_u64().unwrap_or(0) as usize;
            let mut areas = dock.rest().columns(&cells, gap).into_iter();
            let mut pick = None;
            if let Some(pic) = original && let Some(area) = areas.next() {
                if area.draw(ui, |area| self.result_tile(cx, area, tag, None, Some(pic), before)).unwrap_or(false) {
                    pick = Some(None);
                }
                areas.next(); // The gap between Before and the alternatives.
            }
            for (n, area) in areas.enumerate() {
                let hit = area.draw(ui, |area| {
                    let path = self.result["alternatives"][n]["path"].as_str().map(Path::new);
                    let pic = path.and_then(|path| read(&mut self.stage.images, path));
                    self.result_tile(cx, area, tag, Some(n), pic, !before && n == chosen)
                });
                if hit.unwrap_or(false) {
                    pick = Some(Some(n));
                }
            }
            if let Some(index) = pick {
                self.pick(cx.app, index);
            }
        }
        let height = size::dialog_button_height();
        let action_height = if more { height + space::word() + height } else { height };
        let actions = actions.stick(Stick::Centre, [actions.width(), action_height]);
        actions.draw(ui, |area| self.result_actions(cx, area, keep, more.then_some(again), before));
    }

    fn result_tile(
        &mut self,
        cx: &mut Cx<'_, '_>,
        area: Area,
        tag: Option<&str>,
        index: Option<usize>,
        pic: Option<Arc<Picture>>,
        on: bool,
    ) -> bool {
        let ui = cx.ui;
        let (id, name, does) = if let Some(n) = index {
            (format!("maker-picture-output-{n}"), format!("Result {}", n + 1), "Try this finish")
        } else {
            ("maker-picture-before".into(), "Before".into(), "Show the original picture")
        };
        let tile = area.size();
        let pic = pic.and_then(|p| {
            let Some(tag) = tag else { return Some(p) };
            match cx.app.maker_model(tag, p.clone(), pixels(ui, tile), Orbit::default(), None) {
                Ok(None) => { crate::perf::keep_drawing("maker-strip"); None }
                Ok(view) => view,
                Err(_) => Some(p),
            }
        });
        let picture = pic.as_ref().and_then(|p| cx.studio.map_list.picture(cx.gpu, &id, p));
        let tip = Tip::new(&name, does);
        let hit = Small { id: &id, tip, picture, size: dimensions(pic.as_deref()), on }.show_in(ui, tile);
        if index.is_none() {
            let line = area.pad(Pad::all(space::icon())).stick(Stick::BottomLeft, ui.calc_text_size(&name));
            line.draw(ui, |line| words::muted(ui, words::fit(ui, &name, line.width())));
        }
        hit.clicked
    }

    fn result_actions(&mut self, cx: &mut Cx<'_, '_>, area: Area, keep: Button<'_>, more: Option<Button<'_>>, before: bool) {
        let ui = cx.ui;
        if area.height() < size::dialog_button_height() {
            return;
        }
        layout::column_wide(ui, area.width(), |column| {
            column.gap(space::word());
            if column.put(|w| keep.off(self.keep_off(cx.app)).width(w).show(ui)) {
                self.keep(cx.app);
            }
            let Some(more) = more.filter(|_| area.height() >= size::dialog_button_height() + space::word() + size::dialog_button_height()) else { return };
            let full = cx.app.maker.ui.picture.as_ref().is_some_and(|d| d.references.len() >= MAX_REFERENCES);
            let off = before.then_some("Choose a result first").or_else(|| full.then_some("Remove a reference first"));
            if column.put(|w| more.off(off).width(w).show(ui)) {
                self.more(cx.app);
            }
        });
    }
}
