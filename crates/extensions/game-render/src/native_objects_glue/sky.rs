//! The selected sky uses the first permutation of each region at detail level four.
use super::*;
use frame_scene::{ItemKey, LayerItem, LayerOwner, LayerPass, SceneBuilder};
use gfx::state::{CullMode, RenderStateType};
use native_render::object_program_gpu::{MaterialConstant18, ObjectLayerEntry};
use scene_extract::layout::sky_rows;

const LAYER: u8 = 15;

/// `D3DDCC_DEPTHCLAMP`: the sky renderer `0x0004c690` pushes it to
/// `NV097_SET_ZMIN_MAX_CONTROL` (`0x1d78`, its shadow `0x004075e0`) at
/// its entry and 0 at its exit (`0x0004c9e9`), so the sky's far geometry
/// is clamped to the far plane rather than clipped.
const SKY_DEPTH_CLAMP: u32 = 0x10;

/// The device states the sky's strips inherit: the opaque pass's, no
/// cull, and the depth clamp `0x0004c690` sets around its draws.
pub(super) fn sky_states() -> EntryStates {
    let mut states = opaque_states();
    for (ty, word) in &mut states.0 {
        match *ty {
            RenderStateType::CullMode => *word = CullMode::None.xbox_value(),
            RenderStateType::DepthClipControl => *word = SKY_DEPTH_CLAMP,
            _ => {}
        }
    }
    states
}

pub(super) struct Section {
    pub(super) index: u16,
    /// The section's node map as read from its raw block: a palette
    /// section's rows go through it (`sky_rows::rows_of`), since the
    /// guest's `0x0003e380` that would load it does not run.
    pub(super) node_map: Vec<u8>,
    /// Each sky part: its index, its shader's datum and its pass count. A
    /// part whose shader the map's `clds` tag lists as a painted cloud
    /// layer (by tag index, the datum's low half) fades out over the tag's
    /// blend band while the volumetric layer draws
    /// (`sky_clouds::fade_band_now`; docs/engine/native-render/post/clouds.md,
    /// "The painted clouds").
    parts: Vec<(u8, u32, u8)>,
    /// The section's parts whose material is a stored Halo 3 shader: they
    /// draw through the family's sky stage (`h3_render::objects::
    /// SkyStage`; docs/games/h3/objects.md, "The sky"), not layer 15.
    pub(super) h3: Vec<u8>,
    /// The parts' shaders' tag names, by datum: under the 3D sky the parts
    /// a body was read from (the ring, the planet, the moon) are left out,
    /// the bodies drawn in their place from the same triangles and pictures
    /// (`sky_bodies::hidden_parts`, `native_render::sky_paint`;
    /// docs/engine/native-render/notes/2026-12-07-3d-sky.md, "3b. The
    /// painted art on the bodies").
    names: Vec<(u32, String)>,
}

impl Section {
    /// The parts the layer-15 pass draws: each index and its shader's tag
    /// name (the datum when it has none).
    pub(super) fn drawn(&self) -> Vec<(u8, String)> {
        self.parts
            .iter()
            .map(|&(part, shader, _)| (part, self.names.iter().find(|(id, _)| *id == shader).map_or_else(|| format!("{shader:#010x}"), |(_, n)| n.clone())))
            .collect()
    }

    /// Whether the part with shader `shader` is one of `hidden`'s
    /// (`sky_bodies::names_part`). Nothing else is left out: the dome, its
    /// stars and the painted clouds draw as under the original sky.
    #[cfg(test)]
    fn hides(&self, shader: u32, hidden: &[String]) -> bool {
        !hidden.is_empty() && self.names.iter().any(|(s, n)| *s == shader && native_render::sky_bodies::names_part(hidden, n))
    }

    /// Whether part `shader` is the painted sun's glow or volume
    /// (`sky_bodies::names_painted_sun`).
    fn names_painted_sun(&self, shader: u32) -> bool {
        self.names.iter().any(|(s, n)| *s == shader && native_render::sky_bodies::names_painted_sun(n))
    }

    /// The bodies (bit `i` for body `i`) whose source part `shader` is:
    /// `sources` are the bodies' source part names in body order.
    fn body_mask(&self, shader: u32, sources: &[Option<String>]) -> u32 {
        sources.iter().enumerate().filter_map(|(i, s)| Some((i, s.as_ref()?))).fold(0, |mask, (i, source)| {
            let one = [source.clone()];
            let named = self.names.iter().any(|(s, n)| *s == shader && native_render::sky_bodies::names_part(&one, n));
            mask | (u32::from(named) << i)
        })
    }

    /// Whether part `shader` is one a far item of sky model `mode`
    /// replaces (`sky_far::hides_for`), by the part's whole name.
    fn hidden_for_far(&self, mode: u32, shader: u32) -> bool {
        self.names.iter().any(|(s, n)| *s == shader && native_render::sky_far::hides_for(mode, n))
    }

    /// Whether any of this section's parts is named `name` (a body's
    /// source, `sky_bodies::names_part`).
    fn holds(&self, name: &str) -> bool {
        let one = [name.to_owned()];
        self.names.iter().any(|(_, n)| native_render::sky_bodies::names_part(&one, n))
    }
}

/// The template whose picture stage and combiner terms the 3D sky's
/// bodies draw (`native_render::sky_paint::Look`): every Coagulation sky
/// part's.
const SKY_TEMPLATE: &str = "sky_one_alpha_env";

