//! Chicago sky domes with a product of two or three detail samples
//! added to a picture. The first sample supplies the framebuffer alpha.
use h1_contract::shaders::chicago;
use h1_map::H1Map;
use map::{
    FourCC, TagId,
    build::{Block, TagPayload, TagSet},
};
use shaders::psh::{PixelShaderDef, bits::*};

use super::{encode, force_field, pass};
use crate::shad::{self, Bound, Layout, Root};
use crate::sky_shaders::{SCHI_ANIMATION, SCHI_MAP};
use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Dome {
    masked: bool,
    axes: force_field::FourUvs,
}

fn word(b: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([b[offset], b[offset + 1]])
}

fn stages(root: &[u8], maps: &[u8]) -> Option<bool> {
    if root.len() < chicago::ROOT_LEN
        || root[chicago::FLAGS] != 0
        || word(root, chicago::FIRST_MAP_TYPE) != 0
        || word(root, chicago::BLEND) != 0
        || word(root, chicago::FADE) != 0
        || h1_map::Block::read(root, chicago::LAYERS)?.count != 0
    {
        return None;
    }
    let (masked, functions): (_, &[u16]) = match maps.len() {
        n if n == 4 * chicago::MAP_STRIDE => (true, &[2, 2, 4, 0]),
        n if n == 3 * chicago::MAP_STRIDE => (false, &[2, 4, 0]),
        _ => return None,
    };
    maps.chunks_exact(chicago::MAP_STRIDE)
        .zip(functions)
        .all(|(m, &function)| {
            word(m, chicago::MAP_COLOR_FUNCTION) == function
                && word(m, chicago::MAP_ALPHA_FUNCTION) == 0
        })
        .then_some(masked)
}

impl Dome {
    pub(crate) fn read(map: &H1Map, root: &[u8], maps: &[u8]) -> Option<Self> {
        Some(Self {
            masked: stages(root, maps)?,
            axes: force_field::FourUvs::read_maps(map, maps, SCHI_MAP, SCHI_ANIMATION).ok()?,
        })
    }

    fn count(&self) -> u8 {
        if self.masked { 4 } else { 3 }
    }

    pub(crate) fn instance(
        &self,
        stem: TagId,
        maps: &[Option<(TagId, [f32; 2], f32)>],
    ) -> Result<Block> {
        let images: Vec<_> = maps
            .iter()
            .map(|m| {
                m.map(|(id, scale, lod_offset)| Bound {
                    id,
                    scale,
                    lod_offset,
                })
            })
            .collect();
        if images.len() != usize::from(self.count()) || images.iter().any(Option::is_none) {
            return Err(Error::Invalid("missing sky dome bitmap"));
        }
        let layout = Layout {
            root: Root::None,
            ..shad::ONE_ADD_ILLUM
        };
        let record = self.axes.record(&layout, stem, &images)?;
        encode(shad::shad_def(), &record)
    }

    pub(crate) fn pass(&self, vertex: TagId) -> Result<Block> {
        // Wrap every authored transform. Source-alpha blending, no depth
        // writes or alpha test, matching the other transparent sky layers.
        pass(
            vertex,
            &pixel(self.masked),
            &[(0, 0), (1, 0), (2, 0), (3, 0)][..usize::from(self.count())],
            1,
            2,
            &[
                (67, 0x0101_0101),
                (59, 1),
                (60, 0),
                (62, 0x302),
                (63, 0x303),
                (74, 0x8006),
                (64, 0),
                (147, 0),
            ],
            &[(147, 0x900)],
        )
    }

    pub(crate) fn stem(&self, pass: TagId) -> Result<Block> {
        force_field::four_uv_stem(pass, self.count())
    }

    /// The loose tag store uses the source shader's path for each group.
    pub(crate) fn to_store(
        &self,
        ctx: &mut h1_assets::store::Ctx<'_>,
        tag: &h1_map::Tag,
        out: &mut Vec<h1_assets::store::Stored>,
    ) -> h1_assets::store::Result<tags::repo::TagKey> {
        let mut put = |group: &[u8; 4], root: Result<Block>, refs: &h1_store::Refs| {
            let key = ctx.key(tag, group)?;
            let converted = h1_assets::models::Converted {
                group: FourCC(*group),
                root: root.map_err(|e| ctx.fail(tag, e))?,
                raw: Vec::new(),
            };
            out.push(ctx.put_converted(tag, key.clone(), &converted, refs, None)?);
            Ok::<_, h1_assets::store::Error>(key)
        };
        let vertex = put(
            b"vrtx",
            force_field::vertex_shader(),
            &h1_store::Refs::new(),
        )?;
        let mut refs = h1_store::Refs::new();
        let pass = put(b"spas", self.pass(refs.id(&vertex)), &refs)?;
        let mut refs = h1_store::Refs::new();
        put(b"stem", self.stem(refs.id(&pass)), &refs)
    }

