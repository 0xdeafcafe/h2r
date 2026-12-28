//! A style's atlas as a Halo 2 `bitm`: the PNG decoded, a mip chain boxed
//! down from it, every level DXT5 (alpha opaque), written as one image
//! through the Halo 1 bitmap converter's tag writer
//! (`h1_assets::bitmaps::picture::dxt5`), which lays an image out
//! as retail's are: power of two, compressed, cached, LOD 0 one raw
//! resource holding the whole chain.

use anyhow::{Context, Result, bail, ensure};
use h1_assets::bitmaps::picture;
use h1_assets::models::Converted;

pub use h1_assets::bitmaps::picture::mip_count;

/// The first bytes of a Git LFS pointer file.
const LFS_POINTER: &[u8] = b"version https://git-lfs";

/// Decoded RGBA rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// A PNG file's pixels as RGBA. A Git LFS pointer (a checkout made without
/// LFS) is named as one.
pub fn decode(png_bytes: &[u8]) -> Result<Rgba> {
    if png_bytes.starts_with(LFS_POINTER) {
        bail!("the atlas is a Git LFS pointer: run `git lfs pull` and build again");
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().context("the atlas PNG")?;
    let (width, height) = (reader.info().width, reader.info().height);
    let size = reader
        .output_buffer_size()
        .context("the atlas PNG is too large")?;
    let mut buf = vec![0; size];
    let info = reader.next_frame(&mut buf).context("the atlas PNG")?;
    buf.truncate(info.buffer_size());
    let pixels: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        other => bail!("the atlas PNG is {other:?}, want RGB or RGBA"),
    };
    ensure!(
        pixels.len() == width as usize * height as usize * 4,
        "the atlas PNG decoded to {} bytes for {width}x{height}",
        pixels.len()
    );
    Ok(Rgba {
        width,
        height,
        pixels,
    })
}

/// The next mip level: each texel the mean of the four above it.
pub fn halve(src: &Rgba) -> Rgba {
    let (width, height, pixels) = picture::halve(src.width, src.height, &src.pixels);
    Rgba { width, height, pixels }
}

/// The `bitm` tag holding `atlas`, sides powers of two, all of it opaque.
pub fn bitmap(atlas: &Rgba) -> Result<Converted> {
    picture::dxt5(atlas.width, atlas.height, &atlas.pixels, false)
        .with_context(|| format!("an atlas of {}x{}", atlas.width, atlas.height))
}

/// One picture with its alpha channel and mip levels. Transient maps use
/// this for masks that need their own coverage, without caching the pixels.
pub fn with_alpha(image: &crate::stage::texture::Image) -> Result<Converted> {
    picture::dxt5(image.width, image.height, &image.pixels, true)
        .with_context(|| format!("a picture of {}x{}", image.width, image.height))
}
