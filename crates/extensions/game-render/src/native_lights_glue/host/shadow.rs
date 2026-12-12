//! A selected projected light's dynamic shadow (docs/engine/native-render/lighting/native-lights.md,
//! "Dynamic shadows from a light"): its caster and receiver groups, and
//! the steps its passes draw them in, as retail's `0x00031170` does with
//! the shadow byte kept.
//!
//! - **The groups** (`0x00031660`, `engine::render::light_gather::
//!   geometry`). The light's visibility marks every row it meets lit
//!   (`0x1000`, list 1) and casting (`0x2000`, list 2). Definition bit 16
//!   takes the structure (clusters and placements) out of the casters,
//!   bit 17 the objects; bits 11 to 13 set the owner's own bits
//!   (`geometry::owner_flags`), and every object's when the light has no
//!   owner. A row is the parts its sphere test meets, as layers 12 and 13
//!   take them ([`super::parts`]).
//! - **Implementations** (`0x00015d70`): none for a material whose
//!   template has no pass in the layer; layer 10 by `0x00030cd0`
//!   (`native_render::shadows::generation`: 2 for structure, 1 for an
//!   object's depth), layer 11 by `0x00030d10`
//!   (`native_render::shadows::application`), layer 14 implementation 0.
//! - **The steps.** Target 9's depth cleared to 1 and stencil 0, the
//!   casters drawn into it through the shadow block (`c[40..48]`) in the
//!   map's viewport ([`caster_view`]), the map frozen as its D24 bits
//!   ([`Freeze`]); layer 11 on the view's target sampling it, layer 14 on
//!   target 1, then layers 12 and 13 with the shadowed constants.
//! - **No casters**: the passes drop the shadow byte (`0x0003119b`, the
//!   caster list's layer-10 bit), so the light draws unshadowed.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use frame_scene::InstanceKey;
use gfx::external::{ExternalAttachments, ExternalEncoded};
use native_render::lights::LightConstants;
use native_render::program::ViewInputs;
use native_render::shadow_gpu::{MapKind, SampledMap};
use native_render::shadow_look::{CASTER_LAYER, OPACITY_LAYER, PROJECTION_DWORDS, RECEIVER_LAYER};
use native_render::stage::{Stage, StageWork};
use native_render::world::WorldDraw;

use super::super::LitMaterial;

/// Target 9's guest size, the shadow map's table entry
/// (`native_render::frame_graph::targets::game(9)`).
pub(crate) const TARGET_9: (u32, u32) = (512, 512);

/// Target 9's clear at layer 10's begin: depth 1, stencil 0.
pub(crate) const MAP_CLEAR: gfx::Clear = gfx::Clear {
    color: None,
    depth: Some(1.0),
    stencil: Some(0),
    color_mask: None,
};

/// Definition bit 16: the structure does not cast.
pub(crate) const STRUCTURE_NO_CAST: u32 = 0x1_0000;
/// Definition bit 17: the objects do not cast.
pub(crate) const OBJECTS_NO_CAST: u32 = 0x2_0000;
/// Definition bits 11 to 13: the owner's own bits.
pub(crate) const OWNER_BITS: u32 = 0x3800;
/// The visibility rows' bits: lit (list 1) and casting (list 2).
const LIT: u16 = 0x1000;
const CASTS: u16 = 0x2000;

/// What one row of the light's visibility is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Membership {
    /// List 1: layers 11, 14, 12 and 13.
    pub lit: bool,
    /// List 2: layer 10.
    pub casts: bool,
}

impl Membership {
    fn of(bits: u16) -> Self {
        Self {
            lit: bits & LIT != 0,
            casts: bits & CASTS != 0,
        }
    }
}

/// A structure row's lists under the definition's flags.
pub(crate) fn structure_membership(definition_flags: u32) -> Membership {
    let mut bits = LIT | CASTS;
    if definition_flags & STRUCTURE_NO_CAST != 0 {
        bits = (bits & !CASTS) | LIT;
    }
    Membership::of(bits)
}

