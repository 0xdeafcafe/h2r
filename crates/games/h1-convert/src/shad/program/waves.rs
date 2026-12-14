//! Masked shoreline waves and flowing Chicago water on the sorted layer.
use h1_contract::shaders::{chicago, generic};
use h1_map::{H1Map, Tag, TagRef};
use map::{
    FourCC, TagId,
    build::{TagPayload, TagSet},
};
use shaders::psh::{PixelShaderDef, bits::*};

use super::{force_field, pass};
use crate::shad::{
    Bm, CHICAGO_DOUBLE_MULTIPLY, CHICAGO_MULTIPLY, Extras, Fixed, H1Bound, H1Shader, Layout, Role,
    Root,
};
use crate::sky_shaders::{SCHI_ANIMATION, SCHI_MAP, SLIDE, SOTR_MAP};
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

const STREAM: Layout = Layout {
    stem: r"h1\transparent\masked_stream",
    bitmaps: &[
        Bm::Role(Role::Mask, Fixed::ColorWhite),
        Bm::Role(Role::Base, Fixed::ColorWhite),
    ],
    ..WAVES
};

const FALL: Layout = Layout {
    stem: r"h1\transparent\masked_fall",
    ..STREAM
};

/// These stems are installed with the BSP and share one UV animation tree.
pub fn handles(layout: &Layout) -> bool {
    [WAVES.stem, STREAM.stem, FALL.stem].contains(&layout.stem)
}

const ALPHA_REPLICATE: u16 = 1 << 1;

// Chicago combines the next map into the accumulator using the current
// map's functions. The final pair of functions has no following map.
fn flow_layout(data: &[u8], maps: &[u8]) -> Option<&'static Layout> {
    let word = |row: &[u8], i| u16::from_le_bytes([row[i], row[i + 1]]);
    if data.len() < chicago::ROOT_LEN
        || word(data, chicago::FIRST_MAP_TYPE) != 0
        || word(data, chicago::BLEND) != 0
        || word(data, chicago::FADE) != 0
        || h1_map::Block::read(data, chicago::LAYERS)?.count != 0
    {
        return None;
    }
    // A stationary mask over a panning tile, or a two-sided, alpha-only
    // mask over two independently panning samples of the same tile.
    let layout = match (data[chicago::FLAGS], maps.len()) {
        (0x10, n) if n == 2 * chicago::MAP_STRIDE && word(maps, 0) == 0 => &STREAM,
        (0x14, n) if n == 3 * chicago::MAP_STRIDE && word(maps, 0) == ALPHA_REPLICATE => &FALL,
        _ => return None,
    };
    let mut tile = None;
    for (k, m) in maps.chunks_exact(chicago::MAP_STRIDE).enumerate() {
        let v = if k == 0 { 0 } else { SLIDE };
        if word(m, SCHI_ANIMATION + 2) != 0 || word(m, SCHI_ANIMATION + 0x10 + 2) != v {
            return None;
        }
        if k > 0 {
            let id = TagRef::read(m, chicago::MAP_BITMAP)?.id;
            if tile.replace(id).is_some_and(|t| t != id) {
                return None;
            }
        }
        if k + 1 < maps.len() / chicago::MAP_STRIDE {
            let op = if k == 0 {
                CHICAGO_MULTIPLY
            } else {
                CHICAGO_DOUBLE_MULTIPLY
            };
            if word(m, chicago::MAP_COLOR_FUNCTION) != op
                || word(m, chicago::MAP_ALPHA_FUNCTION) != op
            {
                return None;
            }
        }
    }
    Some(layout)
}

// The UV reader has checked each stage's bitmap and transform.
fn bound(maps: &[u8], (stride, bitmap, uv): (usize, usize, usize), stage: usize) -> H1Bound {
    let row = &maps[stage * stride..];
    let scale = |at| f32::from_le_bytes(row[at..at + 4].try_into().unwrap());
    H1Bound {
        bitmap: TagRef::read(row, bitmap).unwrap().id,
        scale: [scale(uv), scale(uv + 4)],
    }
}

fn flow(map: &H1Map, tag: &Tag, data: &[u8]) -> Option<H1Shader> {
    let block = h1_map::Block::read(data, chicago::MAPS)?;
    if !matches!(block.count, 2 | 3) {
        return None;
    }
    let maps = map.block(block, chicago::MAP_STRIDE).ok()?;
    let layout = flow_layout(data, maps)?;
    let flags = if layout.stem == FALL.stem {
        ALPHA_REPLICATE
    } else {
        0
    };
    let axes =
        force_field::FourUvs::read_with_first_flags(map, maps, SCHI_MAP, SCHI_ANIMATION, flags)
            .ok()?;
    Some(H1Shader {
        group: tag.group.to_string(),
        name: tag.name.clone(),
        layout,
        maps: vec![
            (Role::Mask, bound(maps, SCHI_MAP, 0)),
            (Role::Base, bound(maps, SCHI_MAP, 1)),
        ],
        extras: Extras {
            wave_uvs: Some(Box::new(axes)),
            ..Extras::default()
        },
        fallback: None,
    })
}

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
    if tag.group != h1_map::Group::new(b"sotr") {
        return Ok(flow(map, tag, data));
    }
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
    let bound = |stage| bound(maps, SOTR_MAP, stage);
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

