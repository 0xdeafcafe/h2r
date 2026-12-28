//! The frame's targets, by [`TargetRef`], all at one [`RenderScale`]
//! (docs/engine/native-render/post/high-resolution.md). The scene's colour and depth are
//! the game's 640x480 frame at the scale; nothing keeps a 1x copy. The
//! game's own targets are the entries of Halo's render-target table
//! ([`GAME`], docs/engine/render-bridge/display.md, "The graph's
//! targets"), each its guest size at the scale. A target the frame names
//! that has no home here panics by name.

use frame_types::TargetRef;

use crate::render_scale::RenderScale;

/// The game's frame in its own pixels.
pub const GUEST: (u32, u32) = (640, 480);
pub const COLOUR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth24PlusStencil8;
/// A game depth target's format (target 9, the shadow map): its depth is
/// sampled as bits (`gfx::depth_bits`), which takes a float depth.
pub const GAME_DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32FloatStencil8;

/// A game target's guest format, from `0x0001d6f0`'s format byte: linear
/// (`dl`) and depth (`cl`) pick it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameFormat {
    /// `D3DFMT_A8R8G8B8` (`0x06`), swizzled.
    Argb,
    /// `D3DFMT_LIN_A8R8G8B8` (`0x12`).
    LinearArgb,
    /// `D3DFMT_LIN_D24S8` (`0x2e`).
    LinearDepth,
}

impl GameFormat {
    /// The guest's `D3DFORMAT` code.
    pub const fn d3d(self) -> u32 {
        match self {
            GameFormat::Argb => 0x06,
            GameFormat::LinearArgb => 0x12,
            GameFormat::LinearDepth => 0x2e,
        }
    }

    pub const fn is_depth(self) -> bool {
        matches!(self, GameFormat::LinearDepth)
    }

    /// The frame graph's format for it.
    pub const fn native(self) -> wgpu::TextureFormat {
        if self.is_depth() { GAME_DEPTH_FORMAT } else { COLOUR_FORMAT }
    }
}

/// An entry of Halo's render-target table (`0x004b4b58`, stride `0x98`)
/// as `0x0001df20` makes it: its guest size (`+0x80`, `+0x84`), format
/// and levels (`+0x78`, each half the last).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameTarget {
    pub index: u8,
    pub size: (u32, u32),
    pub format: GameFormat,
    pub levels: u8,
}

const fn entry(index: u8, w: u32, h: u32, format: GameFormat, levels: u8) -> GameTarget {
    GameTarget { index, size: (w, h), format, levels }
}

/// The texture-accumulation target bound by the scene at 0x0002bde2.
pub const ACCUMULATION: GameTarget = entry(1, GUEST.0, GUEST.1, GameFormat::LinearArgb, 1);

impl GameTarget {
    /// Allocate this table entry at its physical render extent.
    pub fn allocate(&self, device: &wgpu::Device, label: &str, size: (u32, u32)) -> Target {
        Target::allocate(&gfx::texture_memory::GAME, device, label, size, self.format.native(), u32::from(self.levels))
    }
}

/// Every entry the game makes, by index. `0x0001d770` makes them at
/// boot, through `0x0001db10` (on the heap: 1, 9, `0xf`) and
/// `0x0001df20` (in entry 1's or entry 9's memory: the rest);
/// `0x0001dc40` makes `0x12` when a screen effect first wants it
/// (`0x00013bd2`, `0x0001df14`). No code makes 0, 2 to 4, `0xe`, `0x10`,
/// `0x11`, `0x14`, `0x18` or `0x1c` up.
pub const GAME: [GameTarget; 19] = [
    ACCUMULATION,
    entry(0x05, 320, 240, GameFormat::LinearArgb, 1),
    entry(0x06, 320, 240, GameFormat::LinearArgb, 1),
    entry(0x07, 160, 120, GameFormat::LinearArgb, 1),
    entry(0x08, 160, 120, GameFormat::LinearArgb, 1),
    entry(0x09, 512, 512, GameFormat::LinearDepth, 1),
    entry(0x0a, 128, 128, GameFormat::LinearArgb, 1),
    entry(0x0b, 128, 128, GameFormat::LinearArgb, 1),
    entry(0x0c, 128, 128, GameFormat::LinearArgb, 1),
    entry(0x0d, 256, 256, GameFormat::Argb, 3),
    entry(0x0f, 64, 64, GameFormat::LinearArgb, 1),
    entry(0x12, 640, 480, GameFormat::LinearArgb, 1),
    entry(0x13, 320, 240, GameFormat::LinearArgb, 1),
    entry(0x15, 512, 256, GameFormat::Argb, 1),
    entry(0x16, 512, 256, GameFormat::Argb, 1),
    entry(0x17, 320, 240, GameFormat::LinearArgb, 1),
    entry(0x19, 320, 240, GameFormat::LinearArgb, 1),
    entry(0x1a, 320, 240, GameFormat::LinearArgb, 1),
    entry(0x1b, 320, 240, GameFormat::LinearArgb, 1),
];

/// The table entry `n`, when the game makes it.
pub fn game(n: u8) -> Option<&'static GameTarget> {
    GAME.iter().find(|t| t.index == n)
}

/// The table entry of the shadow map (target 9).
const SHADOW_ENTRY: u8 = 0x09;

/// The select's static surface `[0x00509384]` (index 9's colour): the
/// target select points it at entry 9's data and size
/// (`0x00014c61..0x00014c86`), so it is entry 9's size as
/// `D3DFMT_LIN_A8R8G8B8`.
pub const STATIC_SLOT: u32 = 0x0050_9384;

/// The select's target 3 (`[0x00509370]`, index 3): a colour surface over
/// the depth buffer's memory (`0x00014600`), the view's size as
/// `D3DFMT_LIN_A8R8G8B8`. The fog layers draw into it and the second
/// fog's fans sample it (docs/graphics/retire-d3d-fog-fans.md).
pub const TARGET3_SLOT: u32 = 0x0050_9370;

/// The select's target `0x10` (`[0x00509378]`, also index `0x1d`): level 0
/// of the 64 x 64 `A8R8G8B8` texture `[0x00509374]` (`0x00014850`), not a
/// table entry. The player chain's weapon screen copy (`0x0002afa0`) draws
/// into it and the first person's engine texture 27 samples it
/// (`object_program::WEAPON_SCREEN_TEXTURE`).
pub const WEAPON_SCREEN_SLOT: u32 = 0x0050_9378;
/// [`WEAPON_SCREEN_SLOT`]'s texels (the `0x40` the creation passes, and the
/// copy's fan rectangle `[0x0045dc90]`, 64.0).
pub const WEAPON_SCREEN_SIZE: (u32, u32) = (64, 64);

