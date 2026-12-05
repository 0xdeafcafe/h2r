//! RGBA pixels as a PNG, for what writes pictures without naming the render
//! glue (docs/dev/crate-structure.md, "The `game` split"): the VR frame
//! writer, the VR capture and Theater's media. `render_glue` re-exports
//! `encode_png` at its old path.

/// RGBA pixels as a PNG, at the `png` crate's `Fast` compression: the
/// specialised fdeflate path, many times quicker than the default
/// `Balanced` zlib on a 4K side-by-side eye capture (which took longer than
/// `vr.capture`'s 15 s wait on a busy machine), for files a little larger.
pub fn encode_png(mut output: impl std::io::Write, px: &[u8], w: u32, h: u32) -> anyhow::Result<()> {
    let mut enc = png::Encoder::new(&mut output, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut writer = enc.write_header()?;
    writer.write_image_data(px)?;
    writer.finish()?;
    output.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    /// The fast encoding is still lossless: what decodes is what went in.
    #[test]
    fn a_png_decodes_to_the_pixels_it_was_given() {
        let (w, h) = (37u32, 11u32);
        let px: Vec<u8> = (0..w * h * 4).map(|i| (i * 7 % 251) as u8).collect();
        let mut out = Vec::new();
        super::encode_png(&mut out, &px, w, h).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(out)).read_info().unwrap();
        let mut back = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut back).unwrap();
        assert_eq!((info.width, info.height), (w, h));
        assert_eq!(&back[..info.buffer_size()], &px[..]);
    }
}
