//! Shader and material fixtures for the native viewport.

use super::{
    CLASSES, FILE, META, META_FILE, NAMES, PAYLOADS, TEX_BASE, TEX_LOD_SIZE, TEX_LTMP,
    TEX_LTMP_SIZE, TEX_PAGE, TEX_PAGE_FILE, TEX_SBSP, TEX_SBSP_SIZE, TEX_SHAD, TEX_SPARE_ITEM,
    fixture_with_textured_bsp, id, put, tag_index, tag_names,
};
use map::FourCC;

/// Where [`fixture_with_layered_bsp`]'s three extra tags are in the
/// metadata (past the textured map's raw block and bitmaps in the file,
/// so its metadata region grows to [`LAYERED_META_SIZE`]): the floor
/// shader's template, its one pass and the pass's vertex shader.
pub const LAYERED_STEM: usize = 0x2600;
pub const LAYERED_SPAS: usize = 0x2700;
pub const LAYERED_VRTX: usize = 0x2a00;
pub const LAYERED_META_SIZE: usize = 0x2e00;
/// The layer the floor's template draws a pass in: one of the world
/// layers the editor draws after the base look.
pub const LAYERED_LAYER: u8 = 5;
/// The pass's colour (`A8R8G8B8`): its pixel shader's final combiner
/// outputs the constant alone.
pub const LAYERED_COLOR: u32 = 0xff00_ff00;

/// [`fixture_with_textured_bsp`] with the floor's shader given a template
/// (`id(10)`) that draws one pass (`id(11)`) in layer [`LAYERED_LAYER`]
/// at the first level of detail, with one implementation: a vertex shader
/// (`id(12)`) whose world classification is the view position the
/// editor's base look takes (`native_render::base_look::world_program`:
/// the view's rows, then the game's window epilogue) and nothing else, a
/// pixel shader
/// whose final combiner outputs [`LAYERED_COLOR`], no textures, and its
/// own states: no blending, depth written, nothing culled. The base map
/// and lightmap are the textured map's, so the base look is unchanged.
/// Everything is invented.
pub fn fixture_with_layered_bsp() -> Vec<u8> {
    layered_bsp(LAYERED_LAYER, &opaque_floor(), false)
}

/// The layered floor's render states: opaque, depth-writing, no cull.
fn opaque_floor() -> [(gfx::state::RenderStateType, u32); 3] {
    use gfx::state::{CullMode, RenderStateType as R};
    [(R::AlphaBlendEnable, 0), (R::ZWriteEnable, 1), (R::CullMode, CullMode::None.xbox_value())]
}


/// Two passes on the textured floor. Layer 1 writes its UVs as RG and its
/// W-depth. Layer 3 samples target 1 in guest window coordinates at equal depth.
/// Both passes take the layer's entry cull.
#[cfg(test)]
pub fn fixture_with_accumulation() -> Vec<u8> {
    layered_bsp(LAYERED_LAYER, &opaque_floor(), true)
}

