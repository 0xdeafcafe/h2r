//! The alpha tests the sun's cascades draw casters with
//! (docs/engine/native-render/lighting/native-shadows.md, "Cutout
//! casters"), read from the map's shader tags with no guest: an object
//! material's caster pass and each structure material's, shared by the
//! game's loads (`native_world_glue`, `native_objects_glue`) and a host
//! with no game (`level_world::GameWorld`).

use std::collections::HashMap;
use std::sync::Arc;

use map::TagId;

use crate::stage_images::{StageDecoder, StageImages};
use crate::sun_casters::{AlphaCompare, Cutout, CutoutAddress};
use crate::world::World;

/// The alpha test of each drawn BSP material that has one ([`pass_cutout`],
/// the structure's implementation), by material: what the cascades draw
/// the structure's parts with on a BSP with no bake of ours. A material
/// whose test cannot be read is reported once and casts solid.
pub fn world_cutouts<R: std::io::Read + std::io::Seek>(
    map: &mut map::Map<R>,
    files: &mut assets::ResourceFiles,
    decoder: &mut StageDecoder,
    shaders: &[TagId],
    world: &World,
) -> HashMap<u16, Arc<Cutout>> {
    cutouts_of(map, files, decoder, shaders, world, CutoutPass::Shadow { object: false })
}

/// The alpha test each drawn BSP material's layer-3 pass draws with
/// ([`CutoutPass::Layer3`]), by material: the holes the world's debug
/// views keep (docs/apps/studio/inspect.md, "Views"). A material whose
/// shadow pass is solid (Coagulation's cedar boughs cast through
/// `default_vector`) still has its leaves' holes here.
pub fn world_layer3_cutouts<R: std::io::Read + std::io::Seek>(
    map: &mut map::Map<R>,
    files: &mut assets::ResourceFiles,
    decoder: &mut StageDecoder,
    shaders: &[TagId],
    world: &World,
) -> HashMap<u16, Arc<Cutout>> {
    cutouts_of(map, files, decoder, shaders, world, CutoutPass::Layer3)
}

/// Which pass of a material [`pass_cutout_in`] reads the alpha test of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CutoutPass {
    /// The shadow pass the sun's casters draw ([`pass_cutout`]).
    Shadow { object: bool },
    /// The structure's layer-3 pass (implementation 0) at its first LOD:
    /// the colour pass the game draws the surface with.
    Layer3,
}

fn cutouts_of<R: std::io::Read + std::io::Seek>(
    map: &mut map::Map<R>,
    files: &mut assets::ResourceFiles,
    decoder: &mut StageDecoder,
    shaders: &[TagId],
    world: &World,
    which: CutoutPass,
) -> HashMap<u16, Arc<Cutout>> {
    let mut out = HashMap::new();
    let mut lib = match tags_material::ShaderLibrary::read(map) {
        Ok(lib) => lib,
        Err(e) => {
            logging::gap!((), "sun cascades: the shader tags do not read ({e}); the structure casts solid");
            return out;
        }
    };
    let mut images = StageImages::new();
    for m in world.materials() {
        let Some(&shader) = shaders.get(usize::from(m)).filter(|_| m != u16::MAX) else { continue };
        match pass_cutout_in(map, files, &mut lib, decoder, &mut images, shader, which) {
            Ok(Some(cutout)) => {
                out.insert(m, Arc::new(cutout));
            }
            Ok(None) => {}
            Err(why) => logging::gap!(
                (),
                "sun cascades: BSP material {m}'s alpha test ({:#010x}): {why}; it casts solid",
                shader.0
            ),
        }
    }
    out
}

/// Whether `shader` names a tag that is not a Halo 2 `shad`: another game's
/// shader (an expected case, not a gap) whose caster alpha test
/// [`pass_cutout`] does not read.
pub fn other_game_shader(lib: &tags_material::ShaderLibrary, shader: TagId) -> bool {
    lib.group_of(shader).is_some_and(|g| g != tags::shader::SHAD)
}