/// An object row's lists under the definition's flags; `owner` when the
/// object is the light's owner or the light has none (`0x00031660`'s
/// match).
pub(crate) fn object_membership(definition_flags: u32, owner: bool) -> Membership {
    let mut bits = LIT | CASTS;
    if definition_flags & OBJECTS_NO_CAST != 0 {
        bits = (bits & !CASTS) | LIT;
    }
    if definition_flags & OWNER_BITS != 0 && owner {
        bits = engine::render::light_gather::geometry::owner_flags(bits, definition_flags);
    }
    Membership::of(bits)
}

/// Whether `key` takes the owner's bits: it is the owner, or the light
/// has none.
pub(crate) fn owner_match(owner: Option<InstanceKey>, key: InstanceKey) -> bool {
    owner.is_none_or(|o| o == key)
}

/// An object part as the groups read it: whether it takes the owner's
/// bits, its shader's light layers and its integer input 4; `None` for a
/// shader the model parts do not hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ObjectRow {
    pub owner: bool,
    pub material: Option<(u32, u16)>,
}

/// One shadow layer's parts: the structure's as `(implementation, part)`,
/// the objects' as `(implementation, index into the object rows)`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LayerParts {
    pub world: Vec<(usize, WorldDraw)>,
    pub objects: Vec<(usize, usize)>,
}

impl LayerParts {
    pub fn is_empty(&self) -> bool {
        self.world.is_empty() && self.objects.is_empty()
    }
}

/// A shadowed light's layers 10, 11 and 14, by the groups and choosers.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ShadowParts {
    pub casters: LayerParts,
    pub receivers: LayerParts,
    pub opacity: LayerParts,
}

/// The implementation of `layer` for a material with `layers` (bit `n`
/// for a layer with passes) and integer input 4 `int4`, for a structure
/// part or an object's (`object`); `None` for no entry.
pub(crate) fn implementation(
    c: &LightConstants,
    layer: usize,
    layers: u32,
    int4: u16,
    object: bool,
) -> Option<usize> {
    if layers & (1 << layer) == 0 {
        return None;
    }
    let bit_5 = c.definition_flags as u8 & engine::light_passes::DEFINITION_BIT_5 != 0;
    match layer {
        CASTER_LAYER => native_render::shadows::generation(c.flags, object, false),
        RECEIVER_LAYER => native_render::shadows::application(c.flags, bit_5, int4 != 0, false),
        OPACITY_LAYER => Some(0),
        _ => None,
    }
}

/// The parts `c`'s light draws in its shadow layers: `met`, the structure
/// parts its sphere meets in the world's order, with their `materials`;
/// `objects`, the open view's object parts it meets.
pub(crate) fn parts(
    c: &LightConstants,
    met: &[WorldDraw],
    materials: &HashMap<u16, LitMaterial>,
    objects: &[ObjectRow],
) -> ShadowParts {
    let mut out = ShadowParts::default();
    let structure = structure_membership(c.definition_flags);
    let layers = [
        (CASTER_LAYER, structure.casts),
        (RECEIVER_LAYER, structure.lit),
        (OPACITY_LAYER, structure.lit),
    ];
    for (layer, member) in layers {
        if !member {
            continue;
        }
        let into = out.layer(layer);
        for d in met {
            let Some(m) = materials.get(&d.material) else {
                continue;
            };
            if let Some(imp) = implementation(c, layer, m.layers, m.instance.ints[4] as u16, false)
            {
                into.world.push((imp, *d));
            }
        }
    }
    for layer in [CASTER_LAYER, RECEIVER_LAYER, OPACITY_LAYER] {
        for (k, row) in objects.iter().enumerate() {
            let Some((layers, int4)) = row.material else {
                continue;
            };
            let member = object_membership(c.definition_flags, row.owner);
            let wanted = if layer == CASTER_LAYER {
                member.casts
            } else {
                member.lit
            };
            if !wanted {
                continue;
            }
            if let Some(imp) = implementation(c, layer, layers, int4, true) {
                out.layer(layer).objects.push((imp, k));
            }
        }
    }
    out
}

impl ShadowParts {
    fn layer(&mut self, layer: usize) -> &mut LayerParts {
        match layer {
            CASTER_LAYER => &mut self.casters,
            RECEIVER_LAYER => &mut self.receivers,
            _ => &mut self.opacity,
        }
    }
}