/// Offers each part of `loaded` (section `section` of sky model `mode`) named
/// for a ring, planet or moon (`sky3d::part_kind`) to the 3D sky's bodies
/// (`native_render::sky_paint`), by its whole identity (model, section, part
/// and shader): its triangles, its picture stage's bitmap and its combiner's
/// tint, read from its resolved material. Under the 3D sky the body read
/// from that part draws in its place from the same triangles and picture,
/// built once a body wears it. A part whose picture does not load or read as
/// its body is said and not offered: its body is not in force
/// (`sky_bodies::set_bodies`) and the sky keeps drawing the original part. A
/// part whose environment term would add (stages 0 and 2 not the additive
/// defaults) is a named gap: its body leaves that term out.
///
/// `generation` is the map load the offers belong to
/// (`native_render::sky_paint::begin_model_in`): they go into the sky model's
/// stage and are put in force only when the whole model has loaded and the
/// map load still owns it; `false` comes back the moment the load is stale,
/// and the caller stops. `None` offers at once (a host with one sky and no
/// map load).
fn offer_paints(opened: &mut Opened, geo: &RenderModelGeometry, loaded: &tags::model::Section, mode: TagId, section: u16, drawn: &[(u8, u32, u8)], family: &mut [h3_render::objects::PartInput], generation: Option<u64>) -> bool {
    let vertices = &loaded.vertices;
    for (index, part) in loaded.geometry.parts.iter().enumerate() {
        let origin = native_render::sky_paint::Origin { model: mode.0, section, part: u8::try_from(index).unwrap_or(u8::MAX) };
        let mesh = family.iter_mut().find(|p| p.section == section && usize::from(p.part) == index);
        if !survey_part(part, mesh.is_some()) { continue; }
        let is_drawn = mesh.is_some() || drawn.iter().any(|(drawn, _, _)| usize::from(*drawn) == index);
        // What became of each part looked at, kept for `render.environment
        // {parts: true}` (`sky_paint::note_part`).
        let note = |shader: &str, kind: &'static str, offered: &'static str, why: &str| {
            native_render::sky_paint::note_part(
                generation,
                native_render::sky_paint::TrailPart { origin, shader: shader.to_owned(), kind, drawn: is_drawn, offered, why: why.to_owned() },
            )
        };
        let material = geo.materials.get(usize::from(part.material));
        let shader = material.map(|m| m.shader.id);
        let name = shader.and_then(|id| opened.map.tags().iter().find(|t| t.id == id).and_then(|t| t.name.clone()));
        // Stored sky meshes are drawn directly by the family. A solar
        // layer follows the clock there and never becomes an analytic ring.
        if let Some(mesh) = mesh {
            let name = name.as_deref().unwrap_or_default();
            mesh.solar_layer = h3_render::sky_sun::solar_layer(name);
            note(name, if mesh.solar_layer == h3_render::sky_sun::Layer::Static { "none" } else { "sun" }, "mesh", "");
            continue;
        }
        if !is_drawn {
            let kind = name.as_deref().map_or("none", |n| trail_kind(n, native_render::sky_paint::names_far_part(n)));
            note(name.as_deref().unwrap_or(""), kind, "skipped", "not drawn (no layer-15 pass draws this part)");
            continue;
        }
        let (Some(_), Some(shader)) = (material, shader) else {
            note("", "none", "skipped", "the part's material is missing");
            continue;
        };
        let Some(name) = name else {
            note("", "none", "skipped", "the part's shader has no tag name");
            continue;
        };
        // A painted part a far item replaces (a carrier, a skyline) is
        // surveyed too, so the item stands where it was painted
        // ([`native_render::sky_paint::offer_far_survey`]); it is no body.
        let far = native_render::sky_paint::names_far_part(&name);
        if sky_light::sky3d::part_kind(&name).is_none() && !far {
            note(&name, "none", "skipped", "not named for a ring, planet or moon and no far item replaces it");
            continue;
        }
        let kind = trail_kind(&name, far);
        let at = |i: u16| vertices.positions.get(usize::from(i)).copied();
        let uv = |i: u16| vertices.texcoords.get(usize::from(i)).copied().unwrap_or([0.0; 2]);
        let mut corners = Vec::new();
        for t in loaded.geometry.part_triangles(part) {
            if let [Some(a), Some(b), Some(c)] = t.map(at) {
                corners.extend([(a, uv(t[0])), (b, uv(t[1])), (c, uv(t[2]))]);
            }
        }
        let (bitmap, look) = picture_stage(opened, shader, &name);
        // The bitmap the part's picture is read from, by its tag name: the
        // identity a preset's `bitmap` is checked against (`SurveyPart::bitmap`).
        let picked = bitmap.or_else(|| native_render::load::base_map(&mut opened.map, shader));
        let bitmap_name = picked.and_then(|id| opened.map.tags().iter().find(|t| t.id == id).and_then(|t| t.name.clone()));
        let image = picked.and_then(|bitmap| native_render::load::decode_first(&mut opened.map, &mut opened.raw.0, bitmap));
        let Some(image) = image else {
            logging::warn!(target: "native_objects", "3D sky: {name}'s picture does not decode; its body is not drawn and the sky keeps the part");
            note(&name, kind, "skipped", "the part's picture is missing or does not decode");
            continue;
        };
        let picture = native_render::sky_paint::Picture { corners: &corners, rgba: &image.rgba, width: image.width, height: image.height };
        if far {
            match generation {
                Some(g) => {
                    if !native_render::sky_paint::offer_far_survey_in(g, origin, &name, &picture, bitmap_name.clone()) {
                        return false;
                    }
                    note(&name, kind, "far_survey", "");
                }
                None => {
                    native_render::sky_paint::offer_far_survey(origin, &name, &picture, bitmap_name.clone());
                    note(&name, kind, "far_survey", "");
                }
            }
        }
        if sky_light::sky3d::part_kind(&name).is_none() {
            continue;
        }
        match native_render::sky_paint::prepare(&name, &picture, look) {
            Ok(read) => {
                let read = read.with_bitmap(bitmap_name);
                match generation {
                    Some(g) => {
                        if !native_render::sky_paint::offer_prepared_in(g, origin, &name, read) {
                            return false;
                        }
                        note(&name, kind, "body", "");
                    }
                    None => {
                        native_render::sky_paint::offer_prepared(origin, &name, read);
                        note(&name, kind, "body", "");
                    }
                }
            }
            Err(why) => {
                logging::warn!(target: "native_objects", "3D sky: no paint for its body, the sky keeps the part: {why}");
                note(&name, kind, "skipped", &format!("no paint for its body: {why}"));
            }
        }
    }
    true
}

/// The kind the trail names a part: its body kind, else `far` for a part a
/// far item replaces, else `none`.
fn trail_kind(name: &str, far: bool) -> &'static str {
    sky_light::sky3d::part_kind(name).map_or(if far { "far" } else { "none" }, |k| k.name())
}

/// Which of a sky part's four texture stages holds its picture, and that
/// stage's bitmap. `template` is the shader template's tag name, `stages`
/// each stage's source, `additive` whether a bitmap is one of the engine's
/// additive stand-ins (`shaders\default_bitmaps\bitmaps\default_additive*`)
/// that stage 0 and 2's environment term holds when it adds nothing.
///
/// `sky_one_alpha_env` (and its `_illum` variant) draws its picture at stage
/// 3; every other sky template, or a part whose stage 3 is a stand-in, holds
/// its picture in the first stage with a bitmap that is not a stand-in. The
/// picture is never the part's base map: a sky shader's base map is not the
/// map its pass samples (Sanctuary's `ring_afternoon` has a black one, which
/// drew nothing).
fn choose_picture(template: &str, stages: [Option<tags_material::TextureSource>; 4], additive: &dyn Fn(TagId) -> bool) -> Option<(usize, TagId)> {
    let order: [usize; 4] = if template.contains(SKY_TEMPLATE) { [3, 1, 0, 2] } else { [0, 1, 2, 3] };
    order.into_iter().find_map(|stage| match stages[stage] {
        Some(tags_material::TextureSource::Bitmap { bitmap, .. }) if !additive(bitmap) => Some((stage, bitmap)),
        _ => None,
    })
}

