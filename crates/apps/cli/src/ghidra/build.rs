//! `h2 ghidra build`: the Ghidra project with the repository's knowledge in
//! it, run through Ghidra's headless analyzer (docs/apps/cli/ghidra.md).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use cli_common::{default_disc, load_xbe, repo_root};

use super::{DEFAULT_JSON, Options, write_export};

/// The project's name, and the program's name inside it.
const PROJECT: &str = "h2";
const PROGRAM: &str = "default.xbe";

struct Args {
    options: Options,
    project: Option<PathBuf>,
    json: Option<PathBuf>,
    gzf: Option<PathBuf>,
    verbose: bool,
}

fn parse(args: Vec<String>) -> Result<Args> {
    let mut a = Args { options: Options::default(), project: None, json: None, gzf: None, verbose: false };
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--project" => a.project = Some(it.next().context("--project needs a directory")?.into()),
            "--json" => a.json = Some(it.next().context("--json needs a path")?.into()),
            "--gzf" => a.gzf = Some(it.next().context("--gzf needs a path")?.into()),
            "--xbe" => a.options.xbe = Some(it.next().context("--xbe needs a path")?.into()),
            "--db" => a.options.db = Some(it.next().context("--db needs a directory")?.into()),
            "--no-symbols" => a.options.no_symbols = true,
            "--verbose" => a.verbose = true,
            "-h" | "--help" => super::HELP.exit(),
            other => return Err(super::HELP.unknown(other)),
        }
    }
    Ok(a)
}

/// Whether the project already holds a program named `name`: its files are
/// `<project>.rep/idata/**.prp`, each naming the file it stores.
fn project_has_program(rep: &Path, name: &str) -> bool {
    fn walk(dir: &Path, needle: &str) -> bool {
        let Ok(rd) = fs::read_dir(dir) else { return false };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if walk(&p, needle) {
                    return true;
                }
            } else if p.extension().is_some_and(|x| x == "prp")
                && fs::read_to_string(&p).is_ok_and(|t| t.contains(needle))
            {
                return true;
            }
        }
        false
    }
    walk(&rep.join("idata"), &format!("NAME=\"NAME\" TYPE=\"string\" VALUE=\"{name}\""))
}

/// `JAVA_HOME`, else the newest JDK 21 or later macOS knows of. Without one
/// Ghidra's launcher asks for it on stdin and hangs.
fn java_home() -> Result<String> {
    if let Ok(h) = std::env::var("JAVA_HOME")
        && !h.is_empty()
    {
        return Ok(h);
    }
    let out = Command::new("/usr/libexec/java_home").args(["-v", "21+"]).output();
    if let Ok(o) = out
        && o.status.success()
    {
        let h = String::from_utf8_lossy(&o.stdout).trim().to_owned();
        if !h.is_empty() {
            return Ok(h);
        }
    }
    bail!("need a JDK 21 or later (set JAVA_HOME)")
}

/// One run of `analyzeHeadless`; its output goes to `log`. Failures of a
/// script do not fail the process, so callers check for the file the script
/// writes.
fn headless(repo: &Path, project_dir: &Path, middle: &[&str], log: &Path, verbose: bool) -> Result<()> {
    let ghidra = repo.join(".tools/ghidra_12.1.4_PUBLIC");
    let run = ghidra.join("support/analyzeHeadless");
    if !run.is_file() {
        bail!("no Ghidra at {} (run scripts/setup-ghidra.sh)", ghidra.display());
    }
    let mut cmd = Command::new(&run);
    cmd.arg(project_dir).arg(PROJECT).args(middle);
    cmd.arg("-scriptPath").arg(repo.join("scripts/ghidra-scripts"));
    cmd.env("JAVA_HOME", java_home()?);
    if std::env::var_os("GHIDRA_HEADLESS_MAXMEM").is_none() && std::env::var_os("GHIDRA_MAXMEM").is_none() {
        // Headless defaults to 2 GB, tight for a 4.8 MB XBE.
        cmd.env("GHIDRA_HEADLESS_MAXMEM", "8G");
    }
    let out = cmd.output().with_context(|| format!("running {}", run.display()))?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    fs::write(log, &text).with_context(|| format!("writing {}", log.display()))?;
    if verbose {
        print!("{text}");
    }
    if !out.status.success() {
        let tail: Vec<&str> = text.lines().rev().take(40).collect();
        bail!(
            "analyzeHeadless failed ({}); the end of {}:\n{}",
            out.status,
            log.display(),
            tail.into_iter().rev().collect::<Vec<_>>().join("\n")
        );
    }
    Ok(())
}