/// The light's shadow block and its map's size in target 9's texels
/// (`0x00048ee0`, `frame_scene::LightProjection`). The view step requires
/// the block of a light it shadows; a block it lacks or a size outside
/// target 9 is the light's gap (`Err`, the reason), not drawn.
pub(crate) fn projection(light: &frame_scene::Light) -> Result<([u32; PROJECTION_DWORDS], (u32, u32)), &'static str> {
    let p = light
        .candidate
        .as_ref()
        .and_then(|c| c.constants.as_ref())
        .and_then(|v| v.projection.as_ref())
        .ok_or("a shadowed light without its shadow projection")?;
    let rows = std::array::from_fn(|n| p.rows[n / 4][n % 4]);
    let size = map_size(p.size).ok_or("a light's shadow map outside target 9")?;
    Ok((rows, size))
}

/// The tile of a cone the renderer shadows: the flashlight's is larger
/// than an ordinary cone's (`native_render::cone_shadows::tile_edge`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tile {
    Cone,
    Flashlight,
}

impl Tile {
    /// The tile of `light`, a cone the renderer shadows.
    pub(crate) fn of(light: &frame_scene::Light) -> Self {
        if native_render::light_choice::own(light) { Self::Flashlight } else { Self::Cone }
    }

    /// The map's size in target 9's guest texels: `guest` (the guest's
    /// shadow block) for a light with no tile or a frame with no tile
    /// edges, else the square of the frame's tile edge in target 9 `t`
    /// ([`native_render::cone_shadows::tile_map`]).
    pub(crate) fn map(tile: Option<Self>, t: &ExternalAttachments, guest: (u32, u32)) -> (u32, u32) {
        let edge = match tile {
            None => 0,
            Some(Self::Cone) => t.tile_edges[0],
            Some(Self::Flashlight) => t.tile_edges[1],
        };
        native_render::cone_shadows::tile_map(edge, t.size.0, guest)
    }
}

/// A stage's work that draws nothing: what a gap leaves.
fn empty_work() -> StageWork {
    StageWork::Encoded(ExternalEncoded { ranges: 0, draws: 0, passes: 0, commands: Box::new(|_: &mut wgpu::CommandEncoder| {}) })
}

/// A shadow map's size when it fits target 9.
pub(crate) fn map_size([w, h]: [i32; 2]) -> Option<(u32, u32)> {
    let (w, h) = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
    (w > 0 && h > 0 && w <= TARGET_9.0 && h <= TARGET_9.1).then_some((w, h))
}

/// The view a caster run draws with on target 9: the map's viewport
/// `(0, 0, w, h)` of the target's guest texels, as layer 10's target set
/// leaves it, and no W clip. Its other constants are the frame's; the
/// casters' position comes from the shadow block.
pub(crate) fn caster_view(request: &ViewInputs, (w, h): (u32, u32)) -> ViewInputs {
    let mut v = *request;
    v.guest_size = TARGET_9;
    // The game view's `c[10]`, `c[11]` for the map's viewport
    // (`program::viewport_constants`): the depth scale and the half pixel
    // too. Layer 10 uploads no view constants of its own (`0x00031170`
    // calls neither `0x00012fa0` nor the constant uploads), so retail's
    // are the view's.
    let rect = [0, 0, h as i16, w as i16];
    let [_, _, c10, c11] = native_render::program::viewport_constants(rect);
    v.constants[10] = c10;
    v.constants[11] = c11;
    v.w_clip = None;
    v
}

/// The texels a map of `map` guest texels covers on target 9 at `texels`;
/// `None` when it does not fit.
pub(crate) fn frozen_size(map: (u32, u32), texels: (u32, u32)) -> Option<(u32, u32)> {
    let (w, h) = map;
    if w == 0 || h == 0 || w > TARGET_9.0 || h > TARGET_9.1 {
        return None;
    }
    let [_, _, sw, sh] = gfx::raster::RenderScale::between(TARGET_9, texels)?.rect(0, 0, w, h);
    (sw != 0 && sh != 0 && sw <= texels.0 && sh <= texels.1).then_some((sw, sh))
}

/// The map a light's caster run left, frozen before its receivers record.
#[derive(Clone, Default)]
pub(crate) struct Frozen(Arc<Mutex<Option<SampledMap>>>);

