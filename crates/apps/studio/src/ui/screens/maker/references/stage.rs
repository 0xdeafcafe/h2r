//! One large preview. The smaller views share its source images and camera
//! framing so picking a finish does not move the object under the pointer.

use super::*;
use crate::app::model_view::Orbit;
use crate::ui::kit::easel::{Easel, View};
use crate::ui::kit::stage::Stage as Model;
use crate::ui::kit::pane;
use crate::ui::kit::touch::text;
use crate::ui::kit::tile::Small;
use crate::ui::screens::parts::texels;

const RESULTS_HEIGHT: f32 = 116.0;
const RESULT_SIZE: [f32; 2] = [132.0, 84.0];
const RESULT_GAP: f32 = 12.0;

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
        let [x, y] = ui.cursor_screen_pos();
        let strip = if self.done() { RESULTS_HEIGHT.min((room[1] - size::ROW).max(0.0)) } else { 0.0 };
        let area = [room[0], (room[1] - strip).max(1.0)];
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
        let selected = match path.as_deref() {
            Some(p) => read(&mut self.stage.images, p),
            None => source,
        };
        self.previewed = None;
        if let Some(pic) = selected {
            let model = target.as_ref().filter(|_| !flat);
            let visible = self.large(cx, pic, area, model, part);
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
            feedback::empty(ui, "maker-picture-empty", Icon::Picture, title, hint, None, area);
        }
        if self.running() {
            let stop = Button::new("maker-picture-stop", "Stop", "Stop this job and keep the request")
                .key(Bound::Panel(STOP));
            if feedback::picture_job(ui, [x, y, area[0], area[1]], "Making pictures", stop) {
                self.stop(cx.app);
            }
        } else if strip > 0.0 && self.done() {
            end_at(ui, [x, y + area[1]]);
            let tag = target.as_ref().filter(|_| !self.stage.unavailable).map(|p| p.0.as_str());
            self.strip(cx, [room[0], strip], tag, original, before);
        }
        end_at(ui, [x, y + room[1]]);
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
        [w, h]: [f32; 2],
        tag: Option<&str>,
        original: Option<Arc<Picture>>,
        before: bool,
    ) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let chosen = self.result["picked"].as_u64().unwrap_or(0) as usize;
        let kept = !self.result["kept"].is_null();
        let count = self.result["alternatives"].as_array().map_or(0, Vec::len);
        let first = usize::from(original.is_some());
        let cells = first + count;
        pane::ground(ui, [w, h], false);
        let gap = RESULT_GAP;
        let more = Button::new("maker-picture-more", "More like this", "Add this finish to the references for the next Make")
            .wide(ui).key(Bound::Panel(MORE));
        let buttons = more.natural(ui);
        let extra = first as f32 * gap;
        let gaps = (cells + 2) as f32 * gap + extra;
        let width = ((w - buttons - gaps) / cells.max(1) as f32).clamp(1.0, RESULT_SIZE[0]);
        let tile = [width, RESULT_SIZE[1].min((h - 2.0 * gap).max(1.0))];
        let whole = buttons + (width + gap) * cells as f32 + extra + gap;
        let start = x + ((w - whole) * 0.5).max(0.0);
        let top = y + ((h - tile[1]) * 0.5).max(0.0);
        let mut pick = None;
        if count > 0 && !kept {
            for i in 0..cells {
                let index = i.checked_sub(first);
                let (id, name, pic, on) = if let Some(n) = index {
                    let path = self.result["alternatives"][n]["path"].as_str().map(Path::new);
                    let pic = path.and_then(|path| read(&mut self.stage.images, path));
                    (format!("maker-picture-output-{n}"), format!("Result {}", n + 1), pic, !before && n == chosen)
                } else {
                    ("maker-picture-before".into(), "Before".into(), original.clone(), before)
                };
                let pic = pic.and_then(|p| {
                    let Some(tag) = tag else { return Some(p) };
                    match cx.app.maker_model(tag, p.clone(), pixels(ui, tile), Orbit::default(), None) {
                        Ok(None) => { crate::perf::keep_drawing("maker-strip"); None }
                        Ok(view) => view,
                        Err(_) => Some(p),
                    }
                });
                let picture = pic.as_ref().and_then(|p| cx.studio.map_list.picture(cx.gpu, &id, p));
                let tip = Tip::new(&name, if index.is_none() { "Show the original picture" } else { "Try this finish" });
                let left = start + i as f32 * (width + gap) + if index.is_some() { extra } else { 0.0 };
                ui.set_cursor_screen_pos([left, top]);
                if (Small { id: &id, tip, picture, size: dimensions(pic.as_deref()), on }).show_in(ui, tile).clicked {
                    pick = Some(index);
                }
                if index.is_none() {
                    let inset = space::icon();
                    text(ui, &crate::theme::paint(), left + inset, top + tile[1] - size::ROW, size::ROW,
                        (width - 2.0 * inset).max(1.0), t::TEXT, "Before");
                }
            }
        }
        if let Some(index) = pick {
            self.pick(cx.app, index);
        }
        let show_more = count > 0 && !kept;
        let left = if show_more { start + cells as f32 * (width + gap) + extra + gap } else { x + (w - buttons) * 0.5 };
        let button_h = size::dialog_button_height() + if show_more { size::dialog_button_height() + space::word() } else { 0.0 };
        ui.set_cursor_screen_pos([left, y + (h - button_h) * 0.5]);
        if Button::new("maker-picture-keep", if kept { "Kept" } else { "Keep" }, "Save this result as an undoable change")
            .key(Bound::Panel(KEEP_KEY)).tone(Tone::Primary).off(self.keep_off(cx.app)).big().width(buttons).show(ui)
        {
            self.keep(cx.app);
        }
        if show_more {
            ui.set_cursor_screen_pos([left, ui.item_rect_max()[1] + space::word()]);
            let full = cx.app.maker.ui.picture.as_ref().is_some_and(|d| d.references.len() >= MAX_REFERENCES);
            let off = before.then_some("Choose a result first").or_else(|| full.then_some("Remove a reference first"));
            if more.off(off).show(ui)
            {
                self.more(cx.app);
            }
        }
    }
}
