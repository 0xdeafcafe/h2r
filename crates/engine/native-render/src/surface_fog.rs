//! The level's camera atmosphere for object materials that carry none.
//! The host installs a provider on level load. It resolves the camera slot
//! and any time-of-day adjustments when the view's object run is encoded.

use std::sync::RwLock;

/// Sun direction and distance bias, sun colour and distance cap, particle
/// and molecular extinction (phase bias and sea level in w), Rayleigh and
/// Mie colour and scale height, and the phase coefficient in the last x.
pub type Atmosphere = [[f32; 4]; 7];

/// Negative distance cap disables scattering.
pub const OFF: Atmosphere = {
    let mut a = [[0.0; 4]; 7];
    a[1][3] = -1.0;
    a
};

/// Translated first-person models have their own projection. The opaque
/// pass combines the owner's light, the accumulation texture and reflected
/// light. Scale that combined radiance once, without world-space fog.
/// A cap of -2 carries the scale in the unused sun row (object_surface.wgsl).
#[cfg(feature = "gpu")]
pub fn first_person(lighting: crate::lighting::Lighting) -> Option<Atmosphere> {
    if lighting != crate::lighting::Lighting::Dynamic {
        return None;
    }
    sky_scale(crate::sky_visibility::day_scale(), crate::cluster_light::night_now())
}

#[cfg(feature = "gpu")]
fn sky_scale(mut tint: [f32; 3], night: Option<crate::cluster_light::NightShare>) -> Option<Atmosphere> {
    if let Some(n) = night {
        let open = crate::sky_visibility::OPEN_SKY;
        tint = std::array::from_fn(|k| tint[k] * (1.0 - n.night) + n.night * n.sky_hemi[0][k] / open[k]);
    }
    if tint == [1.0; 3] {
        return None;
    }
    let mut a = OFF;
    a[0][..3].copy_from_slice(&tint);
    a[1][3] = -2.0;
    Some(a)
}

// CPU only. Resolve before uploading the shader's -2 scale block.
#[cfg(feature = "gpu")]
const SCENE_SCALE: f32 = -3.0;

/// A level with its own camera atmosphere keeps it. On other levels an
/// authored object sample needs the same sky adjustment as a viewmodel.
/// Mark it on the CPU until the upload knows whether the pass is lit.
#[cfg(feature = "gpu")]
pub fn scene_scale(lighting: crate::lighting::Lighting) -> Option<Atmosphere> {
    let mut a = first_person(lighting)?;
    a[1][3] = SCENE_SCALE;
    Some(a)
}

/// Only a lit body or a reflection receives a scene scale. An unlit part
/// (including an emissive pass) keeps its own colour. The GPU already
/// handles a scale without camera fog via the viewmodel's -2 cap.
#[cfg(feature = "gpu")]
pub(crate) fn for_material(mut a: Atmosphere, pass: &crate::object_program::ObjectPass) -> Option<Atmosphere> {
    if a[1][3] == SCENE_SCALE {
        let program = &pass.program;
        let reflects = || program.stages.iter().zip(program.dims).any(|(stage, dim)| {
            matches!(stage, crate::look::Stage::Bitmap { .. }) && dim == Some(shaders::psh::TextureDim::Cube)
        });
        let lit = program.pixel_options.sun_receive && crate::object_program::reads_body_light(&pass.implementation);
        if !lit && !reflects() {
            return None;
        }
        a[1][3] = -2.0;
    }
    Some(a)
}

/// Only a first-person light scale works with an auxiliary projection.
#[cfg(feature = "gpu")]
pub(crate) fn for_projection(a: &Atmosphere, auxiliary: bool) -> bool {
    !auxiliary || a[1][3] == -2.0
}

/// Shared by a level's surfaces, water and objects.
pub const WGSL: &str = concat!(include_str!("surface_transfer.wgsl"), "\n", include_str!("surface_fog.wgsl"));

