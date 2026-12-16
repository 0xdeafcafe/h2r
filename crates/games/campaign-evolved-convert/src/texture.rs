//! Original Evolved GPU mip bytes in a canonical bitmap tag.
//! Material bindings and UDIM UV transforms are separate source data; this
//! writer preserves the atlas and does not invent a material or recolour it.

use campaign_evolved_map::texture::{CookedTexture, PixelFormat as SourceFormat, TextureStorage};
use h1_assets::{bitmaps::convert::convert_with, models::Converted};
use h1_map::bitmap::{
    Bitmap, FLAG_COMPRESSED, FLAG_POWER_OF_TWO, IMAGE_LEN, Image, ImageKind, PixelFormat,
};

/// Write a selected source layer and its complete available mip chain. The
/// first mip is explicit, permitting a target's texture budget to choose a
/// lower original mip without resampling or changing source UVs.
pub fn bitmap(
    source: &CookedTexture,
    bulk: &[u8],
    first: u32,
    layer: usize,
) -> Result<Converted, String> {
    validate(source, first, layer)?;
    let (format, encoding) = canonical_format(source, layer)?;
    let [w, h] = source.size.map(|side| (side >> first).max(1));
    let mut pixels = Vec::new();
    for level in first..source.mip_count {
        let mip = source
            .mip_bytes(level, layer, bulk)
            .map_err(|e| e.to_string())?;
        if pixels.len().saturating_add(mip.len()) > 256 << 20 {
            return Err("source bitmap exceeds mip byte budget".into());
        }
        pixels.extend(mip);
    }
    write_bitmap(source.mip_count, first, w, h, format, encoding, pixels)
}

fn canonical_format(source: &CookedTexture, layer: usize) -> Result<(PixelFormat, u16), String> {
    let format = match &source.storage {
        TextureStorage::Virtual(v) => *v
            .formats
            .get(layer)
            .ok_or("source texture layer out of range")?,
        TextureStorage::Linear(_) if layer == 0 => source.format,
        _ => return Err("source texture layer out of range".into()),
    };
    Ok(match format {
        SourceFormat::Bc1 => (PixelFormat::Dxt1, 0),
        SourceFormat::Bc2 => (PixelFormat::Dxt3, 1),
        SourceFormat::Bc3 => (PixelFormat::Dxt5, 2),
        _ => {
            return Err(
                "source texture format needs an explicit canonical format conversion".into(),
            );
        }
    })
}

/// Reject unsupported layers and dimensions before retaining their bulk data.
/// Optional source maps can report a format gap without reading large payloads.
pub fn validate(source: &CookedTexture, first: u32, layer: usize) -> Result<(), String> {
    canonical_format(source, layer)?;
    if first >= source.mip_count || first >= 32 {
        return Err("source first mip out of range".into());
    }
    let [w, h] = source.size.map(|side| (side >> first).max(1));
    if w > 16384 || h > 16384 {
        return Err("source bitmap exceeds canonical image limits".into());
    }
    Ok(())
}

