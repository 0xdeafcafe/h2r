//! Keep the two UV islands legible without changing the measured gap.
use super::*;

type Triangle = [[f32; 2]; 3];

/// When the empty space dwarfs both islands, translate the neighbour along
/// the line between their bounding centres. Leave the shapes, orientation
/// and relative scale alone. Never translate overlapping or collapsed UVs.
fn close_up(a: Triangle, b: Triangle) -> Option<Triangle> {
    let bounds = |[p, q, r]: Triangle| {
        let area = (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
        if !area.is_finite() || area == 0.0 {
            return None;
        }
        let min = [0, 1].map(|i| p[i].min(q[i]).min(r[i]));
        let max = [0, 1].map(|i| p[i].max(q[i]).max(r[i]));
        Some(([0, 1].map(|i| (min[i] + max[i]) * 0.5), [0, 1].map(|i| max[i] - min[i])))
    };
    let (a_centre, a_size) = bounds(a)?;
    let (b_centre, b_size) = bounds(b)?;
    let span = a_size.into_iter().chain(b_size).fold(0.0, f32::max);
    let delta = [0, 1].map(|i| b_centre[i] - a_centre[i]);
    let distance = delta[0].abs().max(delta[1].abs());
    if distance <= 3.0 * span || !distance.is_finite() {
        return None;
    }
    // Keep an eighth of the larger island's span between the closest
    // sides. At least one axis has a nonzero separation.
    let fraction = [0, 1].map(|i| {
        ((a_size[i] + b_size[i]) * 0.5 + span / 8.0) / delta[i].abs()
    }).into_iter().fold(1.0, f32::min);
    Some(b.map(|p| [0, 1].map(|i| p[i] - b_centre[i] + a_centre[i] + delta[i] * fraction)))
}

pub(super) fn plot(ui: &Ui, column: &mut layout::Column<'_>, e: &Explained, neighbour: Option<&Explained>, edge: usize) -> bool {
    let uv = e.face.lightmap_uvs;
    let other = neighbour.map(|n| n.face.lightmap_uvs);
    let local = other.and_then(|other| close_up(uv, other));
    let key = ui.get_id("inspect-uv-page");
    let mut page = ui.with_current_state_storage(|s| s.get_bool(key, false));
    let open = column.put(|_| {
        let title = "Lightmap coordinates";
        if local.is_none() {
            return band(ui, "inspect-lightmap", title, "", true);
        }
        let (note, action) = if page {
            ("Page", "Bring the two faces closer together to compare their shapes")
        } else {
            ("Shortened gap", "Show the true distance between the faces on the lightmap")
        };
        band_tools(ui, "inspect-lightmap", title, note, true, size::TOOL, || {
            if ToolButton::new("inspect-uv-fit", Icon::Fit, "Page spacing", action).switch(page).show(ui) {
                page = !page;
                ui.with_current_state_storage(|mut s| s.set_bool(key, page));
            }
        })
    });
    if open {
        let numbers = [Some(e), neighbour].map(|face| {
            let rest = face?.address.strip_prefix("game:")?;
            Some(inspect::FaceAddr::parse(rest).ok()?.triangle)
        });
        column.inset(Pad { top: t::space::GROUP, ..Pad::all(t::space::EDGE) }, |picture| {
            picture.band(size::UV_PLOT, |area| {
                face_pair::show_lightmap(
                    ui, area.width(), e.face.positions, neighbour.map(|n| n.face.positions),
                    uv, if page { other } else { local.or(other) }, edge, numbers,
                );
            });
        });
    }
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distant_islands_get_a_translation_only() {
        let a = [[0.0, 0.0], [0.03125, 0.0], [0.0, 0.03125]];
        let b = [[0.5, 0.5], [0.5, 0.515625], [0.515625, 0.5]];
        let local = close_up(a, b).unwrap();
        for axis in 0..2 {
            assert!(local[0][axis] > 0.03125 && local[0][axis] < 0.0625);
            for corner in [1, 2] {
                let delta = local[corner][axis] - local[0][axis];
                assert!((delta - (b[corner][axis] - b[0][axis])).abs() < f32::EPSILON);
            }
        }
        assert!(close_up(a, local).is_none());
        assert!(close_up(a, a).is_none());
        assert!(close_up(a, [[1.0; 2]; 3]).is_none());
        assert!(close_up([[f32::NAN; 2]; 3], b).is_none());
    }
}
