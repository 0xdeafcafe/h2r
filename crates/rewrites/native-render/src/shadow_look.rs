//! Layer-10 caster materials compiled without a guest geometry handler
//! (docs/rewrites/native-render/lighting/native-shadow-layers.md, "The compiler"). The pass uses
//! the material's instance inputs, its own bitmap stages, and the shadow
//! projection in `c[40..48]`. The light's inputs are supplied; engine textures keep
//! the layer on its resolved-draw path.

use shaders::psh::{
    AlphaFunc,
    shadow::{DepthFormat, Shadow, ShadowAddress},
};
use shaders::vsh::VertexUniforms;
use tags::material::{InputReads, Material, TextureSource};

use crate::fog_gpu::FogWords;
use crate::light_look::{self, LightLook, LightProgram, LightRefusal, LightStage};
use crate::program::{
    GAME_VIEW_GIVEN, PassParts, SHADOW_CASTER_GIVEN, ViewGiven, set_constants, translate_pass,
};

/// What a caster pass is given of the view: the game view's but the
/// map's own viewport (`program::SHADOW_CASTER_GIVEN`).
const CASTER_VIEW: ViewGiven = ViewGiven {
    stage: "shadow casters",
    mask: SHADOW_CASTER_GIVEN,
};
/// A receiver draws in the game view.
const RECEIVER_VIEW: ViewGiven = ViewGiven {
    stage: "shadow receivers",
    mask: GAME_VIEW_GIVEN,
};

pub const CASTER_LAYER: usize = 10;
/// The register a caster program may read without its material setting
/// it (`shadow_buffer_generation`'s `c[18]`): the draw takes the value the
/// hardware register holds, the material bank's row after its last
/// upload (`0x00018e80` writes bank 1 at `c[18 + i]`).
pub const INHERITED_REGISTER: usize = 18;
pub const PROJECTION_REGISTER: usize = 40;
pub const PROJECTION_DWORDS: usize = 36;

/// A caster pass from the instance-resolved `material`, or why it stays
/// on the resolved-draw path. The light's inputs are supplied (`light_look::engine_inputs`).
/// `selection` is the gathered entry's level of detail and pass
/// ([`light_look::selected_light_look`]); `None` takes the first level's
/// only pass.
pub fn shadow_look(
    material: &Material,
    implementation: usize,
    selection: Option<(u8, u8)>,
) -> Result<LightLook, LightRefusal> {
    let look = light_look::selected_light_look(material, CASTER_LAYER, implementation, selection)?;
    for stage in look.textures {
        let id = match stage {
            LightStage::Empty | LightStage::Bitmap { .. } => continue,
            LightStage::Normalization => 1,
            LightStage::Attenuation => 9,
            LightStage::Gel => 10,
            LightStage::DepthShadow => 13,
            LightStage::ColourMask => 8,
            LightStage::Target1 => 3,
        };
        return Err(LightRefusal::EngineTexture(id));
    }
    Ok(look)
}

pub const RECEIVER_LAYER: usize = 11;
pub const OPACITY_LAYER: usize = 14;