/// One target's texture and the view of its level.
#[derive(Clone, Debug)]
pub struct Target {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    /// The same level as a one-layer `D2Array` view, for a program that
    /// peeks it as a layered stage (`shaders::psh::PixelOptions::layered`).
    pub layers: wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    /// The level's size in texels.
    pub size: (u32, u32),
    /// The mip level [`Target::view`] is of.
    pub level: u32,
}

impl Target {
    pub(crate) fn new(device: &wgpu::Device, label: &str, size: (u32, u32), format: wgpu::TextureFormat, levels: u32) -> Self {
        Self::allocate(&gfx::texture_memory::AUXILIARY, device, label, size, format, levels)
    }

    fn allocate(
        owner: &'static gfx::texture_memory::Owner,
        device: &wgpu::Device,
        label: &str,
        size: (u32, u32),
        format: wgpu::TextureFormat,
        levels: u32,
    ) -> Self {
        let texture = owner.create(device, &wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: size.0.max(1), height: size.1.max(1), depth_or_array_layers: 1 },
            mip_level_count: levels.max(1),
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            // The scene's colour may be viewed as its sRGB twin: a host's
            // pass whose pipelines encode on write (`level-frame`'s layers).
            view_formats: if format == COLOUR_FORMAT { &[wgpu::TextureFormat::Rgba8UnormSrgb] } else { &[] },
        });
        let view = level_view(&texture, 0);
        let layers = layers_view(&texture, 0);
        Self { texture, view, layers, format, size, level: 0 }
    }

    /// The same texture's `level`.
    fn at_level(&self, level: u32) -> Self {
        Self {
            texture: self.texture.clone(),
            view: level_view(&self.texture, level),
            layers: layers_view(&self.texture, level),
            format: self.format,
            size: level_size(self.size, level),
            level,
        }
    }

    /// The level as a copy's source or destination.
    pub fn image_copy(&self) -> wgpu::TexelCopyTextureInfo<'_> {
        wgpu::TexelCopyTextureInfo {
            texture: &self.texture,
            mip_level: self.level,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        }
    }
}

/// `level` of a one-layer texture as a one-layer `D2Array` view.
fn layers_view(texture: &wgpu::Texture, level: u32) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        base_mip_level: level,
        mip_level_count: Some(1),
        base_array_layer: 0,
        array_layer_count: Some(1),
        ..Default::default()
    })
}

fn level_view(texture: &wgpu::Texture, level: u32) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        base_mip_level: level,
        mip_level_count: Some(1),
        ..Default::default()
    })
}

/// Level `level` of a texture `size` at level 0.
pub fn level_size(size: (u32, u32), level: u32) -> (u32, u32) {
    ((size.0 >> level).max(1), (size.1 >> level).max(1))
}

/// The guest target `r` names: its guest size, format and levels; `None`
/// for the scene's own and [`TargetRef::None`]. A table entry the game
/// does not make, a level past its count, or a target with no home here
/// is logged once by name and is `None` too (the stage that binds it draws
/// nothing).
pub fn guest_target(r: TargetRef) -> Option<GameTarget> {
    let made = |n: u8| {
        let t = game(n).copied();
        if t.is_none() {
            logging::error_once!(target: "native_render", "targets: game target {n:#x}, which the game's table never makes");
        }
        t
    };
    match r {
        TargetRef::None | TargetRef::SceneColour | TargetRef::SceneDepth | TargetRef::PreviousDisplay => None,
        TargetRef::Game(n) => made(n),
        TargetRef::GameLevel { target, level } => {
            let t = made(target)?;
            if level >= t.levels {
                logging::error_once!(target: "native_render", "targets: level {level} of game target {target:#x}, which has {}", t.levels);
                return None;
            }
            Some(t)
        }
        TargetRef::Slot(STATIC_SLOT) => made(9).map(|t| GameTarget { format: GameFormat::LinearArgb, ..t }),
        TargetRef::Slot(TARGET3_SLOT) => Some(GameTarget { index: 3, size: GUEST, format: GameFormat::LinearArgb, levels: 1 }),
        TargetRef::Slot(WEAPON_SCREEN_SLOT) => Some(GameTarget { index: 0x10, size: WEAPON_SCREEN_SIZE, format: GameFormat::Argb, levels: 1 }),
        TargetRef::Slot(g) => {
            logging::error_once!(target: "native_render", "targets: the slot target at {g:#x}, which has no home in the frame graph");
            None
        }
        TargetRef::Aux(n) => {
            logging::error_once!(target: "native_render", "targets: aux {n}, a frame target with no role in the frame graph");
            None
        }
    }
}

/// Where a game target's texture lives in [`Targets`]: a table entry
/// (all its levels) or a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Home {
    Entry(u8),
    Slot(u32),
}

