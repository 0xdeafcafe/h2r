//! Holograms, Studio model brief 9348a871adef. Only the renderer
//! expands the four corners of a lens into the projection above it.
use super::{Face, Range, instances};
use std::sync::LazyLock;
use timeline::host_clock::Instant;

pub(super) fn seconds() -> f32 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    let start = *START;
    Instant::now().duration_since(start).as_secs_f32() % 360.
}

pub(super) fn channel(name: &str) -> Option<u8> {
    match name {
        "incursion/bridge_projection" => Some(13),
        "incursion/relic_projection" => Some(14),
        _ => None,
    }
}

pub(super) fn face(f: &instances::Face) -> Face {
    let mut face = Face {
        ring: f.ring.clone(),
        material: f.material.clone(),
    };
    if channel(&f.material).is_some() && f.ring.len() == 4 {
        let [x, y, z]: [f32; 3] =
            std::array::from_fn(|i| f.ring.iter().map(|p| p[i]).sum::<f32>() * 0.25);
        face.ring = vec![
            [x - 0.48, y, z],
            [x + 0.48, y, z],
            [x + 0.48, y, z + 0.84],
            [x - 0.48, y, z + 0.84],
        ];
    }
    face
}

// Keep private corners and the original paint-in ranges. Only the draw
// borrows the glazing binding so both effects sort and blend together.
pub(super) fn bind(
    model: &mut native_render::model::Model,
    names: &[String],
    spans: &mut Vec<(usize, Range<usize>, u8)>,
) -> Option<u16> {
    let mut pane = names
        .iter()
        .position(|m| m == "starter/forerunner_glass")
        .and_then(|i| u16::try_from(i).ok());
    for draw in &mut model.draws {
        let Some(id) = channel(&names[usize::from(draw.material)]) else {
            continue;
        };
        draw.material = *pane.get_or_insert(draw.material);
        let first = draw.first_index as usize;
        for pair in model.indices[first..first + draw.index_count as usize].chunks_exact(6) {
            let start = pair[0] as usize;
            if pair[5] != pair[0] + 3 {
                continue;
            }
            for (v, uv) in model.vertices[start..start + 4].iter_mut().zip([
                [-1., -1.],
                [1., -1.],
                [1., 1.],
                [-1., 1.],
            ]) {
                v.uv = uv;
            }
            spans.push((0, start..start + 4, id));
        }
    }
    pane
}
