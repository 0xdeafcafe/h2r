//! Halo 3's water (`rmw `) as the water pack holds it
//! (docs/engine/native-render/water.md; the decode in
//! docs/games/h3/notes/2026-12-06-water-shader-evidence.md).
//!
//! | Halo 3 | Pack |
//! |---|---|
//! | a cluster mesh's water parts (`is_water_surface`) and its water vertex stream ([`geometry::Mesh::water`]) | a [`Surface`] per part: its triangles over the vertices they name, each with its nine water values; the part leaves the structure ([`split`]) |
//! | an instance mesh's water parts | the same, then moved by the placement ([`place`]) |
//! | `rmw ` categories | [`Options`]; a pick no decode covers refuses the look ([`ACCEPTED`]) |
//! | `postprocess[0]` float constants | [`Look::params`] by name ([`look`]) |
//! | `parameters[].animated_parameters` whose function moves (its first two values differ) | the periods of `time_warp`, `time_warp_aux`; the scroll a second of the slope, foam and foam detail maps' offsets (**S**: every function read as a ramp from its first to its second value over its period); another moving one is named |
//! | `skya` `underwater_settings` (`name`, `murkiness`, `fog_color`) | [`wp::Underwater`] per element, in the sky's order ([`underwater_settings`]) |
//! | `sddt` `water_instances` (`planes`, `flow`, `flow_slope`) of every structure design | a [`Volume`] each, in the underwater setting of its name ([`volumes`], [`in_settings`]); its flow as the engine reads it ([`velocity`]) |
//! | the seven maps | [`MapRef`]s by texture pack key; arrays and the cube stacked ([`stacked`]); `v8u8` biased by 128 |

use std::collections::BTreeMap;
use std::io::{Read, Seek};

use level_packs::texture_pack::{Curve, Format as PackFormat, Texture};
use level_packs::water_pack::{self as wp, Layout, Look, MapRef, Options, RippleDefinition, RippleMaterial, Ripples, Surface, Vertex, Volume, map, param};
use h3_map::FourCc;
use h3_map::bitmap::{Bitmap, Format, Kind, Level, Pages, read_levels};
use h3_map::resource::MapSet;
use h3_map::{H3Map, TagId};
use h3_tags::shader::map_key;

use crate::geometry::{self, MeshDef};
use crate::structure::Placement;
use crate::{Result, invalid};

/// The water render method group.
pub const RMW: &str = "rmw ";

/// The ripple pattern array (`water_ripples`, 3 slices of 256 x 256
/// `a8r8g8b8`): fixed by the engine, named by no tag
/// (docs/games/h3/notes/2026-12-09-h3-water-ripple-underwater.md, "Pattern
/// bitmap and authoring").
pub const RIPPLE_PATTERN: &str = r"levels\shared\bitmaps\nature\water\water_ripples";

/// The global materials whose ripples the pack carries: the liquid ones.
pub const RIPPLE_MATERIAL_PREFIX: &str = "liquid_";

/// The `water_ripple_*` slots of [`crate::materials::Material::sweeteners`]
/// (small, medium, large).
const RIPPLE_SLOTS: [usize; 3] = [14, 15, 16];

/// The options each category may pick: Valhalla's `riverworld_water_rough`
/// decode (its vertex and pixel microcode), widened by the render method
/// definition's option data (`shaders\water`, each option's `rmop`
/// parameters; docs/games/h3/notes/2026-12-06-water-shader-evidence.md,
/// "Options of the other maps"): `watercolor` `pure` reads only
/// `water_color_pure`, `bankalpha` `paint` only the colour map's alpha.
/// Another pick refuses the look.
pub const ACCEPTED: &[(&str, &[&str])] = &[
    ("waveshape", &["default", "bump"]),
    ("watercolor", &["texture", "pure"]),
    ("reflection", &["static"]),
    ("refraction", &["dynamic"]),
    ("bankalpha", &["none", "depth", "paint"]),
    ("appearance", &["default"]),
    ("global_shape", &["none", "paint", "depth"]),
    ("foam", &["none", "auto", "paint", "both"]),
];

/// A water surface of a structure, named by its render method.
#[derive(Clone, Debug, PartialEq)]
pub struct WaterSurface {
    /// The render method's path.
    pub method: String,
    /// Its triangles and vertices; `look` is set when packed.
    pub surface: Surface,
}