/// The alpha test of `shader`'s shadow pass, as the sun's casters draw it
/// (docs/engine/native-render/lighting/native-shadows.md, "Cutout
/// casters"): its layer-10 pass at the first LOD that has one, the model
/// implementation (1) for an object (`object`), as retail's mask draw
/// selects it, the structure's (2) otherwise; a material with no layer 10
/// (object or structure) takes its layer-1 base-depth pass
/// (implementation 0), which carries its cutout, as the Live solver's
/// `scene::mask` does. The pass's render states give the test
/// (`D3DRS_ALPHATESTENABLE`, `ALPHAFUNC`, `ALPHAREF`) on the stage whose
/// texel alpha the pass's combiners carry to the test ([`tested_stage`]);
/// without one, a stage with `ALPHAKILL` kills a texel whose alpha is 0,
/// which is the test `Greater` than 0 on that stage. The stage gives the
/// alpha, its coordinate transform (`c[18 + stage]`), addressing and
/// filter. `None`: the pass does not test, its test passes whatever the
/// textures hold, the material has no such pass, or the shader reference
/// or its template names no tag (nothing to read).
pub fn pass_cutout<R: std::io::Read + std::io::Seek>(
    map: &mut map::Map<R>,
    files: &mut assets::ResourceFiles,
    lib: &mut tags_material::ShaderLibrary,
    decoder: &mut StageDecoder,
    images: &mut StageImages,
    shader: TagId,
    object: bool,
) -> Result<Option<Cutout>, String> {
    pass_cutout_in(map, files, lib, decoder, images, shader, CutoutPass::Shadow { object })
}

