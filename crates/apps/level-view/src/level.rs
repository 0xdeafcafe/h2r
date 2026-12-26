//! One level: read on a thread of its own, then drawn by
//! [`level_picture`], as Studio's World viewport draws it
//! (docs/apps/studio/level-view.md).
//!
//! ```text
//!  OpenParams ─> reader thread: read_map ─> native worlds, models ─> Loaded
//!                                                                      │
//!  look, placements, pose, size ───────────────> LevelPicture <────────┘
//!                                                    │ a hosted frame
//!                                                    v
//!                                     Frame (own texture, alpha 1)
//! ```

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};

use agent_proto::picture::PictureCamera;
use level_picture::layers::NO_COLLISION_GAP;
use level_picture::{GAPS, LevelLook, LevelPicture};
use scenario_edit::collision_view::LevelCollision;
use scenario_edit::geometry::{Camera, Marker};
use scenario_edit::native_view::{
    self, Lighting as View, NativeModels, NativeObjects, NativeWorld,
};
use scenario_edit::render::{AtmosphereUniforms, SharedObjects, SharedWorlds, Viewport, lock};
use scenario_edit::session::{BakeRoots, ReadStage, read_map};
use scenario_edit::{MapSource, Session};

use crate::picture::Frame;
use crate::state::{Image, Pose, Shared, Wanted};
use crate::wire::{OpenParams, State};

/// The clip planes of a pose's picture, the ones Studio unprojects a pick
/// with (`studio::play::camera`).
pub const NEAR: f32 = 0.05;
pub const FAR: f32 = 4000.0;

/// A level read and uploaded, ready to draw.
struct Loaded {
    worlds: SharedWorlds,
    objects: SharedObjects,
    models: Arc<NativeModels>,
    /// The map's own placements, drawn until a client gives others.
    markers: Arc<Vec<Marker>>,
    camera: Camera,
    fog: frame_scene::ViewFog,
    /// Toward the sky tag's sun.
    sun: Option<[f32; 3]>,
    collision: LevelCollision,
    gaps: Vec<String>,
}

/// The renderer and the level it draws.
pub struct Level {
    ctx: gfx::GfxContext,
    shared: Arc<Shared>,
    picture: LevelPicture,
    /// The open last followed, and the one its level began with
    /// (`Wanted::base`).
    serial: u64,
    base: u64,
    reading: Option<mpsc::Receiver<Result<Loaded, String>>>,
    loaded: Option<Loaded>,
    /// The open `loaded` was read for.
    shown: u64,
    /// The images drawn into `loaded`'s textures, and how many took each.
    painted: HashMap<u32, (Arc<Image>, usize)>,
    /// The placements [`NativeObjects::place`] was last given.
    placed: Option<Arc<Vec<Marker>>>,
    drawn: u64,
    /// The newest picture's texture, drawn over by the next of its size.
    target: Option<(wgpu::Texture, (u32, u32))>,
}

impl Level {
    pub fn new(ctx: gfx::GfxContext, shared: Arc<Shared>) -> Self {
        Self {
            ctx,
            shared,
            picture: LevelPicture::default(),
            serial: 0,
            base: 0,
            reading: None,
            loaded: None,
            shown: 0,
            painted: HashMap::new(),
            placed: None,
            drawn: 0,
            target: None,
        }
    }