fn layered_bsp(layer: u8, render_states: &[(gfx::state::RenderStateType, u32)], accumulation: bool) -> Vec<u8> {
    assert!(layer <= 15);
    let layer_count = u16::from(layer) + 1;
    use shaders::psh::bits::{CHAN_ALPHA, ONE, REG_C0, REG_T0, REG_V0, TEX_PROJECT2D, final_efg, inputs};
    const CONSUMER: usize = LAYERED_VRTX + 0x200;

    let mut b = fixture_with_textured_bsp();
    // The metadata region reaches the end of the file.
    put(&mut b, 0x18, LAYERED_META_SIZE as u32);
    put(&mut b, 0x1c, LAYERED_META_SIZE as u32);
    const { assert!(META_FILE + LAYERED_META_SIZE <= FILE) };
    const { assert!(META_FILE + LAYERED_STEM >= TEX_PAGE_FILE + TEX_LOD_SIZE) };
    let mut names = NAMES.to_vec();
    names.extend(
        b"levels\\test\\floor\0levels\\test\\floor_lightmap\0levels\\test\\shaders\\floor\0levels\\test\\bitmaps\\floor\0levels\\test\\bitmaps\\floor_lightmap\0objects\\test\\spare_kit\0levels\\test\\shaders\\layered\0levels\\test\\shaders\\layered_pass\0levels\\test\\shaders\\layered_world\0",
    );
    if accumulation {
        names.extend(b"levels\\test\\shaders\\accumulation_sample\0");
    }
    tag_names(&mut b, &names);
    let mut classes = CLASSES.to_vec();
    classes.extend([
        *b"sbsp", *b"ltmp", *b"shad", *b"bitm", *b"bitm", *b"itmc", *b"stem", *b"spas", *b"vrtx",
    ]);
    let mut payloads = PAYLOADS.to_vec();
    payloads.extend([
        (TEX_SBSP, TEX_SBSP_SIZE),
        (TEX_LTMP, TEX_LTMP_SIZE),
        (TEX_SHAD, 0x100),
        (TEX_BASE, 0x100),
        (TEX_PAGE, 0x100),
        (TEX_SPARE_ITEM, 0x10),
        (LAYERED_STEM, 0x100),
        (LAYERED_SPAS, 0x300),
        (LAYERED_VRTX, 0x200),
    ]);
    if accumulation {
        classes.push(*b"spas");
        payloads.push((CONSUMER, 0x200));
    }
    tag_index(&mut b, &classes, &payloads);
    let file = |at: usize| META_FILE + at;
    let addr = |at: usize| META + at as u32;
    let half = |b: &mut [u8], at: usize, v: u16| b[at..at + 2].copy_from_slice(&v.to_le_bytes());
    // An index range: start in the low 9 bits, count above.
    let range = |start: u16, count: u16| start | count << 9;

    // The shader names its template, in its root and its postprocess.
    let h = file(TEX_SHAD);
    put(&mut b, h, FourCC(*b"stem").as_u32());
    put(&mut b, h + 4, id(10).0);
    put(&mut b, file(TEX_SHAD + 0x60), id(10).0);

    // The template: one level of detail through the requested layer,
    // its one pass the spas with one binding row
    // (no bindings).
    let s = file(LAYERED_STEM);
    for o in [0x40, 0x4c] {
        put(&mut b, s + o, FourCC(*b"shad").as_u32());
        put(&mut b, s + o + 4, u32::MAX);
    }
    let (post, lods, layers, passes, rows) = (
        LAYERED_STEM + 0x60,
        LAYERED_STEM + 0x90,
        LAYERED_STEM + if layer < 8 { 0xa0 } else { 0xd0 },
        LAYERED_STEM + 0xb0,
        LAYERED_STEM + 0xc0,
    );
    put(&mut b, s + 0x58, 1);
    put(&mut b, s + 0x5c, addr(post));
    for (o, count, at) in [
        (0, 1, lods),
        (8, u32::from(layer_count), layers),
        (0x10, 1, passes),
        (0x18, 1, rows),
    ] {
        put(&mut b, file(post) + o, count);
        put(&mut b, file(post) + o + 4, addr(at));
    }
    half(&mut b, file(lods), range(0, layer_count));
    put(&mut b, file(lods) + 2, 1 << layer);
    half(
        &mut b,
        file(layers) + 2 * usize::from(layer),
        range(0, 1),
    );
    put(&mut b, file(passes), FourCC(*b"spas").as_u32());
    put(&mut b, file(passes) + 4, id(11).0);
    half(&mut b, file(passes) + 8, range(0, 1));

    // The pass: one implementation and its render states.
    let p = file(LAYERED_SPAS);
    let (post, imp, states) = (
        LAYERED_SPAS + 0x30,
        LAYERED_SPAS + 0x90,
        LAYERED_SPAS + 0x1d0,
    );
    put(&mut b, p + 0x1c, 1);
    put(&mut b, p + 0x20, addr(post));
    put(&mut b, file(post), 1);
    put(&mut b, file(post) + 4, addr(imp));
    put(&mut b, file(post) + 0x10, render_states.len() as u32);
    put(&mut b, file(post) + 0x14, addr(states));
    let i = file(imp);
    half(&mut b, i + 2, range(0, render_states.len() as u16));
    let constant = [LAYERED_COLOR; 8];
    let pixel = shaders::PixelShaderDef {
        final_inputs_abcd: inputs(0, 0, 0, REG_C0),
        final_inputs_efg: final_efg(0, 0, REG_C0 | CHAN_ALPHA, 0),
        constant0: constant,
        final_constant0: LAYERED_COLOR,
        ..Default::default()
    }
    .to_bytes();
    b[i + 6..i + 6 + pixel.len()].copy_from_slice(&pixel);
    put(&mut b, i + 0xfc, FourCC(*b"vrtx").as_u32());
    put(&mut b, i + 0x100, id(12).0);
    use gfx::state::RenderStateType as R;
    let table = gfx::xdk::RenderStateTable::for_build(gfx::xdk::HALO2_BUILD);
    let slot = |t: R| {
        (0..=255u8)
            .find(|&s| R::from_guest_index(&table, u32::from(s)) == Some(t))
            .expect("a guest slot")
    };
    for (n, &(t, v)) in render_states.iter().enumerate() {
        let at = file(states) + 5 * n;
        b[at] = slot(t);
        put(&mut b, at + 1, v);
    }

    // The vertex shader: one classification, the world's.
    let v = file(LAYERED_VRTX);
    let (classification, code_at) = (LAYERED_VRTX + 0x20, LAYERED_VRTX + 0x80);
    // The base look's own position code (`base_look::world_position`):
    // the pass computes the floor's depth as the base look does, bit for
    // bit.
    let code =
        native_render::base_look::world_program(&[]).expect("the base look's position encodes");
    assert!(code_at + code.len() <= LAYERED_VRTX + 0x200);
    put(&mut b, v + 4, 1);
    put(&mut b, v + 8, addr(classification));
    put(&mut b, file(classification) + 0xc, code.len() as u32);
    put(&mut b, file(classification) + 0x10, addr(code_at));
    b[file(code_at)..file(code_at) + code.len()].copy_from_slice(&code);
    if accumulation {
        // List the layer 1 and 3 passes separately. Both use the empty
        // binding row; the consumer's two engine bindings come from spas.
        put(&mut b, file(LAYERED_STEM + 0x60 + 0x10), 2);
        // Two 10-byte passes; move the rows out of their way.
        put(&mut b, file(LAYERED_STEM + 0x60 + 0x1c), addr(LAYERED_STEM + 0xe0));
        put(&mut b, file(lods) + 2, (1 << 1) | (1 << 3));
        half(&mut b, file(layers) + 2 * usize::from(LAYERED_LAYER), 0);
        half(&mut b, file(layers) + 2, range(0, 1));
        half(&mut b, file(layers) + 6, range(1, 1));
        let consumer_pass = file(passes) + 10;
        put(&mut b, consumer_pass, FourCC(*b"spas").as_u32());
        put(&mut b, consumer_pass + 4, id(13).0);
        half(&mut b, consumer_pass + 8, range(0, 1));

        // The producer uses the same opaque state as the layered floor,
        // omitting its third state (CULLMODE) so the section winding matters.
        half(&mut b, i + 2, range(0, 2));
        let pixel = |register, texture_modes| shaders::PixelShaderDef {
            texture_modes,
            final_inputs_abcd: inputs(0, 0, 0, register),
            final_inputs_efg: final_efg(0, 0, ONE | CHAN_ALPHA, 0),
            ..Default::default()
        }.to_bytes();
        let gradient = pixel(REG_V0, 0);
        b[i + 6..i + 6 + gradient.len()].copy_from_slice(&gradient);

        // The lightmapped consumer shares the vertex shader and inherits
        // cull. Its pixel shader fetches only stage 0.
        let post = CONSUMER + 0x30;
        let imp = CONSUMER + 0x90;
        let textures = CONSUMER + 0x1c8;
        let states = CONSUMER + 0x1d0;
        put(&mut b, file(CONSUMER) + 0x1c, 1);
        put(&mut b, file(CONSUMER) + 0x20, addr(post));
        for (off, count, at) in [(0, 1, imp), (8, 2, textures), (0x10, 3, states)] {
            put(&mut b, file(post) + off, count);
            put(&mut b, file(post) + off + 4, addr(at));
        }
        let imp = file(imp);
        half(&mut b, imp, range(0, 2));
        half(&mut b, imp + 2, range(0, 3));
        let sampled = pixel(REG_T0, TEX_PROJECT2D);
        b[imp + 6..imp + 6 + sampled.len()].copy_from_slice(&sampled);
        put(&mut b, imp + 0xfc, FourCC(*b"vrtx").as_u32());
        put(&mut b, imp + 0x100, id(12).0);
        b[file(textures)..file(textures) + 8].copy_from_slice(&[0xff, 3, 0, 0, 0xff, 11, 3, 0]);
        // Copy ALPHABLENDENABLE and ZWRITEENABLE, then disable depth writes
        // and require the producer's W-depth.
        b.copy_within(file(LAYERED_SPAS + 0x1d0)..file(LAYERED_SPAS + 0x1d0) + 10, file(states));
        put(&mut b, file(states) + 6, 0);
        b[file(states) + 10] = slot(R::ZFunc);
        put(&mut b, file(states) + 11, gfx::state::CompareFunc::Equal.xbox_value());

        // world_program leaves clip.xy / w * c10.xy in r0.xy and clip.w
        // in r0.w. PROJECT2D divides the interpolated texels by q.
        use shaders::vsh::encode::{Inst, Operand as O};
        use shaders::vsh::{MacOp, OutReg};
        let code = native_render::base_look::world_program(&[
            Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(false, OutReg::D0, 0xf),
            Inst::mac(MacOp::Add, Some(O::r(0)), None, Some(O::c(11))).to_temp(2, 0xc),
            Inst::mac(MacOp::Mul, Some(O::r(2)), Some(O::r(0).swz("w")), None)
                .to_out(false, OutReg::T(0), 0xc),
            Inst::mac(MacOp::Mov, Some(O::r(0)), None, None).to_out(false, OutReg::T(0), 1),
        ]).unwrap();
        assert!(code_at + code.len() <= CONSUMER);
        put(&mut b, file(classification) + 0xc, code.len() as u32);
        b[file(code_at)..file(code_at) + code.len()].copy_from_slice(&code);
    }
    b
}

