//! Halo 1's transparent meter (`smet`): the heat gauges on the plasma
//! rifle and pistol, the warthog's speedometer. Halo 2 has no stem that
//! draws it, so the pass, its stem and the instance are written here from
//! the Xbox draw, case 9 of the transparent switch (E `0x68e88`..
//! `0x693de`; docs/engine/native-render/h1-shaders.md, "`smet`, meter").
//!
//! The draw packs five colours (`0x11610`: each channel `× 255` rounded,
//! alpha in the top byte), binds the meter's map on one stage with alpha
//! kill on, and runs a four-stage combiner program (stored at `0x2fce60`,
//! set at `0x693ba`):
//!
//! | Stage | Colour | Alpha |
//! |---|---|---|
//! | 0 | `r0 = 4 (extension − t)` | `r0 = 8 t.b × gradient` |
//! | 1 | `r0 = lerp(min, max, r0.a)` | `r0 = 1 − 2 r0.b`, the flash band |
//! | 2 | `r0 = r0 + r0.a × flash` (`−` when the flash is negative) | `r0 = t.b + ½ − value` |
//! | 3 | `r0.a ≥ ½`: background, else `r0` | `r0.a ≥ ½`: background alpha, else meter alpha |
//! | final | `r0 × t.a` | `r0.a` |
//!
//! so a texel whose blue is under the value shows the gradient by its own
//! blue, the rest the background, inside the map's alpha. The blend
//! (`0x6919a`..`0x691f0`) adds the result over the target times the tint:
//! `src × meter brightness + dst × tint`, or in tint mode 2
//! `src × tint × brightness + dst × src alpha`, where the alpha is the
//! meter's or the background's transparency.

use h1_contract::shaders::meter as m;
use h1_map::{Group, TagRef};
use map::TagId;
use map::build::Block;
use shaders::psh::PixelShaderDef;
use tags::effects::function::FunctionType;
use tags::shader::{
    ImplementationBindings, IndexRange, ParameterBinding, TagRef as H2Ref, TemplateLod,
    TemplatePass, TemplatePostprocess,
};

use super::model_effects::{property, source};
use super::{FILTER_LINEAR, FILTER_POINT, SPAS, Sampling, encode, pass_sampled, stem};
use crate::shad::{self, AnimTree, Bound, Layout, Root};
use crate::{Error, Result};

/// The vertex program: retail's meters draw with it (`h2 shader` on
/// `objects\weapons\rifle\plasma_rifle\shaders\plasma_rifle_gauge`), stage
/// 1's coordinates the model's, through the rows `c[20]` and `c[21]`.
pub const METER_VERTEX: &str = r"rasterizer\vertex_shaders_xbox\transparent_generic_reflection";

/// [`m::FLAGS`] bits the draw reads.
const TWO_SIDED: u16 = 1 << 1;
const FLASH_NEGATIVE: u16 = 1 << 2;
const TINT_MODE_2: u16 = 1 << 3;
const UNFILTERED: u16 = 1 << 4;

/// `0x1f0ab0`: the gradient's scale, `r0.a = 8 t.b / max(8 g, 1)`.
const GRADIENT_SCALE: f32 = 8.0;

/// An `smet` as the draw reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Meter {
    /// The map: blue the threshold, alpha the shape.
    pub map: h1_map::TagId,
    flags: u16,
    min: [f32; 3],
    max: [f32; 3],
    background: [f32; 3],
    flash: [f32; 3],
    tint: [f32; 3],
    meter_transparency: f32,
    background_transparency: f32,
    /// The value's source; none reads 1 (E `0x68ea6`).
    value: Option<&'static str>,
    /// The flash extension's source; none reads 1 (E `0x68eae`).
    flash_extension: Option<&'static str>,
}

fn word(b: &[u8], at: usize) -> Result<u16> {
    b.get(at..at + 2)
        .map(|v| u16::from_le_bytes([v[0], v[1]]))
        .ok_or(Error::Invalid("truncated meter field"))
}

fn scalar(b: &[u8], at: usize) -> Result<f32> {
    b.get(at..at + 4)
        .and_then(|v| v.try_into().ok())
        .map(f32::from_le_bytes)
        .filter(|v| v.is_finite())
        .ok_or(Error::Invalid("invalid meter scalar"))
}

fn rgb(b: &[u8], at: usize) -> Result<[f32; 3]> {
    Ok([scalar(b, at)?, scalar(b, at + 4)?, scalar(b, at + 8)?])
}

