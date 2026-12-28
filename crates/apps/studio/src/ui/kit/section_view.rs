//! A read-only view of line segments inside a horizontal slice.
use dear_imgui_rs::Ui;
use super::{tokens as t, tips::Tip, touch};
use crate::theme;

fn clipped([a, b]: [[f32; 3]; 2], [lo, hi]: [f32; 2]) -> Option<[[f32; 3]; 2]> {
    if !a.into_iter().chain(b).all(f32::is_finite) || lo > hi { return None }
    let dz = b[2] - a[2];
    if dz == 0.0 { return (lo..=hi).contains(&a[2]).then_some([a, b]) }
    let (near, far) = ((lo - a[2]) / dz, (hi - a[2]) / dz);
    let (start, end) = (near.min(far).max(0.0), near.max(far).min(1.0));
    (start <= end).then(|| [start, end].map(|s| std::array::from_fn(|i| a[i] + s * (b[i] - a[i]))))
}

pub(crate) fn show(ui: &Ui, id: &str, size: [f32; 2], lines: &[[[f32; 3]; 2]], heights: [f32; 2], angled: bool) {
    let how = if angled { "Oblique view below the ceiling" } else { "Plan of the selected floor" };
    let tip = Tip::new(how, "Shows only edges within this storey");
    let at = touch::aside(ui, || {
        let _off = touch::disabled::off(ui, Some("This view is read-only"));
        touch::touch(ui, id, size, &tip)
    });
    if at.id == 0 || !ui.is_item_visible() { return }
    let (min, max) = (at.min, at.max);
    let dl = theme::paint();
    let _clip = dl.clip(min, max);
    dl.add_rect(min, max, theme::ink(t::DOCUMENT)).filled(true).build();
    let project = |[x, y, z]: [f32; 3]| if angled { [x - y, 0.5 * (x + y) - z] } else { [x, -y] };
    let (mut low, mut high) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    let edges = || lines.iter().filter_map(|&line| clipped(line, heights)).map(|edge| edge.map(project));
    for p in edges().flatten() {
        for k in 0..2 {
            low[k] = low[k].min(p[k]);
            high[k] = high[k].max(p[k]);
        }
    }
    if !low[0].is_finite() {
        dl.add_text([min[0] + 8.0, min[1] + 8.0], theme::ink(t::LABEL), "No edges on this floor");
        return;
    }
    let scale = (0..2).map(|i| (size[i] - 16.0).max(1.0) / (high[i] - low[i]).max(0.001)).fold(f32::INFINITY, f32::min);
    let pos = |p: [f32; 2]| [0, 1].map(|i| min[i] + 0.5 * size[i] + (p[i] - 0.5 * (low[i] + high[i])) * scale);
    for [a, b] in edges() {
        dl.add_line(pos(a), pos(b), theme::ink(t::TEXT)).build();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_only_the_part_between_floor_and_ceiling() {
        let (a, b) = ([0., 0., 0.], [4., 0., 4.]);
        assert_eq!(clipped([b, a], [1., 3.]), Some([[3., 0., 3.], [1., 0., 1.]]));
        assert_eq!(clipped([a, a], [1., 3.]), None);
        assert_eq!(clipped([b, b], [3., 4.]), Some([b, b]));
    }
}
