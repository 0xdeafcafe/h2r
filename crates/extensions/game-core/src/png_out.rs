//! RGBA pixels as a PNG, for what writes pictures without naming the render
//! glue (docs/dev/crate-structure.md, "The `game` split"): the VR frame
//! writer, the VR capture and Theater's media. `render_glue` re-exports
//! `encode_png` at its old path.

/// RGBA pixels as a PNG.
pub fn encode_png(mut output: impl std::io::Write, px: &[u8], w: u32, h: u32) -> anyhow::Result<()> {
    let mut enc = png::Encoder::new(&mut output, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    writer.write_image_data(px)?;
    writer.finish()?;
    output.flush()?;
    Ok(())
}