/// `0x11610`: alpha and colour as the combiner constant the draw packs.
pub fn pack(alpha: f32, rgb: [f32; 3]) -> u32 {
    let byte = |x: f32| ((x * 255.0).round_ties_even() as i64 & 0xff) as u32;
    byte(alpha) << 24 | byte(rgb[0]) << 16 | byte(rgb[1]) << 8 | byte(rgb[2])
}

impl Meter {
    /// Reads an `smet`'s root. A source the draw scales by that no
    /// property here writes (meter brightness, flash brightness, gradient)
    /// is a named error: retail's meters (the disc's three) set none.
    pub fn read(data: &[u8]) -> Result<Self> {
        let map = TagRef::read(data, m::MAP)
            .filter(|r| r.group == Group::new(b"bitm") && !r.id.is_none())
            .ok_or(Error::Invalid("meter without a map"))?;
        for (at, refusal) in [
            (
                m::METER_BRIGHTNESS_SOURCE,
                "a meter brightness source is not converted",
            ),
            (
                m::FLASH_BRIGHTNESS_SOURCE,
                "a meter flash brightness source is not converted",
            ),
            (
                m::GRADIENT_SOURCE,
                "a meter gradient source is not converted",
            ),
        ] {
            if source(data, at, "unsupported meter source")?.is_some() {
                return Err(Error::Invalid(refusal));
            }
        }
        Ok(Self {
            map: map.id,
            flags: word(data, m::FLAGS)?,
            min: rgb(data, m::GRADIENT_MIN)?,
            max: rgb(data, m::GRADIENT_MAX)?,
            background: rgb(data, m::BACKGROUND)?,
            flash: rgb(data, m::FLASH)?,
            tint: rgb(data, m::TINT)?,
            meter_transparency: scalar(data, m::METER_TRANSPARENCY)?,
            background_transparency: scalar(data, m::BACKGROUND_TRANSPARENCY)?,
            value: source(data, m::VALUE_SOURCE, "unsupported meter value source")?,
            flash_extension: source(
                data,
                m::FLASH_EXTENSION_SOURCE,
                "unsupported meter flash extension source",
            )?,
        })
    }

    fn mode_2(&self) -> bool {
        self.flags & TINT_MODE_2 != 0
    }

    /// The five colours, as the draw packs them (`0x69072`..`0x690cb`,
    /// tint mode 2 at `0x68fc2`..`0x6906e`), with the sources this does
    /// not animate at their unread value 1 and the value and extension
    /// at 1 until their property writes them.
    pub fn colors(&self) -> [u32; 5] {
        // The gradient source is refused, so the gradient reads 1.
        let gradient = 1.0 / GRADIENT_SCALE.max(1.0);
        let (background_alpha, meter_alpha) = if self.mode_2() {
            (self.background_transparency, self.meter_transparency)
        } else {
            (0.0, 1.0)
        };
        [
            pack(1.0, self.min),
            pack(gradient, self.max),
            pack(background_alpha, self.background),
            pack(1.0, self.flash),
            pack(meter_alpha, self.tint),
        ]
    }

    /// The pass: the combiner program, the map on stage 1 with alpha kill
    /// (E `0x6929c`: texture state `0x15`, `ALPHAKILL` in that XDK's order,
    /// set to 4; `0x0a` to `0x0f` are the address modes and filters), point sampled when
    /// unfiltered (`0x69112`..`0x69155`), no depth writes, culled unless
    /// two-sided (`0x6915a`), and the blend (`0x6919a`..`0x691f0`).
    ///
    /// The meter brightness is 1 (its source is refused by [`Self::read`])
    /// so the source factor `CONSTANTALPHA` is one, and the one blend
    /// constant is the tint.
    pub fn pass(&self, vertex: TagId) -> Result<Block> {
        let filter = if self.flags & UNFILTERED != 0 {
            FILTER_POINT
        } else {
            FILTER_LINEAR
        };
        let (src, dst) = if self.mode_2() {
            (0x8001, 0x302)
        } else {
            (1, 0x8001)
        };
        let mut states = vec![
            (67, 0x10101),
            (59, 1),
            (60, 0),
            (64, 0),
            (62, src),
            (63, dst),
            (74, 0x8006),
            (75, self.colors()[4]),
        ];
        let mut restore = vec![(67, 0x0101_0101)];
        if self.flags & TWO_SIDED != 0 {
            states.push((147, 0));
            restore.push((147, 0x900));
        }
        pass_sampled(
            vertex,
            &pixel(self.flags & FLASH_NEGATIVE != 0),
            &[(0xff, 0), (0, 0)],
            [1; 4],
            Sampling {
                filter,
                mip_filter: filter,
                alpha_kill: true,
            },
            &states,
            &restore,
            &[],
            &[],
            0,
        )
    }

