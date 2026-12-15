//! Halo 1 environment self-illumination (Xbox 0x77fe0..0x78523).
//! Halo 2 already draws the surface, its lightmap and its reflection.
//! Layer 7 adds only the illumination terms of the Xbox lighting pass.

use std::collections::HashMap;

use h1_contract::shaders::environment::ILLUMINATION;
use map::FourCC;
use map::build::{Block, TagPayload, TagSet};
use shaders::psh::PixelShaderDef;
use tags::defs::Val;
use tags::effects::function::{Function, FunctionType};

use super::{SPAS, encode, pass};
use crate::shad::{self, AnimTree, Bound, Extras, H1Bound, Layout, Library, Property, Role};
use crate::{Error, Result};

#[derive(Clone, Debug, PartialEq)]
pub struct Illumination {
    // Two colour ramps, then plasma's modulated colour and constant offset.
    colors: [[u32; 2]; 3],
    waves: [Property; 3],
}

impl Illumination {
    pub(crate) fn read(d: &[u8]) -> Option<(Self, H1Bound)> {
        let light = h1_map::TagRef::read(d, ILLUMINATION)?;
        if light.group != h1_map::Group::new(b"bitm") || light.id.is_none() {
            return None;
        }
        let scalar = |at: usize| f32::from_le_bytes(d[at..at + 4].try_into().unwrap());
        let rgb = |at: usize| shad::rgb_color(std::array::from_fn(|i| scalar(at + 4 * i)));
        // 0x78261: each wave reads (clock + phase) / period. The first
        // two interpolate from the second RGB triple to the first.
        let starts = [0x19c, 0x1d8, 0x214];
        let colors = starts.map(|at| [rgb(at), rgb(at + 12)]);
        let waves = std::array::from_fn(|i| {
            let at = starts[i] + 24;
            let wave = d[at];
            let period = scalar(at + 4);
            let period = if period > 0.0 && period.is_finite() {
                period
            } else {
                1.0
            };
            let set = [1.0, scalar(at + 8) / period, 0.0, 1.0];
            let mut f = Function {
                kind: FunctionType::Periodic,
                flags: 0,
                sub_types: [wave; 2],
                range: [0.0, 1.0],
                unknown_0c: [0; 8],
                payload: set
                    .into_iter()
                    .chain(set)
                    .flat_map(f32::to_le_bytes)
                    .collect(),
            };
            if i < 2 {
                // Two H2 colour stops in words a and d.
                f.flags = 0x20;
                f.range[0] = f32::from_bits(colors[i][1]);
                f.unknown_0c[4..].copy_from_slice(&colors[i][0].to_le_bytes());
            }
            Property {
                input: None,
                period,
                function: f.to_bytes(),
            }
        });
        let scale = scalar(ILLUMINATION - 4);
        Some((
            Self { colors, waves },
            H1Bound {
                bitmap: light.id,
                scale: [scale; 2],
            },
        ))
    }

    fn pixel(&self) -> PixelShaderDef {
        // 0x783bd..0x784ba, with the illumination sampler t1 moved to t0.
        // Omit the parallel bump dot and the final lightmap add. The mux
        // and signed mappings in the alpha chain shape the plasma pulse.
        let mut ps = PixelShaderDef {
            combiner_count: 0x11106,
            texture_modes: 1,
            final_inputs_abcd: 0x0c,
            ..PixelShaderDef::default()
        };
        // Difference between the plasma wave and the per-texel phase,
        // in opposite directions centred at 1/2.
        ps.alpha_inputs[0] = 0x1120_b820;
        ps.rgb_inputs[0] = 0x1820_b120;
        ps.alpha_outputs[0] = 0x0c00;
        ps.rgb_outputs[0] = 0x0c00;
        ps.alpha_inputs[1] = 0xdcdc_cccc;
        ps.alpha_outputs[1] = 0x24c00;
        // Extract red and green by dot product, preserve blue in t0.a.
        ps.constant0[2] = 0x00ff_0000;
        ps.constant1[2] = 0x0000_ff00;
        ps.rgb_inputs[2] = 0x0801_0802;
        ps.rgb_outputs[2] = 0x30cd;
        ps.alpha_inputs[2] = 0x1c1c_0820;
        ps.alpha_outputs[2] = 0x00c8;
        // r1 = red * primary + green * secondary.
        ps.constant0[3] = self.colors[0][0];
        ps.constant1[3] = self.colors[1][0];
        ps.rgb_inputs[3] = 0x0c01_0d02;
        ps.rgb_outputs[3] = 0x0d00;
        ps.alpha_inputs[3] = 0x5c5c;
        ps.alpha_outputs[3] = 0x4c00;
        // r0 = (pulse * plasma + offset) * blue + r1.
        ps.constant0[4] = self.colors[2][0];
        ps.constant1[4] = self.colors[2][1];
        ps.rgb_inputs[4] = 0x011c_0220;
        ps.rgb_outputs[4] = 0x0c00;
        ps.rgb_inputs[5] = 0x0c18_0d20;
        ps.rgb_outputs[5] = 0x0c00;
        ps
    }