    /// Follows `wanted` to its level: the last one is let go before the
    /// new one is read, and the same one read again is drawn until then.
    /// Returns true when a level became ready to draw.
    pub fn follow(&mut self, wanted: &Wanted) -> bool {
        if wanted.serial != self.serial {
            self.serial = wanted.serial;
            if wanted.base != self.base {
                self.base = wanted.base;
                self.drop_loaded();
            }
            self.reading = wanted.open.clone().map(|open| {
                read(
                    self.ctx.clone(),
                    Arc::clone(&self.shared),
                    wanted.serial,
                    open,
                )
            });
        }
        let answer = match self.reading.as_ref().map(mpsc::Receiver::try_recv) {
            None | Some(Err(mpsc::TryRecvError::Empty)) => return false,
            Some(Ok(answer)) => answer,
            Some(Err(mpsc::TryRecvError::Disconnected)) => Err("the reader stopped".into()),
        };
        self.reading = None;
        match answer {
            Ok(loaded) => {
                let gaps = loaded
                    .gaps
                    .iter()
                    .cloned()
                    .chain(GAPS.iter().map(|g| (*g).to_owned()))
                    .collect();
                self.shared.say(self.serial, |s| {
                    s.state = State::Ready;
                    s.stage = None;
                    s.gaps = gaps;
                });
                self.drop_loaded();
                self.loaded = Some(loaded);
                self.shown = self.serial;
                true
            }
            Err(why) => {
                eprintln!("level-view: {why}");
                let state = if self.is_ready() {
                    State::Ready
                } else {
                    State::Failed
                };
                self.shared.say(self.serial, |s| {
                    s.state = state;
                    s.stage = None;
                    s.why = Some(why);
                });
                false
            }
        }
    }

    fn drop_loaded(&mut self) {
        self.loaded = None;
        self.picture.level_changed();
        self.placed = None;
        self.painted.clear();
    }

    /// Draws each new image into the textures of the level's worlds made
    /// from its bitmap, and tells the client which none took.
    pub fn paint(&mut self, wanted: &Wanted) {
        let Some(loaded) = &self.loaded else { return };
        let images = &wanted.images;
        let mut changed = self.painted.len();
        self.painted.retain(|tag, _| images.contains_key(tag));
        changed -= self.painted.len();
        for (&tag, image) in images.iter() {
            if self
                .painted
                .get(&tag)
                .is_some_and(|(drawn, _)| Arc::ptr_eq(drawn, image))
            {
                continue;
            }
            let written: usize = lock(&loaded.worlds)
                .iter()
                .map(|w| {
                    w.repaint_base(
                        &self.ctx.queue,
                        map::TagId(tag),
                        image.width,
                        image.height,
                        &image.rgba,
                    )
                })
                .sum();
            self.painted.insert(tag, (Arc::clone(image), written));
            changed += 1;
        }
        if changed > 0 {
            let mut undrawn: Vec<u32> = self
                .painted
                .iter()
                .filter(|(_, (_, written))| *written == 0)
                .map(|(tag, _)| *tag)
                .collect();
            undrawn.sort_unstable();
            self.shared.say(self.serial, |s| s.undrawn = undrawn);
        }
    }

    pub fn is_ready(&self) -> bool {
        self.loaded.is_some()
    }

    /// The open the picture is of, once there is one.
    pub fn shown(&self) -> Option<u64> {
        self.is_ready().then_some(self.shown)
    }

    pub fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// Draws the level as `wanted` has it.
    pub fn draw(&mut self, wanted: &Wanted) -> Option<Frame> {
        let loaded = self.loaded.as_ref()?;
        let look = LevelLook {
            tag_sun: wanted.look.tag_sun.or(loaded.sun),
            ..wanted.look.clone()
        };
        let size = Viewport::target_size([wanted.size.0, wanted.size.1]);

        let placements = wanted.placements.as_ref().unwrap_or(&loaded.markers);
        if self
            .placed
            .as_ref()
            .is_none_or(|p| !Arc::ptr_eq(p, placements))
        {
            if let Some(objects) = lock(&loaded.objects).as_mut() {
                objects.place(&loaded.models, placements.iter(), &[]);
            }
            let unread: std::collections::BTreeSet<u32> = placements
                .iter()
                .filter_map(|m| m.object)
                .filter(|&o| o != map::TagId::NULL && !loaded.models.has_read(o))
                .map(|o| o.0)
                .collect();
            self.shared.say(self.serial, |s| {
                s.unread = unread.into_iter().collect();
            });
            self.placed = Some(Arc::clone(placements));
        }
        let camera = match wanted.pose {
            Some(pose) => pose_camera(&pose, (size[0], size[1])),
            None => level_picture::camera(&loaded.camera, size),
        };
        let level = level_picture::Level {
            worlds: &loaded.worlds,
            objects: Some(&loaded.objects),
            collision: Some(&loaded.collision),
            fog: loaded.fog,
            camera,
            scene: Vec::new(),
        };
        let hosted = self.picture.draw(&self.ctx, level, &look, size).frame;
        let texture = self.keep(&hosted.colour, hosted.size);
        self.drawn += 1;
        Some(Frame {
            seq: self.drawn,
            serial: self.shown,
            texture,
            size: hosted.size,
            camera: PictureCamera {
                position: camera.position,
                forward: camera.forward,
                up: camera.up,
                fov: camera.fov,
                near: camera.near,
                far: camera.far,
            },
        })
    }

