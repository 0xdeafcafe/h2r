//! Optional paint measurements from the same frame as a headless capture.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    ffi::CStr,
};

use dear_imgui_rs::{StyleColor, Ui, sys};
use serde::Serialize;

use crate::theme::Paint;

type Rect = [f32; 4];
type Colour = [u8; 4];

mod quads;
pub(crate) use quads::rendered_boxes;
pub(crate) use crate::probe::pose;

#[derive(Default, Serialize)]
pub(crate) struct Frame {
    size: [f32; 2],
    text: Vec<Text>,
    boxes: Vec<BoxPaint>,
    structures: Vec<Structure>,
}

#[derive(Serialize)]
struct Text {
    text: String,
    rect: Rect,
    family: String,
    size: f32,
    weight: Option<u16>,
    ink: Colour,
    role: &'static str,
    group: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    background: Option<Colour>,
}

#[derive(Serialize)]
struct BoxPaint {
    rect: Rect,
    role: &'static str,
    group: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    fill: Option<Colour>,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<Colour>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fill_end: Option<Colour>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gradient: Option<&'static str>,
}

#[derive(Serialize)]
struct Structure {
    role: &'static str,
    rect: Rect,
    label: String,
    group: String,
    metrics: BTreeMap<&'static str, f32>,
}

