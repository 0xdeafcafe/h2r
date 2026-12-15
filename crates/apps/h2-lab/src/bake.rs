//! `h2 lab bake`: lightmap bakes on the host into the host Mac's own data
//! root, where its `h2 play` reads `<data>/lightmaps` (docs/apps/cli/lab-bakes.md).
//! The host runs `h2 lighting lightmaps` on the job's
//! image ([`verb_args`]), which boots the game to its files, bakes every BSP
//! of the maps one at a time and writes [`TSV`]; a bundle of the state at
//! the tier already there is kept (`--resume`), so a stopped job, run again,
//! carries on where it was.
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;

#[cfg(test)]
use anyhow::{Context, Result};
use cli_help::Help;

use super::proto::BakeReq;
#[cfg(test)]
use super::proto;

pub(crate) static HELP_BAKE: Help = Help {
    name: "h2 lab bake",
    usage: &["h2 lab bake --name <TEXT> (--map <MAP>... | --all) [OPTIONS]"],
    summary: "Bake lightmaps on the host into its own data root, one BSP at a time.",
    commands: &[],
    options: &[
        ("--name <TEXT>", "the job's label (required)"),
        ("--map <MAP>", "a map to bake (repeatable)"),
        ("--all", "bake every map on the disc"),
        ("--tier <standard|final>", "the bake tier (default: the recipe's)"),
        ("--memory <low|balanced|high>", "how much memory the bake may use"),
        ("--mem-limit <SIZE>", "cap the bake's memory footprint (default: the host's)"),
        ("--note <TEXT>", "a note kept in the run's metadata"),
        ("--wait", "wait, fetch the run and print bake.tsv"),
        ("--to <DIR>", "with --wait, where to fetch (default: $RUSH_KEEP/lab, else ./lab)"),
    ],
    sections: &[
        ("BUILD SOURCE", crate::client::SOURCE),
        ("BUILD", crate::client::BUILD),
        ("CONNECTION", crate::client::CONNECT),
    ],
    examples: &[
        "h2 lab bake --host mac --name lockout --map lockout --wait",
        "h2 lab bake --host mac --name all --all --tier final",
    ],
    see: &["docs/apps/cli/lab-bakes.md"],
};

/// The summary `h2 lighting lightmaps --summary` writes in `runs/<id>/`: a
/// row a BSP (map, bsp, tier, seconds, bytes, status).
pub const TSV: &str = "bake.tsv";

/// What `h2 lab bake` was asked, less its build source.
#[cfg(test)]
#[derive(Debug, PartialEq)]
pub struct Parsed {
    pub req: BakeReq,
    pub wait: bool,
    pub to: Option<PathBuf>,
}

/// `h2 lab bake`'s flags once `--branch`, `--rev`, `--current` and
/// `--no-sync` are taken.
#[cfg(test)]
pub fn parse_args(args: Vec<String>) -> Result<Parsed> {
    let mut req = BakeReq::default();
    let (mut wait, mut to, mut name) = (false, None, None);
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().with_context(|| format!("{a} needs a value"));
        match a.as_str() {
            "--name" => name = Some(proto::job_name(&val()?)?.to_owned()),
            "--map" => req.maps.push(val()?),
            "--all" => req.all = true,
            "--tier" => req.tier = Some(val()?),
            "--memory" => req.memory = Some(val()?),
            "--feature" => req.build.features.push(val()?),
            "--build-env" => {
                let v = val()?;
                let (k, v) = v
                    .split_once('=')
                    .with_context(|| format!("--build-env needs KEY=VALUE, not {v:?}"))?;
                req.build.env.insert(k.into(), v.into());
            }
            "--mem-limit" => {
                req.mem_limit = Some(mem_watch::parse_size(&val()?).map_err(anyhow::Error::msg)?)
            }
            "--note" => req.note = Some(val()?),
            "--wait" => wait = true,
            "--to" => to = Some(PathBuf::from(val()?)),
            _ => return Err(HELP_BAKE.unknown(&a)),
        }
    }
    req.name = name.context("h2 lab bake needs --name TEXT")?;
    Ok(Parsed { req, wait, to })
}

/// What follows `h2` for `req`'s bake: every BSP of its maps (or of every
/// map on the disc), resuming, the summary at `summary`.
pub fn verb_args(req: &BakeReq, summary: &Path) -> Vec<String> {
    let mut args = vec!["lighting".to_owned(), "lightmaps".to_owned()];
    args.extend(req.maps.iter().cloned());
    args.extend(["--all", "--resume", "--summary"].map(String::from));
    args.push(summary.display().to_string());
    if let Some(t) = &req.tier {
        args.extend(["--tier".to_owned(), t.clone()]);
    }
    if let Some(m) = &req.memory {
        args.extend(["--memory".to_owned(), m.clone()]);
    }
    args
}

