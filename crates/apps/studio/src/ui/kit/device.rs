//! A device as it looks, on a soft plate: the one way the pages, the target
//! picker and the notices show one. The picture is the exact model's or there
//! is none: Apple's are the system's own (`host_shell::device_picture`), read
//! while the app runs and never written anywhere; three more are photographs
//! (`assets/devices`, THIRD_PARTIES.md). A model without one has its maker's
//! mark on the same plate.
//!
//! A part that draws one asks for it, and [`upload`] puts it on the GPU for
//! the next frame. The browser build carries none.

use std::cell::RefCell;
use std::collections::HashMap;
#[cfg(feature = "native")]
use std::collections::HashSet;
#[cfg(feature = "native")]
use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};

#[cfg(feature = "native")]
use super::card::Shown;
use super::keys::cap;
use super::row::{row_fill, row_lit};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, fill, label, line, mid, text, tight, touch};
#[cfg(feature = "native")]
use crate::app::map_pack::Picture;
use crate::devices::Kind;
use crate::theme::{self, DeviceMark, Fonts};

/// A model of a device: who makes it, and its exact code as its maker has it
/// (`crate::devices::Device::code`), empty when that is not known.
#[derive(Clone, Copy)]
pub(crate) struct Model<'a> {
    pub mark: DeviceMark,
    pub code: &'a str,
}

/// The code of the first Xbox, which says none itself.
pub(crate) const ORIGINAL_XBOX: &str = "Original Xbox";

pub(crate) const ROW_HEIGHT: f32 = 64.0;
const ROW_PLATE: f32 = 52.0;
const ROW_PROGRESS: f32 = 2.0;
const PLATE_INSET: f32 = 2.0;

/// A destination. A remote computer has no model code and uses a plain frame.
pub(crate) struct DeviceRow<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub picture: Option<Model<'a>>,
    pub status: &'a str,
    pub selected: bool,
    pub away: bool,
    pub progress: Option<f32>,
}

pub(crate) struct DeviceRowDetails<'a> {
    pub width: f32,
    /// The displayed model can differ from the code used to find its picture.
    pub model: Option<&'a str>,
    pub status_ink: Option<[f32; 4]>,
}

thread_local! {
    // Tooltip textures are populated only by the desktop upload, for that frame.
    static PREVIEWS: RefCell<HashMap<String, TextureId>> = RefCell::default();
}

impl DeviceRow<'_> {
    pub(crate) fn show(&self, ui: &Ui, fonts: &Fonts, focused: bool) -> Touch {
        self.show_in(ui, fonts, focused, DeviceRowDetails {
            width: ui.content_region_avail()[0], model: None, status_ink: None,
        })
    }

    pub(crate) fn show_in(&self, ui: &Ui, fonts: &Fonts, focused: bool, details: DeviceRowDetails<'_>) -> Touch {
        let w = details.width.max(1.0);
        let h = ROW_HEIGHT;
        let preview = self.picture.and_then(|m| PREVIEWS.with_borrow(|pictures| pictures.get(m.code).copied()));
        let tip = if self.tip.key == Bound::None { self.tip.key(Bound::Focused("Return")) } else { self.tip };
        let tip = tip.picture(preview);
        let on = tight(ui, || touch(ui, &label(tip.name, self.id), [w, h], &tip));
        super::focus::row(ui);
        let dl = theme::paint();
        let lit = row_lit(&on, self.selected, focused);
        let ink = if lit { t::ON_SELECTED } else { t::TEXT };
        let muted = if lit { t::ON_SELECTED_NOTE } else { t::DIM };
        let clip = dl.clip(on.min, on.max);
        fill(&dl, on.min, on.max, row_fill(&on, self.selected, focused));
        fill(&dl, [on.min[0], on.max[1] - 1.0], on.max, t::ROW_LINE);

        let gap = space::EDGE;
        let show_plate = w >= ROW_PLATE + 3.0 * gap + size::ICON;
        if show_plate {
            let at = [on.min[0] + gap, mid(on.min[1], h, ROW_PLATE)];
            let bright = if self.away { 0.55 } else { 1.0 };
            if let Some(model) = self.picture {
                model.plate(ui, fonts, at, [ROW_PLATE; 2], bright);
            } else {
                computer_plate(&dl, at, bright, muted);
            }
        }
        let x = on.min[0] + gap + if show_plate { ROW_PLATE + gap } else { 0.0 };
        let mut room = (on.max[0] - x - gap).max(0.0);
        if let Bound::Own(key) = self.tip.key {
            let width = cap::width(ui, key);
            if room > width + gap + size::ICON {
                let right = on.max[0] - gap;
                let top = mid(on.min[1], h, cap::HEIGHT);
                cap::draw(ui, &dl, [[right - width, top], [right, top + cap::HEIGHT]], key);
                room -= width + gap;
            }
        }

        let model = details.model.unwrap_or_else(|| self.picture.map_or("", |model| model.code));
        let model = (!model.is_empty() && model != tip.name).then_some((model, muted));
        let status_ink = details.status_ink.filter(|_| !lit).unwrap_or(muted);
        let status = (!self.status.is_empty()).then_some((self.status, status_ink));
        let line = size::BODY_LINE;
        let rows = 1 + usize::from(model.is_some()) + usize::from(status.is_some());
        let y = mid(on.min[1], h, rows as f32 * line);
        {
            let _bold = super::words::push_bold(ui);
            text(ui, &dl, x, y, line, room, ink, tip.name);
        }
        for (n, (words, ink)) in model.into_iter().chain(status).enumerate() {
            text(ui, &dl, x, y + (n + 1) as f32 * line, line, room, ink, words);
        }
        if let Some(done) = self.progress {
            let top = [on.min[0], on.max[1] - ROW_PROGRESS];
            let end = [top[0] + w * done.clamp(0.0, 1.0), on.max[1]];
            fill(&dl, top, end, if lit { ink } else { t::ACCENT });
        }
        drop(clip);
        on.ring(ui, &dl, lit);
        on
    }
}

