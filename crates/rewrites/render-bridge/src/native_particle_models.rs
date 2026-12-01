//! The frame's particle models, placed (docs/rewrites/native-render/objects/native-particles.md,
//! "Particle models"): each `PRTM` particle the walk took
//! ([`crate::native_particle_walk`]) as one instance of its model's mesh
//! part, in the guest's order: the transform rows `v12..v14` and the tint
//! the callback `0x00224fd0` pushes, the part's index range
//! (`DrawIndexedVertices(TRIANGLELIST)` of `[model + 0x94] + first * 2`),
//! and the shader the model draws with (`+0x1c`). The model stage takes the
//! frame's instances with [`take`] and draws each run of one (model,
//! shader) as one instanced draw, as the decorator stage does for the same
//! row layout ([`frame_scene::decorator`]).

use std::sync::Mutex;

/// One particle's draw of its model's part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    /// The `PRTM` tag's datum.
    pub model: u32,
    /// The model's `shad` (`+0x1c`): its pass is the draw's.
    pub shader: u32,
    /// The part's first index and index count (`+4`, `+6` of its record).
    pub first_index: u16,
    pub index_count: u16,
    /// `v12..v14`: the matrix's rows and the position in `w`.
    pub rows: [[f32; 4]; 3],
    /// The tint register's value: red, green, blue, alpha.
    pub tint: [f32; 4],
}

static FRAME: Mutex<Vec<Instance>> = Mutex::new(Vec::new());

/// The frame's instances, in order: they replace the last frame's, which
/// the stage took or never drew.
pub fn publish(instances: Vec<Instance>) {
    *FRAME.lock().unwrap_or_else(|e| e.into_inner()) = instances;
}

/// The instances published since the last take, in the guest's order.
pub fn take() -> Vec<Instance> {
    std::mem::take(&mut *FRAME.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Runs of consecutive instances of one model, one part, one shader: the
/// instanced draws the stage makes, as index ranges of the instances.
pub fn runs(instances: &[Instance]) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for (i, n) in instances.iter().enumerate() {
        let same = |p: &Instance| {
            (p.model, p.shader, p.first_index, p.index_count) == (n.model, n.shader, n.first_index, n.index_count)
        };
        match out.last_mut() {
            Some(run) if same(&instances[run.start]) => run.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance(model: u32, first_index: u16) -> Instance {
        Instance {
            model,
            shader: 7,
            first_index,
            index_count: 6,
            rows: [[0.0; 4]; 3],
            tint: [1.0; 4],
        }
    }

    #[test]
    fn neighbours_of_one_part_are_one_draw_and_the_order_is_kept() {
        let frame = [instance(1, 0), instance(1, 0), instance(1, 6), instance(2, 0), instance(1, 0)];
        assert_eq!(runs(&frame), vec![0..2, 2..3, 3..4, 4..5]);
        assert!(runs(&[]).is_empty());
    }

    #[test]
    fn a_taken_frame_is_gone() {
        take();
        publish(vec![instance(1, 0)]);
        publish(vec![instance(2, 0), instance(3, 0)]);
        let got = take();
        assert_eq!(got.iter().map(|i| i.model).collect::<Vec<_>>(), [2, 3], "a frame replaces the last");
        assert!(take().is_empty());
    }
}