    /// The instance: the map, its rows, the five colours, and the value and
    /// flash extension driven by their object functions (the A to D
    /// outputs, `a_out` to `d_out`).
    pub fn instance(&self, template: TagId, map: Bound) -> Result<Block> {
        let layout = Layout {
            stem: "",
            word_14: 5,
            ints: [0, 0],
            bitmaps: &[],
            colors: &[],
            vectors: &[],
            root: Root::None,
            animation: None,
            tint: None,
        };
        let vectors = [[map.scale[0], 0.0, 0.0, 0.0], [0.0, map.scale[1], 0.0, 0.0]];
        let mut record = shad::build_record(
            &layout,
            template,
            &[Some(map)],
            &self.colors(),
            &vectors,
            None,
        )?;
        let (inputs, tree): (Vec<&'static str>, Option<&AnimTree>) =
            match (self.value, self.flash_extension) {
                (None, None) => (Vec::new(), None),
                (Some(v), None) => (vec![v], Some(&VALUE_TREE)),
                (None, Some(e)) => (vec![e], Some(&EXTENSION_TREE)),
                (Some(v), Some(e)) => (vec![v, e], Some(&BOTH_TREE)),
            };
        if let Some(tree) = tree {
            let properties: Vec<_> = inputs
                .into_iter()
                .map(|i| property(Some(i), 1.0, FunctionType::Identity, [0.0, 1.0]))
                .collect();
            shad::animate_ranges(&mut record, tree, &properties, 1)?;
        }
        encode(shad::shad_def(), &record)
    }
}

/// Where each colour of [`Meter::colors`] goes: `(stage, c1, colour)`.
/// E `0x692ad`..`0x6935c`: `PSConstant0` of stages 0 to 3 the extension,
/// the value, the value, the background; `PSConstant1` the gradient, the
/// gradient, the extension, the tint.
pub const CONSTANTS: [(u8, bool, u8); 8] = [
    (0, false, 3),
    (0, true, 1),
    (1, false, 0),
    (1, true, 1),
    (2, false, 0),
    (2, true, 3),
    (3, false, 2),
    (3, true, 4),
];

/// A colour binding's target word: bits 6 to 9 the stage, bit 10 `c1`.
const fn target(stage: u8, c1: bool) -> u16 {
    (stage as u16) << 6 | if c1 { 0x400 } else { 0 }
}

/// The value (colour 0's alpha) at stages 1 and 2's `c0`, alpha lane (3).
const VALUE_TARGETS: [[u8; 4]; 2] = [[0x40, 0, 3, 0], [0x80, 0, 3, 0]];
/// The flash extension (colour 3's alpha) at stage 0's `c0` and stage 2's
/// `c1`.
const EXTENSION_TARGETS: [[u8; 4]; 2] = [[0x00, 0, 3, 0], [0x80, 4, 3, 0]];

const VALUE_TREE: AnimTree = AnimTree {
    layers: 25,
    animated_layer: 15,
    implementation: [(0, 0), (0, 0), (0, 0), (0, 2), (0, 0)],
    bindings: &VALUE_TARGETS,
};
const EXTENSION_TREE: AnimTree = AnimTree {
    bindings: &EXTENSION_TARGETS,
    ..VALUE_TREE
};
const BOTH_TREE: AnimTree = AnimTree {
    implementation: [(0, 0), (0, 0), (0, 0), (0, 4), (0, 0)],
    bindings: &[
        [0x40, 0, 3, 0],
        [0x80, 0, 3, 0],
        [0x00, 0, 3, 1],
        [0x80, 4, 3, 1],
    ],
    ..VALUE_TREE
};

/// The stem: layer 15's one pass, the map on slot 0, each colour into its
/// constants (both lanes), and the map's rows into `c[20]` and `c[21]` as
/// retail's `meter_active_camo` binds them (words `0x1d2`, `0x1f3`).
pub fn meter_stem(pass: TagId) -> Result<Block> {
    let range = |start: u16, count: u8| IndexRange { start, count };
    let mut layers = vec![IndexRange::default(); 25];
    layers[15] = range(0, 1);
    let mut bindings = vec![ParameterBinding {
        word: 0,
        b2: 0,
        source: 0,
    }];
    for (stage, c1, colour) in CONSTANTS {
        for lane in [3, 4] {
            bindings.push(ParameterBinding {
                word: target(stage, c1),
                b2: lane,
                source: colour,
            });
        }
    }
    for (source, word) in [0x01d2, 0x01f3].into_iter().enumerate() {
        bindings.push(ParameterBinding {
            word,
            b2: 0,
            source: source as u8,
        });
    }
    let colours = (CONSTANTS.len() * 2) as u8;
    stem(
        &TemplatePostprocess {
            lods: vec![TemplateLod {
                layers: range(0, 25),
                layer_mask: 1 << 15,
                unknown_6: 0,
            }],
            layers,
            passes: vec![TemplatePass {
                pass: H2Ref {
                    group: SPAS,
                    id: pass,
                },
                implementations: range(0, 1),
            }],
            implementations: vec![ImplementationBindings {
                bitmaps: range(0, 1),
                pixel_constants: range(1, colours),
                vertex_constants: range(1 + u16::from(colours), 2),
            }],
            bindings,
        },
        |id| id,
    )
}

/// The combiner program of `0x692ad`..`0x693b0`, its map on stage 1 (t1)
/// where Halo 1 has it on stage 0: the vertex program gives stage 1 the
/// model's coordinates.
pub fn pixel(flash_negative: bool) -> PixelShaderDef {
    use shaders::psh::bits::*;

    let t = REG_T1;
    let r0a = REG_R0 | CHAN_ALPHA;
    let mut ps = PixelShaderDef {
        texture_modes: texture_modes([TEX_NONE, TEX_PROJECT2D, TEX_NONE, TEX_NONE]),
        combiner_count: 4 | COUNT_MUX_MSB | COUNT_UNIQUE_C0 | COUNT_UNIQUE_C1,
        final_inputs_abcd: inputs(REG_R0, t | CHAN_ALPHA, REG_ZERO, REG_ZERO),
        final_inputs_efg: final_efg(REG_ZERO, REG_ZERO, r0a, 0),
        ..Default::default()
    };
    let sum = |shift| outputs(REG_ZERO, REG_ZERO, REG_R0, shift);

    // 0: the flash band's distance and the gradient position.
    ps.rgb_inputs[0] = inputs(REG_C0 | CHAN_ALPHA, ONE, t | MAP_SIGNED_NEGATE, ONE);
    ps.rgb_outputs[0] = sum(OUT_SHIFTLEFT_2);
    ps.alpha_inputs[0] = inputs(REG_C1 | CHAN_ALPHA, t, REG_C1 | CHAN_ALPHA, t);
    ps.alpha_outputs[0] = sum(OUT_SHIFTLEFT_2);

    // 1: the gradient between c0 and c1; the flash weight from blue.
    ps.rgb_inputs[1] = inputs(r0a | MAP_UNSIGNED_INVERT, REG_C0, r0a, REG_C1);
    ps.rgb_outputs[1] = sum(OUT_IDENTITY);
    ps.alpha_inputs[1] = inputs(REG_R0 | MAP_EXPAND_NEGATE, ONE, REG_ZERO, REG_ZERO);
    ps.alpha_outputs[1] = outputs(REG_R0, REG_ZERO, REG_ZERO, OUT_IDENTITY);

    // 2: the flash added (or taken away); the threshold against the value.
    let flash = if flash_negative {
        REG_C1 | MAP_SIGNED_NEGATE
    } else {
        REG_C1
    };
    ps.rgb_inputs[2] = inputs(REG_R0, ONE, r0a, flash);
    ps.rgb_outputs[2] = sum(OUT_IDENTITY);
    ps.alpha_inputs[2] = inputs(t, ONE, REG_C0 | CHAN_ALPHA | MAP_HALFBIAS_NEGATE, ONE);
    ps.alpha_outputs[2] = sum(OUT_IDENTITY);

    // 3: under the value the meter, else the background.
    ps.rgb_inputs[3] = inputs(REG_R0, ONE, REG_C0, ONE);
    ps.rgb_outputs[3] = sum(OUT_AB_CD_MUX);
    ps.alpha_inputs[3] = inputs(REG_C1 | CHAN_ALPHA, ONE, REG_C0 | CHAN_ALPHA, ONE);
    ps.alpha_outputs[3] = sum(OUT_AB_CD_MUX);
    ps
}

#[cfg(test)]
mod tests {
    use super::*;
    use shaders::psh::{PixelOptions, TextureDim, interp};