/// The job's summary lines from [`TSV`]: a count of each status, the
/// seconds and bytes, then each BSP that failed.
pub fn summary_lines(tsv: &str) -> Vec<String> {
    let (mut baked, mut kept, mut none, mut failed) = (0usize, 0usize, 0usize, Vec::new());
    let (mut seconds, mut bytes) = (0.0f64, 0u64);
    for row in tsv.lines().skip(1) {
        let cols: Vec<&str> = row.split('\t').collect();
        let [map, bsp, tier, secs, size, status] = cols[..] else { continue };
        seconds += secs.parse::<f64>().unwrap_or(0.0);
        match status {
            "baked" => {
                baked += 1;
                bytes += size.parse::<u64>().unwrap_or(0);
            }
            "kept" => kept += 1,
            "none" => none += 1,
            _ => failed.push(format!("failed: {map} BSP {bsp} {tier}")),
        }
    }
    let mut lines = vec![format!(
        "bake: {baked} baked, {kept} kept, {} failed, {none} without a lightmap; {:.0} s, {:.1} GB written",
        failed.len(),
        seconds,
        bytes as f64 / 1e9
    )];
    lines.extend(failed);
    lines
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        // --resume and --summary are passed on to `h2 lighting lightmaps`.
        // --branch, --rev, --current and --no-sync are read by client.rs (`Source`); --host and --socket by `remote`.
        cli_help::assert_help_documented!(
            super::HELP_BAKE,
            &[
            "--resume",
            "--summary",
            "--branch",
            "--current",
            "--no-sync",
            "--rev",
            "--host",
            "--socket",
            ],
        );
    }

    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn flags_become_the_request() {
        let p = parse_args(args(
            "--name Bake --map 05a_deltaapproach --map 03a_oldmombasa --tier final --mem-limit 24G \
             --build-env H2_OPT=2 --note n --wait --to out",
        ))
        .unwrap();
        assert_eq!(p.req.name, "Bake");
        assert_eq!(p.req.maps, ["05a_deltaapproach", "03a_oldmombasa"]);
        assert!(!p.req.all);
        assert_eq!(p.req.tier.as_deref(), Some("final"));
        assert_eq!(p.req.mem_limit, Some(24 << 30));
        assert_eq!(p.req.build.env.get("H2_OPT").map(String::as_str), Some("2"));
        assert_eq!(p.req.note.as_deref(), Some("n"));
        assert!(p.wait);
        assert_eq!(p.to, Some(PathBuf::from("out")));
        assert!(parse_args(args("--name B --all")).unwrap().req.all);
        assert!(parse_args(args("--all")).is_err());
        assert!(parse_args(args("--name B --map")).is_err());
        assert!(parse_args(args("--name B --level a30")).is_err());
    }

    #[test]
    fn the_verb_bakes_every_bsp_resuming_into_the_summary() {
        let mut req = BakeReq {
            maps: vec!["a30".into(), "b40".into()],
            tier: Some("standard".into()),
            ..BakeReq::default()
        };
        assert_eq!(
            verb_args(&req, Path::new("/r/bake.tsv")),
            args("lighting lightmaps a30 b40 --all --resume --summary /r/bake.tsv --tier standard")
        );
        req.maps.clear();
        req.all = true;
        req.tier = None;
        assert_eq!(
            verb_args(&req, Path::new("s.tsv")),
            args("lighting lightmaps --all --resume --summary s.tsv")
        );
        req.memory = Some("high".into());
        assert_eq!(
            verb_args(&req, Path::new("s.tsv")),
            args("lighting lightmaps --all --resume --summary s.tsv --memory high")
        );
    }

    #[test]
    fn the_summary_counts_each_status_and_names_the_failures() {
        let tsv = "map\tbsp\ttier\tseconds\tbytes\tstatus\n\
                   05a\t0\tstandard\t232.0\t118000000\tbaked\n\
                   05a\t1\tstandard\t1.0\t90000000\tkept\n\
                   06b\t-\t-\t3.0\t0\tfailed\n\
                   06b\t2\t-\t0.0\t0\tnone\n\
                   short row\n";
        assert_eq!(
            summary_lines(tsv),
            [
                "bake: 1 baked, 1 kept, 1 failed, 1 without a lightmap; 236 s, 0.1 GB written",
                "failed: 06b BSP - -",
            ]
        );
        assert_eq!(
            summary_lines(""),
            ["bake: 0 baked, 0 kept, 0 failed, 0 without a lightmap; 0 s, 0.0 GB written"]
        );
    }
}