/// Where [`fixture_with_shader_colour`]'s floor shader keeps its one
/// colour parameter (postprocess `+0x0c`), and where its template keeps
/// the one binding row that feeds it (postprocess `+0x20`).
pub const SHADER_COLOURS: usize = TEX_SHAD + 0xf0;
pub const STEM_BINDINGS: usize = LAYERED_STEM + 0xd0;
/// The colour parameter's value as the fixture writes it: the pass's own
/// colour, so the picture is [`fixture_with_layered_bsp`]'s until it is
/// edited.
pub const SHADER_COLOUR: u32 = LAYERED_COLOR;
/// The binding word that names the final combiner's first constant
/// (`tags::shader::ParameterBinding`: register 8 in bits 6 to 9, `c0`),
/// and its channel mask selector: red, green and blue
/// (`tags_material::CHANNEL_MASKS[4]`).
pub const FINAL_C0: u16 = 0x200;
pub const RGB_MASK: u8 = 4;

/// [`fixture_with_layered_bsp`] with the floor shader given one colour
/// parameter ([`SHADER_COLOUR`]) and the template one binding that puts
/// it in the final combiner's first constant, which the pass's pixel
/// shader outputs: an edit of the colour changes the pass's colour. The
/// pass draws in `layer` (the layered map's is [`LAYERED_LAYER`]).
/// Everything is invented.
pub fn fixture_with_shader_colour(layer: u8) -> Vec<u8> {
    assert!(layer < 6, "the template lists layers 0 to 5");
    let mut b = fixture_with_layered_bsp();
    let file = |at: usize| META_FILE + at;
    let addr = |at: usize| META + at as u32;
    let half = |b: &mut [u8], at: usize, v: u16| b[at..at + 2].copy_from_slice(&v.to_le_bytes());
    let range = |start: u16, count: u16| start | count << 9;

    // The shader's postprocess: one colour.
    let post = file(TEX_SHAD + 0x60);
    put(&mut b, post + 0xc, 1);
    put(&mut b, post + 0x10, addr(SHADER_COLOURS));
    put(&mut b, file(SHADER_COLOURS), SHADER_COLOUR);

    // The template: its one implementation row binds colour 0, through
    // one binding, to the final combiner's c0.
    let (stem_post, lods, layers, rows) = (
        file(LAYERED_STEM + 0x60),
        file(LAYERED_STEM + 0x90),
        file(LAYERED_STEM + 0xa0),
        file(LAYERED_STEM + 0xc0),
    );
    put(&mut b, stem_post + 0x20, 1);
    put(&mut b, stem_post + 0x24, addr(STEM_BINDINGS));
    half(&mut b, rows + 2, range(0, 1));
    let at = file(STEM_BINDINGS);
    half(&mut b, at, FINAL_C0);
    b[at + 2] = RGB_MASK;
    b[at + 3] = 0;

    // The pass moves to `layer`.
    if layer != LAYERED_LAYER {
        half(&mut b, layers + 2 * usize::from(LAYERED_LAYER), 0);
        half(&mut b, layers + 2 * usize::from(layer), range(0, 1));
        put(&mut b, lods + 2, 1 << layer);
    }
    b
}

