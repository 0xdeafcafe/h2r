//! Shader programs and fallback images in the exported gameplay tag index.

use map::{FourCC, TagId};
use tags::bytes::{u16_at, u32_at};
use tags::shader::{ShaderPass, ShaderTemplate};

use super::{
    Bound, Fixed, LAYOUTS, Library, TEX_BUMP, TEX_BUMP_DETAIL_BLEND_DETAIL, TEX_BUMP_ENV, detail,
    lod_offset, program,
};
use crate::{Error, Result};

impl Library {
    pub(crate) fn stored(
        meta: &tags::object::Metadata,
        tags: &[(TagId, FourCC, String, u32)],
    ) -> Result<Self> {
        let find =
            |group: [u8; 4], path: &str| tags.iter().find(|t| t.1 == FourCC(group) && t.2 == path);
        let mut out = Self::default();
        out.glass_vertex = find(*b"vrtx", program::glass::GLASS_VERTEX).map(|t| t.0);
        for layout in LAYOUTS {
            if let Some(t) = find(*b"stem", layout.stem) {
                out.stems.insert(layout.stem, t.0);
            }
        }
        for f in Fixed::ALL {
            let Some(&(id, _, _, at)) = find(*b"bitm", f.path()) else {
                continue;
            };
            let err = |e| Error::Textures(format!("{}: {e}", f.path()));
            let root = meta.slice(at, 0x4c).map_err(err)?;
            let lod = if u32_at(root, 0x44) == 0 {
                0.0
            } else {
                let image = meta.slice(u32_at(root, 0x48), 8).map_err(err)?;
                lod_offset(u16_at(image, 4), u16_at(image, 6))
            };
            out.fixed.insert(
                f,
                Bound {
                    id,
                    scale: [1.0; 2],
                    lod_offset: lod,
                },
            );
        }
        let view = meta.shader_view();
        let graph = |at| -> tags::Result<_> {
            let stem = ShaderTemplate::decode(&view, at)?;
            let graph = stem.compiled()?;
            graph.validate()?;
            Ok(graph.clone())
        };
        out.illumination_vertex = find(*b"vrtx", program::model_defaults::VERTEX).map(|t| t.0);
        for layout in [&TEX_BUMP, &TEX_BUMP_ENV, &TEX_BUMP_DETAIL_BLEND_DETAIL] {
            if let Some(t) = find(*b"stem", layout.stem) {
                let program = graph(t.3).map_err(|e| Error::Textures(format!("{}: {e}", t.2)))?;
                out.lighting
                    .insert(layout.stem, std::sync::Arc::new(program));
            }
        }
        if let Some(t) = find(*b"stem", TEX_BUMP_DETAIL_BLEND_DETAIL.stem) {
            let load = || -> tags::Result<_> {
                detail::Program::from_graph(
                    (*out.lighting[TEX_BUMP_DETAIL_BLEND_DETAIL.stem]).clone(),
                    |id| {
                        let pass = tags
                            .get(id.index())
                            .filter(|p| p.0 == id && p.1 == FourCC(*b"spas"))
                            .ok_or(tags::Error::Invalid("missing terrain colour pass"))?;
                        Ok(ShaderPass::decode(&view, pass.3)?.compiled()?.clone())
                    },
                )
            };
            out.detail = Some(load().map_err(|e| Error::Textures(format!("{}: {e}", t.2)))?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_defaults_use_the_exported_first_image_and_index() {
        let mut bytes = vec![0; 0x54];
        bytes[0x44..0x48].copy_from_slice(&1u32.to_le_bytes());
        bytes[0x48..0x4c].copy_from_slice(&0x104cu32.to_le_bytes());
        bytes[0x50..0x52].copy_from_slice(&256u16.to_le_bytes());
        bytes[0x52..0x54].copy_from_slice(&128u16.to_le_bytes());
        let fixed = Fixed::DefaultDetail;
        let id = TagId(0xe1740000);
        let tags = [(id, FourCC(*b"bitm"), fixed.path().to_owned(), 0x1000)];
        let library = Library::stored(&tags::object::Metadata::new(0x1000, bytes), &tags).unwrap();
        assert_eq!(library.fixed[&fixed].id, id);
        assert_eq!(library.fixed[&fixed].lod_offset, lod_offset(256, 128));
    }
}
