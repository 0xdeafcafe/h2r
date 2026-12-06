//! The live environment probe (docs/rewrites/native-render/post/graphics-options.md,
//! "Reflections", "The probe"): with Reflections at Full in a campaign
//! (solo or co-op), the first game view that draws layer 8 gets a cube of
//! the world and sky around a point near its camera, which its objects'
//! marked cube reflections (visors, glass, metal:
//! `shaders::psh::PixelOptions::ssr_probe`) read where the march misses,
//! in place of the material's painted cube.
//!
//! - The point is the camera's, or the head of the nearest character-sized
//!   object the camera frames close up ([`subject`]: a cutscene's close
//!   shot, a marine beside the player).
//! - Each face is the view's opaque world stages and its sky drawn again
//!   ([`super::Walk::probe`], the mirrors' replay, `mirror::Replay::Probe`)
//!   under a 90-degree camera at the point ([`face_camera`]), into a
//!   [`SIZE`] colour and depth, then copied into the cube's face. Objects
//!   are left out: a character's own body would surround its probe, and
//!   the world and sky are what a visor shows.
//! - [`FACES_PER_FRAME`] faces a frame ([`Schedule`]): the whole cube every
//!   three frames; a new probe, a cut or a jump of the point past [`JUMP`]
//!   draws all six at once.
//! - The drawn faces' mips are box-filtered ([`Mips`]), so a curved or
//!   distant surface reads a level its footprint picks.
//!
//! The faces are drawn by right-handed cameras whose axes are the cube's
//! with world z turned, so the faces need no turned winding, and a
//! reflection reads the cube at `R` with its z turned
//! (`shaders::psh::ssr::probe_direction`).
//!
//! A multiplayer game, and every row below Full, plans no probe: no face is
//! drawn, the view's probe row says none, and the objects read the
//! material's cube as before.

use frame_scene::{FrameScene, RenderCamera, ViewKind};
use frame_types::{Slot, SlotAt};

use super::Cameras;
use crate::options::{Reflections, RenderOptions};
use crate::program::ViewInputs;
use crate::stage::FrameOp;

/// A face's edge, in texels.
pub const SIZE: u32 = 128;
/// The cube's mip levels, [`SIZE`] down to one texel.
pub const LEVELS: u32 = SIZE.ilog2() + 1;
/// The faces drawn a frame once the cube is whole.
pub const FACES_PER_FRAME: usize = 2;
/// A point that moves farther than this between frames (world units)
/// draws all six faces again.
pub const JUMP: f32 = 4.0;
/// The radius of the sphere a fragment's reflection ray is moved onto
/// before the probe is read (`shaders::psh::ssr::Probe::radius`), world
/// units: about the size of a room.
pub const RADIUS: f32 = 4.0;

/// A subject's bounding sphere radius, world units: a character's.
const SUBJECT_RADIUS: (f32, f32) = (0.15, 1.0);
/// The farthest a subject's centre is ahead of the camera, world units.
const SUBJECT_REACH: f32 = 2.0;
/// The widest a subject is off the camera's axis, as a tangent.
const SUBJECT_CONE: f32 = 0.5;
/// How far above its sphere's centre a subject's head is, in radii.
const HEAD_RISE: f32 = 0.6;

/// The probe one walk draws: after op `at`, for game view `view` (whose
/// drawn `camera` gives the faces' near and far planes), from `centre`,
/// the cube's `faces` (0 to 5: +x, -x, +y, -y, +z, -z).
#[derive(Clone, Debug, PartialEq)]
pub struct ProbePlan {
    pub at: usize,
    pub view: u8,
    pub centre: [f32; 3],
    pub camera: RenderCamera,
    pub faces: Vec<u8>,
}

/// Which faces a frame draws: all six for a new probe, a cut or a jump of
/// the point, else [`FACES_PER_FRAME`] in turn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Schedule {
    next: u8,
    centre: Option<[f32; 3]>,
}

