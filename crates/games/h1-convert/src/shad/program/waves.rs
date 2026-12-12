//! Two masked wave samples and a tiled colour detail on the shoreline.
use h1_contract::shaders::generic;
use h1_map::{H1Map, Tag, TagRef};
use map::{
    FourCC, TagId,
    build::{TagPayload, TagSet},
};
use shaders::psh::{PixelShaderDef, bits::*};

use super::{force_field, pass};
use crate::shad::{Bm, Extras, Fixed, H1Bound, H1Shader, Layout, Role, Root};
use crate::{Error, Result};

pub const WAVES: Layout = Layout {
    stem: r"h1\transparent\masked_waves",
    bitmaps: &[
        Bm::Role(Role::Mask, Fixed::ColorWhite),
        Bm::Role(Role::Base, Fixed::ColorWhite),
        Bm::Role(Role::Detail, Fixed::ColorWhite),
    ],
    root: Root::None,
    ..super::glass::CLEAR
};

// 0x62d14..0x62fbf resolves the RGB and alpha input indices separately.
// Match the authored operations, including mappings, destinations and
// output scales. No map or shader path is part of the match.
fn wave_stages(stages: &[u8]) -> bool {
    let mut words = [[0u16; 26]; 2];
    // A*B + C*D to r0, for both colour and alpha.
    for start in [0, 14] {
        words[0][start..start + 8].copy_from_slice(&[5, 0, 6, 0, 5, 0, 7, 0]);
    }
    words[0][12] = 1;
    words[0][24] = 1;
    // A*B to r0.rgb only.
    words[1][..4].copy_from_slice(&[11, 0, 8, 0]);
    words[1][8] = 1;
    stages.len() == 2 * generic::STAGE_STRIDE
        && stages
            .chunks_exact(generic::STAGE_STRIDE)
            .zip(words)
            .all(|(stage, want)| {
                stage[..2] == [0, 0]
                    && stage[generic::STAGE_INPUTS..]
                        .chunks_exact(2)
                        .map(|w| u16::from_le_bytes([w[0], w[1]]))
                        .eq(want)
            })
}

pub(in crate::shad) fn read(map: &H1Map, tag: &Tag) -> Result<Option<H1Shader>> {
    let data = map.tag_data(tag)?;
    let stages = h1_map::Block::read(data, generic::STAGES)
        .ok_or(Error::Invalid("generic shader stages"))?;
    if stages.count != 2 || !wave_stages(map.block(stages, generic::STAGE_STRIDE)?) {
        return Ok(None);
    }
    let maps = h1_map::Block::read(data, generic::MAPS).ok_or(Error::Invalid("wave maps"))?;
    if maps.count != 4
        || data[0x28..0x32] != [0, 0x10, 0, 0, 0, 0, 0, 0, 0, 0]
        || h1_map::Block::read(data, generic::LAYERS).is_none_or(|l| l.count != 0)
    {
        return Err(Error::Invalid("unsupported wave blend, fade or layers"));
    }
    let maps = map.block(maps, generic::MAP_STRIDE)?;
    let axes = force_field::FourUvs::read(map, maps)?;
    let bound = |stage: usize| {
        let row = &maps[stage * generic::MAP_STRIDE..];
        let scale = |at| f32::from_le_bytes(row[at..at + 4].try_into().unwrap());
        H1Bound {
            bitmap: TagRef::read(row, generic::MAP_BITMAP).unwrap().id,
            scale: [scale(generic::MAP_SCALE), scale(generic::MAP_SCALE + 4)],
        }
    };
    if bound(1).bitmap != bound(2).bitmap {
        return Err(Error::Invalid("wave stages use distinct foam bitmaps"));
    }
    Ok(Some(H1Shader {
        group: tag.group.to_string(),
        name: tag.name.clone(),
        layout: &WAVES,
        maps: vec![
            (Role::Mask, bound(0)),
            (Role::Base, bound(1)),
            (Role::Detail, bound(3)),
        ],
        extras: Extras {
            wave_uvs: Some(Box::new(axes)),
            ..Extras::default()
        },
        fallback: None,
    }))
}