    struct Texel([f32; 4]);

    impl interp::Sampler for Texel {
        fn sample(&self, stage: usize, dim: TextureDim, _: [f32; 3]) -> [f32; 4] {
            assert_eq!((stage, dim), (1, TextureDim::D2));
            self.0
        }
    }

    fn unpack(c: u32) -> [f32; 4] {
        let ch = |s: u32| ((c >> s) & 0xff) as f32 / 255.0;
        [ch(16), ch(8), ch(0), ch(24)]
    }

    /// The program run with the constants where [`CONSTANTS`] puts them.
    fn run(meter: &Meter, value: f32, extension: f32, texel: [f32; 4]) -> [f32; 4] {
        let mut colors = meter.colors();
        colors[0] = colors[0] & 0x00ff_ffff | pack(value, [0.0; 3]);
        colors[3] = colors[3] & 0x00ff_ffff | pack(extension, [0.0; 3]);
        let mut u = interp::Uniforms::default();
        for (stage, c1, colour) in CONSTANTS {
            let bank = if c1 { &mut u.c1 } else { &mut u.c0 };
            bank[usize::from(stage)] = unpack(colors[usize::from(colour)]);
        }
        interp::run(
            &pixel(meter.flags & FLASH_NEGATIVE != 0),
            &PixelOptions::default(),
            &interp::Inputs::default(),
            &u,
            &Texel(texel),
        )
        .unwrap()
    }