/// The sky part `shader`'s picture stage bitmap and combiner terms
/// (`sky_one_alpha_env`: stage 3 the picture, `c1` of stage 0 its tint),
/// from the sky layer's passes and implementations ([`choose_picture`] reads
/// each stage). `None` and the plain look for a material that does not
/// resolve or holds no picture, each a named gap.
fn picture_stage(opened: &mut Opened, shader: TagId, name: &str) -> (Option<TagId>, native_render::sky_paint::Look) {
    let plain = native_render::sky_paint::Look::default();
    let material = match opened.lib.material(shader, None) {
        Ok(m) => m,
        Err(e) => {
            logging::warn!(target: "native_objects", "3D sky: {name}'s material does not resolve ({e}); its body wears its base map");
            return (None, plain);
        }
    };
    let template = opened.map.tags().iter().find(|t| t.id == material.template).and_then(|t| t.name.clone()).unwrap_or_default();
    let additive = |id: TagId| {
        opened.map.tags().iter().find(|t| t.id == id).and_then(|t| t.name.as_deref()).is_some_and(|n| n.contains("default_additive") || n.contains("default_bitmaps"))
    };
    let implementations = material
        .layers
        .iter()
        .find(|l| l.layer == usize::from(LAYER))
        .or(material.layers.first())
        .into_iter()
        .flat_map(|l| l.passes.iter())
        .filter_map(|p| p.implementations.first());
    let mut chosen = None;
    for imp in implementations {
        let stages: [Option<tags_material::TextureSource>; 4] = std::array::from_fn(|i| imp.textures[i].map(|t| t.source));
        if let Some((stage, bitmap)) = choose_picture(&template, stages, &additive) {
            chosen = Some((imp, stages, stage, bitmap));
            break;
        }
    }
    let Some((imp, stages, stage, bitmap)) = chosen else {
        logging::warn!(target: "native_objects", "3D sky: {name} ({template}) holds no picture in any stage; its body wears its base map");
        return (None, plain);
    };
    if template.ends_with(SKY_TEMPLATE) {
        // The environment term adds black where its images are the additive
        // defaults.
        for other in [0usize, 2] {
            let quiet = match stages[other] {
                None | Some(tags_material::TextureSource::Default | tags_material::TextureSource::None) => true,
                Some(tags_material::TextureSource::Bitmap { bitmap, .. }) => additive(bitmap) || other == stage,
                Some(_) => false,
            };
            if !quiet {
                logging::warn!(target: "native_objects", "3D sky: {name}'s environment term (stage {other}) is not the additive default; its body leaves it out");
            }
        }
    } else {
        logging::warn!(target: "native_objects", "3D sky: {name} is drawn by {template}, not {SKY_TEMPLATE}; its body wears its picture (stage {stage}) without its other terms");
    }
    let mut look = plain;
    if imp.c1_written & 1 != 0
        && let Ok(def) = shaders::PixelShaderDef::from_bytes(&imp.pixel_shader)
    {
        let argb = def.constant1[0];
        let channel = |shift: u32| ((argb >> shift) & 0xff) as f32 / 255.0;
        look.tint = [channel(16), channel(8), channel(0), channel(24)];
    }
    logging::info!(target: "native_objects", "3D sky: {name} wears its stage {stage} bitmap through tint {:?}", look.tint);
    (Some(bitmap), look)
}

pub(super) fn model_ids(opened: &Opened) -> HashSet<TagId> {
    sky_models(opened).map(|(_, mode)| mode).collect()
}

/// The render models of the map's `sky ` tags that are donors: the tag the
/// preset in force names as its `seed` (`sky_paint::donor_seed`), which Studio
/// copied into a map whose own sky lacks the preset's art. The sky's load
/// offers their parts like any sky's and marks them donors
/// (`sky_paint::mark_donor`), so a body wears their art; the camera never
/// draws one.
pub(super) fn donor_models(opened: &Opened) -> HashSet<TagId> {
    let Some(seed) = native_render::sky_paint::donor_seed() else { return HashSet::new() };
    sky_models(opened)
        .filter(|(tag, _)| tag.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&seed)))
        .map(|(_, mode)| mode)
        .collect()
}

/// Each `sky ` tag of the map with the render model it names.
fn sky_models(opened: &Opened) -> impl Iterator<Item = (&map::Tag, TagId)> {
    opened.map.tags().iter().filter(|tag| tag.group == map::FourCC(*b"sky ")).filter_map(move |tag| {
        let root = tag.location?.address;
        let bytes = opened.ctx.meta.slice(root + 4, 4).expect("sky: render model reference");
        let mode = TagId(u32::from_le_bytes(bytes.try_into().expect("sky: render model datum")));
        (mode != TagId::NULL).then_some((tag, mode))
    })
}

/// The render models of the map's Halo 1 skies: the atmosphere's fog
/// leaves them alone, so the view draws them after its fog's screen pass
/// (`render_bridge::native_objects::Host::sky_draws_after_fog`).
pub(super) fn unfogged_model_ids(opened: &Opened) -> HashSet<TagId> {
    sky_models(opened).filter(|(tag, _)| halo1_sky(tag.name.as_deref())).map(|(_, mode)| mode).collect()
}

/// The prefix of every tag imported from Halo 1 (`h1_store::key::PREFIX`).
const HALO1_PREFIX: &str = "halo1\\";

/// The prefix of every tag imported from Halo 3.
const HALO3_PREFIX: &str = "halo3\\";

/// Whether the `sky ` tag named `name` is a Halo 1 sky: imported under
/// `halo1\` (docs/graphics/retire-d3d-r5.md, "The sky and the fog").
/// Halo 1 draws its outdoor fog on the level's surfaces only, never over
/// the sky (Blood Gulch's blue dome under its 0.4 peach fog stays blue);
/// Halo 2's fog screen pass fogs every pixel at the clear depth, the sky
/// included, at the fog's maximum density.
///
/// A sky imported from Halo 3 is left unfogged too: Halo 3 draws its sky
/// under the sky material's own atmosphere setting or none
/// (docs/games/h3/objects.md, "The sky's atmosphere"), never the level's.
fn halo1_sky(name: Option<&str>) -> bool {
    let prefixed = |prefix: &str| name.and_then(|n| n.get(..prefix.len())).is_some_and(|p| p.eq_ignore_ascii_case(prefix));
    prefixed(HALO1_PREFIX) || prefixed(HALO3_PREFIX)
}

/// The one part kind `0x0004c690` draws: transparent. It skips kinds 0, 5
/// and 1 (`0x0004c836`..`0x0004c84e`), and each pass's strip is drawn
/// only when `0x0013d9f0(kind)` holds (`0x0004c8c3`), which is for kinds 4
/// and 5 alone (its table at `0x0013da18`).
const SKY_PART_KIND: u16 = 4;

/// Whether `0x0004c690` draws part `p`: a transparent part
/// ([`SKY_PART_KIND`]) with a material (`0x0004c81e`). An empty index
/// range draws nothing. Of those it draws the passes of the template's
/// layer 15 only (the mask bit at `0x0004c88a`), which [`load`] reads from
/// the material.
fn sky_part(p: &tags::geometry::Part) -> bool {
    p.kind == SKY_PART_KIND && p.material != u16::MAX && p.index_count != 0
}

/// Stored parts come from the family's actual draw list. The layer-15
/// walk's transparent-only filter would discard opaque sky meshes.
fn survey_part(p: &tags::geometry::Part, stored: bool) -> bool {
    stored || sky_part(p)
}

/// The parts of `section` that fade by elevation this frame, by their
/// section and part (`PlannedDraw::key`), each with its band: those whose
/// shader `band` gives one for (a painted cloud layer crossfading with
/// the volumetric one, `sky_clouds::fade_band_now`).
fn faded_parts(section: &Section, band: impl Fn(u32) -> Option<[f32; 2]>) -> Vec<((u16, u8), [f32; 2])> {
    section.parts.iter().filter_map(|part| band(part.1).map(|b| ((section.index, part.0), b))).collect()
}