/// A receiver pass from the instance-resolved `material`. Layer 11 may
/// sample the frozen depth map, filtered colour mask and light gel; layer
/// 14 samples no shadow input. `selection` picks the level of detail and
/// pass as in [`shadow_look`].
pub fn receiver_look(
    material: &Material,
    layer: usize,
    implementation: usize,
    selection: Option<(u8, u8)>,
) -> Result<LightLook, LightRefusal> {
    if !matches!(layer, RECEIVER_LAYER | OPACITY_LAYER) {
        return Err(LightRefusal::NoLayer);
    }
    let lod = selection.map_or(0, |(variant, _)| usize::from(variant));
    let resolved = material
        .layers
        .iter()
        .find(|l| l.lod == lod && l.layer == layer)
        .filter(|l| !l.passes.is_empty())
        .ok_or(LightRefusal::NoLayer)?;
    let pass = match selection {
        Some((_, selector)) => resolved
            .passes
            .iter()
            .find(|p| p.index == usize::from(selector))
            .ok_or(LightRefusal::NoPass(selector))?,
        None => match resolved.passes.as_slice() {
            [pass] => pass,
            passes => return Err(LightRefusal::Passes(passes.len())),
        },
    };
    let imp = pass
        .implementations
        .iter()
        .find(|i| i.index == implementation)
        .ok_or(LightRefusal::NoImplementation(implementation))?;
    let vertex_shader = imp.vertex_shader.ok_or(LightRefusal::NoVertexShader)?;
    if !imp.animated.is_empty() {
        return Err(LightRefusal::Animated);
    }
    let r = imp.input_reads;
    let unsupplied = InputReads {
        scalars: r.scalars & !(light_look::LIGHT_SCALARS | tags::material::INSTANCE_SCALARS),
        vectors: r.vectors & !light_look::LIGHT_VECTORS,
        ints: r.ints & !(light_look::LIGHT_INTS | tags::material::INSTANCE_INTS),
    };
    if unsupplied != InputReads::default() {
        return Err(LightRefusal::Reads(unsupplied));
    }
    let applied = crate::engine_states::apply_static(imp, &material.inputs)
        .map_err(LightRefusal::EngineStates)?;
    let mut textures = [LightStage::Empty; 4];
    for (stage, t) in textures.iter_mut().zip(&imp.textures) {
        *stage = match t.map(|t| t.source) {
            None | Some(TextureSource::None) => LightStage::Empty,
            Some(TextureSource::Bitmap { bitmap, image, .. }) => {
                LightStage::Bitmap { bitmap, image }
            }
            Some(TextureSource::Engine(13)) if layer == RECEIVER_LAYER => LightStage::DepthShadow,
            Some(TextureSource::Engine(8)) if layer == RECEIVER_LAYER => LightStage::ColourMask,
            Some(TextureSource::Engine(10)) if layer == RECEIVER_LAYER => LightStage::Gel,
            Some(TextureSource::Engine(id)) => return Err(LightRefusal::EngineTexture(id)),
            Some(TextureSource::UnsetSlot(s)) => return Err(LightRefusal::UnsetSlot(s)),
            Some(TextureSource::Default) => return Err(LightRefusal::DefaultTexture),
            Some(TextureSource::Lightmap) => return Err(LightRefusal::Lightmap),
        };
    }
    let state =
        crate::pass_state::pass_state(&applied.render_states)
            .map_err(LightRefusal::State)?
            .device_stencil_only("shadow passes");
    Ok(LightLook {
        layer,
        pass: pass.pass,
        implementation,
        vertex_shader,
        textures,
        stage_states: applied.stage_states,
        pixel_shader: imp.pixel_shader,
        vertex_constants: imp.vertex_constants.clone(),
        vertex_defaults: imp.vertex_defaults.clone(),
        vector_bindings: imp.vector_bindings.clone(),
        inherits_cull: !crate::look::sets_state(
            &imp.render_states,
            gfx::state::RenderStateType::CullMode,
        ),
        copies_target: imp.copies_target,
        fog: FogWords::from_states(&imp.render_states),
        state,
    })
}

/// Translate a structure caster pass over the world's vertex streams.
pub fn compile_shadow(look: &LightLook, microcode: &[u8]) -> Result<LightProgram, String> {
    let options = light_look::vertex_options();
    compile(
        look,
        microcode,
        options.provided_inputs,
        options.input_fetch,
        false,
        [None; 4],
        false,
        CASTER_VIEW,
    )
}

/// Translate a model caster pass over the declaration its section's
/// resident buffer supplies, with node rows and decompression.
pub fn compile_shadow_model(
    look: &LightLook,
    microcode: &[u8],
    provided: u16,
    fetch: [shaders::vsh::InputFetch; 16],
) -> Result<LightProgram, String> {
    compile(
        look,
        microcode,
        provided,
        fetch,
        true,
        [None; 4],
        false,
        CASTER_VIEW,
    )
}