impl Schedule {
    /// The faces of a frame drawn from `centre`; `cut` when the scene is a
    /// cut (a load, a revert, a BSP switch).
    pub fn faces(&mut self, centre: [f32; 3], cut: bool) -> Vec<u8> {
        let moved = self.centre.is_none_or(|c| {
            let d = [c[0] - centre[0], c[1] - centre[1], c[2] - centre[2]];
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() > JUMP
        });
        self.centre = Some(centre);
        if cut || moved {
            self.next = 0;
            return (0..6).collect();
        }
        let faces = (0..FACES_PER_FRAME as u8).map(|k| (self.next + k) % 6).collect();
        self.next = (self.next + FACES_PER_FRAME as u8) % 6;
        faces
    }

    /// The next frame draws all six faces.
    pub fn forget(&mut self) {
        self.centre = None;
    }
}

/// Where a frame's probe is drawn, before its faces are chosen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Site {
    pub at: usize,
    pub view: u8,
    pub centre: [f32; 3],
    pub camera: RenderCamera,
}

/// Where the probe is drawn this frame: before the first game view's
/// first layer-8 stage, from [`subject`]'s head or the camera. None below
/// Full, outside a campaign (`FrameScene::campaign`), or with no such view.
pub(crate) fn site(ops: &[FrameOp], cameras: &Cameras, options: RenderOptions, scene: &FrameScene) -> Option<Site> {
    if options.reflections != Reflections::Full || !scene.campaign {
        return None;
    }
    let (i, view) = ops.iter().enumerate().find_map(|(i, op)| match op {
        FrameOp::Stage { slot, stage } if slot.slot.in_game_view() && stage.layer() == Some(super::reflections::LAYER) => {
            Some((i, slot.view))
        }
        _ => None,
    })?;
    let at = i.checked_sub(1)?;
    let camera = cameras.get(view)?;
    let centre = subject(scene, view, &camera).unwrap_or(camera.position);
    Some(Site { at, view, centre, camera })
}

/// The frame's probe: [`site`], with the faces the probe's [`Schedule`]
/// gives (the probe made in `targets` at its first use). A frame with no
/// site draws none, and the next that has one draws all six faces.
pub(crate) fn plan(
    ops: &[FrameOp],
    cameras: &Cameras,
    options: RenderOptions,
    scene: &FrameScene,
    targets: &mut super::Targets,
    device: &wgpu::Device,
) -> Option<ProbePlan> {
    let Some(site) = site(ops, cameras, options, scene) else {
        targets.forget_probe();
        return None;
    };
    let faces = targets.probe(device).schedule.faces(site.centre, scene.cut.0 != 0);
    Some(ProbePlan { at: site.at, view: site.view, centre: site.centre, camera: site.camera, faces })
}

/// The head of the nearest character-sized object game view `view`
/// frames close up: of the view's objects, one whose sphere's radius is a
/// character's ([`SUBJECT_RADIUS`]), whose centre is ahead of `camera` by
/// more than its radius and at most [`SUBJECT_REACH`], within
/// [`SUBJECT_CONE`] of its axis; the head [`HEAD_RISE`] radii above the
/// centre.
pub fn subject(scene: &FrameScene, view: u8, camera: &RenderCamera) -> Option<[f32; 3]> {
    let v = scene.views.iter().find(|v| v.key.kind == ViewKind::Game && v.key.view == view)?;
    let f = camera.forward;
    let length = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt();
    if length.is_nan() || length <= 1e-6 {
        return None;
    }
    let f = [f[0] / length, f[1] / length, f[2] / length];
    let p = camera.position;
    scene
        .instances_of(v)
        .iter()
        .filter_map(|i| {
            let (c, r) = i.sphere;
            if r < SUBJECT_RADIUS.0 || r > SUBJECT_RADIUS.1 {
                return None;
            }
            let d = [c[0] - p[0], c[1] - p[1], c[2] - p[2]];
            let along = d[0] * f[0] + d[1] * f[1] + d[2] * f[2];
            if along <= r || along > SUBJECT_REACH {
                return None;
            }
            let side = [d[0] - along * f[0], d[1] - along * f[1], d[2] - along * f[2]];
            let side = (side[0] * side[0] + side[1] * side[1] + side[2] * side[2]).sqrt();
            (side <= along * SUBJECT_CONE).then_some((along, [c[0], c[1], c[2] + HEAD_RISE * r]))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, head)| head)
}

