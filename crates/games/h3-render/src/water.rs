//! Halo 3's water on the game-neutral water module
//! (docs/engine/native-render/water.md, "Halo 3"): a BSP's water pack
//! drawn by [`native_render::water::gpu::Water`], lit by the BSP's Halo 3 lightmap
//! bundle as the level families are.
//!
//! The light ([`light`]): retail's water reads its lightmap's first two
//! layers (`(a + b) * 2 - 2`, times `c210` and the layers' alphas); the
//! bundle holds Halo 3's SH instead, so the water takes the SH page's
//! irradiance for its bent normal over pi (**S**), as `standard.wgsl`
//! lights a diffuse surface. A surface with no page reads the bundle's
//! mean light, as a level material does. With live cascades the surface
//! and foam replace the stored ray once and the cube glint shares its
//! visibility. The sky part of the reflection stays in place.
//!
//! The dynamic lights (`water_dynamic`): the view's light list
//! ([`crate::lights::bytes`], written each draw into the water's view
//! block), each through `h3_light` as the family's loop runs it, none
//! shadowed (**G**: the local shadow lookups are not bound to the water).
//! The atmosphere (`water_fog`): `h3_scatter` in the vertex stage under
//! [`level_atmosphere`], as the family's surfaces take it.

pub mod style;

use level_packs::lightmap_bundle::{Bundle, ShLevel, f16_pack};
use h3_tags::shader::{ATMOSPHERE_OFF, Atmosphere};
use gfx::external::ExternalAttachments;
use native_render::gpu::GpuWorld;
use native_render::program::{ProgramSet, ViewInputs};

use super::world::{mean_texel, sh_texture};
use native_render::water::gpu::{LIGHT_BINDING, LightResource, VIEW_BINDING, Water};
use native_render::water::{Light, Sun};
use native_render::water::gpu::SUN_BINDING;

/// Where the atmosphere's uniform is in group 1: after the SH page and its
/// sampler.
const ATMOSPHERE_BINDING: u32 = LIGHT_BINDING + 2;

/// The water's light WGSL: the adapter functions (`water_vertex_shadow`, `water_light`,
/// `water_dynamic`, `water_fog`) over the SH page (group 1, [`LIGHT_BINDING`]
/// the four layers, the next their sampler) through the lightmap evaluator,
/// the family's light list at the water's view block
/// ([`VIEW_BINDING`], in place of the family's binding 4) and the
/// atmosphere at [`ATMOSPHERE_BINDING`].
pub fn light_wgsl() -> String {
    light_source(false)
}