/// Takes `mesh`'s water parts (`def`'s `is_water_surface` parts, in
/// order) out of it as surfaces of cluster `cluster`, lit from `page`:
/// each part's triangles over the vertices they name, renumbered, each
/// with its water values. `method` names a part's render method. A mesh
/// without water streams keeps its water parts.
pub fn split(
    mesh: &mut geometry::Mesh,
    def: &MeshDef,
    cluster: u32,
    page: Option<u32>,
    method: &dyn Fn(i16) -> String,
) -> Result<Vec<WaterSurface>> {
    if mesh.water.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut k = 0;
    for d in &def.parts {
        if !d.water {
            k += 1;
            continue;
        }
        let part = mesh.parts.remove(k);
        let mut index: BTreeMap<u32, u32> = BTreeMap::new();
        let mut vertices = Vec::new();
        let mut triangles = Vec::with_capacity(part.triangles.len());
        for t in &part.triangles {
            let mut tri = [0u32; 3];
            for (c, &v) in tri.iter_mut().zip(t) {
                *c = match index.get(&v) {
                    Some(&i) => i,
                    None => {
                        let src = &mesh.vertices[v as usize];
                        let water = mesh.water.get(v as usize).copied().flatten().ok_or_else(|| {
                            invalid(format!("water part vertex {v} has no water vertex"))
                        })?;
                        let i = vertices.len() as u32;
                        vertices.push(Vertex {
                            position: src.position,
                            uv: src.texcoord,
                            normal: src.normal,
                            tangent: src.tangent,
                            binormal: src.binormal,
                            lightmap: src.lightmap.unwrap_or([0.0; 2]),
                            water,
                        });
                        index.insert(v, i);
                        i
                    }
                };
            }
            triangles.push(tri);
        }
        let page = match page {
            Some(p) if mesh.vertices.iter().all(|v| v.lightmap.is_some()) => p as i32,
            _ => -1,
        };
        out.push(WaterSurface { method: method(part.material), surface: Surface { look: 0, page, cluster, vertices, triangles } });
    }
    Ok(out)
}

/// Moves instance `surfaces` (from [`split`] over a definition's mesh) to
/// the placement `place`, as the placement bakes the instance's other
/// parts: positions by [`Placement::point`], the frame turned by its basis,
/// the depth below the surface (water value 1) and the scale. A mirrored
/// basis (a negative determinant) turns each triangle's winding back. The
/// amplitude and the shape coordinates (water values 0, 6, 7) stay as
/// stored (**S**: the definition's own).
pub fn place(surfaces: &mut [WaterSurface], place: &Placement) {
    let [f, l, u] = place.basis;
    let det = f[0] * (l[1] * u[2] - l[2] * u[1]) - f[1] * (l[0] * u[2] - l[2] * u[0]) + f[2] * (l[0] * u[1] - l[1] * u[0]);
    for s in surfaces {
        for v in &mut s.surface.vertices {
            v.position = place.point(v.position);
            v.normal = place.direction(v.normal);
            v.tangent = place.direction(v.tangent);
            v.binormal = place.direction(v.binormal);
            v.water[1] *= place.scale;
        }
        if det < 0.0 {
            for t in &mut s.surface.triangles {
                t.swap(1, 2);
            }
        }
    }
}

/// One animated value of a render method: its parameter, its type
/// (0 value, 5 translation x, 6 translation y), its period and the
/// first two values of its function.
#[derive(Clone, Debug, PartialEq)]
pub struct Animated {
    pub parameter: String,
    pub kind: i64,
    pub period: f32,
    pub from: f32,
    pub to: f32,
}

/// The water look of render method `id`, the maps it names (path,
/// layout) and what it could not carry, named. `Err` for a pick
/// [`ACCEPTED`] does not hold or a value the picks read that the
/// template does not give.
pub fn look<R: Read + Seek>(m: &mut H3Map<R>, id: TagId) -> std::result::Result<(Look, Vec<(String, Layout)>, Vec<String>), String> {
    let name = m.tag_name(id).unwrap_or("").to_owned();
    let rm = crate::shader::read(m, id).map_err(|e| e.to_string())?;
    if rm.group != FourCc::new(RMW).expect("fourcc") {
        return Err(format!("{:?} is not a water method", rm.group));
    }
    let tag = m.read_typed(id).map_err(|e| e.to_string())?;
    let mut animated = Vec::new();
    for p in tag.root.block("parameters").unwrap_or(&[]) {
        let parameter = m.string_id(p.int("parameter_name").unwrap_or(0) as u32).unwrap_or("").to_owned();
        for a in p.block("animated_parameters").unwrap_or(&[]) {
            let f = a.data("animation_function").map(|d| d.data.clone()).unwrap_or_default();
            let at = |o: usize| f.get(o..o + 4).map(|b| f32::from_be_bytes(b.try_into().expect("4")));
            let from = at(4).unwrap_or(0.0);
            // Function kind 1 is a constant (a value, or a colour packed
            // in its own bytes): it holds still.
            let to = if f.first() == Some(&1) { from } else { at(8).unwrap_or(0.0) };
            animated.push(Animated {
                parameter: parameter.clone(),
                kind: a.int("type").unwrap_or(-1),
                period: a.float("time_period").unwrap_or(0.0),
                from,
                to,
            });
        }
    }
    let address: Vec<i64> = tag
        .root
        .block("postprocess")
        .and_then(|p| p.first())
        .and_then(|p| p.block("textures"))
        .unwrap_or(&[])
        .iter()
        .map(|t| t.int("address_mode").unwrap_or(0))
        .collect();
    let floats: Vec<(String, [f32; 4])> = rm.params.floats.clone();
    let textures: Vec<(String, Option<String>, i64)> = rm
        .params
        .textures
        .iter()
        .enumerate()
        .map(|(i, (n, p, _))| (n.clone(), p.clone(), address.get(i).copied().unwrap_or(0)))
        .collect();
    let (look, maps, losses) = build(&name, &rm.picks, &floats, &textures, &animated)?;
    Ok((look, maps, losses))
}