/// [`pass_cutout`] of the pass `which` names.
pub fn pass_cutout_in<R: std::io::Read + std::io::Seek>(
    map: &mut map::Map<R>,
    files: &mut assets::ResourceFiles,
    lib: &mut tags_material::ShaderLibrary,
    decoder: &mut StageDecoder,
    images: &mut StageImages,
    shader: TagId,
    which: CutoutPass,
) -> Result<Option<Cutout>, String> {
    use gfx::state::CompareFunc;
    use tags_material::{PassSelection, TextureSource};
    if shader == TagId::NULL {
        return Ok(None);
    }
    // A reference that names no tag has no alpha test to read: it casts
    // solid, which is right (an invented map's materials do this), not a gap.
    if lib.group_of(shader).is_none() {
        return Ok(None);
    }
    // A shader of another game's family (a Halo 3 `rmsh`) is not a Halo 2
    // `shad`: its alpha test is the family's to give, and no family gives
    // one yet. It casts solid; [`other_game_shader`] lets a caller count
    // those and name them in one summary.
    if other_game_shader(lib, shader) {
        return Ok(None);
    }
    let instance = lib.shader(shader).map_err(|e| e.to_string())?;
    // The same for a shader whose template names no tag.
    if lib.group_of(instance.template.id).is_none_or(|g| g != tags::shader::STEM) {
        return Ok(None);
    }
    let (layer, lod, implementation) = {
        let template = lib.template(instance.template.id).map_err(|e| e.to_string())?.compiled().map_err(|e| e.to_string())?;
        let first_lod = |layer| {
            (0..template.lods.len()).find(|&lod| template.layer_passes(lod, layer).is_some_and(|passes| !passes.is_empty()))
        };
        match which {
            CutoutPass::Shadow { object } => match first_lod(10) {
                Some(lod) => (10, lod, if object { 1 } else { 2 }),
                None => match first_lod(1) {
                    Some(lod) => (1, lod, 0),
                    None => return Ok(None),
                },
            },
            CutoutPass::Layer3 => match first_lod(3) {
                Some(lod) => (3, lod, 0),
                None => return Ok(None),
            },
        }
    };
    let selected = lib
        .selected_implementation(shader, PassSelection { lod, layer, pass: 0, implementation }, None, None)
        .map_err(|e| e.to_string())?;
    let imp = &selected.implementation;
    let mut state = gfx::state::RenderState::default();
    let table = gfx::xdk::RenderStateTable::for_build(gfx::xdk::HALO2_BUILD);
    for s in &imp.render_states {
        state.set_guest(&table, u32::from(s.state), s.value).map_err(|e| format!("render state {e:?}"))?;
    }
    let bitmap_at = |i: usize| match imp.textures.get(i).copied().flatten().map(|t| t.source) {
        Some(TextureSource::Bitmap { bitmap, image, .. }) => Some((i, bitmap, image)),
        _ => None,
    };
    let mut remap: Option<[bool; 256]> = None;
    let (compare, reference, (stage, bitmap, image)) = if state.alpha_test_enable && state.alpha_func != CompareFunc::Always {
        let compare = match state.alpha_func {
            CompareFunc::Never => AlphaCompare::Never,
            CompareFunc::Less => AlphaCompare::Less,
            CompareFunc::Equal => AlphaCompare::Equal,
            CompareFunc::LessEqual => AlphaCompare::LessEqual,
            CompareFunc::Greater => AlphaCompare::Greater,
            CompareFunc::NotEqual => AlphaCompare::NotEqual,
            CompareFunc::GreaterEqual => AlphaCompare::GreaterEqual,
            CompareFunc::Always => AlphaCompare::Always,
        };
        use crate::sun_casters::AlphaSource;
        let (source, table) = tested_stage(imp, &state, |i| bitmap_at(i).is_some())?;
        let at = match source {
            AlphaSource::Stage(s) => bitmap_at(s).ok_or("its tested stage samples no bitmap")?,
            AlphaSource::Solid => return Ok(None),
            AlphaSource::Empty => return Ok(Some(Cutout::empty())),
        };
        // The combiners may not carry the texel's alpha to the test as it
        // is (an inverted alpha). Only the debug views' layer-3 pass reads
        // that: the sun's shadow pass keeps the direct test, so the casters
        // upload what they always did. A step in the outcome (the usual
        // inversion) becomes the equivalent comparison on the raw alpha,
        // so the sampler filters the real alpha first; any other shape
        // maps the image through the outcome (tested as 255 > 127).
        let differs = |t: &[bool; 256]| (0..=255u8).any(|a| t[usize::from(a)] != compare.passes(a, state.alpha_ref));
        match table.filter(|t| matches!(which, CutoutPass::Layer3) && differs(t)) {
            Some(t) => match step_test(&t) {
                Some((c, r)) => (c, r, at),
                None => {
                    remap = Some(t);
                    (AlphaCompare::Greater, 127, at)
                }
            },
            None => (compare, state.alpha_ref, at),
        }
    } else if let Some(at) = (0..imp.textures.len())
        .filter(|&i| imp.stage_states.get(i).is_some_and(|s| s.alpha_kill != 0))
        .find_map(bitmap_at)
    {
        (AlphaCompare::Greater, 0, at)
    } else {
        return Ok(None);
    };
    decoder.decode(map, files, images, bitmap, image, stage, true)?;
    let picture = images.get(&decoder.stage_key((bitmap, image), stage)).cloned().ok_or("its image does not decode")?;
    let mut transform = [1.0, 1.0, 0.0, 0.0];
    if let Some(r) = imp.vertex_constants.iter().find(|r| usize::from(r.index) == 18 + stage) {
        for (k, x) in transform.iter_mut().enumerate() {
            if r.written & (1 << k) != 0 {
                *x = r.value[k];
            }
        }
    }
    let sampler = imp.stage_states.get(stage).ok_or("no sampler state at its stage")?;
    let border = (sampler.border_color >> 24) as u8;
    let address = |a: u8| match a {
        1 => Ok(CutoutAddress::Repeat),
        2 => Ok(CutoutAddress::Mirror),
        3 => Ok(CutoutAddress::Clamp),
        4 => Ok(CutoutAddress::Border(border)),
        5 => Ok(CutoutAddress::MirrorOnce),
        other => Err(format!("addressing {other}")),
    };
    Ok(Some(Cutout {
        width: picture.width,
        height: picture.height,
        alpha: picture.rgba.chunks_exact(4).map(|t| remap.map_or(t[3], |r| if r[usize::from(t[3])] { 255 } else { 0 })).collect(),
        transform,
        address: [address(sampler.address_u)?, address(sampler.address_v)?],
        linear: sampler.mag_filter != 1,
        compare,
        reference,
    }))
}

/// The comparison on the raw alpha that gives `table` (whether the pass
/// passes for each alpha), when the outcome changes at most once along
/// the alpha: `None` for any other shape.
pub fn step_test(table: &[bool; 256]) -> Option<(AlphaCompare, u8)> {
    let flips = (1..256).filter(|&a| table[a] != table[a - 1]).collect::<Vec<_>>();
    match (table[0], flips.as_slice()) {
        (true, []) => Some((AlphaCompare::Always, 0)),
        (false, []) => Some((AlphaCompare::Never, 0)),
        (true, &[k]) => Some((AlphaCompare::Less, k as u8)),
        (false, &[k]) => Some((AlphaCompare::GreaterEqual, k as u8)),
        _ => None,
    }
}