impl Frozen {
    fn put(&self, map: SampledMap) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(map);
    }

    /// The map last frozen.
    pub(crate) fn get(&self) -> Option<SampledMap> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// The depth-bits pass of `device`, made once per device.
fn depth_bits(device: &wgpu::Device) -> Arc<gfx::depth_bits::DepthBits> {
    type Bits = Vec<(wgpu::Device, Arc<gfx::depth_bits::DepthBits>)>;
    static BITS: Mutex<Bits> = Mutex::new(Vec::new());
    let mut bits = BITS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, b)) = bits.iter().find(|(d, _)| d == device) {
        return Arc::clone(b);
    }
    let b = Arc::new(gfx::depth_bits::DepthBits::on_device(device));
    bits.push((device.clone(), Arc::clone(&b)));
    b
}

/// Presents an unused frozen map stays ([`kept_output`]).
const KEEP_PRESENTS: u64 = 8;
/// Frozen maps kept at most, over every light of a device.
const KEPT_OUTPUTS: usize = 64;

/// One light's frozen map, kept across frames.
struct KeptOutput {
    light: u32,
    size: (u32, u32),
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    used: u64,
}

/// Each device's kept frozen maps.
static OUTPUTS: Mutex<Vec<(wgpu::Device, Vec<KeptOutput>)>> = Mutex::new(Vec::new());

/// `light`'s frozen map of `size` on `device`, the one it froze into last
/// frame when the size holds: a settled light makes no texture, and its
/// receivers' group (`light_gpu`'s `shadow_groups`, keyed by the view)
/// stays (docs/engine/native-render/lighting/dynamic-gpu-memory.md).
/// The light's freeze writes it ahead of its own receivers each frame, in
/// draw order, so a light drawn in two views reads its own map in each.
fn kept_output(device: &wgpu::Device, light: u32, size: (u32, u32), now: u64) -> (wgpu::Texture, wgpu::TextureView) {
    let mut all = OUTPUTS.lock().unwrap_or_else(|e| e.into_inner());
    let at = match all.iter().position(|(d, _)| d == device) {
        Some(at) => at,
        None => {
            all.push((device.clone(), Vec::new()));
            all.len() - 1
        }
    };
    let kept = &mut all[at].1;
    kept.retain(|k| k.used + KEEP_PRESENTS >= now);
    if let Some(k) = kept.iter_mut().find(|k| k.light == light && k.size == size) {
        k.used = now;
        return (k.texture.clone(), k.view.clone());
    }
    if kept.len() >= KEPT_OUTPUTS {
        kept.sort_by_key(|k| k.used);
        kept.remove(0);
    }
    let texture = gfx::depth_bits::DepthBits::output(device, size);
    let view = texture.create_view(&Default::default());
    kept.push(KeptOutput { light, size, texture: texture.clone(), view: view.clone(), used: now });
    (texture, view)
}

/// Freezes the region of target 9 the casters drew (the map's viewport,
/// from the corner) as its D24 bits, for the receivers after it, bound on
/// target 9.
pub(crate) struct Freeze {
    /// The light's datum (`frame_scene::Light::handle`): its frozen map
    /// is kept by it ([`kept_output`]).
    pub light: u32,
    pub frozen: Frozen,
    pub map: (u32, u32),
    /// The cone's tile when the renderer shadows it ([`Tile::map`]).
    pub tile: Option<Tile>,
    /// Part of a cone the renderer shadows (Vibey with Shadows Ultra): the
    /// freeze is drawn there alone.
    pub cone: bool,
}