fn flow_pixel(fall: bool) -> PixelShaderDef {
    let mut ps = PixelShaderDef {
        combiner_count: if fall { 2 } else { 1 },
        texture_modes: texture_modes([
            TEX_PROJECT2D,
            TEX_PROJECT2D,
            if fall { TEX_PROJECT2D } else { TEX_NONE },
            TEX_NONE,
        ]),
        final_inputs_abcd: inputs(REG_ZERO, REG_ZERO, REG_ZERO, REG_R0),
        final_inputs_efg: final_efg(REG_ZERO, REG_ZERO, REG_R0 | CHAN_ALPHA, 0),
        ..Default::default()
    };
    let mask = if fall { REG_T0 | CHAN_ALPHA } else { REG_T0 };
    ps.rgb_inputs[0] = inputs(mask, REG_T1, REG_ZERO, REG_ZERO);
    ps.alpha_inputs[0] = inputs(REG_T0 | CHAN_ALPHA, REG_T1 | CHAN_ALPHA, REG_ZERO, REG_ZERO);
    ps.rgb_outputs[0] = outputs(REG_R0, REG_ZERO, REG_ZERO, OUT_IDENTITY);
    ps.alpha_outputs[0] = ps.rgb_outputs[0];
    if fall {
        ps.rgb_inputs[1] = inputs(REG_R0, REG_T2, REG_ZERO, REG_ZERO);
        ps.alpha_inputs[1] = inputs(REG_R0 | CHAN_ALPHA, REG_T2 | CHAN_ALPHA, REG_ZERO, REG_ZERO);
        ps.rgb_outputs[1] = outputs(REG_R0, REG_ZERO, REG_ZERO, OUT_SHIFTLEFT_1);
        ps.alpha_outputs[1] = ps.rgb_outputs[1];
    }
    ps
}

pub(in crate::shad) fn install(set: &mut TagSet, layout: &Layout) -> Result<TagId> {
    let path = layout.stem;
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
    let fall = path == FALL.stem;
    let (shader, stages) = if path == WAVES.stem {
        (pixel(), 4)
    } else if fall {
        (flow_pixel(true), 3)
    } else {
        (flow_pixel(false), 2)
    };
    // Write RGB with source-alpha blending, depth test only. Disable
    // culling for the two-sided waterfall and restore it on exit.
    let mut states = vec![
        (67, 0x10101),
        (59, 1),
        (60, 0),
        (62, 0x302),
        (63, 0x303),
        (74, 0x8006),
        (64, 0),
        (57, 0x203),
    ];
    let mut restore = vec![(67, 0x01010101)];
    if fall {
        states.push((147, 0));
        restore.push((147, 0x900));
    }
    let root = pass(
        vertex,
        &shader,
        &[(0, 0), (1, 0), (1, 0), (2, 0)][..stages],
        1,
        2,
        &states,
        &restore,
    )?;
    set.add_group(super::SPAS, None, None);
    let pass = set.add_tag(super::SPAS, path, TagPayload::Built(root))?;
    set.add_group(stem, None, None);
    let id = set.add_tag(
        stem,
        path,
        TagPayload::Built(force_field::four_uv_stem(pass, layout.bitmaps.len() as u8)?),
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
    fn flow_requires_matching_colour_and_alpha_operations_and_moving_tiles() {
        let mut data = [0; chicago::EXTENDED_ROOT_LEN];
        let mut maps = [0; 3 * chicago::MAP_STRIDE];
        data[chicago::FLAGS] = 0x10;
        maps[chicago::MAP_COLOR_FUNCTION] = CHICAGO_MULTIPLY as u8;
        maps[chicago::MAP_ALPHA_FUNCTION] = CHICAGO_MULTIPLY as u8;
        let second = chicago::MAP_STRIDE;
        maps[second + SCHI_ANIMATION + 18] = SLIDE as u8;
        assert_eq!(flow_layout(&data, &maps[..2 * second]), Some(&STREAM));
        data[chicago::FLAGS] = 0x14;
        maps[0] = ALPHA_REPLICATE as u8;
        maps[second + chicago::MAP_COLOR_FUNCTION] = CHICAGO_DOUBLE_MULTIPLY as u8;
        maps[second + chicago::MAP_ALPHA_FUNCTION] = CHICAGO_DOUBLE_MULTIPLY as u8;
        assert_eq!(flow_layout(&data, &maps), None);
        maps[2 * second + SCHI_ANIMATION + 18] = SLIDE as u8;
        assert_eq!(flow_layout(&data, &maps), Some(&FALL));
        maps[second + chicago::MAP_ALPHA_FUNCTION] = 0;
        assert_eq!(flow_layout(&data, &maps), None);
    }

    #[test]
    fn stream_tints_by_mask_rgb_and_fall_replicates_mask_alpha() {
        let draw = |fall, mask| {
            interp::run(
                &flow_pixel(fall),
                &PixelOptions::default(),
                &interp::Inputs::default(),
                &interp::Uniforms::default(),
                &Texels([
                    mask,
                    [0.5, 1.0, 0.5, 0.25],
                    [0.25, 0.5, 1.0, 0.25],
                    [0.0; 4],
                ]),
            )
            .unwrap()
        };
        let mask = [0.0, 0.25, 1.0, 0.5];
        assert_eq!(draw(false, mask), [0.0, 0.25, 0.5, 0.125]);
        assert_eq!(draw(true, mask), [0.125, 0.5, 0.5, 0.0625]);
        for fall in [false, true] {
            assert_eq!(draw(fall, [1.0, 1.0, 1.0, 0.0])[3], 0.0);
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