pub fn run(args: Vec<String>) -> Result<()> {
    let a = parse(args)?;
    let repo = repo_root();
    let project_dir = a.project.clone().unwrap_or_else(|| repo.join("disc/ghidra"));
    let json = a.json.clone().unwrap_or_else(|| repo.join(DEFAULT_JSON));
    let gzf = a.gzf.clone().unwrap_or_else(|| project_dir.join("h2.gzf"));
    // Ghidra's JVM runs in another directory: hand it an absolute path.
    let gzf = if gzf.is_absolute() { gzf } else { std::env::current_dir()?.join(gzf) };
    let xbe = a.options.xbe.clone().unwrap_or_else(|| repo.join("disc").join(PROGRAM));

    if !xbe.is_file() {
        // The same file `h2 extract-xbe` writes.
        let disc = default_disc()?;
        let bytes = load_xbe(&disc)?;
        fs::create_dir_all(xbe.parent().unwrap_or(Path::new(".")))?;
        fs::write(&xbe, bytes).with_context(|| format!("writing {}", xbe.display()))?;
        println!("extracted {}", xbe.display());
    }
    fs::create_dir_all(&project_dir).with_context(|| format!("creating {}", project_dir.display()))?;

    // 1. The knowledge.
    let mut options = a.options.clone();
    options.xbe = Some(xbe.clone());
    write_export(&options, &json)?;

    // 2. Import (analysing) or open, then apply.
    let counts = project_dir.join("h2-apply-counts.txt");
    let _ = fs::remove_file(&counts);
    let has = project_has_program(&project_dir.join(format!("{PROJECT}.rep")), PROGRAM);
    let xbe_arg = xbe.to_string_lossy().into_owned();
    let json_arg = json.to_string_lossy().into_owned();
    let counts_arg = counts.to_string_lossy().into_owned();
    let mut middle: Vec<&str> = if has {
        println!("the project has {PROGRAM}; applying without re-analysing");
        vec!["-process", PROGRAM, "-noanalysis"]
    } else {
        println!("importing {PROGRAM} and analysing; this takes a while");
        vec!["-import", xbe_arg.as_str()]
    };
    middle.extend(["-postScript", "ApplyH2Knowledge.java", json_arg.as_str(), counts_arg.as_str()]);
    headless(&repo, &project_dir, &middle, &project_dir.join("h2-build.log"), a.verbose)?;
    if !counts.is_file() {
        bail!(
            "ApplyH2Knowledge.java wrote no counts: it did not run to the end; see {}",
            project_dir.join("h2-build.log").display()
        );
    }

    // 3. The archive.
    let _ = fs::remove_file(&gzf);
    let gzf_arg = gzf.to_string_lossy().into_owned();
    headless(
        &repo,
        &project_dir,
        &["-process", PROGRAM, "-noanalysis", "-readOnly", "-postScript", "ExportH2Gzf.java", gzf_arg.as_str()],
        &project_dir.join("h2-gzf.log"),
        a.verbose,
    )?;
    if !gzf.is_file() {
        bail!("ExportH2Gzf.java wrote no archive; see {}", project_dir.join("h2-gzf.log").display());
    }

    println!("applied to {}:", project_dir.join(format!("{PROJECT}.rep")).display());
    print!("{}", fs::read_to_string(&counts)?);
    println!("wrote {} ({} bytes)", gzf.display(), fs::metadata(&gzf)?.len());
    Ok(())
}

#[cfg(test)]
mod help_tests {
    #[test]
    fn help_documents_every_flag() {
        // --out belongs to `export`, which mod.rs reads; -v is java_home's.
        cli_help::assert_help_documented!(super::super::HELP, &["--out", "-v"]);
    }
}