/// Uploads sky model `mode`: `read` when the object load's reader read it
/// ahead ([`LoadAhead`]), else read here.
///
/// With `generation` (the map load that owns it) the model's paint is one
/// stage of that load: nothing is surveyed, worn or turned into bodies until
/// the caller commits the whole of it
/// (`native_render::sky_paint::commit_model_in`), and a load that is no
/// longer the current map's stops at its first stale offer with `Err`. With
/// `None` the parts are offered at once (a host with a single sky).
pub(super) fn load(opened: &mut Opened, mode: TagId, read: Option<ReadModel>, device: &wgpu::Device, queue: &wgpu::Queue,
    lit: &mut Option<LitObjects>, h3: &mut Option<h3_render::objects::H3Objects>, generation: Option<u64>) -> Result<Vec<Section>, String> {
    let (mut cpu, _, geo) = match read {
        Some(read) => read?,
        None => load_model(opened, mode).map_err(|e| e.to_string())?,
    };
    // This model's parts are its own survey: the other skies of the map keep
    // theirs, and a reload of this one drops its last.
    match generation {
        Some(g) => {
            if !native_render::sky_paint::begin_model_in(g, mode.0) {
                return Err("the map load that asked for this sky is no longer the current one".into());
            }
        }
        None => native_render::sky_paint::begin_model(mode.0),
    }
    let mut sections = Vec::new();
    let mut drawn_h3 = HashSet::new();
    for region in &geo.regions {
        let Some(section) = region.permutations.first().and_then(|p| p.lod_sections[4]) else { continue };
        let loaded = geo.sections.get(section).ok_or("sky section outside model")?;
        let geometry = &loaded.geometry;
        let mut parts = Vec::new();
        let mut names = Vec::new();
        for (i, p) in geometry.parts.iter().enumerate() {
            if !sky_part(p) { continue; }
            let shader = geo.materials.get(usize::from(p.material)).ok_or("sky part material")?.shader.id;
            if shader == TagId::NULL { continue; }
            // A stored Halo 3 shader's part is the family's ([`Section::h3`]).
            if is_family(&opened.lib, shader) { continue; }
            let material = opened.lib.material(shader, None).map_err(|e| e.to_string())?;
            let Some(layer) = material.layers.iter().find(|l| l.lod == 0 && l.layer == usize::from(LAYER)) else { continue };
            parts.push((u8::try_from(i).map_err(|_| "sky part index")?, shader.0,
                u8::try_from(layer.passes.len()).map_err(|_| "sky pass count")?));
            if let Some(name) = opened.map.tags().iter().find(|t| t.id == shader).and_then(|t| t.name.clone()) {
                names.push((shader.0, name));
            }
        }
        let index = u16::try_from(section).map_err(|_| "sky section index")?;
        if !offer_paints(opened, &geo, loaded, mode, index, &parts, &mut cpu.h3, generation) {
            return Err("the map load that asked for this sky is no longer the current one".into());
        }
        let h3_parts: Vec<u8> = cpu.h3.iter().filter(|p| p.section == index).map(|p| p.part).collect();
        drawn_h3.extend(h3_parts.iter().map(|&p| (index, p)));
        if !parts.is_empty() || !h3_parts.is_empty() {
            sections.push(Section { index, node_map: loaded.node_map.clone(), parts, h3: h3_parts, names });
        }
    }
    // The Halo 3 parts of the sections drawn, uploaded to the family's
    // object pass under the sky model's id.
    cpu.h3.retain(|p| drawn_h3.contains(&(p.section, p.part)));
    if !cpu.h3.is_empty() {
        if let Err(why) = upload_h3(h3, device, queue, mode, std::mem::take(&mut cpu.h3)) {
            logging::warn!(target: "native_objects", "sky model {:#010x}: its halo 3 parts draw nothing: {why}", mode.0);
            for s in &mut sections { s.h3.clear(); }
            sections.retain(|s| !s.parts.is_empty());
        }
    }
    let models = lit.get_or_insert_with(|| LitObjects::new(device));
    if sections.iter().all(|s| s.parts.is_empty()) {
        // The stored mesh has its own stage outside the layer-15 walk.
        if sections.is_empty() {
            logging::info!(target: "native_objects", "sky model {:#010x} has no drawable parts", mode.0);
        }
        return Ok(sections);
    }
    if !models.has(mode.0) {
        if let Some(texture) = &cpu.normalization { models.set_normalization(device, queue, texture); }
        if !models.add_model(device, queue, mode.0, cpu.lit) { return Err("sky geometry or material upload".into()); }
    }
    Ok(sections)
}

/// The sky the ocean's reflection draws on its bound target: the same
/// draws as the view's, recorded under the mirrored view the reflection
/// made (`0x0003bd00` calls `0x00012fa0` for it, then the sky), at the
/// reflection target's guest size.
struct MirroredSky {
    pass: ObjectsPass,
    /// `c[0..12]`: the words `0x00012fa0` loads.
    words: [u32; 48],
}

/// The reflection target's guest size (512 by 256, `Game(0x15)`).
const REFLECTION_SIZE: (u32, u32) = (512, 256);

/// `request` as the mirrored view gives it: its first twelve registers
/// from the reflection's `words`, and the reflection target's guest size.
fn mirrored_view(request: &native_render::program::ViewInputs, words: &[u32; 48]) -> native_render::program::ViewInputs {
    let mut view = *request;
    for (register, row) in view.constants.iter_mut().zip(words.chunks_exact(4)) {
        *register = std::array::from_fn(|i| f32::from_bits(row[i]));
    }
    view.guest_size = REFLECTION_SIZE;
    view
}

impl native_render::stage::Stage for MirroredSky {
    fn name(&self) -> &'static str { "sky_reflection" }

    fn pass(&self) -> Option<native_render::passes::Pass> { Some(native_render::passes::Pass::Sky) }

    fn samples(&self) -> Vec<frame_types::TargetRef> { native_render::stage::Stage::samples(&self.pass) }

    fn record(&mut self, t: &gfx::external::ExternalAttachments, request: &native_render::program::ViewInputs) -> native_render::stage::StageWork {
        let view = mirrored_view(request, &self.words);
        native_render::stage::Stage::record(&mut self.pass, t, &view)
    }
}

/// The ocean's mirror of the open view: the frame's op that, with
/// Reflections at Planar, draws the view's opaque world and objects again
/// on the reflection's target under `words` (the reflection pushes it
/// after binding and clearing the target, before its sky).
pub(super) fn mirror(words: &[u32; 48], height: f32, builder: &mut SceneBuilder) {
    let (_, view) = builder.open().expect("one_frame: ocean mirror view");
    native_render::stage::frame_builder().push(native_render::stage::FrameOp::Mirror {
        view: view.key.view, words: Box::new(*words), height,
    });
}

