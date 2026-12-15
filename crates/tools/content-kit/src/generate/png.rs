//! PNG files for the atlas generators: 8-bit RGBA out, and the same back in.
//!
//! The pixels are what a generator owns. The deflate stream around them is
//! the encoder's: the `png` crate's deflater does not write the bytes
//! Python's zlib wrote for the checked-in atlases, so `--check` compares
//! decoded pixels and a write leaves a file alone when its pixels already
//! match.

use std::path::Path;

use anyhow::{Context, Result, bail};

/// 8-bit RGBA, `w` x `h`, rows top to bottom.
pub fn encode_rgba(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::High);
        let mut writer = enc.write_header()?;
        writer.write_image_data(rgba)?;
    }
    Ok(out)
}

/// The RGBA bytes of an 8-bit RGBA or RGB PNG, with its size.
pub fn decode_rgba(data: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(data));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info()?;
    let mut buf = vec![0u8; reader.output_buffer_size().context("PNG too large")?];
    let info = reader.next_frame(&mut buf)?;
    buf.truncate(info.buffer_size());
    match info.color_type {
        png::ColorType::Rgba => Ok((info.width, info.height, buf)),
        png::ColorType::Rgb => {
            let rgba = buf
                .chunks_exact(3)
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect();
            Ok((info.width, info.height, rgba))
        }
        other => bail!("PNG colour type {other:?} is not RGB or RGBA"),
    }
}

/// Whether the PNG at `path` holds exactly these pixels. A missing or
/// unreadable file is a difference.
pub fn file_has_pixels(path: &Path, w: u32, h: u32, rgba: &[u8]) -> bool {
    let Ok(data) = std::fs::read(path) else {
        return false;
    };
    matches!(decode_rgba(&data), Ok((fw, fh, px)) if fw == w && fh == h && px == rgba)
}

/// Writes the PNG unless the file already holds these pixels. Returns the
/// bytes written, or `None` when the file was left as it was.
pub fn write_if_changed(path: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<Option<usize>> {
    if file_has_pixels(path, w, h, rgba) {
        return Ok(None);
    }
    let data = encode_rgba(w, h, rgba)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, &data).with_context(|| path.display().to_string())?;
    Ok(Some(data.len()))
}

/// FNV-1a, 64 bits, over bytes: the pixels hash `content-kit`'s tests hold.
pub fn fnv64(data: &[u8]) -> u64 {
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    for &b in data {
        h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}