fn light_source(per_vertex: bool) -> String {
    let shadow = crate::lights::shadow_wgsl([SUN_BINDING, SUN_BINDING + 1, SUN_BINDING + 2]);
    let sample = crate::lights::SUN_WGSL;
    // Only one entry point may reach the depth texture on a device
    // with 16 fragment textures. Use the displaced, tessellated mesh.
    let (vertex, fragment) = if per_vertex {
        ("h3_sun_visibility(w, world, geo)", "v.visibility")
    } else {
        ("1.0", "h3_sun_visibility(1.0 / v.position.w, v.world, normalize(v.normal))")
    };
    let receiver = format!(
        "fn water_vertex_shadow(w: f32, world: vec3f, geo: vec3f) -> f32 {{ return {vertex}; }}\nfn water_visibility(v: V) -> f32 {{ return {fragment}; }}"
    );
    // The light block's list is the family's group 0 binding 4; here it is
    // the water's view block.
    let core = crate::lights::LIGHTS_CORE_WGSL.replace("@group(0) @binding(4)", &format!("@group(0) @binding({VIEW_BINDING})"));
    format!(
        "{}\n{core}\n{shadow}\n{sample}\n{receiver}\n{}\n{}\n@group(1) @binding({LIGHT_BINDING}) var water_sh: texture_2d_array<f32>;\n@group(1) @binding({}) var water_sh_sampler: sampler;\n@group(1) @binding({ATMOSPHERE_BINDING}) var<uniform> water_atmosphere: H3Atmosphere;\n{}",
        shaders::psh::LIGHTMAP_WGSL,
        native_render::surface_fog::WGSL,
        crate::ATMOSPHERE,
        LIGHT_BINDING + 1,
        r#"
fn water_light(v: V, n: vec3f, r: vec3f) -> WaterLight {
    let s0 = textureSample(water_sh, water_sh_sampler, v.lightmap, 0);
    let s1 = textureSample(water_sh, water_sh_sampler, v.lightmap, 1);
    let s2 = textureSample(water_sh, water_sh_sampler, v.lightmap, 2);
    let s3 = textureSample(water_sh, water_sh_sampler, v.lightmap, 3);
    let e = xps_lightmap_halo3(s0, s1, s2, s3, n);
    if (!h3_sun_active()) { return water_baked(e / WATER_PI, r); }

    let visibility = water_visibility(v);
    let sun = h3_sun_at_visibility(s0, s1, s2, s3, visibility);
    let light = max(h3_sun_irradiance(e, sun, n, false), vec3f(0.0)) / WATER_PI;
    // Evaluate the material's threshold under an open sky before
    // applying the live shadow, strength and tint exactly once.
    var open = sun;
    open.radiance = max(h3_lights.direct.rgb, vec3f(0.0)) / H3_RAY_IRRADIANCE;
    open.ambient = vec3f(1.0);
    let unoccluded = h3_sun_irradiance(e, open, n, false) / WATER_PI;
    let gain = select(vec3f(0.0), h3_sun_gain(visibility), dot(n, sun.direction) > 0.0 && any(open.radiance > vec3f(0.0)));
    let authored = select(sun.direction, h3_lights.day_from.xyz, h3_day_on());
    return WaterLight(light, water_glint(unoccluded, gain), h3_turn(r, sun.direction, authored));
}

fn water_dynamic(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    return h3_lights_plain(world, n);
}

fn water_fog(world: vec3<f32>, eye: vec3<f32>) -> WaterFog {
    let f = h3_scatter(water_atmosphere, world, eye);
    return WaterFog(f.extinction, f.inscatter);
}
"#
    )
}

/// The light Halo 3's water reads: the SH page and its sampler, the
/// atmosphere, cascades and a view block the size of the family's light
/// list. The installed water selects its stage from the device limit.
pub fn light() -> Light {
    light_for_sun(Sun { irradiance: None, per_vertex: false })
}