pub(super) fn draw(glue: &Glue, mem: &dyn GuestMemory, mode: TagId, inputs: frame_scene::LayerInputs, mirror: Option<&[u32; 48]>, builder: &mut SceneBuilder) {
    // The camera's sky, whether or not its draws plan: a sky whose load
    // failed has no parts, so no body of another sky stands over it.
    native_render::sky_paint::select(mode.0);
    let Some((models, _)) = glue.load(mem) else {
        // The selected sky without its model: the map load has it resident
        // (`render_bridge::map_load`), so after it this stops by name;
        // before (a load it did not wait on) the frame is held.
        let state = glue.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = state.as_ref().filter(|s| s.generation == native_map_work::generation()) {
            if s.published.is_none() && Arc::strong_count(&s.job) == 1 {
                // A gap: the sky draws as nothing on this map.
                render_bridge::gap::once(format_args!("one_frame: sky loader for {} finished without resident models", s.name));
                return;
            }
            s.check_held_back("sky models");
        }
        render_bridge::map_load::not_resident("sky", format_args!("sky model {mode:?}"));
        return;
    };
    // The far models the 3D sky preset stands where painted parts were
    // (the ocean's reflection keeps the painted parts, [`plan`]).
    if mirror.is_none() {
        super::far::draw(&models.far, mode, &inputs, builder);
    }
    let Some(sections) = models.skies.get(&mode) else {
        render_bridge::gap::once(format_args!("one_frame: sky model {mode:?} is not loaded"));
        return;
    };
    let sections = match sections {
        Ok(sections) => sections,
        Err(why) => {
            render_bridge::gap::once(format_args!("one_frame: sky model {mode:?}: {why}"));
            return;
        }
    };
    let reader = crate::native_world_glue::ReadMemory(mem);
    if sections.iter().any(|s| !s.h3.is_empty()) {
        match mirror {
            None => draw_h3(&models, mem, mode, sections, builder),
            Some(_) => { render_bridge::gap::once("one_frame: the ocean's reflection leaves out the sky's halo 3 parts"); }
        }
    }
    let rows = |section: &Section| {
        sky_rows::rows_of(&reader, u32::from(section.index), || Ok(section.node_map.clone())).map_err(str::to_owned)
    };
    let pass = match plan(&models, mode, sections, inputs, builder, crate::native_world_glue::pipeline_target(), rows) {
        Ok(Planned::Pass(passes)) => passes,
        Ok(Planned::Nothing) => {
            render_bridge::native_sky::step("no_layer_15_part");
            return;
        }
        Ok(Planned::Held) => {
            render_bridge::native_sky::step("pipeline_held");
            render_bridge::frame_wait::hold("sky");
            return;
        }
        Err(why) => {
            render_bridge::gap::once(format_args!("one_frame: {why}"));
            return;
        }
    };
    // What the frame will issue, for a sky that is in the scene and not on
    // screen (`render.scene`: `sky_pushed`, `sky_draw_<shape>`).
    render_bridge::native_sky::step("pushed");
    for (_, d) in pass.0.iter().flat_map(|run| run.draws.iter()) {
        let s = &d.state;
        render_bridge::native_sky::step(render_bridge::native_sky::draw_shape(
            s.depth_compare, s.depth_write, s.blend.is_some(), s.color_writes.bits(), s.w_clamp));
    }
    let (_, view) = builder.open().expect("one_frame: sky view");
    match mirror {
        None => {
            for run in pass.0 {
                push_objects(u32::from(view.key.view), run);
            }
        }
        // Pushed in order with the reflection's bind and clear, so it
        // draws on the target they bound, run after run.
        Some(words) => {
            // With bodies drawn the reflection lays the live 3D sky after
            // each run, under its own rays (`sky_stage::reflected`), and the
            // painted parts the bodies replace stay out of it.
            let live = !native_render::sky_bodies::drawn().is_empty();
            let masks: Vec<u32> = pass.0.iter().map(|run| run.bodies_after).collect();
            let mut reflected = if live { native_render::frame_graph::sky_stage::reflected(words, &masks) } else { Vec::new() };
            for (n, mut pass) in pass.0.into_iter().enumerate() {
                let extra = std::mem::take(&mut pass.mirror_extra);
                pass.draws.extend(extra);
                // Otherwise the reflection has no bodies: it wears their painted parts.
                let bodies = std::mem::take(&mut pass.mirror_bodies);
                if !live {
                    pass.draws.extend(bodies);
                }
                let slot = frame_types::SlotAt { slot: frame_types::Slot::AfterLights, view: view.key.view };
                native_render::stage::frame_builder().push(native_render::stage::FrameOp::Stage { slot, stage: Box::new(MirroredSky { pass, words: *words }) });
                if let Some(stage) = reflected.get_mut(n).and_then(Option::take) {
                    native_render::stage::frame_builder().push(native_render::stage::FrameOp::Stage { slot, stage });
                }
            }
        }
    }
}

/// What [`plan`] made of the sky.
pub(super) enum Planned {
    /// No part has a layer-15 pass: `0x0004c690` draws nothing.
    Nothing,
    /// A draw's pipeline is still compiling: nothing this frame.
    Held,
    /// The sky's draws, as the objects' late runs (`ViewSlot::Late`).
    Pass(SkyPasses),
}