/// Face `face`'s camera at `centre`: a right-handed camera with a 90-degree
/// view of a square [`SIZE`], looking along the cube's axis with world z
/// turned, with the cube's face up turned likewise, `view`'s near and far.
/// Texel `(u, v)` of the face is then the world along the cube's direction
/// of that texel with z turned (`shaders::psh::ssr::probe_direction`).
pub fn face_camera(centre: [f32; 3], face: u8, view: &RenderCamera) -> RenderCamera {
    face_camera_of(centre, face, view, SIZE)
}

/// [`face_camera`] for a face `size` texels a side (the clouds' sky cube,
/// `clouds::SkyCube`, is smaller than the probe).
pub fn face_camera_of(centre: [f32; 3], face: u8, view: &RenderCamera, size: u32) -> RenderCamera {
    // The cube's axis and its texel rows' up (minus `tc`'s direction), z
    // turned.
    let (forward, up) = match face {
        0 => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        1 => ([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        2 => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        3 => ([0.0, -1.0, 0.0], [0.0, 0.0, -1.0]),
        4 => ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        _ => ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
    };
    RenderCamera {
        position: centre,
        forward,
        up,
        fov: std::f32::consts::FRAC_PI_2,
        projection_xy: None,
        viewport: [0, 0, size as i16, size as i16],
        near: view.near,
        far: view.far,
    }
}

/// `camera`'s view words (`c[0..12]`) as a game view gives them: the clip
/// rows at the face's guest size, the basis, the position and the
/// viewport.
pub fn face_words(camera: &RenderCamera) -> [u32; 48] {
    face_words_of(camera, SIZE)
}

/// [`face_words`] for a face `size` texels a side.
pub fn face_words_of(camera: &RenderCamera, size: u32) -> [u32; 48] {
    let mut v = crate::model_view::view_inputs(camera, [size, size], [size, size]);
    crate::program::set_game_view_block(&mut v.constants, camera);
    let mut words = [0u32; 48];
    for (w, x) in words.iter_mut().zip(v.constants.iter().flatten()) {
        *w = x.to_bits();
    }
    words
}

/// The probe's cube, the face's colour and depth, the schedule and the
/// mips' pipeline (`super::Targets::probe`).
pub(crate) struct ProbeTargets {
    pub cube: wgpu::Texture,
    /// The cube, all its levels, as the objects sample it.
    pub view: wgpu::TextureView,
    pub colour: super::Target,
    pub depth: super::Target,
    pub schedule: Schedule,
    mips: Mips,
}

impl ProbeTargets {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let cube = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("reflection probe"),
            size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 6 },
            mip_level_count: LEVELS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // The scene's format: the world's pipelines draw the faces.
            format: super::targets::COLOUR_FORMAT,
            // COPY_SRC: a test reads the faces back.
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = cube.create_view(&wgpu::TextureViewDescriptor {
            label: Some("reflection probe cube"),
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
        Self {
            cube,
            view,
            colour: super::Target::new(device, "reflection probe face", (SIZE, SIZE), super::targets::COLOUR_FORMAT, 1),
            depth: super::Target::new(device, "reflection probe depth", (SIZE, SIZE), super::targets::DEPTH_FORMAT, 1),
            schedule: Schedule::default(),
            mips: Mips::new(device),
        }
    }

    /// The bytes the probe holds, for the targets' stats.
    pub(crate) fn bytes(&self) -> u64 {
        use crate::target_stats::texture_bytes;
        let format = super::targets::COLOUR_FORMAT;
        texture_bytes(format, (SIZE, SIZE), LEVELS, 6)
            + texture_bytes(format, (SIZE, SIZE), 1, 1)
            + texture_bytes(super::targets::DEPTH_FORMAT, (SIZE, SIZE), 1, 1)
    }
}

/// The box filter that makes each drawn face's levels from the one above:
/// one compute pass, a dispatch per face and level. The probe's cube and
/// the clouds' sky cube (`clouds::SkyCube`) share it.
pub(crate) struct Mips {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

const MIPS_WGSL: &str = r#"
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba8unorm, write>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(dst);
    if (id.x >= size.x || id.y >= size.y) { return; }
    let p = vec2i(id.xy) * 2;
    let c = textureLoad(src, p, 0) + textureLoad(src, p + vec2i(1, 0), 0)
        + textureLoad(src, p + vec2i(0, 1), 0) + textureLoad(src, p + vec2i(1, 1), 0);
    textureStore(dst, vec2i(id.xy), c * 0.25);
}
"#;

impl Mips {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        const _: () = assert!(matches!(super::targets::COLOUR_FORMAT, wgpu::TextureFormat::Rgba8Unorm), "MIPS_WGSL stores rgba8unorm");
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("reflection probe mips"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: super::targets::COLOUR_FORMAT,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("reflection probe mips"),
            source: wgpu::ShaderSource::Wgsl(MIPS_WGSL.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("reflection probe mips"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("reflection probe mips"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { pipeline, layout }
    }

    /// Levels 1 and on of `faces` of `cube` (a square cube in the scene's
    /// colour format), each from the level above.
    pub(crate) fn encode(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, cube: &wgpu::Texture, faces: &[u8]) -> u32 {
        let level = |face: u8, level: u32| {
            cube.create_view(&wgpu::TextureViewDescriptor {
                label: Some("reflection probe level"),
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_mip_level: level,
                mip_level_count: Some(1),
                base_array_layer: u32::from(face),
                array_layer_count: Some(1),
                ..Default::default()
            })
        };
        let mut work = Vec::new();
        for &face in faces {
            for m in 1..cube.mip_level_count() {
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("reflection probe mips"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&level(face, m - 1)) },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&level(face, m)) },
                    ],
                });
                work.push((group, (cube.width() >> m).max(1).div_ceil(8)));
            }
        }
        if work.is_empty() {
            return 0;
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("reflection probe mips"),
            timestamp_writes: gfx::timing::pass_stamps("reflection probe mips").compute(),
        });
        pass.set_pipeline(&self.pipeline);
        for (group, groups) in &work {
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(*groups, *groups, 1);
        }
        work.len() as u32
    }
}