fn pixel() -> PixelShaderDef {
    let mut ps = PixelShaderDef {
        combiner_count: 2,
        texture_modes: texture_modes([TEX_PROJECT2D; 4]),
        final_inputs_abcd: inputs(REG_ZERO, REG_ZERO, REG_ZERO, REG_R0),
        final_inputs_efg: final_efg(REG_ZERO, REG_ZERO, REG_R0 | CHAN_ALPHA, 0),
        ..Default::default()
    };
    ps.rgb_inputs[0] = inputs(REG_T0, REG_T1, REG_T0, REG_T2);
    ps.alpha_inputs[0] = inputs(
        REG_T0 | CHAN_ALPHA,
        REG_T1 | CHAN_ALPHA,
        REG_T0 | CHAN_ALPHA,
        REG_T2 | CHAN_ALPHA,
    );
    ps.rgb_outputs[0] = outputs(REG_ZERO, REG_ZERO, REG_R0, OUT_IDENTITY);
    ps.alpha_outputs[0] = ps.rgb_outputs[0];
    ps.rgb_inputs[1] = inputs(REG_R0, REG_T3, REG_ZERO, REG_ZERO);
    ps.rgb_outputs[1] = outputs(REG_R0, REG_ZERO, REG_ZERO, OUT_IDENTITY);
    ps
}

pub(in crate::shad) fn install(set: &mut TagSet) -> Result<TagId> {
    let path = WAVES.stem;
    let stem = FourCC(*b"stem");
    if let Some(id) = set.converted(stem, path) {
        return Ok(id);
    }
    let vertex = FourCC(*b"vrtx");
    set.add_group(vertex, None, None);
    let vertex = set.add_tag(
        vertex,
        path,
        TagPayload::Built(force_field::vertex_shader()?),
    )?;
    // Sample one foam bitmap twice at independent UVs. No facing fade.
    // Write RGB with source-alpha blending, depth test only.
    let root = pass(
        vertex,
        &pixel(),
        &[(0, 0), (1, 0), (1, 0), (2, 0)],
        1,
        2,
        &[
            (67, 0x10101),
            (59, 1),
            (60, 0),
            (62, 0x302),
            (63, 0x303),
            (74, 0x8006),
            (64, 0),
            (57, 0x203),
        ],
        &[(67, 0x01010101)],
    )?;
    set.add_group(super::SPAS, None, None);
    let pass = set.add_tag(super::SPAS, path, TagPayload::Built(root))?;
    set.add_group(stem, None, None);
    let id = set.add_tag(
        stem,
        path,
        TagPayload::Built(force_field::four_uv_stem(pass, 3)?),
    )?;
    set.record_conversion(stem, path, id);
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shaders::psh::{PixelOptions, TextureDim, interp};

    struct Texels([[f32; 4]; 4]);
    impl interp::Sampler for Texels {
        fn sample(&self, stage: usize, dim: TextureDim, _: [f32; 3]) -> [f32; 4] {
            assert_eq!(dim, TextureDim::D2);
            self.0[stage]
        }
    }

    #[test]
    fn waves_mask_and_foam_control_opacity_independently_of_detail() {
        let draw = |mask, detail| {
            interp::run(
                &pixel(),
                &PixelOptions::default(),
                &interp::Inputs::default(),
                &interp::Uniforms::default(),
                &Texels([
                    mask,
                    [0.25, 0.25, 0.75, 0.125],
                    [0.5, 0.25, 0.75, 0.625],
                    detail,
                ]),
            )
            .unwrap()
        };
        for alpha in [0.0, 1.0] {
            let detail = [0.5, 0.25, 0.5, alpha];
            assert_eq!(draw([0.0; 4], detail), [0.0; 4]);
            assert_eq!(
                draw([1.0, 1.0, 1.0, 0.5], detail),
                [0.375, 0.125, 0.5, 0.375]
            );
        }
    }
}