/// The sky's layer-15 items in the open view of `builder` and their
/// planned draws, with each section's rows from `rows`: what the game's
/// walk ([`draw`], rows from the guest's sky) and a host with no guest
/// ([`super::host::HostSky`], rows from the tags) both draw. `target` is
/// the device and the formats the pipelines are made for. An error names
/// the gap.
pub(super) fn plan(
    models: &Arc<Models>,
    mode: TagId,
    sections: &[Section],
    inputs: frame_scene::LayerInputs,
    builder: &mut SceneBuilder,
    target: (wgpu::Device, wgpu::TextureFormat, wgpu::TextureFormat),
    mut rows: impl FnMut(&Section) -> Result<Vec<frame_scene::Row>, String>,
) -> Result<Planned, String> {
    // This is the sky the camera draws: its parts are the survey and the
    // replacement set, and a switch to it (a BSP or a cinematic with another
    // sky, even one with no part to draw) reads the bodies in force again
    // against them before the set below is taken, so a body whose part this
    // sky lacks is not drawn and the part it hid is not hidden.
    native_render::sky_paint::select(mode.0);
    // Whether the sky's parts take the night's alpha, decided once here and
    // read again by the frame's encoding of the sky stages, so the two never
    // disagree over a lighting that moved between them
    // (`sky_compose::night_planned`).
    let night = native_render::sky_compose::night_sky_now();
    native_render::sky_compose::note_night_planned(night);
    // `0x0004c690` draws a part only when its shader's template has a
    // layer-15 pass (the mask bit tested at `0x0004c88a`), so a sky with
    // none draws nothing there either: the frame keeps its clear behind
    // it. The load said so once ([`load`]).
    if sections.iter().all(|s| s.parts.is_empty()) {
        return Ok(Planned::Nothing);
    }
    let index = builder.push_layer(LayerPass {
        layer: LAYER, stencil_off: false, texaccum: false, items: 0..0, remainder: 0, inputs,
    }).expect("one_frame: sky material pass");
    let mut slot = 0;
    // The painted cloud layers that crossfade with the volumetric clouds:
    // drawn with their alpha faded by elevation.
    let mut faded = Vec::new();
    // Under the 3D sky the bodies draw in place of the parts they were read
    // from. The bodies in force are those whose part this sky holds with
    // paint that read (`sky_bodies::set_bodies`), so every part named here is
    // replaced and no body stands over a sky that lacks its part.
    let hidden = native_render::sky_bodies::hidden_parts();
    // The sky's own order: each body draws where its part was, so the parts
    // are cut into runs at the hidden body parts ([`split_runs`]).
    let sources: Vec<Option<String>> = if hidden.is_empty() { Vec::new() } else { native_render::sky_bodies::sources().into_iter().map(|(_, s)| s).collect() };
    let mut parts: Vec<((u16, u8), u32)> = Vec::new();
    // The parts a body replaces, by section and part.
    let mut body_keys: Vec<(u16, u8)> = Vec::new();
    // The parts a far model or structure replaces, by section and part.
    let mut far_keys: Vec<(u16, u8)> = Vec::new();
    for name in &hidden {
        // A body wearing a donor sky's art has no part of this sky to hide:
        // that is the copied art in use, not a gap.
        if !sections.iter().any(|s| s.holds(name)) && !native_render::sky_paint::in_donor(name) {
            render_bridge::gap::once(format_args!(
                "one_frame: 3D sky: no part of sky model {mode:?} is {name}, the body read from it; the body draws over this sky"
            ));
        }
    }
    // The painted sun's glow and volume go with the day (the air's in-scatter
    // is the glow round the sun at night).
    let sun_off = native_render::sky_bodies::painted_sun_off();
    native_render::sky_bodies::note_stars(
        sections.iter().any(|s| s.names.iter().any(|(_, n)| native_render::sky_bodies::names_stars(n))),
    );
    for section in sections.iter().filter(|s| !s.parts.is_empty()) {
        let rows = rows(section).map_err(|why| format!("sky section {} pose: {why}", section.index))?;
        faded.extend(faded_parts(section, sky_clouds::fade_band_now));
        for &(part, shader, passes) in &section.parts {
            let bodies = section.body_mask(shader, &sources);
            parts.push(((section.index, part), bodies));
            // A body's painted part is not drawn in the view (its body is),
            // but a reflection has no bodies: its draws are planned and kept
            // for the mirrors ([`ObjectsPass::mirror_extra`]).
            if bodies == 0 && sun_off && section.names_painted_sun(shader) {
                continue;
            }
            if bodies != 0 {
                body_keys.push((section.index, part));
            } else if section.hidden_for_far(mode.0, shader) {
                // A far item that loaded stands in this painted part's
                // place (`sky_far::hides`): the view leaves it out, a
                // reflection keeps it.
                far_keys.push((section.index, part));
            }
            for pass in 0..passes {
                builder.push_layer_item(LayerItem {
                    slot, owner: LayerOwner::Object(InstanceKey(mode.0)),
                    key: ItemKey { record: 0, shader, section: section.index, part, implementation: 0 },
                    level: 0, pass, model: mode.0, rows: 0..0, lighting: None,
                    flags: PartFlags::STRIP | PartFlags::STENCIL_MARK, subparts: None, refusal: None, prt: None,
                }, &rows).expect("one_frame: sky material item");
                slot += 1;
            }
        }
    }
    // The volumetric layer's cover fades in over the band only where a
    // painted layer of this sky fades out.
    sky_clouds::note_fading(!faded.is_empty());
    let (scene, _) = builder.open().expect("one_frame: sky view");
    let pass = &scene.layer_passes[index as usize];
    // Layer fifteen never binds the layer-one/bloom material constant.
    let entry = ObjectLayerEntry { states: sky_states(), c18: MaterialConstant18::new([0.; 4], None, None) };
    let mut draws = Vec::new();
    let mut body_draws = Vec::new();
    // The painted parts the far items replace: a reflection draws them.
    let mut far_painted = Vec::new();
    // At night under the 3D sky the bodies are laid last, through the alpha
    // the sky's parts leave of them (`sky_compose::survive_state`, `night`
    // above).
    {
        let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
        let lit = lit.as_mut().ok_or("sky GPU geometry is not uploaded")?;
        for item in scene.items_of(pass) {
            let planned = lit.plan_layer_item(mode.0, LAYER, scene, pass, item, &entry)
                .map_err(|why| format!("sky {:?} pass {}: {why:?}", item.key, item.pass))?;
            for mut draw in planned {
                draw.sky_fade = faded.iter().find(|(key, _)| *key == draw.key).map(|&(_, band)| band);
                // A body's part draws in the reflections only, as it was
                // planned: no night alpha, whose bodies the reflection lacks.
                if body_keys.contains(&draw.key) {
                    body_draws.push((draw.key, (mode.0, draw)));
                    continue;
                }
                if far_keys.contains(&draw.key) {
                    far_painted.push((mode.0, draw));
                    continue;
                }
                if night {
                    // A part that writes colour alone (an RGB-only cloud)
                    // takes the visibility too: its write mask gains alpha.
                    (draw.state.blend, draw.state.color_writes) = native_render::sky_compose::survive_state(draw.state.blend, draw.state.color_writes);
                }
                draws.push((mode.0, draw));
            }
        }
        let (gpu, colour, depth) = target;
        // The painted parts the reflections wear in place of the bodies and
        // far items are asked for with the rest, so a lake or an ocean finds
        // them compiled when it first draws them rather than a frame or
        // more later. They never hold the view's frame, and a variant that
        // fails here costs only the reflection its painted part.
        let extra: Vec<_> = body_draws.iter().map(|(_, d)| d.clone()).chain(far_painted.iter().cloned()).collect();
        if !extra.is_empty() {
            let _warming = lit.frame_pipeline_states(&gpu, colour, depth, &extra);
        }
        if !lit.frame_pipelines_ready(&gpu, colour, depth, &draws).map_err(|why| format!("sky pipeline: {why}"))? {
            return Ok(Planned::Held);
        }
    }
    // Said once per layout, not per plan.
    if !hidden.is_empty() && layout_changed(mode.0, native_map_work::generation(), &parts) {
        logging::info!(target: "native_objects", "3D sky: the sky's parts in draw order, a body's part as its mask: {parts:?}");
    }
    let runs = split_runs(&parts, draws.into_iter().map(|(m, d)| { let key = d.key; ((m, d), key) }).collect());
    let mut extras = mirror_runs(&parts, body_draws);
    // The far items' painted parts go with the first run.
    let mut far_painted = Some(far_painted);
    Ok(Planned::Pass(SkyPasses(runs.into_iter().enumerate().map(|(n, (draws, bodies_after))| {
        let mirror_bodies = extras.get_mut(n).map(std::mem::take).unwrap_or_default();
        let mirror_extra = if n == 0 { far_painted.take().unwrap_or_default() } else { Vec::new() };
        ObjectsPass { slot: ViewSlot::Late, view: 0, models: Arc::clone(models), draws, mirror_extra, mirror_bodies, texaccum: None, spheres: Default::default(), bodies_after, sky: true }
    }).collect())))
}

/// Whether `parts` differs from the layout last said for sky model `model`
/// in map load `generation` (the first call says yes), so the sky's part
/// order is logged once per layout of each model and load: another sky
/// planned in between (a mirror, a second view, a swap and back) does not
/// make this one say its layout again.
fn layout_changed(model: u32, generation: u64, parts: &[((u16, u8), u32)]) -> bool {
    use std::sync::Mutex;
    type Said = Vec<((u32, u64), Vec<((u16, u8), u32)>)>;
    static SAID: Mutex<Said> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    // A load's layout of this model is of no use to the next one's.
    said.retain(|((m, g), _)| *m != model || *g == generation);
    match said.iter_mut().find(|(k, _)| *k == (model, generation)) {
        Some((_, last)) if last.as_slice() == parts => false,
        Some((_, last)) => {
            *last = parts.to_vec();
            true
        }
        None => {
            said.push(((model, generation), parts.to_vec()));
            true
        }
    }
}

/// The sky's parts in draw order (`parts`: each part's key and the bodies
/// whose part it is, 0 for a part that draws) cut into runs at each body
/// part, with `draws` (each with its part's key) put in the run of its
/// part: each run with the bodies that draw right after it. A body part
/// with no draws makes an empty run, which stands where its body follows;
/// a last run with no draw makes none, there being nothing after it to
/// order. With no body part the sky is one run.
fn split_runs<T>(parts: &[((u16, u8), u32)], draws: Vec<(T, (u16, u8))>) -> Vec<(Vec<T>, u32)> {
    let mut runs: Vec<(Vec<T>, u32)> = vec![(Vec::new(), 0)];
    let mut at: Vec<((u16, u8), usize)> = Vec::new();
    for &(key, bodies) in parts {
        if bodies != 0 {
            runs.last_mut().expect("one run").1 = bodies;
            runs.push((Vec::new(), 0));
        } else {
            at.push((key, runs.len() - 1));
        }
    }
    for (draw, key) in draws {
        let run = at.iter().find(|(k, _)| *k == key).map_or(0, |&(_, r)| r);
        runs[run].0.push(draw);
    }
    if runs.len() > 1 && runs.last().is_some_and(|(d, b)| d.is_empty() && *b == 0) {
        runs.pop();
    }
    runs
}