/// The targets one draw of a frame uses, kept across frames at the same
/// scale. The display has one set and a capture makes its own.
pub struct Targets {
    scale: RenderScale,
    /// The whole factor of the guest's size the shadow map's target
    /// (entry 9 and the slot aliasing it) is at least made at: 1 for
    /// the Shadows row's Retail, [`crate::lighting::shadow_scale`] for
    /// High and Ultra.
    shadow_floor: u32,
    colour: Option<Target>,
    previous_colour: Option<Target>,
    scene: std::sync::Weak<frame_scene::FrameScene>,
    depth: Option<Target>,
    /// Each with the draw it was last used in ([`Self::end_draw`]).
    game: std::collections::HashMap<Home, (Target, u64)>,
    /// The depth a colour-only bind of a game target draws its stages
    /// with, by size.
    unbound_depth: std::collections::HashMap<(u32, u32), (Target, u64)>,
    /// Anti-Aliasing: Edge's pipelines and textures, made at its first use.
    smaa: Option<crate::smaa::Smaa>,
    /// The Glamour post layer, made at its first use.
    glamour: Option<crate::glamour::Glamour>,
    /// The cloud layer's noise, pipelines and this target set's history,
    /// made at its first use (docs/engine/native-render/post/clouds.md).
    clouds: Option<crate::clouds::Clouds>,
    /// The mist's pipelines, plans and views, made at its first use.
    mist: Option<crate::mist::Mists>,
    /// The weather's, the same.
    falling: Option<crate::falling::Falling>,
    /// Reflections: Full's colour and depth copies at the scene's size,
    /// made at its first use.
    reflection: Option<((u32, u32), gfx::external::ReflectionCopies)>,
    /// One-texel copies and the view uniform for a frame whose glass boost
    /// is on, or that has lake mirrors, without Reflections: Full
    /// ([`Self::glass_view`]).
    glass_view: Option<gfx::external::ReflectionCopies>,
    /// The lake mirrors' two colours and their depth keyed by the scene's
    /// size ([`Self::lake`], `super::lake`), made at the first use.
    lake: Option<((u32, u32), [Target; 2], Target)>,
    lake_used: u64,
    lake_history: super::lake::History,
    /// The 3D sky's far models' private colour and depth at the scene's
    /// size ([`Self::far_layer`]), made at the first use.
    far: Option<((u32, u32), Target, Target)>,
    far_used: u64,
    /// The live environment probes (`super::probe`): each game view's cube,
    /// its face's colour and depth, made at the first draw, and the faces'
    /// schedules. Shared with the other eye's set in a two-eye draw on a
    /// Halo 1 level ([`Self::share_probes`]).
    probes: std::sync::Arc<std::sync::Mutex<super::probe::ProbeSet>>,
    /// `probes` is another set's ([`Self::share_probes`]).
    probes_shared: bool,
    /// The one-texel copies and the uniform of the early rows
    /// (`super::reflections::plan_early`), made at the first use.
    early_view: Option<gfx::external::ReflectionCopies>,
    /// A stereo draw's two-layer scene colour and depth, kept with the
    /// left eye's targets ([`Self::stereo_layers`]).
    stereo: Option<(crate::stereo::single_pass::Layered, crate::stereo::single_pass::Layered)>,
    /// The two-layer copies of the targets a stereo run's stages peek, by
    /// target ([`Self::stereo_peek`]); kept and freed with `stereo`.
    stereo_peeks: Vec<(TargetRef, crate::stereo::single_pass::Layered)>,
    /// Draws ended on this set ([`Self::end_draw`]).
    tick: u64,
    /// The draw the reflection copies and the stereo layers were last used
    /// in, and the set as a whole.
    reflection_used: u64,
    stereo_used: u64,
    last_used: u64,
    /// The downsample a [`Targets::copy`] between targets of two sizes
    /// draws with, made at its first use.
    copies: crate::snapshot_gpu::Snapshots,
}

/// Whether `FrameOp::Copy` from a level of `from` (its size and format)
/// into one of `to` scales ([`Targets::copy`]): two colours of different
/// sizes. A texel copy of the smaller extent would keep only the top-left
/// corner of the larger: a pool's refraction (target `0x16`, 512 by 256
/// times the scale, from a 640 by 480 view) then showed the top-left of the
/// screen, magnified, where the pool's floor is. Depth, and copies between
/// equal sizes, stay texel copies.
pub(crate) fn copy_scales(from: ((u32, u32), wgpu::TextureFormat), to: ((u32, u32), wgpu::TextureFormat)) -> bool {
    from.0 != to.0 && !from.1.has_depth_aspect() && !to.1.has_depth_aspect()
}

/// Draws a size-bound target may go unused before it is freed: a minute at
/// 30 Hz. A target made again after that is cleared, as a new one is.
pub const IDLE_DRAWS: u64 = 1800;

/// One-texel colour and depth, never read (the view is written with no
/// march steps), no probe, and a view uniform of the march's size: the
/// march's group where nothing is copied ([`Targets::glass_view`],
/// [`Targets::early_view`]).
fn one_texel_copies(device: &wgpu::Device, label: &str) -> gfx::external::ReflectionCopies {
    let texture = |what: &str, format| {
        gfx::texture_memory::AUXILIARY.create(device, &wgpu::TextureDescriptor {
            label: Some(&format!("{label} {what}")),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
    };
    let colour_texture = texture("colour", COLOUR_FORMAT);
    let depth_texture = texture("depth", DEPTH_FORMAT);
    let colour = colour_texture.create_view(&Default::default());
    gfx::external::ReflectionCopies {
        mirrors: [colour.clone(), colour.clone()],
        probe: super::reflections::no_probe(device),
        colour,
        depth: depth_texture.create_view(&wgpu::TextureViewDescriptor { aspect: wgpu::TextureAspect::DepthOnly, ..Default::default() }),
        colour_texture,
        depth_texture,
        view: device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: shaders::psh::ssr::UNIFORM_SIZE as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        }),
    }
}

impl Targets {
    pub fn new(scale: RenderScale) -> Self {
        Self { scale, shadow_floor: 1, colour: None, previous_colour: None, scene: Default::default(), depth: None, game: Default::default(), unbound_depth: Default::default(), smaa: None, glamour: None, clouds: None, mist: None, falling: None, reflection: None, glass_view: None, lake: None, lake_used: 0, lake_history: Default::default(), far: None, far_used: 0, probes: Default::default(), probes_shared: false, early_view: None, stereo: None, stereo_peeks: Vec::new(), tick: 0, reflection_used: 0, stereo_used: 0, last_used: 0, copies: Default::default() }
    }

    /// The two display buffers at 0x00509354 alternate on a game present.
    /// Redrawing that same scene for display interpolation keeps both roles.
    pub(crate) fn begin_scene(&mut self, scene: &std::sync::Arc<frame_scene::FrameScene>) {
        let sealed = std::sync::Arc::downgrade(scene);
        if !self.scene.ptr_eq(&sealed) {
            std::mem::swap(&mut self.previous_colour, &mut self.colour);
            self.scene = sealed;
        }
    }

    /// A private capture draws into its own attachments. Only its read-only
    /// input comes from the display, even when capturing at another scale.
    pub(crate) fn capture_targets(&self, scene: &std::sync::Arc<frame_scene::FrameScene>, scale: RenderScale) -> Self {
        let previous_colour = self.scene.ptr_eq(&std::sync::Arc::downgrade(scene))
            .then(|| self.previous_colour.clone()).flatten();
        Self { previous_colour, ..Self::new(scale) }
    }

    pub fn scale(&self) -> RenderScale {
        self.scale
    }

    /// Moves to `scale`; the targets are made again at their next use.
    pub fn set_scale(&mut self, scale: RenderScale) {
        if scale != self.scale {
            // The post layers' pipelines, noise and tables do not depend on
            // the scale and each makes its own sized textures again when
            // the scene's size changes, so a scale that changes every draw
            // (the scope's lens, a dynamic resolution) does not remake
            // them. Everything keyed by the old size is dropped.
            let kept = Self {
                shadow_floor: self.shadow_floor,
                smaa: self.smaa.take(),
                glamour: self.glamour.take(),
                clouds: self.clouds.take(),
                mist: self.mist.take(),
                falling: self.falling.take(),
                glass_view: self.glass_view.take(),
                copies: std::mem::take(&mut self.copies),
                tick: self.tick,
                last_used: self.last_used,
                ..Self::new(scale)
            };
            *self = kept;
        }
    }