    pub(crate) fn build(
        &self,
        library: &Library,
        set: &mut TagSet,
        path: &str,
        layout: &Layout,
        maps: &HashMap<Role, Bound>,
        extras: &Extras,
    ) -> Result<Block> {
        let graph = library
            .lighting
            .get(layout.stem)
            .ok_or(Error::Invalid("missing environment lighting graph"))?;
        let vertex = library.illumination_vertex.ok_or(Error::Invalid(
            "missing environment illumination vertex shader",
        ))?;
        // RGB only, depth equal, no depth writes, source + destination.
        let root = pass(
            vertex,
            &self.pixel(),
            &[(0, 0)],
            1,
            2,
            &[
                (67, 0x010101),
                (59, 1),
                (60, 0),
                (57, 0x202),
                (64, 0),
                (62, 1),
                (63, 1),
                (74, 0x8006),
            ],
            &[(57, 0x203)],
        )?;
        set.add_group(SPAS, None, None);
        let pass_id = set.add_tag(SPAS, path, TagPayload::Built(root))?;
        let mask = (layout.bitmaps.len() as u8, layout.vectors.len() as u8);
        let root = Library::illuminated_stem(graph, &[(7, pass_id)], Some(mask))?;
        let stem = FourCC(*b"stem");
        set.add_group(stem, None, None);
        let id = set.add_tag(stem, path, TagPayload::Built(root))?;
        let mut record = library.record_on_stem(layout, maps, extras, id)?;
        self.animate(&mut record, graph.lods.len())?;
        encode(shad::shad_def(), &record)
    }