fn write_bitmap(
    mip_count: u32,
    first: u32,
    w: u32,
    h: u32,
    format: PixelFormat,
    encoding: u16,
    mut pixels: Vec<u8>,
) -> Result<Converted, String> {
    let image = Image {
        width: w as u16,
        height: h as u16,
        depth: 1,
        kind: ImageKind::D2,
        format,
        flags: if matches!(
            format,
            PixelFormat::Dxt1 | PixelFormat::Dxt3 | PixelFormat::Dxt5
        ) {
            FLAG_COMPRESSED
        } else {
            0
        } | if w.is_power_of_two() && h.is_power_of_two() {
            FLAG_POWER_OF_TWO
        } else {
            0
        },
        registration: [0, 0],
        mip_count: (mip_count - first - 1) as u16,
        pixel_offset: 0,
        pixel_size: u32::try_from(pixels.len()).map_err(|_| "source bitmap byte count overflow")?,
        raw: [0; IMAGE_LEN],
    };
    let header = Bitmap {
        kind: 0,
        encoding,
        usage: 1,
        flags: 0,
        detail_fade: 0.,
        sharpen: 0.,
        bump_height: 0.,
        sprite_budget: [0, 0],
        color_plate: [w as u16, h as u16],
        blur: 0.,
        alpha_bias: 0.,
        mipmap_count: 0,
        sprite_usage: 0,
        sprite_spacing: 0,
        sequences: Vec::new(),
        images: vec![image],
    };
    let (converted, _) =
        convert_with(&header, |_| Ok(std::mem::take(&mut pixels))).map_err(|e| e.to_string())?;
    Ok(converted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use campaign_evolved_map::texture::{BulkRegion, LinearMip};

    #[test]
    fn keeps_original_gpu_bytes_and_refuses_unsupported_channels() {
        let mut source = CookedTexture {
            size: [4, 4],
            mip_count: 1,
            first_mip: 0,
            format: SourceFormat::Bc1,
            platform_offset: 0,
            storage: TextureStorage::Linear(vec![LinearMip {
                size: [4, 4],
                bulk: BulkRegion {
                    offset: 0,
                    size: 8,
                    flags: 0x100,
                    cooked_index: 0,
                },
            }]),
        };
        bitmap(&source, &[0; 8], 0, 0).expect("source BC1 mip converts");
        assert!(bitmap(&source, &[0; 7], 0, 0).is_err());
        assert!(bitmap(&source, &[0; 8], 1, 0).is_err());
        source.format = SourceFormat::Bc7;
        assert!(
            bitmap(&source, &[0; 8], 0, 0)
                .unwrap_err()
                .contains("explicit canonical")
        );
    }

    #[test]
    fn installed_virtual_texture_reaches_canonical_bitmap_with_original_base_blocks() {
        let Some(asset) = std::env::var_os("CAMPAIGN_EVOLVED_TEXTURE_ASSET") else {
            return;
        };
        let bulk = std::env::var_os("CAMPAIGN_EVOLVED_TEXTURE_BULK").expect("source texture bulk");
        let bytes = std::fs::read(asset).unwrap();
        let bulk = std::fs::read(bulk).unwrap();
        let zen = campaign_evolved_map::ZenPackage::read(&bytes).unwrap();
        let source = CookedTexture::read(&zen, &bytes, 0).unwrap();
        let converted = bitmap(&source, &bulk, 0, 0).unwrap();
        assert_eq!(converted.group, map::FourCC(*b"bitm"));
        let base = source.mip_bytes(0, 0, &bulk).unwrap();
        assert_eq!(&converted.raw[0].0[..base.len()], base.as_slice());
    }
}

/// Canonical one-pixel image derived from a proven source uniform colour.
/// The caller declares HDR/tone mapping before this bounded UNORM encoding.
pub fn uniform_color(rgba: [f32; 4]) -> Result<Converted, String> {
    if rgba
        .iter()
        .any(|value| !value.is_finite() || !(0. ..=1.).contains(value))
    {
        return Err(
            "source uniform bitmap requires explicit finite UNORM colour adaptation".into(),
        );
    }
    let byte = |value: f32| (value * 255.).round() as u8;
    write_bitmap(
        1,
        0,
        1,
        1,
        PixelFormat::A8R8G8B8,
        0,
        vec![byte(rgba[2]), byte(rgba[1]), byte(rgba[0]), byte(rgba[3])],
    )
}

#[cfg(test)]
mod uniform_tests {
    #[test]
    fn uniform_source_colour_requires_explicit_hdr_adaptation() {
        super::uniform_color([0., 1., 0.0108, 1.]).unwrap();
        assert!(super::uniform_color([0., 2., 0., 1.]).is_err());
        assert!(super::uniform_color([f32::NAN, 0., 0., 1.]).is_err());
    }
}