impl super::Walk<'_, '_> {
    /// Draws the probe's `plan.faces` ([`face_camera`]): for each, its
    /// colour cleared to `clear` and its depth to the far plane, then game
    /// view `plan.view`'s opaque stages that mirror, other than the objects,
    /// and then its sky, under the face's view ([`face_words`],
    /// `mirror::Replay::Probe`), the colour copied into the cube's face;
    /// then the drawn faces' mips.
    pub(super) fn probe(
        &mut self,
        ops: &mut [FrameOp],
        plan: &ProbePlan,
        clear: [f32; 4],
        inputs: &dyn Fn(SlotAt, (u32, u32)) -> ViewInputs,
    ) {
        let (cube, colour, depth) = {
            let p = self.targets.probe(self.gpu.device);
            (p.cube.clone(), p.colour.clone(), p.depth.clone())
        };
        let into = CubeFaces { cube: &cube, colour: &colour, depth: &depth, size: SIZE, world: true };
        self.cube_faces(ops, plan.view, plan.centre, &plan.camera, &plan.faces, &into, clear, inputs);
        let scope = self.open(gfx::timing::StageKey { mirrored: true, ..gfx::timing::StageKey::frame("probe mips") });
        let device = self.gpu.device;
        let p = self.targets.probe(device);
        let dispatches = p.mips.encode(device, &mut self.encoder, &cube, &plan.faces);
        if let Some(scope) = scope {
            scope.close(None);
        }
        if dispatches > 0 {
            self.report.stages += 1;
        }
    }