    /// The plasma rifle's `gauge` (V: the disc's `smet`): green to red,
    /// a blue background, tint (0.8, 1, 0.8), value source B.
    fn gauge() -> Meter {
        Meter {
            map: h1_map::TagId(7),
            flags: 0,
            min: [0.0, 1.0, 0.0],
            max: [1.0, 0.0, 0.0],
            background: [0.4, 0.4, 1.0],
            flash: [0.0; 3],
            tint: [0.8, 1.0, 0.8],
            meter_transparency: 0.0,
            background_transparency: 1.0,
            value: Some("b_out"),
            flash_extension: None,
        }
    }

    fn close(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 2.0 / 255.0)
    }

    #[test]
    fn a_texel_under_the_value_shows_the_gradient_by_its_blue() {
        let g = gauge();
        // Blue 0.25 under the value 0.6: a quarter of the way green to red.
        let lit = run(&g, 0.6, 1.0, [0.25, 0.25, 0.25, 1.0]);
        assert!(close(lit, [0.25, 0.75, 0.0, 1.0]), "{lit:?}");
        // Over the value: the background, alpha 0.
        let unlit = run(&g, 0.6, 1.0, [0.75, 0.75, 0.75, 1.0]);
        assert!(close(unlit, [0.4, 0.4, 1.0, 0.0]), "{unlit:?}");
    }

    #[test]
    fn the_maps_alpha_is_the_shape() {
        let g = gauge();
        let half = run(&g, 0.6, 1.0, [0.25, 0.25, 0.25, 0.5]);
        assert!(close(half, [0.125, 0.375, 0.0, 1.0]), "{half:?}");
        let out = run(&g, 0.6, 1.0, [0.25, 0.25, 0.25, 0.0]);
        assert!(close(out, [0.0, 0.0, 0.0, 1.0]), "{out:?}");
    }

    #[test]
    fn the_flash_lights_texels_at_or_past_the_extension() {
        let g = Meter {
            flash: [0.0, 0.0, 0.5],
            ..gauge()
        };
        // Extension 0.5: blue 0.25, more than an eighth under it, no flash.
        let before = run(&g, 1.0, 0.5, [0.25, 0.25, 0.25, 1.0]);
        assert!(close(before, [0.25, 0.75, 0.0, 1.0]), "{before:?}");
        // Blue 0.5 at the extension: the full flash added.
        let at = run(&g, 1.0, 0.5, [0.5, 0.5, 0.5, 1.0]);
        assert!(close(at, [0.5, 0.5, 0.5, 1.0]), "{at:?}");
        // A negative flash takes it away.
        let neg = Meter {
            flags: FLASH_NEGATIVE,
            ..g
        };
        let taken = run(&neg, 1.0, 0.5, [0.5, 0.5, 0.5, 1.0]);
        assert!(close(taken, [0.5, 0.5, 0.0, 1.0]), "{taken:?}");
    }