/// The receiver's D24 compare for each engine-13 stage, with the stage's
/// own filtering and addressing.
pub fn shadow_stages(look: &LightLook) -> [Option<Shadow>; 4] {
    std::array::from_fn(|n| {
        (look.textures[n] == LightStage::DepthShadow).then(|| {
            let state = look.stage_states.get(n);
            let point = |filter: u8| matches!(filter, 0 | 1);
            let address = |address: u8| match address {
                1 => ShadowAddress::Wrap,
                2 => ShadowAddress::Mirror,
                _ => ShadowAddress::Clamp,
            };
            Shadow {
                format: DepthFormat::D24,
                func: AlphaFunc::Greater,
                linear: state.is_some_and(|s| !point(s.min_filter) || !point(s.mag_filter)),
                address: state.map_or([ShadowAddress::Clamp; 2], |s| {
                    [address(s.address_u), address(s.address_v)]
                }),
            }
        })
    })
}

/// The stages of `shadow` that compare a map, as the mask
/// [`PassParts::sharp_shadow`] takes.
fn shadow_mask(shadow: &[Option<Shadow>; 4]) -> u8 {
    shadow.iter().enumerate().filter(|(_, s)| s.is_some()).fold(0, |m, (n, _)| m | 1 << n)
}

/// Translate a structure receiver pass with its D24 compare stages.
///
/// `sharp` compares each shadow stage with the Sharp edge (the Shadows row's
/// High and Ultra) instead of the stage's own retail filter.
pub fn compile_receiver(look: &LightLook, microcode: &[u8], sharp: bool) -> Result<LightProgram, String> {
    let options = light_look::vertex_options();
    let shadow = shadow_stages(look);
    compile(
        look,
        microcode,
        options.provided_inputs,
        options.input_fetch,
        false,
        shadow,
        sharp,
        RECEIVER_VIEW,
    )
}

/// Translate a model receiver pass over its resident declaration.
pub fn compile_receiver_model(
    look: &LightLook,
    microcode: &[u8],
    provided: u16,
    fetch: [shaders::vsh::InputFetch; 16],
    sharp: bool,
) -> Result<LightProgram, String> {
    let shadow = shadow_stages(look);
    compile(
        look,
        microcode,
        provided,
        fetch,
        true,
        shadow,
        sharp,
        RECEIVER_VIEW,
    )
}

/// [`compile_receiver`] for Lighting Dynamic: each shadow stage takes the
/// local lights' lookup (`shaders::psh::PixelOptions::local_shadow`) in
/// place of the map's compare.
pub fn compile_receiver_local(look: &LightLook, microcode: &[u8]) -> Result<LightProgram, String> {
    let _scope = crate::program::local_shadow_scope();
    compile_receiver(look, microcode, true)
}

/// [`compile_receiver_model`] for Lighting Dynamic ([`compile_receiver_local`]).
pub fn compile_receiver_model_local(
    look: &LightLook,
    microcode: &[u8],
    provided: u16,
    fetch: [shaders::vsh::InputFetch; 16],
) -> Result<LightProgram, String> {
    let _scope = crate::program::local_shadow_scope();
    compile_receiver_model(look, microcode, provided, fetch, true)
}

