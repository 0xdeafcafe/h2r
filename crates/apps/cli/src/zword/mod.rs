//! Export repository knowledge and apply it to a local Zword store.
//! See docs/apps/cli/zword.md.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use cli_common::{load_xbe, repo_root};
use cli_help::Help;
use crate::entry_names::Entries;

mod annotations;
mod build;
pub mod export;
mod functions;
pub mod scan;

pub(crate) static HELP: Help = Help {
    name: "h2 zword",
    usage: &["h2 zword export [OPTIONS]", "h2 zword build [OPTIONS]"],
    summary: "Apply the repository's names and notes to the retail XBE in Zword.",
    commands: &[
        ("export", "write the repository's knowledge of the image as JSON"),
        ("build", "index the XBE, apply annotations and write functions.tsv"),
    ],
    options: &[
        ("--xbe <FILE>", "the extracted image (default: disc/default.xbe)"),
        ("--db <DIR>", "the library symbol database (default: the repo's)"),
        ("--no-symbols", "skip library identification"),
    ],
    sections: &[
        (
            "EXPORT OPTIONS",
            &[(
                "--out <FILE>",
                "where to write the JSON (default: disc/zword/h2-knowledge.json)",
            )],
        ),
        (
            "BUILD OPTIONS",
            &[
                (
                    "--dir <DIR>",
                    "output directory including the store (default: disc/zword)",
                ),
                ("--names <FILE>", "optional image-bound function starts and names (TSV)"),
                (
                    "--zword <FILE>",
                    "Zword executable (default: scripts/setup-zword.sh installation)",
                ),
            ],
        ),
    ],
    examples: &["h2 zword export", "h2 zword build"],
    see: &["docs/apps/cli/zword.md"],
};

fn invoke(cmd: &mut Command) -> Result<serde_json::Value> {
    let output = cmd
        .output()
        .with_context(|| format!("running {cmd:?} (see scripts/setup-zword.sh)"))?;
    parse_output(cmd, output)
}

fn parse_output(cmd: &Command, output: std::process::Output) -> Result<serde_json::Value> {
    ensure!(
        output.status.success(),
        "{cmd:?} failed ({}): {} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&output.stdout).with_context(|| format!("expected JSON from {cmd:?}"))
}

pub fn run(args: Vec<String>) -> Result<()> {
    let mut it = args.into_iter();
    let action = it.next();
    let build = match action.as_deref() {
        Some("-h" | "--help") => HELP.exit(),
        Some("export") => false,
        Some("build") => true,
        _ => return Err(HELP.error("expected export or build")),
    };
    let repo = repo_root();
    let mut opts = Options::default();
    let mut dir = repo.join("disc/zword");
    let mut out = None;
    let mut names = None;
    let mut tool = repo
        .join(".tools/zword/bin")
        .join(format!("zword{}", std::env::consts::EXE_SUFFIX));
    while let Some(a) = it.next() {
        let mut path = || {
            it.next()
                .map(PathBuf::from)
                .with_context(|| format!("{a} needs a path"))
        };
        match a.as_str() {
            "--out" if !build => out = Some(path()?),
            "--dir" if build => dir = path()?,
            "--names" if build => names = Some(path()?),
            "--zword" if build => tool = path()?,
            "--xbe" => opts.xbe = Some(path()?),
            "--db" => opts.db = Some(path()?),
            "--no-symbols" => opts.no_symbols = true,
            "-h" | "--help" => HELP.exit(),
            other => return Err(HELP.unknown(other)),
        }
    }
    let image = opts.xbe.take().unwrap_or_else(|| repo.join("disc/default.xbe"));
    if build {
        let data = fs::read(&image).with_context(|| format!("reading {} (h2 extract-xbe)", image.display()))?;
        let x = xbe::Xbe::parse(&data)?;
        let entries = Entries::read(&x, names.as_deref())?;
        let k = collect(&opts, Some(&x), &entries)?;
        build::apply(&tool, &dir, &image, &x, entries, k)
    } else {
        let out = out.unwrap_or_else(|| dir.join("h2-knowledge.json"));
        let data = image.is_file().then(|| load_xbe(&image)).transpose()?;
        let x = data.as_deref().map(xbe::Xbe::parse).transpose()?;
        let k = collect(&opts, x.as_ref(), &Entries::default())?;
        write_export(&k, &image, &out)
    }
}

#[derive(Default)]
struct Options {
    xbe: Option<PathBuf>,
    no_symbols: bool,
    db: Option<PathBuf>,
}

fn collect(opts: &Options, x: Option<&xbe::Xbe<'_>>, entries: &Entries<'_>) -> Result<export::Knowledge> {
    let repo = repo_root();
    let mut k = export::collect_static(&repo);
    let facts = boot::registration::plan_facts();
    export::add_plan(&mut k, &facts, &boot::registration::host_answers());
    let Some(x) = x else {
        k.notes
            .push("no image: functions, prune state and library names omitted (h2 extract-xbe)".into());
        export::finish(&mut k);
        return Ok(k);
    };
    let a = entries.analyze(x)?;
    export::add_image(&mut k, x, &a, &facts.replaced);
    if opts.no_symbols {
        k.notes.push("library names skipped (--no-symbols)".to_owned());
    } else {
        let db = opts.db.clone().unwrap_or_else(|| symbols::default_db_dir(&repo));
        match symbols::identify(x, &db) {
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

fn write_export(k: &export::Knowledge, image: &Path, out: &Path) -> Result<()> {
    if out.extension().is_some_and(|e| e.eq_ignore_ascii_case("xbe")) {
        bail!("{} would overwrite a disc file", out.display());
    }
    crate::write_guarded(out, image, true, export::to_json(k).as_bytes())?;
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

#[cfg(test)]
mod tests;

#[cfg(test)]
mod help_tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
}