fn plate_face(dl: &theme::Paint, at: [f32; 2], [width, height]: [f32; 2], bright: f32) {
    let end = [at[0] + width, at[1] + height];
    let [top, bottom] = t::PLATE.map(|ink| theme::ink(theme::faded(ink, bright)));
    dl.add_rect_down(at, end, top, bottom);
    line(dl, at, end, t::SHADE);
}

fn computer_plate(dl: &theme::Paint, [x, y]: [f32; 2], bright: f32, ink: [f32; 4]) {
    const SCREEN: [f32; 2] = [36.0, 24.0];
    const BASE: f32 = 42.0;
    plate_face(dl, [x, y], [ROW_PLATE; 2], bright);
    let [left, top] = [mid(x, ROW_PLATE, SCREEN[0]), mid(y, ROW_PLATE, SCREEN[1] + 4.0)];
    let right = left + SCREEN[0];
    let foot = top + SCREEN[1];
    fill(dl, [left, top], [right, foot], t::DOCUMENT);
    fill(dl, [left + PLATE_INSET, top + PLATE_INSET], [right - PLATE_INSET, foot - PLATE_INSET], t::VALUE);
    line(dl, [left, top], [right, foot], ink);
    let base = mid(x, ROW_PLATE, BASE);
    fill(dl, [base, foot + 2.0], [base + BASE, foot + 4.0], ink);
}

impl<'a> Model<'a> {
    pub(crate) fn new(kind: Kind, code: &'a str) -> Self {
        let mark = match kind {
            Kind::Phone | Kind::Tablet | Kind::AppleTv => DeviceMark::Apple,
            Kind::Quest => DeviceMark::Meta,
            Kind::Xbox => DeviceMark::Xbox,
        };
        Self { mark, code }
    }