    /// Draws `faces` of the cube `into.cube` from `centre` ([`face_camera_of`]
    /// at `into.size`, with `camera`'s near and far): for each, `into`'s
    /// colour cleared to `clear` and its depth to the far plane, then, with
    /// `into.world`, game view `view`'s opaque stages that mirror other than
    /// the objects, and then its sky, under the face's view
    /// ([`face_words_of`], `mirror::Replay::Probe`), the colour copied into
    /// the cube's face. The live probe draws the world and the sky; the
    /// clouds' sky cube (`crate::clouds::SkyCube`) the sky alone.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn cube_faces(
        &mut self,
        ops: &mut [FrameOp],
        view: u8,
        centre: [f32; 3],
        camera: &RenderCamera,
        faces: &[u8],
        into: &CubeFaces<'_>,
        clear: [f32; 4],
        inputs: &dyn Fn(SlotAt, (u32, u32)) -> ViewInputs,
    ) {
        use crate::passes::Pass;
        let size = into.size;
        for &face in faces {
            self.clear_lake(into.colour, into.depth, clear);
            let words = face_words_of(&face_camera_of(centre, face, camera, size), size);
            self.into_target = Some((into.colour.clone(), into.depth.clone()));
            for sky in [false, true] {
                if !sky && !into.world {
                    continue;
                }
                for op in ops.iter_mut() {
                    let FrameOp::Stage { slot, stage } = op else { continue };
                    if slot.view != view || !slot.slot.in_game_view() || !stage.mirrors() {
                        continue;
                    }
                    let pass = stage.pass();
                    let is_sky = pass == Some(Pass::Sky);
                    let take = if sky { is_sky } else { slot.slot == Slot::Opaque && !is_sky && pass != Some(Pass::Objects) };
                    if take {
                        let replay = super::mirror::Replay::Probe { words: &words, guest: (size, size) };
                        self.stage_with(*slot, &mut **stage, inputs, Some(replay));
                    }
                }
            }
            self.into_target = None;
            self.encoder.copy_texture_to_texture(
                into.colour.texture.as_image_copy(),
                wgpu::TexelCopyTextureInfo {
                    texture: into.cube,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: 0, y: 0, z: u32::from(face) },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
            );
        }
    }

    /// The clouds' sky cube ([`crate::clouds::SkyCube`]) for game view
    /// `view`, when it is due ([`crate::clouds::SkyCube::due`]: never
    /// drawn, a `cut`, or every `SKY_REFRESH` frames): its six faces drawn
    /// from `camera`'s position with the view's sky stages alone
    /// ([`Self::cube_faces`]), then its levels and its numbers. A frame
    /// whose view draws no sky leaves the cube as it is.
    pub(super) fn sky_cube(
        &mut self,
        ops: &mut [FrameOp],
        view: u8,
        camera: &RenderCamera,
        clear: [f32; 4],
        cut: bool,
        inputs: &dyn Fn(SlotAt, (u32, u32)) -> ViewInputs,
    ) {
        use crate::clouds::SKY_SIZE;
        use crate::passes::Pass;
        let has_sky = ops.iter().any(|op| match op {
            FrameOp::Stage { slot, stage } => {
                slot.view == view && slot.slot.in_game_view() && stage.mirrors() && stage.pass() == Some(Pass::Sky)
            }
            _ => false,
        });
        if !has_sky {
            return;
        }
        let device = self.gpu.device;
        let (cube, colour, depth) = {
            let sky = self.targets.clouds(device).sky_cube(device);
            // The last numbers' way back to `render.clouds`.
            sky.poll_report(device);
            if !sky.due(cut) {
                return;
            }
            (sky.cube().clone(), sky.colour.clone(), sky.depth.clone())
        };
        let into = CubeFaces { cube: &cube, colour: &colour, depth: &depth, size: SKY_SIZE, world: false };
        self.cube_faces(ops, view, camera.position, camera, &[0, 1, 2, 3, 4, 5], &into, clear, inputs);
        let scope = self.open(gfx::timing::StageKey { mirrored: true, ..gfx::timing::StageKey::frame("clouds sky") });
        let passes = self.targets.clouds(device).sky_cube(device).finish(device, &mut self.encoder);
        if let Some(scope) = scope {
            scope.close(None);
        }
        self.report.stages += 1;
        self.report.render_passes += passes;
    }
}