    /// The drawn colour in a texture of our own with its alpha 1: the
    /// materials leave data in the target's alpha, and the renderer draws
    /// over its targets.
    fn keep(&mut self, colour: &wgpu::Texture, size: (u32, u32)) -> wgpu::Texture {
        const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
        let device = &self.ctx.device;
        let extent = wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        };
        if self.target.as_ref().is_none_or(|(_, s)| *s != size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("level picture"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            self.target = Some((texture, size));
        }
        let texture = self
            .target
            .as_ref()
            .map(|(t, _)| t.clone())
            .expect("made above");
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("level picture"),
        });
        encoder.copy_texture_to_texture(colour.as_image_copy(), texture.as_image_copy(), extent);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        native_render::masked_clear::encode(
            device,
            &mut encoder,
            &view,
            FORMAT,
            wgpu::ColorWrites::ALPHA,
            [0.0, 0.0, 0.0, 1.0],
            None,
        );
        self.ctx.queue.submit([encoder.finish()]);
        texture
    }
}

/// The renderer's camera for a pose in a picture of `size`: the lens is the
/// 4:3 view's, widened by the game's one widescreen rule
/// ([`canvas_fit::Lens::for_window`]).
pub fn pose_camera(pose: &Pose, size: (u32, u32)) -> frame_types::RenderCamera {
    let (sy, cy) = pose.yaw.sin_cos();
    let (sp, cp) = pose.pitch.sin_cos();
    let half = (pose.fov.to_radians() * 0.5).tan() * 0.75 / canvas_fit::Lens::for_window(size).y;
    let forward = [cy * cp, sy * cp, sp];
    let up = [-cy * sp, -sy * sp, cp];
    frame_types::RenderCamera {
        near: NEAR,
        far: FAR,
        ..level_frame::camera(pose.eye, forward, up, 2.0 * half.atan())
    }
}

/// Reads and uploads open `serial` on a thread of its own. A newer open
/// stops it at its next stage.
fn read(
    ctx: gfx::GfxContext,
    shared: Arc<Shared>,
    serial: u64,
    open: OpenParams,
) -> mpsc::Receiver<Result<Loaded, String>> {
    let (tx, rx) = mpsc::channel();
    let started = std::thread::Builder::new()
        .name("level-view read".into())
        .spawn({
            let tx = tx.clone();
            move || {
                let name = open.name.clone();
                let loaded =
                    load(&ctx, &shared, serial, open).map_err(|why| format!("{name}: {why}"));
                if shared.is_current(serial) {
                    let _ = tx.send(loaded);
                    shared.poke();
                }
            }
        });
    if let Err(e) = started {
        let _ = tx.send(Err(format!("starting the reader: {e}")));
    }
    rx
}