    #[test]
    fn tint_mode_2_carries_the_transparencies_as_alpha() {
        let g = Meter {
            flags: TINT_MODE_2,
            meter_transparency: 0.25,
            background_transparency: 0.75,
            ..gauge()
        };
        let lit = run(&g, 0.6, 1.0, [0.25, 0.25, 0.25, 1.0]);
        assert!((lit[3] - 0.25).abs() < 2.0 / 255.0, "{lit:?}");
        let unlit = run(&g, 0.6, 1.0, [0.75, 0.75, 0.75, 1.0]);
        assert!((unlit[3] - 0.75).abs() < 2.0 / 255.0, "{unlit:?}");
    }

    #[test]
    fn colours_pack_as_the_draw_does() {
        let c = gauge().colors();
        assert_eq!(c[0], 0xff00_ff00);
        // 1 / max(8 × 1, 1) = 0.125: alpha 32.
        assert_eq!(c[1], 0x20ff_0000);
        assert_eq!(c[2], 0x0066_66ff);
        assert_eq!(c[4], 0xffcc_ffcc);
        assert_eq!(pack(0.5, [0.5; 3]) >> 24, 128);
    }

    fn smet(sources: [u16; 5]) -> Vec<u8> {
        let mut d = vec![0u8; m::ROOT_LEN];
        d[m::MAP..m::MAP + 4].copy_from_slice(&Group::new(b"bitm").0.to_le_bytes());
        d[m::MAP + 12..m::MAP + 16].copy_from_slice(&9u32.to_le_bytes());
        for (k, s) in sources.into_iter().enumerate() {
            let at = m::METER_BRIGHTNESS_SOURCE + 2 * k;
            d[at..at + 2].copy_from_slice(&s.to_le_bytes());
        }
        d
    }

    #[test]
    fn reads_the_value_and_extension_sources_and_names_the_rest() {
        let ok = Meter::read(&smet([0, 0, 2, 0, 3])).unwrap();
        assert_eq!(
            (ok.value, ok.flash_extension),
            (Some("b_out"), Some("c_out"))
        );
        assert_eq!(ok.map, h1_map::TagId(9));
        for refused in [
            [1, 0, 0, 0, 0],
            [0, 1, 0, 0, 0],
            [0, 0, 0, 1, 0],
            [0, 0, 5, 0, 0],
        ] {
            assert!(Meter::read(&smet(refused)).is_err(), "{refused:?}");
        }
        let mut no_map = smet([0; 5]);
        no_map[m::MAP + 12..m::MAP + 16].fill(0xff);
        assert!(Meter::read(&no_map).is_err());
    }

    #[test]
    fn the_stem_binds_each_constant_both_lanes() {
        let built = meter_stem(TagId(0xe200_0001)).unwrap();
        let record = tags::defs::from_built(super::super::def(b"stem"), &built).unwrap();
        let at = |p: &str| record.at(&format!("postprocess[0].{p}")).cloned();
        assert_eq!(at("bindings[1].target"), Some(tags::defs::Val::Int(0)));
        assert_eq!(at("bindings[2].lane_mask"), Some(tags::defs::Val::Int(4)));
        assert_eq!(at("bindings[2].source"), Some(tags::defs::Val::Int(3)));
        // Stage 3's c1 alpha: the tint colour, word 0x4c0.
        assert_eq!(at("bindings[15].target"), Some(tags::defs::Val::Int(0x4c0)));
        assert_eq!(at("bindings[17].target"), Some(tags::defs::Val::Int(0x1d2)));
    }

    #[test]
    fn the_value_drives_stages_1_and_2() {
        let built = gauge()
            .instance(
                TagId(0xe200_0002),
                Bound {
                    id: TagId(0xe300_0003),
                    scale: [1.0; 2],
                    lod_offset: 0.0,
                },
            )
            .unwrap();
        let r = tags::defs::from_built(shad::shad_def(), &built).unwrap();
        assert_eq!(
            r.at("postprocess[0].properties[0].input"),
            Some(&tags::defs::Val::text("b_out"))
        );
        assert_eq!(
            r.at("postprocess[0].animations[0].target"),
            Some(&tags::defs::Val::Int(0x40))
        );
        assert_eq!(
            r.at("postprocess[0].animations[1].target"),
            Some(&tags::defs::Val::Int(0x80))
        );
        assert_eq!(
            r.at("postprocess[0].colors[4].color"),
            Some(&tags::defs::Val::Int(0xffcc_ffcc))
        );
    }
}