/// Where [`super::Walk::cube_faces`] draws: the cube, a face's colour and
/// depth of `size` texels a side, and whether the view's opaque world
/// draws before its sky (`world`) or the sky alone.
pub(super) struct CubeFaces<'c> {
    pub cube: &'c wgpu::Texture,
    pub colour: &'c super::Target,
    pub depth: &'c super::Target,
    pub size: u32,
    pub world: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage::{Stage, StageWork};
    use gfx::external::ExternalAttachments;

    struct Layer(Option<u8>);
    impl Stage for Layer {
        fn name(&self) -> &'static str {
            "layer"
        }
        fn layer(&self) -> Option<u8> {
            self.0
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    fn stage(view: u8, layer: u8) -> FrameOp {
        FrameOp::Stage { slot: SlotAt { slot: Slot::Opaque, view }, stage: Box::new(Layer(Some(layer))) }
    }

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        }
    }

    fn cameras() -> Cameras {
        Cameras { eye_view: false, views: vec![(0, camera()), (1, camera())], sealed: Vec::new(), fog: Vec::new(), aux: Vec::new(), counts: Default::default() }
    }

    fn full() -> RenderOptions {
        RenderOptions { reflections: Reflections::Full, ..Default::default() }
    }

    fn campaign() -> FrameScene {
        FrameScene { campaign: true, ..Default::default() }
    }

    /// Full in a campaign: the probe goes before the first game view's
    /// first layer-8 stage, from the camera with no subject.
    #[test]
    fn the_probe_is_drawn_before_the_first_views_layer_8() {
        let ops = vec![stage(0, 7), stage(0, 8), stage(1, 7), stage(1, 8)];
        let s = site(&ops, &cameras(), full(), &campaign()).expect("a site");
        assert_eq!((s.at, s.view, s.centre), (0, 0, camera().position));
        assert!(site(&[stage(0, 8)], &cameras(), full(), &campaign()).is_none(), "no op before it");
        assert!(site(&[stage(0, 7)], &cameras(), full(), &campaign()).is_none(), "no layer 8");
    }

    /// A multiplayer game plans no probe, and so no faces; nor does any
    /// row below Full.
    #[test]
    fn multiplayer_and_rows_below_full_plan_no_probe() {
        let ops = vec![stage(0, 7), stage(0, 8)];
        assert!(site(&ops, &cameras(), full(), &FrameScene::default()).is_none(), "multiplayer");
        for reflections in [Reflections::Retail, Reflections::Planar] {
            assert!(site(&ops, &cameras(), RenderOptions { reflections, ..Default::default() }, &campaign()).is_none());
        }
    }

    /// A new probe draws all six faces, then two a frame in turn, the
    /// whole cube every three frames; a cut, a jump of the point or a
    /// forgotten probe draws all six again; a small move does not.
    #[test]
    fn the_schedule_draws_the_cube_whole_then_two_faces_a_frame() {
        let mut s = Schedule::default();
        let p = [0.0, 0.0, 0.0];
        assert_eq!(s.faces(p, false), [0, 1, 2, 3, 4, 5], "a new probe");
        assert_eq!(s.faces(p, false), [0, 1]);
        assert_eq!(s.faces([0.5, 0.0, 0.0], false), [2, 3], "a small move");
        assert_eq!(s.faces([0.5, 0.0, 0.0], false), [4, 5]);
        assert_eq!(s.faces([0.5, 0.0, 0.0], false), [0, 1], "the cube whole every three frames");
        assert_eq!(s.faces([0.5, 0.0, 0.0], true), [0, 1, 2, 3, 4, 5], "a cut");
        assert_eq!(s.faces([0.5, 0.0, 0.0], false), [0, 1]);
        assert_eq!(s.faces([0.5, JUMP + 1.0, 0.0], false), [0, 1, 2, 3, 4, 5], "a jump");
        s.forget();
        assert_eq!(s.faces([0.5, JUMP + 1.0, 0.0], false), [0, 1, 2, 3, 4, 5], "forgotten");
        assert_eq!(FACES_PER_FRAME * 3, 6);
        assert_eq!(LEVELS, 8);
    }

    /// Each face's camera puts the world along the cube's direction of a
    /// texel, z turned, at that texel: the cube's face selection and its
    /// `s`, `t` (the WebGPU and Vulkan table), `sc` right and `tc` down.
    #[test]
    fn a_faces_texel_holds_the_world_along_its_direction_z_turned() {
        let centre = [5.0, -3.0, 2.0];
        // The cube's direction of face `f` at `sc`, `tc` in [-1, 1].
        let direction = |f: u8, sc: f32, tc: f32| -> [f32; 3] {
            match f {
                0 => [1.0, -tc, -sc],
                1 => [-1.0, -tc, sc],
                2 => [sc, 1.0, tc],
                3 => [sc, -1.0, -tc],
                4 => [sc, -tc, 1.0],
                _ => [-sc, -tc, -1.0],
            }
        };
        for f in 0..6u8 {
            let c = face_camera(centre, f, &camera());
            let vp = c.view_projection();
            for (sc, tc) in [(0.0, 0.0), (0.5, 0.0), (0.0, 0.5), (-0.7, 0.3), (0.9, -0.9)] {
                let d = shaders::psh::ssr::probe_direction(direction(f, sc, tc));
                let p = [centre[0] + 10.0 * d[0], centre[1] + 10.0 * d[1], centre[2] + 10.0 * d[2], 1.0];
                let clip = frame_scene::transform(&vp, p);
                assert!(clip[3] > 0.0, "face {f}: ahead");
                let ndc = [clip[0] / clip[3], clip[1] / clip[3]];
                // u = (sc + 1) / 2 across, v = (tc + 1) / 2 down.
                assert!((ndc[0] - sc).abs() < 1e-4 && (ndc[1] + tc).abs() < 1e-4, "face {f} ({sc}, {tc}): {ndc:?}");
            }
            // An ordinary camera: its basis is right-handed, so its draws
            // keep their winding.
            let words = face_words(&c);
            let row = |r: usize| -> [f32; 3] { std::array::from_fn(|i| f32::from_bits(words[4 * r + i])) };
            let (a, b, k) = (row(4), row(5), row(6));
            let det = a[0] * (b[1] * k[2] - b[2] * k[1]) - a[1] * (b[0] * k[2] - b[2] * k[0]) + a[2] * (b[0] * k[1] - b[1] * k[0]);
            assert!(det > 0.0, "face {f}: {det}");
        }
    }

    /// The subject is the nearest character-sized object close ahead of
    /// the camera, its head above its centre; a wall-sized one, one
    /// behind, one off to the side, one far ahead, or the camera's own
    /// body (the camera inside its sphere) is none.
    #[test]
    fn the_subject_is_the_nearest_character_close_ahead() {
        use frame_scene::{Instance, InstanceKey, SceneBuilder, SceneId, Stamp, ViewKey};
        let c = camera();
        let instance = |centre: [f32; 3], r: f32| Instance {
            key: InstanceKey(1),
            definition: 0,
            model: 0,
            nodes: 0..0,
            sphere: (centre, r),
            lighting: None,
            defaults: None,
            parts: 0..0,
            teleported: false,
        };
        let scene = |instances: Vec<Instance>| {
            let mut b = SceneBuilder::default();
            b.begin(SceneId::default());
            b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, c).unwrap();
            let mut s = (*b.seal(Stamp::default()).expect("a scene")).clone();
            s.views[0].instances = 0..instances.len() as u32;
            s.instances = instances;
            s.campaign = true;
            s
        };
        let near = instance([2.5, 2.0, 3.0], 0.4);
        let farther = instance([2.9, 2.1, 3.0], 0.4);
        let s = scene(vec![farther, near]);
        let head = subject(&s, 0, &c).expect("a subject");
        assert!((head[0] - 2.5).abs() < 1e-6 && (head[2] - (3.0 + HEAD_RISE * 0.4)).abs() < 1e-6, "{head:?}");
        for (what, i) in [
            ("a wall", instance([2.5, 2.0, 3.0], 5.0)),
            ("behind", instance([-0.5, 2.0, 3.0], 0.4)),
            ("to the side", instance([2.0, 3.5, 3.0], 0.4)),
            ("far ahead", instance([9.0, 2.0, 3.0], 0.4)),
            ("its own body", instance([1.1, 2.0, 2.8], 0.4)),
        ] {
            assert_eq!(subject(&scene(vec![i]), 0, &c), None, "{what}");
        }
        assert_eq!(subject(&s, 1, &c), None, "another view");
        let ops = vec![stage(0, 7), stage(0, 8)];
        assert_eq!(site(&ops, &cameras(), full(), &s).map(|s| s.centre), Some(head), "the probe at the head");
    }
}