/// [`look`] from what the tag gives: the picks, the float constants by
/// name, the textures (name, path, address mode) and the animated values.
pub fn build(
    name: &str,
    picks: &[(String, String)],
    floats: &[(String, [f32; 4])],
    textures: &[(String, Option<String>, i64)],
    animated: &[Animated],
) -> std::result::Result<(Look, Vec<(String, Layout)>, Vec<String>), String> {
    let pick = |c: &str| picks.iter().find(|(pc, _)| pc == c).map_or("", |(_, o)| o.as_str());
    for (category, allowed) in ACCEPTED {
        if !allowed.contains(&pick(category)) {
            return Err(format!("{category}={}: no decode of the water shader covers it", pick(category)));
        }
    }
    if let Some((c, o)) = picks.iter().find(|(c, _)| !ACCEPTED.iter().any(|(a, _)| a == c)) {
        return Err(format!("{c}={o}: a water category no decode covers"));
    }
    let options = Options {
        global_shape: match pick("global_shape") {
            "paint" => 1,
            "depth" => 2,
            _ => 0,
        },
        foam: match pick("foam") {
            "auto" => 1,
            "paint" => 2,
            "both" => 3,
            _ => 0,
        },
        reflection: 1,
        refraction: 1,
        bank_alpha: match pick("bankalpha") {
            "none" => 0,
            "paint" => 2,
            _ => 1,
        },
        watercolor: match pick("watercolor") {
            "pure" => 0,
            _ => 1,
        },
        // The tag's `no_dynamic_lights` is a bit of the postprocess's
        // `boolean_constants` by the template's register (**G**: not
        // decoded yet), so a look takes the lights.
        no_dynamic_lights: false,
        cube_reflection: false,
    };
    let float = |n: &str| floats.iter().find(|(f, _)| f == n).map(|(_, v)| *v);
    let need = |n: &str| float(n).ok_or_else(|| format!("the template gives no {n}"));
    let mut params = [0.0f32; param::COUNT];
    let mut set = |at: usize, v: &[f32]| params[at..at + v.len()].copy_from_slice(v);
    let x = |n: &str| need(n).map(|v| v[0]);
    let bump = pick("waveshape") == "bump";
    if bump {
        // The shared vertex program still divides distance by its damping
        // input. This option's template routes only the two category
        // constants to the vertex stage. Read the method's fixed value.
        let damping = "wave_visual_damping_distance";
        let distance = float(damping)
            .map(|v| v[0])
            .or_else(|| animated.iter().find(|a| a.parameter == damping && a.kind == 0 && a.from == a.to).map(|a| a.from))
            .filter(|v| v.is_finite() && *v > 0.0)
            .ok_or_else(|| format!("bump water requires a positive fixed {damping}"))?;
        set(param::WAVE_VISUAL_DAMPING_DISTANCE, &[distance]);
        set(param::DISPLACEMENT_XFORM, &need("bump_map")?);
        set(param::SLOPE_XFORM, &need("bump_detail_map")?);
    } else {
        set(param::SLOPE_RANGE, &[x("slope_range_x")?, x("slope_range_y")?]);
        set(param::DISPLACEMENT_XFORM, &need("wave_displacement_array")?);
        set(param::SLOPE_XFORM, &need("wave_slope_array")?);
        set(param::DETAIL_SLOPE_SCALE, &[x("detail_slope_scale_x")?, x("detail_slope_scale_y")?, x("detail_slope_scale_z")?]);
        set(param::DETAIL_SLOPE_STEEPNESS, &[x("detail_slope_steepness")?]);
        set(param::DISPLACEMENT_RANGE, &[x("displacement_range_x")?, x("displacement_range_y")?, x("displacement_range_z")?]);
        set(param::WAVE_HEIGHT, &[x("wave_height")?, x("wave_height_aux")?]);
        set(param::CHOPPINESS, &[x("choppiness_forward")?, x("choppiness_backward")?, x("choppiness_side")?]);
        set(param::WAVE_VISUAL_DAMPING_DISTANCE, &[x("wave_visual_damping_distance")?]);
        set(param::MINIMAL_WAVE_DISTURBANCE, &[x("minimal_wave_disturbance")?]);
    }
    if options.global_shape == 2 {
        set(param::GLOBALSHAPE_INFLUENCE_DEPTH, &[x("globalshape_infuence_depth")?]);
    }
    if options.watercolor == 1 {
        set(param::WATERCOLOR_COEFFICIENT, &[x("watercolor_coefficient")?]);
    } else {
        // The pure option has no coefficient: the colour is drawn as given.
        set(param::WATERCOLOR_COEFFICIENT, &[1.0]);
        set(param::WATER_COLOR_PURE, &need("water_color_pure")?[..3]);
    }
    if options.bank_alpha == 1 {
        set(param::BANKALPHA_INFLUENCE_DEPTH, &[x("bankalpha_infuence_depth")?]);
    }
    for (at, n) in [
        (param::REFLECTION_COEFFICIENT, "reflection_coefficient"),
        (param::SUNSPOT_CUT, "sunspot_cut"),
        (param::SHADOW_INTENSITY_MARK, "shadow_intensity_mark"),
        (param::REFRACTION_TEXCOORD_SHIFT, "refraction_texcoord_shift"),
        (param::WATER_MURKINESS, "water_murkiness"),
        (param::REFRACTION_EXTINCT_DISTANCE, "refraction_extinct_distance"),
        (param::REFRACTION_DEPTH_DOMINANT_RATIO, "refraction_depth_dominant_ratio"),
        (param::FRESNEL_COEFFICIENT, "fresnel_coefficient"),
    ] {
        set(at, &[x(n)?]);
    }
    set(param::WATER_DIFFUSE, &need("water_diffuse")?[..3]);
    if options.foam != 0 {
        set(param::FOAM_XFORM, &need("foam_texture")?);
        set(param::FOAM_DETAIL_XFORM, &need("foam_texture_detail")?);
    }
    // The foam_paint option binds the shape map and the two foam maps.
    // Only foam_auto and foam_both declare the height curve.
    if matches!(options.foam, 1 | 3) {
        set(param::FOAM_HEIGHT, &[x("foam_height")?, x("foam_pow")?]);
    }
    let mut losses = Vec::new();
    for a in animated {
        // A parameter's value is an animated entry too: a function from
        // a value to the same one (Valhalla's `wave_height`, period 5)
        // holds still.
        if a.from == a.to {
            continue;
        }
        // A method can retain authoring parameters for inactive options.
        // Never let a stale array animation overwrite a normal's scroll.
        if bump && matches!(a.parameter.as_str(), "wave_displacement_array" | "wave_slope_array" | "time_warp" | "time_warp_aux") {
            continue;
        }
        let span = a.to - a.from;
        let scroll = if a.period > 0.0 { span / a.period } else { 0.0 };
        let slot = match (a.parameter.as_str(), a.kind) {
            ("bump_map", 5) if bump => Some(param::NORMAL_SCROLL),
            ("bump_map", 6) if bump => Some(param::NORMAL_SCROLL + 1),
            ("bump_detail_map", 5) if bump => Some(param::SLOPE_SCROLL),
            ("bump_detail_map", 6) if bump => Some(param::SLOPE_SCROLL + 1),
            ("time_warp", 0) => Some(param::TIME_WARP_PERIOD),
            ("time_warp_aux", 0) => Some(param::TIME_WARP_AUX_PERIOD),
            ("wave_displacement_array", 5) => Some(param::DISPLACEMENT_SCROLL),
            ("wave_displacement_array", 6) => Some(param::DISPLACEMENT_SCROLL + 1),
            ("wave_slope_array", 5) => Some(param::SLOPE_SCROLL),
            ("wave_slope_array", 6) => Some(param::SLOPE_SCROLL + 1),
            ("foam_texture", 5) => Some(param::FOAM_SCROLL),
            ("foam_texture", 6) => Some(param::FOAM_SCROLL + 1),
            ("foam_texture_detail", 5) => Some(param::FOAM_DETAIL_SCROLL),
            ("foam_texture_detail", 6) => Some(param::FOAM_DETAIL_SCROLL + 1),
            _ => None,
        };
        match slot {
            Some(at) if at == param::TIME_WARP_PERIOD || at == param::TIME_WARP_AUX_PERIOD => {
                if (a.from, a.to) != (0.0, 1.0) {
                    losses.push(format!("{}: animated from {} to {}, drawn from 0 to 1", a.parameter, a.from, a.to));
                }
                params[at] = a.period;
            }
            Some(at) => params[at] = scroll,
            None => losses.push(format!("{} (animated type {}): not drawn animated", a.parameter, a.kind)),
        }
    }
    let mut maps = [MapRef::default(); wp::MAPS];
    let mut paths = Vec::new();
    for (slot, n, layout, wanted) in [
        (map::DISPLACEMENT, "wave_displacement_array", Layout::Array, !bump),
        (map::SLOPE, "wave_slope_array", Layout::Array, !bump),
        (map::DISPLACEMENT, "bump_map", Layout::Flat, bump),
        (map::SLOPE, "bump_detail_map", Layout::Flat, bump),
        // The vertex stage shapes waves with RG. The pixel stage paints
        // foam with B even when depth controls the waves.
        (map::SHAPE, "global_shape_texture", Layout::Flat, options.global_shape == 1 || matches!(options.foam, 2 | 3)),
        // Read as the colour, or for its alpha as the painted bank.
        (map::WATERCOLOR, "watercolor_texture", Layout::Flat, options.watercolor == 1 || options.bank_alpha == 2),
        (map::ENVIRONMENT, "environment_map", Layout::Cube, true),
        (map::FOAM, "foam_texture", Layout::Flat, options.foam != 0),
        (map::FOAM_DETAIL, "foam_texture_detail", Layout::Flat, options.foam != 0),
    ] {
        if !wanted {
            continue;
        }
        let Some((_, path, address)) = textures.iter().find(|(t, ..)| t == n) else {
            return Err(format!("the template gives no {n}"));
        };
        if bump && matches!(slot, map::DISPLACEMENT | map::SLOPE) && (path.is_none() || *address != 0) {
            return Err(format!("bump water requires a wrapping {n} bitmap"));
        }
        let Some(path) = path else {
            losses.push(format!("{n}: no bitmap; drawn as the renderer's default"));
            continue;
        };
        // address_mode: 0 wrap; a clamp in either axis clamps.
        let clamp = *address != 0;
        let layers = match layout {
            Layout::Cube => 6,
            Layout::Array => 0,
            _ => 1,
        };
        maps[slot] = MapRef { key: map_key(path), layout, layers, clamp };
        paths.push((path.clone(), layout));
    }
    Ok((Look { name: name.to_owned(), options, params, maps }, paths, losses))
}

