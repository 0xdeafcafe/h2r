//! Generated terrain in the native world pass. The GPU table keeps strong
//! model references until a new snapshot no longer needs those sections.
//! A new topology can occupy an entirely different number of vertices and
//! indices. Retained devices do not re-upload the adjacent road or its light.
use super::{DEVICES, Placed, Stream, Uploaded};
use crate::{
    bodies::{self, InstanceGroup},
    instances::FrameObjects,
};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Default, serde::Serialize)]
pub(super) struct Residency {
    revision: u64,
    retained: usize,
    retired: usize,
}

#[derive(Clone, Copy, serde::Serialize)]
struct Stats {
    #[serde(flatten)]
    residency: Residency,
    resident: usize,
    uploaded: usize,
    visible: usize,
    triangles: usize,
}

static STATS: Mutex<Option<Stats>> = Mutex::new(None);

pub(crate) fn section_stats() -> serde_json::Value {
    serde_json::json!(*STATS.lock().unwrap_or_else(|e| e.into_inner()))
}

pub(crate) fn release_sections() {
    DEVICES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(s, _)| *s != Stream::Terrain);
    *STATS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

impl Residency {
    fn after_upload(revision: u64, previous: usize, remap: &[Option<u32>]) -> Self {
        let retained = remap[..previous].iter().flatten().count();
        Self {
            revision,
            retained,
            retired: previous - retained,
        }
    }

    fn stats(self, resident: usize, frame: &FrameObjects) -> Stats {
        // Terrain has one placement per model. The world packet order is
        // by model then material, with invisible parts already culled.
        Stats {
            residency: self,
            resident,
            uploaded: resident - self.retained,
            visible: frame.draws.chunk_by(|a, b| a.model == b.model).count(),
            triangles: frame.draws.iter().map(|d| d.index_count as usize / 3).sum(),
        }
    }

    pub(super) fn report(self, resident: usize, frame: &FrameObjects) {
        *STATS.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.stats(resident, frame));
    }
}

// GPU indices are positions in the upload table, not in the newly
// published patch list. Reordering the latter never changes the former.
fn retain<T>(
    uploaded: &mut Vec<(Arc<T>, u32)>,
    lights: &mut Vec<(u32, u64)>,
    next: &[Arc<T>],
) -> Vec<Option<u32>> {
    let want: HashSet<_> = next.iter().map(Arc::as_ptr).collect();
    let mut remap = vec![None; uploaded.len()];
    let mut slot = 0;
    uploaded.retain_mut(|(model, i)| {
        if !want.contains(&Arc::as_ptr(model)) {
            return false;
        }
        remap[*i as usize] = Some(slot);
        *i = slot;
        slot += 1;
        true
    });
    lights.retain_mut(|(i, _)| {
        let Some(new) = remap[*i as usize] else {
            return false;
        };
        *i = new;
        true
    });
    remap
}

// A reveal translates the identity node, leaving any queued view's
// placement intact. A stationary view shares the existing draw list.
fn translate(placed: &mut Arc<Vec<Placed>>, bodies: &[bodies::Body]) {
    for (i, body) in bodies.iter().enumerate() {
        if placed[i].nodes[0].position != body.position {
            let p = &mut Arc::make_mut(placed)[i];
            p.nodes[0].position = body.position;
            p.sphere = body.sphere;
        }
    }
}