/// The stage whose texel alpha `imp`'s render-state alpha test reads
/// (`crate::sun_casters::alpha_source`, which runs its pixel
/// shader), among the stages that sample a 2D bitmap (`bitmap`).
fn tested_stage(
    imp: &tags_material::ResolvedImplementation,
    state: &gfx::state::RenderState,
    bitmap: impl Fn(usize) -> bool,
) -> Result<(crate::sun_casters::AlphaSource, Option<[bool; 256]>), String> {
    use gfx::state::CompareFunc;
    use shaders::psh::{AlphaFunc, PixelOptions, PixelShaderDef, TexMode, interp};
    let def = PixelShaderDef::from_bytes(&imp.pixel_shader)
        .map_err(|e| format!("its pixel shader: {e:?}"))?
        .with_default_final_combiner(false, false);
    let func = match state.alpha_func {
        CompareFunc::Never => AlphaFunc::Never,
        CompareFunc::Less => AlphaFunc::Less,
        CompareFunc::Equal => AlphaFunc::Equal,
        CompareFunc::LessEqual => AlphaFunc::LessEqual,
        CompareFunc::Greater => AlphaFunc::Greater,
        CompareFunc::NotEqual => AlphaFunc::NotEqual,
        CompareFunc::GreaterEqual => AlphaFunc::GreaterEqual,
        CompareFunc::Always => AlphaFunc::Always,
    };
    // A pass with a render-state test takes that test alone (no texkill).
    let options = PixelOptions { alpha_test: Some(func), ..Default::default() };
    let (c0, c1) = def.embedded_constants();
    let uniforms = interp::Uniforms { c0, c1, alpha_ref: [f32::from(state.alpha_ref); 4], ..Default::default() };
    let modes = def.decode().texture_modes;
    let candidates = std::array::from_fn(|i| modes[i] == TexMode::Project2d && bitmap(i));
    let source = crate::sun_casters::alpha_source(&def, &options, &uniforms, candidates);
    let table = match source {
        crate::sun_casters::AlphaSource::Stage(s) => Some(crate::sun_casters::alpha_passes(&def, &options, &uniforms, s)),
        _ => None,
    };
    Ok((source, table))
}

#[cfg(test)]
mod other_game_tests {
    use super::*;
    use map::FourCC;

    /// A Halo 3 `rmsh` is another game's shader: it casts solid with no error.
    #[test]
    fn a_shader_of_another_games_group_casts_solid_without_a_gap() {
        let (rmsh, shad, none) = (TagId(1), TagId(2), TagId(3));
        let tags = [(rmsh, FourCC(*b"rmsh"), 0), (shad, tags::shader::SHAD, 0)];
        let lib = tags_material::ShaderLibrary::new(tags::shader::Metadata::new(0x1000, vec![0; 16]), tags);
        assert!(other_game_shader(&lib, rmsh));
        assert!(!other_game_shader(&lib, shad));
        assert!(!other_game_shader(&lib, none), "a missing tag is not another game's");
    }
}

#[cfg(test)]
mod step_tests {
    use super::*;

    fn table(f: impl Fn(u8) -> bool) -> [bool; 256] {
        std::array::from_fn(|a| f(a as u8))
    }

    /// An inverted test (Less 255 on the inverted alpha) is the comparison
    /// on the raw alpha, so a filtered 191 sample still decides as 191.
    #[test]
    fn an_inverting_pass_is_a_comparison_on_the_raw_alpha() {
        let t = table(|a| a > 127);
        let (c, r) = step_test(&t).unwrap();
        assert_eq!((c, r), (AlphaCompare::GreaterEqual, 128));
        let t = table(|a| a < 64);
        assert_eq!(step_test(&t), Some((AlphaCompare::Less, 64)));
        for a in 0..=255u8 {
            let (c, r) = step_test(&t).unwrap();
            assert_eq!(c.passes(a, r), t[usize::from(a)]);
        }
        // Filter first: the 75% blend of 0 and 255 is 191, which an
        // inverted-then-filtered binary image would have turned to 64.
        assert!(!AlphaCompare::Less.passes(191, 64));
    }

    #[test]
    fn constant_and_nonmonotone_tables() {
        assert_eq!(step_test(&table(|_| true)).unwrap().0, AlphaCompare::Always);
        assert_eq!(step_test(&table(|_| false)).unwrap().0, AlphaCompare::Never);
        assert_eq!(step_test(&table(|a| (64..128).contains(&a))), None);
    }
}