    fn animate(&self, record: &mut tags::defs::Record, lod_count: usize) -> Result<()> {
        const TREE: AnimTree = AnimTree {
            layers: 25,
            animated_layer: 7,
            implementation: [(0, 0), (0, 0), (0, 0), (0, 3), (0, 0)],
            // Stage 3 c0/c1 RGB, stage 0 c0 alpha.
            bindings: &[[0xc0, 0, 4, 0], [0xc0, 4, 4, 1], [0, 0, 3, 2]],
        };
        shad::animate_ranges(record, &TREE, &self.waves, 1)?;
        // Every LOD shares the very same layer 7 pass and clock.
        let Some(Val::Block(pp)) = record.get_mut("postprocess") else {
            return Err(Error::Invalid("missing illumination postprocess"));
        };
        let Some(Val::Block(lods)) = pp[0].get_mut("lods") else {
            return Err(Error::Invalid("missing illumination LODs"));
        };
        lods.resize(lod_count, lods[0].clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::TagId;
    use shaders::psh::{PixelOptions, TextureDim, interp};
    use tags::shader::{
        ImplementationBindings, IndexRange, TemplateLod, TemplatePass, TemplatePostprocess,
    };

    fn source() -> Vec<u8> {
        let mut d = vec![0; h1_contract::shaders::environment::ROOT_LEN];
        d[ILLUMINATION..ILLUMINATION + 4]
            .copy_from_slice(&h1_map::Group::new(b"bitm").0.to_le_bytes());
        d[ILLUMINATION + 12..ILLUMINATION + 16].copy_from_slice(&0xe0000001u32.to_le_bytes());
        d[0x22c] = 6;
        for (at, x) in [
            (0x19c, 1.0f32),
            (0x1dc, 1.0),
            (0x21c, 1.0),
            (0x220, 0.2),
            (0x230, 3.0),
            (0x250, 8.0),
        ] {
            d[at..at + 4].copy_from_slice(&x.to_le_bytes());
        }
        d
    }

    #[test]
    fn mask_tiling_and_three_second_plasma_clock_come_from_the_shader() {
        let mut d = source();
        let (light, mask) = Illumination::read(&d).unwrap();
        assert_eq!(mask.scale, [8.0; 2]);
        assert_eq!(mask.bitmap, h1_map::TagId(0xe0000001));
        let primary = Function::parse(&light.waves[0].function).unwrap();
        assert_eq!(
            primary.output_colour(primary.evaluate(0.0, 0.0)) & 0xffffff,
            0xff0000
        );
        let plasma = Function::parse(&light.waves[2].function).unwrap();
        assert_eq!(light.waves[2].period, 3.0);
        assert!((plasma.evaluate(0.5, 0.0) - 0.5).abs() < 0.01);
        d[ILLUMINATION + 12..ILLUMINATION + 16].fill(0xff);
        assert!(Illumination::read(&d).is_none());
        assert!(Illumination::read(&d[..ILLUMINATION]).is_none());
    }

    struct Mask([f32; 4]);
    impl interp::Sampler for Mask {
        fn sample(&self, stage: usize, _: TextureDim, _: [f32; 3]) -> [f32; 4] {
            assert_eq!(stage, 0);
            self.0
        }
    }

    #[test]
    fn red_green_and_blue_mask_separate_terms_and_alpha_offsets_only_the_pulse() {
        let pixel = Illumination::read(&source()).unwrap().0.pixel();
        let mut uniforms = interp::Uniforms::default();
        let unpack = |c: u32| {
            let [a, r, g, b] = c.to_be_bytes().map(|x| f32::from(x) / 255.0);
            [r, g, b, a]
        };
        for i in 0..6 {
            uniforms.c0[i] = unpack(pixel.constant0[i]);
            uniforms.c1[i] = unpack(pixel.constant1[i]);
        }
        for (mask, want) in [
            ([0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0]),
            ([0.25, 0.4, 0.0, 0.0], [0.25, 0.4, 0.0]),
            ([0.25, 0.4, 0.5, 0.0], [0.35, 0.4, 0.5]),
            ([0.25, 0.4, 0.5, 0.5], [0.35, 0.4, 0.0]),
        ] {
            let got = interp::run(
                &pixel,
                &PixelOptions::default(),
                &interp::Inputs::default(),
                &uniforms,
                &Mask(mask),
            )
            .unwrap();
            for i in 0..3 {
                assert!((got[i] - want[i]).abs() < 0.0001, "{mask:?}: {got:?}");
            }
        }
    }

    #[test]
    fn illumination_extends_every_lod_and_preserves_the_original_lighting_pass() {
        let mut layers = vec![IndexRange::default(); 50];
        layers[3] = IndexRange { start: 0, count: 1 };
        layers[28] = layers[3];
        let original = TagId(0xe0010001);
        let graph = TemplatePostprocess {
            lods: [0, 25]
                .map(|start| TemplateLod {
                    layers: IndexRange { start, count: 25 },
                    layer_mask: 8,
                    unknown_6: 0,
                })
                .to_vec(),
            layers,
            passes: vec![TemplatePass {
                pass: tags::shader::TagRef {
                    group: SPAS,
                    id: original,
                },
                implementations: IndexRange { start: 0, count: 1 },
            }],
            implementations: vec![ImplementationBindings::default()],
            bindings: vec![],
        };
        let mut lib = Library::default();
        let layout = &shad::TEX_BUMP_ENV;
        let bound = |n: u32, scale: f32| Bound {
            id: TagId(0xee000000 + n),
            scale: [scale; 2],
            lod_offset: 0.0,
        };
        for (i, f) in shad::Fixed::ALL.into_iter().enumerate() {
            lib.fixed.insert(f, bound(i as u32, 1.0));
        }
        lib.lighting
            .insert(layout.stem, std::sync::Arc::new(graph.clone()));
        lib.illumination_vertex = Some(TagId(0xee000020));
        let mut set = TagSet::new(map::CacheType::Campaign, "sample", "sample");
        let maps = HashMap::from([
            (Role::Base, bound(10, 1.0)),
            (Role::Cube, bound(11, 1.0)),
            (Role::Mask, bound(12, 8.0)),
        ]);
        let light = Illumination::read(&source()).unwrap().0;
        let extras = Extras {
            illumination: Some(Box::new(light)),
            ..Extras::default()
        };
        let built = lib
            .build_surface(&mut set, "panel", layout, &maps, &extras)
            .unwrap();
        let record = tags::defs::from_built(shad::shad_def(), &built).unwrap();
        let at = |p: &str| record.at(&format!("postprocess[0].{p}")).cloned();
        for (slot, role) in [(2, Role::Base), (4, Role::Cube), (6, Role::Mask)] {
            assert_eq!(
                at(&format!("bitmaps[{slot}].bitmap")),
                Some(shad::datum(Some(maps[&role].id)))
            );
        }
        assert_eq!(
            at("vectors[7].vector"),
            Some(Val::floats(&[8.0, 8.0, 0.0, 0.0]))
        );
        assert_eq!(at("lods[1].layer_mask"), at("lods[0].layer_mask"));
        assert_eq!(at("properties[2].input_b"), Some(Val::Float(3.0)));
        let id = set.find(FourCC(*b"stem"), "panel").unwrap();
        let TagPayload::Built(root) = &set.tag(id).unwrap().payload else {
            panic!()
        };
        let r = tags::defs::from_built(super::super::def(b"stem"), root).unwrap();
        let at = |p: &str| r.at(&format!("postprocess[0].{p}")).cloned();
        // A built tree carries the reference as a fixup; the store build writes
        // the target's group word, so a read-back shows group 0 and the id.
        assert_eq!(
            at("passes[0].pass"),
            Some(Val::Ref {
                group: 0,
                target: tags::defs::Target::Id(original)
            })
        );
        for offset in [0, 25] {
            assert_eq!(
                at(&format!("layers[{}].passes", offset + 3)),
                Some(Val::Int(512))
            );
            assert_eq!(
                at(&format!("layers[{}].passes", offset + 7)),
                Some(Val::Int(513))
            );
        }
        assert_eq!(at("bindings[0].source"), Some(Val::Int(6)));
        assert_eq!(at("bindings[1].source"), Some(Val::Int(7)));
        assert_eq!(at("bindings[2].source"), Some(Val::Int(7)));
        assert!(Library::illuminated_stem(&graph, &[(3, original)], None).is_err());
    }
}
