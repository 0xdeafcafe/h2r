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
    let tint = sky_scale(crate::sky_visibility::day_scale(), crate::cluster_light::night_now());
    if tint == [1.0; 3] {
        return None;
    }
    let mut a = OFF;
    a[0][..3].copy_from_slice(&tint);
    a[1][3] = -2.0;
    Some(a)
}

#[cfg(feature = "gpu")]
fn sky_scale(mut tint: [f32; 3], night: Option<crate::cluster_light::NightShare>) -> [f32; 3] {
    if let Some(n) = night {
        let open = crate::sky_visibility::OPEN_SKY;
        tint = std::array::from_fn(|k| tint[k] * (1.0 - n.night) + n.night * n.sky_hemi[0][k] / open[k]);
    }
    tint
}

/// A level with camera fog lights its baked surfaces by the mean sky.
/// Keep the fog's already lit inscatter separate from the surface change.
/// Without camera fog, use the same sky adjustment as a viewmodel.
#[cfg(feature = "gpu")]
pub fn scene_scale(lighting: crate::lighting::Lighting, camera: Option<Atmosphere>) -> Option<Atmosphere> {
    if lighting != crate::lighting::Lighting::Dynamic {
        return camera;
    }
    let tint = if camera.is_some() {
        crate::atmosphere::sky_mean_tint()
    } else {
        sky_scale(crate::sky_visibility::day_scale(), crate::cluster_light::night_now())
    };
    with_sky(camera, tint)
}

/// Store the change from white in the spare components of the phase row.
/// Zero leaves an ordinary fog block or a disabled atmosphere unchanged.
#[cfg(feature = "gpu")]
fn with_sky(camera: Option<Atmosphere>, tint: [f32; 3]) -> Option<Atmosphere> {
    if tint == [1.0; 3] {
        return camera;
    }
    let mut a = camera.unwrap_or(OFF);
    a[6][1..].copy_from_slice(&tint.map(|v| v - 1.0));
    Some(a)
}

/// Only a material bitmap can hold a baked reflection. Scene copies
/// already contain the view's lighting and a normalization cube is math.
#[cfg(feature = "gpu")]
fn reflects(pass: &crate::object_program::ObjectPass) -> bool {
    let program = &pass.program;
    !pass.view.contains(&true) && !pass.scene_copy.contains(&true)
        && program.stages.iter().zip(program.dims).any(|(stage, dim)| {
            matches!(stage, crate::look::Stage::Bitmap { .. }) && dim == Some(shaders::psh::TextureDim::Cube)
        })
}

/// Sorted reflective glass uses the same surface transfer without fog.
/// Other sorted materials do not need the extra varyings.
#[cfg(feature = "gpu")]
pub(crate) fn uses_transfer(layer: u8, pass: &crate::object_program::ObjectPass) -> bool {
    object_layer(layer) || (layer == crate::layers_load::TRANSPARENT_LAYER && reflects(pass))
}

/// Only a lit body or a reflection receives a scene scale. A live probe
/// already includes it. Keep the camera fog even when dropping the scale.
#[cfg(feature = "gpu")]
pub(crate) fn for_material(mut a: Atmosphere, pass: &crate::object_program::ObjectPass, fitted: bool) -> Option<Atmosphere> {
    if a[6][1..] != [0.0; 3] {
        let lit = pass.program.pixel_options.sun_receive && crate::object_program::reads_body_light(&pass.implementation);
        if fitted || (!lit && !reflects(pass)) {
            a[6][1..].fill(0.0);
            return (a[1][3] >= 0.0).then_some(a);
        }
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
    let mut rows = get().filter(|rows| rows[1][3] >= 0.0)?;
    rows[6][1..].fill(0.0);
    Some(rows)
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
    // Sorted glass supplies its own coverage. A sky-only adjustment
    // changes the source radiance while the destination stays lit once.
    if a[1][3] < 0.0 && a[6][1..] != [0.0; 3] && c.operation == BlendOperation::Add
        && c.dst_factor == BlendFactor::OneMinusSrcAlpha && matches!(c.src_factor, BlendFactor::One | BlendFactor::SrcAlpha)
    {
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
/// both stages. The air and optional body grid interpolate after skinning.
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
    // Only the ordinary xyz position streams supply model coordinates.
    // Packed normals, window positions and a missing v0 keep their output.
    let local = if source.contains("@location(0) v0: vec4f")
        && !source.contains("vec4f(v0.xy, 0.0, v0.z)")
        && !source.contains("v0.xy * xvs.ui_transform")
    {
        "v0.xyz"
    } else if source.contains("@location(0) v0: vec4i") {
        "vec3f(v0.xyz)"
    } else {
        ""
    };
    let (varying, point, colour) = if local.is_empty() {
        ("", String::new(), "r.color.rgb")
    } else {
        (
            "\n    @location(11) model_point: vec3f,",
            format!("\n    out.model_point = {local} * object_view_row(170).xyz + object_view_row(171).xyz;"),
            "object_form(r.color.rgb, v.model_point, xps.formation.x)",
        )
    };
    let body = source
        .replacen(FOG, &format!("{FOG}\n    @location(9) extinction: vec3f,\n    @location(10) inscatter: vec3f,{varying}"), 1)
        .replacen(GRID, "stipple_scale: vec2u,\n    atmosphere: SurfaceAtmosphere,\n    formation: vec4f,", 1)
        .replacen(POSITION, &format!("{POSITION}\n    let air = object_scatter(xps.atmosphere, o.pos);\n    out.extinction = air.extinction;\n    out.inscatter = air.inscatter;{point}"), 1)
        .replacen(OUTPUT, &format!("return XpsOut(vec4f(surface_display({colour}, v.extinction, v.inscatter), r.color.a), depth);"), 1);
    Ok(format!(
        "{WGSL}\nfn object_view_row(i: i32) -> vec4f {{ return {row}; }}\n{vertex}\n{body}"
    ))
}

#[cfg(all(test, feature = "gpu"))]
#[path = "surface_fog_tests.rs"]
mod tests;