thread_local! {
    static FRAME: RefCell<Option<Frame>> = const { RefCell::new(None) };
    static ROLE: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// Scoped to the call, including failure paths. Each rendered frame
/// replaces its predecessor so a settle wait cannot mix two layouts.
pub(crate) struct Capture;

impl Capture {
    pub(crate) fn start() -> Self {
        FRAME.set(Some(Frame::default()));
        Self
    }

    pub(crate) fn finish(self) -> Frame {
        let mut frame = FRAME.take().unwrap_or_default();
        frame.finish_groups();
        frame
    }
}

impl Frame {
    /// Each run of words as it was drawn, where, and in which window.
    #[cfg(test)]
    pub(crate) fn texts(&self) -> Vec<(String, Rect, String)> {
        self.text.iter().filter(|t| t.role != "icon").map(|t| (t.text.clone(), t.rect, t.group.clone())).collect()
    }

    /// Inspector bands and properties are separate calls. The following
    /// band gives a real lower edge for the group between those calls.
    fn finish_groups(&mut self) {
        let mut groups = Vec::new();
        for band in self.structures.iter().filter(|s| s.role == "band") {
            if self.structures.iter().any(|s| {
                s.role == "form-group"
                    && s.group == band.group
                    && s.rect[0] == band.rect[0]
                    && s.rect[1] == band.rect[3]
            }) {
                continue;
            }
            let next = self
                .structures
                .iter()
                .filter(|next| {
                    next.role == "band"
                        && next.group == band.group
                        && next.rect[0] == band.rect[0]
                        && next.rect[2] == band.rect[2]
                        && next.rect[1] >= band.rect[3]
                })
                .map(|s| s.rect[1])
                .min_by(f32::total_cmp);
            let Some(bottom) = next else { continue };
            let rect = [band.rect[0], band.rect[3], band.rect[2], bottom];
            if let Some(metrics) = group_metrics(&self.structures, &band.group, rect) {
                groups.push(Structure {
                    role: "form-group",
                    rect,
                    label: band.label.clone(),
                    group: band.group.clone(),
                    metrics,
                });
            }
        }
        self.structures.extend(groups);
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        FRAME.set(None);
    }
}

pub(crate) fn begin(size: [f32; 2]) {
    FRAME.with_borrow_mut(|frame| {
        if let Some(frame) = frame {
            *frame = Frame {
                size,
                ..Frame::default()
            };
        }
    });
}

pub(crate) fn active() -> bool {
    FRAME.with_borrow(Option::is_some)
}

pub(crate) struct Role(Option<Option<&'static str>>);

pub(crate) fn role(name: &'static str) -> Role {
    Role(active().then(|| ROLE.replace(Some(name))))
}

impl Drop for Role {
    fn drop(&mut self) {
        if let Some(previous) = self.0 {
            ROLE.set(previous);
        }
    }
}

fn current_role(default: &'static str) -> &'static str {
    ROLE.get().unwrap_or(default)
}

fn rect(a: [f32; 2], b: [f32; 2]) -> Rect {
    [a[0], a[1], b[0], b[1]]
}

fn intersection(a: Rect, b: Rect) -> Option<Rect> {
    let area = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    (area[0] < area[2] && area[1] < area[3]).then_some(area)
}

fn visible(dl: &Paint, size: [f32; 2], area: Rect) -> Option<Rect> {
    // SAFETY: the painter holds a live draw list on the frame's UI thread.
    let clip = unsafe { (*dl.0)._CmdHeader.ClipRect };
    let area = intersection(area, [clip.x, clip.y, clip.z, clip.w])?;
    intersection(area, rect([0.0; 2], size))
}

fn owner(dl: &Paint) -> String {
    // SAFETY: the active draw list's optional name lives through the frame.
    unsafe {
        let name = (*dl.0)._OwnerName;
        if name.is_null() {
            return crate::probe::current_window();
        }
        CStr::from_ptr(name).to_string_lossy().into_owned()
    }
}

/// The current count lets a wrapper tell when a stock widget drew text
/// rather than merely setting its last item while clipped.
pub(crate) fn vertices(dl: &Paint) -> Option<i32> {
    // SAFETY: the painter's draw list belongs to the in-progress frame.
    active().then(|| unsafe { (*dl.0).VtxBuffer.Size })
}

pub(crate) fn drawn_text(dl: &Paint, at: [f32; 2], text: &str, ink: u32) {
    if text.trim().is_empty() || current_role("text") == "tracked-menu-letter" {
        return;
    }
    let from = text.as_ptr().cast::<std::ffi::c_char>();
    // SAFETY: ImGui reads the supplied Rust string only within its bounds.
    let size = unsafe { sys::igCalcTextSize(from, from.add(text.len()), false, -1.0) };
    text_run(
        dl,
        [at[0], at[1], at[0] + size.x, at[1] + size.y],
        text,
        ink,
    );
}

pub(crate) fn text_run(dl: &Paint, area: Rect, text: &str, ink: u32) {
    FRAME.with_borrow_mut(|frame| {
        let Some(frame) = frame else { return };
        let ink = ink.to_le_bytes();
        if ink[3] == 0 || text.trim().is_empty() {
            return;
        }
        let Some(rect) = visible(dl, frame.size, area) else {
            return;
        };
        // SAFETY: the current font is live and GetDebugName returns its
        // NUL-terminated source name. These are the names set by load_fonts.
        let (family, size, weight) = unsafe {
            let font = sys::igGetFont();
            let name = CStr::from_ptr(sys::ImFont_GetDebugName(font)).to_string_lossy();
            let (family, weight) = name.split_once('/').unwrap_or((&name, ""));
            (family.to_owned(), sys::igGetFontSize(), weight.parse().ok())
        };
        let role = if text
            .chars()
            .all(|c| c.is_whitespace() || (0xe000..=0xf8ff).contains(&u32::from(c)))
        {
            "icon"
        } else {
            current_role("text")
        };
        let group = owner(dl);
        let background = frame
            .boxes
            .iter()
            .rev()
            .find(|b| {
                b.group == group
                    && b.fill.is_some()
                    && b.rect[0] <= rect[0]
                    && b.rect[1] <= rect[1]
                    && b.rect[2] >= rect[2]
                    && b.rect[3] >= rect[3]
            })
            .filter(|b| b.gradient.is_none())
            .and_then(|b| b.fill.filter(|rgba| rgba[3] == 255));
        frame.text.push(Text {
            text: text.to_owned(),
            rect,
            family,
            size,
            weight,
            ink,
            role,
            group,
            background,
        });
    });
}

/// Record the bounds of text emitted by a stock widget used by the kit.
pub(crate) fn stock_text(
    ui: &Ui,
    text: &str,
    colour: Option<[f32; 4]>,
    style: StyleColor,
    draw: impl FnOnce(),
) {
    if !active() {
        draw();
        return;
    }
    let dl = crate::theme::paint();
    let before = vertices(&dl);
    draw();
    if vertices(&dl) <= before {
        return;
    }
    let colour = colour.unwrap_or_else(|| ui.style_color(style));
    text_run(
        &dl,
        rect(ui.item_rect_min(), ui.item_rect_max()),
        text,
        crate::theme::u32_colour(crate::theme::value_ink(colour)),
    );
}

pub(crate) fn box_paint(
    dl: &Paint,
    a: [f32; 2],
    b: [f32; 2],
    fill: Option<u32>,
    line: Option<u32>,
    gradient: Option<(u32, &'static str)>,
) {
    FRAME.with_borrow_mut(|frame| {
        let Some(frame) = frame else { return };
        let fill = fill.map(u32::to_le_bytes);
        let line = line.map(u32::to_le_bytes);
        let fill_end = gradient.map(|(colour, _)| colour.to_le_bytes());
        if ![fill, line, fill_end]
            .into_iter()
            .flatten()
            .any(|rgba| rgba[3] > 0)
        {
            return;
        }
        let Some(rect) = visible(dl, frame.size, rect(a, b)) else {
            return;
        };
        let group = owner(dl);
        let role = current_role(if line.is_some() && fill.is_none() {
            "line"
        } else {
            "box"
        });
        // Most wells paint fill then border. Match the precise rectangle
        // and owner so a separate overlaid rule never takes the fill.
        if line.is_some()
            && fill.is_none()
            && let Some(face) = frame.boxes.iter_mut().rev().take(24).find(|b| {
                b.rect == rect && b.group == group && b.fill.is_some() && b.line.is_none()
            })
        {
            face.line = line;
            if role != "line" {
                face.role = role;
            }
        } else {
            frame.boxes.push(BoxPaint {
                rect,
                role,
                group,
                fill,
                line,
                fill_end,
                gradient: gradient.map(|(_, direction)| direction),
            });
        }
    });
}

/// Read layout coordinates where the kit sets them. Clipping filters
/// samples that did not show, without changing their measured dimensions.
pub(crate) fn structure(
    role: &'static str,
    label: &str,
    area: Rect,
    metrics: &[(&'static str, f32)],
) {
    if !active() {
        return;
    }
    let dl = crate::theme::paint();
    FRAME.with_borrow_mut(|frame| {
        let frame = frame.as_mut().expect("active paint frame");
        if visible(&dl, frame.size, area).is_none() {
            return;
        }
        let group = owner(&dl);
        let mut metrics: BTreeMap<_, _> = metrics
            .iter()
            .copied()
            .filter(|(_, n)| n.is_finite())
            .collect();
        if matches!(role, "list-row" | "form-row")
            && let Some(previous) = frame
                .structures
                .iter()
                .rev()
                .find(|row| row.role == role && row.group == group)
        {
            let pitch = area[1] - previous.rect[1];
            if pitch >= 0.5
                && pitch <= 2.0 * (previous.rect[3] - previous.rect[1])
                && area[0] == previous.rect[0]
                && area[2] == previous.rect[2]
            {
                metrics.insert("row_pitch", pitch);
            }
        }
        frame.structures.push(Structure {
            role,
            rect: area,
            label: label.to_owned(),
            group,
            metrics,
        });
    });
}

pub(crate) fn form_row(label: &str, area: Rect, label_width: f32, field: Rect) {
    let mut metrics = [
        ("label_width", label_width),
        ("field_height", 0.0),
        ("field_width", 0.0),
        ("right_gap", 0.0),
        ("field_gap", 0.0),
    ];
    let count = if field[0] < field[2] && field[1] < field[3] {
        metrics[1].1 = field[3] - field[1];
        metrics[2].1 = field[2] - field[0];
        metrics[3].1 = area[2] - field[2];
        metrics[4].1 = field[0] - area[0] - label_width;
        metrics.len()
    } else {
        1
    };
    structure("form-row", label, area, &metrics[..count]);
}

/// A band's visible children identify the before gap. The following
/// cursor is supplied by the form after its actual trailing space.
pub(crate) fn form_group(label: &str, area: Rect, header_foot: f32, next: f32) {
    if !active() {
        return;
    }
    let group = owner(&crate::theme::paint());
    let bounds = [area[0], header_foot, area[2], next];
    let metrics =
        FRAME.with_borrow(|frame| group_metrics(&frame.as_ref()?.structures, &group, bounds));
    if let Some(metrics) = metrics {
        FRAME.with_borrow_mut(|frame| {
            frame
                .as_mut()
                .expect("active paint frame")
                .structures
                .push(Structure {
                    role: "form-group",
                    rect: bounds,
                    label: label.to_owned(),
                    group,
                    metrics,
                });
        });
    }
}

fn group_metrics(
    rows: &[Structure],
    group: &str,
    area: Rect,
) -> Option<BTreeMap<&'static str, f32>> {
    let (left, first, last) = rows
        .iter()
        .filter(|row| {
            row.role == "form-row"
                && row.group == group
                && row.rect[0] >= area[0]
                && row.rect[2] <= area[2]
                && row.rect[1] >= area[1]
                && row.rect[3] <= area[3]
        })
        .map(|row| (row.rect[0], row.rect[1], row.rect[3]))
        .reduce(|(left, first, last), (x, y, bottom)| {
            (left.min(x), first.min(y), last.max(bottom))
        })?;
    Some(BTreeMap::from([
        ("before_gap", first - area[1]),
        ("after_gap", area[3] - last),
        ("left_gap", left - area[0]),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paint_probe_clips_edges_and_leaves_touching_rectangles_out() {
        let clip = [1.0, 3.0, 12.0, 13.0];
        assert_eq!(
            intersection([0.0, 5.0, 11.0, 40.0], clip),
            Some([1.0, 5.0, 11.0, 13.0])
        );
        assert_eq!(intersection([1.0, 13.0, 3.0, 15.0], clip), None);
    }

    #[test]
    fn paint_probe_keeps_only_the_last_frame_of_a_capture() {
        let capture = Capture::start();
        begin([800.0, 600.0]);
        begin([320.0, 240.0]);
        assert_eq!(capture.finish().size, [320.0, 240.0]);
        assert!(!active());
        drop(Capture::start());
        assert!(!active());
    }

    #[test]
    fn paint_probe_measures_the_space_between_two_painted_bands() {
        let s = |role, rect| Structure {
            role,
            rect,
            label: "Example".into(),
            group: "Pane".into(),
            metrics: BTreeMap::new(),
        };
        let mut frame = Frame {
            size: [400.0, 300.0],
            structures: vec![
                s("band", [10.0, 20.0, 120.0, 44.0]),
                s("form-row", [14.0, 48.0, 120.0, 68.0]),
                s("form-row", [14.0, 70.0, 120.0, 90.0]),
                s("band", [10.0, 96.0, 120.0, 120.0]),
            ],
            ..Frame::default()
        };
        frame.finish_groups();
        let group = frame.structures.last().unwrap();
        assert_eq!(group.role, "form-group");
        assert_eq!(group.rect, [10.0, 44.0, 120.0, 96.0]);
        assert_eq!(
            group.metrics,
            BTreeMap::from([("before_gap", 4.0), ("after_gap", 6.0), ("left_gap", 4.0)])
        );
    }
}
