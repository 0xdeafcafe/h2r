//! The private Director starts after the player can see the pad. Supply
//! the survey shader with a temporary lattice until it has actual ground.
//! This is an instance draw only, never a world section or a light bake.

use std::sync::{Arc, LazyLock};

use native_render::bodies::{Body, BodyModel, Formation, InstanceGroup, ModelLight, RevealKeys, Set};
use native_render::model::{Model, ModelInput, ModelPartInput, ModelSectionInput, NodeMatrix};
use native_render::model_gpu::Lighting;

use level_objects::ground::UNITS_PER_REPEAT;

pub(super) fn grid(generation: u64, elapsed: f32) -> InstanceGroup {
    static GRID: LazyLock<InstanceGroup> = LazyLock::new(build);
    let mut group = GRID.clone();
    (group.formation.reveal, group.formation.shape) = super::launch_run(generation)
        .rows(elapsed)
        .expect("survey precedes the fill");
    group
}

fn build() -> InstanceGroup {
    // Match the opening footprint (-32..224, +/-96). Only the foreground
    // stays flat. The vertex shader displaces the rest by up to 48 units.
    const COLS: u16 = 129;
    const ROWS: u16 = 97;
    let mut section = ModelSectionInput::default();
    let mut triangles = Vec::new();
    for row in 0..ROWS {
        for col in 0..COLS {
            let x = f32::from(col) * 2. - 32.;
            let y = f32::from(row) * 2. - 96.;
            section.positions.push([x, y, 0.025]);
            section.uvs.push([x / UNITS_PER_REPEAT, -y / UNITS_PER_REPEAT]);
            section.normals.push([0., 0., 1.]);
            section.node_indices.push([0; 4]);
            section.node_weights.push([1., 0., 0., 0.]);
            if col + 1 < COLS && row + 1 < ROWS {
                let i = row * COLS + col;
                triangles.extend([[i, i + 1, i + COLS], [i + 1, i + COLS + 1, i + COLS]]);
            }
        }
    }
    section.parts.push(ModelPartInput {
        material: 0,
        transparent: false,
        triangles,
    });
    let model = Model::build(&ModelInput {
        inverse_binds: vec![NodeMatrix::IDENTITY],
        sections: vec![section],
    });
    let n = model.vertices.len();
    let model = Arc::new(BodyModel {
        model,
        bases: vec![],
        parts: vec![],
        terrain_layers: vec![],
        details: vec![],
    });
    let body = Body {
        model: 0,
        position: [0.; 3],
        yaw: 0.,
        pitch: 0.,
        highlight: [0; 4],
        sphere: ([96., 0., 16.], 180.),
    };
    InstanceGroup {
        rev: u64::MAX - 1,
        set: Set {
            models: vec![model],
            bodies: vec![body],
        },
        materials: vec![],
        sections: vec![],
        lighting: Lighting::DEFAULT,
        terrain_frequency: Some(1. / UNITS_PER_REPEAT),
        lights: vec![ModelLight {
            model: 0,
            rev: 1,
            light: Arc::new(vec![[255, 255, 0, 255]; n]),
        }],
        formation: Formation {
            keys: vec![RevealKeys {
                model: 0,
                first: 0,
                keys: vec![[0, 0]; n].into(),
            }]
            .into(),
            ..Default::default()
        },
        built: None,
        lamp: None,
        fixtures: Default::default(),
        glazing: None,
        depth_offset: None,
    }
}
