//! `h2 lighting lightmaps`: the GPU lightmap bake's inputs read from a
//! disc BSP and counted (gpu-lightmaps.md, "Install"). The bake itself is
//! not wired to this verb yet.
use super::receivers_mesh;
use anyhow::{Context, Result, bail};
use std::path::PathBuf;
use tags::{lighting::bsp_lightmaps, structure::StructureRender};

const USAGE: &str = "usage: h2 lighting lightmaps <map> [--bsp N] [--disc ISO]
Reads one BSP as the GPU lightmap bake's inputs and prints a census: the
lightmapped triangles and charts, each page's size and texels, the runs lit
per vertex (they stay per vertex) and each sky light that lights the BSP
with its direction, colour times power and cutoff angle. BSP defaults to 0.
Nothing is baked and nothing is written.";

pub(in crate::lighting) fn run(mut args: impl Iterator<Item = String>) -> Result<()> {
    let (mut name, mut disc, mut bsp) = (None, None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--bsp" if bsp.is_none() => {
                bsp = Some(args.next().context("--bsp needs N")?.parse::<usize>()?)
            }
            "--disc" if disc.is_none() => {
                disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?))
            }
            s if !s.starts_with('-') && name.is_none() => name = Some(arg),
            _ => bail!("unexpected argument {arg}\n{USAGE}"),
        }
    }
    let name = name.context(USAGE)?;
    let bsp_index = bsp.unwrap_or(0);
    let (mut map, mut files) = crate::bitmap::open(&name, disc)?;
    let pairs = bsp_lightmaps(&mut map)?;
    let &(bsp_tag, ltmp) = pairs
        .get(bsp_index)
        .with_context(|| format!("BSP {bsp_index} outside {} scenario BSPs", pairs.len()))?;
    let ltmp = ltmp.with_context(|| format!("BSP {bsp_index} has no lightmap"))?;
    let bsp = StructureRender::read(&mut map, bsp_tag)?;
    let input = receivers_mesh::load(&mut map, &mut files, bsp_index, &bsp, ltmp)?;
    print!("{}", receivers_mesh::census(&name, bsp_index, &input));
    Ok(())
}