impl Stage for Freeze {
    fn name(&self) -> &'static str {
        "light shadow freeze"
    }

    fn lighting_only(&self) -> Option<native_render::lighting::Lighting> {
        self.cone.then_some(native_render::lighting::Lighting::Dynamic)
    }

    fn cones(&self) -> Option<native_render::stage::Cones> {
        self.cone.then_some(native_render::stage::Cones::Shadowed)
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let source = t.depth.texture().clone();
        if source.sample_count() != 1
            || source.format() != wgpu::TextureFormat::Depth32FloatStencil8
            || !source
                .usage()
                .contains(wgpu::TextureUsages::TEXTURE_BINDING)
        {
            render_bridge::gap::once("lights: a light's shadow map whose depth does not read as bits");
            return empty_work();
        }
        let map = Tile::map(self.tile, t, self.map);
        let Some(size) = frozen_size(map, t.size)
            .filter(|&(w, h)| w <= source.width() && h <= source.height())
        else {
            render_bridge::gap::once(format_args!(
                "lights: a light's shadow map of {:?} outside target 9",
                map
            ));
            return empty_work();
        };
        let (out, view) = kept_output(&t.device, self.light, size, crate::presents::presents());
        self.frozen.put(SampledMap {
            kind: MapKind::Depth,
            view,
            size,
        });
        let (bits, device, queue) = (depth_bits(&t.device), t.device.clone(), t.queue.clone());
        StageWork::Encoded(ExternalEncoded {
            ranges: 1,
            draws: 1,
            passes: 0,
            commands: Box::new(move |encoder| {
                bits.convert_region(&device, &queue, encoder, &source, &out)
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_render::world::{Aabb, Owner};
    use tags_material::EngineInputs;

    fn constants(flags: u32, definition_flags: u32) -> LightConstants {
        LightConstants {
            frame: [0; 36],
            flags,
            colour_a: [0; 3],
            colour_b: [0; 3],
            mode: 0,
            definition_flags,
            definition_8a: 0,
            definition_80: 0,
            falloff_0: 0,
            default_colour: [0; 3],
            gel: None,
            animated_gel: false,
        }
    }

    fn draw(first: u32, material: u16) -> WorldDraw {
        WorldDraw {
            owner: Owner::Cluster(0),
            part: 0,
            material,
            lightmap: None,
            first_index: first,
            index_count: 3,
            bounds: Aabb {
                min: [0.0; 3],
                max: [1.0; 3],
            },
            batch: 0,
            inputs: 1,
        }
    }

    fn material(layers: u32) -> LitMaterial {
        LitMaterial {
            shader: map::TagId(1),
            instance: EngineInputs::default(),
            layers,
        }
    }

    /// A projected light with its shadow: bits 2, 3 and 5 as the flag
    /// code sets them.
    const SHADOWED: u32 = 0x2c;
    const ALL: u32 = 1 << 10 | 1 << 11 | 1 << 14 | 1 << 12;

    #[test]
    fn the_structure_casts_unless_bit_16_and_is_always_lit() {
        assert_eq!(
            structure_membership(0),
            Membership {
                lit: true,
                casts: true
            }
        );
        assert_eq!(
            structure_membership(STRUCTURE_NO_CAST),
            Membership {
                lit: true,
                casts: false
            }
        );
        assert_eq!(
            structure_membership(OBJECTS_NO_CAST),
            Membership {
                lit: true,
                casts: true
            }
        );
    }

    #[test]
    fn an_owner_takes_its_own_bits_and_bit_17_takes_objects_out_of_the_casters() {
        assert_eq!(
            object_membership(0, true),
            Membership {
                lit: true,
                casts: true
            }
        );
        assert_eq!(
            object_membership(OBJECTS_NO_CAST, false),
            Membership {
                lit: true,
                casts: false
            }
        );
        // Bits 13 and 12: the owner does not cast in its own light.
        assert_eq!(
            object_membership(0x3000, true),
            Membership {
                lit: true,
                casts: false
            }
        );
        assert_eq!(
            object_membership(0x3000, false),
            Membership {
                lit: true,
                casts: true
            }
        );
        // Bits 13 and 11: the owner is not lit, and casts.
        assert_eq!(
            object_membership(0x2800, true),
            Membership {
                lit: false,
                casts: true
            }
        );
        // Bit 11 alone sets both bits back.
        assert_eq!(
            object_membership(OBJECTS_NO_CAST | 0x800, true),
            Membership {
                lit: true,
                casts: true
            }
        );
        assert!(
            owner_match(None, InstanceKey(4)),
            "no owner: every object takes the bits"
        );
        assert!(owner_match(Some(InstanceKey(4)), InstanceKey(4)));
        assert!(!owner_match(Some(InstanceKey(4)), InstanceKey(5)));
    }

    #[test]
    fn the_choosers_give_each_layer_its_implementation_or_none() {
        let c = constants(SHADOWED, 0);
        assert_eq!(
            implementation(&c, CASTER_LAYER, ALL, 0, false),
            Some(2),
            "structure depth"
        );
        assert_eq!(
            implementation(&c, CASTER_LAYER, ALL, 0, true),
            Some(1),
            "an object's depth"
        );
        assert_eq!(
            implementation(&c, RECEIVER_LAYER, ALL, 0, false),
            Some(1),
            "flag bit 3: implementation 1"
        );
        assert_eq!(implementation(&c, OPACITY_LAYER, ALL, 0, false), Some(0));
        assert_eq!(
            implementation(&c, CASTER_LAYER, 1 << 12, 0, false),
            None,
            "no layer-10 pass"
        );
        let bit_5 = constants(SHADOWED, 0x20);
        assert_eq!(
            implementation(&bit_5, RECEIVER_LAYER, ALL, 0, true),
            Some(2)
        );
    }

    #[test]
    fn the_groups_keep_the_worlds_order_and_leave_out_what_does_not_cast() {
        let met = [draw(10, 0), draw(20, 1), draw(30, 0)];
        let materials = HashMap::from([(0, material(ALL)), (1, material(1 << 12))]);
        let objects = [
            ObjectRow {
                owner: true,
                material: Some((ALL, 0)),
            },
            ObjectRow {
                owner: false,
                material: None,
            },
        ];
        let got = parts(&constants(SHADOWED, 0), &met, &materials, &objects);
        let firsts = |l: &LayerParts| {
            l.world
                .iter()
                .map(|(i, d)| (*i, d.first_index))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            firsts(&got.casters),
            [(2, 10), (2, 30)],
            "material 1 has no layer-10 pass"
        );
        assert_eq!(firsts(&got.receivers), [(1, 10), (1, 30)]);
        assert_eq!(firsts(&got.opacity), [(0, 10), (0, 30)]);
        assert_eq!(
            got.casters.objects,
            [(1, 0)],
            "the unknown shader is left out"
        );
        let no_structure = parts(
            &constants(SHADOWED, STRUCTURE_NO_CAST),
            &met,
            &materials,
            &objects,
        );
        assert!(no_structure.casters.world.is_empty());
        assert_eq!(no_structure.receivers.world.len(), 2, "still lit");
        let none = parts(
            &constants(SHADOWED, STRUCTURE_NO_CAST | OBJECTS_NO_CAST),
            &met,
            &materials,
            &objects,
        );
        assert!(
            none.casters.is_empty(),
            "no caster: the light draws unshadowed"
        );
    }

    #[test]
    fn a_map_draws_in_its_viewport_of_target_9_and_freezes_at_the_scale() {
        assert_eq!(map_size([256, 512]), Some((256, 512)));
        assert_eq!(map_size([0, 64]), None);
        assert_eq!(map_size([576, 64]), None);
        assert_eq!(frozen_size((256, 128), (512, 512)), Some((256, 128)));
        assert_eq!(
            frozen_size((256, 128), (1024, 1024)),
            Some((512, 256)),
            "twice the scale"
        );
        assert_eq!(frozen_size((600, 128), (1024, 1024)), None);
        let request = ViewInputs {
            constants: [[1.0; 4]; native_render::program::VIEW_CONSTANTS],
            guest_size: (640, 480),
            size: (1280, 960),
            z_scale: 1.0,
            eye_view: false,
            w_clip: Some(([0.0, 1.0], true)),
        };
        let v = caster_view(&request, (256, 128));
        assert_eq!(v.guest_size, TARGET_9);
        assert_eq!(v.w_clip, None);
        assert_eq!(crate::native_world_glue::view_rect(&v), (0, 0, 256, 128));
        // As the game view's upload makes them: the depth scale, the half
        // pixel (`program::viewport_constants`).
        assert_eq!(v.constants[10], [128.0, -64.0, 16_777_215.0, 0.0]);
        assert_eq!(v.constants[11], [128.5, 64.5, 0.0, 0.0]);
        assert_eq!(
            v.constants[8], [1.0; 4],
            "the frame's, not given to a caster"
        );
        assert_eq!(
            native_render::frame_graph::targets::game(9).map(|t| t.size),
            Some(TARGET_9)
        );
    }
}