fn load(
    ctx: &gfx::GfxContext,
    shared: &Shared,
    serial: u64,
    open: OpenParams,
) -> Result<Loaded, String> {
    let mut session = Session::new();
    let mut gaps = Vec::new();
    match executable(&open) {
        Ok(bytes) => {
            let xbe = xbe::Xbe::parse(&bytes).map_err(|e| e.to_string())?;
            // Each table is one part of the picture: the rest draws without
            // it, and the gap is named.
            if let Err(why) = native_view::install_wave_tables(&xbe) {
                gaps.push(format!("wave tables: {why}"));
            }
            match native_view::ScenePalette::read(&xbe) {
                Ok(palette) => session.scene_palette = Some(palette),
                Err(why) => gaps.push(format!("scene palette: {why}")),
            }
            session.stream_formats = native_view::stream_formats(&xbe);
            session.sky_constants = native_view::sky_constants(&xbe);
            session.object_defaults = native_view::object_defaults(&xbe);
        }
        Err(why) => gaps.push(format!("the executable's tables: {why}")),
    }
    session.build_scenes = true;
    session.bake_roots = open.bakes.as_ref().map(|b| BakeRoots {
        checkout: b.checkout.clone(),
        data: b.data.clone(),
    });

    let source = source(&open)?;
    let map = read_map(
        source,
        &open.name,
        "level-view",
        &session.read_options(),
        &mut |stage: ReadStage| {
            shared.say(serial, |s| s.stage = Some(stage.label().to_owned()));
            shared.is_current(serial)
        },
    )
    .map_err(|e| e.to_string())?;
    if open.custom {
        session.install_custom(map);
    } else {
        session.install(map);
    }

    shared.say(serial, |s| {
        s.stage = Some("the world's textures and light".into())
    });
    let loads = session
        .native_world()
        .cloned()
        .ok_or("the map has no native world")?;
    gaps.extend(
        session
            .native_errors()
            .iter()
            .map(|(bsp, why)| format!("BSP {bsp}: {why}")),
    );
    if loads.is_empty() {
        return Err(if gaps.is_empty() {
            "the map has no structure to draw".into()
        } else {
            gaps.join("; ")
        });
    }
    let models = session
        .native_models()
        .cloned()
        .ok_or("the map has no object models")?;
    if !shared.is_current(serial) {
        return Err("a newer level took its place".into());
    }
    shared.say(serial, |s| s.stage = Some("the upload".into()));
    let worlds: Vec<NativeWorld> = loads
        .iter()
        .map(|load| NativeWorld::new(&ctx.device, &ctx.queue, load, View::Game))
        .collect();
    gaps.extend(
        worlds
            .iter()
            .filter_map(NativeWorld::gap)
            .map(|gap| format!("world: {gap}")),
    );
    let objects = NativeObjects::new(&ctx.device, &ctx.queue, &models);
    let collision = session.collision().cloned().unwrap_or_default();
    if collision.surfaces.is_empty() {
        gaps.push(NO_COLLISION_GAP.to_owned());
    }
    let atmosphere = session.scene().map(|s| &s.atmosphere);
    Ok(Loaded {
        worlds: Arc::new(Mutex::new(worlds)),
        objects: Arc::new(Mutex::new(Some(objects))),
        models,
        markers: Arc::new(session.markers().to_vec()),
        camera: *session.camera(),
        fog: atmosphere
            .map_or(AtmosphereUniforms::NONE, AtmosphereUniforms::of)
            .view_fog,
        sun: atmosphere.and_then(|a| a.sun).map(|sun| sun.direction),
        collision,
        gaps,
    })
}

/// Where the level's bytes are read. A store image is taken only when it is
/// the one the client named.
fn source(open: &OpenParams) -> Result<MapSource, String> {
    let source = MapSource::region(&open.map, open.region).with_shared(open.shared.clone());
    let Some(store) = &open.store else {
        return Ok(source);
    };
    let file = tags::repo::StoreFile::open(&store.root, &store.map).map_err(|e| e.to_string())?;
    if file.file_hash() != store.hash {
        return Err(format!(
            "the store's {} is not the image that is open in Studio",
            store.map
        ));
    }
    Ok(source.with_store(file))
}