/// The water pack of a structure BSP whose structure checksum is
/// `checksum` from its water `surfaces`: one look per render method, in
/// order of first use, and what did not carry, named. A method whose look
/// does not read leaves its surfaces out, named.
pub fn pack<R: Read + Seek>(m: &mut H3Map<R>, checksum: u32, surfaces: &[WaterSurface]) -> (wp::Pack, Vec<String>) {
    let mut out = wp::Pack { structure_checksum: checksum, ..Default::default() };
    let mut losses = Vec::new();
    let mut looks: BTreeMap<String, Option<u16>> = BTreeMap::new();
    if !surfaces.is_empty() {
        match ripples(m) {
            Ok((r, lost)) => {
                out.ripples = Some(r);
                losses.extend(lost);
            }
            Err(why) => losses.push(format!("ripples: {why}; the water draws none")),
        }
    }
    for s in surfaces {
        let at = looks.entry(s.method.to_ascii_lowercase()).or_insert_with(|| {
            let id = m.tags_of_group(FourCc::new(RMW).expect("fourcc")).into_iter().find(|&id| m.tag_name(id).is_some_and(|n| n.eq_ignore_ascii_case(&s.method)));
            let read = id.ok_or_else(|| "no such water method in the map".to_owned()).and_then(|id| look(m, id));
            match read {
                Ok((l, _, lost)) => {
                    losses.extend(lost.into_iter().map(|w| format!("{}: {w}", s.method)));
                    out.looks.push(l);
                    Some((out.looks.len() - 1) as u16)
                }
                Err(why) => {
                    losses.push(format!("{}: {why}; its water surfaces are not drawn", s.method));
                    None
                }
            }
        });
        if let Some(look) = *at {
            out.surfaces.push(Surface { look, ..s.surface.clone() });
        }
    }
    match underwater_settings(m) {
        Ok(u) => out.underwater = u,
        Err(why) => losses.push(format!("underwater settings: {why}; the view under water is not fogged")),
    }
    match volumes(m) {
        Ok(v) => in_settings(&mut out.underwater, v),
        Err(why) => losses.push(format!("water volumes: {why}; the water has no bottom, no sides and no flow")),
    }
    (out, losses)
}