/// Screen transfer shared by the surface shaders and luminance reducer.
pub const TRANSFER: &str = include_str!("surface_transfer.wgsl");

type Provider = fn() -> Option<Atmosphere>;
static PROVIDER: RwLock<Option<Provider>> = RwLock::new(None);

pub fn install(provider: fn() -> Option<Atmosphere>) {
    *PROVIDER.write().unwrap_or_else(|e| e.into_inner()) = Some(provider);
}

pub fn remove() {
    *PROVIDER.write().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn current() -> Option<Atmosphere> {
    let get = (*PROVIDER.read().unwrap_or_else(|e| e.into_inner()))?;
    get().filter(|rows| rows[1][3] >= 0.0)
}

/// Scene colour layers that can add light to a translated base. Layer
/// 1 writes an intermediate target. Sorted and bloom layers come later.
pub fn object_layer(layer: u8) -> bool {
    matches!(layer, 2 | 5 | 7 | 8 | 20)
}

/// A replacement draws the whole surface. An additive pass sends only
/// its light through the same medium. The colour already in the target
/// carries the inscatter. Use the resolved blend, including inherited
/// factors, and leave other destination-dependent operations untouched.
#[cfg(feature = "gpu")]
pub(crate) fn for_blend(mut a: Atmosphere, blend: Option<wgpu::BlendState>) -> Option<Atmosphere> {
    use wgpu::{BlendFactor, BlendOperation};
    let Some(c) = blend.map(|b| b.color) else { return Some(a) };
    if c == wgpu::BlendComponent::REPLACE {
        return Some(a);
    }
    if c.operation != BlendOperation::Add || c.dst_factor != BlendFactor::One
        || !matches!(c.src_factor, BlendFactor::One | BlendFactor::SrcAlpha)
    {
        return None;
    }
    a[1][..3].fill(0.0);
    Some(a)
}

/// Extend a translated scene object's program, after selection of
/// the mono/stereo and stipple variants. The vertex stage can read the
/// pixel uniform tail because the object layout exposes both bindings to
/// both stages. The extra two varyings interpolate after skinning.
#[cfg(feature = "gpu")]
pub(crate) fn object_source(source: &str) -> Result<String, &'static str> {
    const FOG: &str = "@location(8) fog: f32,";
    const GRID: &str = "stipple_scale: vec2u,";
    const POSITION: &str = "out.position = xvs_fixup(o.pos);";
    const OUTPUT: &str = "return XpsOut(r.color, depth);";
    if ![FOG, GRID, POSITION, OUTPUT]
        .iter()
        .all(|&s| source.contains(s))
    {
        return Err("object shader has no surface fog inputs or output");
    }

    let row = if source.contains("fn xvs_c(") {
        "xvs_c(i)"
    } else {
        "xvs.c[i]"
    };
    let vertex = include_str!("object_surface.wgsl");
    let body = source
        .replacen(FOG, "@location(8) fog: f32,\n    @location(9) extinction: vec3f,\n    @location(10) inscatter: vec3f,", 1)
        .replacen(GRID, "stipple_scale: vec2u,\n    atmosphere: SurfaceAtmosphere,", 1)
        .replacen(
            POSITION,
            "out.position = xvs_fixup(o.pos);\n    let air = object_scatter(xps.atmosphere, o.pos);\n    out.extinction = air.extinction;\n    out.inscatter = air.inscatter;",
            1,
        )
        .replacen(OUTPUT, "return XpsOut(vec4f(surface_display(r.color.rgb, v.extinction, v.inscatter), r.color.a), depth);", 1);
    Ok(format!(
        "{WGSL}\nfn object_view_row(i: i32) -> vec4f {{ return {row}; }}\n{vertex}\n{body}"
    ))
}

#[cfg(all(test, feature = "gpu"))]
#[path = "surface_fog_tests.rs"]
mod tests;