    /// It on its plate, which is `size` from `at`. `bright` sets the
    /// backing's opacity for a device that is away.
    pub(crate) fn plate(self, ui: &Ui, fonts: &Fonts, at: [f32; 2], size: [f32; 2], bright: f32) {
        const MARK: f32 = 18.0;
        let dl = theme::paint();
        plate_face(&dl, at, size, bright);
        let side = size[0].min(size[1]);
        let room = size.map(|length| length - 2.0 * PLATE_INSET);
        if side <= 2.0 * PLATE_INSET {
            return;
        }
        #[cfg(feature = "native")]
        if let Some((picture, [w, h])) = picture(self.code, room[0].max(room[1]) * ui.io().display_framebuffer_scale()[0].max(1.0)) {
            let fit = (room[0] / w as f32).min(room[1] / h as f32);
            let [w, h] = [w as f32 * fit, h as f32 * fit];
            let from = [(at[0] + (size[0] - w) * 0.5).round(), (at[1] + (size[1] - h) * 0.5).round()];
            dl.image(picture, from, [from[0] + w, from[1] + h], [0.0; 2], [1.0; 2], theme::IMAGE);
            return;
        }
        // The font has the mark at one size.
        let mark = (side * 0.5).max(10.0).min(room[1]);
        ui.set_window_font_scale(mark / MARK);
        self.mark.draw(ui, fonts, [at[0] + (size[0] - mark) * 0.5, at[1] + (size[1] - mark) * 0.5]);
        ui.set_window_font_scale(1.0);
    }
}

/// The sides a picture is held at, in pixels: a small one made from a large
/// one by the GPU has holes in its lines.
#[cfg(feature = "native")]
const SIDES: [u32; 3] = [40, 96, 256];

#[cfg(feature = "native")]
type Faces = [Arc<Picture>; SIDES.len()];

#[cfg(feature = "native")]
thread_local! {
    /// What was read this run, by its code; nothing for a model without one.
    static READ: RefCell<HashMap<String, Option<(Faces, Arc<Picture>)>>> = RefCell::default();
    static WANTED: RefCell<HashSet<String>> = RefCell::default();
    static SHOWN: RefCell<HashMap<String, [Shown; SIDES.len()]>> = RefCell::default();
}

/// The picture of `code` for `pixels` of its longer side, once it is on the
/// GPU.
#[cfg(feature = "native")]
fn picture(code: &str, pixels: f32) -> Option<Shown> {
    if code.is_empty() || READ.with_borrow(|read| matches!(read.get(code), Some(None))) {
        return None;
    }
    let shown = SHOWN.with_borrow(|shown| shown.get(code).copied());
    if shown.is_none() {
        WANTED.with_borrow_mut(|wanted| wanted.insert(code.to_owned()));
        crate::perf::keep_drawing("device picture");
    }
    let n = SIDES.iter().position(|side| *side as f32 >= pixels * 0.9).unwrap_or(SIDES.len() - 1);
    shown.map(|faces| faces[n])
}

/// The photograph of a model, where there is one of that very model.
#[cfg(feature = "native")]
fn photo(code: &str) -> Option<&'static [u8]> {
    Some(match code {
        "Quest 3" => include_bytes!("../../../assets/devices/quest-3.png"),
        "Xbox Series X" => include_bytes!("../../../assets/devices/xbox-series-x.png"),
        ORIGINAL_XBOX => include_bytes!("../../../assets/devices/xbox-original.png"),
        _ => return None,
    })
}

#[cfg(feature = "native")]
fn read(code: &str) -> Option<Faces> {
    let whole = match photo(code) {
        Some(png) => image::load_from_memory(png).ok()?.to_rgba8(),
        None => {
            let system = host_shell::device_picture(code, 512)?;
            image::RgbaImage::from_raw(system.size[0], system.size[1], system.pixels)?
        }
    };
    faces(whole)
}

/// `whole` with nothing round what it shows, at each of [`SIDES`]. `None`
/// when it shows nothing.
#[cfg(feature = "native")]
fn faces(mut whole: image::RgbaImage) -> Option<Faces> {
    use image::imageops;
    let (mut min, mut max) = ([u32::MAX; 2], [0; 2]);
    for (x, y, _) in whole.enumerate_pixels().filter(|(_, _, p)| p[3] > 8) {
        min = [min[0].min(x), min[1].min(y)];
        max = [max[0].max(x), max[1].max(y)];
    }
    if min[0] > max[0] {
        return None;
    }
    // By their alpha, so what is clear lends no colour to an edge.
    for p in whole.pixels_mut() {
        let a = u32::from(p[3]);
        p.0[..3].iter_mut().for_each(|c| *c = (u32::from(*c) * a / 255) as u8);
    }
    let [w, h] = [max[0] - min[0] + 1, max[1] - min[1] + 1];
    let cut = imageops::crop_imm(&whole, min[0], min[1], w, h).to_image();
    Some(SIDES.map(|side| {
        let fit = side as f32 / w.max(h) as f32;
        let [w, h] = [w, h].map(|v| ((v as f32 * fit).round() as u32).max(1));
        let mut small = imageops::resize(&cut, w, h, imageops::FilterType::CatmullRom);
        for p in small.pixels_mut().filter(|p| p[3] > 0) {
            let a = u32::from(p[3]);
            p.0[..3].iter_mut().for_each(|c| *c = (u32::from(*c) * 255 / a).min(255) as u8);
        }
        Arc::new(Picture { width: w, height: h, rgba: small.into_raw() })
    }))
}