/// The binding word that names the first constant of a pass's second
/// combiner stage (register 1 in bits 6 to 9, `c0`): a glow's colour in the
/// pass of [`fixture_with_glow`].
pub const SECOND_C0: u16 = 0x40;
/// Every texel of [`fixture_with_glow`]'s glow picture.
pub const GLOW_RGBA: [u8; 4] = [64, 64, 64, 255];

/// [`fixture_with_shader_colour`] whose floor glows: its shader has a second
/// picture, 4 by 4 texels of [`GLOW_RGBA`] in the place of the lightmap's
/// page (`id(8)`), as what it glows by, its pass is one that lights a thing
/// by itself, and its one colour is that glow's. Everything is invented.
pub fn fixture_with_glow() -> Vec<u8> {
    let [r, g, b, a] = GLOW_RGBA;
    // Its bytes are B, G, R, A.
    second_picture(b"levels\\test\\self_illumination_ok\0", 11, [b, g, r, a])
}

/// The number every texel of [`fixture_with_bumps`]'s bumps is.
pub const BUMP_NUMBER: u8 = 3;

/// [`fixture_with_glow`] whose floor has bumps in the place of its glow: the
/// second picture holds [`BUMP_NUMBER`]s into the executable's table of
/// directions (`P8Bump`). As in a real shader no parameter of its own names
/// them: the template hands them to the first stage of the pass, which reads
/// bumps there. Everything is invented.
pub fn fixture_with_bumps() -> Vec<u8> {
    let mut b = second_picture(b"test\\bumped_environment_additive\0", 17, [BUMP_NUMBER; 4]);
    let file = |at: usize| META_FILE + at;
    let half = |b: &mut [u8], at: usize, v: u16| b[at..at + 2].copy_from_slice(&v.to_le_bytes());
    let range = |start: u16, count: u16| start | count << 9;
    // What it glows by is none.
    half(&mut b, file(PARAMETERS) + 4, u16::MAX);
    // The template's second binding: picture 1 goes to texture slot 0.
    put(&mut b, file(LAYERED_STEM + 0x60) + 0x20, 2);
    b[file(STEM_BINDINGS) + 4..file(STEM_BINDINGS) + 8].copy_from_slice(&[0, 0, 0, 1]);
    half(&mut b, file(LAYERED_STEM + 0xc0), range(1, 1));
    // The pass reads slot 0 at stage 0.
    const TEXTURES: usize = LAYERED_SPAS + 0x1c8;
    let post = file(LAYERED_SPAS + 0x30);
    put(&mut b, post + 8, 1);
    put(&mut b, post + 0xc, META + TEXTURES as u32);
    b[file(TEXTURES)..file(TEXTURES) + 4].fill(0);
    half(&mut b, file(LAYERED_SPAS + 0x90), range(0, 1));
    b
}