impl Uploaded {
    pub(super) fn place_sections(&mut self, queue: &wgpu::Queue, group: &InstanceGroup) -> bool {
        let set = &group.set;
        if self.refused == Some(group.rev) {
            return false;
        }
        if set.models.len() != group.sections.len()
            || set.models.len() != set.bodies.len()
            || set.bodies.iter().enumerate().any(|(i, b)| b.model != i)
        {
            return false;
        }
        if self.rev == group.rev && self.sections.len() == set.models.len() {
            translate(&mut self.sections, &set.bodies);
            return true;
        }

        let mut placed = Vec::with_capacity(set.models.len());
        for (i, body) in set.bodies.iter().enumerate() {
            let Some(nodes) = bodies::nodes(&set.models[i].model, body) else {
                return false;
            };
            if nodes.len() != 1 {
                return false;
            }
            placed.push(Placed {
                model: 0,
                nodes,
                sphere: body.sphere,
                highlight: body.highlight,
                visible: Some(Arc::clone(&group.sections[i])),
            });
        }

        // Append replacements while the previous draw, light table and
        // material bindings are intact. No old slot moves before validation.
        let previous = self.models.len();
        let device = self.device.clone();
        let frequency = self.gpu.terrain_frequency;
        self.gpu.terrain_frequency = group.terrain_frequency;
        if gfx::program::validated_resource(&device, || {
            for (p, model) in placed.iter_mut().zip(&set.models) {
                p.model = self.index_of(queue, model);
            }
        })
        .is_none()
        {
            self.models.truncate(previous);
            self.gpu.discard_sections_after(previous);
            self.gpu.terrain_frequency = frequency;
            self.refused = Some(group.rev);
            return false;
        }

        let remap = retain(&mut self.models, &mut self.lights, &set.models);
        self.residency = Residency::after_upload(group.rev, previous, &remap);
        if self.residency.retired != 0 {
            let layers = self
                .models
                .iter()
                .flat_map(|(model, _)| model.terrain_layers.iter().copied());
            self.gpu.retain_sections(&remap, layers);
            for p in &mut placed {
                p.model = remap[p.model as usize].expect("published section retained");
            }
        }
        self.sections = Arc::new(placed);
        self.refused = None;
        self.rev = group.rev;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instances::FrameDraw;

    #[test]
    fn reveal_shares_stationary_placements_and_preserves_a_queued_view() {
        let mut body = bodies::Body {
            model: 0,
            position: [0.; 3],
            yaw: 0.,
            pitch: 0.,
            highlight: [0; 4],
            sphere: ([0.; 3], 12.),
        };
        let mut current = Arc::new(vec![Placed {
            model: 7,
            nodes: vec![bodies::placement(&body)],
            sphere: body.sphere,
            highlight: body.highlight,
            visible: None,
        }]);
        let queued = Arc::clone(&current);
        translate(&mut current, &[body]);
        assert!(Arc::ptr_eq(&queued, &current));
        body.position[2] = -4.;
        body.sphere.0 = body.position;
        translate(&mut current, &[body]);
        assert_eq!(queued[0].nodes[0].position[2], 0.);
        assert_eq!(current[0].nodes[0].position[2], -4.);
        assert_eq!(current[0].sphere, body.sphere);
        assert_eq!(current[0].model, 7);
    }

    #[test]
    fn staged_replacement_counts_only_previous_survivors_as_retained() {
        let [a, b, replacement] = [1, 2, 1].map(Arc::new);
        let mut held = vec![(a, 0), (b.clone(), 1), (replacement.clone(), 2)];
        let mut lights = vec![(0, 10), (1, 20)];
        let remap = retain(&mut held, &mut lights, &[replacement, b]);
        assert_eq!(remap, [None, Some(0), Some(1)]);
        assert_eq!(lights, [(0, 20)]);
        let stats =
            Residency::after_upload(7, 2, &remap).stats(held.len(), &FrameObjects::default());
        assert_eq!(
            (
                stats.residency.retained,
                stats.residency.retired,
                stats.uploaded
            ),
            (1, 1, 1)
        );
    }

    #[test]
    fn topology_replacement_keeps_other_device_buffers_and_their_own_light() {
        let [a, b, c] = [1, 2, 3].map(Arc::new);
        let mut held = vec![(a.clone(), 0), (b.clone(), 1), (c.clone(), 2)];
        let mut lights = vec![(0, 10), (1, 20), (2, 30)];
        let remap = retain(&mut held, &mut lights, &[c.clone(), Arc::new(2), a.clone()]);
        assert_eq!(remap, [Some(0), None, Some(1)]);
        assert_eq!(held, [(a.clone(), 0), (c.clone(), 1)]);
        assert_eq!(lights, [(0, 10), (1, 30)]);
        assert_eq!(retain(&mut held, &mut lights, &[c, a]), [Some(0), Some(1)]);
        assert_eq!(retain(&mut held, &mut lights, &[]), [None, None]);
        assert!(held.is_empty() && lights.is_empty());
    }

    #[test]
    fn report_counts_visible_sections_once_even_with_several_materials() {
        let draw = |model, material| FrameDraw {
            model,
            material,
            first_index: 0,
            index_count: 6,
            instance: model,
        };
        let frame = FrameObjects {
            draws: vec![draw(0, 0), draw(0, 1), draw(2, 0)],
            ..Default::default()
        };
        let stats = Residency {
            revision: 9,
            retained: 2,
            retired: 1,
        }
        .stats(3, &frame);
        assert_eq!(
            (
                stats.resident,
                stats.uploaded,
                stats.visible,
                stats.triangles
            ),
            (3, 1, 2, 6)
        );
    }
}
