//! `h2 lighting measure`: the baked bundles' counts, read-only
//! (docs/engine/native-render/lighting/lighting-tiers.md, slice 0;
//! `level_packs::lightmap_bundle::measure` holds the counts).
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use level_packs::lightmap_bundle::{Bundle, EXTENSION, measure};

const USAGE: &str = "usage: h2 lighting measure [PATH...] [--pages] [--tsv FILE]

Reads each .h2lm bundle under the PATHs (a file, or a directory searched
below), prints its populated texels, the rectangle that holds them, and the
sun's share of the flat-normal light. It writes nothing but --tsv's file.
With no PATH, the lightmaps directory of the game's data root. --pages adds
a line a page.";

/// Every `.h2lm` file under `path`, sorted.
fn bundles(path: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    if path.is_dir() {
        let mut names: Vec<PathBuf> = std::fs::read_dir(path)
            .with_context(|| format!("reading {}", path.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        names.sort();
        for p in names {
            bundles(&p, out)?;
        }
    } else if path.extension().is_some_and(|e| e == EXTENSION) {
        out.push(path.to_owned());
    }
    Ok(())
}

pub fn run(args: impl Iterator<Item = String>) -> Result<()> {
    let mut paths = Vec::new();
    let mut pages = false;
    let mut tsv: Option<PathBuf> = None;
    let mut args = args;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--pages" => pages = true,
            "--tsv" => tsv = Some(args.next().context(USAGE)?.into()),
            _ if a.starts_with("--") => bail!("unknown option {a}\n{USAGE}"),
            _ => paths.push(PathBuf::from(a)),
        }
    }
    if paths.is_empty() {
        paths.push(
            content::store::default_data_root().join(level_packs::lightmap_bundle::DIRECTORY),
        );
    }
    let mut files = Vec::new();
    for p in &paths {
        bundles(p, &mut files)?;
    }
    if files.is_empty() {
        bail!("no .{EXTENSION} bundle under {paths:?}");
    }
    let mut rows = vec![measure::TSV_HEADER.to_owned()];
    for f in &files {
        let b = Bundle::read(f).with_context(|| format!("reading {}", f.display()))?;
        let Some(m) = measure::measure(&b) else {
            println!("{}: not a Halo 2 bundle; skipped", f.display());
            continue;
        };
        println!("{}", f.display());
        print!("{}", m.report(pages));
        rows.push(m.tsv_row());
    }
    if let Some(t) = tsv {
        std::fs::write(&t, rows.join("\n") + "\n").with_context(|| format!("writing {}", t.display()))?;
    }
    Ok(())
}