fn compile(
    look: &LightLook,
    microcode: &[u8],
    provided: u16,
    fetch: [shaders::vsh::InputFetch; 16],
    model: bool,
    shadow: [Option<Shadow>; 4],
    sharp: bool,
    view: ViewGiven,
) -> Result<LightProgram, String> {
    // The receivers draw both eyes in one multiview pass where the run
    // takes them (docs/rewrites/native-render/stereo-single-pass.md).
    let _stereo = crate::program::stereo_scope();
    // A light material's attenuation volume is bordered: a stage addressed
    // as `BORDER` reads its border colour in the shader, and a fragment
    // behind a frustum light's gel or a sphere's volume reads the border
    // (`light_look::compile`).
    let _border = crate::program::border_scope();
    let _behind = crate::program::behind_scope();
    let t = translate_pass(&PassParts {
        microcode,
        pixel_shader: &look.pixel_shader,
        dims: look.textures.map(light_look::stage_dim),
        biased: look
            .textures
            .map(|s| matches!(s, LightStage::Bitmap { .. })),
        stage_states: &look.stage_states,
        vertex_constants: &look.vertex_constants,
        vertex_defaults: &look.vertex_defaults,
        alpha_test: look.state.alpha_test,
        provided_inputs: provided,
        input_fetch: fetch,
        w_buffer: true,
        shadow,
        sharp_shadow: if sharp { shadow_mask(&shadow) } else { 0 },
        sun_stage: None,
        sun_receive: false,
        view,
    })?;
    crate::program::pixel_parity_fog(&t.def, &look.stage_states, t.dims.map(|d| d.is_some()), true, true)?;
    if look.vertex_constants.iter().any(|r| {
        r.written != 0
            && (PROJECTION_REGISTER..PROJECTION_REGISTER + PROJECTION_DWORDS / 4)
                .contains(&usize::from(r.index))
    }) {
        return Err("material writes into the shadow projection constants".into());
    }
    // The pass's polygon offset is its fragments' (`frame_pixel` keeps it).
    let mut pixel = t.pixel;
    crate::pass_state::DepthOffset::apply(look.state.depth_offset, &mut pixel);
    let vs = shaders::vsh::Program::parse(microcode)
        .map_err(|e| format!("shadow vertex program: {e:?}"))?;
    let set = set_constants(&look.vertex_constants);
    // Layer 14 draws without a shadow projection, including after a shadowed light.
    // The light's frame `c[31..39]` is on the device from `0x0003a550`
    // before layers 10, 11 and 14 draw (`0x00048ee0` writes only `c[40..]`),
    // so a shadow program reads it as the light's own lit passes do.
    let frame = |c: u8| {
        (crate::light_look::FRAME_REGISTER
            ..crate::light_look::FRAME_REGISTER + crate::light_look::FRAME_DWORDS / 4)
            .contains(&usize::from(c))
    };
    let projection = |c: u8| {
        look.layer != OPACITY_LAYER
            && (PROJECTION_REGISTER..PROJECTION_REGISTER + PROJECTION_DWORDS / 4)
                .contains(&usize::from(c))
    };
    // `c[18]` the material does not set is the hardware register, as the
    // last bank upload left it ([`INHERITED_REGISTER`]).
    let mut reads_c18 = false;
    if model {
        use crate::program::{MODEL_ROWS, POSITION_DECOMPRESSION};
        for i in &vs.instructions {
            for s in i.sources() {
                let shaders::vsh::SrcReg::Const { index, relative } = s.reg else {
                    continue;
                };
                if relative && !(MODEL_ROWS..POSITION_DECOMPRESSION).contains(&usize::from(index)) {
                    return Err(format!(
                        "shadow vertex program reads c[a0.x + {index}], outside the node rows"
                    ));
                }
                if !relative && !set(index) && !frame(index) && !projection(index) {
                    if usize::from(index) == INHERITED_REGISTER {
                        reads_c18 = true;
                    } else {
                        return Err(format!("shadow vertex program reads unsupplied c[{index}]"));
                    }
                }
            }
        }
    } else {
        for c in crate::program::constants_read(&vs)? {
            if set(c) || frame(c) || projection(c) {
                continue;
            }
            if usize::from(c) == INHERITED_REGISTER {
                reads_c18 = true;
            } else {
                return Err(format!("shadow vertex program reads unsupplied c[{c}]"));
            }
        }
    }
    let words = microcode[4..4 + 16 * vs.instructions.len()]
        .chunks_exact(4)
        .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
        .collect();
    Ok(LightProgram {
        words,
        def: t.def,
        pixel_options: t.pixel_options,
        inputs: t.inputs,
        inherits_cull: look.inherits_cull,
        copies_target: look.copies_target,
        fog: look.fog,
        reads_c18,
        animation: None,
        stereo_entry: t.vertex_shader.stereo_entry,
        wgsl: t.wgsl,
        stages: look.textures,
        samplers: t.samplers,
        dims: t.dims,
        signed: t.signed,
        vertex: t.vertex,
        pixel,
        colours: look.vector_bindings.clone(),
        state: look.state,
    })
}

/// `base` with the group's 36 projection words in `c[40..48]`.
pub fn shadow_vertex(
    base: &VertexUniforms,
    projection: &[u32; PROJECTION_DWORDS],
) -> VertexUniforms {
    let mut u = base.clone();
    for (reg, words) in u.constants
        [PROJECTION_REGISTER..PROJECTION_REGISTER + PROJECTION_DWORDS / 4]
        .iter_mut()
        .zip(projection.chunks_exact(4))
    {
        *reg = std::array::from_fn(|k| f32::from_bits(words[k]));
    }
    u
}

