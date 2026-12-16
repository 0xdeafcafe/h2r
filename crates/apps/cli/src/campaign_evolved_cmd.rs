//! `h2 campaign-evolved`: list a Halo: Campaign Evolved container's files and extract
//! one, dump a typed tag, or list a legacy `.pak`'s entries.

use anyhow::{Context, Result, bail};
use cli_common::safe_out;
use cli_help::Help;
use campaign_evolved_map::{Container, Pak};
use campaign_evolved_tags::{Definitions, Struct, Value};
use std::io::{self, Write};

static HELP: Help = Help {
    name: "h2 campaign-evolved",
    usage: &[
        "h2 campaign-evolved list <CONTAINER>",
        "h2 campaign-evolved list <PAKS-DIR>",
        "h2 campaign-evolved extract <CONTAINER> <NAME> --out FILE",
        "h2 campaign-evolved dump <CONTAINER> <NAME> --definitions <DIR>",
        "h2 campaign-evolved dependencies <CONTAINER> <NAME>",
    ],
    summary: "List and extract Halo: Campaign Evolved packages, or decode a tag.",
    commands: &[],
    options: &[
        ("--out <FILE>", "extract: the file to write (required)"),
        (
            "--definitions <DIR>",
            "dump: the haloce_evolved definitions folder (required)",
        ),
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
        "h2 campaign-evolved list '/Meteorite/Content/Paks/pakchunk340-Windows.utoc'",
        "h2 campaign-evolved list '/Meteorite/Content/Paks'",
        "h2 campaign-evolved extract pakchunk340-Windows.utoc 'm08_TB-cin01_intro/LS_m08_TB-cin01_intro-audio.uasset' --out /tmp/audio.uasset",
    ],
    see: &[
        "docs/games/campaign-evolved/containers.md",
        "docs/games/campaign-evolved/tags.md",
    ],
};

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let mut positional = Vec::new();
    let mut out: Option<String> = None;
    let mut definitions: Option<String> = None;
    let mut force = false;
    let mut help = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                i += 1;
                out = Some(args.get(i).context("--out needs a file")?.clone());
            }
            "--definitions" => {
                i += 1;
                definitions = Some(args.get(i).context("--definitions needs a folder")?.clone());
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
        positional
            .get(1)
            .context("expected a container or Paks folder")?,
    );
    match command.as_str() {
        "list" => list(&path),
        "extract" => {
            let name = positional
                .get(2)
                .context("extract needs a NAME (see `list`)")?;
            let out = out.context("extract needs --out FILE")?;
            extract(&path, name, std::path::Path::new(&out), force)
        }
        "dump" => {
            let name = positional
                .get(2)
                .context("dump needs a NAME (see `list`)")?;
            let definitions = definitions.context("dump needs --definitions <DIR>")?;
            dump(&path, name, std::path::Path::new(&definitions))
        }
        "dependencies" => {
            let name = positional.get(2).context("dependencies needs a NAME")?;
            let mut container = Container::open(&path)?;
            let closure = campaign_evolved_map::dependencies::discover(&mut container, std::slice::from_ref(name))?;
            serde_json::to_writer_pretty(io::stdout().lock(), &closure)?;
            Ok(())
        }
        _ => bail!("unknown command {command}: expected `list`, `extract` or `dump`"),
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
                    campaign_evolved_map::ChunkKind::ExportBundle => export += 1,
                    campaign_evolved_map::ChunkKind::Bulk | campaign_evolved_map::ChunkKind::Optional => bulk += 1,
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

fn extract(path: &std::path::Path, name: &str, out: &std::path::Path, force: bool) -> Result<()> {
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
    let parent = out
        .parent()
        .unwrap_or(std::path::Path::new("."))
        .to_path_buf();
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

fn dump(path: &std::path::Path, name: &str, definitions: &std::path::Path) -> Result<()> {
    let defs = Definitions::load_dir(definitions)
        .with_context(|| format!("load tag definitions from {}", definitions.display()))?;
    let mut container = Container::open(path)?;
    let tag = campaign_evolved_tags::read_tag(&mut container, name, &defs)
        .with_context(|| format!("decode tag {name} in {}", path.display()))?;
    let stdout = io::stdout();
    let mut output = io::BufWriter::new(stdout.lock());
    writeln!(
        output,
        "Tag {:?} version {}",
        preview(&tag.group),
        tag.version
    )?;
    let mut lines = 800;
    dump_struct(&mut output, &tag.root, 0, &mut lines)?;
    if lines == 0 {
        writeln!(output, "... output limit reached")?;
    }
    output.flush()?;
    Ok(())
}

const MAX_DEPTH: usize = 6;
const MAX_ELEMENTS: usize = 3;

fn dump_struct(
    output: &mut impl Write,
    structure: &Struct,
    depth: usize,
    lines: &mut usize,
) -> io::Result<()> {
    for field in &structure.fields {
        if *lines == 0 {
            break;
        }
        *lines -= 1;
        write!(
            output,
            "{:indent$}{:?} ({:?}): ",
            "",
            preview(&field.name),
            preview(&field.ty),
            indent = depth * 2,
        )?;
        let visible = depth + 1 < MAX_DEPTH;
        match &field.value {
            Value::Struct(nested) => {
                writeln!(output, "{} fields", nested.fields.len())?;
                if visible {
                    dump_struct(output, nested, depth + 1, lines)?;
                }
            }
            Value::Block(elements) | Value::Array(elements) => {
                writeln!(output, "{} elements", elements.len())?;
                if visible {
                    for (index, element) in elements.iter().take(MAX_ELEMENTS).enumerate() {
                        if *lines == 0 {
                            break;
                        }
                        *lines -= 1;
                        writeln!(
                            output,
                            "{:indent$}[{index}] ({} fields)",
                            "",
                            element.fields.len(),
                            indent = (depth + 1) * 2,
                        )?;
                        if depth + 2 < MAX_DEPTH {
                            dump_struct(output, element, depth + 2, lines)?;
                        }
                    }
                }
            }
            Value::Data(bytes) => writeln!(output, "{} bytes", bytes.len())?,
            Value::Raw(bytes) => writeln!(output, "{} raw bytes", bytes.len())?,
            Value::Str(value) => writeln!(output, "{:?}", preview(value))?,
            Value::TagReference(reference) => {
                writeln!(
                    output,
                    "{:?} {:?}",
                    preview(&reference.group),
                    preview(&reference.path),
                )?;
            }
            scalar => writeln!(output, "{scalar:?}")?,
        }
    }
    Ok(())
}

fn preview(text: &str) -> String {
    let mut chars = text.chars();
    let mut preview: String = chars.by_ref().take(128).collect();
    if chars.next().is_some() {
        preview.push('…');
    }
    preview
}