/// One underwater setting from its fields: a fog colour short of three
/// values reads zero for the rest.
pub fn underwater_entry(name: &str, murkiness: f32, fog_color: &[f32]) -> wp::Underwater {
    wp::Underwater { name: name.to_owned(), murkiness, fog_color: std::array::from_fn(|k| fog_color.get(k).copied().unwrap_or(0.0)), volumes: Vec::new() }
}

/// The speed of level water that flows, world units a second, and what a
/// slope of a right angle adds (Halo 3's `default.xex`, 0x8274b548 and
/// 0x8274b54c, read by the volume test at 0x821b9f00).
pub const LEVEL_FLOW: f32 = 0.5;
pub const STEEP_FLOW: f32 = 3.0;

/// How fast a volume's water runs, world units a second: its `flow` is a
/// direction of length 1 (or none, for still water), and `slope` is how
/// steeply it falls, in radians.
pub fn velocity(flow: [f32; 3], slope: f32) -> [f32; 3] {
    let speed = LEVEL_FLOW + STEEP_FLOW * slope * std::f32::consts::FRAC_2_PI;
    flow.map(|d| d * speed)
}

/// The volumes of water of every structure design of the map (`sddt`), by
/// name. The structures of a map are in one world space, so each water
/// pack holds them all; one that two designs repeat is held once.
pub fn volumes<R: Read + Seek>(m: &mut H3Map<R>) -> Result<Vec<(String, Volume)>> {
    let sddt = FourCc::new("sddt").ok_or_else(|| invalid("fourcc"))?;
    let mut out: Vec<(String, Volume)> = Vec::new();
    for id in m.tags_of_group(sddt) {
        let tag = m.read_typed(id)?;
        let names: Vec<String> = tag
            .root
            .block("water_names")
            .unwrap_or(&[])
            .iter()
            .map(|n| m.string_id(n.int("name").unwrap_or(0) as u32).map(str::to_owned).unwrap_or_default())
            .collect();
        for (i, w) in tag.root.block("water_instances").unwrap_or(&[]).iter().enumerate() {
            let missing = |what: &str| invalid(format!("water volume {i} has no {what}"));
            let flow: [f32; 3] = w.floats("flow").and_then(|f| f.try_into().ok()).ok_or_else(|| missing("flow"))?;
            let planes = w
                .block("planes")
                .ok_or_else(|| missing("planes"))?
                .iter()
                .map(|p| p.floats("plane").and_then(|f| <[f32; 4]>::try_from(f).ok()).ok_or_else(|| missing("plane")))
                .collect::<Result<Vec<_>>>()?;
            let name = w.int("name_index").and_then(|k| names.get(usize::try_from(k).ok()?)).cloned().unwrap_or_default();
            let volume = Volume { planes, flow: velocity(flow, w.float("flow_slope").unwrap_or(0.0)) };
            if !out.iter().any(|(_, held)| *held == volume) {
                out.push((name, volume));
            }
        }
    }
    Ok(out)
}