fn light_for_sun(sun: Sun) -> Light {
    let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
    Light {
        wgsl: light_source(sun.per_vertex),
        sun: Some(sun),
        entries: vec![
            entry(
                LIGHT_BINDING,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
            ),
            entry(LIGHT_BINDING + 1, wgpu::ShaderStages::FRAGMENT, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            entry(
                ATMOSPHERE_BINDING,
                wgpu::ShaderStages::VERTEX,
                wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            ),
        ],
        view_bytes: crate::lights::H3_LIGHTS,
    }
}

/// The atmosphere the level's water draws under on a level whose fog is
/// `fog`: the one its materials draw under ([`crate::world::surface_atmosphere`]),
/// off under Halo 2's authored fog (the frame's fog pass draws it) and for a
/// level whose materials draw none. **S**: the `rmw ` look holds none and
/// every material of a level takes the camera's atmosphere setting, so the
/// water takes the first of the level's (lowest material index).
pub fn level_atmosphere(looks: &std::collections::HashMap<u16, crate::world::H3Look>, fog: crate::world::LevelFog) -> Atmosphere {
    let mut keys: Vec<&u16> = looks.keys().collect();
    keys.sort_unstable();
    keys.into_iter()
        .map(|k| crate::world::surface_atmosphere(&looks[k].shader, fog))
        .find(|a| a[1][3] >= 0.0)
        .unwrap_or(ATMOSPHERE_OFF)
}

/// `pack` bound, its maps from `textures`, each surface lit by its page
/// of `bundle` (the mean light for a surface with none, or no bundle) and
/// under `atmosphere` ([`level_atmosphere`]). `None` for a pack with no
/// surfaces.
pub fn new(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pack: &level_packs::water_pack::Pack,
    textures: Option<&level_packs::texture_pack::Pack>,
    bundle: Option<&Bundle>,
    atmosphere: &Atmosphere,
) -> Option<Water> {
    let fog = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("water atmosphere"),
        size: std::mem::size_of::<Atmosphere>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&fog, 0, bytemuck::cast_slice(atmosphere));
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("water light"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let mut pages: std::collections::HashMap<i32, wgpu::TextureView> = std::collections::HashMap::new();
    let mut light_for = |page: i32| -> Vec<LightResource> {
        let view = pages
            .entry(page)
            .or_insert_with(|| {
                let found = bundle.and_then(|b| b.sh_pages.iter().find(|q| i64::from(q.index) == i64::from(page))).and_then(|p| p.mips.first().map(|l| (p.width, p.height, l)));
                match found {
                    Some((w, h, l)) => sh_texture(device, queue, w, h, [&l.sh[0], &l.sh[1], &l.sh[2], &l.sh[3]], "water sh page"),
                    None => {
                        if page >= 0 {
                            logging::warn_once!(target: "native_render", "halo 3 water: lightmap page {page} is not in the bundle; drawn in its mean light");
                        }
                        let levels: Vec<&ShLevel> = bundle.iter().flat_map(|b| b.sh_pages.iter().filter_map(|p| p.mips.first())).collect();
                        let m = mean_texel(&levels).map(|k| [k.map(f16_pack)]);
                        sh_texture(device, queue, 1, 1, [&m[0], &m[1], &m[2], &m[3]], "water mean light")
                    }
                }
            })
            .clone();
        vec![LightResource::Texture(view), LightResource::Sampler(sampler.clone()), LightResource::Buffer(fog.clone())]
    };
    let direct = bundle.and_then(|b| b.manifest.sky_sun).map(|s| s.colour);
    let sun = Sun::new(direct, device.limits().max_sampled_textures_per_shader_stage);
    let water = Water::new(device, queue, pack, textures, &light_for_sun(sun), &mut light_for)?;
    logging::info!(target: "native_render", "halo 3 water: {} surfaces, {} triangles tessellated, {} mirror planes", pack.surfaces.len(), water.triangles(), water.planes().len());
    Some(water)
}

/// Binds the BSP's Halo 3 water into `set` ([`new`]): `pack`, its maps
/// from `textures`, lit by `bundle`, under `atmosphere`. A pack with no
/// surfaces leaves the level without water.
pub fn install(
    set: &mut ProgramSet,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pack: &level_packs::water_pack::Pack,
    textures: Option<&level_packs::texture_pack::Pack>,
    bundle: Option<&Bundle>,
    atmosphere: &Atmosphere,
) {
    set.install_level_water(new(device, queue, pack, textures, bundle, atmosphere));
}

/// A contact's `scale` below this is a small ripple, below
/// [`MEDIUM_BELOW`] a medium one, else a large one (**S**: the effect's
/// scale stands for the sweetener's size).
pub const SMALL_BELOW: f32 = 0.15;
pub const MEDIUM_BELOW: f32 = 0.5;
/// What a definition entry's first float (`unknown_0`) is multiplied by to
/// be the stamp's strength (**S**; the disc gives no field names).
pub const STRENGTH_SCALE: f32 = 10.0;
/// What `unknown_6` is multiplied by to be the radius growth over the life
/// (**S**).
pub const SPREAD_SCALE: f32 = 4.0;
/// Ring cycles of a Halo 3 stamp (**S**).
pub const RING_CYCLES: f32 = native_render::water::ripple::RING_CYCLES;
/// Contacts closer than this, in the plane, are one impact (a decal and a
/// light of the same effect) (**S**).
pub const SAME_IMPACT: f32 = 0.25;

/// The size class of a contact of `scale`: 0 small, 1 medium, 2 large.
pub fn size_of(scale: f32) -> usize {
    if scale < SMALL_BELOW {
        0
    } else if scale < MEDIUM_BELOW {
        1
    } else {
        2
    }
}

/// The stamp of definition `def`'s first entry at `at`, for size class
/// `size` (the pattern slice), under the field roles the disc does not name
/// (**S**: `unknown_0` the amplitude, `unknown_2` the radius in world units,
/// `unknown_5` the life in seconds, `unknown_6` the growth). `None` for an
/// entry with no radius or life.
pub fn stamp_of(def: &level_packs::water_pack::RippleDefinition, size: usize, at: [f32; 2]) -> Option<native_render::water::ripple::Stamp> {
    let e = def.entries.first()?;
    if !(e[2] > 0.0 && e[5] > 0.0) {
        return None;
    }
    Some(native_render::water::ripple::Stamp {
        position: at,
        radius: e[2],
        strength: e[0] * STRENGTH_SCALE,
        pattern: size as u32,
        rings: RING_CYCLES,
        life: e[5],
        spread: 1.0 + e[6] * SPREAD_SCALE,
    })
}

/// The stamps `contacts` make on a water of `planes` with `ripples`' data:
/// a contact within the waves' reach of a plane's height and inside its
/// bounds takes the first liquid material's definition of its size
/// ([`size_of`]); contacts of one impact ([`SAME_IMPACT`]) make one.
pub fn stamps(
    ripples: &level_packs::water_pack::Ripples,
    planes: &[native_render::world::WaterPlane],
    contacts: &[native_render::water::ripple::Contact],
) -> Vec<native_render::water::ripple::Stamp> {
    let mut out: Vec<native_render::water::ripple::Stamp> = Vec::new();
    for c in contacts {
        let [x, y, z] = c.position;
        let on_water = planes.iter().any(|p| {
            (z - p.height).abs() <= native_render::water::MIRROR_REACH && x >= p.bounds.min[0] && x <= p.bounds.max[0] && y >= p.bounds.min[1] && y <= p.bounds.max[1]
        });
        if !on_water || out.iter().any(|s| (s.position[0] - x).abs() < SAME_IMPACT && (s.position[1] - y).abs() < SAME_IMPACT) {
            continue;
        }
        let size = size_of(c.scale);
        let def = ripples.materials.iter().find_map(|m| m.sizes[size]).and_then(|k| ripples.definitions.get(usize::from(k)));
        if let Some(stamp) = def.and_then(|d| stamp_of(d, size, [x, y])) {
            out.push(stamp);
        }
    }
    out
}

/// What the water's light list took last frame, for the coordinator
/// (`water::stats`): the view's lights, the lights kept.
pub mod stats {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static OFFERED: AtomicUsize = AtomicUsize::new(0);
    static TAKEN: AtomicUsize = AtomicUsize::new(0);

    pub(super) fn note(offered: usize, taken: usize) {
        OFFERED.store(offered, Ordering::Relaxed);
        TAKEN.store(taken, Ordering::Relaxed);
    }

    /// `(offered, taken)` of the last water draw.
    pub fn last() -> (usize, usize) {
        (OFFERED.load(Ordering::Relaxed), TAKEN.load(Ordering::Relaxed))
    }
}

/// The commands that draw the level's Halo 3 water for `view` on `t`
/// (docs/engine/native-render/water.md, "Drawing"): its looks at `time`
/// seconds, under the Reflections row's `mode`, the surfaces whose bounds
/// `visible` passes, then, with the eye under a water surface, the
/// full-screen underwater fog over the frame
/// ([`native_render::water::under`]). `None` when the level has no water
/// or the view sees none of it and the eye is above water.
pub fn draw(
    gpu: &GpuWorld,
    t: &ExternalAttachments,
    view: &ViewInputs,
    time: f32,
    mode: native_render::water::Mode,
    visible: &dyn Fn(&native_render::world::Aabb) -> bool,
) -> Option<(usize, Box<dyn Fn(&mut wgpu::CommandEncoder) + Send>)> {
    let water = gpu.level_water()?;
    let exposure = crate::world::current_camera().map_or(crate::world::EXPOSURE, |c| c.exposure);
    let eye = crate::world::eye_of(view);
    let eye = [eye[0], eye[1], eye[2]];
    // The eye under a surface at the frame's tick (the wave query): the
    // surface seen from below and the full-screen stage fog with the
    // level's underwater setting. Above water the blocks are unchanged.
    let daylight = native_render::water::Daylight::now();
    let mut active = native_render::water::under::active(native_render::water::sim::bodies(), water.underwater(), eye, native_render::sun_live::noted_tick());
    if let (Some(_), Some(a)) = (daylight, &mut active) {
        // Both sides of the surface must use the same underwater fog.
        a.fog = native_render::atmosphere::fog_colour(a.fog);
    }
    let blocks = water
        .looks()
        .map(|(l, curves)| {
            let mut block = native_render::water::look_block(l, time, exposure, mode, eye, curves);
            if let Some(day) = daylight {
                day.set_look(&mut block);
            }
            native_render::water::under::set_look(&mut block, active.as_ref());
            block
        })
        .collect();
    water.retessellate(&t.device, [eye[0], eye[1], eye[2]]);
    let frame = bytemuck::cast_slice(&native_render::family::frame_bytes(view)).to_vec();
    // The lights the drawn surfaces can reach, taken once for the frame
    // (`lights::for_water`); a look with `no_dynamic_lights` has no say.
    let reach = water.lit_bounds(visible);
    let taken = crate::lights::for_water(&crate::lights::current(), &reach);
    stats::note(crate::lights::current().len(), taken.len());
    // h3_scatter already turns and tints the inscatter. Keep that one
    // operation when Studio holds the scene without shadow cascades.
    let day = daylight.map(|d| crate::day::Day { from: d.authored, to_sun: d.to_sun, tint: d.ambient }).or_else(|| crate::day::Day::now(false));
    // An authored clock has no Daylight override, but Dynamic still
    // receives the live sun and both shadow maps at that angle.
    let live = native_render::sun_world::cascades_live();
    let lights = crate::lights::bytes(&taken, eye, None, live, day, water.sun_irradiance());
    // The effects the engine made since the last draw that land on the
    // water start ripples.
    let contacts = native_render::water::ripple::take_contacts();
    if let Some(r) = water.ripple_data() {
        for s in stamps(r, water.planes(), &contacts) {
            water.ripples().spawn(s);
        }
    }
    let fog = active.map(|a| water.under_pass().encode(t, frame.clone(), &a, eye, exposure));
    let surfaces = water.encode(t, frame, lights, blocks, [eye[0], eye[1]], visible);
    match (surfaces, fog) {
        (surfaces, None) => surfaces,
        (None, Some(fog)) => Some((0, fog)),
        (Some((n, draw)), Some(fog)) => Some((
            n,
            Box::new(move |encoder: &mut wgpu::CommandEncoder| {
                draw(encoder);
                fog(encoder);
            }),
        )),
    }
}

#[cfg(test)]
mod tests {
    use native_render::water::reference::from_screen;

    /// Halo 3's water module (the SH light, the dynamic lights, the
    /// atmosphere, the reflections, the body) parses and validates as one;
    /// the atmosphere's and the family's routines are the same text.
    ///
    /// WGSL reserves words (`from`, `ref`, `type`, ...) that are not
    /// identifiers here: the parse is the check.
    #[test]
    fn the_water_source_validates() {
        for (limit, expected) in [(16, "vs_main"), (17, "fs_main")] {
            let light = super::light_for_sun(super::Sun::new(Some([1.0; 3]), limit));
            let source = native_render::water::source(&light);
            let module = wgpu::naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
            let info = wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::all())
                .validate(&module)
                .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
            // Check transitive resource use. Even an untaken branch in
            // the wrong entry point would spend a texture binding there.
            let (map, global) = module.global_variables.iter().find(|(_, v)| v.name.as_deref() == Some("xps_sun_map")).unwrap();
            let binding = global.binding.as_ref().unwrap();
            assert_eq!((binding.group, binding.binding), (0, super::SUN_BINDING + 1));
            for (i, entry) in module.entry_points.iter().enumerate() {
                let uses = info.get_entry_point(i);
                assert_eq!(!uses[map].is_empty(), entry.name == expected, "limit {limit}, {}", entry.name);
                let textures = module.global_variables.iter().filter(|(handle, v)| {
                    !uses[*handle].is_empty() && matches!(module.types[v.ty].inner, wgpu::naga::TypeInner::Image { .. })
                }).count();
                assert!(textures <= limit as usize, "limit {limit}, {} uses {textures}", entry.name);
            }
        }
    }

    /// A contact on the water's plane starts the ripple of the size its
    /// scale names, from the first liquid material's definition; one off the
    /// plane, outside its bounds, or of the same impact as another starts
    /// none.
    #[test]
    fn contacts_on_the_water_make_stamps_by_size() {
        use level_packs::water_pack::{RippleDefinition, RippleMaterial, Ripples};
        use native_render::water::ripple::Contact;
        use native_render::world::{Aabb, WaterPlane};
        let def = |e: [f32; 8]| RippleDefinition { name: "d".into(), header: 1, entries: vec![e] };
        let ripples = Ripples {
            definitions: vec![
                def([0.05, 0.01, 0.3, 1.0, 0.01, 0.2, 0.1, 0.1]),
                def([0.15, 0.06, 0.6, 1.0, 0.15, 1.3, 0.4, 0.1]),
                def([0.2, 0.06, 1.0, 1.0, 0.1, 2.0, 0.5, 0.1]),
            ],
            materials: vec![RippleMaterial { name: "liquid_shallow".into(), sizes: [Some(0), Some(1), Some(2)] }],
            ..Default::default()
        };
        let planes = [WaterPlane { height: 5.0, bounds: Aabb { min: [0.0, 0.0, 5.0], max: [10.0, 10.0, 5.0] } }];
        let at = |p: [f32; 3], scale: f32| Contact { position: p, scale };
        let contacts = [
            at([2.0, 2.0, 5.1], 0.05),
            at([2.1, 2.1, 5.0], 0.05),
            at([6.0, 6.0, 5.0], 0.3),
            at([8.0, 3.0, 5.0], 2.0),
            at([2.0, 8.0, 9.0], 0.3),
            at([20.0, 2.0, 5.0], 0.3),
        ];
        let made = super::stamps(&ripples, &planes, &contacts);
        assert_eq!(made.len(), 3, "{made:?}");
        assert_eq!(made.iter().map(|s| s.pattern).collect::<Vec<_>>(), [0, 1, 2]);
        let small = made[0];
        assert_eq!(small.position, [2.0, 2.0]);
        assert!((small.radius - 0.3).abs() < 1e-6 && (small.life - 0.2).abs() < 1e-6);
        assert!((small.strength - 0.5).abs() < 1e-6 && (small.spread - 1.4).abs() < 1e-6, "{small:?}");
        assert_eq!((super::size_of(0.1), super::size_of(0.3), super::size_of(0.9)), (0, 1, 2));
        // An entry with no radius makes none.
        assert!(super::stamp_of(&def([0.1, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0]), 0, [0.0; 2]).is_none());
    }

    /// The screen's tone curve inverts back to the exposed value.
    #[test]
    fn from_screen_inverts_the_tone_curve() {
        for x in [0.0f32, 0.01, 0.2, 0.5, 0.8, 0.99, 1.0] {
            let s = crate::reference::to_screen(x);
            assert!((from_screen(s) - x).abs() < 2e-3, "{x}: {}", from_screen(s));
        }
    }

    /// The water's one-light CPU reference (`water::reference::lamp`) is the
    /// family's CPU light (`lights::Light::diffuse`, which `h3_light`
    /// follows), for a sphere and for a cone, lit and out of reach.
    #[test]
    fn the_waters_lamp_is_the_familys_light() {
        use crate::lights::{Falloff, Light};
        use native_render::water::reference::{Lamp, lamp};
        let lights = [
            Light { handle: 1, position: [0.0, 0.0, 6.0], forward: [0.0, 0.0, 1.0], colour: [1.0, 0.8, 0.4], falloff: Falloff::sphere(10.0), first_person_spot: false },
            Light { handle: 2, position: [2.0, 1.0, 5.0], forward: [0.0, 0.0, -1.0], colour: [0.2, 0.9, 0.5], falloff: Falloff::cone(12.0, 0.7), first_person_spot: false },
        ];
        let normals = [[0.0, 0.0, 1.0], [0.6, 0.0, 0.8], [0.0, 0.0, -1.0]];
        let points = [[0.0, 0.0, 0.0], [3.0, -2.0, 1.0], [30.0, 0.0, 0.0], [2.0, 1.0, 5.0]];
        for l in &lights {
            let f = l.falloff;
            let mine = Lamp {
                position: l.position,
                axis: l.forward,
                colour: l.colour,
                scale: f.scale,
                offset: f.offset,
                bias: f.bias,
                cone_scale: f.cone_scale,
                cone_bias: f.cone_bias,
                cone_add: f.cone_add,
                exponent: f.cone_exponent,
            };
            for p in points {
                for n in normals {
                    let (a, b) = (lamp(&mine, p, n), l.diffuse(p, n));
                    assert!((0..3).all(|i| (a[i] - b[i]).abs() <= 1e-5 * (1.0 + b[i].abs())), "light {} at {p:?} on {n:?}: {a:?} vs {b:?}", l.handle);
                }
            }
        }
    }

    /// The water's light WGSL gives the contract its adapter functions, binds
    /// the family's list at the water's view block (not the family's
    /// binding 4), and the atmosphere in group 1 after the SH page.
    #[test]
    fn the_waters_light_wgsl_is_the_contract_over_the_familys_blocks() {
        let w = super::light_wgsl();
        for f in ["fn water_vertex_shadow(", "fn water_light(", "fn water_dynamic(", "fn water_fog("] {
            assert!(w.contains(f), "{f}");
        }
        assert!(w.contains(&format!("@group(0) @binding({}) var<storage, read> h3_lights: H3Lights;", native_render::water::gpu::VIEW_BINDING)));
        assert!(!w.contains("@group(0) @binding(4)"));
        assert!(w.contains("var<uniform> water_atmosphere: H3Atmosphere;"));
        // The routines are the family's: the same text, not a copy.
        assert!(w.contains(crate::ATMOSPHERE) && crate::STANDARD.contains(crate::ATMOSPHERE));
        assert!(w.contains("fn h3_light(") && crate::lights::LIGHTS_WGSL.contains(crate::lights::LIGHTS_CORE_WGSL));
        assert!(w.contains(crate::lights::SUN_WGSL));
        assert!(w.contains("if (!h3_sun_active()) { return water_baked(e / WATER_PI, r); }"));
        assert!(w.contains("let sun = h3_sun_at_visibility(s0, s1, s2, s3, visibility);"));
        assert!(w.contains("h3_turn(r, sun.direction, authored)"));
        let layout = super::light();
        assert_eq!(layout.view_bytes, crate::lights::H3_LIGHTS);
        assert_eq!(layout.entries.len(), 3);
    }
}