/// Puts those asked for on the GPU (`Studio::frame`, which has it). One that
/// shows is looked up every frame: its id is of the renderer of that frame,
/// and of no other.
#[cfg(feature = "native")]
pub(crate) fn upload(gpu: &mut crate::viewport::Gpu<'_>, pictures: &mut crate::ui::map_list::MapListUi) {
    // The tooltip kit draws its thumbnail at 104 by 66 points. Pad the
    // image once in memory so that a portrait phone keeps its proportions.
    fn with_preview(faces: Faces) -> (Faces, Arc<Picture>) {
        const W: u32 = 208;
        const H: u32 = 132;
        let source = &faces[SIDES.len() - 1];
        let fit = (W as f32 / source.width as f32).min(H as f32 / source.height as f32);
        let [w, h] = [source.width, source.height].map(|n| ((n as f32 * fit).round() as u32).max(1));
        let whole = image::RgbaImage::from_raw(source.width, source.height, source.rgba.clone()).expect("a decoded RGBA face");
        let small = image::imageops::resize(&whole, w, h, image::imageops::FilterType::Triangle);
        let mut frame = image::RgbaImage::new(W, H);
        image::imageops::replace(&mut frame, &small, i64::from((W - w) / 2), i64::from((H - h) / 2));
        (faces, Arc::new(Picture { width: W, height: H, rgba: frame.into_raw() }))
    }
    PREVIEWS.with_borrow_mut(|pictures| pictures.clear());
    let mut codes = WANTED.take();
    codes.extend(SHOWN.take().into_keys());
    READ.with_borrow_mut(|known| {
        for code in codes {
            let Some((faces, preview)) = known.entry(code.clone()).or_insert_with(|| read(&code).map(with_preview)) else { continue };
            if let Some(id) = pictures.picture(gpu, &format!("kit:device:preview:{code}"), preview) {
                PREVIEWS.with_borrow_mut(|pictures| pictures.insert(code.clone(), id));
            }
            let mut on = [None; SIDES.len()];
            for (n, face) in faces.iter().enumerate() {
                on[n] = pictures.picture(gpu, &format!("kit:device:{n}:{code}"), face).map(|id| (id, [face.width, face.height]));
            }
            if let [Some(a), Some(b), Some(c)] = on {
                SHOWN.with_borrow_mut(|shown| shown.insert(code, [a, b, c]));
            }
        }
    });
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn a_photograph_is_of_that_very_model() {
        for code in ["Quest 3", "Xbox Series X", ORIGINAL_XBOX] {
            let faces = read(code).expect(code);
            for (face, side) in faces.iter().zip(SIDES) {
                assert_eq!(face.width.max(face.height), side, "{code}");
                assert_eq!(face.rgba.len(), (face.width * face.height * 4) as usize);
            }
        }
        for code in ["Quest 2", "Quest 3S", "Quest Pro", "Xbox Series S", "Xbox One", ""] {
            assert!(photo(code).is_none(), "{code} has its maker's mark, not a cousin's picture");
        }
    }

    #[test]
    fn what_is_clear_is_cut_away_and_lends_no_colour() {
        let mut whole = image::RgbaImage::from_pixel(100, 100, image::Rgba([255, 0, 255, 0]));
        assert!(faces(whole.clone()).is_none(), "nothing to see is no picture");
        for y in 40..60 {
            for x in 10..90 {
                whole.put_pixel(x, y, image::Rgba([20, 200, 20, 255]));
            }
        }
        let small = &faces(whole).unwrap()[0];
        assert_eq!([small.width, small.height], [40, 10]);
        assert!(small.rgba.chunks_exact(4).filter(|p| p[3] > 0).all(|p| p[1] > 180 && p[0] < 60 && p[2] < 60));
    }
}
