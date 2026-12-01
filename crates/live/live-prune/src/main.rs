//! deploy.sh's prune helper (docs/live/live-worker/live-worker-deploy.md, "Pruning").
//! It reads files and prints what to do; deploy.sh runs wrangler.
//!
//!   live-prune index --keep N --index FILE --sha SHA --time UNIX --host-tag TAG --out FILE
//!       writes the new index to --out; prints `drop <sha>` per deploy that left the window
//!   live-prune blobs --kept LIST... --dropped LIST...
//!       prints the sha-256 of each blob to delete
//!   live-prune tags --images FILE --apps FILE [--keep TAG]...
//!       prints each host image tag to delete

use live_prune::{
    Deploy, add_deploy, doomed_blobs, doomed_tags, format_index, parse_index, parse_list,
    valid_sha,
};
use std::collections::BTreeSet;
use std::process::ExitCode;

fn read(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))
}

fn run(args: &[String]) -> Result<(), String> {
    let (cmd, rest) = args.split_first().ok_or("no command")?;
    let mut flags: Vec<(&str, &str)> = Vec::new();
    let mut it = rest.iter();
    while let Some(flag) = it.next() {
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        flags.push((flag.as_str(), value.as_str()));
    }
    let all = |name: &str| -> Vec<&str> {
        flags.iter().filter(|(f, _)| *f == name).map(|(_, v)| *v).collect()
    };
    let one = |name: &str| -> Result<&str, String> {
        all(name).last().copied().ok_or_else(|| format!("{cmd} needs {name}"))
    };
    match cmd.as_str() {
        "index" => {
            let keep = one("--keep")?.parse().map_err(|_| "--keep is not a number")?;
            let sha = one("--sha")?;
            if !valid_sha(sha) {
                return Err(format!("{sha} is not a commit sha"));
            }
            // No index yet is a first deploy.
            let old = parse_index(&read(one("--index")?).unwrap_or_default());
            let new = Deploy {
                time: one("--time")?.parse().map_err(|_| "--time is not a number")?,
                sha: sha.to_owned(),
                host_tag: one("--host-tag").unwrap_or("").to_owned(),
            };
            let (kept, dropped) = add_deploy(&old, new, keep);
            std::fs::write(one("--out")?, format_index(&kept)).map_err(|e| e.to_string())?;
            for d in dropped {
                println!("drop {}", d.sha);
            }
        }
        "blobs" => {
            let lists = |name| -> Result<Vec<BTreeSet<String>>, String> {
                all(name).into_iter().map(|p| read(p).map(|t| parse_list(&t))).collect()
            };
            for hash in doomed_blobs(&lists("--kept")?, &lists("--dropped")?) {
                println!("{hash}");
            }
        }
        "tags" => {
            let keep = all("--keep").into_iter().map(str::to_owned).collect();
            for tag in doomed_tags(&read(one("--images")?)?, &read(one("--apps")?)?, &keep)? {
                println!("{tag}");
            }
        }
        other => return Err(format!("unknown command {other}")),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("live-prune: {e}");
            ExitCode::FAILURE
        }
    }
}
