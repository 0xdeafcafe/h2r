//! `h2 evolved`: list a Halo: Campaign Evolved container's files and extract
//! one, or list a legacy `.pak`'s entries.

use anyhow::{Context, Result, bail};
use cli_common::safe_out;
use cli_help::Help;
use evolved_map::{Container, Pak};

static HELP: Help = Help {
    name: "h2 evolved",
    usage: &[
        "h2 evolved list <CONTAINER>",
        "h2 evolved list <PAKS-DIR>",
        "h2 evolved extract <CONTAINER> <NAME> --out FILE",
    ],
    summary: "List a Halo: Campaign Evolved container's packages and extract one.",
    commands: &[],
    options: &[
        ("--out <FILE>", "extract: the file to write (required)"),
        ("--force", "replace an existing output file"),
        ("--help", "show this help"),
    ],
    sections: &[(
        "ARGUMENTS",
        &[
            ("CONTAINER", "a .utoc (its .ucas sits beside it) or a .pak"),
            ("PAKS-DIR", "a Content/Paks folder: one line per container"),
            ("NAME", "a package's mount-relative name from `list`"),
        ],
    )],
    examples: &[
        "h2 evolved list '/Meteorite/Content/Paks/pakchunk340-Windows.utoc'",
        "h2 evolved list '/Meteorite/Content/Paks'",
        "h2 evolved extract pakchunk340-Windows.utoc 'm08_TB-cin01_intro/LS_m08_TB-cin01_intro-audio.uasset' --out /tmp/audio.uasset",
    ],
    see: &["docs/games/evolved/containers.md"],
};

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let mut positional = Vec::new();
    let mut out: Option<String> = None;
    let mut force = false;
    let mut help = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                i += 1;
                out = Some(args.get(i).context("--out needs a file")?.clone());
            }
            "--force" => force = true,
            "--help" => help = true,
            other if other.starts_with('-') => bail!("unknown option {other}"),
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    if help {
        HELP.exit();
    }
    let Some(command) = positional.first().cloned() else {
        HELP.exit();
    };
    let path = std::path::PathBuf::from(
        positional.get(1).context("expected a container or Paks folder")?,
    );
    match command.as_str() {
        "list" => list(&path),
        "extract" => {
            let name = positional.get(2).context("extract needs a NAME (see `list`)")?;
            let out = out.context("extract needs --out FILE")?;
            extract(&path, name, std::path::Path::new(&out), force)
        }
        _ => bail!("unknown command {command}: expected `list` or `extract`"),
    }
}

fn list(path: &std::path::Path) -> Result<()> {
    if path.is_dir() {
        let mut names: Vec<String> = std::fs::read_dir(path)?
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().is_some_and(|x| x == "utoc"))
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.sort();
        for name in names {
            let container = Container::open(&path.join(&name))?;
            let mut export = 0;
            let mut bulk = 0;
            let mut other = 0;
            let mut uncompressed = 0;
            for chunk in &container.toc.chunks {
                match chunk.kind {
                    evolved_map::ChunkKind::ExportBundle => export += 1,
                    evolved_map::ChunkKind::Bulk | evolved_map::ChunkKind::Optional => bulk += 1,
                    _ => other += 1,
                }
                uncompressed += chunk.length;
            }
            println!(
                "{name}: {} files, {export} export + {bulk} bulk + {other} other chunks, {:.0} MiB uncompressed, mount {}",
                container.packages().len(),
                uncompressed as f64 / (1024.0 * 1024.0),
                container.mount_point()
            );
        }
        return Ok(());
    }
    match path.extension().and_then(|e| e.to_str()) {
        Some("utoc") => {
            let container = Container::open(path)?;
            for package in container.packages() {
                println!("{:>10}  {}", package.size, package.name);
            }
        }
        Some("pak") => {
            let pak = Pak::open(path)?;
            for entry in pak.entries() {
                println!("{:>10}  {}", entry.uncompressed, entry.name);
            }
        }
        _ => bail!("expected a .utoc, a .pak or a Paks folder"),
    }
    Ok(())
}

fn extract(
    path: &std::path::Path,
    name: &str,
    out: &std::path::Path,
    force: bool,
) -> Result<()> {
    safe_out::guard_target(out, Some(path))?;
    let bytes = match path.extension().and_then(|e| e.to_str()) {
        Some("utoc") => {
            let mut container = Container::open(path)?;
            container
                .read_package(name)
                .with_context(|| format!("package {name} not in {}", path.display()))?
        }
        Some("pak") => {
            let mut pak = Pak::open(path)?;
            pak.read_entry(name)
                .with_context(|| format!("entry {name} not in {}", path.display()))?
        }
        _ => bail!("expected a .utoc or a .pak"),
    };
    let parent = out.parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
    let file_name = out
        .file_name()
        .and_then(|n| n.to_str())
        .context("--out needs a file name")?
        .to_string();
    let dir = safe_out::OutDir::new(parent, force)?;
    let written = dir.write(&[file_name], &bytes)?;
    println!("{}: {} bytes", written.display(), bytes.len());
    Ok(())
}