/// The draws of the parts the bodies replace (`draws`, each with its part's
/// key), by the run they stand after: a body's part ends the run before it
/// ([`split_runs`]), so its painted draws go at the end of that run, where
/// the part stood in the sky's order. A reflection draws them in place of
/// its bodies (a mirror has none, so a moon over the water is never an
/// empty sky). Index `n` is run `n`'s.
fn mirror_runs<T>(parts: &[((u16, u8), u32)], draws: Vec<((u16, u8), T)>) -> Vec<Vec<T>> {
    let mut run = 0;
    let mut at: Vec<((u16, u8), usize)> = Vec::new();
    for &(key, bodies) in parts {
        if bodies != 0 {
            at.push((key, run));
            run += 1;
        }
    }
    let mut out: Vec<Vec<T>> = (0..=run).map(|_| Vec::new()).collect();
    for (key, draw) in draws {
        if let Some(&(_, r)) = at.iter().find(|(k, _)| *k == key) {
            out[r].push(draw);
        }
    }
    out
}

/// The sky's draws as the stages that draw them, in order: its runs between
/// the 3D sky's body parts (one under the original sky), each with the
/// bodies that draw after it.
pub(super) struct SkyPasses(pub(super) Vec<ObjectsPass>);

impl SkyPasses {
    /// The stages in draw order.
    pub(super) fn into_stages(self) -> Vec<Box<dyn native_render::stage::Stage>> {
        self.0.into_iter().map(|run| Box::new(run) as Box<dyn native_render::stage::Stage>).collect()
    }
}

#[cfg(test)]
mod split_tests {
    use super::{layout_changed, mirror_runs, split_runs};

    /// The order is said when the layout changes, not every plan.
    #[test]
    fn the_part_order_is_logged_once_per_layout() {
        let a = [((0u16, 0u8), 1u32), ((0, 1), 0)];
        let b = [((0u16, 0u8), 0u32)];
        assert!(layout_changed(7, 1, &a));
        assert!(!layout_changed(7, 1, &a));
        assert!(layout_changed(7, 1, &b));
        assert!(layout_changed(7, 1, &a));
    }

    /// Two skies planned in turn (A, B, A) say their layouts once each, and
    /// a new map load says them again.
    #[test]
    fn alternating_skies_and_loads_log_each_layout_once() {
        let a = [((0u16, 0u8), 1u32), ((0, 1), 0)];
        let b = [((0u16, 0u8), 0u32)];
        assert!(layout_changed(1, 10, &a));
        assert!(layout_changed(2, 10, &b));
        assert!(!layout_changed(1, 10, &a), "model 1 kept its layout while model 2 was planned");
        assert!(!layout_changed(2, 10, &b));
        assert!(layout_changed(1, 11, &a), "the next map load says it again");
        assert!(!layout_changed(2, 10, &b), "another model's layout is its own");
    }

    /// A reflection gets the painted parts the bodies replace, each at the
    /// end of the run its part ended, so the mirror shows a body where the
    /// view shows its 3D one.
    #[test]
    fn the_mirrored_sky_gets_the_painted_parts_the_bodies_replace() {
        // ring (body 1), dome, moon (body 2), moon2 (body 4), clouds.
        let parts = [((0, 0), 1), ((0, 1), 0), ((0, 2), 2), ((0, 3), 4), ((0, 4), 0)];
        let draws = vec![((0, 0), "ring"), ((0, 2), "moon"), ((0, 3), "moon2")];
        let extras = mirror_runs(&parts, draws);
        assert_eq!(extras[0], ["ring"]);
        assert_eq!(extras[1], ["moon"]);
        assert_eq!(extras[2], ["moon2"]);
        // No body part, no extras: the original sky is untouched.
        let none = mirror_runs(&[((0, 0), 0), ((0, 1), 0)], Vec::<((u16, u8), &str)>::new());
        assert!(none.iter().all(Vec::is_empty));
        // Every run split_runs makes has an entry.
        let runs = split_runs(&parts, vec![("d", (0, 1)), ("c", (0, 4))]);
        assert!(extras.len() >= runs.len());
    }

    /// Coagulation's order cut at its body parts: the ring's part is first,
    /// so its run is empty and the ring follows it; the fog band to the sun
    /// volume are one run before the moon; the moon's part is followed at
    /// once by the second moon's, an empty run between.
    #[test]
    fn the_skys_parts_are_cut_into_runs_at_the_body_parts() {
        let names = ["ring", "fogband", "stars", "cloudcover", "glow", "sun_volume", "moon", "moon2"];
        let bodies = |n: &str| match n { "ring" => 1, "moon" => 2, "moon2" => 4, _ => 0 };
        let parts: Vec<((u16, u8), u32)> = names.iter().enumerate().map(|(i, n)| ((0, i as u8), bodies(n))).collect();
        let draws: Vec<(&str, (u16, u8))> = names.iter().enumerate().filter(|(_, n)| bodies(n) == 0).map(|(i, n)| (*n, (0, i as u8))).collect();
        let runs = split_runs(&parts, draws);
        assert_eq!(runs, vec![
            (vec![], 1),
            (vec!["fogband", "stars", "cloudcover", "glow", "sun_volume"], 2),
            (vec![], 4),
        ]);
    }

    /// A part after the last body's draws in a run of its own after it; a
    /// sky with no body part is one run with no body.
    #[test]
    fn a_part_after_the_last_body_part_has_a_run_after_it() {
        let parts = [((0, 0), 0), ((0, 1), 1), ((0, 2), 0)];
        let runs = split_runs(&parts, vec![("a", (0, 0)), ("b", (0, 2))]);
        assert_eq!(runs, vec![(vec!["a"], 1), (vec!["b"], 0)]);
        assert_eq!(split_runs(&[((0, 0), 0)], vec![("a", (0, 0))]), vec![(vec!["a"], 0)]);
    }
}

