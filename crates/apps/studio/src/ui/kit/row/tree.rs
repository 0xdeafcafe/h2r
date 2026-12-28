//! A frame's open tree, including the rows outside its scroll viewport.

use std::{cell::RefCell, ops::Range};

use dear_imgui_rs::{ListClipper, Ui, sys};

use super::{RowGrid, Rows, size, t};
use crate::theme::{self, Paint};

#[derive(Clone, Copy, Default)]
struct Branch {
    depth: usize,
    top: f32,
    bottom: f32,
    arrow: f32,
    elbow: f32,
    picked: bool,
}

impl Branch {
    fn new(
        depth: usize,
        top: f32,
        height: f32,
        grid: RowGrid,
        open: Option<bool>,
        picked: bool,
    ) -> Self {
        Self {
            depth,
            top,
            bottom: top + height,
            arrow: grid.arrow + size::ICON * 0.5,
            elbow: if open.is_some() {
                grid.arrow - 3.0
            } else {
                grid.icon - 5.0
            },
            picked,
        }
    }

    fn middle(self) -> f32 {
        (self.top + self.bottom) * 0.5
    }
}

struct Frame {
    window: u32,
    layers: Option<theme::Layers>,
    branches: Vec<Branch>,
    clipped: bool,
}

thread_local! {
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

fn window() -> u32 {
    // SAFETY: tree scopes only run inside the current ImGui window.
    unsafe { (*sys::igGetCurrentWindow()).ID }
}

fn current<T>(f: impl FnOnce(&mut Frame) -> T) -> Option<T> {
    let id = window();
    FRAMES.with_borrow_mut(|frames| frames.last_mut().filter(|frame| frame.window == id).map(f))
}

pub(in crate::ui) fn scope<T>(ui: &Ui, draw: impl FnOnce() -> T) -> T {
    let id = window();
    if current(|_| ()).is_some() {
        return draw();
    }
    FRAMES.with_borrow_mut(|frames| {
        frames.push(Frame {
            window: id,
            layers: None,
            branches: Vec::new(),
            clipped: false,
        })
    });
    struct End(bool);
    impl End {
        fn finish(&mut self, ui: &Ui) {
            self.0 = false;
            let frame = FRAMES
                .with_borrow_mut(|frames| frames.pop())
                .expect("open tree scope");
            if let Some(layers) = frame.layers {
                layers.fills();
                paint(ui, &frame.branches);
            }
        }
    }
    impl Drop for End {
        fn drop(&mut self) {
            if self.0 {
                let frame = FRAMES.with_borrow_mut(|frames| frames.pop());
                drop(frame);
            }
        }
    }
    let mut end = End(true);
    let out = draw();
    end.finish(ui);
    out
}

/// Run the contents in front of the guides, leaving regular drawing on
/// the face channel. The splitter is allocated only for windows with rows.
pub(super) fn labels<T>(draw: impl FnOnce() -> T) -> T {
    let split = current(|frame| {
        frame
            .layers
            .get_or_insert_with(theme::Layers::split)
            .labels()
    })
    .is_some();
    let result = draw();
    if split {
        current(|frame| {
            if let Some(layers) = &frame.layers {
                layers.fills();
            }
        });
    }
    result
}

pub(super) fn visit(
    depth: usize,
    top: f32,
    height: f32,
    grid: RowGrid,
    open: Option<bool>,
    picked: bool,
) {
    current(|frame| {
        if !frame.clipped {
            frame
                .branches
                .push(Branch::new(depth, top, height, grid, open, picked));
        }
    });
}

pub(crate) fn scroll_to(ui: &Ui, at: usize) {
    ui.set_scroll_y((at as f32 * size::TREE_ROW - ui.window_size()[1] * 0.4).max(0.0));
}

/// Collect inexpensive geometry for every open row, and submit widgets
/// only for the clipper's ranges. The reveal index can be outside the viewport.
pub(crate) fn clipped(
    ui: &Ui,
    range: Range<usize>,
    reveal: Option<usize>,
    branch: impl Fn(usize) -> (usize, Option<bool>, bool),
    mut draw: impl FnMut(usize),
) {
    scope(ui, || {
        let [x, y] = ui.cursor_screen_pos();
        let width = ui.content_region_avail()[0];
        let rows = Rows::here(ui).unwrap_or_default();
        current(|frame| {
            for (offset, i) in range.clone().enumerate() {
                let (depth, open, picked) = branch(i);
                let grid = RowGrid::tree(ui, x, width, rows.level(depth, false), 0.0);
                frame.branches.push(Branch::new(
                    depth,
                    y + offset as f32 * size::TREE_ROW,
                    size::TREE_ROW,
                    grid,
                    open,
                    picked,
                ));
            }
            frame.clipped = true;
        });
        let mut clipper = ListClipper::new(range.len())
            .items_height(size::TREE_ROW)
            .begin(ui);
        if let Some(i) = reveal.filter(|i| range.contains(i)) {
            clipper.include_item_by_index(i - range.start);
        }
        for i in clipper.iter() {
            draw(range.start + i);
        }
        current(|frame| frame.clipped = false);
    });
}

#[derive(Clone, Copy, Default)]
struct Guide {
    parent: Option<usize>,
    last: Option<usize>,
    lit_to: Option<usize>,
    lit: bool,
}

fn guides(branches: &[Branch]) -> Vec<Guide> {
    let mut guides = vec![Guide::default(); branches.len()];
    let mut ancestors: Vec<usize> = Vec::new();
    for (i, row) in branches.iter().enumerate() {
        if i > 0 && row.top < branches[i - 1].top {
            ancestors.clear();
        }
        while ancestors
            .last()
            .is_some_and(|&a| branches[a].depth >= row.depth)
        {
            ancestors.pop();
        }
        if let Some(&parent) = ancestors
            .last()
            .filter(|&&a| branches[a].depth + 1 == row.depth)
        {
            guides[i].parent = Some(parent);
            guides[parent].last = Some(i);
        }
        ancestors.push(i);
    }
    for i in (0..branches.len()).rev() {
        if branches[i].picked || guides[i].lit_to.is_some() {
            guides[i].lit = true;
            if let Some(parent) = guides[i].parent {
                guides[parent].lit_to.get_or_insert(i);
            }
        }
    }
    guides
}

pub(super) fn viewport() -> [[f32; 2]; 2] {
    // SAFETY: read the current window's scrolling clip, which excludes its scrollbar.
    unsafe {
        let r = (*sys::igGetCurrentWindow()).ClipRect;
        [[r.Min.x, r.Min.y], [r.Max.x, r.Max.y]]
    }
}

fn paint(ui: &Ui, branches: &[Branch]) {
    let dl = theme::paint();
    let [[left, top], [right, bottom]] = viewport();
    let pixel = ui
        .io()
        .display_framebuffer_scale()
        .map(|scale| 1.0 / scale.max(1.0));
    let origin = ui.main_viewport().pos();
    let grey = theme::ink(t::TREE_GUIDE);
    let blue = theme::ink(t::LINK);
    let guides = guides(branches);
    for bright in [false, true] {
        let ink = if bright { blue } else { grey };
        for (i, guide) in guides.iter().enumerate() {
            let row = branches[i];
            let last = if bright { guide.lit_to } else { guide.last };
            if let Some(last) = last.filter(|_| (left..right).contains(&row.arrow)) {
                let from = row.bottom.max(top);
                let to = branches[last].middle().min(bottom);
                if from <= to {
                    rule(&dl, row.arrow, from..to, pixel, origin, ink, true);
                }
            }
            let y = row.middle();
            if let Some(parent) = guide
                .parent
                .filter(|_| guide.lit == bright && (top..bottom).contains(&y))
            {
                let x = branches[parent].arrow;
                let end = row.elbow.max(x + pixel[0]);
                rule(&dl, y, x.max(left)..end.min(right), pixel, origin, ink, false);
            }
        }
    }
}

fn snap(point: f32, pixel: f32, origin: f32) -> f32 {
    ((point - origin) / pixel).floor() * pixel + origin
}

fn rule(
    dl: &Paint,
    cross: f32,
    span: Range<f32>,
    pixel: [f32; 2],
    origin: [f32; 2],
    ink: [f32; 4],
    vertical: bool,
) {
    if span.end < span.start {
        return;
    }
    let across = usize::from(!vertical);
    let along = 1 - across;
    let mut a = [0.0; 2];
    let mut b = a;
    a[across] = snap(cross, pixel[across], origin[across]);
    b[across] = a[across] + pixel[across];
    a[along] = snap(span.start, pixel[along], origin[along]);
    b[along] = snap(span.end, pixel[along], origin[along]) + pixel[along];
    dl.add_rect(a, b, ink).filled(true).build();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_child_ends_its_rail_and_lights_its_ancestors_only() {
        let rows = |picked| {
            [0, 1, 2, 2, 1, 0]
                .map(|depth| Branch {
                    depth,
                    picked: false,
                    ..Branch::default()
                })
                .into_iter()
                .enumerate()
                .map(|(i, row)| Branch {
                    picked: picked == Some(i),
                    ..row
                })
                .collect::<Vec<_>>()
        };
        let drawn = guides(&rows(Some(3)));
        assert_eq!(drawn[0].last, Some(4));
        assert_eq!(drawn[0].lit_to, Some(1));
        assert_eq!(drawn[1].last, Some(3));
        assert_eq!(drawn[1].lit_to, Some(3));
        assert_eq!(drawn[3].parent, Some(1));
        assert!(!drawn[2].lit && !drawn[4].lit && drawn[5].parent.is_none());
        assert!(
            guides(&rows(None))
                .iter()
                .all(|guide| !guide.lit && guide.lit_to.is_none())
        );
    }

    #[test]
    fn the_picked_path_can_start_twelve_levels_and_thousands_of_rows_outside_the_clip() {
        let rows: Vec<_> = (0..5000)
            .map(|i| Branch {
                depth: i.min(12),
                picked: i == 4999,
                ..Branch::default()
            })
            .collect();
        let drawn = guides(&rows);
        assert!(drawn[..12].iter().all(|guide| guide.lit));
        assert!(!drawn[12].lit);
        assert_eq!(drawn[11].last, Some(4999));
        assert_eq!(drawn[11].lit_to, Some(4999));
    }

    #[test]
    fn hairlines_land_on_one_device_pixel_at_both_scales() {
        assert_eq!(snap(34.75, 1.0, 0.0), 34.0);
        assert_eq!(snap(34.75, 0.5, 0.0), 34.5);
        assert_eq!(snap(34.7, 0.5, 0.25), 34.25);
    }
}