#[cfg(test)]
mod tests {
    use map::TagId;
    use tags::material::Register;

    use super::*;

    fn program(texcoord_constant: u8) -> Vec<u8> {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg};
        let row = |c, mask| {
            Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(c)), None).to_out(
                false,
                OutReg::Pos,
                mask,
            )
        };
        program(&[
            row(0, 8),
            row(1, 4),
            row(2, 2),
            row(3, 1),
            Inst::mac(MacOp::Mov, Some(O::c(texcoord_constant)), None, None)
                .to_out(false, OutReg::T(0), 0xf),
        ])
    }

    fn look() -> LightLook {
        let mut def = shaders::PixelShaderDef::default();
        (def.final_inputs_abcd, def.final_inputs_efg) =
            shaders::psh::d3d_default_final_combiner(false, false);
        LightLook {
            layer: CASTER_LAYER,
            pass: TagId(0xe000_0200),
            implementation: 2,
            vertex_shader: TagId(0xe000_0010),
            textures: [LightStage::Empty; 4],
            stage_states: Vec::new(),
            pixel_shader: def.to_bytes(),
            vertex_constants: Vec::new(),
            vertex_defaults: Vec::new(),
            vector_bindings: Vec::new(),
            state: crate::pass_state::PassState {
                blend: None,
                blend_constant: wgpu::Color::BLACK,
                color_writes: wgpu::ColorWrites::ALL,
                depth_write: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                primitive: wgpu::PrimitiveState::default(),
                alpha_test: None,
                stencil: None,
                depth_offset: None,
            },
            inherits_cull: false,
            copies_target: false,
            fog: FogWords::default(),
        }
    }

    #[test]
    fn a_caster_compiles_wgsl_with_its_projection_and_no_light_frame() {
        let p = compile_shadow(&look(), &program(40)).expect("caster program");
        shaders::validate(&p.wgsl).expect("valid WGSL");
        let mut base = VertexUniforms::default();
        base.constants[39] = [7.0; 4];
        base.constants[49] = [8.0; 4];
        let projection: [u32; PROJECTION_DWORDS] = std::array::from_fn(|n| (n as f32).to_bits());
        let u = shadow_vertex(&base, &projection);
        assert_eq!(u.constants[40], [0.0, 1.0, 2.0, 3.0]);
        assert_eq!(u.constants[48], [32.0, 33.0, 34.0, 35.0]);
        assert_eq!(u.constants[39], base.constants[39]);
        assert_eq!(u.constants[49], base.constants[49]);
    }

    /// A caster draws on the map's viewport, not the game view's: a
    /// program reading the game view's window mapping `c[8]` is refused at
    /// load, named.
    #[test]
    fn a_caster_reading_the_game_views_window_mapping_is_refused_named() {
        let why = compile_shadow(&look(), &program(8)).err().expect("refused");
        assert!(why.contains("shadow casters: vertex program reads c[8].x, which the view does not give"), "{why}");
    }

    #[test]
    fn a_shadow_pass_draws_its_polygon_offset_in_its_fragments() {
        let mut offset = look();
        offset.state.depth_offset = Some(crate::pass_state::DepthOffset { units: 3.0, slope: 1.0 });
        let p = compile_shadow(&offset, &program(40)).expect("caster program");
        assert_eq!((p.pixel.depth[1], p.pixel.depth[2]), (3.0, 1.0));
        let plain = compile_shadow(&look(), &program(40)).unwrap();
        assert_eq!((plain.pixel.depth[1], plain.pixel.depth[2]), (0.0, 0.0));
    }

    #[test]
    fn a_receiver_compiles_a_d24_compare_stage() {
        let mut look = look();
        look.layer = RECEIVER_LAYER;
        look.textures[0] = LightStage::DepthShadow;
        let p = compile_receiver(&look, &program(40), false).expect("receiver program");
        shaders::validate(&p.wgsl).expect("valid WGSL");
        assert_eq!(p.pixel_options.sharp_shadow, 0, "retail filters the stage as it asks");
        let shadow = p.pixel_options.shadow[0].expect("D24 stage");
        assert_eq!(shadow.format, DepthFormat::D24);
        assert_eq!(shadow.func, AlphaFunc::Greater);
        assert!(!shadow.linear);
        assert_eq!(shadow.address, [ShadowAddress::Clamp; 2]);
        // `dims` are the stages the pixel shader samples (this test's
        // default combiner samples none); the bound stage is the option's.
        assert_eq!(
            p.pixel_options.texture_dims[0],
            Some(shaders::psh::TextureDim::D2)
        );
    }

    #[test]
    fn a_sharp_receiver_compares_its_shadow_stages_with_the_sharp_edge() {
        let mut look = look();
        look.layer = RECEIVER_LAYER;
        look.textures[0] = LightStage::DepthShadow;
        // The Sharp edge is in the program only where the shader samples the
        // map: stage 0 projects its 3D coordinate (the default combiner
        // samples none, and an unsampled stage has no lookup to sharpen).
        let mut def = shaders::PixelShaderDef::from_bytes(&look.pixel_shader).unwrap();
        def.texture_modes = 2; // TexMode::Project3d, stage 0
        look.pixel_shader = def.to_bytes();
        let retail = compile_receiver(&look, &program(40), false).expect("receiver program");
        let sharp = compile_receiver(&look, &program(40), true).expect("sharp receiver program");
        shaders::validate(&sharp.wgsl).expect("valid WGSL");
        assert_eq!(sharp.pixel_options.sharp_shadow, 0b0001, "only the stage that compares a map");
        assert_ne!(retail.wgsl, sharp.wgsl, "a program of its own, so the GPU passes are not shared");
        assert_eq!(sharp.pixel_options.shadow, retail.pixel_options.shadow, "the compare itself is retail's");
        assert_ne!(crate::light_gpu::light_gpu_key(&retail), crate::light_gpu::light_gpu_key(&sharp));
        // The same stage in a model program.
        let options = light_look::vertex_options();
        let model = compile_receiver_model(&look, &program(40), options.provided_inputs, options.input_fetch, true)
            .expect("sharp model receiver");
        assert_eq!(model.pixel_options.sharp_shadow, 0b0001);
        // A caster draws no compare, so it has nothing to sharpen.
        assert_eq!(compile_shadow(&look, &program(40)).unwrap().pixel_options.sharp_shadow, 0);
    }

    #[test]
    fn opacity_shaders_must_source_their_coordinates_without_a_shadow_projection() {
        let mut look = look();
        look.layer = OPACITY_LAYER;
        let options = light_look::vertex_options();
        for register in [40, 48, 0] {
            let code = program(register);
            for compiled in [
                compile_receiver(&look, &code, false),
                compile_receiver_model(&look, &code, options.provided_inputs, options.input_fetch, false),
            ] {
                if register == 0 {
                    compiled.expect("view constant is supplied on layer 14");
                } else {
                    let reason = compiled.unwrap_err();
                    assert!(
                        reason.contains(&format!("unsupplied c[{register}]")),
                        "{reason}"
                    );
                }
            }
        }
    }

    /// `layer` at the first level with passes 0 and 1 (`TagId(25)`), and
    /// at level 2 with pass 1 (`TagId(75)`); pass 1's implementation is 1.
    fn selected(layer: usize) -> Material {
        use tags::material::{ResolvedImplementation, ResolvedPass};
        let plain = |index| -> ResolvedImplementation {
            let mut imp = light_look::tests::implementation(index, TextureSource::None);
            imp.input_reads = InputReads::default();
            imp.textures[1] = None;
            imp
        };
        let mut m = light_look::tests::material(layer, vec![plain(0)]);
        let second = |pass| ResolvedPass {
            index: 1,
            pass: TagId(pass),
            implementations: vec![plain(1)],
        };
        let mut lod = m.layers[0].clone();
        lod.lod = 2;
        lod.passes = vec![second(75)];
        m.layers[0].passes.push(second(25));
        m.layers.push(lod);
        m
    }

    #[test]
    fn a_shadow_entry_selects_its_lod_and_pass() {
        for layer in [CASTER_LAYER, RECEIVER_LAYER, OPACITY_LAYER] {
            let m = selected(layer);
            let look = |imp, selection| match layer {
                CASTER_LAYER => shadow_look(&m, imp, selection),
                _ => receiver_look(&m, layer, imp, selection),
            };
            assert_eq!(look(1, Some((2, 1))).unwrap().pass, TagId(75), "layer {layer}");
            assert_eq!(look(1, Some((0, 1))).unwrap().pass, TagId(25), "layer {layer}");
            assert_eq!(look(0, Some((0, 0))).unwrap().pass, TagId(0xe000_0200), "layer {layer}");
            assert_eq!(look(1, Some((1, 1))).unwrap_err(), LightRefusal::NoLayer, "layer {layer}");
            assert_eq!(look(1, Some((2, 2))).unwrap_err(), LightRefusal::NoPass(2), "layer {layer}");
            assert_eq!(
                look(0, Some((2, 1))).unwrap_err(),
                LightRefusal::NoImplementation(0),
                "layer {layer}"
            );
            // Without a selection the first level must have one pass.
            assert_eq!(look(0, None).unwrap_err(), LightRefusal::Passes(2), "layer {layer}");
        }
    }

    /// A caster or receiver pass reading the light's engine inputs (scalars
    /// 16 and 17, colours, definition ints) is not refused: the host resolves
    /// the pass with `light_look::engine_inputs`. One reading an input no
    /// one supplies still is, named.
    #[test]
    fn a_shadow_pass_reading_the_lights_inputs_is_not_refused() {
        for layer in [CASTER_LAYER, RECEIVER_LAYER, OPACITY_LAYER] {
            let mut m = selected(layer);
            let reads = InputReads { scalars: light_look::LIGHT_SCALARS, vectors: light_look::LIGHT_VECTORS, ints: light_look::LIGHT_INTS };
            m.layers[0].passes[0].implementations[0].input_reads = reads;
            let look = |m: &Material| match layer {
                CASTER_LAYER => shadow_look(m, 0, Some((0, 0))),
                _ => receiver_look(m, layer, 0, Some((0, 0))),
            };
            assert!(look(&m).is_ok(), "layer {layer}");
            m.layers[0].passes[0].implementations[0].input_reads = InputReads { scalars: 1 << 23, ..reads };
            assert_eq!(
                look(&m).unwrap_err(),
                LightRefusal::Reads(InputReads { scalars: 1 << 23, ..Default::default() }),
                "layer {layer}"
            );
        }
    }

    /// `shadow_buffer_generation` reads `c[18]` (`oT0 = (uv * c[172] * c[18])
    /// * c[20]`) and its material sets neither: the register is the hardware's,
    /// as the last bank upload left it (`0x00018e80`), and the draw puts
    /// the bank's row there. Any other unset register is still refused.
    #[test]
    fn a_caster_reading_c18_takes_the_banks_row() {
        use crate::light_gpu::LightDevice;
        let options = light_look::vertex_options();
        let bank = [0.5f32.to_bits(), 2.0f32.to_bits(), 0.0f32.to_bits(), 1.0f32.to_bits()];
        let device = LightDevice { c18: Some(bank), ..Default::default() };
        for p in [
            compile_shadow(&look(), &program(18)).expect("a world caster"),
            compile_shadow_model(&look(), &program(18), options.provided_inputs, options.input_fetch)
                .expect("a model caster"),
        ] {
            assert!(p.reads_c18);
            let (mut vertex, mut pixel) = (p.vertex.clone(), p.pixel);
            vertex.constants[18] = [9.0; 4];
            device.apply(&p, &mut vertex, &mut pixel);
            assert_eq!(vertex.constants[18], [0.5, 2.0, 0.0, 1.0]);
        }
        let p = compile_shadow(&look(), &program(40)).unwrap();
        assert!(!p.reads_c18, "a program that does not read c[18] takes nothing");
        let mut vertex = p.vertex.clone();
        vertex.constants[18] = [9.0; 4];
        device.apply(&p, &mut vertex, &mut p.pixel.clone());
        assert_eq!(vertex.constants[18], [9.0; 4]);
        assert!(compile_shadow(&look(), &program(19)).unwrap_err().contains("unsupplied c[19]"));
        // A material that sets the row supplies it: nothing is inherited.
        let mut set = look();
        set.vertex_constants.push(Register {
            index: 18,
            value: [1.0; 4],
            written: 0xf,
            origin: tags::material::Origin::Instance,
        });
        assert!(!compile_shadow(&set, &program(18)).unwrap().reads_c18);
    }

    /// A shadow program reading the light's frame `c[31..39]` takes what
    /// the light's call left on the device (`0x0003a550`).
    #[test]
    fn a_shadow_program_reading_the_light_frame_compiles() {
        let options = light_look::vertex_options();
        for c in [31, 35, 39] {
            compile_shadow(&look(), &program(c)).unwrap_or_else(|e| panic!("c[{c}]: {e}"));
            compile_shadow_model(&look(), &program(c), options.provided_inputs, options.input_fetch)
                .unwrap_or_else(|e| panic!("model c[{c}]: {e}"));
        }
        assert!(compile_shadow(&look(), &program(30)).unwrap_err().contains("unsupplied c[30]"));
    }

    /// A light or shadow pass whose combiner reads the fog register
    /// compiles, and its draw puts the device's fog unit and colour in the
    /// pixel uniforms: the pass's own fog words over the device's
    /// (`FogWords::resolve`), turned into the unit as D3D does
    /// (`gfx::guest_program::d3d_fog`), as a water pass's are.
    #[test]
    fn a_pass_reading_the_fog_register_takes_the_devices_fog() {
        use crate::light_gpu::LightDevice;
        let mut def = shaders::PixelShaderDef::default();
        (def.final_inputs_abcd, def.final_inputs_efg) =
            shaders::psh::d3d_default_final_combiner(true, false);
        let mut fogged = look();
        fogged.pixel_shader = def.to_bytes();
        let caster = compile_shadow(&fogged, &program(40)).expect("a fog-reading caster");
        fogged.layer = RECEIVER_LAYER;
        let receiver = compile_receiver(&fogged, &program(40), false).expect("a fog-reading receiver");
        let lit = light_look::compile_light(&fogged, &program(31)).expect("a fog-reading light");
        let plain = compile_shadow(&look(), &program(40)).unwrap();
        assert!(!plain.reads_fog());
        // D3DFOG_LINEAR (3), start 10, end 110, colour 0xff204060, vertex fog off.
        let device: [Option<u32>; 7] = [
            Some(1), Some(3), Some(10.0f32.to_bits()), Some(110.0f32.to_bits()),
            Some(1.0f32.to_bits()), Some(0), Some(0xff20_4060),
        ];
        let expected = (
            gfx::guest_program::d3d_fog(true, 3, 10.0f32.to_bits(), 110.0f32.to_bits(), 1.0f32.to_bits(), false).fog,
            shaders::psh::argb(0xff20_4060),
        );
        for p in [&caster, &receiver, &lit] {
            assert!(p.reads_fog());
            assert_eq!(p.fog_unit(&device), Some(expected));
            let mut pixel = p.pixel;
            LightDevice { fog: p.fog_unit(&device), ..Default::default() }
                .apply(p, &mut p.vertex.clone(), &mut pixel);
            assert_eq!(pixel.fog, expected.0.uniform());
            assert_eq!(pixel.fog_color, expected.1);
        }
        // The pass's own words win over the device's: its FOGENABLE off.
        let mut own = caster.clone();
        own.fog.enable = Some(0);
        let (fog, _) = own.fog_unit(&device).unwrap();
        assert_eq!(fog, gfx::guest_program::d3d_fog(false, 3, 10.0f32.to_bits(), 110.0f32.to_bits(), 1.0f32.to_bits(), false).fog);
        assert_ne!(fog, expected.0);
        // A word neither the pass nor the device holds does not resolve.
        let mut missing = device;
        missing[6] = None;
        assert_eq!(caster.fog_unit(&missing), None);
    }

    #[test]
    fn a_material_cannot_overwrite_the_projection() {
        let mut look = look();
        look.vertex_constants.push(Register {
            index: 40,
            value: [0.0; 4],
            written: 0xf,
            origin: tags::material::Origin::Instance,
        });
        assert!(
            compile_shadow(&look, &program(40))
                .unwrap_err()
                .contains("projection constants")
        );
    }
}