    pub(crate) fn install(&self, set: &mut TagSet) -> Result<TagId> {
        let path = if self.masked {
            r"h1\sky\masked_dome"
        } else {
            r"h1\sky\dome"
        };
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
        set.add_group(super::SPAS, None, None);
        let pass = set.add_tag(super::SPAS, path, TagPayload::Built(self.pass(vertex)?))?;
        set.add_group(stem, None, None);
        let id = set.add_tag(stem, path, TagPayload::Built(self.stem(pass)?))?;
        set.record_conversion(stem, path, id);
        Ok(id)
    }
}

fn pixel(masked: bool) -> PixelShaderDef {
    let mut ps = PixelShaderDef {
        combiner_count: if masked { 2 } else { 1 },
        texture_modes: texture_modes([
            TEX_PROJECT2D,
            TEX_PROJECT2D,
            TEX_PROJECT2D,
            if masked { TEX_PROJECT2D } else { TEX_NONE },
        ]),
        final_inputs_abcd: inputs(REG_ZERO, REG_ZERO, REG_ZERO, REG_R0),
        final_inputs_efg: final_efg(REG_ZERO, REG_ZERO, REG_T0 | CHAN_ALPHA, 0),
        ..Default::default()
    };
    let (stage, product, stars, picture) = if masked {
        ps.rgb_inputs[0] = inputs(REG_T0, REG_T1, REG_ZERO, REG_ZERO);
        ps.rgb_outputs[0] = outputs(REG_R0, REG_ZERO, REG_ZERO, OUT_IDENTITY);
        (1, REG_R0, REG_T2, REG_T3)
    } else {
        (0, REG_T0, REG_T1, REG_T2)
    };
    ps.rgb_inputs[stage] = inputs(product, stars, picture, ONE);
    ps.rgb_outputs[stage] = outputs(REG_ZERO, REG_ZERO, REG_R0, OUT_IDENTITY);
    ps
}

#[cfg(test)]
mod tests {
    use super::*;
    use shaders::psh::{PixelOptions, TextureDim, interp};

    struct Samples<'a>(&'a [[f32; 4]]);
    impl interp::Sampler for Samples<'_> {
        fn sample(&self, stage: usize, dim: TextureDim, _: [f32; 3]) -> [f32; 4] {
            assert_eq!(dim, TextureDim::D2);
            self.0[stage]
        }
    }

    #[test]
    fn the_mask_gates_the_stars_and_the_first_sample_controls_alpha() {
        let draw = |texels: &[[f32; 4]]| {
            interp::run(
                &pixel(texels.len() == 4),
                &PixelOptions::default(),
                &interp::Inputs::default(),
                &interp::Uniforms::default(),
                &Samples(texels),
            )
            .unwrap()
        };
        let picture = [0.125, 0.25, 0.5, 0.0];
        let twinkle = [0.5, 0.25, 0.125, 0.75];
        let stars = [1.0, 0.5, 0.25, 0.0];
        assert_eq!(
            draw(&[[0., 0., 0., 1.], twinkle, stars, picture]),
            [0.125, 0.25, 0.5, 1.0]
        );
        assert_eq!(
            draw(&[[0.5, 1., 0., 0.25], twinkle, stars, picture]),
            [0.375, 0.375, 0.5, 0.25]
        );
        assert_eq!(
            draw(&[twinkle, stars, picture]),
            [0.625, 0.375, 0.53125, 0.75]
        );
    }

    #[test]
    fn dome_selection_requires_the_authored_chicago_operations() {
        let mut root = [0; chicago::ROOT_LEN];
        let mut maps = [0; 4 * chicago::MAP_STRIDE];
        for (map, f) in maps.chunks_exact_mut(chicago::MAP_STRIDE).zip([2, 2, 4, 0]) {
            map[chicago::MAP_COLOR_FUNCTION] = f;
        }
        assert_eq!(stages(&root, &maps), Some(true));
        assert_eq!(stages(&root, &maps[chicago::MAP_STRIDE..]), Some(false));
        maps[chicago::MAP_ALPHA_FUNCTION] = 1;
        assert_eq!(stages(&root, &maps), None);
        maps[chicago::MAP_ALPHA_FUNCTION] = 0;
        maps[chicago::MAP_COLOR_FUNCTION] = 3;
        assert_eq!(stages(&root, &maps), None);
        maps[chicago::MAP_COLOR_FUNCTION] = 2;
        root[chicago::BLEND] = 3;
        assert_eq!(stages(&root, &maps), None);
    }
}
