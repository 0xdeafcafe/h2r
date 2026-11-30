//! `h2 ghidra`: a Ghidra project of the retail XBE that carries what the
//! repository knows about it (docs/apps/cli/ghidra.md).
//!
//! - `export` writes the knowledge as JSON ([`export`]).
//! - `build` imports `disc/default.xbe` when the project lacks it, analyses
//!   it, applies the JSON with `scripts/ghidra-scripts/ApplyH2Knowledge.java`
//!   and writes `disc/ghidra/h2.gzf` ([`build`]).
//!
//! Everything it writes stays under `disc/`: a Ghidra project, export or
//! archive holds bytes of the disc and never goes in git (CONTRIBUTING.md).

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cli_common::{load_xbe, repo_root};

mod build;
pub mod export;
pub mod scan;

#[cfg(test)]
mod tests;

/// The default place `export` writes, and `build` reads.
pub const DEFAULT_JSON: &str = "disc/ghidra/h2-knowledge.json";

pub fn run(args: Vec<String>) -> Result<()> {
    let mut it = args.into_iter();
    match it.next().as_deref() {
        Some("export") => {
            let opts = Options::parse(it.collect())?;
            let out = opts.out.clone().unwrap_or_else(|| repo_root().join(DEFAULT_JSON));
            write_export(&opts, &out)
        }
        Some("build") => build::run(it.collect()),
        _ => bail!(
            "usage: h2 ghidra export [--out <json>] [--xbe <default.xbe>] [--no-symbols] [--db <dir>]\n       h2 ghidra build [--project <dir>] [--json <json>] [--gzf <file>] [--no-symbols] [--db <dir>] [--verbose]"
        ),
    }
}

/// The options `export` and `build` share.
#[derive(Debug, Default, Clone)]
pub struct Options {
    pub out: Option<PathBuf>,
    pub xbe: Option<PathBuf>,
    pub no_symbols: bool,
    pub db: Option<PathBuf>,
}

impl Options {
    fn parse(args: Vec<String>) -> Result<Options> {
        let mut o = Options::default();
        let mut it = args.into_iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--out" => o.out = Some(it.next().context("--out needs a path")?.into()),
                "--xbe" => o.xbe = Some(it.next().context("--xbe needs a path")?.into()),
                "--db" => o.db = Some(it.next().context("--db needs a directory")?.into()),
                "--no-symbols" => o.no_symbols = true,
                other => bail!("unknown option {other}"),
            }
        }
        Ok(o)
    }
}

/// Builds the knowledge from the repository, the boot plans and (when it is
/// there) the image, and returns it with one line of counts.
pub fn collect(opts: &Options) -> Result<export::Knowledge> {
    let repo = repo_root();
    let mut k = export::collect_static(&repo);
    let facts = boot::registration::plan_facts();
    export::add_plan(&mut k, &facts, &boot::registration::host_answers());

    let xbe_path = opts.xbe.clone().unwrap_or_else(|| repo.join("disc/default.xbe"));
    if !xbe_path.is_file() {
        k.notes.push(format!(
            "no image at {}: functions, prune state and library names are not included (h2 extract-xbe)",
            xbe_path.display()
        ));
        export::finish(&mut k);
        return Ok(k);
    }
    let data = load_xbe(&xbe_path)?;
    let x = xbe::Xbe::parse(&data)?;
    let a = analyze::analyze(&x)?;
    export::add_image(&mut k, &x, &a, &facts.replaced);
    if opts.no_symbols {
        k.notes.push("library names skipped (--no-symbols)".to_owned());
    } else {
        let db = opts.db.clone().unwrap_or_else(|| symbols::default_db_dir(&repo));
        match symbols::identify(&x, &db) {
            Ok(r) => export::add_libraries(&mut k, &r),
            Err(e) => {
                let note = format!("library names skipped: {e} (scripts/setup-xbsymboldb.sh)");
                eprintln!("warning: {note}");
                k.notes.push(note);
            }
        }
    }
    export::finish(&mut k);
    Ok(k)
}

/// Writes the JSON to `out` and prints the counts.
pub fn write_export(opts: &Options, out: &Path) -> Result<()> {
    if out.extension().is_some_and(|e| e == "xbe" || e == "iso") {
        bail!("{} would overwrite a disc file", out.display());
    }
    let k = collect(opts)?;
    if let Some(dir) = out.parent() {
        fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    fs::write(out, export::to_json(&k)).with_context(|| format!("writing {}", out.display()))?;
    println!(
        "wrote {}: {} functions, {} points, {} owners, {} libraries, {} labels, {} structs, {} tags, {} doc headings",
        out.display(),
        k.functions.len(),
        k.points.len(),
        k.owners.len(),
        k.libraries.len(),
        k.labels.len(),
        k.structs.len(),
        k.tags.len(),
        k.docs.len(),
    );
    for n in &k.notes {
        println!("note: {n}");
    }
    Ok(())
}