/// The sky's Halo 3 parts as the family's sky stage
/// (`h3_render::objects::SkyStage`), in the view's late slot where
/// the layer-15 parts draw: each section's rows as its palette, and the
/// probe at the sky's origin (its first node), which lights a part with no
/// vertex colour.
fn draw_h3(models: &Models, mem: &dyn GuestMemory, mode: TagId, sections: &[Section], builder: &mut SceneBuilder) {
    let reader = crate::native_world_glue::ReadMemory(mem);
    let mut draws = Vec::new();
    for section in sections.iter().filter(|s| !s.h3.is_empty()) {
        let rows = match sky_rows::rows_of(&reader, u32::from(section.index), || Ok(section.node_map.clone())) {
            Ok(rows) => rows,
            Err(why) => {
                render_bridge::gap::once(format_args!("one_frame: sky section {} pose: {why}", section.index));
                return;
            }
        };
        let origin = match rows.get(..3) {
            Some([a, b, c]) => [a[3], b[3], c[3]],
            _ => [0.0; 3],
        };
        let probe = h3_render::objects::probe_at(origin);
        for &part in &section.h3 {
            // The sky is no object: its change colours are white.
            draws.push(h3_render::objects::Draw {
                sphere: None,
                key: (mode.0, section.index, part),
                palette: rows.clone(),
                probe,
                change_colours: h3_render::reference::WHITE_CHANGE_COLOURS,
                functions: Default::default(),
                scene_rows: None,
            });
        }
    }
    if draws.is_empty() {
        return;
    }
    let (_, view) = builder.open().expect("one_frame: sky view");
    render_bridge::native_sky::step("h3_pushed");
    native_render::stage::frame_builder().push(native_render::stage::FrameOp::Stage {
        slot: frame_types::SlotAt { slot: frame_types::Slot::AfterLights, view: view.key.view },
        stage: Box::new(h3_render::objects::SkyStage { objects: models.h3.clone(), draws }),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sky's strips draw unculled and with their depth clamped
    /// (`0x0004c690`'s `0x10` to `0x1d78`): the resolved draw clamps W, so
    /// a sky past the far plane fills the background instead of clipping
    /// away.
    #[test]
    fn the_reflections_sky_takes_the_mirrored_registers_and_the_targets_size() {
        let request = native_render::program::ViewInputs {
            constants: std::array::from_fn(|_| [1.0; 4]),
            guest_size: (640, 480),
            size: (1280, 960),
            z_scale: 7.0,
            eye_view: false,
            w_clip: None,
        };
        let words: [u32; 48] = std::array::from_fn(|i| (i as f32).to_bits());
        let view = mirrored_view(&request, &words);
        assert_eq!(view.constants[0], [0.0, 1.0, 2.0, 3.0]);
        assert_eq!(view.constants[11], [44.0, 45.0, 46.0, 47.0]);
        assert_eq!(view.constants[12], [1.0; 4], "past the transform, the view's");
        assert_eq!((view.guest_size, view.size, view.z_scale), (REFLECTION_SIZE, (1280, 960), 7.0));
    }

    #[test]
    fn the_sky_draws_unculled_with_its_depth_clamped() {
        let states = sky_states();
        assert_eq!(states.get(RenderStateType::DepthClipControl), Some(SKY_DEPTH_CLAMP));
        assert_eq!(states.get(RenderStateType::CullMode), Some(CullMode::None.xbox_value()));
        let draw = native_render::object_state::resolve(&[], &states, None).unwrap();
        assert!(draw.w_clamp);
        let opaque = native_render::object_state::resolve(&[], &opaque_states(), None).unwrap();
        assert!(!opaque.w_clamp, "the opaque pass clips");
    }

    /// A sky imported from Halo 1 or Halo 3 (`halo1\`, `halo3\`, any
    /// case) draws after the atmosphere's fog; Halo 2's skies and a
    /// stripped name keep Halo 2's order under it.
    #[test]
    fn only_an_imported_sky_is_left_unfogged() {
        assert!(halo1_sky(Some(r"halo1\levels\test\bloodgulch\bloodgulch")));
        assert!(halo1_sky(Some(r"Halo1\levels\a30\a30")));
        assert!(!halo1_sky(Some(r"scenarios\skies\multi\halo\coagulation\coagulation")));
        assert!(halo1_sky(Some(r"halo3\levels\multi\guardian\sky\guardian")), "halo 3 draws its sky under its own atmosphere");
        assert!(!halo1_sky(Some("halo1")));
        assert!(!halo1_sky(None));
    }

    /// A part whose shader is a painted cloud layer fades over the band
    /// while the volumetric layer draws and the toggle is on; the others
    /// draw whole. Coagulation's sky (`h2 tags coagulation`): the cloud
    /// cover is its own `two_alpha_clouds` shader beside the stars dome,
    /// the ring, the fog band, the glow and the moons; the tag lists its
    /// datum, matched by tag index (a salt that differs still matches).
    #[test]
    fn a_painted_cloud_part_fades_and_the_others_draw_whole() {
        let section = Section {
            index: 2,
            node_map: Vec::new(),
            parts: (0..5u8).map(|i| (i, 0xe000_0000 | u32::from(i), 1)).collect(),
            h3: Vec::new(),
            names: vec![(0xe000_0004, "scenarios\\skies\\coagulation\\shaders\\moon".into())],
        };
        // The 3D sky leaves out the parts its bodies were read from; nothing
        // else does.
        let hidden = vec!["scenarios/skies/coagulation/shaders/Moon".to_string()];
        assert!(section.hides(0xe000_0004, &hidden));
        assert!(!section.hides(0xe000_0003, &hidden) && !section.hides(0xe000_0004, &[]));
        let painted = vec![0xe1a0_0003];
        let layer = sky_clouds::SkyClouds::default();
        let band = sky_clouds::band_sines(&layer);
        let faded = faded_parts(&section, |n| sky_clouds::fade_band(true, true, &painted, Some(&layer), n));
        assert_eq!(faded, [((2, 3), band)], "the cloud cover alone fades");
        assert!(faded_parts(&section, |n| sky_clouds::fade_band(true, false, &painted, Some(&layer), n)).is_empty(), "toggle off: both draw whole");
        assert!(faded_parts(&section, |n| sky_clouds::fade_band(false, true, &painted, Some(&layer), n)).is_empty(), "no volumetric layer: the painted clouds draw whole");
    }

    /// `0x0004c690` draws a sky's transparent parts alone: kinds 0, 1 and
    /// 5 it skips, and `0x0013d9f0` refuses 2, 3 and any past 5. A part
    /// without a material it skips too.
    #[test]
    fn the_sky_draws_the_parts_the_xbox_does() {
        let part = |kind, material, index_count| tags::geometry::Part {
            kind,
            flags: 0,
            material,
            first_index: 0,
            index_count,
            first_subpart: 0,
            subpart_count: 0,
            raw: Vec::new(),
        };
        let walked: Vec<u16> = (0..8).filter(|&kind| sky_part(&part(kind, 0, 6))).collect();
        assert_eq!(walked, [4]);
        for kind in 0..=5 {
            let p = part(kind, 0, 6);
            assert!(survey_part(&p, true), "stored kind {kind} has a family draw");
            assert_eq!(survey_part(&p, false), kind == 4);
        }
        assert!(!sky_part(&part(4, u16::MAX, 6)), "no material");
        assert!(!sky_part(&part(4, 0, 0)), "no indices");
    }

    /// A sky part's picture is read from the stage its template draws it
    /// at, not from the shader's base map (black for Sanctuary's
    /// `ring_afternoon`, which then drew nothing): stage 3 of
    /// `sky_one_alpha_env` and its `_illum` variant, and where stage 3 holds
    /// an additive stand-in or the template is another, the first stage with
    /// a bitmap that is not a stand-in.
    #[test]
    fn a_sky_part_reads_its_picture_from_the_stage_its_template_draws_it_at() {
        use tags_material::TextureSource as T;
        let bitmap = |n: u32| Some(T::Bitmap { bitmap: TagId(n), image: 0, lod_offset: 0.0 });
        // Datum 9 is the engine's additive stand-in; 5 and 7 are pictures.
        let additive = |id: TagId| id.0 == 9;
        let env = r"shaders\sky_one_alpha_env";
        // The common case: environment stages are stand-ins, the picture is stage 3.
        assert_eq!(choose_picture(env, [bitmap(9), None, bitmap(9), bitmap(7)], &additive), Some((3, TagId(7))));
        // Both stage 3 and another stage hold pictures: stage 3 is the template's.
        assert_eq!(choose_picture(env, [bitmap(5), None, None, bitmap(7)], &additive), Some((3, TagId(7))));
        // `ring_afternoon`'s: stage 3 is a stand-in, the picture sits at stage 1.
        assert_eq!(choose_picture(r"shaders\sky_one_alpha_env_illum", [bitmap(9), bitmap(5), None, bitmap(9)], &additive), Some((1, TagId(5))));
        // Another template: the first stage with a picture, in stage order.
        assert_eq!(choose_picture(r"shaders\sky_two_alpha_clouds", [bitmap(9), bitmap(5), bitmap(7), None], &additive), Some((1, TagId(5))));
        assert_eq!(choose_picture(r"shaders\sky_two_alpha_clouds", [bitmap(7), bitmap(5), None, None], &additive), Some((0, TagId(7))));
        // Defaults, engine textures and unset slots are no picture; with none
        // the part has no picture and wears its base map (a named gap).
        assert_eq!(choose_picture(env, [Some(T::Default), Some(T::None), Some(T::Engine(3)), Some(T::UnsetSlot(3))], &additive), None);
        assert_eq!(choose_picture(env, [bitmap(9), None, bitmap(9), bitmap(9)], &additive), None);
    }
}