/// Puts each of `volumes` in the setting of its name. One the sky has no
/// setting for gets one with no fog.
pub fn in_settings(settings: &mut Vec<wp::Underwater>, volumes: Vec<(String, Volume)>) {
    for (name, volume) in volumes {
        let at = settings.iter().position(|s| s.name.eq_ignore_ascii_case(&name)).unwrap_or_else(|| {
            settings.push(underwater_entry(&name, 0.0, &[]));
            settings.len() - 1
        });
        settings[at].volumes.push(volume);
    }
}

/// Puts the map's volumes of water in `pack` in place of those it holds,
/// its surfaces and looks left as they are: what an import redoes for a
/// pack made before the volumes.
pub fn renew_volumes<R: Read + Seek>(m: &mut H3Map<R>, pack: &mut wp::Pack) -> Result<()> {
    let volumes = volumes(m)?;
    // A setting made for volumes alone goes with them.
    pack.underwater.retain(|s| s.volumes.is_empty() || s.murkiness > 0.0);
    for s in &mut pack.underwater {
        s.volumes.clear();
    }
    in_settings(&mut pack.underwater, volumes);
    Ok(())
}

/// The map's underwater settings: the `underwater_settings` block of its
/// sky (`skya`), element by element. A map with no sky has none. More than
/// one sky is an error (which of them the camera reads is not known).
pub fn underwater_settings<R: Read + Seek>(m: &mut H3Map<R>) -> Result<Vec<wp::Underwater>> {
    let skya = FourCc::new("skya").ok_or_else(|| invalid("fourcc"))?;
    let all = m.tags_of_group(skya);
    let id = match all.as_slice() {
        [] => return Ok(Vec::new()),
        [one] => *one,
        many => return Err(invalid(format!("the map has {} sky_atmosphere tags, not one", many.len()))),
    };
    let tag = m.read_typed(id)?;
    let mut out = Vec::new();
    for s in tag.root.block("underwater_settings").unwrap_or(&[]) {
        let sid = s.int("name").unwrap_or(0) as u32;
        let name = if sid == 0 { String::new() } else { m.string_id(sid).map(str::to_owned).unwrap_or_default() };
        out.push(underwater_entry(&name, s.float("murkiness").unwrap_or(0.0), s.floats("fog_color").unwrap_or(&[])));
    }
    Ok(out)
}