/// The `default.xbe` of the first disc that has one.
fn executable(open: &OpenParams) -> Result<Vec<u8>, String> {
    let mut whys = Vec::new();
    for disc in &open.discs {
        match executable_of(disc) {
            Ok(bytes) => return Ok(bytes),
            Err(why) => whys.push(why),
        }
    }
    Err(if whys.is_empty() {
        "no disc was given".into()
    } else {
        whys.join("; ")
    })
}

/// The `default.xbe` of `disc`: the file itself, an extracted disc's folder
/// or its `maps`, or a disc image.
fn executable_of(disc: &Path) -> Result<Vec<u8>, String> {
    let is_xbe = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xbe"));
    let within = |dir: &Path| {
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.is_file()
                    && p.file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case("default.xbe"))
            })
    };
    let found = if disc.is_file() && is_xbe(disc) {
        Some(disc.to_owned())
    } else if disc.is_dir() {
        within(disc).or_else(|| disc.parent().and_then(within))
    } else {
        None
    };
    match found {
        Some(p) => std::fs::read(&p).map_err(|e| format!("reading {}: {e}", p.display())),
        None if disc.is_dir() => Err(format!("no default.xbe in {}", disc.display())),
        None => editor_core::MapSource::open(disc)
            .and_then(|s| s.executable())
            .map(|(_, bytes)| bytes)
            .map_err(|e| format!("{e:#}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(yaw: f32, pitch: f32, fov: f32) -> Pose {
        Pose {
            eye: [1.0, 2.0, 3.0],
            yaw,
            pitch,
            fov,
        }
    }

    /// The camera's axes and lens are the game's for `render.view`
    /// (`spectator_view::vertical_fov`, the widescreen rule).
    #[test]
    fn a_pose_draws_with_the_games_axes_and_lens() {
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        let c = pose_camera(&pose(0.0, 0.0, 90.0), (640, 480));
        assert!(near(c.forward, [1.0, 0.0, 0.0]) && near(c.up, [0.0, 0.0, 1.0]));
        assert!((c.fov - 2.0 * 0.75f32.atan()).abs() < 1e-5);
        assert_eq!((c.near, c.far, c.position), (NEAR, FAR, [1.0, 2.0, 3.0]));
        // Looking up tips the up axis back.
        let c = pose_camera(&pose(std::f32::consts::FRAC_PI_2, 0.5, 70.0), (1280, 720));
        assert!(
            near(c.forward, [0.0, 0.5f32.cos(), 0.5f32.sin()])
                && near(c.up, [0.0, -0.5f32.sin(), 0.5f32.cos()])
        );
        // A wider picture keeps the vertical lens, a narrower one grows it.
        let vertical = |size| pose_camera(&pose(0.0, 0.0, 70.0), size).fov;
        assert_eq!(vertical((640, 480)), vertical((1920, 1080)));
        let (narrow, own) = (vertical((480, 480)), vertical((640, 480)));
        assert!(((narrow * 0.5).tan() - (own * 0.5).tan() * 4.0 / 3.0).abs() < 1e-5);
    }

    #[test]
    fn a_folder_with_no_executable_says_so() {
        let dir = std::env::temp_dir().join(format!("level-view-no-xbe-{}", std::process::id()));
        let maps = dir.join("disc").join("maps");
        std::fs::create_dir_all(&maps).unwrap();
        assert!(executable_of(&maps).unwrap_err().contains("no default.xbe"));
        std::fs::write(dir.join("disc").join("Default.xbe"), b"xbe").unwrap();
        assert_eq!(
            executable_of(&maps).unwrap(),
            b"xbe",
            "a maps folder reads the disc's above it"
        );
        assert_eq!(executable_of(&dir.join("disc")).unwrap(), b"xbe");
        let _ = std::fs::remove_dir_all(dir);
    }
}
