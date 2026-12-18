//! The frame's particle models, placed (docs/engine/native-render/objects/native-particles.md,
//! "Particle models"): each `PRTM` particle the walk took
//! ([`crate::native_particle_walk`]) as one instance of its model's mesh
//! part, in the guest's order: the transform rows `v12..v14` and the tint
//! the callback `0x00224fd0` pushes, the part's index range
//! (`DrawIndexedVertices(TRIANGLELIST)` of `[model + 0x94] + first * 2`),
//! and the shader the model draws with (`+0x1c`).
//!
//! A sorted particle location of a `PRTM` (`one_frame::effects`, the
//! dispatch's row in its order) hands its walk's instances to the stage at
//! once ([`draw`]): the host (the game's) pushes them for the game view as
//! instanced draws, a run of one model, part and shader each
//! (`native_render::particle_models::plan`), as the decorator stage draws
//! the same row layout ([`frame_scene::decorator`]). A walk the hook
//! answered instead joins the frame's instances for the seal ([`publish`],
//! [`take`]).

use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;

use crate::particle_births::ModelParticle;

/// One particle's draw of its model's part
/// (`native_render::particle_models::Placed`): the `PRTM`'s tag data
/// (`[draw]`), its `shad` (`+0x1c`), the part's first index and count
/// (`+4`, `+6` of its record), `v12..v14` and the tint.
pub use native_render::particle_models::Placed as Instance;

/// The instances of `particles`, in order.
pub fn instances(particles: &[ModelParticle]) -> Vec<Instance> {
    particles
        .iter()
        .map(|p| Instance {
            model: p.model,
            shader: p.shader,
            first_index: p.part[0],
            index_count: p.part[1],
            rows: p.placement.rows,
            tint: p.placement.tint,
        })
        .collect()
}

/// Draws a sorted location's particle models.
pub trait Host: Send + Sync {
    /// Draws `instances`, in order, in game view `view`'s transparents,
    /// with the device's state at the sorted dispatch read from `mem`.
    /// `Err` says why nothing was drawn.
    fn draw(&self, mem: &dyn GuestMemory, view: u8, instances: &[Instance]) -> Result<(), String>;
}

static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);

/// Installs the host (boot).
pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

/// `instances` of one sorted location drawn by the host for game view
/// `view`: whether they were. No host, or the host's refusal, is a gap,
/// logged once by its reason, and the particles draw as nothing. Counted
/// in `layer_plan_15_particle_model_{drawn,refused}`.
pub fn draw(mem: &dyn GuestMemory, view: u8, instances: &[Instance]) -> bool {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let outcome = match host {
        Some(h) => h.draw(mem, view, instances),
        None => Err("no host draws particle models".into()),
    };
    let n = instances.len() as u64;
    match outcome {
        Ok(()) => {
            crate::native_layers::count(15, "particle_model_drawn", n);
            true
        }
        Err(why) => {
            crate::native_layers::count(15, "particle_model_refused", n);
            crate::gap::once(format_args!("particle model: {why}; its particles draw as nothing"));
            false
        }
    }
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

    /// A sorted location's instances reach the host with the view, in the
    /// walk's order; the host's refusal is the caller's `false`.
    #[test]
    fn a_locations_instances_go_to_the_host_for_its_view() {
        #[derive(Default)]
        struct Recorder(Mutex<Vec<(u8, Vec<u32>)>>);
        impl Host for Recorder {
            fn draw(&self, _: &dyn GuestMemory, view: u8, instances: &[Instance]) -> Result<(), String> {
                self.0.lock().unwrap().push((view, instances.iter().map(|i| i.model).collect()));
                if view == 9 { Err("refused".into()) } else { Ok(()) }
            }
        }
        let host = Arc::new(Recorder::default());
        set_host(host.clone());
        let mem = guest_layout::memory::FlatMemory::new(0, 0x10);
        assert!(draw(&mem, 1, &[instance(3, 0), instance(4, 6)]));
        assert!(!draw(&mem, 9, &[instance(5, 0)]));
        assert_eq!(host.0.lock().unwrap().as_slice(), &[(1, vec![3, 4]), (9, vec![5])]);
    }

    #[test]
    fn a_model_particle_is_its_part_rows_and_tint() {
        let rows = [[1.0, 0.0, 0.0, 4.0], [0.0, 1.0, 0.0, 5.0], [0.0, 0.0, 1.0, 6.0]];
        let p = ModelParticle {
            model: 0x0052_2000,
            shader: 0xe100_0007,
            slot: 1,
            part: [12, 6],
            emitted: engine::particle_walk::Emitted {
                particle: 0,
                position: [0; 3],
                axis: [0; 3],
                size: 0,
                tint: [0; 4],
                inputs: [0; 16],
                cached: 0,
                words: 0,
                packed: 0,
                lane: 1,
            },
            placement: engine::particle_model::Placement { rows, tint: [0.5, 0.25, 1.0, 0.75] },
        };
        assert_eq!(
            instances(&[p]),
            [Instance { model: 0x0052_2000, shader: 0xe100_0007, first_index: 12, index_count: 6, rows, tint: [0.5, 0.25, 1.0, 0.75] }]
        );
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