/// The ripple definition `name` from the bytes of its tag: the root
/// struct of a `rwrd` is 0x4c bytes, a big-endian flags word at 0 and eight
/// floats from 4 (their fields are named `unknown_0` to `unknown_7` in the
/// pack; the rest of the root and the sound sweetener blocks after it are
/// not carried). A definition is one entry. The tags sit one after another
/// in a map (`default_small`, `_medium`, `_large` are neighbours), so
/// bytes past the tag's own root are another tag's, never more entries.
/// `Err` for a tag shorter than the word and the eight floats, or a float
/// that is not finite.
pub fn ripple_definition(name: &str, bytes: &[u8]) -> std::result::Result<RippleDefinition, String> {
    let word = bytes.get(0..4).ok_or_else(|| format!("{name}: a tag shorter than its flags word"))?;
    let header = u32::from_be_bytes(word.try_into().expect("4"));
    let f = bytes.get(4..4 + 32).ok_or_else(|| format!("{name}: no eight floats after the flags word"))?;
    let e: [f32; 8] = std::array::from_fn(|i| f32::from_be_bytes(f[i * 4..i * 4 + 4].try_into().expect("4")));
    if e.iter().any(|f| !f.is_finite()) {
        return Err(format!("{name}: a value is not finite"));
    }
    Ok(RippleDefinition { name: name.to_owned(), header, entries: vec![e] })
}

/// The map's ripple data and what did not carry: the pattern array and,
/// for each liquid global material (inheritance applied) that names a
/// `water_ripple_*` tag, the definitions of its three sizes. A definition
/// that does not read leaves its size out, named; `Err` says why the map
/// gives no ripples at all.
pub fn ripples<R: Read + Seek>(m: &mut H3Map<R>) -> std::result::Result<(Ripples, Vec<String>), String> {
    let bitm = FourCc::new("bitm").expect("fourcc");
    if m.find_tag(RIPPLE_PATTERN, bitm).is_none() {
        return Err("the map has no water_ripples bitmap".into());
    }
    let mut globals = crate::materials::read_globals(m).map_err(|e| e.to_string())?;
    crate::materials::inherit(&mut globals);
    let mut out = Ripples { pattern: MapRef { key: map_key(RIPPLE_PATTERN), layout: Layout::Array, layers: 0, clamp: true }, ..Default::default() };
    let mut losses = Vec::new();
    let mut by_name: BTreeMap<String, Option<u16>> = BTreeMap::new();
    for g in globals.iter().filter(|g| g.name.starts_with(RIPPLE_MATERIAL_PREFIX)) {
        let mut sizes = [None; 3];
        for (size, &slot) in sizes.iter_mut().zip(&RIPPLE_SLOTS) {
            let Some((_, id)) = g.sweeteners[slot] else { continue };
            let Some(name) = m.tag_name(id).map(str::to_owned) else { continue };
            let at = match by_name.get(&name) {
                Some(&at) => at,
                None => {
                    let read = m.read_tag(id).map_err(|e| format!("{name}: {e}")).and_then(|bytes| ripple_definition(&name, &bytes));
                    let at = match read {
                        Ok(d) => {
                            out.definitions.push(d);
                            Some((out.definitions.len() - 1) as u16)
                        }
                        Err(why) => {
                            losses.push(format!("ripples: {why}; the water draws no ripple of it"));
                            None
                        }
                    };
                    by_name.insert(name, at);
                    at
                }
            };
            *size = at;
        }
        if sizes.iter().any(Option::is_some) {
            out.materials.push(RippleMaterial { name: g.name.clone(), sizes });
        }
    }
    if out.materials.is_empty() {
        return Err("no liquid material names a water ripple that reads".into());
    }
    Ok((out, losses))
}

/// The levels of a stacked texture from per-slice base levels `slices`
/// (each `side` x `side` RGBA8): level 0 the slices stacked down, then
/// each smaller level the 2x2 box mean of the one before, per slice,
/// down to one texel a slice (docs/engine/native-render/water.md, "The
/// water pack").
pub fn stacked(side: u32, slices: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut levels = vec![slices.concat()];
    let mut cur: Vec<Vec<u8>> = slices.to_vec();
    let mut s = side as usize;
    while s > 1 {
        let h = s / 2;
        cur = cur
            .iter()
            .map(|sl| {
                let mut o = vec![0u8; h * h * 4];
                for y in 0..h {
                    for x in 0..h {
                        for c in 0..4 {
                            let at = |yy: usize, xx: usize| u32::from(sl[(yy * s + xx) * 4 + c]);
                            let sum = at(2 * y, 2 * x) + at(2 * y, 2 * x + 1) + at(2 * y + 1, 2 * x) + at(2 * y + 1, 2 * x + 1);
                            o[(y * h + x) * 4 + c] = ((sum + 2) / 4) as u8;
                        }
                    }
                }
                o
            })
            .collect();
        s = h;
        levels.push(cur.concat());
    }
    levels
}