    /// Makes the shadow map's target at least `floor` times its guest size
    /// (at least 1); it is made again at its next use when this changes.
    pub fn set_shadow_floor(&mut self, floor: u32) {
        let floor = floor.max(1);
        if floor != self.shadow_floor {
            self.shadow_floor = floor;
            self.game.retain(|home, _| !matches!(home, Home::Entry(SHADOW_ENTRY) | Home::Slot(_)));
        }
    }

    /// The scene's size in texels.
    pub fn size(&self) -> (u32, u32) {
        self.scale.size(GUEST.0, GUEST.1)
    }

    /// The level-0 size in texels of a game target of guest size `guest`.
    pub fn game_size(&self, guest: (u32, u32)) -> (u32, u32) {
        self.scale.size(guest.0, guest.1)
    }

    /// The level-0 size in texels of `shape`: [`Self::game_size`], and for
    /// the shadow map no less than its floor. With no floor above 1 (the
    /// Shadows row's Retail and Off) the shadow map keeps the guest's size
    /// at every render scale, as the guest draws it
    /// (docs/engine/native-render/post/graphics-options.md, "Shadows").
    fn entry_size(&self, shape: &GameTarget) -> (u32, u32) {
        if shape.index == SHADOW_ENTRY && self.shadow_floor <= 1 {
            return shape.size;
        }
        let size = self.game_size(shape.size);
        let floor = (shape.size.0 * self.shadow_floor, shape.size.1 * self.shadow_floor);
        if shape.index == SHADOW_ENTRY && (size.0 < floor.0 || size.1 < floor.1) {
            RenderScale::from(self.shadow_floor).size(shape.size.0, shape.size.1)
        } else {
            size
        }
    }

    /// The target `r` names, made at its first use; `None` for
    /// [`TargetRef::None`].
    pub fn get(&mut self, device: &wgpu::Device, r: TargetRef) -> Option<Target> {
        let size = self.size();
        if !matches!(r, TargetRef::None | TargetRef::PreviousDisplay) {
            self.last_used = self.tick;
        }
        let tick = self.tick;
        match r {
            TargetRef::None => None,
            TargetRef::PreviousDisplay => self.previous_colour.clone(),
            TargetRef::SceneColour => Some(
                self.colour.get_or_insert_with(|| Target::allocate(&gfx::texture_memory::SCENE, device, "scene colour", size, COLOUR_FORMAT, 1)).clone(),
            ),
            TargetRef::SceneDepth => {
                Some(self.depth.get_or_insert_with(|| Target::allocate(&gfx::texture_memory::SCENE, device, "scene depth", size, DEPTH_FORMAT, 1)).clone())
            }
            TargetRef::Game(_) | TargetRef::GameLevel { .. } | TargetRef::Slot(_) | TargetRef::Aux(_) => {
                let shape = guest_target(r)?;
                let (home, level) = match r {
                    TargetRef::GameLevel { target, level } => (Home::Entry(target), u32::from(level)),
                    TargetRef::Slot(g) => (Home::Slot(g), 0),
                    _ => (Home::Entry(shape.index), 0),
                };
                let size = self.entry_size(&shape);
                let (t, used) = self.game.entry(home).or_insert_with(|| {
                    let label = match home {
                        Home::Entry(n) => format!("game target {n:#x}"),
                        Home::Slot(g) => format!("game slot {g:#x}"),
                    };
                    (shape.allocate(device, &label, size), tick)
                });
                *used = tick;
                Some(if level == 0 { t.clone() } else { t.at_level(level) })
            }
        }
    }

    /// Records `FrameOp::Copy` of `from` into `to`: texel for texel where
    /// the two are the same size ([`copy_scales`] false), else the whole of
    /// `from` filtered onto the whole of `to`, as the guest's colour copy
    /// `0x000352e0` downsamples the view into a smaller target (the
    /// refraction target `0x16`, 512 by 256 times the scale, which a pool's
    /// and the ocean's passes read at the screen position, 0 to 1:
    /// docs/engine/native-render/world/native-water-fog.md, "Pool
    /// surfaces (layer 15)").
    pub(crate) fn copy(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, from: &Target, to: &Target) {
        if copy_scales((from.size, from.format), (to.size, to.format)) {
            self.copies.into_target(&from.view, &to.view, to.format).record(device, encoder);
            return;
        }
        let size = wgpu::Extent3d {
            width: from.size.0.min(to.size.0),
            height: from.size.1.min(to.size.1),
            depth_or_array_layers: 1,
        };
        encoder.copy_texture_to_texture(from.image_copy(), to.image_copy(), size);
    }

