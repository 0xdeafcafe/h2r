//! `h2 lighting seams`: the steps a baked bundle's lightmap takes across the
//! edges of the retail mesh, against the retail page's own
//! (docs/engine/native-render/lighting/gpu-lightmaps.md, "Seams measured";
//! `seam_measure` holds the measure).
use super::gi::receivers_mesh;
use super::seam_measure::{self, RetailPage};
use anyhow::{Context, Result, bail};
use cli_help::Help;
use level_packs::lightmap_bundle::{Basis, Bundle};
use std::collections::BTreeMap;
use std::path::PathBuf;
use tags::{DecodedTag, TagData, lighting::{LightmapLighting, bsp_lightmaps}, structure::StructureRender};

static HELP: Help = Help {
    name: "h2 lighting seams",
    usage: &["h2 lighting seams MAP [--bsp N] [--data DIR] [--disc ISO] [--tsv FILE] [--at X,Y,Z]"],
    summary: "Measure the lightmap steps across the world edges two triangles share, the newest baked bundle against the retail lightmap.",
    commands: &[],
    options: &[
        ("--bsp <N>", "scenario BSP, counted from zero (default 0)"),
        ("--data <DIR>", "the data root that holds the bundles (default: the data root)"),
        ("--disc <ISO>", "the disc to read (default: the repo disc)"),
        ("--tsv <FILE>", "also write every edge as a TSV row"),
        ("--at <X,Y,Z>", "probe instead of measuring: retail coordinates; for each shared edge within 0.05 m, per point and side, the page UVs, the shade layer's 2x2 texels (raw [d,p], whether that side's chart covers them), V's raw 2x2 and the drawn shade"),
    ],
    sections: &[("NOTES", &[
        ("edges", "positions weld within 1e-4, a hard crease (vertex normals under 0.95) is left out, edges are taken across all pages"),
        ("points", "4 along each edge, 0.25 retail texel into each triangle, read at mip 0 as the arm reads"),
        ("units", "0 to 255: the bundle's ambient luminance through its transfer, the sun's drawn shade (the page's shade layer, else its baked V) times 255, the retail page's palette luminance"),
    ])],
    examples: &["h2 lighting seams coagulation --bsp 0", "h2 lighting seams coagulation --tsv /tmp/seams.tsv", "h2 lighting seams coagulation --bsp 0 --at 25.445,-93.748,1.162"],
    see: &["docs/engine/native-render/lighting/gpu-lightmaps.md"],
};

pub(super) fn run(mut args: impl Iterator<Item = String>) -> Result<()> {
    let (mut map, mut bsp, mut data, mut disc, mut tsv, mut at) = (None, None, None, None, None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                HELP.exit();
            }
            "--bsp" if bsp.is_none() => bsp = Some(args.next().context("--bsp needs N")?.parse::<usize>()?),
            "--data" if data.is_none() => data = Some(PathBuf::from(args.next().context("--data needs DIR")?)),
            "--disc" if disc.is_none() => disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?)),
            "--tsv" if tsv.is_none() => tsv = Some(PathBuf::from(args.next().context("--tsv needs FILE")?)),
            "--at" if at.is_none() => at = Some(parse_at(&args.next().context("--at needs X,Y,Z")?)?),
            _ if HELP.flags().contains(arg.as_str()) => return Err(HELP.error(format!("{arg} given twice"))),
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ if map.is_none() => map = Some(arg),
            _ => return Err(HELP.unknown(&arg)),
        }
    }
    let name = map.ok_or_else(|| HELP.error("needs a MAP"))?;
    let bsp_index = bsp.unwrap_or(0);
    let root = data.unwrap_or_else(content::store::default_data_root);

    let (mut cache, mut files) = crate::bitmap::open(&name, disc)?;
    let pairs = bsp_lightmaps(&mut cache)?;
    let &(bsp_tag, ltmp) = pairs
        .get(bsp_index)
        .with_context(|| format!("--bsp {bsp_index} outside {} scenario BSPs", pairs.len()))?;
    let ltmp = ltmp.with_context(|| format!("BSP {bsp_index} has no lightmap"))?;
    let structure = StructureRender::read(&mut cache, bsp_tag)?;
    // The retail mesh: retail coordinates, as `h2 lighting lightmaps` reads it.
    let input = receivers_mesh::load(&mut cache, &mut files, bsp_index, &structure, ltmp)?;

    let held = level_packs::lightmap_bundle::of_structure(&root, u16::try_from(bsp_index)?, structure.checksum, Basis::Halo2);
    let Some((path, _)) = held.first() else {
        bail!("no Halo 2 bundle of {name} BSP {bsp_index} (structure {:08x}) under {}", structure.checksum, root.display());
    };
    let bundle = Bundle::read(path).with_context(|| format!("reading {}", path.display()))?;
    println!("{name} BSP {bsp_index}: {}", path.display());
    println!(
        "  {} pages, {} triangles, tier {}, scale {}x, {} repacked charts",
        input.pages.len(),
        input.mesh.tris.len(),
        bundle.manifest.tier,
        bundle.manifest.scale,
        bundle.manifest.packed.len()
    );

    // The retail pages through their palettes, as `h2 lighting MAP --page` exports them.
    let lightmap = LightmapLighting::read(&mut cache, ltmp)?;
    let group = lightmap.linkage.groups.first().context("the lightmap has no groups")?;
    let images = match group.bitmap {
        Some(id) => match DecodedTag::read(&mut cache, id)?.data {
            TagData::Bitmap(b) => b.images,
            _ => bail!("lightmap bitmap class mismatch"),
        },
        None => Vec::new(),
    };
    let mut retail = BTreeMap::new();
    for p in &input.pages {
        let (Some(image), Some(palette)) = (images.get(p.image as usize), p.palette.and_then(|n| group.palettes.get(n as usize))) else {
            eprintln!("  page {}: no retail P8 page (a colour page or no palette); no retail baseline", p.index);
            continue;
        };
        match super::decode_page(image, &mut files, palette) {
            Ok(d) => {
                let l = &d.levels[0];
                retail.insert(p.index, RetailPage::from_rgba(l.width, l.height, &l.rgba));
            }
            Err(e) => eprintln!("  page {}: retail page not read ({e:#}); no retail baseline", p.index),
        }
    }

    if let Some(at) = at {
        print!("{}", seam_measure::probe(&input.mesh, &bundle, &retail, at));
        return Ok(());
    }
    let edges = seam_measure::measure(&input.mesh, &bundle, &retail);
    println!("{} shared edges, {} points each; differences in 0 to 255 units (mean over an edge's points)", edges.len(), seam_measure::POINTS);
    print!("{}", seam_measure::table(&edges));
    print!("{}", seam_measure::worst_report(&edges, 20));
    if let Some(t) = tsv {
        std::fs::write(&t, seam_measure::tsv(&edges)).with_context(|| format!("writing {}", t.display()))?;
        println!("wrote {}", t.display());
    }
    Ok(())
}

/// `X,Y,Z`, retail coordinates.
fn parse_at(s: &str) -> Result<[f32; 3]> {
    let v: Vec<f32> = s.split(',').map(|c| c.trim().parse::<f32>()).collect::<Result<_, _>>().with_context(|| format!("--at {s}: X,Y,Z numbers"))?;
    <[f32; 3]>::try_from(v).map_err(|_| anyhow::anyhow!("--at {s}: needs three numbers X,Y,Z"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn at_reads_three_numbers() {
        assert_eq!(super::parse_at("25.445,-93.748, 1.162").unwrap(), [25.445, -93.748, 1.162]);
        assert!(super::parse_at("1,2").is_err());
    }

    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
}