/// A level as RGBA8: `v8u8` biased by 128 (u in red, v in green, blue 0,
/// alpha 255), any other format the reader's decode.
pub fn rgba8(l: &Level) -> std::result::Result<Vec<u8>, String> {
    if l.format == Format::V8U8 {
        return Ok(l.data.chunks_exact(2).flat_map(|t| [t[0].wrapping_add(128), t[1].wrapping_add(128), 0, 255]).collect());
    }
    l.to_rgba8().map_err(|e| e.to_string())
}

/// The bitmap at `path` as a pack texture laid out as `layout`: an array
/// or cube's square slices stacked down one texture, with original mips
/// for interleaved cubes and generated mips ([`stacked`]) for other stacks.
/// Flat maps use the ordinary texture pack path
/// (`crate::textures::texture`).
pub fn texture<R: Read + Seek>(set: &mut MapSet<R>, pages: &mut Pages, path: &str, layout: Layout) -> std::result::Result<(Texture, Format, u8), String> {
    texture_at(set, pages, path, layout, 0)
}

/// An indexed array or cube in the same stacked format. A structure's
/// reflection group stores each of its cubes as a separate bitmap image.
pub(crate) fn texture_at<R: Read + Seek>(set: &mut MapSet<R>, pages: &mut Pages, path: &str, layout: Layout, index: usize) -> std::result::Result<(Texture, Format, u8), String> {
    let id = set.main.find_tag(path, FourCc::new("bitm").expect("fourcc")).ok_or("no such bitmap in the map")?;
    let tag = set.main.read_typed(id).map_err(|e| e.to_string())?;
    let bm = Bitmap::read(&tag).map_err(|e| e.to_string())?;
    let img = bm.images.get(index).ok_or_else(|| format!("no image {index} of {}", bm.images.len()))?.clone();
    let want = match layout {
        Layout::Array => Kind::Array,
        Layout::Cube => Kind::Cube,
        Layout::Flat | Layout::None => return Err("a flat map is the texture pack's".into()),
    };
    if img.kind != want {
        return Err(format!("image {index} is {:?}, expected {want:?}", img.kind));
    }
    if img.width != img.height || !img.width.is_power_of_two() {
        return Err(format!("{}x{} slices, not square powers of two", img.width, img.height));
    }
    let (zone, play) = (set.main.zone().map_err(|e| e.to_string())?, set.main.play().map_err(|e| e.to_string())?);
    let mut levels = read_levels(set, &play, &zone, pages, &bm, id, index).map_err(|e| e.to_string())?;
    let (count, pixels) = if want == Kind::Cube && img.is_interleaved() {
        // The coarsest level is part of the material's roughness response.
        // Upload exactly this range, including a single-level reflection.
        if levels.len() != 6 * (1 + img.mip_count as usize) {
            return Err("incomplete interleaved cube".into());
        }
        let mut pixels = Vec::new();
        for (mip, faces) in levels.chunks_exact(6).enumerate() {
            let side = img.width >> mip;
            let mut layer = Vec::new();
            for (i, face) in faces.iter().enumerate() {
                if (face.level, face.face, face.width, face.height) != (mip as u32, i as u32, side, side) {
                    return Err(format!("invalid cube mip {mip} face {i}"));
                }
                layer.extend(rgba8(face)?);
            }
            pixels.push(layer);
        }
        (6, pixels)
    } else {
        levels.retain(|l| l.level == 0);
        levels.sort_by_key(|l| l.face);
        let count = levels.len();
        if count == 0 || count > 255 || (layout == Layout::Cube && count != 6) {
            return Err(format!("{count} slices"));
        }
        let slices = levels.iter().map(rgba8).collect::<std::result::Result<Vec<_>, _>>()?;
        (count, stacked(img.width, &slices))
    };
    let (curve, _) = crate::textures::curve(img.curve);
    let curve = if img.format == Format::V8U8 { Curve::Linear } else { curve };
    let t = Texture {
        key: h3_tags::shader::frame_key(map_key(path), index as u32),
        width: img.width,
        height: img.height * count as u32,
        format: PackFormat::Rgba8,
        curve,
        levels: pixels,
    };
    Ok((t, img.format, count as u8))
}

#[cfg(test)]
#[path = "water_tests.rs"]
mod tests;