    /// Records `FrameOp::CopyRegion`: the part `region` of `from` (normalized
    /// `[x, y, w, h]`) filtered onto the whole of `to`, as the weapon
    /// screen's fan (`0x0002afa0`) reads a window of the view into the 64 by
    /// 64 target `0x10` with a linear filter. A stereo run's two-layer
    /// colour gives its first eye's: the target has one layer.
    pub(crate) fn copy_region(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, from: &Target, to: &Target, region: [f32; 4]) {
        let source = if from.texture.depth_or_array_layers() > 1 {
            from.texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_mip_level: from.level,
                mip_level_count: Some(1),
                base_array_layer: 0,
                array_layer_count: Some(1),
                ..Default::default()
            })
        } else {
            from.view.clone()
        };
        self.copies.region(device, encoder, &source, &to.view, to.format, region);
    }

    /// The copies Reflections: Full marches (`shaders::psh::ssr`): the
    /// scene's colour and depth at the scene's size and formats, and the
    /// march's uniform, made at the first use and again when the scene's
    /// size changes.
    pub(crate) fn reflection(&mut self, device: &wgpu::Device) -> gfx::external::ReflectionCopies {
        let size = self.size();
        self.reflection_used = self.tick;
        self.last_used = self.tick;
        if let Some((at, copies)) = &self.reflection
            && *at == size
        {
            return copies.clone();
        }
        let texture = |label, format| {
            gfx::texture_memory::AUXILIARY.create(device, &wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size.0.max(1), height: size.1.max(1), depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                // COPY_SRC: a test and a capture read the copies back.
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let colour_texture = texture("reflection colour copy", COLOUR_FORMAT);
        let depth_texture = texture("reflection depth copy", DEPTH_FORMAT);
        let colour = colour_texture.create_view(&Default::default());
        let copies = gfx::external::ReflectionCopies {
            mirrors: [colour.clone(), colour.clone()],
            probe: super::reflections::no_probe(device),
            colour,
            depth: depth_texture.create_view(&wgpu::TextureViewDescriptor {
                aspect: wgpu::TextureAspect::DepthOnly,
                ..Default::default()
            }),
            colour_texture,
            depth_texture,
            view: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("reflection view"),
                size: shaders::psh::ssr::UNIFORM_SIZE as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
        };
        self.reflection = Some((size, copies.clone()));
        copies
    }

    /// Lake mirror `slot`'s colour (of [`shaders::psh::ssr::LAKES`]) and the
    /// mirrors' depth, in the scene's formats: what a lake's
    /// mirror draws into (`super::lake`). Made at the first use and again
    /// when the scene's size changes.
    pub(crate) fn lake(&mut self, device: &wgpu::Device, slot: usize, filtered: bool) -> (Target, Target) {
        let scene = self.size();
        let size = super::lake::target_size(scene, filtered);
        self.lake_used = self.tick;
        self.last_used = self.tick;
        let made = self.lake.as_ref().is_some_and(|(at, _, depth)| *at == scene && depth.size == size);
        if !made {
            let colours = [0, 1].map(|n| Target::new(device, &format!("lake mirror {n}"), size, COLOUR_FORMAT, 1));
            let depth = Target::new(device, "lake mirror depth", size, DEPTH_FORMAT, 1);
            self.lake_history = Default::default();
            self.lake = Some((scene, colours, depth));
        }
        let (_, colours, depth) = self.lake.as_ref().expect("lake mirrors made");
        (colours[slot.min(colours.len() - 1)].clone(), depth.clone())
    }

    pub(super) fn reuse_lake(&mut self, slot: usize, image: Option<super::lake::Image>) -> bool {
        self.lake_history.reuse(self.tick, slot, image)
    }

    /// The 3D sky's far models' own colour and depth at the scene's size
    /// (`super::sky_stage`'s far layer): the models draw here, hidden only by
    /// one another, and the sky composites the colour on the sky's own pixels
    /// (`crate::sky_far_layer`). Made at the first use and again when the
    /// scene's size changes.
    pub(crate) fn far_layer(&mut self, device: &wgpu::Device) -> (Target, Target) {
        let size = self.size();
        self.far_used = self.tick;
        self.last_used = self.tick;
        if !self.far.as_ref().is_some_and(|(at, _, _)| *at == size) {
            let colour = Target::new(device, "far layer", size, COLOUR_FORMAT, 1);
            let depth = Target::new(device, "far layer depth", size, DEPTH_FORMAT, 1);
            self.far = Some((size, colour, depth));
        }
        let (_, colour, depth) = self.far.as_ref().expect("far layer made");
        (colour.clone(), depth.clone())
    }

    /// The lake mirrors' colours as the layer-8 passes read them
    /// (`ReflectionCopies::mirrors`), when they belong to the current scene size.
    pub(crate) fn lake_views(&self) -> Option<[wgpu::TextureView; 2]> {
        let size = self.size();
        self.lake.as_ref().filter(|(at, _, _)| *at == size).map(|(_, colours, _)| [colours[0].view.clone(), colours[1].view.clone()])
    }

    /// The frame's probes for `sites` (`super::probe::Schedules::plan`):
    /// the faces each view's cube draws this frame. A frame with sites
    /// keeps the cubes alive ([`Self::end_draw`]).
    pub(crate) fn plan_probes(&mut self, sites: &[super::probe::Site], halo1: bool, cut: bool, draw: Option<u64>) -> Vec<super::probe::ProbePlan> {
        let mut set = self.probes.lock().unwrap_or_else(|e| e.into_inner());
        if !sites.is_empty() {
            self.last_used = self.tick;
        }
        set.schedules.plan(sites, halo1, cut, draw)
    }

    /// `plans`' probes as `render.stats` reads them
    /// (`super::probe::Schedules::stats`).
    pub(crate) fn probe_stats(&self, plans: &[super::probe::ProbePlan]) -> Vec<super::probe::ProbeStats> {
        let set = self.probes.lock().unwrap_or_else(|e| e.into_inner());
        let mut stats = set.schedules.stats(plans);
        for row in &mut stats {
            if let Some((_, cube, _)) = set.cubes.iter().find(|(v, _, _)| *v == row.view) {
                row.objects = cube.objects;
                row.stage_draws = cube.stage_draws.clone();
            }
        }
        stats
    }

    /// `f` of game view `view`'s probe (`super::probe`): its cube and the
    /// face's colour and depth, made at the first use (a new cube's first
    /// plan draws all its faces).
    pub(crate) fn with_probe<R>(&mut self, device: &wgpu::Device, view: u8, f: impl FnOnce(&mut super::probe::ProbeTargets) -> R) -> R {
        self.last_used = self.tick;
        let tick = self.tick;
        let mut set = self.probes.lock().unwrap_or_else(|e| e.into_inner());
        let n = match set.cubes.iter().position(|(v, _, _)| *v == view) {
            Some(n) => n,
            None => {
                set.cubes.push((view, super::probe::ProbeTargets::new(device), tick));
                set.cubes.len() - 1
            }
        };
        let (_, probe, used) = &mut set.cubes[n];
        *used = tick;
        f(probe)
    }

    /// Game view `view`'s probe cube as a marked pass reads it
    /// (`ReflectionCopies::probe`), when it is made.
    pub(crate) fn probe_view(&self, view: u8) -> Option<wgpu::TextureView> {
        let set = self.probes.lock().unwrap_or_else(|e| e.into_inner());
        set.cubes.iter().find(|(v, _, _)| *v == view).map(|(_, p, _)| p.view.clone())
    }

    /// Game view `view`'s probe cube texture, when it is made: what
    /// `render.reflection_probe` reads back (`crate::target_tap`).
    pub(crate) fn probe_texture(&self, view: u8) -> Option<wgpu::Texture> {
        let set = self.probes.lock().unwrap_or_else(|e| e.into_inner());
        set.cubes.iter().find(|(v, _, _)| *v == view).map(|(_, p, _)| p.cube.clone())
    }

    /// This set's probes become `from`'s (`shared`), or its own again: a
    /// two-eye draw on a Halo 1 level shares the first eye's cubes and
    /// schedules with the second eye's walk and a scope's ring, so both
    /// eyes read one cube that only the first draws
    /// (docs/engine/native-render/h1-live-reflections.md, decision 8).
    pub(crate) fn share_probes(&mut self, from: &Targets, shared: bool) {
        let same = std::sync::Arc::ptr_eq(&self.probes, &from.probes);
        if shared && !same {
            self.probes = from.probes.clone();
        } else if !shared && same {
            self.probes = Default::default();
        }
        self.probes_shared = shared;
    }

    /// What a frame with Glamour on and Reflections below Full binds in the
    /// march's group: one-texel colour and depth, never read (the view is
    /// written with no march steps), and the view uniform the copy stage
    /// fills for the glass boost ([`super::reflections`]).
    pub(crate) fn glass_view(&mut self, device: &wgpu::Device) -> gfx::external::ReflectionCopies {
        self.glass_view.get_or_insert_with(|| one_texel_copies(device, "glass view")).clone()
    }

    /// The early rows of a Halo 1 level's views
    /// (`super::reflections::plan_early`): one-texel colour and depth and a
    /// view uniform of their own, apart from the late rows the copy stage
    /// writes, so a pass drawn before the copy reads rows no later stage
    /// has written over.
    pub(crate) fn early_view(&mut self, device: &wgpu::Device) -> gfx::external::ReflectionCopies {
        self.early_view.get_or_insert_with(|| one_texel_copies(device, "reflection early view")).clone()
    }

    /// The two-layer scene colour and depth a stereo draw's multiview run
    /// draws both eyes on (`super::stereo_run`, layer `n` eye `n`), at the
    /// scene's size and formats: made at the first use and again when the
    /// size changes.
    pub(crate) fn stereo_layers(
        &mut self,
        device: &wgpu::Device,
    ) -> (crate::stereo::single_pass::Layered, crate::stereo::single_pass::Layered) {
        use crate::stereo::single_pass::Layered;
        let size = self.size();
        self.stereo_used = self.tick;
        self.last_used = self.tick;
        if let Some(layers) = self.stereo.as_ref().filter(|(colour, _)| colour.size == size) {
            return layers.clone();
        }
        let made = (
            Layered::new(device, "stereo scene colour", size, COLOUR_FORMAT),
            Layered::new(device, "stereo scene depth", size, DEPTH_FORMAT),
        );
        self.stereo = Some(made.clone());
        made
    }

    /// The two-layer copy of target `r` (`size`, `format`) a stereo run's
    /// peeking stages sample both eyes' picture of at once
    /// (`super::stereo_run`, layer `n` eye `n`): made at the first use and
    /// again when the target's size or format changes.
    pub(crate) fn stereo_peek(
        &mut self,
        device: &wgpu::Device,
        r: TargetRef,
        size: (u32, u32),
        format: wgpu::TextureFormat,
    ) -> crate::stereo::single_pass::Layered {
        self.stereo_used = self.tick;
        self.last_used = self.tick;
        if let Some((_, l)) = self.stereo_peeks.iter().find(|(held, l)| *held == r && l.size == size && l.format == format) {
            return l.clone();
        }
        self.stereo_peeks.retain(|(held, _)| *held != r);
        let made = crate::stereo::single_pass::Layered::new(device, "stereo peek", size, format);
        self.stereo_peeks.push((r, made.clone()));
        made
    }

    /// The Glamour post layer, made at its first use.
    pub(crate) fn glamour(&mut self, device: &wgpu::Device) -> &mut crate::glamour::Glamour {
        self.glamour.get_or_insert_with(|| crate::glamour::Glamour::new(device))
    }

    /// The cloud layer, made at its first use.
    pub(crate) fn clouds(&mut self, device: &wgpu::Device) -> &mut crate::clouds::Clouds {
        self.clouds.get_or_insert_with(|| Self::new_clouds(device))
    }

    /// They shade the level where its sun has a shadow map to say what it
    /// reaches.
    fn new_clouds(device: &wgpu::Device) -> crate::clouds::Clouds {
        crate::clouds::Clouds::new(device).casting(crate::sun_world::cascades_live)
    }

    /// The mist and the cloud layer, whose shape noise tears it.
    pub(crate) fn mist(&mut self, device: &wgpu::Device) -> (&mut crate::mist::Mists, &mut crate::clouds::Clouds) {
        (
            self.mist.get_or_insert_with(|| crate::mist::Mists::new(device)),
            self.clouds.get_or_insert_with(|| Self::new_clouds(device)),
        )
    }

    /// The weather, and the mist it is seen through.
    pub(crate) fn falling(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> (&mut crate::falling::Falling, Option<&crate::mist::Mists>) {
        (self.falling.get_or_insert_with(|| crate::falling::Falling::new(device, queue)), self.mist.as_ref())
    }

    /// The Edge anti-aliasing stage, made at its first use.
    pub(crate) fn smaa(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> &mut crate::smaa::Smaa {
        self.smaa.get_or_insert_with(|| crate::smaa::Smaa::new(device, queue))
    }

    /// The depth for a colour-only bind of `size` texels: the scene's
    /// at the scene's size, else one of that size.
    pub fn unbound_depth(&mut self, device: &wgpu::Device, size: (u32, u32)) -> Target {
        if size == self.size() {
            return self.get(device, TargetRef::SceneDepth).expect("scene depth");
        }
        let tick = self.tick;
        let (t, used) = self.unbound_depth.entry(size).or_insert_with(|| (Target::new(device, "unbound depth", size, DEPTH_FORMAT, 1), tick));
        *used = tick;
        t.clone()
    }

    /// Ends one draw on this set: frees what no draw has used for
    /// [`IDLE_DRAWS`] draws, so a size the draws left behind does not stay.
    pub(crate) fn end_draw(&mut self) {
        self.tick += 1;
        let now = self.tick;
        let live = |used: u64| now - used <= IDLE_DRAWS;
        self.game.retain(|_, (_, used)| live(*used));
        self.unbound_depth.retain(|_, (_, used)| live(*used));
        if !live(self.reflection_used) {
            self.reflection = None;
        }
        if !live(self.lake_used) {
            self.lake = None;
        }
        if !live(self.far_used) {
            self.far = None;
        }
        {
            let mut set = self.probes.lock().unwrap_or_else(|e| e.into_inner());
            let set = &mut *set;
            let schedules = &mut set.schedules;
            set.cubes.retain(|(view, _, used)| {
                let keep = now.saturating_sub(*used) <= IDLE_DRAWS;
                if !keep {
                    schedules.drop_view(*view);
                }
                keep
            });
        }
        if !live(self.stereo_used) {
            self.stereo = None;
            self.stereo_peeks.clear();
        }
    }

    /// Draws since this set's targets were last asked for.
    pub(crate) fn idle_draws(&self) -> u64 {
        self.tick - self.last_used
    }

    /// Adds this set's live textures to `out`, by kind: `scene` (colour,
    /// previous colour, depth), `game`, `unbound_depth`, `reflection`
    /// (and the glass view), `stereo`, `clouds`, `mist` and `weather`.
    pub(crate) fn add_stats(&self, out: &mut std::collections::BTreeMap<&'static str, crate::target_stats::Kind>) {
        use crate::target_stats::{Kind, texture_bytes};
        let mut add = |kind: &'static str, bytes: u64| {
            let k: &mut Kind = out.entry(kind).or_default();
            k.count += 1;
            k.bytes += bytes;
        };
        for t in [&self.colour, &self.previous_colour, &self.depth].into_iter().flatten() {
            add("scene", texture_bytes(t.format, t.size, t.texture.mip_level_count(), 1));
        }
        for (t, _) in self.game.values() {
            add("game", texture_bytes(t.format, t.size, t.texture.mip_level_count(), 1));
        }
        for (t, _) in self.unbound_depth.values() {
            add("unbound_depth", texture_bytes(t.format, t.size, 1, 1));
        }
        if let Some((size, _)) = &self.reflection {
            add("reflection", texture_bytes(COLOUR_FORMAT, *size, 1, 1) + texture_bytes(DEPTH_FORMAT, *size, 1, 1));
        }
        if let Some((colour, depth)) = &self.stereo {
            add("stereo", texture_bytes(colour.format, colour.size, 1, 2) + texture_bytes(depth.format, depth.size, 1, 2));
        }
        if let Some(clouds) = &self.clouds {
            add("clouds", clouds.bytes());
        }
        if let Some(mist) = &self.mist {
            add("mist", mist.bytes());
        }
        if let Some(falling) = &self.falling {
            add("weather", falling.bytes());
        }
        // A set shared from another eye's is counted there.
        if !self.probes_shared {
            for (_, probe, _) in &self.probes.lock().unwrap_or_else(|e| e.into_inner()).cubes {
                add("probe", probe.bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Colours of two sizes scale; equal sizes, and depth, copy texel for
    /// texel.
    #[test]
    fn only_a_colour_into_another_size_scales() {
        let refraction = game(0x16).unwrap().size;
        assert!(copy_scales(((640, 480), COLOUR_FORMAT), (refraction, COLOUR_FORMAT)), "the view into the refraction target");
        assert!(copy_scales(((1280, 960), COLOUR_FORMAT), ((1024, 512), COLOUR_FORMAT)), "at scale 2");
        assert!(!copy_scales(((640, 480), COLOUR_FORMAT), ((640, 480), COLOUR_FORMAT)), "the texture camera's 0x12 at its size");
        assert!(!copy_scales(((640, 480), DEPTH_FORMAT), ((320, 240), DEPTH_FORMAT)), "depth");
        assert!(!copy_scales(((640, 480), COLOUR_FORMAT), ((320, 240), GAME_DEPTH_FORMAT)), "into depth");
    }

    /// The pool's refraction reads the copy at the fragment's own screen
    /// position: `water_pool`'s vertex program writes `oT2` as
    /// `((x/w + 1) / 2, (1 - y/w) / 2)` (`c[21]` the upload's
    /// `(1, -1, -1, .5)`), 0 to 1 over the whole view. The copy into target
    /// `0x16` (1024 by 512 at scale 2) is the whole view downsampled, so a
    /// fragment in each quarter of the screen reads that quarter's colour.
    /// A texel copy of the smaller extent kept the view's top-left 1024 by
    /// 512: the bottom-left quarter of a pool read the top-left, which put
    /// the courtyard's stone blocks at the pool's near edge.
    #[test]
    fn the_refraction_copy_is_the_whole_view_at_the_pools_screen_position() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let (w, h) = (1280u32, 960u32);
        let from = Target::new(&ctx.device, "scene colour", (w, h), COLOUR_FORMAT, 1);
        let to = Target::new(&ctx.device, "game target 0x16", (1024, 512), COLOUR_FORMAT, 1);
        let quarter = |x: u32, y: u32| -> [u8; 4] {
            match (x * 2 / w, y * 2 / h) {
                (0, 0) => [255, 0, 0, 255],
                (1, 0) => [0, 255, 0, 255],
                (0, _) => [0, 0, 255, 255],
                _ => [255, 255, 0, 255],
            }
        };
        let texels: Vec<u8> = (0..h).flat_map(|y| (0..w).flat_map(move |x| quarter(x, y))).collect();
        ctx.queue.write_texture(
            from.image_copy(),
            &texels,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let targets = Targets::new(RenderScale::from(2));
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        targets.copy(&ctx.device, &mut encoder, &from, &to);
        ctx.queue.submit([encoder.finish()]);
        let read = gfx::readback::read_texture(&ctx, &to.texture, wgpu::TextureAspect::All, 4, to.size);
        for (x, y) in [(-0.5f32, 0.5f32), (0.5, 0.5), (-0.5, -0.5), (0.5, -0.5)] {
            // The pool's oT2 for a fragment at clip (x, y) with w 1.
            let (u, v) = ((x + 1.0) / 2.0, (1.0 - y) / 2.0);
            let (tx, ty) = ((u * to.size.0 as f32) as u32, (v * to.size.1 as f32) as u32);
            let at = ((ty * to.size.0 + tx) * 4) as usize;
            let own = quarter((u * w as f32) as u32, (v * h as f32) as u32);
            assert_eq!(read[at..at + 4], own, "clip ({x}, {y}) reads its own quarter");
        }
    }

    #[test]
    fn the_scene_is_the_guest_frame_at_the_scale() {
        assert_eq!(Targets::new(RenderScale::ONE).size(), GUEST);
        assert_eq!(Targets::new(RenderScale::from(3)).size(), (1920, 1440));
        let wide = RenderScale::for_output(2560, 1440).unwrap();
        assert_eq!(Targets::new(wide).size(), (2560, 1440));
    }

    #[test]
    fn the_table_is_what_the_boot_makes() {
        let made: Vec<u8> = (0..0x20).filter(|&n| game(n).is_some()).collect();
        assert_eq!(made, [1, 5, 6, 7, 8, 9, 0xa, 0xb, 0xc, 0xd, 0xf, 0x12, 0x13, 0x15, 0x16, 0x17, 0x19, 0x1a, 0x1b]);
        let shadow = game(9).unwrap();
        assert_eq!((shadow.size, shadow.format.d3d()), ((512, 512), 0x2e));
        assert_eq!(shadow.format.native(), wgpu::TextureFormat::Depth32FloatStencil8, "the freeze reads float depth");
        let gel = game(0xd).unwrap();
        assert_eq!((gel.size, gel.format.d3d(), gel.levels), ((256, 256), 0x06, 3));
        assert_eq!(game(0xa).unwrap().size, (128, 128));
        assert_eq!(game(0x15).unwrap().size, (512, 256));
        assert_eq!(game(0x16).unwrap().size, (512, 256));
        assert_eq!(game(7).unwrap().format.d3d(), 0x12);
        for t in &GAME {
            assert!(!t.format.is_depth() || t.index == 9, "only entry 9 is depth");
            assert_eq!(t.format.native(), if t.index == 9 { GAME_DEPTH_FORMAT } else { COLOUR_FORMAT });
        }
    }

    #[test]
    fn the_shadow_map_is_at_least_its_floor_times_the_guest_size() {
        let nine = *game(9).unwrap();
        let mut t = Targets::new(RenderScale::ONE);
        assert_eq!(t.entry_size(&nine), (512, 512), "retail: the guest's size");
        t.set_shadow_floor(2);
        assert_eq!(t.entry_size(&nine), (1024, 1024), "High at 1x: a 1024 map");
        assert_eq!(t.entry_size(game(7).unwrap()), (160, 120), "no other target follows the floor");
        t.set_scale(RenderScale::from(4));
        assert_eq!(t.entry_size(&nine), (2048, 2048), "at 4x the scale is already past the floor");
        t.set_scale(RenderScale::from(2));
        assert_eq!(t.entry_size(&nine), (1024, 1024));
        t.set_shadow_floor(1);
        assert_eq!(t.entry_size(&nine), (512, 512), "Retail and Off keep the guest's size at 2x");
        t.set_scale(RenderScale::from(4));
        assert_eq!(t.entry_size(&nine), (512, 512), "and at 4x");
        assert_eq!(t.entry_size(game(7).unwrap()), (640, 480), "other targets follow the scale");
        t.set_scale(RenderScale::from(2));
        let wide = RenderScale::for_output(2560, 1440).unwrap();
        t.set_scale(wide);
        t.set_shadow_floor(6);
        assert_eq!(t.entry_size(&nine), (3072, 3072), "a floor above one axis lifts both");
        t.set_shadow_floor(0);
        assert_eq!(t.shadow_floor, 1, "a floor is at least 1");
    }

    #[test]
    fn a_ref_names_its_entry_level_or_slot() {
        assert_eq!(guest_target(TargetRef::SceneColour), None);
        assert_eq!(guest_target(TargetRef::None), None);
        assert_eq!(guest_target(TargetRef::Game(10)).unwrap().size, (128, 128));
        assert_eq!(guest_target(TargetRef::GameLevel { target: 0xd, level: 2 }).unwrap().index, 0xd);
        let colour = guest_target(TargetRef::Slot(STATIC_SLOT)).unwrap();
        assert_eq!((colour.size, colour.format), ((512, 512), GameFormat::LinearArgb), "index 9's colour is entry 9's memory");
    }

    #[test]
    fn an_unmade_entry_is_none() {
        assert_eq!(guest_target(TargetRef::Game(0x14)), None);
    }

    #[test]
    fn a_level_past_the_count_is_none() {
        assert_eq!(guest_target(TargetRef::GameLevel { target: 0xd, level: 3 }), None);
    }

    #[test]
    fn another_slot_is_none() {
        assert_eq!(guest_target(TargetRef::Slot(0x0050_9380)), None);
    }

    #[test]
    fn the_weapon_screen_slot_is_its_64_square_texture() {
        let t = guest_target(TargetRef::Slot(WEAPON_SCREEN_SLOT)).unwrap();
        assert_eq!((t.index, t.size, t.format, t.levels), (0x10, (64, 64), GameFormat::Argb, 1));
    }

    #[test]
    fn target_3_is_the_views_size() {
        let t = guest_target(TargetRef::Slot(TARGET3_SLOT)).unwrap();
        assert_eq!((t.size, t.format, t.levels), (GUEST, GameFormat::LinearArgb, 1));
    }

    #[test]
    fn game_targets_take_the_scale() {
        let three = Targets::new(RenderScale::from(3));
        assert_eq!(three.game_size(game(9).unwrap().size), (1536, 1536));
        assert_eq!(three.game_size(game(7).unwrap().size), (480, 360));
        let wide = Targets::new(RenderScale::for_output(2560, 1440).unwrap());
        assert_eq!(wide.game_size(game(5).unwrap().size), (1280, 720));
        assert_eq!(level_size(three.game_size(game(0xd).unwrap().size), 2), (192, 192));
        assert_eq!(level_size((3, 1), 2), (1, 1));
    }

    /// Skips without an adapter.
    fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
        let ctx = gfx::GfxContext::headless().ok()?;
        Some((ctx.device.clone(), ctx.queue.clone()))
    }

    fn live(t: &Targets) -> (u64, u64) {
        let mut table = crate::target_stats::Table::new();
        t.add_stats(&mut table);
        table.values().fold((0, 0), |(n, b), k| (n + k.count, b + k.bytes))
    }

    /// A scale that changes every draw (the scope's lens, dynamic
    /// resolution) leaves only the current scale's targets alive.
    #[test]
    fn a_scale_that_changes_every_draw_keeps_the_target_count_bounded() {
        let Some((device, _queue)) = device() else {
            eprintln!("no wgpu adapter; skipping");
            return;
        };
        let mut t = Targets::new(RenderScale::ONE);
        let mut most = (0, 0);
        for draw in 0..40u32 {
            t.set_scale(RenderScale::from(1 + draw % 4));
            t.get(&device, TargetRef::SceneColour);
            t.get(&device, TargetRef::SceneDepth);
            t.get(&device, TargetRef::Game(7));
            t.get(&device, TargetRef::Game(9));
            t.unbound_depth(&device, (100 + draw, 100));
            t.end_draw();
            let now = live(&t);
            most = (now.0.max(most.0), now.1.max(most.1));
        }
        assert!(most.0 <= 5, "one scale's targets at a time, got {most:?}");
        let seven = RenderScale::from(7);
        t.set_scale(seven);
        assert_eq!(live(&t), (0, 0), "a new scale holds nothing until its first use");
    }

    /// A target no draw uses for [`IDLE_DRAWS`] draws is freed; one in use stays.
    #[test]
    fn an_idle_target_is_freed_and_a_used_one_stays() {
        let Some((device, _queue)) = device() else {
            eprintln!("no wgpu adapter; skipping");
            return;
        };
        let mut t = Targets::new(RenderScale::ONE);
        t.get(&device, TargetRef::Game(7));
        t.get(&device, TargetRef::Game(9));
        t.unbound_depth(&device, (10, 10));
        for _ in 0..IDLE_DRAWS + 1 {
            t.get(&device, TargetRef::Game(7));
            t.end_draw();
        }
        assert_eq!(t.game.len(), 1, "only the used entry is left");
        assert!(t.game.contains_key(&Home::Entry(7)));
        assert!(t.unbound_depth.is_empty());
    }
}