/// Which picture each parameter of a shader with a second picture is.
const PARAMETERS: usize = TEX_SHAD + 0x54;

/// [`fixture_with_shader_colour`] whose floor's shader has a second picture,
/// the lightmap's page in the bitmap format `format` with `texels` all over,
/// which the pass, named `lit`, reads first.
fn second_picture(lit: &[u8], format: u16, texels: [u8; 4]) -> Vec<u8> {
    const PASS: &[u8] = b"levels\\test\\shaders\\layered_pass\0";
    // As long, so the names after it stay where they are.
    assert_eq!(PASS.len(), lit.len());
    const PICTURES: usize = TEX_SHAD + 0xe8;
    const COLOURS: usize = TEX_SHAD + 0xe0;

    let mut b = fixture_with_shader_colour(LAYERED_LAYER);
    let file = |at: usize| META_FILE + at;
    let addr = |at: usize| META + at as u32;
    let half = |b: &mut [u8], at: usize, v: u16| b[at..at + 2].copy_from_slice(&v.to_le_bytes());
    let at = b.windows(PASS.len()).position(|w| w == PASS).expect("the pass's name");
    b[at..at + lit.len()].copy_from_slice(lit);

    let post = file(TEX_SHAD + 0x60);
    b[file(COLOURS)..file(TEX_SHAD + 0x100)].fill(0);
    for (o, count, at) in [(0x4, 2, PICTURES), (0xc, 1, COLOURS), (0x5c, 2, PARAMETERS)] {
        put(&mut b, post + o, count);
        put(&mut b, post + o + 4, addr(at));
    }
    put(&mut b, file(COLOURS), SHADER_COLOUR);
    for (n, of) in [id(7), id(8)].into_iter().enumerate() {
        put(&mut b, file(PICTURES) + 12 * n, of.0);
        half(&mut b, file(PARAMETERS) + 4 * n, n as u16);
        half(&mut b, file(PARAMETERS) + 4 * n + 2, u16::MAX);
    }
    half(&mut b, file(STEM_BINDINGS), SECOND_C0);

    // The page as a plain picture.
    half(&mut b, file(TEX_PAGE) + 0x50 + 0xc, format);
    let texels = texels.repeat(TEX_LOD_SIZE / 4);
    b[TEX_PAGE_FILE..TEX_PAGE_FILE + TEX_LOD_SIZE].copy_from_slice(&texels);
    b
}
